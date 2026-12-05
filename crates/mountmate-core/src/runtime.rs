use std::collections::VecDeque;
use std::fs::{self, File, OpenOptions};
use std::io::{BufRead, BufReader, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

#[cfg(unix)]
use std::os::unix::process::CommandExt;
#[cfg(windows)]
use std::os::windows::process::CommandExt;

use sysinfo::{
    Pid, ProcessRefreshKind, ProcessStatus, ProcessesToUpdate, Signal, System, UpdateKind,
};
use thiserror::Error;
use uuid::Uuid;

use crate::mounted_directory::MountedRoot;
use crate::mountpoint::{MountpointError, path_key, prepare_mountpoint, system_mountpoint_ready};
use crate::paths::AppPaths;
use crate::process::{MountStatus, argv_matches_state};
use crate::rc::HttpRcClient;
use crate::rclone::{DirectoryMountConfig, MountCommand, MountPlatform};
use crate::storage::{FileLock, StorageError, atomic_write, read_json, write_private_json};
use crate::{MountPhase, MountState, ServerConfig, Settings};

#[cfg(windows)]
const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[cfg(windows)]
const fn background_creation_flags() -> u32 {
    CREATE_NEW_PROCESS_GROUP | CREATE_NO_WINDOW
}

#[derive(Debug, Error)]
pub enum RuntimeError {
    #[error("mount state does not exist for {0}")]
    NotRecorded(String),
    #[error("{0} is already mounted or starting")]
    AlreadyMounted(String),
    #[error("invalid mountpoint {path}: {message}")]
    InvalidMountpoint { path: PathBuf, message: String },
    #[error("mountpoint is already reserved by another connection: {0}")]
    MountpointReserved(PathBuf),
    #[error("process operation failed: {0}")]
    Process(String),
    #[error("could not prepare private rclone RC authentication: {0}")]
    RcAuthentication(String),
    #[error("mount did not become ready; log: {log}\n{tail}")]
    NotReady { log: PathBuf, tail: String },
    #[error("recorded PID was reused; stale state was removed without stopping the process")]
    PidReused,
    #[error(
        "cannot verify that the recorded PID still belongs to this mount; no process was stopped"
    )]
    IdentityUnverified,
    #[error(
        "this mount predates directory-link verification; unmount it in MountMate and reopen the link"
    )]
    DirectoryRemountRequired,
    #[error("the operating system could not verify the mounted directory")]
    DirectoryRootUnverified,
    #[error("{startup}; could not safely clean up PID {pid} at {mountpoint}: {cleanup}")]
    DirectoryStartupCleanup {
        pid: u32,
        mountpoint: PathBuf,
        startup: Box<RuntimeError>,
        cleanup: Box<RuntimeError>,
    },
    #[error("mount process stopped but {0} is still mounted")]
    MountpointStillReady(PathBuf),
    #[error(transparent)]
    Storage(#[from] StorageError),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProcessSnapshot {
    pub arguments: Option<Vec<String>>,
    pub started_at: u64,
}

pub trait ProcessControl {
    fn spawn(&self, program: &Path, arguments: &[String], log: &Path) -> Result<u32, String>;
    fn spawn_directory(
        &self,
        _program: &Path,
        _arguments: &[String],
        _log: &Path,
    ) -> Result<u32, String> {
        Err("directory mounts require an isolated rclone environment".into())
    }
    fn snapshot(&self, pid: u32) -> Option<ProcessSnapshot>;
    fn signal_verified(
        &self,
        state: &MountState,
        windows: bool,
        force: bool,
    ) -> Result<bool, String>;
}

pub struct SystemProcessControl;

impl SystemProcessControl {
    fn launch(
        program: &Path,
        arguments: &[String],
        log: &Path,
        directory: bool,
    ) -> Result<u32, String> {
        let parent = log.parent().unwrap_or_else(|| Path::new("."));
        fs::create_dir_all(parent).map_err(|error| error.to_string())?;
        let stdout = OpenOptions::new()
            .create(true)
            .append(true)
            .open(log)
            .map_err(|error| error.to_string())?;
        let stderr = stdout.try_clone().map_err(|error| error.to_string())?;
        let mut command = Command::new(program);
        if directory {
            // rclone environment options can override the account, host or backend settings.
            for (name, _) in std::env::vars_os() {
                if name
                    .to_string_lossy()
                    .get(..7)
                    .is_some_and(|prefix| prefix.eq_ignore_ascii_case("RCLONE_"))
                {
                    command.env_remove(name);
                }
            }
        }
        command
            .args(arguments)
            .stdin(Stdio::null())
            .stdout(Stdio::from(stdout))
            .stderr(Stdio::from(stderr));
        #[cfg(windows)]
        command.creation_flags(background_creation_flags());
        #[cfg(unix)]
        command.process_group(0);
        let child = command.spawn().map_err(|error| error.to_string())?;
        Ok(child.id())
    }
}

impl ProcessControl for SystemProcessControl {
    fn spawn(&self, program: &Path, arguments: &[String], log: &Path) -> Result<u32, String> {
        Self::launch(program, arguments, log, false)
    }

    fn spawn_directory(
        &self,
        program: &Path,
        arguments: &[String],
        log: &Path,
    ) -> Result<u32, String> {
        Self::launch(program, arguments, log, true)
    }

    fn snapshot(&self, pid: u32) -> Option<ProcessSnapshot> {
        let pid = Pid::from_u32(pid);
        let mut system = System::new();
        system.refresh_processes_specifics(
            ProcessesToUpdate::Some(&[pid]),
            true,
            ProcessRefreshKind::nothing()
                .with_cmd(UpdateKind::Always)
                .with_exe(UpdateKind::Always),
        );
        let process = system.process(pid)?;
        if terminal_process_status(process.status()) {
            return None;
        }
        Some(snapshot_from_process(process))
    }

    fn signal_verified(
        &self,
        state: &MountState,
        windows: bool,
        force: bool,
    ) -> Result<bool, String> {
        signal_verified_process(state, windows, force)
    }
}

fn snapshot_from_process(process: &sysinfo::Process) -> ProcessSnapshot {
    let arguments = (!process.cmd().is_empty()).then(|| {
        process
            .cmd()
            .iter()
            .map(|value| value.to_string_lossy().into_owned())
            .collect()
    });
    ProcessSnapshot {
        arguments,
        started_at: process.start_time(),
    }
}

fn terminal_process_status(status: ProcessStatus) -> bool {
    matches!(status, ProcessStatus::Dead | ProcessStatus::Zombie)
}

fn signal_verified_process(state: &MountState, windows: bool, force: bool) -> Result<bool, String> {
    let pid = Pid::from_u32(state.pid);
    let mut system = System::new();
    system.refresh_processes_specifics(
        ProcessesToUpdate::Some(&[pid]),
        true,
        ProcessRefreshKind::nothing()
            .with_cmd(UpdateKind::Always)
            .with_exe(UpdateKind::Always),
    );
    let process = system
        .process(pid)
        .ok_or_else(|| format!("PID {pid} is not running"))?;
    let snapshot = snapshot_from_process(process);
    if !start_time_matches(state, &snapshot)
        || !snapshot
            .arguments
            .as_ref()
            .is_some_and(|arguments| argv_matches_state(arguments, state, windows))
    {
        return Ok(false);
    }
    let signal = if force { Signal::Kill } else { Signal::Term };
    match process.kill_with(signal) {
        Some(true) => Ok(true),
        Some(false) => Err(format!("PID {pid} rejected signal {signal:?}")),
        None => Err(format!("signal {signal:?} is unsupported on this platform")),
    }
}

pub trait RcControl {
    fn process_id(&self, state: &MountState) -> Result<u32, String>;
    fn quit(&self, state: &MountState) -> Result<(), String>;
}

pub struct HttpRcControl {
    timeout: Duration,
}

impl HttpRcControl {
    pub fn new(timeout: Duration) -> Self {
        Self { timeout }
    }
}

impl RcControl for HttpRcControl {
    fn process_id(&self, state: &MountState) -> Result<u32, String> {
        HttpRcClient::with_credentials(&state.rc_addr, &state.rc_user, &state.rc_pass, self.timeout)
            .and_then(|client| client.process_id())
            .map_err(|error| error.to_string())
    }

    fn quit(&self, state: &MountState) -> Result<(), String> {
        HttpRcClient::with_credentials(&state.rc_addr, &state.rc_user, &state.rc_pass, self.timeout)
            .and_then(|client| client.quit())
            .map_err(|error| error.to_string())
    }
}

