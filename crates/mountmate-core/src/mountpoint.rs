use std::collections::HashSet;
use std::path::{Path, PathBuf};

use thiserror::Error;

use crate::ServerConfig;

pub const HOME_MOUNTPOINT_VALUE: &str = "__home_mnt__";
const WINDOWS_AUTO_DRIVES: &str = "ZYXWVUTSRQPONMLKJIHGFED";

/// The volume type reported by Windows for a folder mountpoint's backing root.
///
/// WinFsp directory mountpoints are only supported on fixed local volumes.  The
/// remaining values are retained separately so callers can provide a useful
/// preflight error instead of allowing rclone to fail after it starts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WindowsVolumeKind {
    Fixed,
    Mounted,
    Reparse,
    NonNtfs,
    Remote,
    Removable,
    CdRom,
    RamDisk,
    Unknown,
    NoRoot,
    Missing,
}

impl std::fmt::Display for WindowsVolumeKind {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let value = match self {
            Self::Fixed => "fixed local",
            Self::Mounted => "mounted volume",
            Self::Reparse => "reparse-backed",
            Self::NonNtfs => "non-NTFS",
            Self::Remote => "remote",
            Self::Removable => "removable",
            Self::CdRom => "CD-ROM",
            Self::RamDisk => "RAM disk",
            Self::Unknown => "unknown",
            Self::NoRoot => "no root",
            Self::Missing => "missing",
        };
        formatter.write_str(value)
    }
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum MountpointError {
    #[error("no free Windows drive letter is available")]
    NoFreeDrive,
    #[error("Windows drive is already in use: {0}")]
    DriveInUse(String),
    #[error("could not read Windows drive assignments ({api}, error {code})")]
    WindowsDriveQuery { api: &'static str, code: u32 },
    #[error("Windows drive assignments could not be fully read: {0}")]
    WindowsDriveSnapshot(&'static str),
    #[error("{0}")]
    Preparation(String),
    #[error("mountpoint must be an absolute path or start with ~: {0}")]
    NotAbsolute(PathBuf),
    #[error("Windows folder mountpoint parent does not exist: {0}")]
    ParentMissing(PathBuf),
    #[error("Windows folder mountpoint target must not already exist: {0}")]
    WindowsTargetExists(PathBuf),
    #[error("Windows folder mountpoint cannot use a UNC path: {0}")]
    WindowsUncPath(PathBuf),
    #[error("Windows folder mountpoint volume could not be resolved: {0}")]
    WindowsVolumeMissing(PathBuf),
    #[error("Windows folder mountpoint volume is unsupported ({kind}): {path}")]
    WindowsVolumeUnsupported {
        path: PathBuf,
        kind: WindowsVolumeKind,
    },
    #[error("mountpoint exists but is not a folder: {0}")]
    NotDirectory(PathBuf),
    #[error("mountpoint is already mounted or reserved: {0}")]
    AlreadyReserved(PathBuf),
    #[error("no unique user-folder mountpoint is available under {0}")]
    NoUniqueFolder(PathBuf),
}

pub trait MountpointProbe {
    fn windows_drive_occupancy(&self) -> Result<u32, MountpointError>;
    fn path_exists(&self, path: &Path) -> bool;
    fn path_is_dir(&self, path: &Path) -> bool;
    fn path_is_mount(&self, path: &Path) -> bool;

    /// Resolve the backing volume for a Windows directory mountpoint.  The
    /// default keeps third-party probes source-compatible while making an
    /// unresolved volume fail closed on Windows.
    fn windows_volume_kind(&self, _path: &Path) -> WindowsVolumeKind {
        WindowsVolumeKind::Missing
    }
}

pub struct SystemMountpointProbe;

impl MountpointProbe for SystemMountpointProbe {
    fn windows_drive_occupancy(&self) -> Result<u32, MountpointError> {
        windows_drive_occupancy()
    }

    fn path_exists(&self, path: &Path) -> bool {
        #[cfg(windows)]
        {
            windows_path_occupied(path)
        }
        #[cfg(not(windows))]
        {
            path.exists()
        }
    }

    fn path_is_dir(&self, path: &Path) -> bool {
        path.is_dir()
    }

    fn path_is_mount(&self, path: &Path) -> bool {
        system_mountpoint_ready(path)
    }

    fn windows_volume_kind(&self, path: &Path) -> WindowsVolumeKind {
        system_windows_volume_kind(path)
    }
}

/// A disconnected junction or WinFsp reparse point still occupies its name.
/// Following it with Path::exists can report false and allocate the same path
/// again. Treat lookup failures other than absence as occupied as well.
#[cfg(any(windows, test))]
pub(crate) fn windows_path_occupied(path: &Path) -> bool {
    match std::fs::symlink_metadata(path) {
        Ok(_) => true,
        Err(error) => error.kind() != std::io::ErrorKind::NotFound,
    }
}

pub fn system_mountpoint_ready(path: &Path) -> bool {
    #[cfg(windows)]
    {
        return windows_mountpoint_ready(path);
    }
    #[cfg(target_os = "linux")]
    {
        linux_mountpoint_in_table(path).unwrap_or_else(|| unix_device_changed(path))
    }
    #[cfg(target_os = "macos")]
    {
        macos_mount_status(path).is_some_and(|status| status & libc::DIR_MNTSTATUS_MNTPOINT != 0)
    }
    #[cfg(all(unix, not(any(target_os = "linux", target_os = "macos"))))]
    {
        unix_device_changed(path)
    }
}

/// A failed readiness probe is not evidence that it is safe to stop a mounting process.
pub(crate) fn system_mountpoint_absent(path: &Path) -> bool {
    #[cfg(windows)]
    {
        if let Some(drive) = windows_drive(&path.to_string_lossy()) {
            return windows_drive_occupancy().is_ok_and(|mask| !drive_is_occupied(mask, drive));
        }
        matches!(std::fs::symlink_metadata(path), Err(e) if e.kind() == std::io::ErrorKind::NotFound)
    }
    #[cfg(target_os = "macos")]
    {
        macos_mount_status(path) == Some(0)
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let target = match path.canonicalize() {
            Ok(target) => target,
            Err(e) => return e.kind() == std::io::ErrorKind::NotFound,
        };
        #[cfg(target_os = "linux")]
        {
            linux_mountpoint_in_table(&target) == Some(false)
        }
        #[cfg(not(target_os = "linux"))]
        {
            let _ = target;
            false
        }
    }
}

#[cfg(target_os = "macos")]
fn macos_mount_status(path: &Path) -> Option<u32> {
    use rustix::fs::{Mode, OFlags, open};
    use std::os::fd::AsRawFd;

    let directory = match open(
        path,
        OFlags::DIRECTORY | OFlags::RDONLY | OFlags::CLOEXEC,
        Mode::empty(),
    ) {
        Ok(directory) => directory,
        Err(rustix::io::Errno::NOENT) => return Some(0),
        Err(_) => return None,
    };
    // Darwin reports this bit on the directory vnode, including across APFS firmlinks.
    let mut attrs = libc::attrlist {
        bitmapcount: libc::ATTR_BIT_MAP_COUNT,
        reserved: 0,
        commonattr: 0,
        volattr: 0,
        dirattr: libc::ATTR_DIR_MOUNTSTATUS,
        fileattr: 0,
        forkattr: 0,
    };
    // A single fixed-width directory attribute follows the result length.
    let mut result = [0u32; 2];
    let size = size_of_val(&result);
    let rc = unsafe {
        libc::fgetattrlist(
            directory.as_raw_fd(),
            (&raw mut attrs).cast(),
            result.as_mut_ptr().cast(),
            size,
            0,
        )
    };
    (rc == 0 && result[0] as usize == size).then_some(result[1])
}

#[cfg(target_os = "linux")]
fn linux_mountpoint_in_table(path: &Path) -> Option<bool> {
    let path = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_owned());
    let table = std::fs::read_to_string("/proc/self/mountinfo").ok()?;
    if table.is_empty() {
        return None;
    }
    for line in table.lines() {
        if decode_mountinfo_path(line.split_whitespace().nth(4)?) == path {
            return Some(true);
        }
    }
    Some(false)
}

#[cfg(target_os = "linux")]
fn decode_mountinfo_path(value: &str) -> PathBuf {
    PathBuf::from(
        value
            .replace("\\040", " ")
            .replace("\\011", "\t")
            .replace("\\012", "\n")
            .replace("\\134", "\\"),
    )
}

#[cfg(all(unix, not(target_os = "macos")))]
fn unix_device_changed(path: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;

    let Some(parent) = path.parent() else {
        return false;
    };
    match (path.metadata(), parent.metadata()) {
        (Ok(path_metadata), Ok(parent_metadata)) => path_metadata.dev() != parent_metadata.dev(),
        _ => false,
    }
}

/// Current and remembered assignments, read without opening any drive roots.
/// An incomplete OS snapshot never makes an unobserved letter available.
pub fn available_windows_drive_letters() -> Result<Vec<char>, MountpointError> {
    #[cfg(windows)]
    {
        windows_drive_occupancy().map(drive_letters_from_mask)
    }
    #[cfg(not(windows))]
    {
        Ok(Vec::new())
    }
}

#[cfg(any(windows, test))]
fn drive_letters_from_mask(mask: u32) -> Vec<char> {
    WINDOWS_AUTO_DRIVES
        .chars()
        .filter(|drive| !drive_is_occupied(mask, *drive))
        .collect()
}

fn drive_is_occupied(mask: u32, drive: char) -> bool {
    mask & (1 << (u32::from(drive.to_ascii_uppercase()) - u32::from('A'))) != 0
}

#[cfg(not(windows))]
fn windows_drive_occupancy() -> Result<u32, MountpointError> {
    Err(MountpointError::Preparation(
        "Windows drive assignments can only be queried on Windows".into(),
    ))
}

#[cfg(windows)]
fn windows_active_drive_mask() -> Result<u32, MountpointError> {
    use windows_sys::Win32::Foundation::GetLastError;
    use windows_sys::Win32::Storage::FileSystem::GetLogicalDrives;

    let mask = unsafe { GetLogicalDrives() };
    if mask == 0 {
        Err(MountpointError::WindowsDriveQuery {
            api: "GetLogicalDrives",
            code: unsafe { GetLastError() },
        })
    } else {
        Ok(mask)
    }
}

#[cfg(windows)]
fn windows_drive_occupancy() -> Result<u32, MountpointError> {
    use windows_sys::Win32::Foundation::{ERROR_MORE_DATA, ERROR_NO_MORE_ITEMS, NO_ERROR};
    use windows_sys::Win32::NetworkManagement::WNet::{
        NETRESOURCEW, RESOURCE_REMEMBERED, RESOURCETYPE_DISK, WNetCloseEnum, WNetEnumResourceW,
        WNetOpenEnumW,
    };
    let mut occupied = windows_active_drive_mask()?;
    let mut handle = std::ptr::null_mut();
    let opened = unsafe {
        WNetOpenEnumW(
            RESOURCE_REMEMBERED,
            RESOURCETYPE_DISK,
            0,
            std::ptr::null(),
            &mut handle,
        )
    };
    if opened != NO_ERROR {
        return Err(MountpointError::WindowsDriveQuery {
            api: "WNetOpenEnumW",
            code: opened,
        });
    }
    let result = (|| {
        // usize storage aligns NETRESOURCEW and leaves room for its strings.
        let mut buffer = Vec::<usize>::new();
        let mut required_bytes = 16_384usize;
        loop {
            let words = required_bytes.div_ceil(std::mem::size_of::<usize>());
            let capacity = words
                .checked_mul(std::mem::size_of::<usize>())
                .and_then(|bytes| u32::try_from(bytes).ok())
                .ok_or(MountpointError::WindowsDriveSnapshot(
                    "WNetEnumResourceW requested an unrepresentable buffer size",
                ))?;
            buffer
                .try_reserve_exact(words - buffer.len())
                .map_err(|_| {
                    MountpointError::WindowsDriveSnapshot(
                        "could not allocate the WNetEnumResourceW buffer",
                    )
                })?;
            buffer.resize(words, 0);
            let mut bytes = capacity;
            let mut count = u32::MAX;
            let status = unsafe {
                WNetEnumResourceW(handle, &mut count, buffer.as_mut_ptr().cast(), &mut bytes)
            };
            match status {
                ERROR_NO_MORE_ITEMS => return Ok(occupied),
                ERROR_MORE_DATA if bytes > capacity => {
                    required_bytes = bytes as usize;
                }
                ERROR_MORE_DATA => {
                    return Err(MountpointError::WindowsDriveSnapshot(
                        "WNetEnumResourceW did not provide a larger required buffer",
                    ));
                }
                NO_ERROR => {
                    if count == 0
                        || count as usize > capacity as usize / std::mem::size_of::<NETRESOURCEW>()
                    {
                        return Err(MountpointError::WindowsDriveSnapshot(
                            "WNetEnumResourceW returned an invalid entry count",
                        ));
                    }
                    let resources = unsafe {
                        std::slice::from_raw_parts(
                            buffer.as_ptr().cast::<NETRESOURCEW>(),
                            count as usize,
                        )
                    };
                    for resource in resources {
                        if resource.lpLocalName.is_null() {
                            continue;
                        }
                        let mut length = 0;
                        while length < 3 && unsafe { *resource.lpLocalName.add(length) } != 0 {
                            length += 1;
                        }
                        if length == 2 {
                            let name =
                                unsafe { std::slice::from_raw_parts(resource.lpLocalName, length) };
                            if let Some(drive) = windows_drive(&String::from_utf16_lossy(name)) {
                                occupied |= 1 << (u32::from(drive) - u32::from('A'));
                            }
                        }
                    }
                }
                code => {
                    return Err(MountpointError::WindowsDriveQuery {
                        api: "WNetEnumResourceW",
                        code,
                    });
                }
            }
        }
    })();
    let closed = unsafe { WNetCloseEnum(handle) };
    result.and_then(|occupied| {
        if closed == NO_ERROR {
            Ok(occupied)
        } else {
            Err(MountpointError::WindowsDriveQuery {
                api: "WNetCloseEnum",
                code: closed,
            })
        }
    })
}

#[cfg(windows)]
fn windows_mountpoint_ready(path: &Path) -> bool {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::Storage::FileSystem::{
        CreateFileW, FILE_FLAG_BACKUP_SEMANTICS, FILE_READ_ATTRIBUTES, FILE_SHARE_DELETE,
        FILE_SHARE_READ, FILE_SHARE_WRITE, FILE_STANDARD_INFO, FileStandardInfo,
        GetFileInformationByHandleEx, OPEN_EXISTING,
    };

    let path = if let Some(drive) = windows_drive(&path.to_string_lossy()) {
        // A remembered connection is reserved, but opening it can reconnect it.
        // Only inspect a root whose current DOS drive has already appeared.
        if !windows_active_drive_mask().is_ok_and(|mask| drive_is_occupied(mask, drive)) {
            return false;
        }
        PathBuf::from(format!("{drive}:\\"))
    } else {
        path.to_owned()
    };
    let mut wide: Vec<_> = path.as_os_str().encode_wide().collect();
    if wide.contains(&0) {
        return false;
    }
    wide.push(0);
    // Follow the mount target. OPEN_REPARSE_POINT would only inspect its stub.
    let handle = unsafe {
        CreateFileW(
            wide.as_ptr(),
            FILE_READ_ATTRIBUTES,
            FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
            std::ptr::null(),
            OPEN_EXISTING,
            FILE_FLAG_BACKUP_SEMANTICS,
            std::ptr::null_mut(),
        )
    };
    if handle == INVALID_HANDLE_VALUE {
        return false;
    }
    let mut info = FILE_STANDARD_INFO::default();
    let read = unsafe {
        GetFileInformationByHandleEx(
            handle,
            FileStandardInfo,
            (&mut info as *mut FILE_STANDARD_INFO).cast(),
            std::mem::size_of_val(&info) as u32,
        )
    };
    unsafe { CloseHandle(handle) };
    read != 0 && info.Directory
}

pub(crate) fn prepare_mountpoint(path: &Path) -> Result<(), MountpointError> {
    if path.as_os_str() == "*" {
        return Err(MountpointError::Preparation(
            "automatic '*' mountpoints must be resolved before spawning rclone".into(),
        ));
    }
    #[cfg(windows)]
    {
        if let Some(drive) = windows_drive(&path.to_string_lossy()) {
            if drive_is_occupied(windows_drive_occupancy()?, drive) {
                return Err(MountpointError::DriveInUse(format!("{drive}:")));
            }
            return Ok(());
        }
        if windows_path_occupied(path) {
            return Err(MountpointError::WindowsTargetExists(path.to_owned()));
        }
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|error| MountpointError::Preparation(error.to_string()))?;
        }
        Ok(())
    }
    #[cfg(not(windows))]
    {
        std::fs::create_dir_all(path)
            .map_err(|error| MountpointError::Preparation(error.to_string()))
    }
}

