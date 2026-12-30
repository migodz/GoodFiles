//! What the application asks of the separate process.

use gf_contracts::ErrorCode;
use gf_contracts::shell::{MenuCommand, ShellVerb};
use gf_runtime::Result;
use gf_worker::{Call, FilePath};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// The first menu after Windows has started takes seconds, because it loads all extensions.
const LIMIT: Option<Duration> = Some(Duration::from_secs(20));

/// What a menu is for.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Subject {
    folders: Vec<FilePath>,
    /// Name and number of the folder, or a whole path without one, such as that of a drive.
    items: Vec<(Option<usize>, FilePath)>,
    /// The folder that is open. Without items, the menu is about it.
    pub folder: Option<FilePath>,
}

impl Subject {
    pub fn new(paths: &[PathBuf], folder: Option<PathBuf>) -> Result<Self> {
        if paths.is_empty() && folder.is_none() {
            return Err(ErrorCode::InvalidRequest.into());
        }
        let mut subject = Self {
            folder: folder.as_deref().map(FilePath::from),
            ..Self::default()
        };
        let mut numbers = HashMap::new();
        for path in paths {
            let item = match (path.parent(), path.file_name()) {
                (Some(parent), Some(name)) => {
                    let number = *numbers.entry(parent).or_insert_with(|| {
                        subject.folders.push(parent.into());
                        subject.folders.len() - 1
                    });
                    (Some(number), Path::new(name).into())
                }
                _ => (None, path.as_path().into()),
            };
            subject.items.push(item);
        }
        Ok(subject)
    }

    pub fn paths(&self) -> Result<Vec<PathBuf>> {
        let path = |(folder, name): &(Option<usize>, FilePath)| match folder {
            Some(number) => {
                let folder = self.folders.get(*number).ok_or(ErrorCode::InvalidRequest)?;
                Ok(folder.0.join(&name.0))
            }
            None => Ok(name.0.clone()),
        };
        self.items.iter().map(path).collect()
    }

    /// Where commands work: the open folder, or the one that has all items.
    pub fn place(&self) -> Option<PathBuf> {
        match (&self.folder, self.folders.as_slice()) {
            (Some(folder), _) | (None, [folder]) => Some(folder.0.clone()),
            _ => None,
        }
    }
}

/// The window that a menu belongs to, for the place and the focus of what it opens.
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize)]
pub struct Owner {
    pub window: isize,
    /// Pixels of the screen.
    pub x: i32,
    pub y: i32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Opening {
    /// Tells the menus of the application apart.
    pub number: u32,
    pub subject: Subject,
}

/// Builds a menu, keeps it in place of the one before, and lists what other applications have
/// added.
pub enum ReadMenu {}

impl Call for ReadMenu {
    const NAME: &'static str = "shell.readMenu";
    const LIMIT: Option<Duration> = LIMIT;
    type Params = Opening;
    type Result = Vec<ShellVerb>;
}

/// Builds the complete menu and keeps it in place of the one before.
pub enum OpenMenu {}

impl Call for OpenMenu {
    const NAME: &'static str = "shell.openMenu";
    const LIMIT: Option<Duration> = LIMIT;
    type Params = Opening;
    type Result = ();
}

/// Shows the complete menu until the person has chosen.
pub enum TrackMenu {}

impl Call for TrackMenu {
    const NAME: &'static str = "shell.trackMenu";
    const LIMIT: Option<Duration> = None;
    type Params = Owner;
    type Result = Chosen;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Chosen {
    Nothing,
    /// A command that the application carries out itself.
    Ours(MenuCommand),
    /// For `RunEntry`.
    Entry(u32),
}

/// Runs an entry of the kept menu, until all windows that it opens in the separate process are
/// closed.
pub enum RunEntry {}

impl Call for RunEntry {
    const NAME: &'static str = "shell.runMenuEntry";
    const LIMIT: Option<Duration> = None;
    type Params = Running;
    type Result = Ran;
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct Running {
    pub number: u32,
    pub entry: u32,
    pub owner: Owner,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Ran {
    Done,
    /// This process does not have the menu; nothing has happened.
    Missing,
}