pub trait MountpointControl {
    fn prepare(&self, path: &Path) -> Result<(), MountpointError>;
    fn is_ready(&self, path: &Path) -> bool;
    fn is_unmounted(&self, path: &Path) -> bool {
        crate::mountpoint::system_mountpoint_absent(path)
    }
    fn open_directory_root(
        &self,
        state: &MountState,
        device: &str,
        volume: &str,
    ) -> std::io::Result<MountedRoot> {
        MountedRoot::open(&state.mountpoint, device, state.mount_backend, volume)
    }
}

pub struct SystemMountpointControl;

impl MountpointControl for SystemMountpointControl {
    fn prepare(&self, path: &Path) -> Result<(), MountpointError> {
        prepare_mountpoint(path)
    }

    fn is_ready(&self, path: &Path) -> bool {
        system_mountpoint_ready(path)
    }
}

#[derive(Debug, Clone)]
pub struct RuntimeOptions {
    pub ready_timeout: Duration,
    pub ready_stable_for: Duration,
    pub poll_interval: Duration,
    pub stop_timeout: Duration,
}

impl Default for RuntimeOptions {
    fn default() -> Self {
        Self {
            ready_timeout: Duration::from_secs(20),
            ready_stable_for: Duration::from_millis(750),
            poll_interval: Duration::from_millis(250),
            stop_timeout: Duration::from_secs(3),
        }
    }
}

pub struct MountRequest<'a> {
    pub server: &'a ServerConfig,
    pub settings: &'a Settings,
    pub rclone: &'a Path,
    pub mountpoint: &'a Path,
    pub cache_dir: &'a Path,
}

pub struct MountRuntime<'a> {
    paths: &'a AppPaths,
    processes: &'a dyn ProcessControl,
    rc: &'a dyn RcControl,
    mountpoints: &'a dyn MountpointControl,
    options: RuntimeOptions,
    windows: bool,
    platform: MountPlatform,
}

impl<'a> MountRuntime<'a> {
    pub fn new(
        paths: &'a AppPaths,
        processes: &'a dyn ProcessControl,
        rc: &'a dyn RcControl,
        mountpoints: &'a dyn MountpointControl,
    ) -> Self {
        Self {
            paths,
            processes,
            rc,
            mountpoints,
            options: RuntimeOptions::default(),
            windows: cfg!(windows),
            platform: MountPlatform::current(),
        }
    }

    pub fn with_options(mut self, options: RuntimeOptions) -> Self {
        self.options = options;
        self
    }

    pub fn mount(&self, request: MountRequest<'_>) -> Result<MountState, RuntimeError> {
        self.mount_with_binding(request, None)
    }

    pub(crate) fn mount_with_binding(
        &self,
        request: MountRequest<'_>,
        binding: Option<&DirectoryMountConfig>,
    ) -> Result<MountState, RuntimeError> {
        let server = request.server;
        let _lock =
            FileLock::acquire(&self.paths.mount_lock(&server.id), Duration::from_secs(180))?;
        if let Some(state) = self.load_state(&server.id)? {
            if matches!(
                self.status_for(&state),
                MountStatus::Mounted | MountStatus::Starting
            ) {
                return Err(RuntimeError::AlreadyMounted(server.display_name().into()));
            }
            self.remove_state(&server.id)?;
        }
        let allocation_lock = FileLock::acquire(
            &self.paths.mount_allocation_lock(),
            Duration::from_secs(180),
        )?;
        if self.mountpoint_reserved_by_other(&server.id, request.mountpoint)
            || (binding.is_some() && self.mountpoints.is_ready(request.mountpoint))
        {
            return Err(RuntimeError::MountpointReserved(
                request.mountpoint.to_owned(),
            ));
        }
        self.mountpoints
            .prepare(request.mountpoint)
            .map_err(|error| match error {
                MountpointError::DriveInUse(_) => {
                    RuntimeError::MountpointReserved(request.mountpoint.to_owned())
                }
                error => RuntimeError::InvalidMountpoint {
                    path: request.mountpoint.to_owned(),
                    message: error.to_string(),
                },
            })?;
        fs::create_dir_all(request.cache_dir).map_err(|source| StorageError::Io {
            path: request.cache_dir.to_owned(),
            source,
        })?;
        fs::create_dir_all(&self.paths.state_dir).map_err(|source| StorageError::Io {
            path: self.paths.state_dir.clone(),
            source,
        })?;

        let remote = server.remote_spec();
        let log = self.paths.mount_log(server.remote_name());
        // Logs are retained across mounts, but recovery must only inspect the
        // current attempt (an old mismatch must not mask today's SFTP error).
        let log_start = fs::metadata(&log).map_or(0, |metadata| metadata.len());
        let rc_addr = allocate_loopback_address()?;
        let rc_user = "mountmate".to_owned();
        let rc_pass = format!("{}{}", Uuid::new_v4().simple(), Uuid::new_v4().simple());
        let rc_htpasswd = self.paths.rc_htpasswd_file(&server.id);
        write_rc_htpasswd(&rc_htpasswd, &rc_user, &rc_pass)?;
        let config = if let Some(binding) = binding {
            let path = self.directory_config_path(&server.id);
            if let Err(error) = atomic_write(&path, binding.content.as_bytes()) {
                let _ = self.remove_state(&server.id);
                return Err(error.into());
            }
            path
        } else {
            self.paths.rclone_config()
        };
        let instance = binding.map(|_| Uuid::new_v4());
        let label = instance
            .filter(|_| self.platform == MountPlatform::Macos)
            .map(|id| format!("{} [{:016x}]", server.display_name(), id.as_u64_pair().0));
        let volume = label.as_deref().unwrap_or_else(|| server.display_name());
        let mut command = MountCommand {
            rclone: request.rclone,
            config: &config,
            server,
            settings: request.settings,
            remote: &remote,
            mountpoint: request.mountpoint,
            cache_dir: request.cache_dir,
            log_path: &log,
            rc_addr: &rc_addr,
            rc_htpasswd: &rc_htpasswd,
            platform: self.platform,
        }
        .build_with_volume(volume);
        // rclone's native device identity distinguishes two live mounts of the same remote.
        let device = instance.map(|instance| {
            let device = instance.to_string();
            command.extend(["--devname".into(), device.clone()]);
            if self.windows {
                let serial = instance.as_fields().0.max(1);
                command.extend(["--option".into(), format!("VolumeSerialNumber={serial:x}")]);
            }
            device
        });
        if binding.is_some_and(|binding| binding.read_only) {
            command.push("--read-only".into());
        }
        let arguments = &command[1..];
        let launch = if binding.is_some() {
            self.processes
                .spawn_directory(request.rclone, arguments, &log)
        } else {
            self.processes.spawn(request.rclone, arguments, &log)
        };
        let pid = match launch {
            Ok(pid) => pid,
            Err(error) => {
                let _ = self.remove_state(&server.id);
                return Err(RuntimeError::Process(error));
            }
        };
        let spawned_snapshot = self.processes.snapshot(pid);
        let process_started_at = spawned_snapshot
            .as_ref()
            .map(|snapshot| snapshot.started_at);
        let mut state = MountState {
            pid,
            server_id: server.id.clone(),
            remote,
            mountpoint: request.mountpoint.to_owned(),
            log,
            rc_addr,
            rc_user,
            rc_pass,
            phase: MountPhase::Starting,
            process_started_at,
            rclone: request.rclone.to_owned(),
            mount_identity: None,
            mount_backend: self
                .platform
                .effective_backend(request.settings.macos_mount_backend),
        };
        let scoped_argv = binding.map(|_| arguments);
        if let Err(error) = self.save_state(&state) {
            return Err(self.failed_start(&state, error, scoped_argv));
        }
        drop(allocation_lock);
        let scope = device.as_deref().map(|dev| (dev, volume));
        if !self.wait_until_ready(&mut state, scope) {
            let error = RuntimeError::NotReady {
                log: state.log.clone(),
                tail: log_tail_since(&state.log, 24, log_start),
            };
            return Err(self.failed_start(&state, error, scoped_argv));
        }
        state.phase = MountPhase::Mounted;
        if let Err(error) = self.save_state(&state) {
            return Err(self.failed_start(&state, error, scoped_argv));
        }
        Ok(state)
    }

    /// Observe status and the recorded target from the same state read.
    pub fn observe(&self, server_id: &str) -> Result<(MountStatus, Option<PathBuf>), RuntimeError> {
        Ok(self
            .load_state(server_id)?
            .map_or((MountStatus::Unmounted, None), |state| {
                (self.status_for(&state), Some(state.mountpoint))
            }))
    }

    pub fn status(&self, server_id: &str) -> Result<MountStatus, RuntimeError> {
        self.observe(server_id).map(|(status, _)| status)
    }

    pub(crate) fn directory_mount(
        &self,
        server: &ServerConfig,
        binding: &DirectoryMountConfig,
    ) -> Result<Option<MountState>, RuntimeError> {
        let _lock =
            FileLock::acquire(&self.paths.mount_lock(&server.id), Duration::from_secs(180))?;
        self.directory_mount_locked(server, binding)
            .map(|observed| observed.map(|(state, _)| state))
    }

