//! The places that Windows knows.

use super::{Changed, Facts, Source, drive_label, location};
use crate::reach;
use crate::resolve::on_disk;
use crate::win::registry::Key;
use crate::win::{Com, known_folder, text_in};
use gf_contracts::browse::{KnownFolder, Location, LocationKind};
use gf_contracts::{path_from_text, path_text};
use std::collections::HashSet;
use std::path::Path;
use windows::Win32::Foundation::{CloseHandle, HANDLE, HLOCAL, LocalFree, NO_ERROR};
use windows::Win32::NetworkManagement::WNet::WNetGetConnectionW;
use windows::Win32::Security::Authorization::ConvertSidToStringSidW;
use windows::Win32::Security::{GetTokenInformation, TOKEN_QUERY, TOKEN_USER, TokenUser};
use windows::Win32::Storage::FileSystem::{
    FILE_FLAGS_AND_ATTRIBUTES, GetDiskFreeSpaceExW, GetDriveTypeW, GetLogicalDrives,
    GetVolumeInformationW,
};
use windows::Win32::System::Registry::{HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE};
use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
use windows::Win32::UI::Shell::{
    FOLDERID_Desktop, FOLDERID_Documents, FOLDERID_Downloads, FOLDERID_Libraries, FOLDERID_Music,
    FOLDERID_Pictures, FOLDERID_Profile, FOLDERID_Videos, SHFILEINFOW, SHGFI_DISPLAYNAME,
    SHGetFileInfoW, SHLoadIndirectString,
};
use windows::core::{HSTRING, PWSTR};

#[path = "listen.rs"]
mod listen;

pub struct System;

impl Source for System {
    fn list(&self) -> Vec<Location> {
        list(&Key::open)
    }

    fn libraries(&self) -> Vec<Location> {
        known_folder(&FOLDERID_Libraries).map_or(vec![], |folder| libraries(&folder))
    }

    fn check(&self, location: &Location) -> Facts {
        match location.kind {
            // Asking for its files would start the system.
            LocationKind::Linux => Facts {
                online: true,
                ..Facts::default()
            },
            LocationKind::KnownFolder
            | LocationKind::Cloud
            | LocationKind::Library
            | LocationKind::Portable => Facts {
                online: on_disk(&path_from_text(&location.path)).is_dir(),
                ..Facts::default()
            },
            LocationKind::Fixed
            | LocationKind::Removable
            | LocationKind::Network
            | LocationKind::Optical => drive(location),
        }
    }

    fn watch(&self, changed: Changed) {
        // Without the thread, the list is right again whenever it is asked for.
        reach::start("location changes", move || {
            let libraries = known_folder(&FOLDERID_Libraries);
            listen::listen(listen::USER_FOLDERS, libraries.as_deref(), changed);
        });
    }
}

/// Opens a key below one of the roots of the registry.
type Open<'a> = &'a dyn Fn(HKEY, &str) -> Option<Key>;

fn list(open: Open) -> Vec<Location> {
    let mut drives = drives();
    drives.extend(disconnected(open));
    // One that is connected again keeps its place.
    drives.sort_by(|a, b| a.path.cmp(&b.path));
    let places = drives
        .into_iter()
        .chain(known_folders())
        .chain(cloud(open))
        .chain(linux(open));
    // A cloud service may stand in several lists, and the same folder in several kinds.
    let mut seen = HashSet::new();
    places
        .filter(|place| {
            place.kind == LocationKind::KnownFolder || seen.insert(place.path.to_lowercase())
        })
        .collect()
}

/// The drives that have a letter now.
pub fn drives() -> Vec<Location> {
    // SAFETY: no arguments.
    let mask = unsafe { GetLogicalDrives() };
    ('A'..='Z')
        .enumerate()
        .filter(|(bit, _)| mask & (1 << bit) != 0)
        .filter_map(|(_, letter)| {
            let path = format!("{letter}:\\");
            // SAFETY: the text outlives the call.
            let kind = match unsafe { GetDriveTypeW(&HSTRING::from(&path)) } {
                2 => LocationKind::Removable,
                4 => LocationKind::Network,
                5 => LocationKind::Optical,
                // Fixed drives and disks in memory.
                3 | 6 => LocationKind::Fixed,
                _ => return None,
            };
            let label = drive_label("", &path);
            Some(location(kind, path, label))
        })
        .collect()
}

