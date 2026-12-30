//! What the application asks of the separate process.

use gf_contracts::ErrorCode;
use gf_contracts::shell::ShellVerb;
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
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Opening {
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