    pub(crate) fn with_directory_mount<T>(
        &self,
        server: &ServerConfig,
        binding: &DirectoryMountConfig,
        expected: &MountState,
        action: impl FnOnce(&MountedRoot) -> T,
    ) -> Result<T, RuntimeError> {
        let _lock =
            FileLock::acquire(&self.paths.mount_lock(&server.id), Duration::from_secs(180))?;
        let (state, root) = self
            .directory_mount_locked(server, binding)?
            .ok_or(RuntimeError::IdentityUnverified)?;
        if state != *expected {
            return Err(RuntimeError::IdentityUnverified);
        }
        Ok(action(&root))
    }

    fn directory_mount_locked(
        &self,
        server: &ServerConfig,
        binding: &DirectoryMountConfig,
    ) -> Result<Option<(MountState, MountedRoot)>, RuntimeError> {
        let Some(state) = self.load_state(&server.id)? else {
            return Ok(None);
        };
        let Some(process) = self.processes.snapshot(state.pid) else {
            return if self.mountpoints.is_ready(&state.mountpoint) {
                Err(RuntimeError::IdentityUnverified)
            } else {
                Ok(None)
            };
        };
        let args = process
            .arguments
            .as_deref()
            .ok_or(RuntimeError::IdentityUnverified)?;
        if state.server_id != server.id
            || state.remote != server.remote_spec()
            || state.process_started_at != Some(process.started_at)
            || !argv_matches_state(args, &state, self.windows)
        {
            return Err(RuntimeError::IdentityUnverified);
        }
        // The runtime constructs --config as its first option, and appends
        // --read-only last. A mount label or remote name is never an option.
        let config = args
            .get(2)
            .filter(|_| args.get(1).is_some_and(|flag| flag == "--config"))
            .map(Path::new)
            .ok_or(RuntimeError::IdentityUnverified)?;
        let scoped = self.directory_config_path(&server.id);
        if config == self.paths.rclone_config() {
            return Err(RuntimeError::DirectoryRemountRequired);
        }
        let cache_bound = args.windows(2).any(|pair| {
            pair[0] == "--cache-dir"
                && Path::new(&pair[1])
                    .file_name()
                    .is_some_and(|name| name == binding.cache_key.as_str())
        });
        if config != scoped
            || !cache_bound
            || (args.last().is_some_and(|flag| flag == "--read-only") != binding.read_only)
            || fs::read(&scoped).ok().as_deref() != Some(binding.content.as_bytes())
        {
            return Err(RuntimeError::IdentityUnverified);
        }
        let root = self.open_observed_root(&state, args)?;
        let identity = state
            .mount_identity
            .as_ref()
            .ok_or(RuntimeError::DirectoryRootUnverified)?;
        if root.identity() != identity
            || self.rc.process_id(&state) != Ok(state.pid)
            || !self
                .processes
                .snapshot(state.pid)
                .is_some_and(|live| live == process)
        {
            return Err(RuntimeError::IdentityUnverified);
        }
        let current = self.open_observed_root(&state, args)?;
        if current.identity() != root.identity() {
            return Err(RuntimeError::IdentityUnverified);
        }
        Ok(Some((state, root)))
    }

    fn open_observed_root(
        &self,
        state: &MountState,
        args: &[String],
    ) -> Result<MountedRoot, RuntimeError> {
        let device = args
            .windows(2)
            .rfind(|pair| pair[0] == "--devname")
            .ok_or(RuntimeError::DirectoryRemountRequired)?;
        let volume = args
            .windows(2)
            .find(|pair| pair[0] == "--volname")
            .ok_or(RuntimeError::IdentityUnverified)?;
        self.mountpoints
            .open_directory_root(state, &device[1], &volume[1])
            .map_err(|_| RuntimeError::DirectoryRootUnverified)
    }

    pub fn unmount(&self, server_id: &str) -> Result<(), RuntimeError> {
        self.unmount_current(server_id, None)
    }

    fn failed_start(
        &self,
        state: &MountState,
        error: RuntimeError,
        argv: Option<&[String]>,
    ) -> RuntimeError {
        let Some(argv) = argv else {
            if self.stop_if_owned(state)
                && let Err(cleanup) = self.remove_state(&state.server_id)
            {
                return cleanup;
            }
            return error;
        };
        match self.unmount_locked(state, true, Some(argv)) {
            Ok(()) => error,
            Err(cleanup) => {
                // The first atomic state write may itself have been the failure.
                if !self.paths.state_file(&state.server_id).exists() {
                    let _ = self.save_state(state);
                }
                RuntimeError::DirectoryStartupCleanup {
                    pid: state.pid,
                    mountpoint: state.mountpoint.clone(),
                    startup: Box::new(error),
                    cleanup: Box::new(cleanup),
                }
            }
        }
    }

    pub(crate) fn unmount_current(
        &self,
        server_id: &str,
        expected: Option<&MountState>,
    ) -> Result<(), RuntimeError> {
        let _lock = FileLock::acquire(&self.paths.mount_lock(server_id), Duration::from_secs(180))?;
        let current = self.load_state(server_id)?;
        if expected.is_some() && current.as_ref() != expected {
            return Ok(());
        }
        let state = current.ok_or_else(|| RuntimeError::NotRecorded(server_id.into()))?;
        self.unmount_locked(&state, expected.is_some(), None)
    }

    fn unmount_locked(
        &self,
        state: &MountState,
        scoped: bool,
        startup_argv: Option<&[String]>,
    ) -> Result<(), RuntimeError> {
        let server_id = &state.server_id;
        let Some(snapshot) = self.processes.snapshot(state.pid) else {
            if scoped && !self.mountpoints.is_unmounted(&state.mountpoint) {
                return Err(RuntimeError::IdentityUnverified);
            }
            self.remove_state(server_id)?;
            return Ok(());
        };
        if scoped && state.process_started_at != Some(snapshot.started_at) {
            return Err(RuntimeError::IdentityUnverified);
        }
        if !start_time_matches(state, &snapshot) {
            self.remove_state(server_id)?;
            return Err(RuntimeError::PidReused);
        }
        let command_matches = snapshot
            .arguments
            .as_ref()
            .is_some_and(|arguments| argv_matches_state(arguments, state, self.windows));
        let rc_matches = self.rc.process_id(state) == Ok(state.pid);
        let unmounted = scoped && self.mountpoints.is_unmounted(&state.mountpoint);
        let original_child = startup_argv.is_some_and(|expected| {
            snapshot.arguments.as_deref().and_then(|args| args.get(1..)) == Some(expected)
        });
        if startup_argv.is_some() && !original_child {
            return Err(RuntimeError::IdentityUnverified);
        }
        if scoped && (!command_matches || (!rc_matches && !(unmounted && original_child))) {
            return Err(RuntimeError::IdentityUnverified);
        }
        // Some rclone backends unmount by path on exit. Leave any replacement alone.
        if scoped && !unmounted {
            let args = snapshot
                .arguments
                .as_deref()
                .ok_or(RuntimeError::IdentityUnverified)?;
            let root = self.open_observed_root(state, args)?;
            if state
                .mount_identity
                .as_ref()
                .is_some_and(|identity| root.identity() != identity)
            {
                return Err(RuntimeError::IdentityUnverified);
            }
        }
        if !scoped && !command_matches && !rc_matches {
            if snapshot.arguments.is_some() {
                self.remove_state(server_id)?;
                return Err(RuntimeError::PidReused);
            }
            return Err(RuntimeError::IdentityUnverified);
        }

        if rc_matches {
            let quit = self.rc.quit(state);
            if scoped {
                quit.map_err(RuntimeError::Process)?;
            }
        } else if scoped
            && (!self.mountpoints.is_unmounted(&state.mountpoint)
                || !self
                    .processes
                    .signal_verified(state, self.windows, false)
                    .map_err(RuntimeError::Process)?)
        {
            return Err(RuntimeError::IdentityUnverified);
        }
        self.wait_for_exit(state, self.options.stop_timeout);
        // Link rollback acts only through the original authenticated control endpoint.
        if !scoped && self.processes.snapshot(state.pid).is_some() {
            let _ = self.stop_if_owned(state);
            self.wait_for_exit(state, self.options.stop_timeout);
        }
        if self.processes.snapshot(state.pid).is_some() {
            return Err(RuntimeError::Process(format!(
                "PID {} did not exit",
                state.pid
            )));
        }
        let deadline = Instant::now() + self.options.stop_timeout;
        while self.mountpoints.is_ready(&state.mountpoint) && Instant::now() < deadline {
            std::thread::sleep(self.options.poll_interval);
        }
        if self.mountpoints.is_ready(&state.mountpoint)
            || (scoped && !self.mountpoints.is_unmounted(&state.mountpoint))
        {
            return Err(RuntimeError::MountpointStillReady(state.mountpoint.clone()));
        }
        self.remove_state(server_id)?;
        Ok(())
    }

