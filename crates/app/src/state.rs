//! Which windows are open, where they are and what they show. Kept for the next start.

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::Duration;

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Saved {
    pub windows: Vec<SavedWindow>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct SavedWindow {
    pub placement: Option<Placement>,
    /// Belongs to the interface.
    pub session: Option<Value>,
}

/// In the coordinates of `WINDOWPLACEMENT`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Placement {
    pub left: i32,
    pub top: i32,
    pub width: i32,
    pub height: i32,
    /// Resolution in which the size was measured.
    pub dpi: u32,
    pub maximized: bool,
}

impl Placement {
    /// The size it needs to look the same at another resolution.
    pub fn at(self, dpi: u32) -> Self {
        if self.dpi == 0 || dpi == 0 {
            return self;
        }
        let scale = |size: i32| {
            i32::try_from(i64::from(size) * i64::from(dpi) / i64::from(self.dpi)).unwrap_or(size)
        };
        Self {
            width: scale(self.width),
            height: scale(self.height),
            dpi,
            ..self
        }
    }
}

/// What the file of the last run says.
#[derive(Debug, Default)]
pub struct Loaded {
    pub saved: Saved,
    content: Content,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum Content {
    /// There is no file, as on the first start.
    #[default]
    Missing,
    Whole,
    /// It has more than what could be read.
    Unread,
}

/// Another program, such as a virus scanner, holds a file only for a moment.
const READ_ATTEMPTS: u32 = 6;
const READ_PAUSE: Duration = Duration::from_millis(50);

/// Reads the file of the last run, as far as that is possible.
pub fn load(file: &Path) -> Loaded {
    let mut attempts = READ_ATTEMPTS;
    let bytes = loop {
        match std::fs::read(file) {
            Ok(bytes) => break bytes,
            Err(error) if error.kind() == ErrorKind::NotFound => return Loaded::default(),
            Err(_) if attempts > 1 => {
                attempts -= 1;
                std::thread::sleep(READ_PAUSE);
            }
            Err(_) => {
                return Loaded {
                    content: Content::Unread,
                    ..Loaded::default()
                };
            }
        }
    };
    let mut content = Content::Whole;
    let mut file: Value = serde_json::from_slice(&bytes).unwrap_or_default();
    let mut windows = Vec::new();
    match file.get_mut("windows").map(Value::take) {
        Some(Value::Array(all)) => {
            for mut window in all {
                if window.is_object() {
                    windows.push(SavedWindow {
                        placement: field(&mut window, "placement", &mut content),
                        session: field(&mut window, "session", &mut content),
                    });
                } else {
                    content = Content::Unread;
                }
            }
        }
        _ => content = Content::Unread,
    }
    Loaded {
        saved: Saved { windows },
        content,
    }
}

/// Takes one part of a window, so that one that is damaged does not take the others with it.
fn field<T: DeserializeOwned + Default>(
    window: &mut Value,
    name: &str,
    content: &mut Content,
) -> T {
    let Some(value) = window.get_mut(name).map(Value::take) else {
        return T::default();
    };
    serde_json::from_value(value).unwrap_or_else(|_| {
        *content = Content::Unread;
        T::default()
    })
}

/// Writes on a thread of its own, so that the window thread never waits for the disk.
#[derive(Clone)]
pub struct Store {
    shared: Arc<Shared>,
}

struct Shared {
    state: Mutex<State>,
    changed: Condvar,
}

#[derive(Default)]
struct State {
    next: Option<Saved>,
    writing: bool,
    /// What the file contains.
    written: Option<Saved>,
    /// Somebody waits for the end, so attempts follow each other quickly.
    finishing: bool,
}

/// Time until a write that failed is tried again. Doubles each time, so that a disk that cannot
/// be written costs nothing.
const FIRST_RETRY: Duration = Duration::from_millis(100);
const LAST_RETRY: Duration = Duration::from_secs(60);
const FINISHING_RETRY: Duration = Duration::from_millis(30);

impl Shared {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }
}