#[cfg(windows)]
fn system_windows_volume_kind(path: &Path) -> WindowsVolumeKind {
    use std::os::windows::ffi::OsStrExt;

    use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::Storage::FileSystem::{
        CreateFileW, FILE_ATTRIBUTE_REPARSE_POINT, FILE_ATTRIBUTE_TAG_INFO,
        FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT, FILE_READ_ATTRIBUTES,
        FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE, FileAttributeTagInfo, GetDriveTypeW,
        GetFileInformationByHandleEx, GetVolumeInformationW, GetVolumePathNameW, OPEN_EXISTING,
    };

    // GetDriveTypeW's documented return values are stable Win32 ABI values.
    const DRIVE_UNKNOWN: u32 = 0;
    const DRIVE_NO_ROOT_DIR: u32 = 1;
    const DRIVE_REMOVABLE: u32 = 2;
    const DRIVE_FIXED: u32 = 3;
    const DRIVE_REMOTE: u32 = 4;
    const DRIVE_CDROM: u32 = 5;
    const DRIVE_RAMDISK: u32 = 6;

    let mut input: Vec<u16> = path.as_os_str().encode_wide().collect();
    input.push(0);
    // MAX_PATH is insufficient for extended-length paths.  GetVolumePathNameW
    // accepts a caller-provided buffer, so use the documented maximum path
    // length and leave room for the terminating NUL.
    let mut volume = vec![0u16; 32_768];
    let resolved =
        unsafe { GetVolumePathNameW(input.as_ptr(), volume.as_mut_ptr(), volume.len() as u32) };
    if resolved == 0 {
        return WindowsVolumeKind::Missing;
    }
    let volume_end = volume
        .iter()
        .position(|value| *value == 0)
        .unwrap_or(volume.len());
    if !ordinary_windows_volume_root(&volume[..volume_end], path) {
        return WindowsVolumeKind::Mounted;
    }
    match unsafe { GetDriveTypeW(volume.as_ptr()) } {
        DRIVE_FIXED => {}
        DRIVE_REMOTE => return WindowsVolumeKind::Remote,
        DRIVE_REMOVABLE => return WindowsVolumeKind::Removable,
        DRIVE_CDROM => return WindowsVolumeKind::CdRom,
        DRIVE_RAMDISK => return WindowsVolumeKind::RamDisk,
        DRIVE_NO_ROOT_DIR => return WindowsVolumeKind::NoRoot,
        DRIVE_UNKNOWN => return WindowsVolumeKind::Unknown,
        _ => return WindowsVolumeKind::Unknown,
    }
    for prefix in existing_windows_prefixes(path) {
        let mut wide: Vec<u16> = prefix.as_os_str().encode_wide().collect();
        wide.push(0);
        let handle = unsafe {
            CreateFileW(
                wide.as_ptr(),
                FILE_READ_ATTRIBUTES,
                FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
                std::ptr::null(),
                OPEN_EXISTING,
                FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT,
                std::ptr::null_mut(),
            )
        };
        if handle == INVALID_HANDLE_VALUE {
            return WindowsVolumeKind::Missing;
        }
        let mut info = FILE_ATTRIBUTE_TAG_INFO::default();
        let inspected = unsafe {
            GetFileInformationByHandleEx(
                handle,
                FileAttributeTagInfo,
                (&mut info as *mut FILE_ATTRIBUTE_TAG_INFO).cast(),
                std::mem::size_of::<FILE_ATTRIBUTE_TAG_INFO>() as u32,
            )
        };
        unsafe { CloseHandle(handle) };
        if inspected == 0 {
            return WindowsVolumeKind::Missing;
        }
        if info.FileAttributes & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            return WindowsVolumeKind::Reparse;
        }
    }
    let mut filesystem = [0u16; 64];
    let volume_read = unsafe {
        GetVolumeInformationW(
            volume.as_ptr(),
            std::ptr::null_mut(),
            0,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            filesystem.as_mut_ptr(),
            filesystem.len() as u32,
        )
    };
    if volume_read == 0 {
        return WindowsVolumeKind::Missing;
    }
    let filesystem_end = filesystem
        .iter()
        .position(|value| *value == 0)
        .unwrap_or(filesystem.len());
    if !String::from_utf16_lossy(&filesystem[..filesystem_end]).eq_ignore_ascii_case("NTFS") {
        return WindowsVolumeKind::NonNtfs;
    }
    WindowsVolumeKind::Fixed
}

