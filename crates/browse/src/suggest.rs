//! Completes a path while it is typed.

use crate::item;
use crate::reach::{place, start as start_thread};
use crate::resolve::{after, on_disk, resolve, unquoted};
use gf_contracts::browse::PathSuggestions;
use gf_contracts::path_text;
use std::path::{MAIN_SEPARATOR, Path};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

const LIMIT: usize = 20;

/// How long a folder may take. One that is slower goes on being read, and the next key finds
/// its names.
const PATIENCE: Duration = Duration::from_millis(400);

/// While someone types, one folder is asked for again and again. Its names are kept this long.
const FRESH: Duration = Duration::from_secs(5);

/// What stands for the variables of the environment where otherwise the text of a folder is.
const VARIABLES: &str = "%";

/// Folders read at the same time on one drive or share. Further ones have to wait until one of
/// them answers.
const READERS: usize = 4;

#[derive(Default)]
pub struct Suggestions {
    shared: Arc<Shared>,
}

#[derive(Default)]
struct Shared {
    state: Mutex<State>,
    finished: Condvar,
}

#[derive(Default)]
struct State {
    /// The folder that was read last, as it was written.
    latest: Option<(String, Instant, Arc<Vec<Child>>)>,
    reading: Vec<String>,
}

#[derive(Debug, PartialEq)]
struct Child {
    /// As it stands in a path.
    name: String,
    lower: String,
    hidden: bool,
}

impl Child {
    fn new(name: String, hidden: bool) -> Self {
        Self {
            lower: name.to_lowercase(),
            name,
            hidden,
        }
    }
}

impl Suggestions {
    /// Folders that continue the text, which keeps its own spelling, such as `~` or `%TEMP%`.
    pub fn get(&self, text: &str) -> PathSuggestions {
        self.shared.get(text, read)
    }
}

impl Shared {
    fn get(
        self: &Arc<Self>,
        text: &str,
        read: impl FnOnce(&str) -> Vec<Child> + Send + 'static,
    ) -> PathSuggestions {
        let home = format!("~{MAIN_SEPARATOR}");
        let text = match unquoted(text) {
            "~" => &home,
            text => text,
        };
        let shell = text.len() - after(text, "shell:").unwrap_or(text).len();
        let (start, typed) = match text.rfind(['\\', '/']) {
            Some(end) => text.split_at(end + 1),
            None if shell > 0 => text.split_at(shell),
            None if text.starts_with('%') => ("", text),
            None => {
                return PathSuggestions {
                    paths: drives(text),
                };
            }
        };
        let folder = if start.is_empty() { VARIABLES } else { start };
        let children = self.children(folder, read);
        let paths = matching(&children, typed)
            .map(|name| format!("{start}{name}"))
            .collect();
        PathSuggestions { paths }
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The folders inside, or none when the answer takes too long.
    fn children(
        self: &Arc<Self>,
        folder: &str,
        read: impl FnOnce(&str) -> Vec<Child> + Send + 'static,
    ) -> Arc<Vec<Child>> {
        let start = Instant::now();
        let mut state = self.lock();
        if !state.is_reading(folder) && state.fresh(folder).is_none() {
            let slow = place(folder);
            let busy = state.reading.iter().filter(|other| place(other) == slow);
            if busy.count() >= READERS {
                return Arc::default();
            }
            state.reading.push(folder.to_owned());
            drop(state);
            let reading = Reading(self.clone(), folder.to_owned());
            // Without a thread there are no suggestions.
            start_thread("suggestions", move || {
                let children = Arc::new(read(&reading.1));
                reading.0.lock().latest = Some((reading.1.clone(), Instant::now(), children));
            });
            state = self.lock();
        }
        loop {
            if let Some(children) = state.fresh(folder) {
                return children;
            }
            let left = PATIENCE.checked_sub(start.elapsed());
            let (Some(left), true) = (left, state.is_reading(folder)) else {
                return Arc::default();
            };
            let (back, _) = self
                .finished
                .wait_timeout(state, left)
                .unwrap_or_else(|e| e.into_inner());
            state = back;
        }
    }
}

impl State {
    fn is_reading(&self, folder: &str) -> bool {
        self.reading.iter().any(|other| other == folder)
    }

