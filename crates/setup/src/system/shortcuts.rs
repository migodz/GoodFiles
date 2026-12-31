use super::location::Programs;
use super::path::{is_link, real, same, same_name};
use super::win::{Com, known_folder};
use super::{APP_ID, NAME};
use gf_install::{Installation, PROGRAM};
use std::fs;
use std::io::{self, ErrorKind};
use std::mem::ManuallyDrop;
use std::path::{Path, PathBuf};
use windows::Win32::Storage::EnhancedStorage::PKEY_AppUserModel_ID;
use windows::Win32::System::Com::StructuredStorage::{
    PROPVARIANT, PROPVARIANT_0, PROPVARIANT_0_0, PROPVARIANT_0_0_0,
};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, CoCreateInstance, IPersistFile, STGM_READ,
};
use windows::Win32::System::Variant::VT_LPWSTR;
use windows::Win32::UI::Shell::PropertiesSystem::IPropertyStore;
use windows::Win32::UI::Shell::{
    FOLDERID_Desktop, FOLDERID_Programs, FOLDERID_UserPinned, IShellItem, IShellLinkW,
    IStartMenuPinnedList, SHCreateItemFromParsingName, ShellLink, StartMenuPin,
};
use windows::core::{HSTRING, Interface, PWSTR};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Place {
    StartMenu,
    Desktop,
}

#[derive(Debug)]
pub enum ShortcutError {
    /// The user has another shortcut with this name, which stays.
    Taken,
    Failed(io::Error),
}

impl<E: Into<io::Error>> From<E> for ShortcutError {
    fn from(error: E) -> Self {
        Self::Failed(error.into())
    }
}

/// The shortcuts to the application. They lead to the launcher, whose path never changes, so
/// updates leave them alone, wherever the user has put them.
#[derive(Debug, Clone)]
pub struct Shortcuts {
    pub start_menu: PathBuf,
    pub desktop: PathBuf,
    /// Copies that Windows makes of what the user pins to the taskbar.
    /// `None` where Windows has no such folder.
    pub pinned: Option<PathBuf>,
}

impl Shortcuts {
    /// Those of the current user.
    pub fn of_user() -> io::Result<Self> {
        Ok(Self {
            start_menu: known_folder(&FOLDERID_Programs)?,
            desktop: known_folder(&FOLDERID_Desktop)?,
            pinned: known_folder(&FOLDERID_UserPinned).ok(),
        })
    }

    fn file(&self, place: Place) -> PathBuf {
        let folder = match place {
            Place::StartMenu => &self.start_menu,
            Place::Desktop => &self.desktop,
        };
        folder.join(format!("{NAME}.lnk"))
    }

    /// Whether there is one where [`Shortcuts::create`] puts it. When the application is
    /// installed again, offer to create only those that were there: the user has removed or
    /// moved the others.
    pub fn exists(&self, place: Place, installation: &Installation) -> bool {
        Com::new()
            .and_then(|_com| target(&self.file(place)))
            .is_ok_and(|target| same(&target, &installation.launcher()))
    }

    /// Creates it, or replaces one of an installation that was somewhere else.
    pub fn create(&self, place: Place, installation: &Installation) -> Result<(), ShortcutError> {
        let _com = Com::new()?;
        let file = self.file(place);
        match target(&file) {
            Ok(target)
                if !target
                    .file_name()
                    .is_some_and(|name| same_name(name, PROGRAM.as_ref())) =>
            {
                return Err(ShortcutError::Taken);
            }
            Err(_) if fs::symlink_metadata(&file).is_ok() => return Err(ShortcutError::Taken),
            _ => {}
        }
        if let Some(folder) = file.parent() {
            fs::create_dir_all(folder)?;
        }
        let launcher = HSTRING::from(installation.launcher().as_path());
        // SAFETY: The texts and the interfaces live until each call returns.
        unsafe {
            let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
            link.SetPath(&launcher)?;
            link.SetIconLocation(&launcher, 0)?;
            set_app_id(&link)?;
            link.cast::<IPersistFile>()?
                .Save(&HSTRING::from(file.as_path()), true)?;
        }
        Ok(())
    }