#[cfg(windows)]
fn existing_windows_prefixes(path: &Path) -> Vec<PathBuf> {
    let mut prefixes = Vec::new();
    let mut current = PathBuf::new();
    for component in path.components() {
        current.push(component.as_os_str());
        if current.has_root() && current.exists() {
            prefixes.push(current.clone());
        }
    }
    prefixes
}

#[cfg(windows)]
fn ordinary_windows_volume_root(volume: &[u16], path: &Path) -> bool {
    use std::os::windows::ffi::OsStrExt;

    let mut path_wide = path.as_os_str().encode_wide();
    let Some(path_drive) = path_wide.next() else {
        return false;
    };
    let Some(colon) = path_wide.next() else {
        return false;
    };
    volume.len() == 3
        && colon == u16::from(b':')
        && windows_ascii_upper(volume[0]) == windows_ascii_upper(path_drive)
        && volume[1] == u16::from(b':')
        && matches!(volume[2], value if value == u16::from(b'\\') || value == u16::from(b'/'))
}

#[cfg(windows)]
fn windows_ascii_upper(value: u16) -> u16 {
    if (u16::from(b'a')..=u16::from(b'z')).contains(&value) {
        value - u16::from(b'a') + u16::from(b'A')
    } else {
        value
    }
}

#[cfg(not(windows))]
fn system_windows_volume_kind(_path: &Path) -> WindowsVolumeKind {
    WindowsVolumeKind::Missing
}

