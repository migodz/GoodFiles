//! Where the application can be installed.

use super::path::{plain, real, same_name, within};
use super::win::known_folder;
use super::{NAME, Registration, UNINSTALLER, data};
use gf_install::{Installation, PROGRAM};
use std::fs::{self, DirEntry};
use std::io::{self, ErrorKind};
use std::os::windows::ffi::OsStrExt;
use std::path::{Component, Path, PathBuf, Prefix};
use windows::Win32::Storage::FileSystem::{GetDiskFreeSpaceExW, GetDriveTypeW, GetVolumePathNameW};
use windows::Win32::System::WindowsProgramming::{
    DRIVE_FIXED, DRIVE_NO_ROOT_DIR, DRIVE_RAMDISK, DRIVE_REMOTE,
};
use windows::Win32::UI::Shell::{
    FOLDERID_Contacts, FOLDERID_Desktop, FOLDERID_Documents, FOLDERID_Downloads,
    FOLDERID_Favorites, FOLDERID_Links, FOLDERID_LocalAppData, FOLDERID_LocalAppDataLow,
    FOLDERID_Music, FOLDERID_OneDrive, FOLDERID_Pictures, FOLDERID_Profile, FOLDERID_ProgramData,
    FOLDERID_ProgramFiles, FOLDERID_ProgramFilesX86, FOLDERID_Public, FOLDERID_PublicDesktop,
    FOLDERID_PublicDocuments, FOLDERID_PublicDownloads, FOLDERID_PublicMusic,
    FOLDERID_PublicPictures, FOLDERID_PublicVideos, FOLDERID_RoamingAppData, FOLDERID_SavedGames,
    FOLDERID_SavedSearches, FOLDERID_StartMenu, FOLDERID_Startup, FOLDERID_UserProgramFiles,
    FOLDERID_Videos, FOLDERID_Windows,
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
const LOCKS: [&str; 3] = ["state.lock", "start.lock", "prepare.lock"];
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
/// nothing else is there, otherwise into a new one in it. A complete path, however it was
/// written.
pub fn folder_for(chosen: &Path) -> PathBuf {
    let chosen = std::path::absolute(chosen).unwrap_or_else(|_| chosen.to_owned());
    // Without a separator at its end.
    let chosen: PathBuf = plain(&chosen).components().collect();
    if !is_shared(&chosen) && is_free(&chosen) {
        chosen
    } else {
        chosen.join(NAME)
    }
}

/// Whether the application is installed there, complete or not. Goes by what it has written, not
/// by names.
pub fn is_installation(folder: &Path) -> bool {
    Installation::at(folder).exists()
}

/// Whether an installation may put its files into this folder, and replace those that have the
/// same names. The uninstaller accepts every such folder.
pub fn is_usable(folder: &Path, registration: &Registration) -> bool {
    // Windows still lists the application, but its versions are gone.
    let is_remnant = || {
        let installation = Installation::at(folder);
        registration.belongs_to(&installation) && matches!(installation.stored(), Ok(Some(_)))
    };
    !is_shared(folder) && (is_free(folder) || is_remnant())
}

/// Not there yet, empty, or with an installation.
fn is_free(folder: &Path) -> bool {
    is_installation(folder)
        || all(folder, |entry| {
            // An installation that was interrupted at its very beginning has made these.
            let is_empty = |file: fs::Metadata| file.is_file() && file.len() == 0;
            match entry.file_name().to_str() {
                Some(VERSIONS) => {
                    fs::read_dir(entry.path()).is_ok_and(|mut all| all.next().is_none())
                }
                Some(name) => LOCKS.contains(&name) && entry.metadata().is_ok_and(is_empty),
                None => false,
            }
        })
}

fn all(folder: &Path, fits: impl Fn(&DirEntry) -> bool) -> bool {
    match fs::read_dir(folder) {
        Ok(mut entries) => entries.all(|entry| entry.is_ok_and(|entry| fits(&entry))),
        Err(error) => error.kind() == ErrorKind::NotFound,
    }
}

/// Folders that are never only the application's, even while they are empty.
pub(super) fn is_shared(folder: &Path) -> bool {
    let folder = real(folder);
    folder.parent().is_none()
        || [
            FOLDERID_Contacts,
            FOLDERID_Desktop,
            FOLDERID_Documents,
            FOLDERID_Downloads,
            FOLDERID_Favorites,
            FOLDERID_Links,
            FOLDERID_LocalAppData,
            FOLDERID_LocalAppDataLow,
            FOLDERID_Music,
            FOLDERID_OneDrive,
            FOLDERID_Pictures,
            FOLDERID_Profile,
            FOLDERID_Public,
            FOLDERID_PublicDesktop,
            FOLDERID_PublicDocuments,
            FOLDERID_PublicDownloads,
            FOLDERID_PublicMusic,
            FOLDERID_PublicPictures,
            FOLDERID_PublicVideos,
            FOLDERID_RoamingAppData,
            FOLDERID_SavedGames,
            FOLDERID_SavedSearches,
            FOLDERID_StartMenu,
            FOLDERID_Startup,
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

/// Whether what an installation puts into this folder may be removed from it. Accepts whatever
/// [`is_usable`] and [`check`] have accepted, and an earlier attempt may have left.
pub(super) fn may_remove_from(folder: &Path, is_registered: bool) -> bool {
    folder.is_absolute()
        && !folder
            .components()
            .any(|part| matches!(part, Component::ParentDir))
        && !is_shared(folder)
        && !is_system(folder)
        && (is_registered || is_installation(folder))
}

/// The programs of an installation. Shortcuts and entries in Windows that lead to anything else
/// in its folder belong to others.
pub(super) struct Programs {
    root: PathBuf,
    versions: Vec<String>,
}

impl Programs {
    /// Call it while they are there: which versions are ours depends on their content.
    pub fn of(installation: &Installation) -> Self {
        let versions = installation.folders().into_iter();
        Self {
            root: real(installation.root()),
            versions: versions
                .filter_map(|(name, ours)| ours.then_some(name))
                .collect(),
        }
    }

    /// Expects what [`real`] returns.
    pub fn has(&self, path: &Path) -> bool {
        if !within(path, &self.root) {
            return false;
        }
        let rest = path.components().skip(self.root.components().count());
        let rest: Vec<_> = rest.map(|part| part.as_os_str()).collect();
        match rest[..] {
            [file] => [PROGRAM, UNINSTALLER]
                .iter()
                .any(|own| same_name(file, own.as_ref())),
            [versions, version, _, ..] => {
                same_name(versions, VERSIONS.as_ref())
                    && self
                        .versions
                        .iter()
                        .any(|own| same_name(version, own.as_ref()))
            }
            _ => false,
        }
    }
}