/// Mapped network drives that Windows restores later or could not reach.
fn disconnected(open: Open) -> Vec<Location> {
    // SAFETY: no arguments.
    let present = unsafe { GetLogicalDrives() };
    let Some(mapped) = open(HKEY_CURRENT_USER, "Network") else {
        return vec![];
    };
    let letters = mapped.children().into_iter().filter_map(|name| {
        let letter = name.chars().next()?.to_ascii_uppercase();
        let absent =
            letter.is_ascii_uppercase() && present & (1 << (letter as u32 - 'A' as u32)) == 0;
        (name.len() == 1 && absent).then_some(letter)
    });
    letters
        .map(|letter| {
            let path = format!("{letter}:\\");
            let label = drive_label("", &path);
            location(LocationKind::Network, path, label)
        })
        .collect()
}

/// Reaches for the drive, which can take long when it is on the network or has to start.
fn drive(location: &Location) -> Facts {
    let path = HSTRING::from(&location.path);
    let mut name = [0; 261];
    let (mut total, mut free) = (0, 0);
    // SAFETY: all buffers and the path outlive the calls.
    let (volume, space) = unsafe {
        (
            GetVolumeInformationW(&path, Some(&mut name), None, None, None, None),
            GetDiskFreeSpaceExW(&path, Some(&mut free), Some(&mut total), None),
        )
    };
    let share = (location.kind == LocationKind::Network).then(|| share_name(&location.path));
    let name = share.flatten().or_else(|| {
        let name = text_in(&name).to_string_lossy().into_owned();
        volume.is_ok().then_some(name)
    });
    Facts {
        online: volume.is_ok(),
        label: name.map(|name| drive_label(&name, &location.path)),
        total_bytes: space.is_ok().then_some(total as f64),
        free_bytes: space.is_ok().then_some(free as f64),
    }
}

/// The last part of `\\server\share` that a drive stands for.
fn share_name(drive: &str) -> Option<String> {
    let mut share = [0; 1024];
    let mut len = share.len() as u32;
    // SAFETY: `len` is the size of the buffer, and both outlive the call.
    let result = unsafe {
        WNetGetConnectionW(
            &HSTRING::from(drive.trim_end_matches('\\')),
            Some(PWSTR(share.as_mut_ptr())),
            &mut len,
        )
    };
    if result != NO_ERROR {
        return None;
    }
    let share = text_in(&share).to_string_lossy().into_owned();
    share.rsplit('\\').next().map(str::to_owned)
}

fn known_folders() -> impl Iterator<Item = Location> {
    [
        (KnownFolder::Home, FOLDERID_Profile),
        (KnownFolder::Desktop, FOLDERID_Desktop),
        (KnownFolder::Documents, FOLDERID_Documents),
        (KnownFolder::Downloads, FOLDERID_Downloads),
        (KnownFolder::Pictures, FOLDERID_Pictures),
        (KnownFolder::Music, FOLDERID_Music),
        (KnownFolder::Videos, FOLDERID_Videos),
    ]
    .into_iter()
    .filter_map(|(known, id)| {
        let path = known_folder(&id)?;
        let label = name_of(&path);
        Some(Location {
            known: Some(known),
            ..location(LocationKind::KnownFolder, path, label)
        })
    })
}

fn name_of(path: &str) -> String {
    let name = Path::new(path).file_name();
    name.map_or_else(
        || path.to_owned(),
        |name| name.to_string_lossy().into_owned(),
    )
}

/// Folders that a cloud service has registered with Windows, and those of OneDrive, whose
/// older versions do not register them.
fn cloud(open: Open) -> Vec<Location> {
    let mut found = vec![];
    let mut add = |path: std::ffi::OsString, label: Option<String>| {
        let path = path_text(path);
        let label = label.unwrap_or_else(|| name_of(&path));
        if !path.is_empty() {
            found.push(location(LocationKind::Cloud, path, label));
        }
    };
    let services = open(
        HKEY_LOCAL_MACHINE,
        r"SOFTWARE\Microsoft\Windows\CurrentVersion\Explorer\SyncRootManager",
    );
    if let (Some(services), Some(user)) = (services, user_id()) {
        for service in services.children() {
            let Some(service) = services.child(&service) else {
                continue;
            };
            let roots = service.child("UserSyncRoots");
            if let Some(path) = roots.and_then(|roots| roots.text(&user)) {
                let name = service.text("DisplayNameResource");
                add(path, name.and_then(|name| indirect(&name)));
            }
        }
    }
    if let Some(accounts) = open(HKEY_CURRENT_USER, r"Software\Microsoft\OneDrive\Accounts") {
        for account in accounts.children() {
            let account = accounts.child(&account);
            if let Some(path) = account.and_then(|account| account.text("UserFolder")) {
                add(path, None);
            }
        }
    }
    found
}

