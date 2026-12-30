//! Where the application can be installed.

use super::path::{real, same_name, within};
use super::win::known_folder;
use super::{NAME, UNINSTALLER, data};
use gf_install::{Installation, PROGRAM};
use std::fs;
use std::io::{self, ErrorKind};
use std::os::windows::ffi::OsStrExt;
use std::path::{Component, Path, PathBuf, Prefix};
use windows::Win32::Storage::FileSystem::{GetDiskFreeSpaceExW, GetDriveTypeW, GetVolumePathNameW};
use windows::Win32::System::WindowsProgramming::{
    DRIVE_FIXED, DRIVE_NO_ROOT_DIR, DRIVE_RAMDISK, DRIVE_REMOTE,
};
use windows::Win32::UI::Shell::{
    FOLDERID_Desktop, FOLDERID_Documents, FOLDERID_Downloads, FOLDERID_LocalAppData,
    FOLDERID_Music, FOLDERID_Pictures, FOLDERID_Profile, FOLDERID_ProgramData,
    FOLDERID_ProgramFiles, FOLDERID_ProgramFilesX86, FOLDERID_RoamingAppData,
    FOLDERID_UserProgramFiles, FOLDERID_Videos, FOLDERID_Windows,
};
use windows::core::HSTRING;

/// What the installation puts into its folder. Everything else there belongs to the user.
pub(super) const OWN_FILES: [&str; 11] = [
    PROGRAM,
    // While the programs are being replaced.
    "goodfiles.new",
    "goodfiles.old",
    "uninstall.new",
    "uninstall.old",
    "state.json",
    "state.lock",
    "state.new",
    "start.lock",
    "prepare.lock",
    UNINSTALLER,
];
pub(super) const VERSIONS: &str = "versions";

/// Windows starts programs only from paths of up to 259 characters. This leaves room for the
/// files of a version.
const LONGEST: usize = 160;

/// `%LOCALAPPDATA%\Programs\GoodFiles`: only this user's, and writable without an administrator.
pub fn default_folder() -> io::Result<PathBuf> {
    Ok(programs()?.join(NAME))
}

fn programs() -> io::Result<PathBuf> {
    // Wine does not know the folder by this name.
    known_folder(&FOLDERID_UserProgramFiles)
        .or_else(|_| Ok(known_folder(&FOLDERID_LocalAppData)?.join("Programs")))
}

/// Where the application goes when the user has chosen this folder: into the folder itself if
/// it is empty or has the application already, otherwise into a new one in it.
pub fn folder_for(chosen: &Path) -> PathBuf {
    let chosen = std::path::absolute(chosen).unwrap_or_else(|_| chosen.to_owned());
    if !is_shared(&chosen) && (is_installation(&chosen) || has_only_own(&chosen)) {
        chosen
    } else {
        chosen.join(NAME)
    }
}

/// Whether a version of the application is installed there.
pub fn is_installation(folder: &Path) -> bool {
    let installation = Installation::at(folder);
    installation.versions().is_dir() && installation.state().is_ok()
}

/// Empty, not there yet, or with what an installation that did not finish has left.
fn has_only_own(folder: &Path) -> bool {
    match fs::read_dir(folder) {
        Ok(entries) => entries.flatten().all(|entry| {
            let name = entry.file_name();
            OWN_FILES
                .iter()
                .chain([&VERSIONS])
                .any(|own| same_name(&name, own.as_ref()))
        }),
        // Whatever is wrong with it, `check` finds the reason.
        Err(_) => true,
    }
}

/// Folders that are never only the application's, even while they are empty.
pub(super) fn is_shared(folder: &Path) -> bool {
    let folder = real(folder);
    folder.parent().is_none()
        || [
            FOLDERID_Desktop,
            FOLDERID_Documents,
            FOLDERID_Downloads,
            FOLDERID_LocalAppData,
            FOLDERID_Music,
            FOLDERID_Pictures,
            FOLDERID_Profile,
            FOLDERID_RoamingAppData,
            FOLDERID_Videos,
        ]
        .iter()
        .filter_map(|id| known_folder(id).ok())
        .chain(programs())
        // Also the folders that these are in, such as the one of all users.
        .any(|shared| within(&real(&shared), &folder))
}

