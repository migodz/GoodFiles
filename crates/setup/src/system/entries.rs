//! What the application has written into Windows while it ran. It takes that back itself; this
//! is for an application that is damaged or gone. The same keys as in its module `shell`.
//!
//! Only what still leads to this installation is removed: another copy, or another program that
//! has become the default file manager since then, keeps its entries.

use super::path::{real, same_name, within};
use super::registry::{Key, Raw, delete_empty, delete_tree, delete_value, keys_in, read_text};
use super::win::Com;
use super::{APP_ID, NAME};
use gf_install::Installation;
use std::ffi::{OsStr, OsString};
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use windows::UI::Notifications::ToastNotificationManager;
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows::Win32::System::Registry::HKEY_CURRENT_USER;
use windows::Win32::UI::Shell::{
    DestinationList, ICustomDestinationList, SHCNE_ASSOCCHANGED, SHCNF_IDLIST, SHChangeNotify,
};
use windows::core::HSTRING;

const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
/// Whether the user has turned that off in the Task Manager.
const APPROVED: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run";
/// Where Windows itself notes when a jump list has changed, by the name of the application.
const JUMP_LISTS: &str = r"Software\Microsoft\Windows\CurrentVersion\Search\JumplistData";
const CLASSES: &str = r"Software\Classes";
/// Of folders and drives. The verb is the default one of the class while it is ours.
const OPEN: [&str; 2] = [r"Directory\shell", r"Drive\shell"];
/// What Windows+E opens.
const EXPLORER: &str = r"CLSID\{52205fd8-5dfb-447d-801a-d0b52f2e83e1}\shell\opennewwindow\command";
const DELEGATE: &str = "DelegateExecute";
/// What Windows starts after a click on a notification.
const ACTIVATOR: &str = r"CLSID\{7ed1c0f5-2b0d-4b43-9a5e-6d3f1c6b8e42}";
const OWN: &str = r"Software\GoodFiles";
/// One key for every change to the classes, with what was there before.
const NOTES: &str = r"Software\GoodFiles\DefaultFileManager";

#[derive(Debug, Clone, Default)]
pub struct Entries {
    /// Empty, or a key of a test with a backslash at its end.
    below: String,
}

impl Entries {
    /// In another key of `HKEY_CURRENT_USER`, for tests. Leaves out what is not in the registry.
    pub fn under(parent: &str) -> Self {
        Self {
            below: format!(r"{parent}\"),
        }
    }

    /// Call it while the folder of the installation is there, because it compares paths.
    pub(super) fn remove(&self, installation: &Installation) -> io::Result<()> {
        let root = real(installation.root());
        let ours = |key: &str| self.leads_to(key, "", &root);

        // Every part is tried, and the first failure is reported.
        let start = self.remove_start(&root);
        let notes = self.take_back(&root);
        let class = self.key(CLASSES);
        let mut folders = Ok(());
        for shell in OPEN.map(|shell| format!(r"{class}\{shell}")) {
            let command = format!(r"{shell}\open\command");
            // Without notes nobody knows what was there before; usually nothing.
            if ours(&command) {
                folders = folders
                    .and(delete_if(&shell, "", "open"))
                    .and(remove_command(&command, &class));
            }
        }
        let explorer = format!(r"{class}\{EXPLORER}");
        if ours(&explorer) {
            folders = folders.and(remove_command(&explorer, &class));
        }
        let notifications = self.remove_notifications(&class, &root);
        delete_empty(&self.key(OWN));
        if self.below.is_empty() {
            // SAFETY: A plain call without data.
            unsafe { SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, None, None) };
        }
        start.and(notes).and(folders).and(notifications)
    }

    /// The menu of the icon on the taskbar, with the names of folders. It belongs to all copies.
    /// Goes on with [`JumpList::forget`].
    pub(super) fn remove_jump_list(&self) -> JumpList {
        let key = self.key(JUMP_LISTS);
        let noted = Raw::read(&key, APP_ID);
        let changes = self.below.is_empty() && delete_jump_list().is_ok();
        JumpList {
            key,
            noted,
            until: Instant::now() + Duration::from_secs(if changes { 2 } else { 0 }),
        }
    }

    fn key(&self, key: &str) -> String {
        format!("{}{key}", self.below)
    }

    fn leads_to(&self, key: &str, value: &str, root: &Path) -> bool {
        read_text(HKEY_CURRENT_USER, key, value)
            .is_some_and(|command| is_command_in(&command, root))
    }

    fn remove_start(&self, root: &Path) -> io::Result<()> {
        let (run, approved) = (self.key(RUN), self.key(APPROVED));
        let ours = self.leads_to(&run, NAME, root);
        if ours {
            delete_value(&run, NAME)?;
        }
        // Says nothing without the other one.
        if ours || Raw::read(&run, NAME).is_none() {
            delete_value(&approved, NAME)?;
        }
        Ok(())
    }

