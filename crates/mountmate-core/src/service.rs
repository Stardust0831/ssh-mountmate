use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

#[cfg(windows)]
use std::os::windows::process::CommandExt;

use thiserror::Error;

use crate::capacity::{CapacityError, CapacityInfo, mounted_capacity, session_capacity};
use crate::connection::{ConnectionSource, SshImportPlan, plan_ssh_imports};
use crate::credential::{CredentialError, SystemCredentialStore, hydrate_server_from_system};
use crate::host_key::{HostKeyReview, discover_host_keys};
use crate::interactive_ssh::{InteractiveSshError, InteractiveSshSession};
use crate::mountpoint::{HOME_MOUNTPOINT_VALUE, MountpointAllocator, SystemMountpointProbe};
use crate::paths::AppPaths;
use crate::process::MountStatus;
use crate::rc::{HttpRcClient, RcError, RefreshResult};
use crate::rclone::{
    DirectoryMountConfig, RcloneConfigError, RcloneRemote, clear_rclone_remote_secrets,
    native_server_needs_ssh_defaults, native_server_with_defaults, normalize_explorer_refresh_path,
    normalize_refresh_relative_path, write_rclone_remote,
};
use crate::rclone_binary::{RcloneBinaryError, resolve_rclone};
use crate::runtime::{
    HttpRcControl, MountRequest, MountRuntime, RuntimeError, SystemMountpointControl,
    SystemProcessControl,
};
use crate::ssh::{
    ResolvedSshConfig, SshError, known_hosts_marker, list_ssh_config_hosts, resolve_ssh_config,
    select_known_hosts_for_marker,
};
use crate::storage::{StorageError, read_json};
use crate::transfer::TransferSnapshot;
use crate::{AuthMethod, ConnectionMethod, MountState, ServerConfig, Settings};