    pub fn cleanup_stale_state(&self, server_id: &str) -> Result<bool, RuntimeError> {
        let _lock = FileLock::acquire(&self.paths.mount_lock(server_id), Duration::from_secs(180))?;
        let Some(state) = self.load_state(server_id)? else {
            return Ok(false);
        };
        if self.status_for(&state) == MountStatus::Stale {
            self.remove_state(server_id)?;
            Ok(true)
        } else {
            Ok(false)
        }
    }

    fn status_for(&self, state: &MountState) -> MountStatus {
        let Some(snapshot) = self.processes.snapshot(state.pid) else {
            return MountStatus::Stale;
        };
        if !start_time_matches(state, &snapshot) {
            return MountStatus::Stale;
        }
        let command = snapshot
            .arguments
            .as_ref()
            .map(|arguments| argv_matches_state(arguments, state, self.windows));
        if command == Some(false) {
            return MountStatus::Stale;
        }
        let mountpoint_ready = self.mountpoints.is_ready(&state.mountpoint);
        if mountpoint_ready && command == Some(true) {
            return MountStatus::Mounted;
        }
        let rc_verified = self.rc.process_id(state) == Ok(state.pid);
        if mountpoint_ready && rc_verified {
            MountStatus::Mounted
        } else if state.phase == MountPhase::Starting || command != Some(false) {
            MountStatus::Starting
        } else {
            MountStatus::Stale
        }
    }

    fn wait_until_ready(&self, state: &mut MountState, scope: Option<(&str, &str)>) -> bool {
        let deadline = Instant::now() + self.options.ready_timeout;
        let mut ready_since = None;
        let mut first_root = None;
        loop {
            let Some(snapshot) = self.processes.snapshot(state.pid) else {
                return false;
            };
            if !start_time_matches(state, &snapshot) {
                return false;
            }
            let arguments_match = snapshot
                .arguments
                .as_ref()
                .is_some_and(|arguments| argv_matches_state(arguments, state, self.windows));
            if !arguments_match {
                ready_since = None;
                first_root = None;
                if Instant::now() >= deadline {
                    return false;
                }
                std::thread::sleep(self.options.poll_interval);
                continue;
            }
            let mounted = self.mountpoints.is_ready(&state.mountpoint);
            if let Some((device, volume)) = scope
                && mounted
                && first_root.is_none()
            {
                first_root = self
                    .mountpoints
                    .open_directory_root(state, device, volume)
                    .ok();
            }
            let ready = mounted && self.rc.process_id(state) == Ok(state.pid);
            if ready {
                let since = ready_since.get_or_insert_with(Instant::now);
                if since.elapsed() >= self.options.ready_stable_for {
                    if let (Some(first), Some((device, volume))) = (first_root, scope)
                        && let Ok(current) =
                            self.mountpoints.open_directory_root(state, device, volume)
                        && current.identity() == first.identity()
                        && self.processes.snapshot(state.pid).as_ref() == Some(&snapshot)
                    {
                        state.mount_identity = Some(current.identity().clone());
                    }
                    return true;
                }
            } else {
                ready_since = None;
                first_root = None;
            }
            if Instant::now() >= deadline {
                return false;
            }
            std::thread::sleep(self.options.poll_interval);
        }
    }

    fn stop_if_owned(&self, state: &MountState) -> bool {
        let Some(snapshot) = self.processes.snapshot(state.pid) else {
            return true;
        };
        if !start_time_matches(state, &snapshot) {
            return false;
        }
        let command_matches = snapshot
            .arguments
            .as_ref()
            .is_some_and(|arguments| argv_matches_state(arguments, state, self.windows));
        let rc_matches = self.rc.process_id(state) == Ok(state.pid);
        if !command_matches && !rc_matches {
            return false;
        }
        if rc_matches {
            let _ = self.rc.quit(state);
        }
        let _ = self.processes.signal_verified(state, self.windows, false);
        self.wait_for_exit(state, Duration::from_millis(500));
        if let Some(snapshot) = self.processes.snapshot(state.pid)
            && start_time_matches(state, &snapshot)
            && snapshot
                .arguments
                .as_ref()
                .is_some_and(|arguments| argv_matches_state(arguments, state, self.windows))
        {
            let _ = self.processes.signal_verified(state, self.windows, true);
            self.wait_for_exit(state, Duration::from_millis(500));
        }
        self.processes.snapshot(state.pid).is_none()
    }

    fn wait_for_exit(&self, state: &MountState, timeout: Duration) {
        let deadline = Instant::now() + timeout;
        while self.processes.snapshot(state.pid).is_some() && Instant::now() < deadline {
            std::thread::sleep(self.options.poll_interval);
        }
    }

    fn load_state(&self, server_id: &str) -> Result<Option<MountState>, RuntimeError> {
        let path = self.paths.state_file(server_id);
        if !path.exists() {
            return Ok(None);
        }
        Ok(Some(read_json(&path)?))
    }

    fn mountpoint_reserved_by_other(&self, server_id: &str, mountpoint: &Path) -> bool {
        let Ok(entries) = fs::read_dir(&self.paths.state_dir) else {
            return false;
        };
        let requested = path_key(mountpoint, self.windows);
        entries.flatten().any(|entry| {
            let path = entry.path();
            if path.extension().and_then(|value| value.to_str()) != Some("json") {
                return false;
            }
            let Ok(state) = read_json::<MountState>(&path) else {
                return false;
            };
            state.server_id != server_id
                && path_key(&state.mountpoint, self.windows) == requested
                && (self.state_process_may_be_owned(&state)
                    || (state.phase == MountPhase::Starting
                        && matches!(
                            FileLock::acquire(
                                &self.paths.mount_lock(&state.server_id),
                                Duration::ZERO,
                            ),
                            Err(StorageError::LockTimeout(_))
                        )))
        })
    }

    fn state_process_may_be_owned(&self, state: &MountState) -> bool {
        let Some(snapshot) = self.processes.snapshot(state.pid) else {
            return false;
        };
        start_time_matches(state, &snapshot)
            && snapshot
                .arguments
                .as_ref()
                .is_none_or(|arguments| argv_matches_state(arguments, state, self.windows))
    }

    fn save_state(&self, state: &MountState) -> Result<(), RuntimeError> {
        write_private_json(&self.paths.state_file(&state.server_id), state)?;
        Ok(())
    }

    fn remove_state(&self, server_id: &str) -> Result<(), RuntimeError> {
        let state_result = remove_file_if_exists(&self.paths.state_file(server_id));
        let auth_result = remove_file_if_exists(&self.paths.rc_htpasswd_file(server_id));
        state_result.and(auth_result).and(remove_file_if_exists(
            &self.directory_config_path(server_id),
        ))
    }

    fn directory_config_path(&self, server_id: &str) -> PathBuf {
        self.paths.state_file(server_id).with_extension("sftp.conf")
    }
}

const RC_BCRYPT_COST: u32 = 10;

fn write_rc_htpasswd(path: &Path, username: &str, password: &str) -> Result<(), RuntimeError> {
    let password_hash = bcrypt::hash(password, RC_BCRYPT_COST)
        .map_err(|error| RuntimeError::RcAuthentication(error.to_string()))?;
    atomic_write(path, format!("{username}:{password_hash}\n").as_bytes())?;
    Ok(())
}

fn remove_file_if_exists(path: &Path) -> Result<(), RuntimeError> {
    match fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(source) => Err(StorageError::Io {
            path: path.to_owned(),
            source,
        }
        .into()),
    }
}

fn start_time_matches(state: &MountState, snapshot: &ProcessSnapshot) -> bool {
    state
        .process_started_at
        .is_none_or(|expected| expected == snapshot.started_at)
}

fn allocate_loopback_address() -> Result<String, RuntimeError> {
    let listener = std::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0))
        .map_err(|error| RuntimeError::Process(error.to_string()))?;
    let port = listener
        .local_addr()
        .map_err(|error| RuntimeError::Process(error.to_string()))?
        .port();
    drop(listener);
    Ok(format!("127.0.0.1:{port}"))
}

#[cfg(test)]
fn log_tail(path: &Path, line_count: usize) -> String {
    log_tail_since(path, line_count, 0)
}