    /// Goes back to what was there before the application became the default file manager.
    fn take_back(&self, root: &Path) -> io::Result<()> {
        let notes = self.key(NOTES);
        // The last change comes first, so a command goes after what belongs to it.
        for name in keys_in(&notes).iter().rev() {
            let from = format!(r"{notes}\{name}");
            // One that was not written to its end has no change yet.
            let Some(note) = Note::read(&from) else {
                delete_tree(&from)?;
                continue;
            };
            if !is_command_in(&note.command, root) {
                continue;
            }
            self.undo(&note)?;
            delete_tree(&from)?;
        }
        delete_empty(&notes);
        Ok(())
    }

    fn undo(&self, note: &Note) -> io::Result<()> {
        let classes = format!(r"{CLASSES}\");
        // Nothing else was ever changed.
        if !note.key.starts_with(&classes) {
            return Ok(());
        }
        let key = self.key(&note.key);
        let command = read_text(HKEY_CURRENT_USER, &self.key(&note.command_key), "");
        if command.is_some_and(|command| !same_name(&command, &note.command)) {
            // Another program has its own command here now, which needs the rest.
            return Ok(());
        }
        if Raw::read(&key, &note.value) == Some(Raw::text(&note.written)) {
            match &note.before {
                Some(before) => Key::create(&key)?.set(&note.value, before.kind, &before.bytes)?,
                None => delete_value(&key, &note.value)?,
            }
        }
        delete_levels(&key, &self.key(CLASSES), note.made);
        Ok(())
    }

    fn remove_notifications(&self, classes: &str, root: &Path) -> io::Result<()> {
        let activator = format!(r"{classes}\{ACTIVATOR}");
        let server = format!(r"{activator}\LocalServer32");
        if !self.leads_to(&server, "", root) {
            return Ok(());
        }
        if self.below.is_empty() {
            // Those that are still listed would lead nowhere.
            let _com = Com::new()?;
            let history = ToastNotificationManager::History();
            let _ = history.and_then(|history| history.ClearWithId(&HSTRING::from(APP_ID)));
        }
        // The class last: it tells whose they are when this has to be done again.
        delete_tree(&format!(r"{classes}\AppUserModelId\{APP_ID}"))?;
        delete_tree(&activator)
    }
}

/// One that was removed. The Explorer notes that a moment later, under the name of the
/// application, even when there was no list.
pub(super) struct JumpList {
    key: String,
    noted: Option<Raw>,
    until: Instant,
}

impl JumpList {
    /// Waits for the note and removes it.
    pub(super) fn forget(self) -> io::Result<()> {
        while Raw::read(&self.key, APP_ID) == self.noted && Instant::now() < self.until {
            std::thread::sleep(Duration::from_millis(20));
        }
        delete_value(&self.key, APP_ID)
    }
}

fn delete_jump_list() -> io::Result<()> {
    let _com = Com::new()?;
    // SAFETY: Plain calls; the text lives until they return.
    unsafe {
        let list: ICustomDestinationList =
            CoCreateInstance(&DestinationList, None, CLSCTX_INPROC_SERVER)?;
        list.DeleteList(&HSTRING::from(APP_ID))?;
    }
    Ok(())
}

struct Note {
    key: String,
    value: String,
    written: String,
    /// What the change belongs to, and what that was set to.
    command_key: String,
    command: OsString,
    /// How many keys at the end of the path were new.
    made: usize,
    before: Option<Raw>,
}

impl Note {
    fn read(from: &str) -> Option<Self> {
        let raw = |value: &str| read_text(HKEY_CURRENT_USER, from, value);
        let text = |value: &str| raw(value)?.into_string().ok();
        Some(Self {
            key: text("Key")?,
            value: text("Value")?,
            written: text("Written")?,
            command_key: text("CommandKey")?,
            command: raw("Command")?,
            // The last one says that the note is complete.
            made: text("Made")?.parse().ok()?,
            before: Raw::read(from, "Before"),
        })
    }
}

fn delete_if(key: &str, value: &str, text: &str) -> io::Result<()> {
    if Raw::read(key, value) == Some(Raw::text(text)) {
        delete_value(key, value)?;
    }
    Ok(())
}

fn remove_command(key: &str, classes: &str) -> io::Result<()> {
    delete_if(key, DELEGATE, "")?;
    delete_value(key, "")?;
    delete_levels(key, classes, usize::MAX);
    Ok(())
}

/// Up to `count` keys from the inside, as long as nothing is in them. The classes stay.
fn delete_levels(key: &str, classes: &str, count: usize) {
    let mut levels = std::iter::successors(Some(key), |key| Some(key.rsplit_once('\\')?.0))
        .take_while(|key| key.len() > classes.len())
        .take(count);
    levels.all(delete_empty);
}

/// Whether the command starts a program of the installation in this real folder.
fn is_command_in(command: &OsStr, root: &Path) -> bool {
    // The application always writes them with quotes.
    let text = command.to_string_lossy();
    let program = text.strip_prefix('"').and_then(|rest| rest.split_once('"'));
    program.is_some_and(|(program, _)| {
        let program = PathBuf::from(program);
        program.is_absolute() && within(&real(&program), root)
    })
}