    fn fresh(&self, folder: &str) -> Option<Arc<Vec<Child>>> {
        let (path, at, children) = self.latest.as_ref()?;
        (path == folder && at.elapsed() < FRESH).then(|| children.clone())
    }
}

/// Takes a folder out of `State::reading` when its reading has ended in any way.
struct Reading(Arc<Shared>, String);

impl Drop for Reading {
    fn drop(&mut self) {
        self.0.lock().reading.retain(|folder| *folder != self.1);
        self.0.finished.notify_all();
    }
}

fn read(folder: &str) -> Vec<Child> {
    let named = |names: Vec<String>| names.into_iter().map(|name| Child::new(name, false));
    let mut children: Vec<Child> = if folder == VARIABLES {
        named(variables()).collect()
    } else if after(folder, "shell:") == Some("") {
        named(shell_names()).collect()
    } else {
        // Here, because it can look for the folder as well.
        resolve(folder).map_or(vec![], |folder| folders(&folder))
    };
    children.sort_by(|a, b| a.lower.cmp(&b.lower));
    children
}

fn folders(folder: &Path) -> Vec<Child> {
    let Ok(entries) = std::fs::read_dir(on_disk(folder)) else {
        return vec![];
    };
    let children = entries.filter_map(|entry| {
        let entry = entry.ok()?;
        let facts = item::facts(&entry)?;
        let name = path_text(entry.file_name());
        facts.folder.then(|| Child::new(name, facts.hidden))
    });
    children.collect()
}

/// Those that stand for a folder.
fn variables() -> Vec<String> {
    let folder = |value: &Path| value.is_absolute() && on_disk(value).is_dir();
    std::env::vars_os()
        .filter(|(_, value)| folder(Path::new(value)))
        .filter_map(|(name, _)| Some(format!("%{}%", name.to_str()?)))
        .collect()
}

/// Names that begin with what was typed, then those that contain it. Hidden folders only
/// appear when their beginning was typed.
fn matching<'a>(children: &'a [Child], typed: &str) -> impl Iterator<Item = &'a str> {
    let typed = typed.to_lowercase();
    let begins = |child: &&Child| child.lower.starts_with(&typed);
    let first: Vec<&Child> = children
        .iter()
        .filter(begins)
        .filter(|child| !child.hidden || !typed.is_empty())
        .collect();
    let others = children
        .iter()
        .filter(|child| !child.hidden && !begins(child) && child.lower.contains(&typed));
    let all = first.into_iter().chain(others.collect::<Vec<_>>());
    all.take(LIMIT).map(|child| child.name.as_str())
}

#[cfg(windows)]
fn drives(typed: &str) -> Vec<String> {
    let typed = typed.to_uppercase();
    let drives = crate::locations::drives().into_iter();
    drives
        .map(|drive| drive.path)
        .filter(|path| !typed.is_empty() && path.starts_with(&typed))
        .collect()
}

/// Folders of Windows that have a path, by the name that follows `shell:`.
#[cfg(windows)]
fn shell_names() -> Vec<String> {
    use crate::win::{known_folder, registry::Key};
    use windows::Win32::System::{Com::CLSIDFromString, Registry::HKEY_LOCAL_MACHINE};
    const LIST: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Explorer\FolderDescriptions";
    let Some(list) = Key::open(HKEY_LOCAL_MACHINE, LIST) else {
        return vec![];
    };
    let names = list.children().into_iter().filter_map(|id| {
        // SAFETY: the text outlives the call.
        let folder = unsafe { CLSIDFromString(&windows::core::HSTRING::from(&id)).ok()? };
        known_folder(&folder)?;
        list.child(&id)?.text("Name")?.into_string().ok()
    });
    names.collect()
}

#[cfg(not(windows))]
fn shell_names() -> Vec<String> {
    vec!["Downloads".into(), "Profile".into()]
}

