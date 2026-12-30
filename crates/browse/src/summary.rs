//! What a folder contains, for its tile.

use crate::item;
use crate::reach::{self, Queue};
use crate::resolve::{on_disk, resolve, unquoted};
use gf_contracts::browse::FolderSummary;
use gf_contracts::{ErrorCode, ErrorInfo, FileKind, path_text};
use gf_runtime::{Context, Result};
use std::ffi::OsString;
use std::path::Path;
use std::sync::mpsc::channel;
use std::time::{Duration, Instant};

const SAMPLES: usize = 3;

/// A tile is not worth more time. No number is better than a wrong one.
const PATIENCE: Duration = Duration::from_secs(2);

/// Longer than the reading, which knows best why it ends.
const SPARE: Duration = Duration::from_millis(200);

#[derive(Default)]
pub struct Summaries {
    queue: Queue,
}

impl Summaries {
    pub fn get(&self, context: &Context, path: &str) -> Result<FolderSummary> {
        self.within(context, path, PATIENCE, read)
    }

    /// `read` runs on a thread of its own and is left alone when it takes too long.
    fn within(
        &self,
        context: &Context,
        path: &str,
        patience: Duration,
        read: impl FnOnce(&Path, &dyn Fn(u32) -> Result<()>) -> Result<FolderSummary> + Send + 'static,
    ) -> Result<FolderSummary> {
        let deadline = Instant::now() + patience;
        let place = reach::place(unquoted(path));
        let (send, answer) = channel();
        let queue = self.queue.clone();
        let (window, text) = (context.clone(), path.to_owned());
        reach::start("summary", move || {
            let Some(_turn) = queue.turn(&place, deadline) else {
                return;
            };
            let go_on = |entries: u32| {
                if !entries.is_multiple_of(256) {
                    Ok(())
                } else if window.window_closed() {
                    Err(ErrorCode::Cancelled.into())
                } else if Instant::now() > deadline {
                    Err(ErrorInfo::new(ErrorCode::TooLarge).at(&*text))
                } else {
                    Ok(())
                }
            };
            // Here, because it can look for the folder as well.
            let _ = send.send(resolve(&text).and_then(|folder| read(&folder, &go_on)));
        });
        reach::answer(context, &answer, deadline + SPARE)?
            .unwrap_or_else(|| Err(ErrorInfo::new(ErrorCode::Offline).at(path)))
    }
}

/// `go_on` is asked before every entry, with the number of those before it.
fn read(folder: &Path, go_on: &dyn Fn(u32) -> Result<()>) -> Result<FolderSummary> {
    let failed = |error: &std::io::Error| ErrorInfo::from_io(error).at(path_text(folder));
    let mut items = 0;
    // The best ones so far, the best first.
    let mut samples: Vec<(u8, OsString)> = vec![];
    let entries = std::fs::read_dir(on_disk(folder)).map_err(|e| {
        let mut error = failed(&e);
        // File systems report this in different ways.
        if on_disk(folder).is_file() {
            error.code = ErrorCode::NotAFolder;
        }
        error
    })?;
    for (entry, before) in entries.zip(0..) {
        go_on(before)?;
        let entry = entry.map_err(|e| failed(&e))?;
        let Some(facts) = item::facts(&entry).filter(|facts| !facts.hidden) else {
            continue;
        };
        items += 1;
        let name = entry.file_name();
        let Some(rank) = rank(Path::new(&name)).filter(|_| !facts.folder) else {
            continue;
        };
        let sample = (rank, name);
        let at = samples.partition_point(|better| *better < sample);
        if at < SAMPLES {
            samples.insert(at, sample);
            samples.truncate(SAMPLES);
        }
    }
    Ok(FolderSummary {
        path: path_text(folder),
        items,
        samples: samples
            .into_iter()
            .map(|(_, name)| path_text(folder.join(name)))
            .collect(),
    })
}

