//! The menu of the button in the taskbar: favourites, recent folders and a new window.
//!
//! Follows the library, which other parts of the application fill. A click starts the
//! application with the folder, and the copy that runs takes it over.

mod removed;

use crate::APP_ID;
use crate::desktop::launcher;
use crate::{items, language, sta};
use gf_contracts::library::{GetFavorites, GetRecent, LibraryChanged, RecentItemsQuery};
use gf_contracts::settings::{GetSettings, SettingsChanged};
use gf_contracts::{Empty, TimestampMs};
use gf_runtime::{Builder, Context, WeakContext};
use removed::Removed;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, SystemTime};
use windows::Win32::Foundation::E_ACCESSDENIED;
use windows::Win32::Storage::EnhancedStorage::PKEY_Title;
use windows::Win32::System::Com::StructuredStorage::PROPVARIANT;
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows::Win32::UI::Shell::Common::{IObjectArray, IObjectCollection};
use windows::Win32::UI::Shell::PropertiesSystem::IPropertyStore;
use windows::Win32::UI::Shell::{
    DestinationList, EnumerableObjectCollection, ICustomDestinationList, IShellLinkW, ShellLink,
};
use windows::core::{HSTRING, Interface};

/// The start of the application has more important work, and changes come in groups.
const FIRST: Duration = Duration::from_secs(5);
const QUIET: Duration = Duration::from_secs(1);
/// Windows shows about this many together.
const MOST: usize = 10;
/// More than are shown, because favourites and what the person has removed do not count.
const RECENT: u32 = 60;
const LANGUAGE: &str = "settings.language";
/// When it is off, the library gives out no recent items.
const RECENTS: &str = "settings.keepRecent";
const REMOVED: &str = "jump-list-removed.txt";

pub struct JumpList {
    changes: Mutex<Option<Sender<Change>>>,
    /// Folder for what this crate stores.
    data: PathBuf,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Change {
    /// Others may follow.
    Soon,
    /// The person has asked for it and may look at once.
    Now,
}

impl JumpList {
    pub fn new(data: &Path) -> Self {
        Self {
            changes: Mutex::default(),
            data: data.to_owned(),
        }
    }

    pub fn register(self: &Arc<Self>, builder: &mut Builder) {
        let own = self.clone();
        builder.on::<LibraryChanged>(move |_, changed| {
            if changed.favorites || changed.recent {
                own.changed(Change::Soon);
            }
        });
        let own = self.clone();
        builder.on::<SettingsChanged>(move |_, changed| {
            let has = |setting: &str| {
                let reset = changed.reset.iter().any(|key| key == setting);
                reset || changed.values.contains_key(setting)
            };
            if has(RECENTS) {
                own.changed(Change::Now);
            } else if has(LANGUAGE) {
                own.changed(Change::Soon);
            }
        });
    }

    pub fn start(&self, context: &Context) {
        let (sender, changes) = mpsc::channel();
        let context = context.downgrade();
        *self.sender() = Some(sender);
        let file = self.data.join(REMOVED);
        std::thread::spawn(move || {
            let mut removed = Removed::read(file);
            follow(&changes, &context, [FIRST, QUIET], &mut removed, show);
        });
    }

    pub fn stop(&self) {
        *self.sender() = None;
    }

    fn changed(&self, change: Change) {
        if let Some(sender) = &*self.sender() {
            let _ = sender.send(change);
        }
    }

