//! Finished transcripts, kept in the folder for the data of the application.
//!
//! The name of each file tells which recording it belongs to and in which state, so there is no
//! list that could be wrong, and a recording that was changed simply has none.

use crate::lock;
use crate::plans::identity::{Identity, nanoseconds};
use crate::transcribe::Begun;
use gf_access::Closed;
use gf_contracts::ai::{ModelPlace, Transcript};
use gf_contracts::path::path_from_text;
use gf_contracts::path::path_text;
use gf_contracts::{ErrorCode, ErrorInfo};
use gf_runtime::Result;
use serde::{Deserialize, Serialize};
use std::fs::{self, File};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};

/// Enough for a few hundred hours of speech. The oldest ones go first.
const MOST: u64 = 20 << 20;
/// No transcript gets this long. Whatever does was not written here.
const LONGEST: u64 = 8 << 20;
/// Name of the file with the folders that were closed when the others were looked through.
const SEEN: &str = "excluded";

pub struct Transcripts {
    folder: PathBuf,
    /// Held while files are written or removed.
    files: Mutex<()>,
    closed: Mutex<Excluded>,
    /// The attempt that failed last. Only in memory: what is not complete is not stored.
    begun: Mutex<Option<(Recording, ModelPlace, Begun)>>,
}

#[derive(Default)]
struct Excluded {
    /// `None` until somebody told.
    folders: Option<Vec<String>>,
    /// They changed, so transcripts of files in them may still be there.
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
#[derive(PartialEq, Serialize, Deserialize)]
struct Head {
    path: String,
    real: String,
}

impl Head {
    fn of(recording: &Recording) -> Self {
        Self {
            path: path_text(&recording.path),
            real: path_text(&recording.real),
        }
    }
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
            begun: Mutex::default(),
        }
    }

    /// `None` when there is none, or when it is damaged.
    pub fn get(&self, recording: &Recording) -> Option<Transcript> {
        if lock(&self.closed).left {
            self.sweep();
        }
        let mut text = vec![];
        let file = File::open(self.folder.join(recording.name())).ok()?;
        file.take(LONGEST).read_to_end(&mut text).ok()?;
        let end = text.iter().position(|byte| *byte == b'\n')?;
        let (head, body) = (&text[..end], &text[end + 1..]);
        let transcript = serde_json::from_slice(body).ok()?;
        // It was renamed or moved. Otherwise closing any folder would remove this, see
        // `is_outside`. Here it is only an attempt.
        let known = serde_json::from_slice(head).ok();
        if known != Some(Head::of(recording)) {
            drop(self.write(recording, body));
        }
        Some(transcript)
    }

    /// Of the last attempt, when it was for this recording and at the same place.
    pub fn begun(&self, recording: &Recording, place: ModelPlace) -> Option<Begun> {
        let mut begun = lock(&self.begun);
        let same =
            |(of, at, _): &mut (Recording, ModelPlace, Begun)| of == recording && *at == place;
        begun.take_if(same).map(|(.., begun)| begun)
    }

    pub fn remember(&self, recording: Recording, place: ModelPlace, begun: Begun) {
        *lock(&self.begun) = Some((recording, place, begun));
    }

    /// In place of what was kept for an earlier state of the file.
    pub fn keep(&self, recording: &Recording, transcript: &Transcript) -> Result<()> {
        if lock(&self.closed).left {
            self.sweep();
        }
        let body = serde_json::to_vec(transcript).map_err(|_| ErrorCode::Internal)?;
        let _files = self.write(recording, &body)?;
        self.tidy(&recording.name(), &format!("{}-", recording.item));
        Ok(())
    }

    /// Unless the folder of the recording was closed meanwhile.
    fn write(&self, recording: &Recording, body: &[u8]) -> Result<MutexGuard<'_, ()>> {
        let files = lock(&self.files);
        let folders = lock(&self.closed).folders.clone().unwrap_or_default();
        let closed = Closed::new(folders.iter().map(|folder| path_from_text(folder)));
        if closed.contain(&recording.path) || closed.contain(&recording.real) {
            return Err(ErrorCode::Excluded.into());
        }
        let mut text = serde_json::to_vec(&Head::of(recording)).map_err(|_| ErrorCode::Internal)?;
        text.push(b'\n');
        text.extend(body);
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
            file.write_all(&text)?;
            file.sync_all()?;
            drop(file);
            fs::rename(&part, self.folder.join(&name))
        };
        write().map_err(|error| {
            let _ = fs::remove_file(&part);
            ErrorInfo::from_io(&error)
        })?;
        Ok(files)
    }

    fn all(&self) -> impl Iterator<Item = PathBuf> {
        let entries = fs::read_dir(&self.folder).into_iter().flatten().flatten();
        let paths = entries.map(|entry| entry.path());
        paths.filter(|path| !path.ends_with(SEEN))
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
        let before = closed.folders.replace(folders.into());
        let known = before.is_some();
        if before.is_some_and(|before| before == folders) {
            return;
        }
        closed.left = true;
        *lock(&self.begun) = None;
        if known {
            let this = self.clone();
            let _ = std::thread::Builder::new()
                .name("ai transcripts".into())
                .spawn(move || this.sweep());
        }
    }

    /// Removes the transcripts of files in folders that were closed since the last time.
    fn sweep(&self) {
        let _files = lock(&self.files);
        let folders = {
            let mut closed = lock(&self.closed);
            closed.left = false;
            closed.folders.clone().unwrap_or_default()
        };
        let list = self.folder.join(SEEN);
        let seen = fs::read(&list).ok();
        let seen: Vec<String> = seen
            .and_then(|seen| serde_json::from_slice(&seen).ok())
            .unwrap_or_default();
        if seen == folders {
            return;
        }
        if folders.iter().any(|folder| !seen.contains(folder)) {
            let closed = Closed::new(folders.iter().map(|folder| path_from_text(folder)));
            for file in self.all() {
                if !is_outside(&file, &closed) && fs::remove_file(&file).is_err() && file.exists() {
                    // The next start tries again.
                    return;
                }
            }
        }
        if let Ok(text) = serde_json::to_vec(&folders) {
            let _ = fs::create_dir_all(&self.folder).and_then(|()| fs::write(list, text));
        }
    }
}

/// Whether the recording of a transcript is certainly in no closed folder. One that was moved
/// could be anywhere on its drive.
fn is_outside(file: &Path, closed: &Closed) -> bool {
    let Some(head) = head(file) else {
        return false;
    };
    let [path, real] = [&head.path, &head.real].map(|path| path_from_text(path));
    if closed.contain(&path) || closed.contain(&real) {
        return false;
    }
    let name = file.file_name().unwrap_or_default().to_string_lossy();
    match Identity::of(&real) {
        Ok(now) => name.starts_with(&format!("{}-", now.name(&real))),
        // A drive that is not connected.
        Err(_) => real.ancestors().last().is_some_and(|root| !root.exists()),
    }
}

fn head(file: &Path) -> Option<Head> {
    let mut line = vec![];
    let file = BufReader::new(File::open(file).ok()?);
    file.take(1 << 20).read_until(b'\n', &mut line).ok()?;
    serde_json::from_slice(&line).ok()
}