/// Security identifier of the user, as the registry names it.
fn user_id() -> Option<String> {
    let mut token = HANDLE::default();
    // SAFETY: `buffer` is large and aligned enough for `TOKEN_USER` and the identifier behind
    // it, to which `Sid` points. Handle and text are released once.
    unsafe {
        OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token).ok()?;
        let mut buffer = [0_u64; 64];
        let mut len = 0;
        let read = GetTokenInformation(
            token,
            TokenUser,
            Some(buffer.as_mut_ptr().cast()),
            size_of_val(&buffer) as u32,
            &mut len,
        );
        let _ = CloseHandle(token);
        read.ok()?;
        let user = &*buffer.as_ptr().cast::<TOKEN_USER>();
        let mut text = PWSTR::null();
        ConvertSidToStringSidW(user.User.Sid, &mut text).ok()?;
        let id = text.to_string().ok();
        LocalFree(Some(HLOCAL(text.0.cast())));
        id
    }
}

/// Text that is written as a reference to a resource, such as `@file.dll,-101`.
fn indirect(text: &std::ffi::OsStr) -> Option<String> {
    let mut buffer = [0; 256];
    // SAFETY: the buffer outlives the call.
    unsafe { SHLoadIndirectString(&HSTRING::from(text), &mut buffer, None).ok()? };
    let name = text_in(&buffer).to_string_lossy().into_owned();
    (!name.is_empty()).then_some(name)
}

fn libraries(folder: &str) -> Vec<Location> {
    let Ok(files) = std::fs::read_dir(on_disk(&path_from_text(folder))) else {
        return vec![];
    };
    let mut found: Vec<Location> = files
        .filter_map(|file| {
            let name = path_text(file.ok()?.file_name());
            let plain = name.strip_suffix(".library-ms")?;
            let path = format!("{folder}\\{name}");
            let label = display_name(&path).unwrap_or_else(|| plain.to_owned());
            Some(Location {
                online: true,
                ..location(LocationKind::Library, path, label)
            })
        })
        .collect();
    found.sort_by(|a, b| a.path.cmp(&b.path));
    found
}

/// The name that Windows shows for a file, in its own language.
fn display_name(path: &str) -> Option<String> {
    let _com = Com::start();
    let mut info = SHFILEINFOW::default();
    // SAFETY: `info` has the size that is given and outlives the call.
    let found = unsafe {
        SHGetFileInfoW(
            &HSTRING::from(path_from_text(path).as_os_str()),
            FILE_FLAGS_AND_ATTRIBUTES(0),
            Some(&mut info),
            size_of::<SHFILEINFOW>() as u32,
            SHGFI_DISPLAYNAME,
        )
    };
    let name = text_in(&info.szDisplayName).to_string_lossy().into_owned();
    (found != 0 && !name.is_empty()).then_some(name)
}

