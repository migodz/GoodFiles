//! What kind of drive a folder is on.

use std::path::Path;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Place {
    Local,
    /// Comes and goes with its drive.
    Removable,
    /// On another computer. Not every change there is reported.
    Network,
    /// No drive has this letter now. It can come back as any of the others.
    Missing,
}

/// Whether the drive or the share of this folder answers.
pub fn is_connected(path: &Path) -> bool {
    path.ancestors()
        .last()
        .is_some_and(|root| std::fs::metadata(root).is_ok())
}

#[cfg(not(windows))]
pub fn of(_: &Path) -> Place {
    Place::Local
}

#[cfg(windows)]
pub fn of(path: &Path) -> Place {
    use std::path::{Component, Prefix};
    use windows::Win32::Storage::FileSystem::GetDriveTypeW;
    use windows::core::HSTRING;
    const NO_ROOT_DIR: u32 = 1;
    const REMOVABLE: u32 = 2;
    const FIXED: u32 = 3;
    const REMOTE: u32 = 4;
    let Some(Component::Prefix(prefix)) = path.components().next() else {
        return Place::Local;
    };
    let letter = match prefix.kind() {
        Prefix::UNC(..) | Prefix::VerbatimUNC(..) => return Place::Network,
        Prefix::Disk(letter) | Prefix::VerbatimDisk(letter) => char::from(letter),
        _ => return Place::Local,
    };
    let root = HSTRING::from(format!("{letter}:\\"));
    // SAFETY: the text ends with a zero.
    match unsafe { GetDriveTypeW(&root) } {
        NO_ROOT_DIR => Place::Missing,
        REMOTE => Place::Network,
        REMOVABLE => Place::Removable,
        // External hard disks count as fixed ones.
        FIXED if is_external(letter) => Place::Removable,
        _ => Place::Local,
    }
}

/// Whether the drive is connected by USB or the like. Neither needs special rights nor wakes
/// a disk that sleeps.
#[cfg(windows)]
fn is_external(letter: char) -> bool {
    use std::os::windows::fs::OpenOptionsExt;
    use std::os::windows::io::AsRawHandle;
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::Storage::FileSystem::{BusType1394, BusTypeMmc, BusTypeSd, BusTypeUsb};
    use windows::Win32::System::IO::DeviceIoControl;
    use windows::Win32::System::Ioctl::{
        IOCTL_STORAGE_QUERY_PROPERTY, PropertyStandardQuery, STORAGE_DEVICE_DESCRIPTOR,
        STORAGE_PROPERTY_QUERY, StorageDeviceProperty,
    };
    let volume = std::fs::OpenOptions::new()
        .access_mode(0)
        .open(format!(r"\\.\{letter}:"));
    let Ok(volume) = volume else {
        return false;
    };
    let query = STORAGE_PROPERTY_QUERY {
        PropertyId: StorageDeviceProperty,
        QueryType: PropertyStandardQuery,
        ..STORAGE_PROPERTY_QUERY::default()
    };
    let mut found = STORAGE_DEVICE_DESCRIPTOR::default();
    let mut written = 0;
    // SAFETY: the handle is open, and both structures are as long as said. Names that follow
    // the second one are left out when there is no room for them.
    let asked = unsafe {
        DeviceIoControl(
            HANDLE(volume.as_raw_handle()),
            IOCTL_STORAGE_QUERY_PROPERTY,
            Some((&raw const query).cast()),
            size_of::<STORAGE_PROPERTY_QUERY>() as u32,
            Some((&raw mut found).cast()),
            size_of::<STORAGE_DEVICE_DESCRIPTOR>() as u32,
            Some(&mut written),
            None,
        )
    };
    let buses = [BusTypeUsb, BusType1394, BusTypeSd, BusTypeMmc];
    asked.is_ok() && buses.contains(&found.BusType)
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    #[test]
    fn kinds_of_drives_are_told_apart() {
        assert_eq!(of(Path::new(r"\\nas\share\a")), Place::Network);
        assert_eq!(of(Path::new(r"\\?\UNC\nas\share")), Place::Network);
        let system = std::env::var("SystemDrive").unwrap() + r"\";
        assert_eq!(of(Path::new(&system)), Place::Local);
        assert!(is_connected(&Path::new(&system).join("missing")));
        let free = ('A'..='Z').map(|letter| format!("{letter}:\\"));
        let free = free.rev().find(|root| !Path::new(root).exists()).unwrap();
        let there = of(Path::new(&free).join("a").as_path());
        // A drive for discs or cards has its letter also while it is empty.
        assert!(there == Place::Missing || Path::new(&free).metadata().is_err());
        assert!(!is_connected(&Path::new(&free).join("a")));
        // This computer answers at once that it has no such share. Looking for a computer that
        // does not exist can take half a minute.
        assert!(!is_connected(Path::new(r"\\127.0.0.1\gf-does-not-exist\a")));
    }
}