pub struct MountpointAllocator<'a> {
    home: PathBuf,
    windows: bool,
    probe: &'a dyn MountpointProbe,
    reserved: HashSet<String>,
}

/// Validate a configured custom mountpoint against the current host.
///
/// The configured value may use `~` to refer to `home`; the returned path is
/// always the expanded value.  Automatic mountpoint values and drive-letter
/// allocation are intentionally outside this API: callers should invoke this
/// only after selecting a custom path.
pub fn preflight_custom_mountpoint(
    configured: &str,
    home: &Path,
) -> Result<PathBuf, MountpointError> {
    let probe = SystemMountpointProbe;
    let path = expand_home(Path::new(configured.trim()), home);
    validate_custom_path(&path, cfg!(windows), &probe, |_| false)?;
    Ok(path)
}

impl<'a> MountpointAllocator<'a> {
    pub fn new(home: PathBuf, windows: bool, probe: &'a dyn MountpointProbe) -> Self {
        Self {
            home,
            windows,
            probe,
            reserved: HashSet::new(),
        }
    }

    pub fn reserve(&mut self, path: &Path) {
        self.reserved.insert(path_key(path, self.windows));
    }

    pub fn resolve(&mut self, server: &ServerConfig) -> Result<PathBuf, MountpointError> {
        let configured = server.mountpoint.trim();
        let path = if configured.is_empty() || configured.eq_ignore_ascii_case("auto") {
            if self.windows {
                self.allocate_windows_drive()?
            } else {
                self.allocate_home_folder(server)?
            }
        } else if configured == HOME_MOUNTPOINT_VALUE {
            self.allocate_home_folder(server)?
        } else if self.windows
            && let Some(drive) = windows_drive(configured)
        {
            let path = PathBuf::from(format!("{drive}:"));
            if self.is_reserved(&path)
                || drive_is_occupied(self.probe.windows_drive_occupancy()?, drive)
            {
                return Err(MountpointError::DriveInUse(path.display().to_string()));
            }
            path
        } else {
            let path = expand_home(Path::new(configured), &self.home);
            self.validate_custom(&path)?;
            path
        };
        self.reserve(&path);
        Ok(path)
    }

