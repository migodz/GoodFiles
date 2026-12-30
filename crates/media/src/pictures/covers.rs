//! `media.folderCovers`: what lies on top in the picture of a folder.

use super::{kind_of, may_have_picture, may_read, nothing};
use crate::Media;
use gf_contracts::FileKind;
use gf_contracts::media::{CoverFile, FolderCover, FolderCovers};
use gf_runtime::Context;
use std::collections::HashMap;
use std::ffi::OsString;
use std::fs::DirEntry;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{RecvTimeoutError, channel};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant, SystemTime};

/// Files on top of a folder.
const FILES: usize = 3;
/// A look into a folder must not take long; these are enough to find something typical.
const MOST_ENTRIES: usize = 2000;
/// Files that are tried when some of the first cannot be shown.
const MOST_TRIED: usize = 12;
const AT_ONCE: usize = 8;
/// For the folders of one request that are still missing after the last one was read.
const PATIENCE: Duration = Duration::from_millis(1500);
/// For everything together, when the pictures themselves take long.
const MOST_PATIENCE: Duration = Duration::from_secs(10);
/// How long a folder that did not answer is left alone.
const REST: Duration = Duration::from_secs(30);

/// Folders that did not answer, such as those of a server that is turned off.
#[derive(Default)]
pub struct Unresponsive(Mutex<HashMap<PathBuf, Instant>>);

impl Unresponsive {
    fn lock(&self) -> MutexGuard<'_, HashMap<PathBuf, Instant>> {
        let mut folders = self.0.lock().unwrap_or_else(|e| e.into_inner());
        folders.retain(|_, since| since.elapsed() < REST);
        folders
    }
}

enum News {
    /// The folder answered; its files are looked at.
    Read,
    Done(FolderCover),
}

/// Every folder is read on a thread that nobody has to wait for, because nothing can interrupt
/// it.
pub fn of_folders(media: &Arc<Media>, context: &Context, paths: Vec<PathBuf>) -> FolderCovers {
    let mut read = vec![false; paths.len()];
    let mut items = vec![None; paths.len()];
    let paths = Arc::new(paths);
    let next = Arc::new(AtomicUsize::new(0));
    let (tell, news) = channel();
    for _ in 0..paths.len().min(AT_ONCE) {
        let (media, context) = (media.clone(), context.clone());
        let (paths, next, tell) = (paths.clone(), next.clone(), tell.clone());
        let work = move || {
            while let place = next.fetch_add(1, Ordering::Relaxed)
                && let Some(folder) = paths.get(place)
            {
                let resting = media.pictures.unresponsive.lock().contains_key(folder);
                let cover = if resting {
                    FolderCover::default()
                } else {
                    let candidates = candidates(folder);
                    let _ = tell.send((place, News::Read));
                    of_files(&media, &context, folder, candidates)
                };
                if tell.send((place, News::Done(cover))).is_err() {
                    return;
                }
            }
        };
        let _ = std::thread::Builder::new()
            .name("covers".into())
            .spawn(work);
    }
    drop(tell);
    let start = Instant::now();
    loop {
        match news.recv_timeout(PATIENCE) {
            Ok((place, News::Read)) => read[place] = true,
            Ok((place, News::Done(cover))) => {
                read[place] = true;
                items[place] = Some(cover);
            }
            Err(RecvTimeoutError::Disconnected) => break,
            Err(RecvTimeoutError::Timeout) => {
                let mut places = read.iter().zip(&items);
                let busy = places.any(|(&read, item)| read && item.is_none());
                if !busy || start.elapsed() > MOST_PATIENCE {
                    break;
                }
            }
        }
    }
    // Those that nobody began with waited for the others and are not to blame.
    let begun = next.load(Ordering::Relaxed);
    let mut unresponsive = media.pictures.unresponsive.lock();
    for (folder, read) in paths.iter().zip(read).take(begun) {
        if !read {
            unresponsive.insert(folder.clone(), Instant::now());
        }
    }
    FolderCovers {
        items: items.into_iter().map(Option::unwrap_or_default).collect(),
    }
}

struct Candidate {
    name: OsString,
    kind: FileKind,
    modified: SystemTime,
}

/// Pictures first, then documents, then others.
fn rank(kind: FileKind) -> u8 {
    match kind {
        FileKind::Image => 0,
        FileKind::Document | FileKind::Spreadsheet | FileKind::Presentation | FileKind::Pdf => 1,
        _ => 2,
    }
}

/// A document can be shown as a page with its type, also when it contains no picture.
fn shown_without_picture(kind: FileKind) -> bool {
    rank(kind) == 1
}

fn of_files(
    media: &Media,
    context: &Context,
    folder: &Path,
    mut candidates: Vec<Candidate>,
) -> FolderCover {
    candidates.sort_by_key(|file| (rank(file.kind), std::cmp::Reverse(file.modified)));
    candidates.truncate(MOST_TRIED);
    let mut files = Vec::new();
    for some in candidates.chunks(FILES) {
        let paths: Vec<_> = some.iter().map(|file| folder.join(&file.name)).collect();
        let visuals = media.pictures.visuals(context, &paths);
        for (file, visual) in some.iter().zip(visuals) {
            if files.len() < FILES && (visual.url.is_some() || shown_without_picture(file.kind)) {
                files.push(CoverFile {
                    name: file.name.to_string_lossy().into_owned(),
                    kind: file.kind,
                    visual: if visual.url.is_some() {
                        visual
                    } else {
                        nothing()
                    },
                });
            }
        }
        if files.len() == FILES {
            break;
        }
    }
    FolderCover { files }
}

fn candidates(folder: &Path) -> Vec<Candidate> {
    if folder.as_os_str().is_empty() || !may_read(folder) {
        return vec![];
    }
    let Ok(entries) = std::fs::read_dir(folder) else {
        return vec![];
    };
    let entries = entries.take(MOST_ENTRIES).filter_map(Result::ok);
    entries.filter_map(|entry| candidate(&entry)).collect()
}

fn candidate(entry: &DirEntry) -> Option<Candidate> {
    let name = entry.file_name();
    let kind = kind_of(Path::new(&name));
    if !may_have_picture(kind) {
        return None;
    }
    // On Windows this is part of the list and asks for nothing more.
    let metadata = entry.metadata().ok()?;
    if !metadata.is_file() || is_hidden(&metadata, &name) {
        return None;
    }
    Some(Candidate {
        modified: metadata.modified().unwrap_or(SystemTime::UNIX_EPOCH),
        name,
        kind,
    })
}

/// Also files of the system.
#[cfg(windows)]
fn is_hidden(metadata: &std::fs::Metadata, _: &std::ffi::OsStr) -> bool {
    use std::os::windows::fs::MetadataExt;
    use windows::Win32::Storage::FileSystem::{FILE_ATTRIBUTE_HIDDEN, FILE_ATTRIBUTE_SYSTEM};
    metadata.file_attributes() & (FILE_ATTRIBUTE_HIDDEN.0 | FILE_ATTRIBUTE_SYSTEM.0) != 0
}

#[cfg(not(windows))]
fn is_hidden(_: &std::fs::Metadata, name: &std::ffi::OsStr) -> bool {
    name.as_encoded_bytes().starts_with(b".")
}
