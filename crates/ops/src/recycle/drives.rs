//! The drives of this computer that can have a recycle bin, and its settings there.

use super::{Settings, bins::Drives};
use crate::com;
use crate::paths::{exact, shown};
use std::ffi::{OsString, c_void};
use std::os::windows::ffi::OsStringExt;
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::AsRawHandle;
use std::path::{Path, PathBuf};
use windows::Win32::Foundation::HANDLE;
use windows::Win32::Storage::FileSystem::{
    FILE_SHARE_READ, FILE_SHARE_WRITE, FindFirstVolumeW, FindNextVolumeW, FindVolumeClose,
    GetDiskFreeSpaceExW, GetDriveTypeW, GetVolumeInformationW, GetVolumeNameForVolumeMountPointW,
    GetVolumePathNamesForVolumeNameW,
};
use windows::Win32::System::IO::DeviceIoControl;
use windows::Win32::System::Ioctl::{IOCTL_STORAGE_GET_HOTPLUG_INFO, STORAGE_HOTPLUG_INFO};
use windows::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, RRF_RT_REG_DWORD, RegGetValueW,
};
use windows::core::PCWSTR;

pub struct System;

impl Drives for System {
    fn roots(&self) -> Vec<PathBuf> {
        let mut roots = roots();
        roots.sort_by_cached_key(|root| shown(root).to_uppercase());
        roots
    }

    fn settings(&self, root: &Path) -> Settings {
        settings(root)
    }
}

fn roots() -> Vec<PathBuf> {
    let _quiet = com::Quiet::new();
    let mut roots = volumes();
    roots.retain(|root| has_bin(root));
    roots
}

/// Whether deleted items of a drive go to a recycle bin, unless that is switched off.
pub fn has_bin(root: &Path) -> bool {
    const REMOVABLE: u32 = 2;
    const FIXED: u32 = 3;
    // SAFETY: The path ends with a zero.
    match unsafe { GetDriveTypeW(PCWSTR(slashed(root).as_ptr())) } {
        FIXED => true,
        // Memory sticks have none, unless another system or program created it.
        REMOVABLE => root.join(super::BIN).is_dir(),
        _ => false,
    }
}

/// What Windows gives a bin for which nobody has chosen a capacity: a tenth of the first 40 GB of
/// the drive, and a twentieth of the rest.
fn usual_capacity(root: &Path) -> Option<u64> {
    let size = size(root)?;
    let first = size.min(40 << 30);
    // In whole megabytes, as it writes it into its settings.
    Some((first / 10 + (size - first) / 20) >> 20 << 20)
}

/// Whether the file system changes the date of a folder when something is put into it or taken
/// out. `false` also when that is not known.
pub fn keeps_dates(root: &Path) -> bool {
    let mut name = [0; 32];
    // SAFETY: The path ends with a zero; the buffer is passed with its length.
    let asked = unsafe {
        let root = slashed(root);
        GetVolumeInformationW(
            PCWSTR(root.as_ptr()),
            None,
            None,
            None,
            None,
            Some(&mut name),
        )
    };
    let end = name.iter().position(|unit| *unit == 0).unwrap_or(0);
    let name = String::from_utf16_lossy(&name[..end]);
    asked.is_ok()
        && ["NTFS", "ReFS"]
            .iter()
            .any(|known| name.eq_ignore_ascii_case(known))
}

/// The path of a drive in the form that ends with a slash.
fn slashed(root: &Path) -> Vec<u16> {
    let mut path = shown(root);
    if !path.ends_with('\\') {
        path.push('\\');
    }
    com::wide(&path)
}

/// Root folders of the local drives, also of those without a letter.
fn volumes() -> Vec<PathBuf> {
    let mut found = vec![];
    let mut name = [0; 64];
    // SAFETY: All buffers are passed with their length; the handle is closed once.
    unsafe {
        let Ok(search) = FindFirstVolumeW(&mut name) else {
            return found;
        };
        loop {
            let mut paths = vec![0; 1024];
            let mut length = 0;
            let volume = PCWSTR(name.as_ptr());
            if GetVolumePathNamesForVolumeNameW(volume, Some(&mut paths), &mut length).is_ok() {
                // One bin, however many paths lead to it.
                let first = paths.split(|unit| *unit == 0).next().unwrap_or(&[]);
                found.extend(exact(Path::new(&OsString::from_wide(first))).ok());
            }
            if FindNextVolumeW(search, &mut name).is_err() {
                break;
            }
        }
        let _ = FindVolumeClose(search);
    }
    found
}