    fn sender(&self) -> std::sync::MutexGuard<'_, Option<Sender<Change>>> {
        self.changes.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Ends when the sender is gone or the application has ended. `show` answers with the folders
/// that the person has removed from the menu since the last time.
fn follow(
    changes: &Receiver<Change>,
    context: &WeakContext,
    [first, quiet]: [Duration; 2],
    removed: &mut Removed,
    mut show: impl FnMut(Menu) -> Vec<String>,
) {
    let mut wait = first;
    let mut shown = None;
    loop {
        // Goes on when nothing has come for a while.
        loop {
            match changes.recv_timeout(wait) {
                Ok(Change::Soon) => (),
                Ok(Change::Now) | Err(RecvTimeoutError::Timeout) => break,
                Err(RecvTimeoutError::Disconnected) => return,
            }
        }
        let Some(menu) = context
            .upgrade()
            .map(|context| Menu::read(&context, removed))
        else {
            return;
        };
        if shown.as_ref() != Some(&menu) {
            removed.add(show(menu.clone()), &menu.favorites, now());
            shown = Some(menu);
        }
        wait = match changes.recv() {
            Ok(Change::Soon) => quiet,
            Ok(Change::Now) => Duration::ZERO,
            Err(_) => return,
        };
    }
}

fn now() -> TimestampMs {
    let now = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH);
    now.unwrap_or_default().as_millis() as TimestampMs
}

fn show(menu: Menu) -> Vec<String> {
    // Windows without a taskbar has none of this, and nobody waits for the answer.
    sta::run(move || write(APP_ID, &launcher(), &menu).map_err(|cause| items::error(&cause)))
        .unwrap_or_default()
}

/// For the uninstaller.
pub fn remove(data: &Path) {
    let _ = std::fs::remove_file(data.join(REMOVED));
    let _ = sta::run(|| {
        // SAFETY: plain calls.
        unsafe {
            let list: windows::core::Result<ICustomDestinationList> =
                CoCreateInstance(&DestinationList, None, CLSCTX_INPROC_SERVER);
            list.and_then(|list| list.DeleteList(&HSTRING::from(APP_ID)))
        }
        .map_err(|cause| items::error(&cause))
    });
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct Menu {
    chinese: bool,
    favorites: Vec<String>,
    recent: Vec<String>,
}

impl Menu {
    /// What cannot be read is left out, and so is what the person has removed.
    fn read(context: &Context, removed: &mut Removed) -> Self {
        let favorites = context.call::<GetFavorites>(Empty {});
        let favorites: gf_runtime::Result<Vec<_>> =
            favorites.map(|all| all.items.into_iter().map(|it| it.path).collect());
        if let Ok(favorites) = &favorites {
            removed.keep_favorites(favorites);
        }
        let mut favorites = favorites.unwrap_or_default();
        let recent = context.call::<GetRecent>(RecentItemsQuery {
            limit: RECENT,
            folders: Some(true),
        });
        let recent = recent.map(|recent| recent.items);
        let kept = keeps_recent(context);
        if let Ok(recent) = &recent {
            // An empty list means two things: nothing is kept, or nothing is shown.
            removed.keep_recent(recent, kept);
        }
        // The library may not have heard of a change yet.
        let recent = recent.unwrap_or_default().into_iter().filter(|_| kept);
        let recent = recent
            .map(|item| item.path)
            // Windows does not accept an entry twice.
            .filter(|path| !favorites.iter().any(|favorite| same(favorite, path)))
            .filter(|path| !removed.has(path))
            .take(MOST)
            .collect();
        favorites.retain(|path| !removed.has(path));
        favorites.truncate(MOST);
        Self {
            chinese: language::chinese(context),
            favorites,
            recent,
        }
    }
}

fn keeps_recent(context: &Context) -> bool {
    let stored = context.call::<GetSettings>(Empty {});
    let chosen = stored.ok().and_then(|it| it.values.get(RECENTS)?.as_bool());
    chosen.unwrap_or(true)
}

fn same(one: &str, other: &str) -> bool {
    one.to_lowercase() == other.to_lowercase()
}

/// Answers with the folders that the person has removed since the last time. Windows tells it
/// once. Needs an apartment.
fn write(id: &str, program: &Path, menu: &Menu) -> windows::core::Result<Vec<String>> {
    let (favorites, recent, window) = if menu.chinese {
        ("收藏", "最近使用的文件夹", "新建窗口")
    } else {
        ("Favorites", "Recent folders", "New window")
    };
    // SAFETY: plain calls in the apartment of this thread; the texts live until they return.
    unsafe {
        let list: ICustomDestinationList =
            CoCreateInstance(&DestinationList, None, CLSCTX_INPROC_SERVER)?;
        list.SetAppID(&HSTRING::from(id))?;
        let mut slots = 0;
        let removed: IObjectArray = list.BeginList(&mut slots)?;
        let removed = arguments(&removed);
        for (title, paths) in [(favorites, &menu.favorites), (recent, &menu.recent)] {
            // Windows refuses these.
            let paths = paths.iter().map(|path| (path, quoted(path)));
            let paths = paths.filter(|(_, quoted)| !removed.contains(quoted));
            let links = paths.map(|(path, arguments)| folder(program, path, &arguments));
            let links = links.collect::<windows::core::Result<Vec<_>>>()?;
            if links.is_empty() {
                continue;
            }
            match list.AppendCategory(&HSTRING::from(title), &collection(&links)?) {
                // Turned off in the settings of Windows. The new window stays.
                Err(cause) if cause.code() == E_ACCESSDENIED => (),
                result => result?,
            }
        }
        let icon = program.to_string_lossy();
        let window = link(program, window, "--new-window", (&icon, 0))?;
        list.AddUserTasks(&collection(&[window])?)?;
        list.CommitList()?;
        Ok(removed.iter().filter_map(|path| unquoted(path)).collect())
    }
}

fn folder(program: &Path, path: &str, arguments: &str) -> windows::core::Result<IShellLinkW> {
    let name = Path::new(path).file_name();
    let name = name.map_or(path.into(), |name| name.to_string_lossy());
    // The folder of Windows. Asking for the icon of this one could wait for a network.
    let icon = ("%SystemRoot%\\System32\\imageres.dll", -3);
    let link = link(program, &name, arguments, icon)?;
    // Longer ones are not accepted.
    let tip: String = path.chars().take(250).collect();
    // SAFETY: the text lives until the call returns.
    unsafe { link.SetDescription(&HSTRING::from(tip))? };
    Ok(link)
}

fn link(
    program: &Path,
    title: &str,
    arguments: &str,
    (icon, number): (&str, i32),
) -> windows::core::Result<IShellLinkW> {
    // SAFETY: as in `write`.
    unsafe {
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
        link.SetPath(&HSTRING::from(program))?;
        link.SetArguments(&HSTRING::from(arguments))?;
        link.SetIconLocation(&HSTRING::from(icon), number)?;
        let store: IPropertyStore = link.cast()?;
        store.SetValue(&PKEY_Title, &PROPVARIANT::from(title))?;
        store.Commit()?;
        Ok(link)
    }
}

/// # Safety
/// The links belong to the apartment of this thread.
unsafe fn collection(links: &[IShellLinkW]) -> windows::core::Result<IObjectArray> {
    // SAFETY: plain calls.
    unsafe {
        let all: IObjectCollection =
            CoCreateInstance(&EnumerableObjectCollection, None, CLSCTX_INPROC_SERVER)?;
        for link in links {
            all.AddObject(link)?;
        }
        all.cast()
    }
}

/// # Safety
/// As for `collection`.
unsafe fn arguments(links: &IObjectArray) -> Vec<String> {
    // SAFETY: plain calls; the buffer lives until the call returns.
    unsafe {
        let links = (0..links.GetCount().unwrap_or_default())
            .filter_map(|index| links.GetAt::<IShellLinkW>(index).ok());
        links
            .filter_map(|link| {
                let mut text = vec![0; 32 * 1024];
                link.GetArguments(&mut text).ok()?;
                Some(items::text(&text))
            })
            .collect()
    }
}

/// One argument on a command line. A backslash before the last quotation mark would take its
/// meaning away.
fn quoted(path: &str) -> String {
    let end = path.len() - path.trim_end_matches('\\').len();
    format!("\"{path}{}\"", "\\".repeat(end))
}

fn unquoted(argument: &str) -> Option<String> {
    let path = argument.strip_prefix('"')?.strip_suffix('"')?;
    let whole = path.trim_end_matches('\\');
    let half = (path.len() - whole.len()) / 2;
    Some(format!("{whole}{}", "\\".repeat(half)))
}

#[cfg(test)]
mod tests;