impl Store {
    /// `loaded` is what the file contained before.
    pub fn new(file: PathBuf, loaded: &Loaded) -> Self {
        let written = (loaded.content == Content::Whole).then(|| loaded.saved.clone());
        let this = Self {
            shared: Arc::new(Shared {
                state: Mutex::new(State {
                    written,
                    ..State::default()
                }),
                changed: Condvar::new(),
            }),
        };
        let kept = this.shared.clone();
        let mut unread = loaded.content == Content::Unread;
        std::thread::spawn(move || {
            let mut retry = FIRST_RETRY;
            loop {
                let mut state = kept.state();
                let next = loop {
                    if let Some(next) = state.next.take() {
                        break next;
                    }
                    state = kept.changed.wait(state).unwrap_or_else(|e| e.into_inner());
                };
                if state.written.as_ref() == Some(&next) {
                    kept.changed.notify_all();
                    continue;
                }
                state.writing = true;
                drop(state);
                let done = keep_unread(&file, &mut unread).and_then(|()| write(&file, &next));
                let mut state = kept.state();
                state.writing = false;
                if done.is_ok() {
                    state.written = Some(next);
                    retry = FIRST_RETRY;
                    kept.changed.notify_all();
                    continue;
                }
                // Nobody can be told usefully. It is tried again unless it is out of date.
                state.next.get_or_insert(next);
                let pause = if state.finishing {
                    FINISHING_RETRY
                } else {
                    retry
                };
                retry = (retry * 2).min(LAST_RETRY);
                drop(kept.changed.wait_timeout(state, pause));
            }
        });
        this
    }

    /// Replaces what waits to be written.
    pub fn save(&self, saved: Saved) {
        self.shared.state().next = Some(saved);
        self.shared.changed.notify_all();
    }

    /// Waits until everything is written, for the end of the process.
    pub fn finish(&self, limit: Duration) {
        let mut state = self.shared.state();
        state.finishing = true;
        self.shared.changed.notify_all();
        let state = self
            .shared
            .changed
            .wait_timeout_while(state, limit, |state| state.writing || state.next.is_some());
        // Windows can call the end of the session off.
        state.unwrap_or_else(|e| e.into_inner()).0.finishing = false;
    }
}

/// Before the first write, puts a file aside that has more than what could be read.
fn keep_unread(file: &Path, unread: &mut bool) -> std::io::Result<()> {
    if *unread {
        match std::fs::rename(file, file.with_extension("damaged.json")) {
            Err(error) if error.kind() != ErrorKind::NotFound => return Err(error),
            _ => *unread = false,
        }
    }
    Ok(())
}

