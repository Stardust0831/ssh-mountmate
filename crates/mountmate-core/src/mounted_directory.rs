use std::fs::File;
use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::model::MountBackend;
use crate::sai_directory::SaiDirectory;

#[cfg(target_os = "linux")]
#[path = "mounted_directory/linux.rs"]
mod native;
#[cfg(target_os = "macos")]
#[path = "mounted_directory/macos.rs"]
mod native;
#[cfg(windows)]
#[path = "mounted_directory/windows.rs"]
mod native;

/// A kernel-observed mount instance, recorded alongside the authenticated process.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MountIdentity {
    volume: String,
    root_id: u64,
}

#[derive(Debug)]
pub struct MountedRoot {
    file: File,
    path: PathBuf,
    identity: MountIdentity,
}

impl MountedRoot {
    pub fn open(
        mountpoint: &Path,
        device: &str,
        backend: MountBackend,
        volume_name: &str,
    ) -> io::Result<Self> {
        native::open_root(mountpoint, device, backend, volume_name)
    }

    pub fn identity(&self) -> &MountIdentity {
        &self.identity
    }
}

pub struct MountedDirectory {
    file: File,
    path: PathBuf,
    #[cfg(windows)]
    _ancestors: Vec<File>,
}

impl MountedDirectory {
    pub fn file(&self) -> &File {
        &self.file
    }

    pub fn path(&self) -> &Path {
        &self.path
    }
}

fn changed() -> io::Error {
    io::Error::new(
        io::ErrorKind::PermissionDenied,
        "expected mounted volume is no longer present",
    )
}

/// Descend from the same directory handle that was checked against the runtime.
pub fn resolve_mounted_directory(
    root: &MountedRoot,
    directory: &SaiDirectory,
) -> io::Result<MountedDirectory> {
    let mut file = root.file.try_clone()?;
    let mut path = root.path.clone();
    #[cfg(windows)]
    let mut ancestors = Vec::new();
    for name in directory.subpath().split('/').filter(|s| !s.is_empty()) {
        let next = native::open_child(root, &file, name)?;
        #[cfg(windows)]
        ancestors.push(file);
        file = next;
        path.push(name);
    }
    Ok(MountedDirectory {
        file,
        path,
        #[cfg(windows)]
        _ancestors: ancestors,
    })
}

#[cfg(unix)]
fn unix_open(path: &Path) -> io::Result<File> {
    if !path.is_absolute() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "mountpoint must be absolute",
        ));
    }
    Ok(rustix::fs::open(path, unix_flags(), rustix::fs::Mode::empty())?.into())
}

#[cfg(unix)]
fn unix_flags() -> rustix::fs::OFlags {
    use rustix::fs::OFlags;
    OFlags::RDONLY | OFlags::DIRECTORY | OFlags::CLOEXEC | OFlags::NOFOLLOW
}

#[cfg(unix)]
fn unix_child(parent: &File, name: &str) -> io::Result<File> {
    Ok(rustix::fs::openat(parent, name, unix_flags(), rustix::fs::Mode::empty())?.into())
}

#[cfg(test)]
pub(crate) fn open_test_directory(path: &Path) -> io::Result<MountedRoot> {
    native::test_root(path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn at(root: &MountedRoot, subpath: &str) -> io::Result<MountedDirectory> {
        let uri = format!(
            "ssh-mountmate://open?site=example&root={}&subpath={subpath}",
            "a".repeat(64)
        );
        resolve_mounted_directory(root, &SaiDirectory::from_uri(&uri).unwrap())
    }

    #[test]
    fn opens_only_directories_relative_to_the_observed_root() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("mounted");
        let nested = path.join("shared").join("notes \u{7b14}\u{8bb0}");
        fs::create_dir_all(&nested).unwrap();
        fs::write(path.join("file"), b"contents").unwrap();
        let root = open_test_directory(&path).unwrap();
        assert_eq!(at(&root, "").unwrap().path(), path);
        assert_eq!(
            at(&root, "shared/notes%20%E7%AC%94%E8%AE%B0")
                .unwrap()
                .path(),
            nested
        );
        assert!(at(&root, "file").is_err());
        assert!(at(&root, "missing").is_err());
        let launch = uuid::Uuid::new_v4();
        let label = format!("example [{:016x}]", launch.as_u64_pair().0);
        assert!(MountedRoot::open(&path, &launch.to_string(), MountBackend::Fuse, &label).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn replacement_cannot_redirect_a_held_root() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("mounted");
        fs::create_dir_all(path.join("original")).unwrap();
        let root = open_test_directory(&path).unwrap();
        assert_eq!(
            root.identity(),
            open_test_directory(&path).unwrap().identity()
        );
        fs::rename(&path, tmp.path().join("previous")).unwrap();
        assert!(open_test_directory(&path).is_err());
        fs::create_dir_all(path.join("different")).unwrap();
        assert_ne!(
            root.identity(),
            open_test_directory(&path).unwrap().identity()
        );
        assert!(at(&root, "original").is_ok());
        assert!(at(&root, "different").is_err());
        std::os::unix::fs::symlink(&path, tmp.path().join("previous/redirect")).unwrap();
        assert!(at(&root, "redirect/different").is_err());
    }

    #[cfg(windows)]
    #[test]
    fn refuses_a_junction_to_another_directory() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("mounted");
        fs::create_dir(&path).unwrap();
        fs::create_dir_all(tmp.path().join("elsewhere/child")).unwrap();
        let junction = std::process::Command::new("cmd.exe")
            .current_dir(&path)
            .args(["/d", "/c", "mklink /J link ..\\elsewhere"])
            .output()
            .unwrap();
        assert!(junction.status.success());
        let root = open_test_directory(&path).unwrap();
        assert!(at(&root, "link").is_err());
        assert!(at(&root, "link/child").is_err());
    }
}