/// How well a thumbnail of the file represents its folder; the least is the best.
fn rank(name: &Path) -> Option<u8> {
    let extension = name.extension()?.to_str()?;
    match FileKind::of_extension(extension) {
        FileKind::Image => Some(0),
        FileKind::Video => Some(1),
        FileKind::Design | FileKind::Pdf => Some(2),
        FileKind::Presentation | FileKind::Document | FileKind::Spreadsheet => Some(3),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::Frames;
    use gf_runtime::WindowId;
    use std::sync::Arc;

    fn folder(name: &str, files: &[&str]) -> std::path::PathBuf {
        let folder = std::env::temp_dir().join(format!("gf-summary-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        for file in files {
            std::fs::write(folder.join(file), "").unwrap();
        }
        folder
    }

    #[test]
    fn pictures_represent_a_folder_first() {
        let files = ["a.pdf", "b.mp4", "d.JPG", "c.png", "e.txt", "f", "a.docx"];
        let folder = folder("samples", &files);
        std::fs::create_dir_all(folder.join("folder.png")).unwrap();
        let found = read(&folder, &|_| Ok(())).unwrap();
        assert_eq!(found.items, 8);
        let names = ["c.png", "d.JPG", "b.mp4"];
        assert_eq!(
            found.samples,
            names.map(|name| path_text(folder.join(name)))
        );
        std::fs::remove_dir_all(folder).unwrap();
    }

    /// Hidden entries take as long as others.
    #[test]
    fn a_reading_is_asked_about_before_every_entry() {
        let folder = folder("slow", &["a", ".b", ".c"]);
        let code = |go_on: &dyn Fn(u32) -> Result<()>| read(&folder, go_on).unwrap_err().code;
        let slow = |entries: u32| match entries {
            2 => Err(ErrorCode::TooLarge.into()),
            _ => Ok(()),
        };
        assert_eq!(code(&slow), ErrorCode::TooLarge);
        std::fs::write(folder.join("file"), "").unwrap();
        let file = read(&folder.join("file"), &|_| Ok(())).unwrap_err();
        assert_eq!(file.code, ErrorCode::NotAFolder);
        std::fs::remove_dir_all(&folder).unwrap();
        assert_eq!(code(&|_| Ok(())), ErrorCode::NotFound);
    }

    #[test]
    fn a_window_that_closes_ends_the_reading() {
        let runtime = gf_runtime::Builder::new().build(Arc::new(Frames::default()));
        let window = runtime.context().for_window(WindowId(3));
        let path = std::env::temp_dir().to_str().unwrap().to_owned();
        let (send, ended) = channel();
        std::thread::scope(|scope| {
            scope.spawn(|| {
                let long = move |_: &Path, go_on: &dyn Fn(u32) -> Result<()>| {
                    let error = loop {
                        if let Err(error) = go_on(0) {
                            break error;
                        }
                        std::thread::sleep(Duration::from_millis(1));
                    };
                    let _ = send.send(error.code);
                    Err(error)
                };
                let patience = Duration::from_secs(60);
                let _ = Summaries::default().within(&window, &path, patience, long);
            });
            std::thread::sleep(Duration::from_millis(50));
            runtime.window_closed(WindowId(3));
        });
        let code = ended.recv_timeout(Duration::from_secs(10)).unwrap();
        assert_eq!(code, ErrorCode::Cancelled);
    }

    #[test]
    fn a_summary_takes_only_so_long() {
        let runtime = gf_runtime::Builder::new().build(Arc::new(Frames::default()));
        let (context, summaries) = (runtime.context(), Summaries::default());
        let path = std::env::temp_dir().to_str().unwrap().to_owned();
        let code =
            |context: &Context, patience: u64, read: fn(&_, &dyn Fn(u32) -> Result<()>) -> _| {
                let start = Instant::now();
                let patience = Duration::from_millis(patience);
                let result = summaries.within(context, &path, patience, read);
                assert!(start.elapsed() < Duration::from_secs(5));
                result.unwrap_err().code
            };
        // Many entries, one after the other.
        let long = |_: &Path, go_on: &dyn Fn(u32) -> Result<()>| {
            for _ in 0..1000 {
                go_on(256)?;
                std::thread::sleep(Duration::from_millis(10));
            }
            Err(ErrorCode::Internal.into())
        };
        // Not even the first one.
        let stuck = |_: &Path, _: &dyn Fn(u32) -> Result<()>| {
            std::thread::sleep(Duration::from_secs(10));
            Err(ErrorCode::Internal.into())
        };
        assert_eq!(code(context, 50, long), ErrorCode::TooLarge);
        assert_eq!(code(context, 50, stuck), ErrorCode::Offline);

        // Nobody waits any longer when the window closes.
        let window = context.for_window(WindowId(3));
        std::thread::scope(|scope| {
            for read in [long, stuck] {
                let (code, window) = (&code, &window);
                scope.spawn(move || assert_eq!(code(window, 60_000, read), ErrorCode::Cancelled));
            }
            std::thread::sleep(Duration::from_millis(100));
            runtime.window_closed(WindowId(3));
        });
    }

    #[test]
    fn hidden_items_are_not_counted() {
        let folder = folder("hidden", &["a.txt", ".b.png"]);
        #[cfg(windows)]
        crate::win::files::set_attributes(
            &folder.join(".b.png"),
            windows::Win32::Storage::FileSystem::FILE_ATTRIBUTE_HIDDEN,
        )
        .unwrap();
        let found = read(&folder, &|_| Ok(())).unwrap();
        assert_eq!((found.items, found.samples.len()), (1, 0));
        std::fs::remove_dir_all(folder).unwrap();
    }
}
