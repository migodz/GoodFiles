//! Where the application can be installed.

use super::path::{is_file, is_real_folder, plain, real, same_name, within};
use super::version::is_own_program;
use super::win::known_folder;
use super::{NAME, Registration, UNINSTALLER, data};
use gf_install::{Installation, Owner, PROGRAM, State};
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

/// What the installation puts into its folder. Everything else there belongs to the user, and so
/// do [`foreign_files`].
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
/// [`is_usable`], otherwise into a new one in it. A complete path, however it was written.
pub fn folder_for(chosen: &Path, registration: &Registration) -> PathBuf {
    let chosen = std::path::absolute(chosen).unwrap_or_else(|_| chosen.to_owned());
    // Without a separator at its end.
    let chosen: PathBuf = plain(&chosen).components().collect();
    if is_usable(&chosen, registration) {
        chosen
    } else {
        chosen.join(NAME)
    }
}

/// Whether the application is installed there, complete or not. Goes by what it has written, not
/// by names. Also when something keeps this from being read, so that nothing is lost.
pub fn is_installation(folder: &Path) -> bool {
    Installation::at(folder).exists().unwrap_or(true)
}

/// Whether an installation may put its files into this folder, and replace those that have the
/// same names: when nothing is there, when it is installed there, or when only parts of it are
/// left. The uninstaller accepts every such folder.
pub fn is_usable(folder: &Path, registration: &Registration) -> bool {
    let installation = Installation::at(folder);
    !is_shared(folder)
        && (is_confirmed(&installation, registration)
            || foreign_files(&installation, registration).is_ok_and(|files| files.is_empty())
                && (is_installation(folder) || has_only_own(&installation)))
}

/// Whether Windows lists the application here, and the user has not replaced it with something
/// else by hand. Then its files are its own even when they are damaged.
fn is_confirmed(installation: &Installation, registration: &Registration) -> bool {
    registration.belongs_to(installation)
        && (matches!(installation.exists(), Ok(true))
            || matches!(installation.stored(), Ok(Some(_))))
}

/// Which files have a name of [`OWN_FILES`], but are of somebody else. Others use some of these
/// names too, so without [`is_confirmed`] it depends on the content. An error when that cannot be
/// read.
pub(super) fn foreign_files(
    installation: &Installation,
    registration: &Registration,
) -> io::Result<Vec<&'static str>> {
    let mut foreign = Vec::new();
    if is_confirmed(installation, registration) {
        return Ok(foreign);
    }
    for name in OWN_FILES {
        let path = installation.root().join(name);
        if !is_file(&path) {
            continue;
        }
        let is_own = match name {
            "state.json" | "state.new" => State::read(&fs::read(&path)?).is_some(),
            _ if name.ends_with(".lock") => fs::metadata(&path)?.len() == 0,
            _ => is_own_program(&path)?,
        };
        if !is_own {
            foreign.push(name);
        }
    }
    Ok(foreign)
}

/// Whether nothing is there but [`OWN_FILES`], and versions that were interrupted before they
/// could tell whose they are. Always true for a folder that does not exist.
fn has_only_own(installation: &Installation) -> bool {
    let is_name = |name: &str| OWN_FILES.contains(&name);
    let versions: Vec<_> = installation.folders();
    let is_own = |entry: &DirEntry| {
        let owner = versions
            .iter()
            .find(|(name, _)| entry.file_name() == **name);
        owner.is_some_and(|(_, owner)| owner.is_removable())
    };
    all(installation.root(), |entry| {
        match entry.file_name().to_str() {
            Some(VERSIONS) => is_real_folder(&entry.path()) && all(&entry.path(), is_own),
            name => name.is_some_and(is_name) && is_file(&entry.path()),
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
pub(super) fn may_remove_from(installation: &Installation, is_registered: bool) -> bool {
    let folder = installation.root();
    folder.is_absolute()
        && !folder
            .components()
            .any(|part| matches!(part, Component::ParentDir))
        && !is_shared(folder)
        && !is_system(folder)
        && (is_registered
            || is_installation(folder)
            // Of a copy that Windows does not list; the rest has gone before.
            || is_file(&folder.join(UNINSTALLER)) && has_only_own(installation))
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
                .filter_map(|(name, owner)| matches!(owner, Owner::Ours).then_some(name))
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
