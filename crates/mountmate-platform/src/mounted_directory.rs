use std::io;
use std::sync::atomic::{AtomicU8, Ordering};

#[cfg(not(target_os = "linux"))]
use mountmate_core::mounted_directory::MountedDirectory;
use mountmate_core::mounted_directory::{MountedRoot, resolve_mounted_directory};
use mountmate_core::sai_directory::SaiDirectory;

/// One directory request, shared by the GUI and its native dispatch.
#[derive(Default)]
pub struct DirectoryDispatch(AtomicU8);

impl DirectoryDispatch {
    const READY: u8 = 0;
    const DISPATCHED: u8 = 1;
    const CANCELLED: u8 = 2;

    pub fn cancel(&self) {
        self.0.store(Self::CANCELLED, Ordering::Release);
    }

    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::Acquire) == Self::CANCELLED
    }

    /// Called only after native preparation. Cancellation and the handoff have
    /// one atomic order; cancellation after commitment cannot recall Explorer/Finder.
    fn dispatch<T>(&self, open: impl FnOnce() -> T) -> io::Result<T> {
        self.0
            .compare_exchange(
                Self::READY,
                Self::DISPATCHED,
                Ordering::AcqRel,
                Ordering::Acquire,
            )
            .map_err(|_| io::Error::from(io::ErrorKind::Interrupted))?;
        Ok(open())
    }
}

/// Called after checking the current grant and observing the exact mount.
pub fn open_mounted_directory(
    root: &MountedRoot,
    directory: &SaiDirectory,
    dispatch: &DirectoryDispatch,
) -> io::Result<()> {
    let folder = resolve_mounted_directory(root, directory)?;
    if dispatch.is_cancelled() {
        return Err(io::ErrorKind::Interrupted.into());
    }
    #[cfg(target_os = "linux")]
    {
        linux::open_folder(&folder, dispatch)
    }
    #[cfg(not(target_os = "linux"))]
    {
        open_folder(&folder, dispatch)
    }
}

#[cfg(target_os = "linux")]
#[path = "mounted_directory_linux.rs"]
mod linux;

#[cfg(target_os = "macos")]
fn open_folder(directory: &MountedDirectory, dispatch: &DirectoryDispatch) -> io::Result<()> {
    use objc2_app_kit::NSWorkspace;
    use objc2_foundation::{NSString, NSURL};
    use std::os::unix::fs::MetadataExt;

    let opened = directory.file().metadata()?;
    // Finder's folder-only API takes a path. Darwin's /.vol namespace names
    // the object by volume/device and inode, even when its original name moves.
    let object_path = format!("/.vol/{}/{}", opened.dev(), opened.ino());
    let object = std::fs::metadata(&object_path)?;
    if !object.is_dir() || (opened.dev(), opened.ino()) != (object.dev(), object.ino()) {
        return Err(io::Error::other("directory changed before opening"));
    }
    let reference = |path: &NSString| {
        NSURL::fileURLWithPath_isDirectory(path, true)
            .fileReferenceURL()
            .filter(|url| url.isFileReferenceURL())
            .ok_or_else(|| io::Error::other("volume does not provide stable directory references"))
    };
    let original_path = directory
        .path()
        .to_str()
        .ok_or(io::ErrorKind::InvalidInput)?;
    let object_path = NSString::from_str(&object_path);
    if reference(&NSString::from_str(original_path))? != reference(&object_path)? {
        return Err(io::Error::other("directory changed before opening"));
    }
    let workspace = NSWorkspace::sharedWorkspace();
    if dispatch.dispatch(|| workspace.selectFile_inFileViewerRootedAtPath(None, &object_path))? {
        Ok(())
    } else {
        Err(io::Error::other("file viewer could not open the directory"))
    }
}

#[cfg(windows)]
fn open_folder(directory: &MountedDirectory, dispatch: &DirectoryDispatch) -> io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    use windows::Win32::System::Com::{
        CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoCreateInstance,
        CoInitializeEx, CoUninitialize,
    };
    use windows::Win32::System::Variant::VARIANT;
    use windows::Win32::UI::Shell::{IShellDispatch, Shell};
    use windows::core::BSTR;

    let name = directory
        .path()
        .as_os_str()
        .encode_wide()
        .collect::<Vec<_>>();
    // Explore is the folder-specific Shell automation method. Do not launch
    // the default verb for a path supplied by a desktop link.
    let initialized =
        unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) };
    initialized.ok().map_err(io::Error::other)?;
    let result = (|| {
        let shell: IShellDispatch = unsafe { CoCreateInstance(&Shell, None, CLSCTX_INPROC_SERVER) }
            .map_err(io::Error::other)?;
        let folder = VARIANT::from(BSTR::from_wide(&name));
        dispatch
            .dispatch(|| unsafe { shell.Explore(&folder) })?
            .map_err(io::Error::other)
    })();
    unsafe { CoUninitialize() };
    result
}

#[cfg(test)]
mod tests {
    use super::DirectoryDispatch;
    use std::cell::Cell;
    use std::io::ErrorKind;
    use std::sync::mpsc;
    use std::thread;
    use std::time::Duration;

    #[test]
    fn directory_dispatch_opens_once() {
        let request = DirectoryDispatch::default();
        let count = Cell::new(0);
        let native_open = || count.set(count.get() + 1);
        request.dispatch(native_open).unwrap();
        assert_eq!(
            request.dispatch(native_open).unwrap_err().kind(),
            ErrorKind::Interrupted
        );
        assert_eq!(count.get(), 1);
    }

    #[test]
    fn cancel_after_directory_preparation_prevents_native_dispatch() {
        let request = DirectoryDispatch::default();
        let (prepared, ready) = mpsc::channel();
        let (resume, resumed) = mpsc::channel();
        thread::scope(|threads| {
            let worker_request = &request;
            let worker = threads.spawn(move || {
                let folder = "prepared folder";
                prepared.send(()).unwrap();
                resumed.recv_timeout(Duration::from_secs(5)).unwrap();
                worker_request.dispatch(|| panic!("unexpected open of {folder}"))
            });
            ready.recv_timeout(Duration::from_secs(5)).unwrap();
            request.cancel();
            resume.send(()).unwrap();
            assert_eq!(
                worker.join().unwrap().unwrap_err().kind(),
                ErrorKind::Interrupted
            );
        });
    }

    #[test]
    fn superseding_a_committed_directory_dispatch_does_not_wait_or_dispatch_it_again() {
        let original = DirectoryDispatch::default();
        let (dispatched, entered) = mpsc::channel();
        let (finish, finished) = mpsc::channel();
        thread::scope(|threads| {
            let worker_request = &original;
            let worker = threads.spawn(move || {
                worker_request.dispatch(|| {
                    dispatched.send(()).unwrap();
                    finished.recv_timeout(Duration::from_secs(5)).unwrap();
                    "original"
                })
            });
            entered.recv_timeout(Duration::from_secs(5)).unwrap();
            original.cancel();
            assert!(original.is_cancelled());
            assert!(original.dispatch(|| panic!("duplicate open")).is_err());
            let replacement = DirectoryDispatch::default();
            assert_eq!(
                replacement.dispatch(|| "replacement").unwrap(),
                "replacement"
            );
            finish.send(()).unwrap();
            assert_eq!(worker.join().unwrap().unwrap(), "original");
        });
    }
}