/// Linux distributions that are installed.
fn linux(open: Open) -> Vec<Location> {
    const LIST: &str = r"Software\Microsoft\Windows\CurrentVersion\Lxss";
    let Some(list) = open(HKEY_CURRENT_USER, LIST) else {
        return vec![];
    };
    let names = list.children().into_iter().filter_map(|id| {
        let name = list.child(&id)?.text("DistributionName")?;
        // Docker keeps its own systems there, without files for the user.
        let name = name.into_string().ok()?;
        (!name.starts_with("docker-desktop")).then_some(name)
    });
    let mut names: Vec<String> = names.collect();
    names.sort();
    names
        .into_iter()
        .map(|name| {
            location(
                LocationKind::Linux,
                format!(r"\\wsl.localhost\{name}"),
                name,
            )
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::win::registry::Scratch;

    #[test]
    fn windows_lists_its_drives_and_the_folders_of_the_user() {
        let places = System.list();
        let system = std::env::var("SystemDrive").unwrap() + "\\";
        let drive = places.iter().find(|place| place.path == system).unwrap();
        assert_eq!(drive.kind, LocationKind::Fixed);
        let facts = System.check(drive);
        assert!(facts.online);
        assert!(facts.total_bytes > facts.free_bytes && facts.free_bytes > Some(0.0));
        assert!(facts.label.unwrap().contains(system.trim_end_matches('\\')));

        let home = places
            .iter()
            .find(|place| place.known == Some(KnownFolder::Home));
        assert_eq!(home.unwrap().path, std::env::var("USERPROFILE").unwrap());
        assert!(System.check(home.unwrap()).online);

        // A letter that nothing has.
        let free = ('A'..='Z').find(|letter| !places.iter().any(|p| p.path.starts_with(*letter)));
        let path = format!("{}:\\", free.unwrap());
        assert!(
            !System
                .check(&location(LocationKind::Removable, path, String::new()))
                .online
        );
    }

    #[test]
    fn the_registry_names_the_user() {
        assert!(user_id().unwrap().starts_with("S-1-"));
    }

    /// Reads the roots of the registry from two keys of the test.
    #[test]
    fn places_are_listed_that_only_the_registry_knows() {
        let scratch = Scratch::new("places");
        // SAFETY: no arguments.
        let present = unsafe { GetLogicalDrives() };
        let absent: Vec<char> = ('A'..='Z')
            .filter(|letter| present & (1 << (*letter as u32 - 'A' as u32)) == 0)
            .collect();
        let (first, last) = (absent[0], absent[absent.len() - 1]);
        for letter in [last, first, 'C'] {
            let key = format!("user\\Network\\{letter}");
            scratch.set(&key, "RemotePath", r"\\nas\studio");
        }
        const SERVICES: &str =
            r"machine\SOFTWARE\Microsoft\Windows\CurrentVersion\Explorer\SyncRootManager\Drop";
        scratch.set(SERVICES, "DisplayNameResource", "Drop");
        let user = user_id().unwrap();
        scratch.set(&format!("{SERVICES}\\UserSyncRoots"), &user, r"X:\Drop");
        const ONEDRIVE: &str = r"user\Software\Microsoft\OneDrive\Accounts";
        for (account, path) in [("Personal", r"X:\OneDrive"), ("Business1", r"x:\drop")] {
            scratch.set(&format!("{ONEDRIVE}\\{account}"), "UserFolder", path);
        }
        const LINUX: &str = r"user\Software\Microsoft\Windows\CurrentVersion\Lxss";
        for name in ["Ubuntu", "docker-desktop", "Debian"] {
            scratch.set(&format!("{LINUX}\\{{{name}}}"), "DistributionName", name);
        }

        let places = list(&|root, path| {
            let root = if root == HKEY_CURRENT_USER {
                "user"
            } else {
                "machine"
            };
            Key::open(HKEY_CURRENT_USER, &scratch.path(&format!("{root}\\{path}")))
        });
        let of = |kind: LocationKind| -> Vec<(&str, &str)> {
            let found = places.iter().filter(|place| place.kind == kind);
            found.map(|p| (p.label.as_str(), p.path.as_str())).collect()
        };
        assert_eq!(
            of(LocationKind::Cloud),
            [("Drop", r"X:\Drop"), ("OneDrive", r"X:\OneDrive")]
        );
        assert_eq!(
            of(LocationKind::Linux),
            [
                ("Debian", r"\\wsl.localhost\Debian"),
                ("Ubuntu", r"\\wsl.localhost\Ubuntu")
            ]
        );
        // Disconnected drives stand between the others, and `C:` is there once.
        let drives: Vec<&str> = places
            .iter()
            .map(|place| place.path.as_str())
            .take_while(|path| path.len() == 3)
            .collect();
        assert!(drives.is_sorted() && drives.contains(&"C:\\"), "{drives:?}");
        for letter in [first, last] {
            let path = format!("{letter}:\\");
            let drive = places.iter().find(|place| place.path == path).unwrap();
            assert_eq!(drive.kind, LocationKind::Network);
        }
        assert_eq!(drives.iter().filter(|path| **path == "C:\\").count(), 1);
    }

    #[test]
    fn libraries_are_the_files_of_their_folder() {
        let folder = std::env::temp_dir().join(format!("gf-library-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        for name in ["样片.library-ms", "desktop.ini"] {
            std::fs::write(folder.join(name), "").unwrap();
        }
        let found = libraries(folder.to_str().unwrap());
        std::fs::remove_dir_all(&folder).unwrap();
        assert_eq!(found.len(), 1);
        assert!(found[0].label.starts_with("样片") && found[0].online);
        assert_eq!(
            found[0].path,
            folder.join("样片.library-ms").to_str().unwrap()
        );
        assert!(libraries("X:\\gf-none").is_empty());
    }
}