    fn allocate_windows_drive(&self) -> Result<PathBuf, MountpointError> {
        let occupied = self.probe.windows_drive_occupancy()?;
        WINDOWS_AUTO_DRIVES
            .chars()
            .map(|drive| (drive, PathBuf::from(format!("{drive}:"))))
            .find(|(drive, path)| !drive_is_occupied(occupied, *drive) && !self.is_reserved(path))
            .map(|(_, path)| path)
            .ok_or(MountpointError::NoFreeDrive)
    }

    fn allocate_home_folder(&self, server: &ServerConfig) -> Result<PathBuf, MountpointError> {
        let root = stable_folder_name(server.display_name());
        let parent = self.home.join("mnt");
        for index in 1..1000 {
            let name = if index == 1 {
                root.clone()
            } else {
                format!("{root}-{index}")
            };
            let candidate = parent.join(name);
            if self.is_reserved(&candidate)
                || (self.windows && self.probe.path_exists(&candidate))
                || self.probe.path_is_mount(&candidate)
            {
                continue;
            }
            if !self.windows
                && self.probe.path_exists(&candidate)
                && !self.probe.path_is_dir(&candidate)
            {
                continue;
            }
            return Ok(candidate);
        }
        Err(MountpointError::NoUniqueFolder(parent))
    }

    fn validate_custom(&self, path: &Path) -> Result<(), MountpointError> {
        validate_custom_path(path, self.windows, self.probe, |candidate| {
            self.is_reserved(candidate)
        })
    }

    fn is_reserved(&self, path: &Path) -> bool {
        self.reserved.contains(&path_key(path, self.windows))
    }
}

fn validate_custom_path(
    path: &Path,
    windows: bool,
    probe: &dyn MountpointProbe,
    is_reserved: impl Fn(&Path) -> bool,
) -> Result<(), MountpointError> {
    if !path_is_absolute(path, windows) {
        return Err(MountpointError::NotAbsolute(path.to_owned()));
    }
    if windows && is_windows_unc(path) {
        return Err(MountpointError::WindowsUncPath(path.to_owned()));
    }
    if is_reserved(path) {
        return Err(MountpointError::AlreadyReserved(path.to_owned()));
    }
    // Check the entry before following a potentially disconnected mount.
    if windows && probe.path_exists(path) {
        return Err(MountpointError::WindowsTargetExists(path.to_owned()));
    }
    if probe.path_is_mount(path) {
        return Err(MountpointError::AlreadyReserved(path.to_owned()));
    }
    if windows {
        let parent = windows_parent(path);
        if !probe.path_exists(&parent) {
            return Err(MountpointError::ParentMissing(parent));
        }
        match probe.windows_volume_kind(&parent) {
            WindowsVolumeKind::Fixed => {}
            WindowsVolumeKind::Missing => {
                return Err(MountpointError::WindowsVolumeMissing(parent));
            }
            kind => {
                return Err(MountpointError::WindowsVolumeUnsupported { path: parent, kind });
            }
        }
    } else if probe.path_exists(path) && !probe.path_is_dir(path) {
        return Err(MountpointError::NotDirectory(path.to_owned()));
    }
    Ok(())
}

fn windows_drive(value: &str) -> Option<char> {
    let bytes = value.as_bytes();
    (matches!(bytes, [_, b':'] | [_, b':', b'\\' | b'/']) && bytes[0].is_ascii_alphabetic())
        .then(|| char::from(bytes[0]).to_ascii_uppercase())
}

