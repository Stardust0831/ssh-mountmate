use std::io;
use std::path::{Path, PathBuf};

use crate::sai_directory::SaiDirectory;

/// Resolve beneath an already observed, authorized mount. Use the directory
/// handle while dispatching to the file manager; never open a document by URL.
pub struct MountedDirectory {
    file: std::fs::File,
    path: PathBuf,
    #[cfg(windows)]
    _ancestors: Vec<std::fs::File>,
}

impl MountedDirectory {
    pub fn file(&self) -> &std::fs::File {
        &self.file
    }

    pub fn path(&self) -> &Path {
        &self.path
    }
}

pub fn resolve_mounted_directory(
    mountpoint: &Path,
    directory: &SaiDirectory,
) -> io::Result<MountedDirectory> {
    #[cfg(windows)]
    let drive_root = mountpoint.to_str().and_then(|path| {
        let bytes = path.as_bytes();
        (bytes.len() == 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':')
            .then(|| PathBuf::from(format!("{path}\\")))
    });
    #[cfg(windows)]
    let mountpoint = drive_root.as_deref().unwrap_or(mountpoint);
    if !mountpoint.is_absolute() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "mountpoint must be absolute",
        ));
    }
    resolve(mountpoint, directory.subpath())
}

#[cfg(unix)]
fn resolve(mountpoint: &Path, relative: &str) -> io::Result<MountedDirectory> {
    use rustix::fs::{Mode, OFlags, open, openat};
    use std::os::unix::fs::MetadataExt;

    let flags = OFlags::RDONLY | OFlags::DIRECTORY | OFlags::CLOEXEC | OFlags::NOFOLLOW;
    let root = std::fs::File::from(open(mountpoint, flags, Mode::empty())?);
    let device = root.metadata()?.dev();
    let mut file = root;
    let mut path = mountpoint.to_owned();
    for name in relative.split('/').filter(|name| !name.is_empty()) {
        file = openat(&file, name, flags, Mode::empty())?.into();
        if file.metadata()?.dev() != device {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "nested mount",
            ));
        }
        path.push(name);
    }
    Ok(MountedDirectory { file, path })
}

#[cfg(windows)]
fn resolve(mountpoint: &Path, relative: &str) -> io::Result<MountedDirectory> {
    use std::fs::{File, OpenOptions};
    use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
    use windows_sys::Win32::Storage::FileSystem::{
        FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT,
        FILE_READ_ATTRIBUTES, FILE_SHARE_READ,
    };

    let open_directory = |path: &Path, flags| -> io::Result<File> {
        let file = OpenOptions::new()
            .access_mode(FILE_READ_ATTRIBUTES)
            .share_mode(FILE_SHARE_READ)
            .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | flags)
            .open(path)?;
        let meta = file.metadata()?;
        if !meta.is_dir()
            || (flags != 0 && meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0)
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "expected a directory on this mount",
            ));
        }
        Ok(file)
    };
    // The mounted root itself can be a WinFsp mount point. Children may not
    // redirect through junctions, and held handles deny retagging/rename.
    let mut path = mountpoint.to_owned();
    let mut file = open_directory(&path, 0)?;
    let mut ancestors = Vec::new();
    for name in relative.split('/').filter(|name| !name.is_empty()) {
        path.push(name);
        ancestors.push(file);
        file = open_directory(&path, FILE_FLAG_OPEN_REPARSE_POINT)?;
    }
    Ok(MountedDirectory {
        file,
        path,
        _ancestors: ancestors,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn opens_existing_directories_relative_to_the_observed_root() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("mounted");
        let nested = root.join("shared").join("notes \u{7b14}\u{8bb0}");
        fs::create_dir_all(&nested).unwrap();
        fs::write(root.join("file"), b"contents").unwrap();
        assert_eq!(resolve(&root, "").unwrap().path(), root);
        assert_eq!(
            resolve(&root, "shared/notes \u{7b14}\u{8bb0}")
                .unwrap()
                .path(),
            nested
        );
        assert!(resolve(&root, "file").is_err());
        assert!(resolve(&root, "missing").is_err());
    }

    #[cfg(unix)]
    #[test]
    fn refuses_a_redirect_through_another_directory() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("mounted");
        let other = tmp.path().join("elsewhere");
        fs::create_dir(&root).unwrap();
        fs::create_dir_all(other.join("child")).unwrap();
        std::os::unix::fs::symlink(other, root.join("link")).unwrap();
        assert!(resolve(&root, "link").is_err());
        assert!(resolve(&root, "link/child").is_err());
    }

    #[cfg(windows)]
    #[test]
    fn refuses_a_junction_to_another_directory() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("mounted");
        fs::create_dir(&root).unwrap();
        fs::create_dir_all(tmp.path().join("elsewhere/child")).unwrap();
        let junction = std::process::Command::new("cmd.exe")
            .current_dir(&root)
            .args(["/d", "/c", "mklink /J link ..\\elsewhere"])
            .output()
            .unwrap();
        assert!(junction.status.success());
        assert!(resolve(&root, "link").is_err());
        assert!(resolve(&root, "link/child").is_err());
    }
}