/// Name of a drive, such as `\\?\Volume{…}\`, which stays the same whatever its letter is.
fn volume(root: &Path) -> Option<String> {
    let mut name = [0; 64];
    // SAFETY: The path ends with a zero; the buffer is passed with its length.
    unsafe { GetVolumeNameForVolumeMountPointW(PCWSTR(slashed(root).as_ptr()), &mut name) }.ok()?;
    let end = name.iter().position(|unit| *unit == 0)?;
    String::from_utf16(&name[..end]).ok()
}

/// Whether the drive can be unplugged while the computer runs. Also `true` when that is not
/// known.
pub fn is_removable(root: &Path) -> bool {
    let removable = || {
        let volume = volume(root)?;
        // Without rights, which is enough to ask.
        let drive = std::fs::OpenOptions::new()
            .access_mode(0)
            .share_mode(FILE_SHARE_READ.0 | FILE_SHARE_WRITE.0)
            .open(volume.trim_end_matches('\\'))
            .ok()?;
        let mut info = STORAGE_HOTPLUG_INFO::default();
        // SAFETY: `info` is the structure of this request and is passed with its size.
        unsafe {
            DeviceIoControl(
                HANDLE(drive.as_raw_handle()),
                IOCTL_STORAGE_GET_HOTPLUG_INFO,
                None,
                0,
                Some((&raw mut info).cast()),
                size_of_val(&info) as u32,
                Some(&mut 0),
                None,
            )
        }
        .ok()?;
        Some(info.MediaRemovable || info.MediaHotplug || info.DeviceHotplug)
    };
    removable().unwrap_or(true)
}

pub fn settings(root: &Path) -> Settings {
    const BIN: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\BitBucket\Volume";
    const POLICY: &str = r"Software\Microsoft\Windows\CurrentVersion\Policies\Explorer";
    // What an administrator decided counts more than what the user chose.
    let policy = |name| {
        let of = |key| number(key, POLICY, name);
        of(HKEY_LOCAL_MACHINE).or_else(|| of(HKEY_CURRENT_USER))
    };
    let volume = volume(root).and_then(|name| {
        let id = &name[name.find('{')?..=name.find('}')?];
        Some(format!(r"{BIN}\{id}"))
    });
    let chosen = |name| number(HKEY_CURRENT_USER, volume.as_deref()?, name);
    let off = |value: Option<u32>| value.is_some_and(|value| value != 0);
    let share = |percent: u32| Some(size(root)? / 100 * u64::from(percent.min(100)));
    let megabytes = || Some(u64::from(chosen("MaxCapacity")?) << 20);
    Settings {
        enabled: !off(policy("NoRecycleFiles")) && !off(chosen("NukeOnDelete")),
        capacity: match policy("RecycleBinSize") {
            Some(percent) => share(percent),
            None => megabytes().or_else(|| usual_capacity(root)),
        },
    }
}

/// Size of a drive.
fn size(root: &Path) -> Option<u64> {
    let mut size = 0;
    // SAFETY: The path ends with a zero, and `size` receives the answer.
    unsafe { GetDiskFreeSpaceExW(PCWSTR(slashed(root).as_ptr()), None, Some(&mut size), None) }
        .ok()?;
    Some(size)
}

fn number(key: HKEY, path: &str, name: &str) -> Option<u32> {
    let (path, name) = (com::wide(path), com::wide(name));
    let mut value = 0_u32;
    let mut size = size_of_val(&value) as u32;
    // SAFETY: Both texts end with a zero; the value is passed with its size.
    unsafe {
        RegGetValueW(
            key,
            PCWSTR(path.as_ptr()),
            PCWSTR(name.as_ptr()),
            RRF_RT_REG_DWORD,
            None,
            Some((&raw mut value).cast::<c_void>()),
            Some(&mut size),
        )
    }
    .ok()
    .ok()?;
    Some(value)
}
