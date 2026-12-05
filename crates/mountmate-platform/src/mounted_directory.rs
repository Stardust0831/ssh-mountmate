use std::io;
use std::path::Path;

use mountmate_core::mounted_directory::{MountedDirectory, resolve_mounted_directory};
use mountmate_core::sai_directory::SaiDirectory;

/// Called after checking the current grant and observing the exact mount.
pub fn open_mounted_directory(mountpoint: &Path, directory: &SaiDirectory) -> io::Result<()> {
    open_folder(&resolve_mounted_directory(mountpoint, directory)?)
}

#[cfg(target_os = "linux")]
fn open_folder(directory: &MountedDirectory) -> io::Result<()> {
    use std::collections::HashMap;
    use std::os::fd::AsFd;
    use zbus::blocking::{Connection, Proxy};
    use zbus::zvariant::{Fd, OwnedObjectPath, Value};

    // The portal receives the directory descriptor opened beneath the mount;
    // it does not re-interpret a filename from the link as an executable.
    let bus = Connection::session().map_err(io::Error::other)?;
    let portal = Proxy::new(
        &bus,
        "org.freedesktop.portal.Desktop",
        "/org/freedesktop/portal/desktop",
        "org.freedesktop.portal.OpenURI",
    )
    .map_err(io::Error::other)?;
    let options: HashMap<&str, Value<'_>> = HashMap::new();
    let _: OwnedObjectPath = portal
        .call(
            "OpenFile",
            &("", Fd::from(directory.file().as_fd()), options),
        )
        .map_err(io::Error::other)?;
    Ok(())
}

#[cfg(target_os = "macos")]
fn open_folder(directory: &MountedDirectory) -> io::Result<()> {
    use objc2_app_kit::NSWorkspace;
    use objc2_foundation::NSString;
    use std::os::unix::fs::MetadataExt;

    let opened = directory.file().metadata()?;
    let current = std::fs::metadata(directory.path())?;
    if (opened.dev(), opened.ino()) != (current.dev(), current.ino()) {
        return Err(io::Error::other("directory changed before opening"));
    }
    let path = directory
        .path()
        .to_str()
        .ok_or(io::ErrorKind::InvalidInput)?;
    if NSWorkspace::sharedWorkspace()
        .selectFile_inFileViewerRootedAtPath(None, &NSString::from_str(path))
    {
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
