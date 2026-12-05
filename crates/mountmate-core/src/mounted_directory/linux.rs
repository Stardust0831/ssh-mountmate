use super::*;
use std::ffi::OsStr;
use std::os::fd::AsRawFd;
use std::os::unix::{ffi::OsStrExt, fs::MetadataExt};

fn mount_id(file: &File) -> io::Result<u64> {
    let info = std::fs::read_to_string(format!("/proc/self/fdinfo/{}", file.as_raw_fd()))?;
    info.lines()
        .find_map(|s| s.strip_prefix("mnt_id:"))
        .and_then(|s| s.trim().parse().ok())
        .ok_or_else(changed)
}

// mountinfo quotes exactly these four bytes in both the mountpoint and source.
fn field_matches(mut field: &[u8], expected: &[u8]) -> bool {
    for &byte in expected {
        let encoded: &[u8] = match byte {
            b' ' => br"\040",
            b'\t' => br"\011",
            b'\n' => br"\012",
            b'\\' => br"\134",
            _ => std::slice::from_ref(&byte),
        };
        let Some(rest) = field.strip_prefix(encoded) else {
            return false;
        };
        field = rest;
    }
    field.is_empty()
}

fn is_expected_mount(table: &[u8], id: u64, path: &OsStr, device: &str) -> bool {
    let id = id.to_string();
    table.split(|&b| b == b'\n').any(|line| {
        let mut fields = line.split(|&b| b == b' ');
        fields.next() == Some(id.as_bytes())
            && fields.nth(2) == Some(b"/")
            && fields
                .next()
                .is_some_and(|p| field_matches(p, path.as_bytes()))
            && fields.any(|f| f == b"-")
            && fields.next() == Some(b"fuse.rclone")
            && fields
                .next()
                .is_some_and(|f| field_matches(f, device.as_bytes()))
    })
}

fn identity(file: &File, id: u64) -> io::Result<MountIdentity> {
    let stat = file.metadata()?;
    Ok(MountIdentity {
        volume: format!("{id}:{}", stat.dev()),
        root_id: stat.ino(),
    })
}

pub(super) fn open_root(
    path: &Path,
    device: &str,
    backend: MountBackend,
    _: &str,
) -> io::Result<MountedRoot> {
    let file = unix_open(path)?;
    let id = mount_id(&file)?;
    let path = path.canonicalize()?;
    let table = std::fs::read("/proc/self/mountinfo")?;
    if backend != MountBackend::Fuse || !is_expected_mount(&table, id, path.as_os_str(), device) {
        return Err(changed());
    }
    Ok(MountedRoot {
        identity: identity(&file, id)?,
        file,
        path,
    })
}

pub(super) fn open_child(root: &MountedRoot, parent: &File, name: &str) -> io::Result<File> {
    let file = unix_child(parent, name)?;
    if mount_id(&file)? != mount_id(&root.file)? {
        return Err(changed());
    }
    Ok(file)
}

#[cfg(test)]
pub(super) fn test_root(path: &Path) -> io::Result<MountedRoot> {
    let file = unix_open(path)?;
    Ok(MountedRoot {
        identity: identity(&file, mount_id(&file)?)?,
        file,
        path: path.to_owned(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn matches_the_open_descriptor_to_its_rclone_mount_and_source() {
        let mounts = b"14 1 0:1 / /mnt/test\\040mount rw shared:9 - fuse.rclone target rw\n\
                       15 1 0:2 / /mnt/test\\040mount rw - fuse.rclone different rw\n\
                       16 1 0:3 / /mnt/test\\040mount rw - ext4 target rw";
        let path = OsStr::new("/mnt/test mount");
        assert!(is_expected_mount(mounts, 14, path, "target"));
        assert!(!is_expected_mount(mounts, 15, path, "target"));
        assert!(!is_expected_mount(mounts, 16, path, "target"));
        assert!(!is_expected_mount(
            mounts,
            14,
            OsStr::new("/mnt/elsewhere"),
            "target"
        ));
        assert!(!is_expected_mount(mounts, 27, path, "target"));
    }
}