#[cfg(not(windows))]
fn drives(_typed: &str) -> Vec<String> {
    vec![]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn child(name: &str, hidden: bool) -> Child {
        Child::new(name.into(), hidden)
    }

    #[test]
    fn beginnings_come_first_and_hidden_folders_have_to_be_typed() {
        let children = [
            child("AppData", true),
            child("Apps", false),
            child("Old apps", false),
            child("样片", false),
        ];
        let found = |typed| matching(&children, typed).collect::<Vec<_>>();
        assert_eq!(found("AP"), ["AppData", "Apps", "Old apps"]);
        assert_eq!(found(""), ["Apps", "Old apps", "样片"]);
        assert_eq!(found("片"), ["样片"]);
        assert_eq!(found("data"), [""; 0]);
        let many: Vec<Child> = (0..50).map(|i| child(&i.to_string(), false)).collect();
        assert_eq!(matching(&many, "").count(), LIMIT);
    }

    /// A busy computer may need longer than one key waits; the next one finds the names.
    fn found(suggestions: &Suggestions, text: &str) -> Vec<String> {
        let begin = Instant::now();
        loop {
            let paths = suggestions.get(text).paths;
            if !paths.is_empty() || begin.elapsed() > Duration::from_secs(10) {
                return paths;
            }
        }
    }

    #[test]
    fn variables_and_folders_of_windows_are_completed() {
        let suggestions = Suggestions::default();
        let (typed, home) = match cfg!(windows) {
            true => ("%userp", "%USERPROFILE%"),
            false => ("%ho", "%HOME%"),
        };
        assert_eq!(found(&suggestions, typed)[0], home);
        // It is a list of folders.
        assert!(!found(&suggestions, "%").iter().any(|name| name == "%PATH%"));
        assert_eq!(found(&suggestions, "Shell:dow")[0], "Shell:Downloads");
    }

    #[test]
    fn the_home_folder_shows_its_folders_without_a_separator() {
        let shared = Arc::new(Shared::default());
        let start = format!("~{MAIN_SEPARATOR}");
        let expected = start.clone();
        let read = move |folder: &str| {
            assert_eq!(folder, expected);
            vec![child("图片", false)]
        };
        assert_eq!(shared.get("~", read).paths, [format!("{start}图片")]);
    }

    #[test]
    fn a_share_that_does_not_answer_leaves_drives_alone() {
        let shared = Arc::new(Shared::default());
        let (release, blocked) = std::sync::mpsc::channel::<()>();
        let blocked = Arc::new(Mutex::new(blocked));
        let mut folder = "//nas/studio/".to_owned();
        for number in 0..=READERS {
            let blocked = blocked.clone();
            let read = move |_: &str| {
                let _ = blocked.lock().unwrap().recv();
                vec![]
            };
            let start = Instant::now();
            assert!(shared.get(&folder, read).paths.is_empty());
            // One too many is not read, so there is nothing to wait for.
            assert_eq!(start.elapsed() < PATIENCE, number == READERS);
            folder += "a/";
        }
        let local = shared.get("C:/", |_| vec![child("a", false)]);
        assert_eq!(local.paths, ["C:/a"]);
        drop(release);
    }

    #[test]
    fn names_are_kept_for_a_while_only() {
        let shared = Arc::new(Shared::default());
        let get = |name: &'static str| shared.get("C:/", move |_| vec![child(name, false)]).paths;
        assert_eq!(get("old"), ["C:/old"]);
        assert_eq!(get("new"), ["C:/old"]);
        until_idle(&shared);
        if let Some((_, at, _)) = &mut shared.lock().latest {
            *at = at.checked_sub(FRESH).unwrap();
        }
        assert_eq!(get("new"), ["C:/new"]);
    }

    fn until_idle(shared: &Shared) {
        while !shared.lock().reading.is_empty() {
            std::thread::yield_now();
        }
    }

    #[test]
    fn only_folders_are_suggested_in_the_spelling_of_the_text() {
        let folder = std::env::temp_dir().join(format!("gf-suggest-{}", std::process::id()));
        for name in ["图片", "图纸", "other"] {
            std::fs::create_dir_all(folder.join(name)).unwrap();
        }
        std::fs::write(folder.join("图.txt"), "").unwrap();
        let suggestions = Suggestions::default();
        let separator = MAIN_SEPARATOR;
        // The text says less than the path does, as `~` or a variable would.
        let start = format!("{}{separator}.{separator}", path_text(&folder));
        let paths = found(&suggestions, &format!(" \"{start}图"));
        assert_eq!(paths, [format!("{start}图片"), format!("{start}图纸")]);
        for nothing in ["no folder/", "", "图", &format!("{start}none{separator}")] {
            assert!(suggestions.get(nothing).paths.is_empty(), "{nothing}");
        }
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_slow_folder_is_read_once_and_answers_the_next_key() {
        let (release, blocked) = std::sync::mpsc::channel::<()>();
        let shared = Arc::new(Shared::default());
        let start = Instant::now();
        let slow = if cfg!(windows) {
            "C:\\slow\\"
        } else {
            "/slow/"
        };
        let first = shared.get(slow, move |_| {
            let _ = blocked.recv();
            vec![child("found", false)]
        });
        assert!(first.paths.is_empty());
        assert!(start.elapsed() >= PATIENCE);
        let again = |_: &str| vec![child("read twice", false)];
        assert!(shared.get(slow, again).paths.is_empty());
        release.send(()).unwrap();
        until_idle(&shared);
        assert_eq!(shared.get(slow, again).paths, [format!("{slow}found")]);
    }

    #[cfg(windows)]
    #[test]
    fn letters_lead_to_drives() {
        let system = std::env::var("SystemDrive").unwrap() + "\\";
        for typed in [&system[..1].to_lowercase(), &system[..2]] {
            assert_eq!(drives(typed), std::slice::from_ref(&system));
        }
    }
}
