use super::*;
use std::{
    ffi::{OsStr, OsString},
    fs::OpenOptions,
    os::windows::{
        ffi::{OsStrExt, OsStringExt},
        fs::{MetadataExt, OpenOptionsExt},
        io::{AsRawHandle, FromRawHandle},
    },
    ptr::null_mut,
};
use windows_sys::{
    Wdk::{
        Foundation::OBJECT_ATTRIBUTES,
        Storage::FileSystem::{
            FILE_DIRECTORY_FILE, FILE_OPEN_REPARSE_POINT, FILE_SYNCHRONOUS_IO_NONALERT,
            FileFsDeviceInformation, NtOpenFile, NtQueryVolumeInformationFile,
        },
        System::SystemServices::{FILE_FS_DEVICE_INFORMATION, FILE_REMOTE_DEVICE},
    },
    Win32::{
        Foundation::{OBJ_CASE_INSENSITIVE, RtlNtStatusToDosError, UNICODE_STRING},
        Storage::FileSystem::{
            BY_HANDLE_FILE_INFORMATION, FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_BACKUP_SEMANTICS,
            FILE_READ_ATTRIBUTES, FILE_SHARE_READ, FILE_TRAVERSE, GetFileInformationByHandle,
            GetFinalPathNameByHandleW, GetVolumeInformationByHandleW, QueryDosDeviceW, SYNCHRONIZE,
            VOLUME_NAME_NT,
        },
        System::IO::IO_STATUS_BLOCK,
    },
};

fn directory(path: &Path) -> io::Result<File> {
    let file = OpenOptions::new()
        .access_mode(FILE_READ_ATTRIBUTES | FILE_TRAVERSE)
        .share_mode(FILE_SHARE_READ)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS)
        .open(path)?;
    if !file.metadata()?.is_dir() {
        return Err(changed());
    }
    Ok(file)
}

fn file_id(file: &File) -> io::Result<(u32, u64)> {
    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    if unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut info) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok((
        info.dwVolumeSerialNumber,
        u64::from(info.nFileIndexHigh) << 32 | u64::from(info.nFileIndexLow),
    ))
}

fn is_rclone(file: &File, expected_serial: u32) -> io::Result<bool> {
    let mut name = [0u16; 261];
    let mut serial = 0;
    if unsafe {
        GetVolumeInformationByHandleW(
            file.as_raw_handle(),
            null_mut(),
            0,
            &mut serial,
            null_mut(),
            null_mut(),
            name.as_mut_ptr(),
            name.len() as u32,
        )
    } == 0
    {
        return Err(io::Error::last_os_error());
    }
    let len = name.iter().position(|&v| v == 0).ok_or_else(changed)?;
    Ok(serial == expected_serial
        && String::from_utf16_lossy(&name[..len]).eq_ignore_ascii_case("FUSE-rclone"))
}

// A WinFsp disk device, or its per-mount MUP link in network mode, is named
// \Device\Volume{GUID}. Unlike a drive letter, this name dies with the mount.
fn volume_path(target: &[u16], network: bool) -> Option<PathBuf> {
    let name = String::from_utf16(target).ok()?;
    let body = name.strip_prefix(r"\Device\Volume{")?;
    let (guid, suffix) = body.split_once('}')?;
    uuid::Uuid::parse_str(guid).ok()?;
    let suffix = suffix.trim_end_matches('\\');
    let valid_network_root = suffix
        .strip_prefix('\\')
        .and_then(|p| p.split_once('\\'))
        .is_some_and(|(server, share)| {
            !server.is_empty() && !share.is_empty() && !share.contains('\\')
        });
    if (network && !valid_network_root) || (!network && !suffix.is_empty()) {
        return None;
    }
    let mut path = PathBuf::from(format!(r"\\?\GLOBALROOT{name}"));
    path.push("");
    Some(path)
}

