//! Finished transcripts, kept in the folder for the data of the application.
//!
//! The name of each file tells which recording it belongs to and in which state, so there is no
//! list that could be wrong, and a recording that was changed simply has none.

use crate::lock;
use crate::plans::identity::{Identity, nanoseconds};
use gf_access::Closed;
use gf_contracts::ai::Transcript;
use gf_contracts::path::path_from_text;
use gf_contracts::path::path_text;
use gf_contracts::{ErrorCode, ErrorInfo};
use gf_runtime::Result;
use serde::{Deserialize, Serialize};
use std::fs::{self, File};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

/// Enough for a few hundred hours of speech. The oldest ones go first.
const MOST: u64 = 20 << 20;
/// No transcript gets this long. Whatever does was not written here.
const LONGEST: u64 = 8 << 20;

pub struct Transcripts {
    folder: PathBuf,
    /// Held while files are written or removed.
    files: Mutex<()>,
    closed: Mutex<Excluded>,
}

#[derive(Default)]
struct Excluded {
    /// `None` until somebody told.
    folders: Option<Vec<String>>,
    /// Transcripts of files in these folders may still be there.
    left: bool,
}

/// A recording as it is now.
#[derive(Debug, Clone)]
pub struct Recording {
    pub path: PathBuf,
    /// Without links.
    real: PathBuf,
    item: String,
    state: String,
}

impl PartialEq for Recording {
    /// Whether the contents are the same.
    fn eq(&self, other: &Self) -> bool {
        (&self.item, &self.state) == (&other.item, &other.state)
    }
}

/// The first line of a file; the transcript is the second one.
#[derive(Serialize, Deserialize)]
struct Head {
    path: String,
    real: String,
}

impl Recording {
    /// Fails with `excluded` in a closed folder.
    pub fn at(path: &Path, closed: &Closed) -> Result<Self> {
        let real = closed.check(path)?;
        let info = fs::metadata(&real).map_err(|error| ErrorInfo::from_io(&error))?;
        let modified = nanoseconds(info.modified().ok());
        Ok(Self {
            path: path.into(),
            item: Identity::of(&real)?.name(&real),
            state: format!("{:x}-{modified:x}", info.len()),
            real,
        })
    }

    fn name(&self) -> String {
        format!("{}-{}.json", self.item, self.state)
    }
}

impl Transcripts {
    pub fn new(folder: PathBuf) -> Self {
        Self {
            folder,
            files: Mutex::default(),
            closed: Mutex::default(),
        }
    }

    /// `None` when there is none, or when it is damaged.
    pub fn get(&self, recording: &Recording) -> Option<Transcript> {
        if lock(&self.closed).left {
            self.sweep();
        }
        let file = File::open(self.folder.join(recording.name())).ok()?;
        let mut lines = BufReader::new(file.take(LONGEST));
        lines.skip_until(b'\n').ok()?;
        serde_json::from_reader(lines).ok()
    }

    /// In place of what was kept for an earlier state of the file.
    pub fn keep(&self, recording: &Recording, transcript: &Transcript) -> Result<()> {
        let _files = lock(&self.files);
        let folders = lock(&self.closed).folders.clone().unwrap_or_default();
        let closed = Closed::new(folders.iter().map(|folder| path_from_text(folder)));
        if closed.contain(&recording.path) || closed.contain(&recording.real) {
            return Err(ErrorCode::Excluded.into());
        }
        let head = Head {
            path: path_text(&recording.path),
            real: path_text(&recording.real),
        };
        let head = serde_json::to_string(&head).map_err(|_| ErrorCode::Internal)?;
        let body = serde_json::to_string(transcript).map_err(|_| ErrorCode::Internal)?;
        let text = format!("{head}\n{body}");
        if text.len() as u64 >= LONGEST {
            return Err(ErrorCode::TooLarge.into());
        }
        let name = recording.name();
        // Another process can keep the same one at the same time.
        let part = format!("{name}.{}.part", std::process::id());
        let part = self.folder.join(part);
        let write = || {
            fs::create_dir_all(&self.folder)?;
            let mut file = File::create(&part)?;
            file.write_all(text.as_bytes())?;
            file.sync_all()?;
            drop(file);
            fs::rename(&part, self.folder.join(&name))
        };
        write().map_err(|error| {
            let _ = fs::remove_file(&part);
            ErrorInfo::from_io(&error)
        })?;
        self.tidy(&name, &format!("{}-", recording.item));
        Ok(())
    }

    fn all(&self) -> impl Iterator<Item = PathBuf> {
        let entries = fs::read_dir(&self.folder).into_iter().flatten().flatten();
        entries.map(|entry| entry.path())
    }

    /// Removes other states of the item `item`, and the oldest files when there are too many.
    fn tidy(&self, new: &str, item: &str) {
        let mut others = vec![];
        let mut size = 0;
        for file in self.all() {
            let name = file.file_name().unwrap_or_default().to_string_lossy();
            let info = fs::metadata(&file);
            let length = info.as_ref().map_or(0, fs::Metadata::len);
            if name == new {
                size += length;
            } else if name.starts_with(item) {
                let _ = fs::remove_file(&file);
            } else {
                size += length;
                others.push((info.and_then(|info| info.modified()).ok(), length, file));
            }
        }
        others.sort();
        for (_, length, file) in others {
            if size <= MOST {
                break;
            }
            let _ = fs::remove_file(file);
            size -= length;
        }
    }

    /// The user changed the folders that are closed, or the application has just learned them.
    /// Then nothing is read yet: the first one who asks for a transcript does the rest.
    pub fn close(self: &Arc<Self>, folders: &[String]) {
        let mut closed = lock(&self.closed);
        let new = match &closed.folders {
            None => !folders.is_empty(),
            Some(before) => folders.iter().any(|folder| !before.contains(folder)),
        };
        let known = closed.folders.replace(folders.into()).is_some();
        closed.left |= new;
        if new && known {
            let this = self.clone();
            let _ = std::thread::Builder::new()
                .name("ai transcripts".into())
                .spawn(move || this.sweep());
        }
    }

    /// Removes the transcripts of files in closed folders.
    fn sweep(&self) {
        let _files = lock(&self.files);
        let folders = {
            let mut closed = lock(&self.closed);
            closed.left = false;
            closed.folders.clone().unwrap_or_default()
        };
        let closed = Closed::new(folders.iter().map(|folder| path_from_text(folder)));
        for file in self.all() {
            let inside = head(&file).is_none_or(|head| {
                let mut paths = [&head.path, &head.real].into_iter();
                paths.any(|path| closed.contain(&path_from_text(path)))
            });
            if inside {
                let _ = fs::remove_file(file);
            }
        }
    }
}

fn head(file: &Path) -> Option<Head> {
    let mut line = vec![];
    let file = BufReader::new(File::open(file).ok()?);
    file.take(1 << 20).read_until(b'\n', &mut line).ok()?;
    serde_json::from_slice(&line).ok()
}
