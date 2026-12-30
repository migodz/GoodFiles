//! What kind of device is behind a drive letter, and which drive shows an image file.

use std::path::{Component, Path, Prefix};
use windows::Win32::Foundation::{
    CloseHandle, ERROR_FILE_CORRUPT, ERROR_SUCCESS, ERROR_VHD_BLOCK_ALLOCATION_TABLE_CORRUPT,
    ERROR_VHD_DRIVE_FOOTER_CHECKSUM_MISMATCH, ERROR_VHD_DRIVE_FOOTER_CORRUPT,
    ERROR_VHD_DRIVE_FOOTER_MISSING, ERROR_VHD_FORMAT_UNKNOWN, ERROR_VHD_INVALID_FILE_SIZE,
    ERROR_VHD_METADATA_READ_FAILURE, ERROR_VHD_SPARSE_HEADER_CHECKSUM_MISMATCH,
    ERROR_VHD_SPARSE_HEADER_CORRUPT, ERROR_VIRTDISK_NOT_VIRTUAL_DISK, HANDLE, WIN32_ERROR,
};
use windows::Win32::Storage::FileSystem::{
    BusType1394, BusTypeFileBackedVirtual, BusTypeSd, BusTypeUsb, CreateFileW,
    FILE_FLAGS_AND_ATTRIBUTES, FILE_SHARE_READ, FILE_SHARE_WRITE, GetDriveTypeW, GetLogicalDrives,
    OPEN_EXISTING, STORAGE_BUS_TYPE,
};
use windows::Win32::Storage::Vhd::{
    GetVirtualDiskPhysicalPath, OPEN_VIRTUAL_DISK_FLAG_NONE, OpenVirtualDisk,
    VIRTUAL_DISK_ACCESS_GET_INFO, VIRTUAL_DISK_ACCESS_MASK, VIRTUAL_DISK_ACCESS_READ,
    VIRTUAL_STORAGE_TYPE,
};
use windows::Win32::System::IO::DeviceIoControl;
use windows::Win32::System::Ioctl::{
    IOCTL_STORAGE_GET_DEVICE_NUMBER, IOCTL_STORAGE_QUERY_PROPERTY, STORAGE_DEVICE_DESCRIPTOR,
    STORAGE_DEVICE_NUMBER, STORAGE_PROPERTY_QUERY,
};
use windows::Win32::System::WindowsProgramming::{
    DRIVE_CDROM, DRIVE_FIXED, DRIVE_REMOTE, DRIVE_REMOVABLE,
};
use windows::core::{HSTRING, PWSTR};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Drive {
    pub letter: char,
    pub kind: Kind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// Built in.
    Fixed,
    /// Holds Windows.
    System,
    /// Can be taken out: a stick, a card, an external disk.
    Removable,
    /// An image file that is mounted as a disk.
    Image,
    Disc,
    Network,
    /// No drive has the letter.
    Missing,
    Other,
}

impl Drive {
    /// `None` when the path is not the root of a drive with a letter.
    pub fn of(path: &Path) -> Option<Self> {
        let letter = letter(path)?;
        Some(Self {
            letter,
            kind: kind(letter),
        })
    }
}

/// Whether the path begins with a letter that stands for a folder in the network.
pub fn is_mapped(path: &Path) -> bool {
    path_letter(path).is_some_and(|letter| kind(letter) == Kind::Network)
}

fn letter(path: &Path) -> Option<char> {
    let mut parts = path.components().skip(1);
    let root = parts.all(|part| part == Component::RootDir);
    path_letter(path).filter(|_| root)
}

fn path_letter(path: &Path) -> Option<char> {
    let Some(Component::Prefix(prefix)) = path.components().next() else {
        return None;
    };
    let (Prefix::Disk(letter) | Prefix::VerbatimDisk(letter)) = prefix.kind() else {
        return None;
    };
    Some(char::from(letter.to_ascii_uppercase()))
}

