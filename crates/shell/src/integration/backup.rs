//! Changes to the classes of file types that can be taken back.
//!
//! What was there before is noted in the registry as well, next to nothing else, so that it
//! also survives when the data of the application is deleted. A note is written before its
//! change, and the notes go when everything is back.

use super::{DELEGATE, same};
use crate::registry::{Raw, UserKeys};
use gf_runtime::Result;
use std::collections::HashSet;
use windows::Win32::System::Registry::{REG_EXPAND_SZ, REG_SZ};

const CLASSES: &str = "Software\\Classes";
const NOTES: &str = "Software\\GoodFiles\\DefaultFileManager";

pub struct Change {
    /// Below the classes.
    key: String,
    value: String,
    text: String,
}

impl Change {
    pub fn new(key: &str, value: &str, text: &str) -> Self {
        Self {
            key: format!("{CLASSES}\\{key}"),
            value: value.into(),
            text: text.into(),
        }
    }
}

/// Changes that only make sense together with a command.
pub struct Group {
    pub command: Change,
    /// In the order in which they are made.
    pub others: Vec<Change>,
}

pub struct Backup<'a>(&'a UserKeys);

struct Note {
    /// Name of its key.
    name: String,
    change: Change,
    /// Key of the command that the change belongs to, and what it was set to.
    command: (String, String),
    before: Option<Raw>,
    /// How many keys at the end of the path were new.
    made: usize,
}

impl<'a> Backup<'a> {
    pub fn new(keys: &'a UserKeys) -> Self {
        Self(keys)
    }

    pub fn exists(&self) -> bool {
        self.0.exists(NOTES)
    }

    /// Whether this is what Windows finds now.
    pub fn applies(&self, group: &Group) -> bool {
        self.has(&group.command) && group.others.iter().all(|change| self.has(change))
    }

    fn has(&self, change: &Change) -> bool {
        let raw = self.0.raw(&change.key, &change.value);
        raw.is_some_and(|raw| is_text(&raw, &change.text))
    }

    /// There must be no notes about the group yet.
    pub fn apply(&self, group: &Group) -> Result<()> {
        // Without a note our own command is no earlier state, and neither is what goes with it.
        let ours = self.has(&group.command);
        for change in std::iter::once(&group.command).chain(&group.others) {
            let before = self.0.raw(&change.key, &change.value);
            let note = Note {
                name: format!("{:03}", self.names().len()),
                change: Change {
                    key: change.key.clone(),
                    ..Change::new("", &change.value, &change.text)
                },
                command: (group.command.key.clone(), group.command.text.clone()),
                before: before.filter(|_| !ours),
                made: if ours {
                    // Down to the classes; keys that others use as well are never deleted.
                    levels(&change.key).count()
                } else {
                    levels(&change.key)
                        .take_while(|key| !self.0.exists(key))
                        .count()
                },
            };
            self.write(&note)?;
            self.0.set_text(&change.key, &change.value, &change.text)?;
        }
        Ok(())
    }

    /// Takes everything back that is still as it was set, and forgets the rest. When this
    /// fails, the notes stay, and it can be done again.
    pub fn restore(&self) -> Result<()> {
        // A note that was not written to its end has no change yet.
        let names = self.names();
        let notes: Vec<_> = names.iter().filter_map(|name| self.read(name)).collect();
        // Known before the first step, because the steps change what is compared here.
        let taken = notes.iter().filter(|note| self.is_taken(note));
        let taken: HashSet<_> = taken.map(|note| note.change.key.as_str()).collect();
        // The last changes come first, so a command goes after what belongs to it.
        for note in notes.iter().rev() {
            // Another application has its own command here now, which needs the rest.
            if !taken.contains(note.command.0.as_str()) {
                self.take_back(note)?;
            }
        }
        self.0.delete_all(NOTES)
    }

    /// Whether the note is about a command, and another application has replaced that or what
    /// goes before it. What was there earlier does not count: it has come back already.
    fn is_taken(&self, note: &Note) -> bool {
        let Change { key, value, text } = &note.change;
        if *key != note.command.0 || !(value.is_empty() || value == DELEGATE) {
            return false;
        }
        let now = self.0.raw(key, value);
        now.is_some_and(|now| !is_text(&now, text) && note.before.as_ref() != Some(&now))
    }

    fn take_back(&self, note: &Note) -> Result<()> {
        let Change { key, value, text } = &note.change;
        if self.0.raw(key, value) == Some(Raw::text(text)) {
            match &note.before {
                Some(before) => self.0.set(key, value, before)?,
                None => self.0.delete_value(key, value)?,
            }
        }
        for key in levels(key).take(note.made) {
            if !self.0.delete_empty(key) {
                break;
            }
        }
        Ok(())
    }

    /// Sorted.
    fn names(&self) -> Vec<String> {
        let notes = self.0.open(NOTES);
        let mut names: Vec<_> = notes.iter().flat_map(|notes| notes.names()).collect();
        names.sort();
        names
    }

    fn write(&self, note: &Note) -> Result<()> {
        let to = format!("{NOTES}\\{}", note.name);
        if let Some(before) = &note.before {
            self.0.set(&to, "Before", before)?;
        }
        // The last one says that the note is complete.
        for (value, text) in [
            ("Key", note.change.key.as_str()),
            ("Value", &note.change.value),
            ("Written", &note.change.text),
            ("CommandKey", &note.command.0),
            ("Command", &note.command.1),
            ("Made", &note.made.to_string()),
        ] {
            self.0.set_text(&to, value, text)?;
        }
        Ok(())
    }

    fn read(&self, name: &str) -> Option<Note> {
        let from = format!("{NOTES}\\{name}");
        let text = |value: &str| self.0.text(&from, value);
        Some(Note {
            name: name.into(),
            change: Change {
                key: text("Key")?,
                value: text("Value")?,
                text: text("Written")?,
            },
            command: (text("CommandKey")?, text("Command")?),
            made: text("Made")?.parse().ok()?,
            before: self.0.raw(&from, "Before"),
        })
    }
}

/// Compares the whole text, however long it is.
fn is_text(raw: &Raw, text: &str) -> bool {
    let units = raw.bytes.as_chunks().0.iter();
    let units: Vec<u16> = units.map(|unit| u16::from_le_bytes(*unit)).collect();
    let end = units.iter().rposition(|&unit| unit != 0);
    let units = &units[..end.map_or(0, |end| end + 1)];
    [REG_SZ, REG_EXPAND_SZ].contains(&raw.kind) && same(&String::from_utf16_lossy(units), text)
}

/// The key and those around it, from the inside, without the classes themselves.
fn levels(key: &str) -> impl Iterator<Item = &str> {
    std::iter::successors(Some(key), |key| Some(key.rsplit_once('\\')?.0))
        .take_while(|key| key.len() > CLASSES.len())
}