    /// Takes back what [`Shortcuts::create`] has made.
    pub(super) fn take_back(&self, place: Place, installation: &Installation) {
        if self.exists(place, installation) {
            let _ = fs::remove_file(self.file(place));
        }
    }

    /// Removes every shortcut that leads to one of these programs: those in the Start menu, also
    /// where the user has moved them, on the desktop and on the taskbar. Returns those that
    /// could not be removed.
    pub(super) fn remove(&self, programs: &Programs) -> Vec<(PathBuf, io::Error)> {
        let com = match Com::new() {
            Ok(com) => com,
            Err(error) => return vec![(self.file(Place::StartMenu), error)],
        };
        let mut links = Vec::new();
        find_links(&self.start_menu, DEEPEST, &mut links);
        find_links(&self.desktop, 0, &mut links);
        if let Some(pinned) = &self.pinned {
            find_links(pinned, 2, &mut links);
        }
        let failed = links
            .into_iter()
            .filter(|link| target(link).is_ok_and(|target| programs.has(&target)))
            .filter_map(|link| {
                // Only takes it off the taskbar; the file can go without it.
                let _ = unpin(&link);
                match fs::remove_file(&link) {
                    Err(error) if error.kind() != ErrorKind::NotFound => Some((link, error)),
                    _ => None,
                }
            })
            .collect();
        drop(com);
        failed
    }
}

/// Levels of folders in the Start menu, far more than it shows.
const DEEPEST: u32 = 8;

fn find_links(folder: &Path, deeper: u32, links: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(folder).into_iter().flatten().flatten() {
        let Ok(found) = entry.metadata() else {
            continue;
        };
        let path = entry.path();
        if found.is_dir() {
            if deeper > 0 && !is_link(&found) {
                find_links(&path, deeper - 1, links);
            }
        } else if path
            .extension()
            .is_some_and(|kind| kind.eq_ignore_ascii_case("lnk"))
        {
            links.push(path);
        }
    }
}

/// What a shortcut leads to, as it was saved: nothing searches for a target that has moved.
fn target(link: &Path) -> io::Result<PathBuf> {
    let mut path = [0; 1024];
    // SAFETY: The texts, the buffer and the interfaces live until each call returns.
    unsafe {
        let shortcut: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
        shortcut
            .cast::<IPersistFile>()?
            .Load(&HSTRING::from(link), STGM_READ)?;
        shortcut.GetPath(&mut path, std::ptr::null_mut(), 0)?;
    }
    let end = path.iter().position(|unit| *unit == 0).unwrap_or(0);
    if end == 0 {
        // Leads to something that is not a file, such as an app from the Store.
        return Err(ErrorKind::NotFound.into());
    }
    Ok(real(
        HSTRING::from_wide(&path[..end]).to_os_string().as_ref(),
    ))
}

fn set_app_id(link: &IShellLinkW) -> windows::core::Result<()> {
    let id = HSTRING::from(APP_ID);
    // The type that Windows documents for this property. It borrows `id`, so nothing may free
    // the text through it.
    let value = ManuallyDrop::new(PROPVARIANT {
        Anonymous: PROPVARIANT_0 {
            Anonymous: ManuallyDrop::new(PROPVARIANT_0_0 {
                vt: VT_LPWSTR,
                Anonymous: PROPVARIANT_0_0_0 {
                    pwszVal: PWSTR(id.as_ptr().cast_mut()),
                },
                ..Default::default()
            }),
        },
    });
    let store: IPropertyStore = link.cast()?;
    // SAFETY: The store copies the value, and nothing writes to the text.
    unsafe {
        store.SetValue(&PKEY_AppUserModel_ID, &*value)?;
        store.Commit()
    }
}

/// What Windows recommends before removing any shortcut: the user may have pinned it.
fn unpin(link: &Path) -> windows::core::Result<()> {
    // SAFETY: The text and the interfaces live until each call returns.
    unsafe {
        let item: IShellItem = SHCreateItemFromParsingName(&HSTRING::from(link), None)?;
        let pins: IStartMenuPinnedList =
            CoCreateInstance(&StartMenuPin, None, CLSCTX_INPROC_SERVER)?;
        pins.RemoveFromList(&item)
    }
}