fn kind(letter: char) -> Kind {
    // SAFETY: the text lives until the call returns.
    let kind = unsafe { GetDriveTypeW(&HSTRING::from(format!("{letter}:\\"))) };
    match kind {
        DRIVE_REMOVABLE => Kind::Removable,
        DRIVE_CDROM => Kind::Disc,
        DRIVE_REMOTE => Kind::Network,
        DRIVE_FIXED if Some(letter) == system_letter() => Kind::System,
        // External disks count as fixed for Windows.
        DRIVE_FIXED => match bus(letter) {
            Some(bus) if bus == BusTypeFileBackedVirtual => Kind::Image,
            Some(bus) if [BusTypeUsb, BusType1394, BusTypeSd].contains(&bus) => Kind::Removable,
            _ => Kind::Fixed,
        },
        // Unknown to windows-rs: DRIVE_NO_ROOT_DIR.
        1 => Kind::Missing,
        _ => Kind::Other,
    }
}

fn system_letter() -> Option<char> {
    let letter = std::env::var("SystemDrive").ok()?.chars().next()?;
    Some(letter.to_ascii_uppercase())
}

/// A device, opened without the right to read it. That needs no administrator.
struct Device(HANDLE);

impl Device {
    fn open(name: &str) -> Option<Self> {
        // SAFETY: the text lives until the call returns.
        let handle = unsafe {
            CreateFileW(
                &HSTRING::from(name),
                0,
                FILE_SHARE_READ | FILE_SHARE_WRITE,
                None,
                OPEN_EXISTING,
                FILE_FLAGS_AND_ATTRIBUTES(0),
                None,
            )
        };
        handle.ok().map(Self)
    }

    fn of_drive(letter: char) -> Option<Self> {
        Self::open(&format!("\\\\.\\{letter}:"))
    }

    /// Asks a question whose answer begins with an `A`; what follows it is cut off.
    fn ask<Q, A: Default>(&self, code: u32, question: Option<&Q>) -> Option<A> {
        let mut answer = A::default();
        let question_size = question.map_or(0, |_| size_of::<Q>() as u32);
        // SAFETY: both structures live until the call returns, and their sizes are passed.
        unsafe {
            DeviceIoControl(
                self.0,
                code,
                question.map(|question| std::ptr::from_ref(question).cast()),
                question_size,
                Some((&raw mut answer).cast()),
                size_of::<A>() as u32,
                Some(&mut 0),
                None,
            )
        }
        .ok()?;
        Some(answer)
    }

    /// The same for a disk and for the volumes on it.
    fn number(&self) -> Option<(u32, u32)> {
        let number: STORAGE_DEVICE_NUMBER =
            self.ask::<(), _>(IOCTL_STORAGE_GET_DEVICE_NUMBER, None)?;
        Some((number.DeviceType, number.DeviceNumber))
    }
}

impl Drop for Device {
    fn drop(&mut self) {
        // SAFETY: our own handle, closed once.
        let _ = unsafe { CloseHandle(self.0) };
    }
}

fn bus(letter: char) -> Option<STORAGE_BUS_TYPE> {
    let device = Device::of_drive(letter)?;
    let about: STORAGE_DEVICE_DESCRIPTOR = device.ask(
        IOCTL_STORAGE_QUERY_PROPERTY,
        // All zero asks for the description of the device.
        Some(&STORAGE_PROPERTY_QUERY::default()),
    )?;
    Some(about.BusType)
}

/// Whether an image is mounted, and the first drive that shows it: `None` when it is not
/// mounted, `Some(None)` when it has no letter, or none yet.
pub fn of_image(image: &Path) -> Option<Option<char>> {
    let disk = Device::open(&physical_path(image)?)?.number()?;
    // SAFETY: a plain call.
    let letters = unsafe { GetLogicalDrives() };
    let letter = ('A'..='Z')
        .enumerate()
        .filter(|(bit, _)| letters >> bit & 1 == 1)
        .map(|(_, letter)| letter)
        .find(|&letter| Device::of_drive(letter).and_then(|drive| drive.number()) == Some(disk));
    Some(letter)
}

/// Whether Windows says that the image file is damaged or no image at all.
pub fn is_damaged(image: &Path) -> bool {
    // An image that needs another access is a whole one.
    open_image(image, VIRTUAL_DISK_ACCESS_GET_INFO).is_err_and(says_damaged)
        && open_image(image, VIRTUAL_DISK_ACCESS_READ).is_err_and(says_damaged)
}