/// Complete or not at all, also when the power fails.
fn write(file: &Path, saved: &Saved) -> std::io::Result<()> {
    use std::io::Write;
    if let Some(folder) = file.parent() {
        std::fs::create_dir_all(folder)?;
    }
    let part = file.with_extension("part");
    let mut target = std::fs::File::create(&part)?;
    target.write_all(&serde_json::to_vec(saved)?)?;
    target.sync_all()?;
    drop(target);
    std::fs::rename(part, file)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn placement() -> Placement {
        Placement {
            left: -1200,
            top: 40,
            width: 1000,
            height: 700,
            dpi: 96,
            maximized: true,
        }
    }

    /// One window at this distance from the left.
    fn saved(left: i32) -> Saved {
        Saved {
            windows: vec![SavedWindow {
                placement: Some(Placement {
                    left,
                    ..placement()
                }),
                session: Some(serde_json::json!({ "tabs": [left] })),
            }],
        }
    }

    const LIMIT: Duration = Duration::from_secs(5);

    fn folder(name: &str) -> PathBuf {
        let id = std::process::id();
        let folder = std::env::temp_dir().join(format!("goodfiles-state-{id}-{name}"));
        // A failed run with the same number may have left it.
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        folder
    }

    #[test]
    fn the_last_state_of_a_burst_is_there_after_a_restart() {
        let folder = folder("burst");
        let file = folder.join("missing").join("windows.json");
        let store = Store::new(file.clone(), &Loaded::default());
        for i in 0..200 {
            store.save(saved(i));
        }
        store.finish(Duration::from_secs(5));
        assert_eq!(load(&file).saved, saved(199));
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn what_can_be_read_of_a_damaged_file_is_used_and_the_file_is_kept() {
        let folder = folder("damaged");
        let file = folder.join("windows.json");
        let kept = folder.join("windows.damaged.json");
        assert_eq!(load(&file).content, Content::Missing);

        let good = serde_json::to_string(&saved(7).windows[0]).unwrap();
        for (content, windows) in [
            ("{ \"windows\": [".to_owned(), vec![]),
            (
                format!("{{\"windows\":[7,{good},{{\"placement\":7}}]}}"),
                vec![saved(7).windows[0].clone(), SavedWindow::default()],
            ),
        ] {
            std::fs::write(&file, &content).unwrap();
            let loaded = load(&file);
            assert_eq!(loaded.saved.windows, windows);

            let store = Store::new(file.clone(), &loaded);
            store.save(saved(1));
            store.finish(LIMIT);
            assert_eq!(std::fs::read_to_string(&kept).unwrap(), content);
            assert_eq!(load(&file).saved, saved(1));
        }
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_file_that_cannot_be_read_is_not_lost() {
        let folder = folder("unread");
        let file = folder.join("windows.json");
        // Reading this fails in another way than for a file that is not there.
        std::fs::create_dir(&file).unwrap();
        let loaded = load(&file);
        assert_eq!(loaded.content, Content::Unread);
        let store = Store::new(file.clone(), &loaded);
        store.save(saved(1));
        store.finish(LIMIT);
        assert!(folder.join("windows.damaged.json").is_dir());
        assert_eq!(load(&file).saved, saved(1));
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_file_that_is_in_use_for_a_moment_is_read() {
        use std::os::windows::fs::OpenOptionsExt;
        let folder = folder("in-use");
        let file = folder.join("windows.json");
        std::fs::write(&file, serde_json::to_vec(&saved(3)).unwrap()).unwrap();
        let other = std::fs::OpenOptions::new()
            .read(true)
            .share_mode(0)
            .open(&file)
            .unwrap();
        assert!(std::fs::read(&file).is_err());
        let reader = std::thread::spawn({
            let file = file.clone();
            move || load(&file)
        });
        std::thread::sleep(Duration::from_millis(60));
        drop(other);
        assert_eq!(reader.join().unwrap().saved, saved(3));
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_write_that_fails_leaves_the_file_and_is_tried_again() {
        let folder = folder("retry");
        let file = folder.join("windows.json");
        let store = Store::new(file.clone(), &load(&file));
        store.save(saved(1));
        store.finish(LIMIT);
        // Nothing can be written beside the file.
        let part = folder.join("windows.part");
        std::fs::create_dir(&part).unwrap();
        store.save(saved(2));
        store.finish(Duration::from_millis(100));
        assert_eq!(load(&file).saved, saved(1));
        std::fs::remove_dir(&part).unwrap();
        store.finish(LIMIT);
        assert_eq!(load(&file).saved, saved(2));
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_size_follows_the_scaling_of_the_monitor() {
        let scaled = placement().at(144);
        assert_eq!((scaled.width, scaled.height), (1500, 1050));
        assert_eq!((scaled.left, scaled.dpi), (-1200, 144));
        assert_eq!(scaled.at(96), placement());
        // Values of a file that somebody changed.
        assert_eq!(placement().at(0), placement());
        let broken = Placement {
            dpi: 0,
            ..placement()
        };
        assert_eq!(broken.at(96), broken);
    }

    #[test]
    fn what_has_not_changed_is_not_written_again() {
        let folder = folder("same");
        let file = folder.join("windows.json");
        let store = Store::new(file.clone(), &Loaded::default());
        store.save(saved(1));
        store.finish(LIMIT);
        let loaded = load(&file);
        std::fs::remove_file(&file).unwrap();
        store.save(saved(1));
        store.finish(LIMIT);
        assert!(!file.exists());

        // Nor after the next start.
        let store = Store::new(file.clone(), &loaded);
        store.save(saved(1));
        store.finish(LIMIT);
        assert!(!file.exists());
        store.save(saved(2));
        store.finish(LIMIT);
        assert_eq!(load(&file).saved, saved(2));
        std::fs::remove_dir_all(folder).unwrap();
    }
}