/// Of Windows, or of programs for all users: updates would need an administrator.
pub(super) fn is_system(folder: &Path) -> bool {
    let folder = real(folder);
    [
        FOLDERID_Windows,
        FOLDERID_ProgramData,
        FOLDERID_ProgramFiles,
        FOLDERID_ProgramFilesX86,
    ]
    .iter()
    .filter_map(|id| known_folder(id).ok())
    .any(|system| within(&folder, &real(&system)))
}

/// Why the application cannot be installed in a folder.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Problem {
    /// Not a path on a drive, or the drive is not there.
    Unavailable,
    /// The application would not start without the connection.
    Network,
    /// The same without the memory card or the disc.
    Removable,
    /// See [`is_system`].
    System,
    /// Settings and indexes are kept there; removing them would remove the application.
    Data,
    TooLong,
    ReadOnly,
    /// In bytes.
    Full {
        needed: u64,
        free: u64,
    },
}

/// Whether the application can be installed in this folder, which need not exist. Returns the
/// free space in bytes. Changes nothing, but may take seconds for a drive that sleeps.
pub fn check(folder: &Path, needed: u64) -> Result<u64, Problem> {
    let folder = real(folder);
    match folder.components().next() {
        Some(Component::Prefix(prefix)) => match prefix.kind() {
            Prefix::Disk(_) => {}
            Prefix::UNC(..) => return Err(Problem::Network),
            _ => return Err(Problem::Unavailable),
        },
        _ => return Err(Problem::Unavailable),
    }
    let existing = folder
        .ancestors()
        .find(|path| path.is_dir())
        .ok_or(Problem::Unavailable)?;
    match drive_type(existing) {
        DRIVE_FIXED | DRIVE_RAMDISK => {}
        DRIVE_REMOTE => return Err(Problem::Network),
        DRIVE_NO_ROOT_DIR => return Err(Problem::Unavailable),
        _ => return Err(Problem::Removable),
    }
    if is_system(&folder) {
        return Err(Problem::System);
    }
    if data::folder().is_ok_and(|data| within(&folder, &real(&data))) {
        return Err(Problem::Data);
    }
    if folder.as_os_str().encode_wide().count() > LONGEST {
        return Err(Problem::TooLong);
    }
    if !can_write(existing, existing == folder) {
        return Err(Problem::ReadOnly);
    }
    let free = free_space(existing).map_err(|_| Problem::Unavailable)?;
    if free < needed {
        return Err(Problem::Full { needed, free });
    }
    Ok(free)
}

/// Of the drive, or of the one that is mounted at this folder.
fn drive_type(folder: &Path) -> u32 {
    let mut root = [0; 261];
    // SAFETY: The texts and the buffer live until the calls return; the result is terminated.
    unsafe {
        if GetVolumePathNameW(&HSTRING::from(folder), &mut root).is_err() {
            return DRIVE_NO_ROOT_DIR;
        }
        GetDriveTypeW(windows::core::PCWSTR(root.as_ptr()))
    }
}

/// Permissions say too little, so this tries it, and takes it back. Users may often create
/// folders where they may not create files, such as directly on the system drive.
fn can_write(folder: &Path, file: bool) -> bool {
    let probe = folder.join(format!("~goodfiles-{}", std::process::id()));
    if file {
        let created = fs::File::create_new(&probe).is_ok();
        created && fs::remove_file(&probe).is_ok()
    } else {
        fs::create_dir(&probe).is_ok() && fs::remove_dir(&probe).is_ok()
    }
}

/// For the current user, who may have a limit on this drive.
fn free_space(folder: &Path) -> io::Result<u64> {
    let mut free = 0;
    // SAFETY: The text and the number live until the call returns.
    unsafe { GetDiskFreeSpaceExW(&HSTRING::from(folder), Some(&mut free), None, None) }?;
    Ok(free)
}

/// Whether what an installation puts into this folder may be removed from it. The names of
/// what is removed are fixed; this keeps a wrong path from coming that far.
pub(super) fn may_remove_from(folder: &Path) -> io::Result<()> {
    let plausible = folder.is_absolute()
        && !folder
            .components()
            .any(|part| matches!(part, Component::ParentDir))
        && !is_shared(folder)
        && !is_system(folder)
        && (is_installation(folder) || folder.join(UNINSTALLER).is_file());
    if plausible {
        Ok(())
    } else {
        Err(ErrorKind::InvalidInput.into())
    }
}