fn windows_parent(path: &Path) -> PathBuf {
    let value = path.as_os_str().to_string_lossy();
    value
        .rfind(['\\', '/'])
        .map(|index| {
            // Preserve the root separator for `C:\\child`; without it the
            // volume probe would receive the drive-relative path `C:`.
            let end = if index == 2 { index + 1 } else { index };
            PathBuf::from(&value[..end])
        })
        .unwrap_or_else(|| path.parent().unwrap_or_else(|| Path::new("")).to_owned())
}

fn is_windows_unc(path: &Path) -> bool {
    let value = path.to_string_lossy();
    value.starts_with("\\\\") || value.starts_with("//")
}

fn path_is_absolute(path: &Path, windows: bool) -> bool {
    if !windows {
        return path.as_os_str().to_string_lossy().starts_with('/');
    }
    let value = path.to_string_lossy();
    let bytes = value.as_bytes();
    (bytes.len() >= 3
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && matches!(bytes[2], b'\\' | b'/'))
        || value.starts_with("\\\\")
        || value.starts_with("//")
}

fn expand_home(path: &Path, home: &Path) -> PathBuf {
    let value = path.to_string_lossy();
    if value == "~" {
        home.to_owned()
    } else if value.starts_with("~/") || value.starts_with("~\\") {
        home.join(&value[2..])
    } else {
        path.to_owned()
    }
}

fn stable_folder_name(value: &str) -> String {
    let name: String = value
        .trim()
        .chars()
        .map(|character| {
            if character.is_alphanumeric() || matches!(character, '.' | '_' | '-') {
                character
            } else {
                '_'
            }
        })
        .collect();
    let name = name.trim_matches(['.', '_', '-']);
    if name.is_empty() {
        "Server".into()
    } else {
        name.into()
    }
}