fn log_tail_since(path: &Path, line_count: usize, start: u64) -> String {
    if line_count == 0 {
        return String::new();
    }
    let Ok(file) = File::open(path) else {
        return String::new();
    };
    let mut reader = BufReader::new(file);
    if reader.seek(SeekFrom::Start(start)).is_err() {
        return String::new();
    }
    let mut lines = VecDeque::with_capacity(line_count);
    let mut bytes = Vec::new();
    while reader.read_until(b'\n', &mut bytes).unwrap_or(0) > 0 {
        if bytes.last() == Some(&b'\n') {
            bytes.pop();
        }
        if bytes.last() == Some(&b'\r') {
            bytes.pop();
        }
        if lines.len() == line_count {
            lines.pop_front();
        }
        lines.push_back(String::from_utf8_lossy(&bytes).into_owned());
        bytes.clear();
    }
    lines.into_iter().collect::<Vec<_>>().join("\n")
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::collections::VecDeque;

    use tempfile::tempdir;

    use super::*;

    #[cfg(windows)]
    #[test]
    fn background_processes_are_hidden_without_detaching_the_console() {
        assert_ne!(background_creation_flags() & CREATE_NO_WINDOW, 0);
        assert_eq!(background_creation_flags() & 0x0000_0008, 0);
    }

    #[test]
    fn dead_and_zombie_processes_are_terminal() {
        assert!(terminal_process_status(ProcessStatus::Dead));
        assert!(terminal_process_status(ProcessStatus::Zombie));
        assert!(!terminal_process_status(ProcessStatus::Run));
        assert!(!terminal_process_status(ProcessStatus::Sleep));
    }

    struct FakeProcesses {
        snapshots: RefCell<VecDeque<Option<ProcessSnapshot>>>,
        last: RefCell<Option<ProcessSnapshot>>,
        signals: RefCell<Vec<&'static str>>,
        spawn_calls: RefCell<usize>,
        spawned_arguments: RefCell<Vec<String>>,
        spawn_error: RefCell<Option<String>>,
    }

    impl FakeProcesses {
        fn new(snapshots: impl IntoIterator<Item = Option<ProcessSnapshot>>) -> Self {
            Self {
                snapshots: RefCell::new(snapshots.into_iter().collect()),
                last: RefCell::new(None),
                signals: RefCell::new(Vec::new()),
                spawn_calls: RefCell::new(0),
                spawned_arguments: RefCell::new(Vec::new()),
                spawn_error: RefCell::new(None),
            }
        }

        fn fail_spawn(&self, message: &str) {
            *self.spawn_error.borrow_mut() = Some(message.into());
        }
    }

    impl ProcessControl for FakeProcesses {
        fn spawn(&self, _program: &Path, arguments: &[String], _log: &Path) -> Result<u32, String> {
            *self.spawn_calls.borrow_mut() += 1;
            *self.spawned_arguments.borrow_mut() = arguments.to_vec();
            if let Some(error) = self.spawn_error.borrow_mut().take() {
                return Err(error);
            }
            Ok(42)
        }

        fn spawn_directory(
            &self,
            program: &Path,
            arguments: &[String],
            log: &Path,
        ) -> Result<u32, String> {
            let pid = self.spawn(program, arguments, log)?;
            let mut argv = vec![program.display().to_string()];
            argv.extend_from_slice(arguments);
            *self.last.borrow_mut() = Some(ProcessSnapshot {
                arguments: Some(argv),
                started_at: 100,
            });
            Ok(pid)
        }

        fn snapshot(&self, _pid: u32) -> Option<ProcessSnapshot> {
            if let Some(snapshot) = self.snapshots.borrow_mut().pop_front() {
                *self.last.borrow_mut() = snapshot.clone();
                snapshot
            } else {
                self.last.borrow().clone()
            }
        }

        fn signal_verified(
            &self,
            state: &MountState,
            windows: bool,
            force: bool,
        ) -> Result<bool, String> {
            let verified = self.last.borrow().as_ref().is_some_and(|snapshot| {
                start_time_matches(state, snapshot)
                    && snapshot
                        .arguments
                        .as_ref()
                        .is_some_and(|arguments| argv_matches_state(arguments, state, windows))
            });
            if !verified {
                return Ok(false);
            }
            self.signals
                .borrow_mut()
                .push(if force { "kill" } else { "term" });
            *self.last.borrow_mut() = None;
            self.snapshots.borrow_mut().clear();
            Ok(true)
        }
    }

    struct FakeRc {
        pid: Result<u32, String>,
        quit_calls: RefCell<usize>,
    }

    impl RcControl for FakeRc {
        fn process_id(&self, _state: &MountState) -> Result<u32, String> {
            self.pid.clone()
        }

        fn quit(&self, _state: &MountState) -> Result<(), String> {
            *self.quit_calls.borrow_mut() += 1;
            Ok(())
        }
    }

    struct FakeMountpoint {
        ready: RefCell<bool>,
    }

    #[derive(Default)]
    struct DirectoryMountpoint {
        observations: RefCell<VecDeque<PathBuf>>,
    }

    impl MountpointControl for DirectoryMountpoint {
        fn prepare(&self, path: &Path) -> Result<(), MountpointError> {
            fs::create_dir_all(path).unwrap();
            Ok(())
        }

        fn is_ready(&self, path: &Path) -> bool {
            path.is_dir()
        }

        fn is_unmounted(&self, path: &Path) -> bool {
            !self.is_ready(path)
        }

        fn open_directory_root(
            &self,
            state: &MountState,
            _: &str,
            _: &str,
        ) -> std::io::Result<MountedRoot> {
            let observed = self.observations.borrow_mut().pop_front();
            crate::mounted_directory::open_test_directory(
                observed.as_deref().unwrap_or(&state.mountpoint),
            )
        }
    }

    struct PanicRc;

    impl RcControl for PanicRc {
        fn process_id(&self, _state: &MountState) -> Result<u32, String> {
            panic!("RC must not be queried when local evidence is conclusive")
        }

        fn quit(&self, _state: &MountState) -> Result<(), String> {
            unreachable!()
        }
    }

    impl MountpointControl for FakeMountpoint {
        fn prepare(&self, _path: &Path) -> Result<(), MountpointError> {
            Ok(())
        }

        fn is_ready(&self, _path: &Path) -> bool {
            *self.ready.borrow()
        }
    }

    fn paths(root: &Path) -> AppPaths {
        AppPaths {
            config_dir: root.join("config"),
            cache_dir: root.join("cache"),
            state_dir: root.join("state"),
            data_dir: root.join("data"),
        }
    }

    fn server() -> ServerConfig {
        ServerConfig {
            id: "alpha".into(),
            name: "Alpha".into(),
            ..ServerConfig::default()
        }
    }

    fn state(root: &Path, arguments: Option<Vec<String>>) -> (MountState, ProcessSnapshot) {
        let state = MountState {
            pid: 42,
            server_id: "alpha".into(),
            remote: "alpha:".into(),
            mountpoint: root.join("mnt"),
            log: root.join("state/alpha.log"),
            rc_addr: "127.0.0.1:1234".into(),
            rc_user: "mountmate".into(),
            rc_pass: "secret".into(),
            phase: MountPhase::Mounted,
            process_started_at: Some(100),
            rclone: PathBuf::from("rclone"),
            mount_backend: crate::MountBackend::Fuse,
            mount_identity: None,
        };
        (
            state,
            ProcessSnapshot {
                arguments,
                started_at: 100,
            },
        )
    }

    fn matching_arguments(root: &Path) -> Vec<String> {
        vec![
            "rclone".into(),
            "--rc".into(),
            "mount".into(),
            "alpha:".into(),
            root.join("mnt").display().to_string(),
            "--log-file".into(),
            root.join("state/alpha.log").display().to_string(),
        ]
    }

    fn options() -> RuntimeOptions {
        RuntimeOptions {
            ready_timeout: Duration::from_millis(1),
            ready_stable_for: Duration::ZERO,
            poll_interval: Duration::from_millis(1),
            stop_timeout: Duration::from_millis(1),
        }
    }

    #[test]
    fn mount_persists_starting_then_mounted_state() {
        let temp = tempdir().unwrap();
        let paths = paths(temp.path());
        let args = matching_arguments(temp.path());
        let (_, snapshot) = state(temp.path(), Some(args));
        let processes = FakeProcesses::new([Some(snapshot.clone()), Some(snapshot)]);
        let rc = FakeRc {
            pid: Ok(42),
            quit_calls: RefCell::new(0),
        };
        let mountpoint = FakeMountpoint {
            ready: RefCell::new(true),
        };
        let runtime =
            MountRuntime::new(&paths, &processes, &rc, &mountpoint).with_options(options());

        let mounted = runtime
            .mount(MountRequest {
                server: &server(),
                settings: &Settings::default(),
                rclone: Path::new("rclone"),
                mountpoint: &temp.path().join("mnt"),
                cache_dir: &temp.path().join("cache"),
            })
            .unwrap();

        assert_eq!(mounted.phase, MountPhase::Mounted);
        let saved: MountState = read_json(&paths.state_file("alpha")).unwrap();
        assert_eq!(saved.phase, MountPhase::Mounted);
        assert!(processes.signals.borrow().is_empty());
        let auth_path = paths.rc_htpasswd_file("alpha");
        let auth = fs::read_to_string(&auth_path).unwrap();
        let (username, password_hash) = auth.trim_end().split_once(':').unwrap();
        assert_eq!(username, "mountmate");
        assert!(bcrypt::verify(&saved.rc_pass, password_hash).unwrap());
        let arguments = processes.spawned_arguments.borrow();
        assert!(!arguments.iter().any(|argument| argument == &saved.rc_pass));
        assert!(arguments.windows(2).any(|arguments| {
            arguments == ["--rc-htpasswd", auth_path.to_string_lossy().as_ref()]
        }));
        assert!(!arguments.contains(&"--rc-user".into()));
        assert!(!arguments.contains(&"--rc-pass".into()));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;

            assert_eq!(
                fs::metadata(auth_path).unwrap().permissions().mode() & 0o777,
                0o600
            );
        }
    }

    #[test]
    fn directory_mount_binds_the_live_process_root_and_role_and_leaves_a_replacement_alone() {
        let temp = tempdir().unwrap();
        let paths = paths(temp.path());
        let mut server = server();
        server.host = "storage.example".into();
        server.port = "22".into();
        server.user = "alice".into();
        server.key_file = temp.path().join("key").display().to_string();
        server.remote_path = "/project".into();
        let replace_key = || {
            let key = ssh_key::PrivateKey::from(ssh_key::private::Ed25519Keypair::random(
                &mut rand_core::OsRng,
            ));
            atomic_write(
                Path::new(&server.key_file),
                key.to_openssh(ssh_key::LineEnding::LF).unwrap().as_bytes(),
            )
            .unwrap();
        };
        replace_key();
        let trust = temp.path().join("known_hosts");
        fs::write(&trust, "storage.example ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAILM+rvN+ot98qgEN796jTiQfZfG1KaT0PtFDJ/XFSqti\n").unwrap();
        let access = DirectoryMountConfig::new(&server, &trust, true).unwrap();
        let mnt = temp.path().join("mnt");
        let processes = FakeProcesses::new([]);
        let rc = FakeRc {
            pid: Ok(42),
            quit_calls: RefCell::new(0),
        };
        let mountpoint = DirectoryMountpoint::default();
        let runtime =
            MountRuntime::new(&paths, &processes, &rc, &mountpoint).with_options(options());
        let mount = |runtime: &MountRuntime<'_>, path: &Path| {
            runtime.mount_with_binding(
                MountRequest {
                    server: &server,
                    settings: &Settings::default(),
                    rclone: Path::new("rclone"),
                    mountpoint: path,
                    cache_dir: &temp.path().join(&access.cache_key),
                },
                Some(&access),
            )
        };
        let other_volume = temp.path().join("another-volume");
        fs::create_dir(&other_volume).unwrap();
        assert!(matches!(
            mount(&runtime, &other_volume),
            Err(RuntimeError::MountpointReserved(_))
        ));
        assert_eq!(*processes.spawn_calls.borrow(), 0);
        let timeout_paths = AppPaths {
            state_dir: temp.path().join("timeout-state"),
            ..paths.clone()
        };
        let timed = MountRuntime::new(&timeout_paths, &processes, &rc, &mountpoint).with_options(
            RuntimeOptions {
                ready_timeout: Duration::ZERO,
                ready_stable_for: Duration::from_secs(1),
                ..options()
            },
        );
        let starting = temp.path().join("starting-mount");
        // The initial root opens, then the kernel can no longer verify our source at this mountpoint.
        mountpoint
            .observations
            .borrow_mut()
            .extend([starting.clone(), temp.path().join("unverifiable-source")]);
        assert!(
            matches!(mount(&timed, &starting), Err(RuntimeError::DirectoryStartupCleanup { startup, cleanup, .. })
            if matches!(*startup, RuntimeError::NotReady { .. }) && matches!(*cleanup, RuntimeError::DirectoryRootUnverified))
        );
        assert_eq!(
            timed.load_state(&server.id).unwrap().unwrap().phase,
            MountPhase::Starting
        );
        assert!(timed.directory_config_path(&server.id).exists());
        assert!(timeout_paths.rc_htpasswd_file(&server.id).exists());
        assert_eq!(*rc.quit_calls.borrow(), 0);
        assert!(processes.signals.borrow().is_empty());
        let current = mount(&runtime, &mnt).unwrap();
        let mut argv = vec!["rclone".to_owned()];
        argv.extend(processes.spawned_arguments.borrow().iter().cloned());
        assert_eq!(argv.last().unwrap(), "--read-only");
        let option = |flag: &str| argv.windows(2).find(|args| args[0] == flag).unwrap()[1].as_str();
        let instance = Uuid::parse_str(option("--devname")).unwrap();
        if runtime.platform == MountPlatform::Macos {
            assert_eq!(
                option("--volname"),
                format!(
                    "{} [{:016x}]",
                    server.display_name(),
                    instance.as_u64_pair().0
                )
            );
        } else {
            assert_eq!(option("--volname"), server.display_name());
        }
        let mut snapshot = configparser::ini::Ini::new_cs();
        snapshot.load(&argv[2]).unwrap();
        assert_eq!(
            snapshot.get(server.remote_name(), "skip_links").as_deref(),
            Some("true")
        );
        let root_id = runtime
            .with_directory_mount(&server, &access, &current, |root| {
                assert!(matches!(
                    FileLock::acquire(&paths.mount_lock(&server.id), Duration::ZERO),
                    Err(StorageError::LockTimeout(_))
                ));
                root.identity().clone()
            })
            .unwrap();
        assert_eq!(Some(root_id), current.mount_identity);
        mountpoint
            .observations
            .borrow_mut()
            .extend([mnt.clone(), other_volume.clone()]);
        assert!(matches!(
            runtime.with_directory_mount(&server, &access, &current, |_| panic!("replaced volume")),
            Err(RuntimeError::IdentityUnverified)
        ));
        let live = processes.last.borrow().clone();
        processes
            .snapshots
            .borrow_mut()
            .extend([live.clone(), None]);
        assert!(matches!(
            runtime.with_directory_mount(&server, &access, &current, |_| panic!("exited process")),
            Err(RuntimeError::IdentityUnverified)
        ));
        *processes.last.borrow_mut() = live;
        mountpoint
            .observations
            .borrow_mut()
            .push_back(other_volume.clone());
        assert!(matches!(
            runtime.unmount_current(&server.id, Some(&current)),
            Err(RuntimeError::IdentityUnverified)
        ));
        let mut legacy = current.clone();
        legacy.mount_identity = None;
        runtime.save_state(&legacy).unwrap();
        assert!(matches!(
            runtime.directory_mount(&server, &access),
            Err(RuntimeError::DirectoryRootUnverified)
        ));
        let current_process = processes.last.borrow().clone();
        let mut old_process = current_process.clone().unwrap();
        let old_argv = old_process.arguments.as_mut().unwrap();
        let device_flag = old_argv.iter().position(|arg| arg == "--devname").unwrap();
        old_argv.drain(device_flag..device_flag + 2);
        *processes.last.borrow_mut() = Some(old_process);
        assert!(matches!(
            runtime.directory_mount(&server, &access),
            Err(RuntimeError::DirectoryRemountRequired)
        ));
        *processes.last.borrow_mut() = current_process;
        runtime.save_state(&current).unwrap();
        mountpoint
            .observations
            .borrow_mut()
            .extend([mnt.clone(), other_volume]);
        assert!(runtime.wait_until_ready(&mut legacy, Some(("device", server.display_name()))));
        assert!(legacy.mount_identity.is_none());
        let write = DirectoryMountConfig::new(&server, &trust, false).unwrap();
        assert!(matches!(
            runtime.directory_mount(&server, &write),
            Err(RuntimeError::IdentityUnverified)
        ));
        let other = ServerConfig {
            user: "other".into(),
            ..server.clone()
        };
        let other_access = DirectoryMountConfig::new(&other, &trust, true).unwrap();
        assert!(matches!(
            runtime.directory_mount(&other, &other_access),
            Err(RuntimeError::IdentityUnverified)
        ));
        replace_key();
        let changed = DirectoryMountConfig::new(&server, &trust, true).unwrap();
        assert!(matches!(
            runtime.with_directory_mount(&server, &changed, &current, |_| panic!("changed key")),
            Err(RuntimeError::IdentityUnverified)
        ));
        let saved_args = processes
            .last
            .borrow_mut()
            .as_mut()
            .unwrap()
            .arguments
            .take();
        assert!(matches!(
            runtime.unmount_current(&server.id, Some(&current)),
            Err(RuntimeError::IdentityUnverified)
        ));
        assert_eq!(
            runtime.load_state(&server.id).unwrap().as_ref(),
            Some(&current)
        );
        processes.last.borrow_mut().as_mut().unwrap().arguments = saved_args;
        let mut replacement = current.clone();
        replacement.rc_pass = "replacement".into();
        runtime.save_state(&replacement).unwrap();
        runtime.unmount_current(&server.id, Some(&current)).unwrap();
        assert_eq!(runtime.load_state(&server.id).unwrap(), Some(replacement));
        assert_eq!(*rc.quit_calls.borrow(), 0);
        assert!(processes.signals.borrow().is_empty());
    }

    #[test]
    fn spawn_failure_removes_rc_authentication_file() {
        let temp = tempdir().unwrap();
        let paths = paths(temp.path());
        let processes = FakeProcesses::new([]);
        processes.fail_spawn("injected spawn failure");
        let rc = FakeRc {
            pid: Err("offline".into()),
            quit_calls: RefCell::new(0),
        };
        let mountpoint = FakeMountpoint {
            ready: RefCell::new(false),
        };
        let runtime =
            MountRuntime::new(&paths, &processes, &rc, &mountpoint).with_options(options());

        assert!(matches!(
            runtime.mount(MountRequest {
                server: &server(),
                settings: &Settings::default(),
                rclone: Path::new("rclone"),
                mountpoint: &temp.path().join("mnt"),
                cache_dir: &temp.path().join("cache"),
            }),
            Err(RuntimeError::Process(message)) if message == "injected spawn failure"
        ));
        assert!(!paths.rc_htpasswd_file("alpha").exists());
        assert!(!paths.state_file("alpha").exists());
    }

    #[test]
    fn mount_identity_uses_requested_rclone_during_pre_exec_snapshot_race() {
        let temp = tempdir().unwrap();
        let paths = paths(temp.path());
        let (_, mut pre_exec) = state(
            temp.path(),
            Some(vec!["SSHMountMate".into(), "--mount-all".into()]),
        );
        pre_exec.started_at = 100;
        let (_, mounted) = state(temp.path(), Some(matching_arguments(temp.path())));
        let processes = FakeProcesses::new([Some(pre_exec.clone()), Some(pre_exec), Some(mounted)]);
        let rc = FakeRc {
            pid: Ok(42),
            quit_calls: RefCell::new(0),
        };
        let mountpoint = FakeMountpoint {
            ready: RefCell::new(true),
        };
        // The first readiness snapshot deliberately has pre-exec arguments. Allow
        // scheduler time to reach the next snapshot; this is not a timeout test.
        let runtime =
            MountRuntime::new(&paths, &processes, &rc, &mountpoint).with_options(RuntimeOptions {
                ready_timeout: Duration::from_secs(1),
                ..options()
            });

        let mounted = runtime
            .mount(MountRequest {
                server: &server(),
                settings: &Settings::default(),
                rclone: Path::new("rclone"),
                mountpoint: &temp.path().join("mnt"),
                cache_dir: &temp.path().join("cache"),
            })
            .unwrap();

        assert_eq!(mounted.phase, MountPhase::Mounted);
        assert_eq!(mounted.rclone, Path::new("rclone"));
    }

    #[test]
    fn pid_reuse_is_never_terminated_during_unmount() {
        let temp = tempdir().unwrap();
        let paths = paths(temp.path());
        let (state, snapshot) = state(
            temp.path(),
            Some(vec!["unrelated".into(), "--serve".into()]),
        );
        write_private_json(&paths.state_file("alpha"), &state).unwrap();
        let processes = FakeProcesses::new([Some(snapshot)]);
        let rc = FakeRc {
            pid: Err("offline".into()),
            quit_calls: RefCell::new(0),
        };
        let mountpoint = FakeMountpoint {
            ready: RefCell::new(false),
        };
        let runtime =
            MountRuntime::new(&paths, &processes, &rc, &mountpoint).with_options(options());

        assert!(matches!(
            runtime.unmount("alpha"),
            Err(RuntimeError::PidReused)
        ));
        assert!(processes.signals.borrow().is_empty());
        assert!(!paths.state_file("alpha").exists());
    }

    #[test]
    fn unverifiable_identity_keeps_state_and_process() {
        let temp = tempdir().unwrap();
        let paths = paths(temp.path());
        let (state, snapshot) = state(temp.path(), None);
        write_private_json(&paths.state_file("alpha"), &state).unwrap();
        let processes = FakeProcesses::new([Some(snapshot)]);
        let rc = FakeRc {
            pid: Err("offline".into()),
            quit_calls: RefCell::new(0),
        };
        let mountpoint = FakeMountpoint {
            ready: RefCell::new(true),
        };
        let runtime =
            MountRuntime::new(&paths, &processes, &rc, &mountpoint).with_options(options());

        assert!(matches!(
            runtime.unmount("alpha"),
            Err(RuntimeError::IdentityUnverified)
        ));
        assert!(paths.state_file("alpha").exists());
        assert!(processes.signals.borrow().is_empty());
    }

    #[test]
    fn verified_rc_quits_without_force_killing() {
        let temp = tempdir().unwrap();
        let paths = paths(temp.path());
        let (state, snapshot) = state(temp.path(), Some(matching_arguments(temp.path())));
        write_private_json(&paths.state_file("alpha"), &state).unwrap();
        fs::write(paths.rc_htpasswd_file("alpha"), "mountmate:hash\n").unwrap();
        let processes = FakeProcesses::new([Some(snapshot), None]);
        let rc = FakeRc {
            pid: Ok(42),
            quit_calls: RefCell::new(0),
        };
        let mountpoint = FakeMountpoint {
            ready: RefCell::new(false),
        };
        let runtime =
            MountRuntime::new(&paths, &processes, &rc, &mountpoint).with_options(options());

        runtime.unmount("alpha").unwrap();

        assert_eq!(*rc.quit_calls.borrow(), 1);
        assert!(processes.signals.borrow().is_empty());
        assert!(!paths.state_file("alpha").exists());
        assert!(!paths.rc_htpasswd_file("alpha").exists());
    }

    #[test]
    fn readiness_timeout_stops_only_the_owned_process_and_removes_state() {
        let temp = tempdir().unwrap();
        let paths = paths(temp.path());
        let (_, snapshot) = state(temp.path(), Some(matching_arguments(temp.path())));
        let processes = FakeProcesses::new([Some(snapshot.clone()), Some(snapshot)]);
        let rc = FakeRc {
            pid: Err("offline".into()),
            quit_calls: RefCell::new(0),
        };
        let mountpoint = FakeMountpoint {
            ready: RefCell::new(false),
        };
        let runtime =
            MountRuntime::new(&paths, &processes, &rc, &mountpoint).with_options(options());

        assert!(matches!(
            runtime.mount(MountRequest {
                server: &server(),
                settings: &Settings::default(),
                rclone: Path::new("rclone"),
                mountpoint: &temp.path().join("mnt"),
                cache_dir: &temp.path().join("cache"),
            }),
            Err(RuntimeError::NotReady { .. })
        ));
        assert_eq!(&*processes.signals.borrow(), &["term"]);
        assert!(!paths.state_file("alpha").exists());
        assert!(!paths.rc_htpasswd_file("alpha").exists());
    }

    #[test]
    fn readiness_failure_preserves_state_when_pid_identity_changed() {
        let temp = tempdir().unwrap();
        let paths = paths(temp.path());
        let (_, spawned) = state(temp.path(), Some(matching_arguments(temp.path())));
        let reused = ProcessSnapshot {
            arguments: Some(vec!["unrelated".into(), "--serve".into()]),
            started_at: spawned.started_at,
        };
        let processes = FakeProcesses::new([Some(spawned), Some(reused)]);
        let rc = FakeRc {
            pid: Err("offline".into()),
            quit_calls: RefCell::new(0),
        };
        let mountpoint = FakeMountpoint {
            ready: RefCell::new(false),
        };
        let runtime =
            MountRuntime::new(&paths, &processes, &rc, &mountpoint).with_options(options());

        assert!(matches!(
            runtime.mount(MountRequest {
                server: &server(),
                settings: &Settings::default(),
                rclone: Path::new("rclone"),
                mountpoint: &temp.path().join("mnt"),
                cache_dir: &temp.path().join("cache"),
            }),
            Err(RuntimeError::NotReady { .. })
        ));
        assert!(paths.state_file("alpha").exists());
        assert!(paths.rc_htpasswd_file("alpha").exists());
        assert!(processes.signals.borrow().is_empty());
    }

    #[test]
    fn start_time_mismatch_never_signals_the_reused_pid() {
        let temp = tempdir().unwrap();
        let paths = paths(temp.path());
        let (state, mut snapshot) = state(temp.path(), Some(matching_arguments(temp.path())));
        snapshot.started_at = 101;
        write_private_json(&paths.state_file("alpha"), &state).unwrap();
        let processes = FakeProcesses::new([Some(snapshot)]);
        let rc = FakeRc {
            pid: Ok(42),
            quit_calls: RefCell::new(0),
        };
        let mountpoint = FakeMountpoint {
            ready: RefCell::new(true),
        };
        let runtime =
            MountRuntime::new(&paths, &processes, &rc, &mountpoint).with_options(options());

        assert!(matches!(
            runtime.unmount("alpha"),
            Err(RuntimeError::PidReused)
        ));
        assert!(processes.signals.borrow().is_empty());
        assert_eq!(*rc.quit_calls.borrow(), 0);
    }

    #[test]
    fn live_unverifiable_state_is_not_cleaned_as_stale() {
        let temp = tempdir().unwrap();
        let paths = paths(temp.path());
        let (state, snapshot) = state(temp.path(), None);
        write_private_json(&paths.state_file("alpha"), &state).unwrap();
        let processes = FakeProcesses::new([Some(snapshot)]);
        let rc = FakeRc {
            pid: Err("offline".into()),
            quit_calls: RefCell::new(0),
        };
        let mountpoint = FakeMountpoint {
            ready: RefCell::new(false),
        };
        let runtime =
            MountRuntime::new(&paths, &processes, &rc, &mountpoint).with_options(options());

        assert!(!runtime.cleanup_stale_state("alpha").unwrap());
        assert!(paths.state_file("alpha").exists());
        assert_eq!(runtime.status("alpha").unwrap(), MountStatus::Starting);
    }

    #[test]
    fn stale_state_cleanup_removes_rc_authentication_file() {
        let temp = tempdir().unwrap();
        let paths = paths(temp.path());
        let (state, _) = state(temp.path(), Some(matching_arguments(temp.path())));
        write_private_json(&paths.state_file("alpha"), &state).unwrap();
        fs::write(paths.rc_htpasswd_file("alpha"), "mountmate:hash\n").unwrap();
        let processes = FakeProcesses::new([None]);
        let rc = FakeRc {
            pid: Err("offline".into()),
            quit_calls: RefCell::new(0),
        };
        let mountpoint = FakeMountpoint {
            ready: RefCell::new(false),
        };
        let runtime =
            MountRuntime::new(&paths, &processes, &rc, &mountpoint).with_options(options());

        assert!(runtime.cleanup_stale_state("alpha").unwrap());
        assert!(!paths.state_file("alpha").exists());
        assert!(!paths.rc_htpasswd_file("alpha").exists());
    }

    #[test]
    fn legacy_state_without_rc_authentication_file_remains_cleanable() {
        let temp = tempdir().unwrap();
        let paths = paths(temp.path());
        let (state, _) = state(temp.path(), Some(matching_arguments(temp.path())));
        write_private_json(&paths.state_file("alpha"), &state).unwrap();
        let processes = FakeProcesses::new([None]);
        let rc = FakeRc {
            pid: Err("offline".into()),
            quit_calls: RefCell::new(0),
        };
        let mountpoint = FakeMountpoint {
            ready: RefCell::new(false),
        };
        let runtime =
            MountRuntime::new(&paths, &processes, &rc, &mountpoint).with_options(options());

        runtime.unmount("alpha").unwrap();
        assert!(!paths.state_file("alpha").exists());
        assert!(!paths.rc_htpasswd_file("alpha").exists());
    }

    #[test]
    fn log_tail_returns_only_the_requested_final_lines() {
        let temp = tempdir().unwrap();
        let log = temp.path().join("mount.log");
        fs::write(&log, "one\ntwo\nthree\nfour\n").unwrap();

        assert_eq!(log_tail(&log, 2), "three\nfour");
        assert_eq!(log_tail(&log, 0), "");
    }

    #[test]
    fn mount_error_excludes_previous_attempts_from_retained_log() {
        use std::io::Write;
        let temp = tempfile::tempdir().unwrap();
        let log = temp.path().join("mount.log");
        fs::write(&log, "old attempt: knownhosts: key mismatch\n").unwrap();
        let start = fs::metadata(&log).unwrap().len();
        assert!(log_tail_since(&log, 24, start).is_empty());
        writeln!(
            OpenOptions::new().append(true).open(&log).unwrap(),
            "new attempt: SFTP unexpected EOF"
        )
        .unwrap();
        assert_eq!(
            log_tail_since(&log, 24, start),
            "new attempt: SFTP unexpected EOF"
        );
        assert!(fs::read_to_string(log).unwrap().contains("old attempt"));
    }

    #[test]
    fn only_structured_occupied_drive_preparation_is_retryable() {
        struct RejectedMountpoint(bool);
        impl MountpointControl for RejectedMountpoint {
            fn prepare(&self, path: &Path) -> Result<(), MountpointError> {
                Err(if self.0 {
                    MountpointError::DriveInUse(path.display().to_string())
                } else {
                    MountpointError::WindowsDriveQuery {
                        api: "WNetOpenEnumW",
                        code: 1222,
                    }
                })
            }

            fn is_ready(&self, _path: &Path) -> bool {
                panic!("readiness cannot determine whether preparation failed from occupation")
            }
        }

        let temp = tempdir().unwrap();
        let paths = paths(temp.path());
        let processes = FakeProcesses::new([]);
        for (target, busy, retryable) in [("Z:", true, true), ("Z:", false, false)] {
            let mountpoint = RejectedMountpoint(busy);
            let mut runtime = MountRuntime::new(&paths, &processes, &PanicRc, &mountpoint);
            runtime.windows = true;
            let error = runtime
                .mount(MountRequest {
                    server: &server(),
                    settings: &Settings::default(),
                    rclone: Path::new("rclone"),
                    mountpoint: Path::new(target),
                    cache_dir: &temp.path().join("cache"),
                })
                .unwrap_err();

            assert_eq!(
                matches!(&error, RuntimeError::MountpointReserved(_)),
                retryable
            );
            if !retryable {
                assert!(
                    matches!(error, RuntimeError::InvalidMountpoint { message, .. } if message.contains("WNetOpenEnumW") && message.contains("1222"))
                );
            }
        }
        assert_eq!(*processes.spawn_calls.borrow(), 0);
    }

    #[test]
    fn live_state_reserves_mountpoint_before_spawn() {
        for phase in [MountPhase::Mounted, MountPhase::Starting] {
            let temp = tempdir().unwrap();
            let paths = paths(temp.path());
            let (mut other, snapshot) = state(temp.path(), Some(matching_arguments(temp.path())));
            other.server_id = "beta".into();
            other.phase = phase;
            write_private_json(&paths.state_file("beta"), &other).unwrap();
            let processes =
                FakeProcesses::new([(phase == MountPhase::Mounted).then_some(snapshot)]);
            let owner = (phase == MountPhase::Starting)
                .then(|| FileLock::acquire(&paths.mount_lock("beta"), Duration::ZERO).unwrap());
            let rc = FakeRc {
                pid: Ok(42),
                quit_calls: RefCell::new(0),
            };
            let mountpoint = FakeMountpoint {
                ready: RefCell::new(false),
            };
            let runtime =
                MountRuntime::new(&paths, &processes, &rc, &mountpoint).with_options(options());

            assert!(matches!(
                runtime.mount(MountRequest {
                    server: &server(),
                    settings: &Settings::default(),
                    rclone: Path::new("rclone"),
                    mountpoint: &temp.path().join("mnt"),
                    cache_dir: &temp.path().join("cache"),
                }),
                Err(RuntimeError::MountpointReserved(_))
            ));
            assert_eq!(*processes.spawn_calls.borrow(), 0);
            drop(owner);
            if phase == MountPhase::Starting {
                assert!(!runtime.mountpoint_reserved_by_other("alpha", &other.mountpoint));
                assert!(runtime.cleanup_stale_state("beta").unwrap());
            }
        }
    }

    #[test]
    fn status_skips_rc_when_process_and_mountpoint_are_conclusive() {
        let temp = tempdir().unwrap();
        let paths = paths(temp.path());
        let (state, snapshot) = state(temp.path(), Some(matching_arguments(temp.path())));
        write_private_json(&paths.state_file("alpha"), &state).unwrap();
        let processes = FakeProcesses::new([Some(snapshot)]);
        let mountpoint = FakeMountpoint {
            ready: RefCell::new(true),
        };
        let runtime = MountRuntime::new(&paths, &processes, &PanicRc, &mountpoint);

        assert_eq!(runtime.status("alpha").unwrap(), MountStatus::Mounted);
        assert_eq!(
            runtime.observe("alpha").unwrap(),
            (MountStatus::Mounted, Some(state.mountpoint))
        );
        assert_eq!(
            runtime.observe("missing").unwrap(),
            (MountStatus::Unmounted, None)
        );
    }
}
