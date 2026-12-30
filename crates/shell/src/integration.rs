//! GoodFiles as the default file manager, and its start together with Windows. Both are off
//! until the person turns them on.
//!
//! Folders and drives get an `open` command of the person who is signed in, which goes before
//! the one of File Explorer. Places without a path, such as the control panel, are of the class
//! `Folder` alone and stay with File Explorer, and so do applications that ask File Explorer
//! directly to select a file. Windows+E is a command of a class of its own. That one is not
//! documented by Microsoft, but other file managers have used it since Windows 10.

mod backup;

use crate::desktop::Places;
use backup::{Backup, Change, Group};
use gf_contracts::shell::{GetIntegration, Integration, SetIntegration};
use gf_runtime::{Builder, Result};
use std::sync::{Arc, Mutex, PoisonError};
use windows::Win32::UI::Shell::{SHCNE_ASSOCCHANGED, SHCNF_IDLIST, SHChangeNotify};

const RUN: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Run";
/// Where the Task Manager notes what the person has turned off there.
const APPROVED: &str =
    "Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\StartupApproved\\Run";
const NAME: &str = "GoodFiles";
const DELEGATE: &str = "DelegateExecute";
/// What Windows+E and the button of File Explorer in the taskbar open.
const EXPLORER: &str =
    "CLSID\\{52205fd8-5dfb-447d-801a-d0b52f2e83e1}\\shell\\opennewwindow\\command";

pub struct Integrated {
    places: Places,
    /// Held while something is changed.
    change: Mutex<()>,
}

impl Integrated {
    pub fn new(places: Places) -> Self {
        let change = Mutex::default();
        Self { places, change }
    }

    pub fn register(self: &Arc<Self>, builder: &mut Builder) {
        let own = self.clone();
        builder.command::<GetIntegration>(move |_, _| Ok(own.get()));
        let own = self.clone();
        builder.ordered::<SetIntegration>(
            "shell.integration",
            |_| 0,
            move |_, wanted| {
                own.set(wanted)?;
                Ok(own.get())
            },
        );
    }

    /// Read from the registry, because other applications change it as well.
    fn get(&self) -> Integration {
        Integration {
            default_file_manager: self.opens_folders(),
            start_with_windows: self.starts(),
        }
    }

    fn set(&self, wanted: Integration) -> Result<()> {
        let _change = self.change.lock().unwrap_or_else(PoisonError::into_inner);
        // Turned off also removes what a copy in another folder has left.
        if !wanted.start_with_windows || !self.starts() {
            self.set_start(wanted.start_with_windows)?;
        }
        if wanted.default_file_manager {
            if !self.opens_folders() {
                self.open_folders()?;
            }
            return Ok(());
        }
        self.leave_folders()
    }

    pub fn undo(&self) -> Result<()> {
        let _change = self.change.lock().unwrap_or_else(PoisonError::into_inner);
        let start = self.set_start(false);
        let folders = self.leave_folders();
        self.places.keys.delete_empty("Software\\GoodFiles");
        start.and(folders)
    }

    fn starts(&self) -> bool {
        let keys = &self.places.keys;
        let command = keys.text(RUN, NAME);
        // Turned off in the Task Manager: the first byte is odd.
        let off = keys.raw(APPROVED, NAME);
        let off = off.is_some_and(|raw| raw.bytes.first().is_some_and(|first| first % 2 == 1));
        command.is_some_and(|command| same(&command, &self.start())) && !off
    }

    fn start(&self) -> String {
        self.places.command("--background")
    }

    fn set_start(&self, on: bool) -> Result<()> {
        let keys = &self.places.keys;
        if on {
            keys.set_text(RUN, NAME, &self.start())?;
        } else {
            keys.delete_value(RUN, NAME)?;
        }
        // The person has just decided otherwise here.
        keys.delete_value(APPROVED, NAME)
    }

    fn folder_group(&self, class: &str) -> Group {
        let command = format!("{class}\\shell\\open\\command");
        Group {
            command: Change::new(&command, "", &self.places.command("\"%1\"")),
            // The verb becomes the default one last, when its command is there.
            others: vec![
                Change::new(&command, DELEGATE, ""),
                Change::new(&format!("{class}\\shell"), "", "open"),
            ],
        }
    }

    fn folders(&self) -> [Group; 2] {
        ["Directory", "Drive"].map(|class| self.folder_group(class))
    }

    fn explorer(&self) -> Group {
        Group {
            command: Change::new(EXPLORER, "", &self.places.command("--new-window")),
            others: vec![Change::new(EXPLORER, DELEGATE, "")],
        }
    }

    fn opens_folders(&self) -> bool {
        let backup = Backup::new(&self.places.keys);
        self.folders().iter().all(|group| backup.applies(group))
    }

    fn open_folders(&self) -> Result<()> {
        let backup = Backup::new(&self.places.keys);
        // What is left of an earlier time, for example of a copy in another folder.
        let mut result = backup.restore();
        for group in self.folders().iter().chain([&self.explorer()]) {
            result = result.and_then(|()| backup.apply(group));
        }
        if result.is_err() {
            let _ = backup.restore();
        }
        self.tell_windows();
        result
    }

    fn leave_folders(&self) -> Result<()> {
        let backup = Backup::new(&self.places.keys);
        if !backup.exists() && !self.opens_folders() {
            return Ok(());
        }
        let mut result = backup.restore();
        if result.is_ok() && self.opens_folders() {
            // The notes about the earlier state are lost. Making new ones tells what is ours.
            let groups = self.folders().into_iter().chain([self.explorer()]);
            for group in groups.filter(|group| backup.applies(group)) {
                result = result.and_then(|()| backup.apply(&group));
            }
            result = result.and_then(|()| backup.restore());
        }
        self.tell_windows();
        result
    }

    fn tell_windows(&self) {
        if self.places.real {
            // SAFETY: a plain call without data.
            unsafe { SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, None, None) };
        }
    }
}

/// Paths do not depend on capital letters.
fn same(one: &str, other: &str) -> bool {
    one.to_lowercase() == other.to_lowercase()
}

#[cfg(test)]
mod tests;
