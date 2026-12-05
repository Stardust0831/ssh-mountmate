use super::*;
use rustix::fs::{StatFs, fstatfs};
use std::ffi::OsStr;
use std::os::fd::AsRawFd;
use std::os::unix::{ffi::OsStrExt, fs::MetadataExt};

fn field<const N: usize>(s: &[i8; N]) -> &[u8] {
    // Darwin statfs strings are bounded NUL-terminated char arrays. A full
    // array can be truncated and cannot authenticate a name.
    let len = s.iter().position(|&v| v == 0).unwrap_or(0);
    unsafe { std::slice::from_raw_parts(s.as_ptr().cast(), len) }
}

fn fsid(info: &StatFs) -> u64 {
    // Darwin's fsid_t is an opaque pair of int32_t; preserve both words.
    unsafe { std::mem::transmute::<_, u64>(info.f_fsid) }
}

fn has_volume_name(file: &File, expected: &[u8]) -> bool {
    let mut attrs = libc::attrlist {
        bitmapcount: libc::ATTR_BIT_MAP_COUNT as u16,
        volattr: libc::ATTR_VOL_INFO | libc::ATTR_VOL_NAME,
        reserved: 0,
        commonattr: 0,
        dirattr: 0,
        fileattr: 0,
        forkattr: 0,
    };
    // getattrlist returns the result size, then an attrreference_t with its
    // offset relative to that reference, and a NUL-terminated name.
    let mut buffer = [0u8; 2048];
    if unsafe {
        libc::fgetattrlist(
            file.as_raw_fd(),
            (&raw mut attrs).cast(),
            buffer.as_mut_ptr().cast(),
            buffer.len(),
            0,
        )
    } != 0
    {
        return false;
    }
    let total = u32::from_ne_bytes(buffer[..4].try_into().unwrap()) as usize;
    let offset = i32::from_ne_bytes(buffer[4..8].try_into().unwrap());
    let size = u32::from_ne_bytes(buffer[8..12].try_into().unwrap()) as usize;
    let Some(begin) = 4usize.checked_add_signed(offset as isize) else {
        return false;
    };
    buffer
        .get(..total)
        .and_then(|b| b.get(begin..))
        .and_then(|b| b.get(..size))
        .and_then(|name| name.strip_suffix(b"\0"))
        == Some(expected)
}

fn matching_source(
    file: &File,
    kind: &[u8],
    source: &[u8],
    device: &str,
    backend: MountBackend,
    label: &str,
) -> bool {
    if kind == b"nfs" {
        // Rclone nfsmount exports its volume name. FUSE-T may instead publish
        // it as the mounted volume's name. The scoped label includes the launch tag.
        let export = [b"localhost:".as_slice(), b"127.0.0.1:", b"[::1]:"]
            .into_iter()
            .find_map(|host| source.strip_prefix(host));
        return export.is_some_and(|path| {
            let label = label.replace([':', '/'], " ");
            let label = label.trim().as_bytes();
            path == label
                || path.strip_prefix(b"/") == Some(label)
                || (backend == MountBackend::Fuse && has_volume_name(file, label))
        });
    }
    backend == MountBackend::Fuse
        && matches!(
            kind,
            b"macfuse" | b"osxfuse" | b"macfuse_rclone" | b"fusefs"
        )
        && source == device.as_bytes()
}

fn identity(file: &File, info: &StatFs) -> io::Result<MountIdentity> {
    let stat = file.metadata()?;
    Ok(MountIdentity {
        volume: format!("{}:{}", fsid(info), stat.dev()),
        root_id: stat.ino(),
    })
}

pub(super) fn open_root(
    path: &Path,
    device: &str,
    backend: MountBackend,
    label: &str,
) -> io::Result<MountedRoot> {
    let file = unix_open(path)?;
    let tag = uuid::Uuid::parse_str(device).map_err(|_| changed())?;
    if !label.ends_with(&format!(" [{:016x}]", tag.as_u64_pair().0)) {
        return Err(changed());
    }
    let info = fstatfs(&file)?;
    if !matching_source(
        &file,
        field(&info.f_fstypename),
        field(&info.f_mntfromname),
        device,
        backend,
        label,
    ) {
        return Err(changed());
    }
    // A firmlink can give the same root a different spelling in statfs.
    let mounted_at = field(&info.f_mntonname);
    if mounted_at.is_empty() || mounted_at.len() + 1 == info.f_mntonname.len() {
        return Err(changed());
    }
    let reported_root = unix_open(Path::new(OsStr::from_bytes(mounted_at)))?;
    let root_identity = identity(&file, &info)?;
    if identity(&reported_root, &fstatfs(&reported_root)?)? != root_identity {
        return Err(changed());
    }
    Ok(MountedRoot {
        identity: root_identity,
        file,
        path: path.to_owned(),
    })
}

pub(super) fn open_child(root: &MountedRoot, parent: &File, name: &str) -> io::Result<File> {
    let file = unix_child(parent, name)?;
    if fsid(&fstatfs(&file)?) != fsid(&fstatfs(&root.file)?) {
        return Err(changed());
    }
    Ok(file)
}

#[cfg(test)]
pub(super) fn test_root(path: &Path) -> io::Result<MountedRoot> {
    let file = unix_open(path)?;
    Ok(MountedRoot {
        identity: identity(&file, &fstatfs(&file)?)?,
        file,
        path: path.to_owned(),
    })
}