fn stable_volume(file: &File, mountpoint: &Path) -> io::Result<PathBuf> {
    let mut device = FILE_FS_DEVICE_INFORMATION::default();
    let status = unsafe {
        NtQueryVolumeInformationFile(
            file.as_raw_handle(),
            &mut IO_STATUS_BLOCK::default(),
            (&raw mut device).cast(),
            size_of_val(&device) as u32,
            FileFsDeviceInformation,
        )
    };
    check_status(status)?;
    let network = device.Characteristics & FILE_REMOTE_DEVICE != 0;
    let mut name = vec![0u16; 32768];
    let len = unsafe {
        GetFinalPathNameByHandleW(
            file.as_raw_handle(),
            name.as_mut_ptr(),
            name.len() as u32,
            VOLUME_NAME_NT,
        )
    } as usize;
    if len != 0
        && len < name.len()
        && let Some(path) = volume_path(&name[..len], network)
    {
        return Ok(path);
    }
    // The network redirector may report the common MUP device instead. Get
    // WinFsp's per-volume path for this drive and verify its opened handle below.
    let drive: Vec<_> = mountpoint.as_os_str().encode_wide().collect();
    if !matches!(drive.as_slice(), [_, 58] | [_, 58, 92]) {
        return Err(changed());
    }
    let alias = [drive[0], drive[1], 0];
    let len = unsafe { QueryDosDeviceW(alias.as_ptr(), name.as_mut_ptr(), name.len() as u32) };
    if len == 0 {
        return Err(io::Error::last_os_error());
    }
    let end = name[..len as usize]
        .iter()
        .position(|&v| v == 0)
        .ok_or_else(changed)?;
    volume_path(&name[..end], network).ok_or_else(changed)
}

fn check_status(status: i32) -> io::Result<()> {
    if status < 0 {
        return Err(io::Error::from_raw_os_error(
            unsafe { RtlNtStatusToDosError(status) } as i32,
        ));
    }
    Ok(())
}

pub(super) fn open_root(
    path: &Path,
    device: &str,
    backend: MountBackend,
    _: &str,
) -> io::Result<MountedRoot> {
    let tag = uuid::Uuid::parse_str(device).map_err(|_| changed())?;
    let serial = tag.as_fields().0.max(1);
    let wide: Vec<_> = path.as_os_str().encode_wide().collect();
    let path = if matches!(wide.as_slice(), [_, 58]) {
        let mut drive = OsString::from_wide(&wide);
        drive.push("\\");
        PathBuf::from(drive)
    } else {
        path.to_owned()
    };
    if !path.is_absolute() || backend != MountBackend::Fuse {
        return Err(changed());
    }
    let original = directory(&path)?;
    if !is_rclone(&original, serial)? {
        return Err(changed());
    }
    let path = stable_volume(&original, &path)?;
    let file = directory(&path)?;
    let original_id = file_id(&original)?;
    if !is_rclone(&file, serial)? || file_id(&file)? != original_id {
        return Err(changed());
    }
    let identity = MountIdentity {
        volume: path.to_string_lossy().into_owned(),
        root_id: original_id.1,
    };
    Ok(MountedRoot {
        file,
        path,
        identity,
    })
}

pub(super) fn open_child(_: &MountedRoot, parent: &File, name: &str) -> io::Result<File> {
    let mut wide: Vec<u16> = OsStr::new(name).encode_wide().collect();
    let len =
        u16::try_from(wide.len() * size_of::<u16>()).map_err(|_| io::ErrorKind::InvalidInput)?;
    let name = UNICODE_STRING {
        Length: len,
        MaximumLength: len,
        Buffer: wide.as_mut_ptr(),
    };
    let attrs = OBJECT_ATTRIBUTES {
        Length: size_of::<OBJECT_ATTRIBUTES>() as u32,
        RootDirectory: parent.as_raw_handle(),
        ObjectName: &name,
        Attributes: OBJ_CASE_INSENSITIVE,
        ..Default::default()
    };
    let mut handle = null_mut();
    let status = unsafe {
        NtOpenFile(
            &mut handle,
            FILE_READ_ATTRIBUTES | FILE_TRAVERSE | SYNCHRONIZE,
            &attrs,
            &mut IO_STATUS_BLOCK::default(),
            FILE_SHARE_READ,
            FILE_DIRECTORY_FILE | FILE_OPEN_REPARSE_POINT | FILE_SYNCHRONOUS_IO_NONALERT,
        )
    };
    check_status(status)?;
    let file = unsafe { File::from_raw_handle(handle) };
    let meta = file.metadata()?;
    if !meta.is_dir() || meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
        return Err(changed());
    }
    Ok(file)
}

#[cfg(test)]
pub(super) fn test_root(path: &Path) -> io::Result<MountedRoot> {
    let file = directory(path)?;
    let (serial, root_id) = file_id(&file)?;
    let identity = MountIdentity {
        volume: serial.to_string(),
        root_id,
    };
    Ok(MountedRoot {
        file,
        path: path.to_owned(),
        identity,
    })
}