fn says_damaged(error: WIN32_ERROR) -> bool {
    [
        ERROR_FILE_CORRUPT,
        ERROR_VHD_BLOCK_ALLOCATION_TABLE_CORRUPT,
        ERROR_VHD_DRIVE_FOOTER_CHECKSUM_MISMATCH,
        ERROR_VHD_DRIVE_FOOTER_CORRUPT,
        ERROR_VHD_DRIVE_FOOTER_MISSING,
        ERROR_VHD_FORMAT_UNKNOWN,
        ERROR_VHD_INVALID_FILE_SIZE,
        ERROR_VHD_METADATA_READ_FAILURE,
        ERROR_VHD_SPARSE_HEADER_CHECKSUM_MISMATCH,
        ERROR_VHD_SPARSE_HEADER_CORRUPT,
        ERROR_VIRTDISK_NOT_VIRTUAL_DISK,
    ]
    .contains(&error)
}

fn open_image(
    image: &Path,
    access: VIRTUAL_DISK_ACCESS_MASK,
) -> std::result::Result<Device, WIN32_ERROR> {
    // Windows finds out the format.
    let any = VIRTUAL_STORAGE_TYPE::default();
    let image = HSTRING::from(image.as_os_str());
    let mut disk = HANDLE::default();
    let flags = OPEN_VIRTUAL_DISK_FLAG_NONE;
    // SAFETY: everything that is passed lives until the call returns.
    match unsafe { OpenVirtualDisk(&any, &image, access, flags, None, &mut disk) } {
        ERROR_SUCCESS => Ok(Device(disk)),
        error => Err(error),
    }
}

/// Such as `\\.\CDROM1`. `None` when the file is no image or is not mounted.
fn physical_path(image: &Path) -> Option<String> {
    // ISO images can only be opened for reading.
    let disk = open_image(image, VIRTUAL_DISK_ACCESS_GET_INFO)
        .or_else(|_| open_image(image, VIRTUAL_DISK_ACCESS_READ))
        .ok()?;
    let mut path = [0_u16; 260];
    let mut bytes = size_of_val(&path) as u32;
    // SAFETY: the buffer has the size that is passed.
    let found = unsafe { GetVirtualDiskPhysicalPath(disk.0, &mut bytes, PWSTR(path.as_mut_ptr())) };
    found.is_ok().then(|| crate::items::text(&path))
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::Foundation::{ERROR_ACCESS_DENIED, ERROR_VHD_PARENT_VHD_NOT_FOUND};

    #[test]
    fn only_the_root_of_a_drive_is_one() {
        let letter = |path| letter(Path::new(path));
        assert_eq!(letter("e:\\"), Some('E'));
        assert_eq!(letter("E:"), Some('E'));
        assert_eq!(letter("\\\\?\\E:\\"), Some('E'));
        assert_eq!(letter("E:\\资料"), None);
        assert_eq!(letter("\\\\server\\share\\"), None);
        assert_eq!(letter("资料"), None);
    }

    #[test]
    fn the_drive_with_windows_is_known() {
        assert_eq!(kind(system_letter().unwrap()), Kind::System);
        assert!(!is_mapped(&crate::items::tests::temp_dir()));
    }

    #[test]
    fn only_what_windows_calls_damaged_is_that() {
        assert!(says_damaged(ERROR_FILE_CORRUPT));
        assert!(says_damaged(ERROR_VHD_DRIVE_FOOTER_MISSING));
        assert!(!says_damaged(ERROR_ACCESS_DENIED));
        assert!(!says_damaged(ERROR_VHD_PARENT_VHD_NOT_FOUND));
        assert!(!is_damaged(Path::new("C:\\没有这个文件夹\\a.vhdx")));
    }

    #[test]
    fn a_file_that_is_no_image_is_not_mounted() {
        let file =
            crate::items::tests::temp_dir().join(format!("gf-image-{}.iso", std::process::id()));
        std::fs::write(&file, "x").unwrap();
        assert_eq!(of_image(&file), None);
        std::fs::remove_file(file).unwrap();
    }
}
