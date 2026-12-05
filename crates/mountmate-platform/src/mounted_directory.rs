use std::io;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

#[cfg(not(target_os = "linux"))]
use mountmate_core::mounted_directory::MountedDirectory;
use mountmate_core::mounted_directory::resolve_mounted_directory;
use mountmate_core::sai_directory::SaiDirectory;

/// Called after checking the current grant and observing the exact mount.
pub fn open_mounted_directory(
    mountpoint: &Path,
    directory: &SaiDirectory,
    active: &AtomicBool,
) -> io::Result<()> {
    let folder = resolve_mounted_directory(mountpoint, directory)?;
    if !active.load(Ordering::Acquire) {
        return Err(io::ErrorKind::Interrupted.into());
    }
    #[cfg(target_os = "linux")]
    {
        linux::open_folder(&folder, active)
    }
    #[cfg(not(target_os = "linux"))]
    {
        open_folder(&folder)
    }
}

#[cfg(target_os = "linux")]
#[path = "mounted_directory_linux.rs"]
mod linux;

#[cfg(target_os = "macos")]
fn open_folder(directory: &MountedDirectory) -> io::Result<()> {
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
    if NSWorkspace::sharedWorkspace().selectFile_inFileViewerRootedAtPath(None, &object_path) {
        Ok(())
    } else {
        Err(io::Error::other("file viewer could not open the directory"))
    }
}

#[cfg(windows)]
fn open_folder(directory: &MountedDirectory) -> io::Result<()> {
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
    let result = unsafe {
        CoCreateInstance::<_, IShellDispatch>(&Shell, None, CLSCTX_INPROC_SERVER)
            .and_then(|shell| shell.Explore(&VARIANT::from(BSTR::from_wide(&name))))
    };
    unsafe { CoUninitialize() };
    result.map_err(io::Error::other)
}