pub(crate) fn path_key(path: &Path, windows: bool) -> String {
    let value = path.to_string_lossy().replace('\\', "/");
    if windows {
        value.trim_end_matches('/').to_ascii_lowercase()
    } else {
        value.trim_end_matches('/').into()
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::collections::HashMap;

    use super::*;

    #[cfg(target_os = "macos")]
    #[test]
    fn macos_distinguishes_a_volume_root_from_a_directory_on_the_data_volume() {
        let temp = tempfile::tempdir().unwrap();
        assert!(system_mountpoint_absent(temp.path()));
        assert!(!system_mountpoint_ready(temp.path()));
        assert!(system_mountpoint_absent(&temp.path().join("unused")));
        assert!(system_mountpoint_ready(Path::new("/")));
        assert!(!system_mountpoint_absent(Path::new("/")));

        let file = temp.path().join("file");
        std::fs::write(&file, []).unwrap();
        assert!(!system_mountpoint_absent(&file));
    }

    #[derive(Default)]
    struct FakeProbe {
        drives: HashSet<char>,
        drive_error: Option<u32>,
        existing: HashSet<String>,
        directories: HashSet<String>,
        mounts: HashSet<String>,
        volumes: HashMap<String, WindowsVolumeKind>,
        observed: RefCell<Vec<PathBuf>>,
    }

    impl MountpointProbe for FakeProbe {
        fn windows_drive_occupancy(&self) -> Result<u32, MountpointError> {
            if let Some(code) = self.drive_error {
                return Err(MountpointError::WindowsDriveQuery {
                    api: "WNetEnumResourceW",
                    code,
                });
            }
            Ok(self.drives.iter().fold(0, |mask, drive| {
                mask | (1 << (u32::from(*drive) - u32::from('A')))
            }))
        }

        fn path_exists(&self, path: &Path) -> bool {
            self.observed.borrow_mut().push(path.to_owned());
            self.existing.contains(&path_key(path, true))
        }

        fn path_is_dir(&self, path: &Path) -> bool {
            self.directories.contains(&path_key(path, true))
        }

        fn path_is_mount(&self, path: &Path) -> bool {
            self.mounts.contains(&path_key(path, true))
        }

        fn windows_volume_kind(&self, path: &Path) -> WindowsVolumeKind {
            self.volumes
                .get(&path_key(path, true))
                .copied()
                .unwrap_or(WindowsVolumeKind::Missing)
        }
    }

    fn server(mountpoint: &str) -> ServerConfig {
        ServerConfig {
            id: "alpha".into(),
            name: "Alpha Server".into(),
            mountpoint: mountpoint.into(),
            ..ServerConfig::default()
        }
    }

    #[test]
    fn disconnected_folder_link_still_occupies_its_mountpoint() {
        let temp = tempfile::tempdir().unwrap();
        let target = temp.path().join("target");
        let parent = temp.path().join("mnt");
        std::fs::create_dir(&parent).unwrap();
        let link = parent.join("Alpha_Server");
        std::fs::create_dir(&target).unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(&target, &link).unwrap();
        #[cfg(windows)]
        {
            // Directory junctions do not require the symlink privilege.
            let output = std::process::Command::new("cmd.exe")
                .args(["/D", "/C", "mklink", "/J"])
                .arg(&link)
                .arg(&target)
                .output()
                .unwrap();
            assert!(output.status.success(), "{output:?}");
        }
        std::fs::remove_dir(&target).unwrap();
        assert!(!link.exists());
        assert!(windows_path_occupied(&link));
        assert!(!windows_path_occupied(&target));
        #[cfg(windows)]
        {
            let probe = SystemMountpointProbe;
            assert!(probe.path_exists(&link));
            assert!(matches!(
                validate_custom_path(&link, true, &probe, |_| false),
                Err(MountpointError::WindowsTargetExists(_))
            ));
            assert!(matches!(
                prepare_mountpoint(&link),
                Err(MountpointError::WindowsTargetExists(_))
            ));
            let mut allocator = MountpointAllocator::new(temp.path().into(), true, &probe);
            assert_eq!(
                allocator.resolve(&server(HOME_MOUNTPOINT_VALUE)).unwrap(),
                parent.join("Alpha_Server-2")
            );
        }
    }

    #[test]
    fn drive_choices_use_a_complete_assignment_snapshot_without_probing_roots() {
        let occupied = (1 << 2) | (1 << 3) | (1 << 25);
        let choices = drive_letters_from_mask(occupied);
        assert_eq!(choices.first(), Some(&'Y'));
        assert_eq!(choices.last(), Some(&'E'));
        assert!(!choices.contains(&'D'));
        assert!(!choices.contains(&'Z'));
        assert_eq!(choices.len(), 21);
        assert_eq!(drive_letters_from_mask(0).len(), 23);
        assert!(drive_letters_from_mask(u32::MAX).is_empty());
    }

    #[test]
    fn batch_auto_drive_allocation_never_reuses_a_letter() {
        let probe = FakeProbe {
            drives: HashSet::from(['Z']),
            ..FakeProbe::default()
        };
        let mut allocator = MountpointAllocator::new(PathBuf::from("C:/Users/me"), true, &probe);

        assert_eq!(allocator.resolve(&server("")).unwrap(), PathBuf::from("Y:"));
        assert_eq!(
            allocator.resolve(&server("Auto")).unwrap(),
            PathBuf::from("X:")
        );
        assert!(matches!(
            allocator.resolve(&server("Z:")),
            Err(MountpointError::DriveInUse(_))
        ));
        assert!(probe.observed.borrow().is_empty());
    }

    #[test]
    fn incomplete_drive_snapshot_is_not_a_free_letter_or_a_readiness_result() {
        let probe = FakeProbe {
            drive_error: Some(1222),
            ..FakeProbe::default()
        };
        let mut allocator = MountpointAllocator::new(PathBuf::from("C:/Users/me"), true, &probe);
        for target in ["", "Auto", "Z:"] {
            assert_eq!(
                allocator.resolve(&server(target)),
                Err(MountpointError::WindowsDriveQuery {
                    api: "WNetEnumResourceW",
                    code: 1222,
                })
            );
        }
        assert!(probe.observed.borrow().is_empty());
    }

    #[cfg(windows)]
    #[test]
    #[ignore = "requires the same-logon SMB fixture in rust_windows_mount_smoke.ps1"]
    fn native_reserved_drive_is_unavailable() {
        use crate::runtime::{MountpointControl, SystemMountpointControl};

        let configured = std::env::var("SSH_MOUNTMATE_TEST_RESERVED_DRIVE").unwrap();
        let mapping_state = std::env::var("SSH_MOUNTMATE_TEST_MAPPING_STATE").unwrap();
        assert!(matches!(mapping_state.as_str(), "connected" | "remembered"));
        let drive = windows_drive(&configured).expect("fixture uses a drive letter");
        let probe = SystemMountpointProbe;
        assert!(drive_is_occupied(
            probe.windows_drive_occupancy().unwrap(),
            drive
        ));
        assert!(!available_windows_drive_letters().unwrap().contains(&drive));
        let mut allocator = MountpointAllocator::new(std::env::temp_dir(), true, &probe);
        let first = allocator.resolve(&server("")).unwrap();
        let second = allocator.resolve(&server("Auto")).unwrap();
        assert_ne!(first, second);
        assert_ne!(windows_drive(&first.to_string_lossy()), Some(drive));
        assert_ne!(windows_drive(&second.to_string_lossy()), Some(drive));
        assert!(matches!(
            allocator.resolve(&server(&configured)),
            Err(MountpointError::DriveInUse(_))
        ));
        assert!(matches!(
            SystemMountpointControl.prepare(Path::new(&configured)),
            Err(MountpointError::DriveInUse(_))
        ));
        let currently_logical = drive_is_occupied(windows_active_drive_mask().unwrap(), drive);
        if mapping_state == "remembered" && !currently_logical {
            assert!(!system_mountpoint_ready(Path::new(&configured)));
        }
        println!(
            "native {mapping_state} drive {drive}: is occupied across UI, allocator and prepare; current logical bit={currently_logical}"
        );
    }

    #[test]
    fn home_folder_is_stable_and_uniquely_reserved() {
        let probe = FakeProbe::default();
        let mut allocator = MountpointAllocator::new(PathBuf::from("/home/me"), false, &probe);

        assert_eq!(
            allocator.resolve(&server(HOME_MOUNTPOINT_VALUE)).unwrap(),
            PathBuf::from("/home/me/mnt/Alpha_Server")
        );
        assert_eq!(
            allocator.resolve(&server(HOME_MOUNTPOINT_VALUE)).unwrap(),
            PathBuf::from("/home/me/mnt/Alpha_Server-2")
        );
    }

    #[test]
    fn windows_folder_requires_existing_parent_and_missing_target() {
        let mut probe = FakeProbe::default();
        probe.existing.insert("c:/mounts".into());
        probe.directories.insert("c:/mounts".into());
        probe
            .volumes
            .insert("c:/mounts".into(), WindowsVolumeKind::Fixed);
        let mut allocator = MountpointAllocator::new(PathBuf::from("C:/Users/me"), true, &probe);

        assert_eq!(
            allocator.resolve(&server("C:\\mounts\\alpha")).unwrap(),
            PathBuf::from("C:\\mounts\\alpha")
        );
    }

    #[test]
    fn windows_folder_rejects_existing_target() {
        let mut probe = FakeProbe::default();
        probe.existing.insert("c:/mounts".into());
        probe.existing.insert("c:/mounts/alpha".into());
        probe
            .volumes
            .insert("c:/mounts".into(), WindowsVolumeKind::Fixed);
        let mut allocator = MountpointAllocator::new(PathBuf::from("C:/Users/me"), true, &probe);

        assert_eq!(
            allocator.resolve(&server("C:\\mounts\\alpha")),
            Err(MountpointError::WindowsTargetExists(PathBuf::from(
                "C:\\mounts\\alpha"
            )))
        );
    }

    #[test]
    fn windows_folder_rejects_missing_parent() {
        let probe = FakeProbe::default();
        let mut allocator = MountpointAllocator::new(PathBuf::from("C:/Users/me"), true, &probe);

        assert_eq!(
            allocator.resolve(&server("C:\\missing\\alpha")),
            Err(MountpointError::ParentMissing(PathBuf::from("C:\\missing")))
        );
    }

    #[test]
    fn custom_mountpoint_rejects_nonabsolute_path() {
        let probe = FakeProbe::default();
        let mut allocator = MountpointAllocator::new(PathBuf::from("/home/me"), false, &probe);

        assert_eq!(
            allocator.resolve(&server("relative/mount")),
            Err(MountpointError::NotAbsolute(PathBuf::from(
                "relative/mount"
            )))
        );
    }

    #[test]
    fn non_windows_custom_mountpoint_rejects_existing_non_directory() {
        let mut probe = FakeProbe::default();
        probe.existing.insert("/tmp/mount".into());
        let mut allocator = MountpointAllocator::new(PathBuf::from("/home/me"), false, &probe);

        assert_eq!(
            allocator.resolve(&server("/tmp/mount")),
            Err(MountpointError::NotDirectory(PathBuf::from("/tmp/mount")))
        );
    }

    #[test]
    fn windows_folder_rejects_remote_backing_volume() {
        let mut probe = FakeProbe::default();
        probe.existing.insert("z:/mounts".into());
        probe
            .volumes
            .insert("z:/mounts".into(), WindowsVolumeKind::Remote);
        let mut allocator = MountpointAllocator::new(PathBuf::from("C:/Users/me"), true, &probe);

        assert_eq!(
            allocator.resolve(&server("Z:\\mounts\\alpha")),
            Err(MountpointError::WindowsVolumeUnsupported {
                path: PathBuf::from("Z:\\mounts"),
                kind: WindowsVolumeKind::Remote,
            })
        );
    }

    #[test]
    fn windows_folder_rejects_missing_backing_volume() {
        let mut probe = FakeProbe::default();
        probe.existing.insert("c:/mounts".into());
        let mut allocator = MountpointAllocator::new(PathBuf::from("C:/Users/me"), true, &probe);

        assert_eq!(
            allocator.resolve(&server("C:\\mounts\\alpha")),
            Err(MountpointError::WindowsVolumeMissing(PathBuf::from(
                "C:\\mounts"
            )))
        );
    }

    #[test]
    fn windows_folder_rejects_unsupported_backing_volume() {
        let mut probe = FakeProbe::default();
        probe.existing.insert("e:/mounts".into());
        probe
            .volumes
            .insert("e:/mounts".into(), WindowsVolumeKind::Removable);
        let mut allocator = MountpointAllocator::new(PathBuf::from("C:/Users/me"), true, &probe);

        assert!(matches!(
            allocator.resolve(&server("E:\\mounts\\alpha")),
            Err(MountpointError::WindowsVolumeUnsupported {
                kind: WindowsVolumeKind::Removable,
                ..
            })
        ));
    }

    #[test]
    fn windows_folder_rejects_mounted_reparse_and_non_ntfs_backing_paths() {
        for kind in [
            WindowsVolumeKind::Mounted,
            WindowsVolumeKind::Reparse,
            WindowsVolumeKind::NonNtfs,
        ] {
            let mut probe = FakeProbe::default();
            probe.existing.insert("c:/mounts".into());
            probe.volumes.insert("c:/mounts".into(), kind);
            let mut allocator =
                MountpointAllocator::new(PathBuf::from("C:/Users/me"), true, &probe);

            assert_eq!(
                allocator.resolve(&server("C:\\mounts\\alpha")),
                Err(MountpointError::WindowsVolumeUnsupported {
                    path: PathBuf::from("C:\\mounts"),
                    kind,
                })
            );
        }
    }

    #[test]
    fn windows_folder_rejects_unc_before_parent_or_volume_probe() {
        let mut probe = FakeProbe::default();
        probe.existing.insert("//server/share".into());
        probe
            .volumes
            .insert("//server/share".into(), WindowsVolumeKind::Fixed);
        let mut allocator = MountpointAllocator::new(PathBuf::from("C:/Users/me"), true, &probe);

        assert_eq!(
            allocator.resolve(&server("\\\\server\\share\\alpha")),
            Err(MountpointError::WindowsUncPath(PathBuf::from(
                "\\\\server\\share\\alpha"
            )))
        );
    }

    #[test]
    fn drive_letter_mountpoints_skip_folder_volume_preflight() {
        let mut probe = FakeProbe::default();
        probe.volumes.insert("z:".into(), WindowsVolumeKind::Remote);
        let mut allocator = MountpointAllocator::new(PathBuf::from("C:/Users/me"), true, &probe);

        assert_eq!(allocator.resolve(&server("Z:")), Ok(PathBuf::from("Z:")));
    }

    #[cfg(windows)]
    #[test]
    fn native_volume_probe_resolves_the_current_windows_volume() {
        let current =
            std::env::current_dir().expect("Windows test process has a current directory");
        assert_ne!(
            system_windows_volume_kind(&current),
            WindowsVolumeKind::Missing
        );
    }

    #[test]
    fn custom_home_path_expands_before_validation() {
        let probe = FakeProbe::default();
        let mut allocator = MountpointAllocator::new(PathBuf::from("/home/me"), false, &probe);

        assert_eq!(
            allocator.resolve(&server("~/custom/alpha")).unwrap(),
            PathBuf::from("/home/me/custom/alpha")
        );
    }
}