#[derive(Debug, Error)]
pub enum ServiceError {
    #[error("SSH host key confirmation required for {}:{} (changed: {}). Open SSH MountMate to review the server fingerprint before mounting.", .0.host(), .0.port(), .0.changed())]
    HostKeyConfirmation(Box<HostKeyReview>),
    #[error("Could not read the SSH server fingerprint for {host}:{port}: {detail}")]
    HostKeyProbe {
        host: String,
        port: String,
        detail: String,
    },
    #[error("rclone was not found in the application bundle, managed directory, or PATH")]
    RcloneMissing,
    #[error(transparent)]
    RcloneBinary(#[from] RcloneBinaryError),
    #[error(transparent)]
    RcloneConfig(#[from] RcloneConfigError),
    #[error(transparent)]
    Rc(#[from] RcError),
    #[error(transparent)]
    Ssh(#[from] SshError),
    #[error(transparent)]
    Runtime(#[from] RuntimeError),
    #[error(transparent)]
    Storage(#[from] StorageError),
    #[error(transparent)]
    Capacity(#[from] CapacityError),
    #[error(transparent)]
    Credential(#[from] CredentialError),
    #[error(transparent)]
    InteractiveSsh(#[from] InteractiveSshError),
    #[error("rclone obscure failed: {0}")]
    Obscure(String),
    #[error("the selected path is not inside an active SSH MountMate mount: {0}")]
    PathOutsideMount(String),
}

#[derive(Debug, Clone)]
pub struct MountService {
    paths: AppPaths,
    app_root: PathBuf,
}

impl MountService {
    pub fn new(paths: AppPaths, app_root: PathBuf) -> Self {
        Self { paths, app_root }
    }

    pub fn discover() -> Self {
        let app_root = std::env::current_exe()
            .ok()
            .map(|path| crate::rclone_binary::application_root(&path))
            .unwrap_or_else(|| PathBuf::from("."));
        Self::new(AppPaths::discover(), app_root)
    }

    pub fn mount(
        &self,
        server: &ServerConfig,
        settings: &Settings,
    ) -> Result<MountState, ServiceError> {
        self.mount_with_access(server, settings, None)
    }

    /// Mount just the exact saved SAI mapping selected by the authorization client.
    pub fn mount_directory(
        &self,
        server: &ServerConfig,
        settings: &Settings,
        read_only: bool,
    ) -> Result<MountState, ServiceError> {
        self.mount_with_access(server, settings, Some(read_only))
    }

    /// Return only a verified, ready incarnation with the original endpoint, key,
    /// remote path and access mode. Never treat a mismatched active mount as free.
    pub fn observed_directory(
        &self,
        server: &ServerConfig,
        read_only: bool,
    ) -> Result<Option<MountState>, ServiceError> {
        let binding = self.directory_config(server, read_only)?;
        self.with_runtime(|runtime| Ok(runtime.directory_mount(server, &binding)?))
    }

    /// Keep ordinary unmount/remount operations serialized with the final directory open.
    pub fn with_directory_mount<T>(
        &self,
        server: &ServerConfig,
        read_only: bool,
        expected: &MountState,
        action: impl FnOnce(&crate::mounted_directory::MountedRoot) -> T,
    ) -> Result<T, ServiceError> {
        let binding = self.directory_config(server, read_only)?;
        self.with_runtime(|runtime| {
            Ok(runtime.with_directory_mount(server, &binding, expected, action)?)
        })
    }

    pub fn unmount_directory_if_current(&self, mounted: &MountState) -> Result<(), ServiceError> {
        self.with_runtime(|runtime| Ok(runtime.unmount_current(&mounted.server_id, Some(mounted))?))
    }

    fn directory_config(
        &self,
        server: &ServerConfig,
        read_only: bool,
    ) -> Result<DirectoryMountConfig, ServiceError> {
        if !is_native_directory_profile(server, &self.paths) {
            return Err(RuntimeError::IdentityUnverified.into());
        }
        let default = directories::BaseDirs::new().map(|d| d.home_dir().join(".ssh/known_hosts"));
        let path = select_known_hosts_for_marker(
            Some(&self.paths.known_hosts()),
            None,
            default.as_deref().unwrap_or(Path::new("")),
            &known_hosts_marker(&server.host, &server.port),
        )
        .ok_or(RcloneConfigError::MissingHostKeyBinding)?;
        Ok(DirectoryMountConfig::new(server, &path, read_only)?)
    }

    fn mount_with_access(
        &self,
        server: &ServerConfig,
        settings: &Settings,
        read_only: Option<bool>,
    ) -> Result<MountState, ServiceError> {
        let external_ssh = self.interactive_ssh_arguments(server)?;
        let rclone = resolve_rclone(&self.paths, &self.app_root, None)?
            .ok_or(ServiceError::RcloneMissing)?;
        let mut cache_dir = if settings.cache_root.as_os_str().is_empty() {
            self.paths.mount_cache_dir(server.remote_name())
        } else {
            expand_home_path(&settings.cache_root).join(server.remote_name())
        };
        let (prepared_server, effective_server, trusted_hosts, binding) =
            if let Some(read_only) = read_only {
                // This entry uses the existing enrolled identity and trust record;
                // it must not trigger key enrollment, trust discovery or a transport fallback.
                let binding = self.directory_config(server, read_only)?;
                (server.clone(), server.clone(), None, Some(binding))
            } else {
                let prepared = self.prepare_server_credentials(server)?;
                let (effective, trust) = self.ensure_remote(&prepared, external_ssh.as_deref())?;
                // An explicit reconnect lets rclone resume its own interrupted writes.
                // Links always start from the authorized cache in the branch above.
                let binding = if is_native_directory_profile(&effective, &self.paths)
                    && !legacy_cache_needs_recovery(&cache_dir).unwrap_or(true)
                {
                    Some(DirectoryMountConfig::new(
                        &effective,
                        trust
                            .as_deref()
                            .ok_or(RcloneConfigError::MissingHostKeyBinding)?,
                        false,
                    )?)
                } else {
                    None
                };
                (prepared, effective, trust, binding)
            };

        let home = directories::BaseDirs::new()
            .map(|directories| directories.home_dir().to_owned())
            .unwrap_or_else(|| PathBuf::from("."));
        let probe = SystemMountpointProbe;
        let mut allocator = MountpointAllocator::new(home, cfg!(windows), &probe);
        self.reserve_recorded_mountpoints(&mut allocator, &server.id);
        let retry_automatic = matches!(server.mountpoint.trim(), "" | HOME_MOUNTPOINT_VALUE)
            || server.mountpoint.eq_ignore_ascii_case("auto");
        if let Some(binding) = &binding {
            cache_dir.push(&binding.cache_key);
        }

        let result = self.with_runtime(|runtime| {
            loop {
                let mountpoint = allocator.resolve(&prepared_server).map_err(|error| {
                    RuntimeError::InvalidMountpoint {
                        path: PathBuf::from(&server.mountpoint),
                        message: error.to_string(),
                    }
                })?;
                match runtime.mount_with_binding(
                    MountRequest {
                        server: &prepared_server,
                        settings,
                        rclone: &rclone.path,
                        mountpoint: &mountpoint,
                        cache_dir: &cache_dir,
                    },
                    binding.as_ref(),
                ) {
                    Err(RuntimeError::MountpointReserved(_)) if retry_automatic => continue,
                    result => return result.map_err(ServiceError::from),
                }
            }
        });
        self.finish_secret_use(server, &result)?;
        if read_only.is_none()
            && effective_server.connection_method == ConnectionMethod::Native
            && matches!(&result, Err(ServiceError::Runtime(RuntimeError::NotReady { tail, .. })) if host_key_mismatch(tail))
        {
            let review = self.review_host_key(
                &effective_server,
                trusted_hosts.as_deref(),
                Path::new("ssh"),
                Path::new("ssh-keyscan"),
            )?;
            if !review.matches_previous() {
                return Err(ServiceError::HostKeyConfirmation(Box::new(review)));
            }
        }
        result
    }

    pub fn unmount(&self, server_id: &str) -> Result<(), ServiceError> {
        self.with_runtime(|runtime| runtime.unmount(server_id).map_err(ServiceError::from))
    }

    pub fn status(&self, server_id: &str) -> Result<MountStatus, ServiceError> {
        self.with_runtime(|runtime| runtime.status(server_id).map_err(ServiceError::from))
    }

    pub fn observe(&self, server_id: &str) -> Result<(MountStatus, Option<PathBuf>), ServiceError> {
        self.with_runtime(|runtime| runtime.observe(server_id).map_err(ServiceError::from))
    }

    pub fn transfer_snapshot(&self, server_id: &str) -> Result<TransferSnapshot, ServiceError> {
        let state: MountState = read_json(&self.paths.state_file(server_id))?;
        Ok(HttpRcClient::with_credentials(
            &state.rc_addr,
            &state.rc_user,
            &state.rc_pass,
            Duration::from_millis(750),
        )?
        .transfer_snapshot()?)
    }

    pub fn capacity(&self, server: &ServerConfig) -> Result<Option<CapacityInfo>, ServiceError> {
        if self.status(&server.id)? != MountStatus::Mounted {
            return Ok(None);
        }
        let state: MountState = read_json(&self.paths.state_file(&server.id))?;
        // Only native SFTP can run quota commands on the existing SSH client.
        // rclone's external-SSH backend starts extra processes/sessions for
        // About; retain the direct command path for OpenSSH/shared transports.
        if server.connection_method == ConnectionMethod::Native
            && let Ok(Some(capacity)) = session_capacity(&state)
        {
            return Ok(Some(capacity));
        }
        // Older or unavailable RC backends retain the existing fallback path.
        let external_ssh = self.interactive_ssh_arguments(server)?;
        let prepared_server = self.prepare_server_credentials(server)?;
        self.ensure_remote(&prepared_server, external_ssh.as_deref())?;
        let result = mounted_capacity(
            &prepared_server,
            &state,
            &self.paths.rclone_config(),
            external_ssh.as_deref(),
        )
        .map_err(ServiceError::from);
        self.finish_secret_use(server, &result)?;
        result
    }

    pub fn refresh(
        &self,
        server_id: &str,
        relative_dir: &str,
        recursive: bool,
    ) -> Result<RefreshResult, ServiceError> {
        let state: MountState = read_json(&self.paths.state_file(server_id))?;
        Ok(HttpRcClient::with_credentials(
            &state.rc_addr,
            &state.rc_user,
            &state.rc_pass,
            Duration::from_secs(3),
        )?
        .refresh_remote(
            &state.remote,
            &normalize_refresh_relative_path(relative_dir),
            recursive,
        )?)
    }

    pub fn refresh_path(
        &self,
        servers: &[ServerConfig],
        local_path: &str,
    ) -> Result<RefreshResult, ServiceError> {
        for server in servers {
            let state_file = self.paths.state_file(&server.id);
            if !state_file.exists() {
                continue;
            }
            let state: MountState = match read_json(&state_file) {
                Ok(state) => state,
                Err(_) => continue,
            };
            let Some(relative_dir) = relative_refresh_dir(
                local_path,
                &state.mountpoint.to_string_lossy(),
                cfg!(windows),
            ) else {
                continue;
            };
            return Ok(HttpRcClient::with_credentials(
                &state.rc_addr,
                &state.rc_user,
                &state.rc_pass,
                Duration::from_secs(3),
            )?
            .refresh_remote(&state.remote, &relative_dir, false)?);
        }
        Err(ServiceError::PathOutsideMount(local_path.into()))
    }

    pub fn obscure_secret(&self, secret: &str) -> Result<String, ServiceError> {
        if secret.is_empty() {
            return Err(ServiceError::Obscure("secret is empty".into()));
        }
        let rclone = resolve_rclone(&self.paths, &self.app_root, None)?
            .ok_or(ServiceError::RcloneMissing)?;
        let mut command = Command::new(&rclone.path);
        command
            .args(["obscure", "-"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        #[cfg(windows)]
        command.creation_flags(0x0800_0000);
        let mut child = command
            .spawn()
            .map_err(|error| ServiceError::Obscure(error.to_string()))?;
        child
            .stdin
            .take()
            .ok_or_else(|| ServiceError::Obscure("rclone stdin was unavailable".into()))?
            .write_all(secret.as_bytes())
            .map_err(|error| ServiceError::Obscure(error.to_string()))?;
        let output = child
            .wait_with_output()
            .map_err(|error| ServiceError::Obscure(error.to_string()))?;
        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr).trim().to_owned();
            return Err(ServiceError::Obscure(if stderr.is_empty() {
                format!("process exited with {}", output.status)
            } else {
                stderr
            }));
        }
        let obscured = String::from_utf8(output.stdout)
            .map_err(|error| ServiceError::Obscure(error.to_string()))?
            .trim()
            .to_owned();
        if obscured.is_empty() {
            Err(ServiceError::Obscure(
                "rclone returned an empty value".into(),
            ))
        } else {
            Ok(obscured)
        }
    }

    pub fn reveal_secret(&self, obscured: &str) -> Result<String, ServiceError> {
        if obscured.is_empty() {
            return Err(ServiceError::Obscure("obscured secret is empty".into()));
        }
        let rclone = resolve_rclone(&self.paths, &self.app_root, None)?
            .ok_or(ServiceError::RcloneMissing)?;
        let mut command = Command::new(&rclone.path);
        command
            .args(["reveal", "--"])
            .arg(obscured)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        #[cfg(windows)]
        command.creation_flags(0x0800_0000);
        let output = command
            .output()
            .map_err(|error| ServiceError::Obscure(error.to_string()))?;
        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr).trim().to_owned();
            return Err(ServiceError::Obscure(if stderr.is_empty() {
                format!("process exited with {}", output.status)
            } else {
                stderr
            }));
        }
        let plaintext = String::from_utf8(output.stdout)
            .map_err(|error| ServiceError::Obscure(error.to_string()))?
            .trim_end_matches(['\r', '\n'])
            .to_owned();
        if plaintext.is_empty() {
            Err(ServiceError::Obscure(
                "rclone returned an empty revealed value".into(),
            ))
        } else {
            Ok(plaintext)
        }
    }

    pub fn ssh_import_plan(
        &self,
        config_path: &Path,
        existing: &[ServerConfig],
        protected_ids: &std::collections::HashSet<String>,
    ) -> Result<SshImportPlan, ServiceError> {
        let entries = list_ssh_config_hosts(config_path)?;
        let mut seen = std::collections::HashSet::new();
        let imports = entries
            .into_iter()
            .filter(|entry| seen.insert(entry.host.to_ascii_lowercase()))
            .map(|entry| {
                let host_alias = entry.host;
                let server = resolve_ssh_config(Path::new("ssh"), &host_alias, Some(config_path))
                    .map_err(|error| error.to_string())
                    .and_then(|resolved| {
                        imported_ssh_server(&host_alias, config_path, &resolved, cfg!(windows))
                    });
                (host_alias, server)
            })
            .collect();
        Ok(plan_ssh_imports(imports, existing, protected_ids))
    }

    fn ensure_remote(
        &self,
        server: &ServerConfig,
        external_ssh_arguments: Option<&[String]>,
    ) -> Result<(ServerConfig, Option<PathBuf>), ServiceError> {
        let resolved = if native_server_needs_ssh_defaults(server) {
            let config_value = if !server.ssh_config_path.trim().is_empty() {
                &server.ssh_config_path
            } else {
                &server.managed_ssh_config_path
            };
            let config = (!config_value.trim().is_empty())
                .then(|| expand_home_path(Path::new(config_value)));
            Some(resolve_ssh_config(
                Path::new("ssh"),
                &server.host_alias,
                config.as_deref(),
            )?)
        } else {
            None
        };
        let server = native_server_with_defaults(server, resolved.as_ref())?;
        let known_hosts = if server.connection_method != ConnectionMethod::Native {
            None
        } else {
            self.known_hosts_for(&server, resolved.as_ref())?
        };
        // Reuse approved keys without a separate network probe. rclone checks
        // the actual handshake before authentication; failed validation below
        // triggers discovery and the confirmation dialog.
        let mut remote = RcloneRemote::for_server_with_external_ssh(
            &server,
            resolved.as_ref(),
            known_hosts.as_deref(),
            cfg!(windows),
            external_ssh_arguments,
        )?;
        if cfg!(windows) && server.connection_method != ConnectionMethod::Native {
            let executable =
                std::env::current_exe().map_err(|error| RcloneConfigError::InvalidConfig {
                    path: PathBuf::from("SSHMountMate.exe"),
                    message: error.to_string(),
                })?;
            remote.wrap_external_ssh(&executable, true)?;
        }
        write_rclone_remote(&self.paths, &remote)?;
        Ok((server.into_owned(), known_hosts))
    }

    fn interactive_ssh_arguments(
        &self,
        server: &ServerConfig,
    ) -> Result<Option<Vec<String>>, ServiceError> {
        if server.connection_method != ConnectionMethod::Interactive {
            return Ok(None);
        }
        let session = InteractiveSshSession::for_server(&self.paths, &self.app_root, server)?;
        if !session.is_ready() {
            return Err(InteractiveSshError::SessionMissing.into());
        }
        Ok(Some(session.verified_connector_arguments()?.to_vec()))
    }

    fn hydrate_server_credentials(
        &self,
        server: &ServerConfig,
    ) -> Result<ServerConfig, ServiceError> {
        if server.password_credential.is_empty() && server.key_pass_credential.is_empty() {
            return Ok(server.clone());
        }
        hydrate_server_from_system(server, &SystemCredentialStore, |secret| {
            self.obscure_secret(secret)
                .map_err(|error| CredentialError::Obscure(error.to_string()))
        })
        .map_err(ServiceError::from)
    }

    fn prepare_server_credentials(
        &self,
        server: &ServerConfig,
    ) -> Result<ServerConfig, ServiceError> {
        if server.connection_method == ConnectionMethod::Native {
            self.hydrate_server_credentials(server)
        } else {
            Ok(server.clone())
        }
    }

    fn finish_secret_use<T>(
        &self,
        server: &ServerConfig,
        operation: &Result<T, ServiceError>,
    ) -> Result<(), ServiceError> {
        if server.password_credential.is_empty() && server.key_pass_credential.is_empty() {
            return Ok(());
        }
        if let Err(cleanup_error) = clear_rclone_remote_secrets(&self.paths, server.remote_name()) {
            if operation.is_ok() {
                let _ = self.unmount(&server.id);
            }
            return Err(cleanup_error.into());
        }
        Ok(())
    }

    fn known_hosts_for(
        &self,
        server: &ServerConfig,
        resolved: Option<&ResolvedSshConfig>,
    ) -> Result<Option<PathBuf>, ServiceError> {
        let default = directories::BaseDirs::new()
            .map(|directories| directories.home_dir().join(".ssh/known_hosts"))
            .unwrap_or_else(|| PathBuf::from(".ssh/known_hosts"));
        self.known_hosts_for_with_tools(
            server,
            resolved,
            &default,
            Path::new("ssh"),
            Path::new("ssh-keyscan"),
        )
    }

    fn known_hosts_for_with_tools(
        &self,
        server: &ServerConfig,
        resolved: Option<&ResolvedSshConfig>,
        default: &Path,
        ssh: &Path,
        keyscan: &Path,
    ) -> Result<Option<PathBuf>, ServiceError> {
        let fallback = || fallback_known_hosts(&self.paths, resolved, default, server, ssh);
        // Honor an existing host-key binding before scanning. Otherwise a
        // fresh app profile silently replaces OpenSSH's trusted key with the
        // key currently offered by the network endpoint.
        if let Some(path) = fallback() {
            return Ok(Some(path));
        }
        let review = self.review_host_key(server, None, ssh, keyscan)?;
        // Another mapping may have been confirmed while discovery was running.
        if let Some(path) = fallback() {
            return Ok(Some(path));
        }
        Err(ServiceError::HostKeyConfirmation(Box::new(review)))
    }

    fn review_host_key(
        &self,
        server: &ServerConfig,
        source: Option<&Path>,
        ssh: &Path,
        keyscan: &Path,
    ) -> Result<HostKeyReview, ServiceError> {
        let keys = discover_host_keys(&self.paths, keyscan, ssh, &server.host, &server.port)
            .map_err(|error| match error {
                SshError::InvalidHost(_) | SshError::InvalidPort(_) => ServiceError::Ssh(error),
                _ => ServiceError::HostKeyProbe {
                    host: server.host.clone(),
                    port: server.port.clone(),
                    detail: error.to_string(),
                },
            })?;
        Ok(HostKeyReview::new(
            &self.paths,
            &server.host,
            &server.port,
            keys,
            source,
        )?)
    }

    pub fn confirm_host_key(&self, review: &HostKeyReview) -> Result<(), ServiceError> {
        Ok(review.confirm(&self.paths)?)
    }

    pub fn host_key_is_confirmed(&self, review: &HostKeyReview) -> bool {
        review.is_confirmed(&self.paths)
    }

    fn reserve_recorded_mountpoints(
        &self,
        allocator: &mut MountpointAllocator<'_>,
        server_id: &str,
    ) {
        let Ok(entries) = fs::read_dir(&self.paths.state_dir) else {
            return;
        };
        for path in entries.flatten().map(|entry| entry.path()) {
            if path.extension().and_then(|value| value.to_str()) != Some("json") {
                continue;
            }
            if let Ok(state) = read_json::<MountState>(&path)
                && state.server_id != server_id
            {
                allocator.reserve(&state.mountpoint);
            }
        }
    }

    fn with_runtime<T>(&self, action: impl FnOnce(MountRuntime<'_>) -> T) -> T {
        let processes = SystemProcessControl;
        let rc = HttpRcControl::new(Duration::from_millis(250));
        let mountpoints = SystemMountpointControl;
        action(MountRuntime::new(
            &self.paths,
            &processes,
            &rc,
            &mountpoints,
        ))
    }
}

fn is_native_directory_profile(server: &ServerConfig, paths: &AppPaths) -> bool {
    server.source == ConnectionSource::SaiCluster.as_str()
        && server.connection_method == ConnectionMethod::Native
        && server.auth == AuthMethod::Key
        && !server.host.is_empty()
        && !server.user.is_empty()
        && Path::new(&server.key_file).is_absolute()
        && Path::new(&server.key_file).starts_with(paths.data_dir.join("sai-keys"))
        && server.key_pass_credential.is_empty()
        && server.key_pass_obscured.is_empty()
        && server.password_credential.is_empty()
        && server.password_obscured.is_empty()
        && !server.ssh_config_managed
        && server.mode == "manual"
        && !server.id.is_empty()
        && server.remote_path.starts_with('/')
}

/// rclone persists its in-memory upload queue in the Dirty flag of vfsMeta items.
/// Leave unknown metadata to the same normal rclone reconnect that owned it.
fn legacy_cache_needs_recovery(cache_dir: &Path) -> std::io::Result<bool> {
    #[derive(serde::Deserialize)]
    struct CachedFile {
        #[serde(rename = "Dirty")]
        dirty: bool,
    }
    let root = cache_dir.join("vfsMeta");
    match fs::symlink_metadata(&root) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Ok(meta) if meta.is_dir() => {}
        _ => return Ok(true),
    }
    let mut directories = vec![root];
    while let Some(directory) = directories.pop() {
        for entry in fs::read_dir(directory)? {
            let entry = entry?;
            let kind = entry.file_type()?;
            if kind.is_dir() {
                directories.push(entry.path());
            } else if kind.is_file() {
                let reader = std::io::BufReader::new(fs::File::open(entry.path())?);
                if serde_json::from_reader::<_, CachedFile>(reader).map_or(true, |item| item.dirty)
                {
                    return Ok(true);
                }
            } else {
                return Ok(true);
            }
        }
    }
    Ok(false)
}

pub fn relative_refresh_dir(requested: &str, mountpoint: &str, windows: bool) -> Option<String> {
    let normalize = |value: &str| {
        normalize_explorer_refresh_path(value, windows)
            .replace('\\', "/")
            .trim_end_matches('/')
            .to_owned()
    };
    let requested_normalized = normalize(requested);
    let mountpoint_normalized = normalize(mountpoint);
    if requested_normalized.is_empty() || mountpoint_normalized.is_empty() {
        return None;
    }
    let equal = if windows {
        requested_normalized.eq_ignore_ascii_case(&mountpoint_normalized)
    } else {
        requested_normalized == mountpoint_normalized
    };
    if equal {
        return Some(String::new());
    }
    let prefix = format!("{mountpoint_normalized}/");
    let relative = if windows {
        requested_normalized.get(prefix.len()..).filter(|_| {
            requested_normalized
                .get(..prefix.len())
                .is_some_and(|candidate| candidate.eq_ignore_ascii_case(&prefix))
        })
    } else {
        requested_normalized.strip_prefix(&prefix)
    }?;
    Some(normalize_refresh_relative_path(relative))
}

fn host_key_mismatch(detail: &str) -> bool {
    let detail = detail.to_ascii_lowercase();
    detail.contains("knownhosts: key mismatch")
        || detail.contains("knownhosts: key is unknown")
        || detail.contains("no common algorithm for host key")
        || detail.contains("host key mismatch")
        || detail.contains("remote host identification has changed")
}

fn imported_ssh_server(
    host_alias: &str,
    config_path: &Path,
    resolved: &ResolvedSshConfig,
    _windows: bool,
) -> Result<ServerConfig, String> {
    let host = resolved.first("hostname", host_alias).trim();
    let user = resolved.first("user", "").trim();
    let port = crate::model::normalize_port(resolved.first("port", "22"))
        .ok_or_else(|| "invalid SSH port".to_owned())?;
    if host.is_empty() || user.is_empty() {
        return Err("missing HostName or User".into());
    }
    // An imported SSH config is authoritative. OpenSSH is the only transport
    // that preserves Include, Match, ProxyJump, agent and certificate rules.
    // Users can still choose another method explicitly after import.
    let connection_method = ConnectionMethod::Openssh;
    Ok(ServerConfig {
        name: host_alias.into(),
        mode: "ssh_config".into(),
        source: "ssh_config".into(),
        host_alias: host_alias.into(),
        host: host.into(),
        user: user.into(),
        port,
        auth: crate::AuthMethod::Key,
        key_file: resolved
            .first_existing_path("identityfile")
            .map_or_else(String::new, |path| path.display().to_string()),
        connection_method,
        ssh_config_path: config_path.display().to_string(),
        ..ServerConfig::default()
    })
}

fn fallback_known_hosts(
    paths: &AppPaths,
    resolved: Option<&ResolvedSshConfig>,
    default: &Path,
    server: &ServerConfig,
    ssh: &Path,
) -> Option<PathBuf> {
    let marker = known_hosts_marker(&server.host, &server.port);
    if let Some(path) =
        select_known_hosts_for_marker(Some(&paths.known_hosts()), resolved, default, &marker)
    {
        return Some(path);
    }
    // Complete imports no longer need their source to resolve the target.
    // Consult it only as a last-resort source of trust files, never to replace
    // the saved host, user, port, or authentication settings.
    let imported = server.mode == "ssh_config"
        || matches!(server.source.as_str(), "ssh_config" | "ssh_config_batch");
    if resolved.is_some() || (!imported && !server.ssh_config_managed) {
        return None;
    }
    let config_value = if !server.ssh_config_path.trim().is_empty() {
        &server.ssh_config_path
    } else {
        &server.managed_ssh_config_path
    };
    let config =
        (!config_value.trim().is_empty()).then(|| expand_home_path(Path::new(config_value)));
    let source = resolve_ssh_config(ssh, &server.host_alias, config.as_deref()).ok()?;
    select_known_hosts_for_marker(None, Some(&source), default, &marker)
}

pub(crate) fn expand_home_path(path: &Path) -> PathBuf {
    let value = path.as_os_str().to_string_lossy();
    if (value == "~" || value.starts_with("~/") || value.starts_with("~\\"))
        && let Some(directories) = directories::BaseDirs::new()
    {
        return if value == "~" {
            directories.home_dir().to_owned()
        } else {
            directories.home_dir().join(&value[2..])
        };
    }
    path.to_owned()
}

#[cfg(test)]
mod tests {
    #[cfg(unix)]
    use std::os::unix::fs::PermissionsExt;

    #[cfg(unix)]
    use tempfile::tempdir;

    use super::*;

    #[cfg(unix)]
    #[test]
    fn ordinary_sai_mount_launches_the_same_write_binding_as_a_directory_link() {
        let temp = tempdir().unwrap();
        let paths = AppPaths {
            config_dir: temp.path().join("config"),
            cache_dir: temp.path().join("cache"),
            state_dir: temp.path().join("state"),
            data_dir: temp.path().join("data"),
        };
        let app = temp.path().join("app");
        let binary = app.join("bin/rclone");
        fs::create_dir_all(binary.parent().unwrap()).unwrap();
        // Capture the actual child options and config without starting a filesystem.
        fs::write(&binary, b"#!/bin/sh\nprintf '%s\\n' \"$@\"\ncat \"$2\"\n").unwrap();
        fs::set_permissions(&binary, fs::Permissions::from_mode(0o700)).unwrap();
        let digest = crate::rclone_binary::file_sha256(&binary).unwrap();
        fs::write(binary.with_file_name("rclone.sha256"), digest).unwrap();
        let key_file = paths.data_dir.join("sai-keys/account/id_ed25519");
        let key = ssh_key::PrivateKey::from(ssh_key::private::Ed25519Keypair::random(
            &mut rand_core::OsRng,
        ));
        crate::storage::atomic_write(
            &key_file,
            key.to_openssh(ssh_key::LineEnding::LF).unwrap().as_bytes(),
        )
        .unwrap();
        crate::storage::atomic_write(&paths.known_hosts(), b"storage.example ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAILM+rvN+ot98qgEN796jTiQfZfG1KaT0PtFDJ/XFSqti\n").unwrap();
        let server = ServerConfig {
            id: "project".into(),
            source: ConnectionSource::SaiCluster.as_str().into(),
            connection_method: ConnectionMethod::Native,
            auth: AuthMethod::Key,
            host: "storage.example".into(),
            user: "researcher".into(),
            key_file: key_file.display().to_string(),
            remote_path: "/project".into(),
            mountpoint: temp.path().join("drive").display().to_string(),
            ..Default::default()
        };
        let service = MountService::new(paths.clone(), app);
        let link = service.directory_config(&server, false).unwrap();
        let legacy = paths.mount_cache_dir(server.remote_name());
        let metadata = legacy.join("vfsMeta/project/project/results");
        crate::storage::atomic_write(&metadata, br#"{"Dirty":true}"#).unwrap();
        let log = paths.mount_log(server.remote_name());
        let capture = |directory_link| {
            let result = if directory_link {
                service.mount_directory(&server, &Settings::default(), false)
            } else {
                service.mount(&server, &Settings::default())
            };
            assert!(matches!(
                result,
                Err(ServiceError::Runtime(RuntimeError::NotReady { .. }))
            ));
            let invocation = fs::read_to_string(&log).unwrap();
            fs::remove_file(&log).unwrap();
            invocation
        };
        assert!(capture(false).lines().any(|arg| Path::new(arg) == legacy));
        let scoped = legacy.join(&link.cache_key);
        assert!(capture(true).lines().any(|arg| Path::new(arg) == scoped));
        assert_eq!(fs::read(&metadata).unwrap(), br#"{"Dirty":true}"#);
        fs::write(metadata, br#"{"Dirty":false}"#).unwrap();
        let argv_and_config = capture(false);
        assert!(argv_and_config.lines().any(|arg| Path::new(arg) == scoped));
        assert!(argv_and_config.contains(&link.content));
        assert!(!argv_and_config.lines().any(|arg| arg == "--read-only"));
    }

    #[cfg(unix)]
    #[test]
    fn obscure_secret_is_delivered_over_stdin_not_argv() {
        let temp = tempdir().unwrap();
        let app_root = temp.path().join("app");
        let binary = app_root.join("bin/rclone");
        fs::create_dir_all(binary.parent().unwrap()).unwrap();
        {
            let mut script = fs::File::create(&binary).unwrap();
            script
                .write_all(b"#!/bin/sh\nif [ \"$1\" = obscure ]; then\n  [ \"$2\" = - ]\n  IFS= read -r secret || true\n  [ \"$secret\" = 'top secret' ]\n  printf 'obscured-value\\n'\nelif [ \"$1\" = reveal ]; then\n  [ \"$2\" = -- ]\n  [ \"$3\" = obscured-value ]\n  printf 'top secret\\n'\nelse\n  exit 1\nfi\n")
                .unwrap();
            script.sync_all().unwrap();
        }
        fs::set_permissions(&binary, fs::Permissions::from_mode(0o700)).unwrap();
        let digest = crate::rclone_binary::file_sha256(&binary).unwrap();
        fs::write(binary.with_file_name("rclone.sha256"), digest).unwrap();
        let paths = AppPaths {
            config_dir: temp.path().join("config"),
            cache_dir: temp.path().join("cache"),
            state_dir: temp.path().join("state"),
            data_dir: temp.path().join("data"),
        };
        let service = MountService::new(paths, app_root);

        assert_eq!(
            service.obscure_secret("top secret").unwrap(),
            "obscured-value"
        );
        assert_eq!(
            service.reveal_secret("obscured-value").unwrap(),
            "top secret"
        );
    }

    #[test]
    fn resolved_ssh_host_becomes_a_self_contained_import_profile() {
        let resolved = ResolvedSshConfig::parse(
            "hostname login.example\nuser alice\nport 2202\nidentityfile /missing/key\n",
        );
        let server = imported_ssh_server(
            "cluster",
            Path::new("/tmp/custom ssh config"),
            &resolved,
            true,
        )
        .unwrap();
        assert_eq!(server.mode, "ssh_config");
        assert_eq!(server.host, "login.example");
        assert_eq!(server.user, "alice");
        assert_eq!(server.port, "2202");
        assert_eq!(server.connection_method, ConnectionMethod::Openssh);
        assert_eq!(server.ssh_config_path, "/tmp/custom ssh config");
        assert!(server.key_file.is_empty());
    }

    #[cfg(unix)]
    #[test]
    fn complete_native_import_uses_source_trust_file_only_for_the_saved_target() {
        let temp = tempdir().unwrap();
        let paths = AppPaths {
            config_dir: temp.path().join("config"),
            cache_dir: temp.path().join("cache"),
            state_dir: temp.path().join("state"),
            data_dir: temp.path().join("data"),
        };
        let source_config = temp.path().join("source config");
        let custom_hosts = temp.path().join("custom-known-hosts");
        let default_hosts = temp.path().join("missing-default-known-hosts");
        let missing_keyscan = temp.path().join("missing-keyscan");
        fs::write(
            &source_config,
            format!(
                "Host cluster\n HostName original.example\n User original-user\n Port 2202\n UserKnownHostsFile \"{}\"\n",
                custom_hosts.display()
            ),
        )
        .unwrap();
        let server = ServerConfig {
            id: "edited-import".into(),
            mode: "ssh_config".into(),
            source: "ssh_config_batch".into(),
            host_alias: "cluster".into(),
            host: "edited.example".into(),
            user: "edited-user".into(),
            port: "2303".into(),
            ssh_config_path: source_config.display().to_string(),
            ..ServerConfig::default()
        };
        assert!(!native_server_needs_ssh_defaults(&server));
        let service = MountService::new(paths, temp.path().into());
        let key =
            "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAILM+rvN+ot98qgEN796jTiQfZfG1KaT0PtFDJ/XFSqti";
        fs::write(&custom_hosts, format!("[edited.example]:2303 {key}\n")).unwrap();

        let selected = service
            .known_hosts_for_with_tools(
                &server,
                None,
                &default_hosts,
                Path::new("ssh"),
                &missing_keyscan,
            )
            .unwrap()
            .unwrap();
        assert_eq!(selected, custom_hosts);
        let remote = RcloneRemote::for_server(&server, None, Some(&selected), false).unwrap();
        for (option, expected) in [
            ("host", "edited.example"),
            ("user", "edited-user"),
            ("port", "2303"),
        ] {
            assert!(remote.options.contains(&(option.into(), expected.into())));
        }

        for wrong_marker in ["[original.example]:2202", "[edited.example]:2202"] {
            fs::write(&custom_hosts, format!("{wrong_marker} {key}\n")).unwrap();
            assert!(
                service
                    .known_hosts_for_with_tools(
                        &server,
                        None,
                        &default_hosts,
                        Path::new("ssh"),
                        &missing_keyscan,
                    )
                    .is_err(),
                "must not trust {wrong_marker} for the saved target"
            );
        }
    }

    #[cfg(unix)]
    #[test]
    fn native_import_with_existing_trust_does_not_require_source_config_or_ssh() {
        let temp = tempdir().unwrap();
        let paths = AppPaths {
            config_dir: temp.path().join("config"),
            cache_dir: temp.path().join("cache"),
            state_dir: temp.path().join("state"),
            data_dir: temp.path().join("data"),
        };
        fs::create_dir_all(&paths.config_dir).unwrap();
        let default_hosts = temp.path().join("default-known-hosts");
        let server = ServerConfig {
            mode: "ssh_config".into(),
            host_alias: "cluster".into(),
            host: "edited.example".into(),
            user: "edited-user".into(),
            port: "2303".into(),
            ssh_config_path: temp.path().join("missing-source").display().to_string(),
            ..ServerConfig::default()
        };
        let service = MountService::new(paths.clone(), temp.path().into());
        for trusted in [paths.known_hosts(), default_hosts.clone()] {
            fs::write(
                &trusted,
                "[edited.example]:2303 ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAILM+rvN+ot98qgEN796jTiQfZfG1KaT0PtFDJ/XFSqti\n",
            )
            .unwrap();
            assert_eq!(
                service
                    .known_hosts_for_with_tools(
                        &server,
                        None,
                        &default_hosts,
                        &temp.path().join("missing-ssh"),
                        &temp.path().join("missing-keyscan"),
                    )
                    .unwrap(),
                Some(trusted.clone())
            );
            fs::remove_file(trusted).unwrap();
        }
    }

    #[cfg(unix)]
    #[test]
    fn first_use_returns_a_review_without_saving_keys_until_confirmed() {
        let temp = tempdir().unwrap();
        let paths = AppPaths {
            config_dir: temp.path().join("config"),
            cache_dir: temp.path().join("cache"),
            state_dir: temp.path().join("state"),
            data_dir: temp.path().join("data"),
        };
        let scanner = temp.path().join("ssh-keyscan");
        let key =
            "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAILM+rvN+ot98qgEN796jTiQfZfG1KaT0PtFDJ/XFSqti";
        fs::write(
            &scanner,
            format!("#!/bin/sh\nprintf '%s\\n' '[login.example]:2222 {key}'\n"),
        )
        .unwrap();
        fs::set_permissions(&scanner, fs::Permissions::from_mode(0o700)).unwrap();
        let server = ServerConfig {
            host: "login.example".into(),
            port: "2222".into(),
            ..ServerConfig::default()
        };
        let service = MountService::new(paths.clone(), temp.path().into());
        let default = temp.path().join("missing-known-hosts");
        let error = service
            .known_hosts_for_with_tools(&server, None, &default, Path::new("missing-ssh"), &scanner)
            .unwrap_err();
        let ServiceError::HostKeyConfirmation(review) = error else {
            panic!("expected a fingerprint review")
        };
        assert!(!review.changed());
        assert!(!paths.known_hosts().exists());
        service.confirm_host_key(&review).unwrap();
        fs::remove_file(&scanner).unwrap();
        assert_eq!(
            service
                .known_hosts_for_with_tools(
                    &server,
                    None,
                    &default,
                    Path::new("missing-ssh"),
                    &scanner
                )
                .unwrap(),
            Some(paths.known_hosts())
        );
    }

    #[cfg(unix)]
    #[test]
    fn trusted_host_key_is_used_before_a_successful_network_scan() {
        let temp = tempdir().unwrap();
        let paths = AppPaths {
            config_dir: temp.path().join("config"),
            cache_dir: temp.path().join("cache"),
            state_dir: temp.path().join("state"),
            data_dir: temp.path().join("data"),
        };
        let trusted = temp.path().join("known_hosts");
        let key =
            "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAILM+rvN+ot98qgEN796jTiQfZfG1KaT0PtFDJ/XFSqti";
        let trusted_content = format!("[login.example]:2222 {key}\n");
        fs::write(&trusted, &trusted_content).unwrap();
        let scanner = temp.path().join("ssh-keyscan");
        fs::write(
            &scanner,
            format!("#!/bin/sh\nprintf '%s\\n' '[login.example]:2222 {key}'\n"),
        )
        .unwrap();
        fs::set_permissions(&scanner, fs::Permissions::from_mode(0o700)).unwrap();
        let server = ServerConfig {
            host: "login.example".into(),
            port: "2222".into(),
            ..ServerConfig::default()
        };
        let service = MountService::new(paths.clone(), temp.path().into());
        for resolved in [
            None,
            Some(ResolvedSshConfig::parse(&format!(
                "userknownhostsfile \"{}\"\n",
                trusted.display()
            ))),
        ] {
            let default = if resolved.is_some() {
                temp.path().join("missing")
            } else {
                trusted.clone()
            };
            assert_eq!(
                service
                    .known_hosts_for_with_tools(
                        &server,
                        resolved.as_ref(),
                        &default,
                        Path::new("ssh"),
                        &scanner
                    )
                    .unwrap(),
                Some(trusted.clone())
            );
            // A successful scan would create this file and mask the old binding.
            assert!(!paths.known_hosts().exists());
            assert_eq!(fs::read_to_string(&trusted).unwrap(), trusted_content);
        }
    }

    #[cfg(unix)]
    #[test]
    fn edited_native_import_uses_saved_target_and_auth_after_source_config_is_removed() {
        use crate::connection::ConnectionDraft;
        use crate::storage::{load_servers, save_servers};

        let temp = tempdir().unwrap();
        let paths = AppPaths {
            config_dir: temp.path().join("config"),
            cache_dir: temp.path().join("cache"),
            state_dir: temp.path().join("state"),
            data_dir: temp.path().join("data"),
        };
        let source_config = temp.path().join("source config");
        let original_key = temp.path().join("original key");
        let edited_key = temp.path().join("edited key");
        fs::write(&original_key, "PRIVATE KEY").unwrap();
        fs::write(&edited_key, "PRIVATE KEY").unwrap();
        fs::write(&source_config, "Host cluster\n HostName original.example\n").unwrap();
        let original = ResolvedSshConfig::parse(&format!(
            "hostname original.example\nuser original-user\nport 2202\nidentityfile {}\n",
            original_key.display()
        ));
        let mut imported = imported_ssh_server("cluster", &source_config, &original, true).unwrap();
        imported.id = "edited-connection".into();
        let mut draft = ConnectionDraft::from_server(&imported);
        draft.connection_method = ConnectionMethod::Native;
        draft.host = "edited.example".into();
        draft.user = "edited-user".into();
        draft.port = "2303".into();
        draft.key_file = edited_key.display().to_string();
        draft.key_passphrase = "new passphrase".into();
        let saved = draft
            .validate(&[imported])
            .unwrap()
            .apply_secrets(None, Some("obscured-new-key".into()))
            .unwrap();
        save_servers(&paths, &[saved]).unwrap();
        let saved = load_servers(&paths).unwrap().remove(0);
        fs::remove_file(source_config).unwrap();
        fs::write(paths.known_hosts(),
            "[edited.example]:2303 ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAILM+rvN+ot98qgEN796jTiQfZfG1KaT0PtFDJ/XFSqti\n").unwrap();
        let service = MountService::new(paths.clone(), temp.path().into());
        service.ensure_remote(&saved, None).unwrap();
        let mut config = configparser::ini::Ini::new_cs();
        config.load(paths.rclone_config()).unwrap();
        for (option, expected) in [
            ("host", "edited.example"),
            ("user", "edited-user"),
            ("port", "2303"),
            ("key_file", saved.key_file.as_str()),
            ("key_file_pass", "obscured-new-key"),
        ] {
            assert_eq!(
                config.get(saved.remote_name(), option).as_deref(),
                Some(expected)
            );
        }
        // Even a caller supplying stale resolved defaults cannot redirect this import.
        let remote =
            RcloneRemote::for_server(&saved, Some(&original), Some(&paths.known_hosts()), false)
                .unwrap();
        assert!(
            remote
                .options
                .contains(&("host".into(), "edited.example".into()))
        );

        let mut draft = ConnectionDraft::from_server(&saved);
        draft.auth = crate::AuthMethod::Password;
        draft.password = "new password".into();
        let password = draft
            .validate(&[saved])
            .unwrap()
            .apply_secrets(Some("obscured-new-password".into()), None)
            .unwrap();
        service.ensure_remote(&password, None).unwrap();
        config.load(paths.rclone_config()).unwrap();
        assert_eq!(
            config.get(password.remote_name(), "pass").as_deref(),
            Some("obscured-new-password")
        );
        assert!(config.get(password.remote_name(), "key_file").is_none());
        assert!(
            config
                .get(password.remote_name(), "key_use_agent")
                .is_none()
        );
    }

    #[test]
    fn proxy_configuration_selects_openssh_transport() {
        let resolved = ResolvedSshConfig::parse(
            "hostname login.example\nuser alice\nport 22\nproxyjump gateway\n",
        );
        let server = imported_ssh_server("cluster", Path::new("config"), &resolved, true).unwrap();
        assert_eq!(server.connection_method, ConnectionMethod::Openssh);
    }

    #[test]
    fn refresh_path_resolves_root_and_nested_directories() {
        assert_eq!(
            relative_refresh_dir("/mnt/alpha", "/mnt/alpha", false),
            Some(String::new())
        );
        assert_eq!(
            relative_refresh_dir("/mnt/alpha/folder/child", "/mnt/alpha", false),
            Some("folder/child".into())
        );
        assert_eq!(
            relative_refresh_dir("/mnt/alphabet", "/mnt/alpha", false),
            None
        );
    }

    #[test]
    fn windows_refresh_path_repairs_quotes_and_compares_case_insensitively() {
        assert_eq!(
            relative_refresh_dir("Y:\"", "Y:", true),
            Some(String::new())
        );
        assert_eq!(
            relative_refresh_dir("y:\\Folder\\Child\\.", "Y:", true),
            Some("Folder/Child".into())
        );
        assert_eq!(relative_refresh_dir("Z:\\Folder", "Y:", true), None);
    }

    #[cfg(unix)]
    #[test]
    fn missing_interactive_session_does_not_start_a_login_process() {
        if crate::rclone_binary::find_system_executable("ssh").is_none() {
            return;
        }
        let temp = tempdir().unwrap();
        let paths = AppPaths {
            config_dir: temp.path().join("config"),
            cache_dir: temp.path().join("cache"),
            state_dir: temp.path().join("state"),
            data_dir: temp.path().join("data"),
        };
        let service = MountService::new(paths.clone(), temp.path().join("app"));
        let server = ServerConfig {
            id: "missing-session".into(),
            host: "host.example".into(),
            user: "alice".into(),
            connection_method: ConnectionMethod::Interactive,
            ..ServerConfig::default()
        };

        let error = service.mount(&server, &Settings::default()).unwrap_err();
        assert!(matches!(
            error,
            ServiceError::InteractiveSsh(InteractiveSshError::SessionMissing)
        ));
        let preferred_control_dir = paths.state_dir.join("ssh-control");
        if preferred_control_dir.is_dir() {
            assert_eq!(fs::read_dir(preferred_control_dir).unwrap().count(), 0);
        }
        assert!(!paths.config_dir.exists());
        assert!(!paths.cache_dir.exists());
        assert!(!paths.data_dir.exists());
    }
}
