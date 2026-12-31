mod archive_steps;
mod archives;
mod asking;
mod bins;
mod changes;
mod compare;
mod links;
mod recycling;
mod some;
mod steps;
mod undoing;
mod versions;

use super::*;
use crate::clipboard::Content;
use crate::control::Control;
use crate::disk::faulty::{Fault, Faulty};
use crate::effects::Effect;
use crate::effects::Recorder;
use crate::journal::Running;
use crate::journal::{End, Journal, Step};
use crate::room::{Contents, Room};
use crate::stamp::stamp_of;
use crate::transfer::{Found, Phase, Watch};
use crate::work::Work;
use gf_contracts::ops::ConflictDecision;
use gf_contracts::ops::{Difference, OperationKind, OperationSummary, Origin, Resolution};
use std::fs;
use std::sync::atomic::{AtomicI64, AtomicU32, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

#[cfg(windows)]
type Real = crate::disk::windows::WindowsDisk;
#[cfg(not(windows))]
type Real = crate::disk::portable::Portable;
type Test = Faulty<Real>;

/// A folder of its own with a journal for each test.
struct Place {
    root: PathBuf,
    journal: Option<Journal>,
}

impl Place {
    fn new() -> Self {
        static LAST: AtomicU32 = AtomicU32::new(0);
        let new = || {
            let number = LAST.fetch_add(1, Ordering::Relaxed);
            let name = format!("gf-works-{}-{number}", std::process::id());
            let root = std::env::temp_dir().join(name);
            // One of that name was left behind by a run that was stopped.
            fs::create_dir(&root).is_ok().then_some(root)
        };
        let root = (0..1000).find_map(|_| new()).unwrap();
        fs::create_dir_all(root.join("bin")).unwrap();
        let root = fs::canonicalize(root).unwrap();
        let mut place = Self {
            root,
            journal: None,
        };
        let file = place.at("journal/journal.db");
        fs::create_dir(file.parent().unwrap()).unwrap();
        place.journal = Some(Journal::open_quick(&file, Arc::new(place.disk())).unwrap());
        place
    }

    /// The disk of this computer with a recycle bin of its own.
    fn disk(&self) -> Test {
        #[cfg(windows)]
        let real = crate::disk::windows::WindowsDisk;
        #[cfg(not(windows))]
        let real = Real::new(None);
        let test = Faulty::new(real, 0, Fault::Call);
        test.with_bin(Some(self.at("bin"))).quick()
    }

    fn journal(&self) -> &Journal {
        self.journal.as_ref().unwrap()
    }

    fn at(&self, path: &str) -> PathBuf {
        let parts = path.split('/').filter(|part| !part.is_empty());
        parts.fold(self.root.clone(), |path, part| path.join(part))
    }

    /// Creates a file, and its folders.
    fn put(&self, path: &str, text: &str) -> PathBuf {
        let path = self.at(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, text).unwrap();
        path
    }

    fn text(&self, path: &str) -> String {
        fs::read_to_string(self.at(path)).unwrap_or_else(|e| panic!("{path}: {e}"))
    }

    fn has(&self, path: &str) -> bool {
        fs::symlink_metadata(self.at(path)).is_ok()
    }

    /// Everything below a folder, with `/` between the names.
    fn tree(&self, folder: &str) -> Vec<String> {
        let mut found = vec![];
        let root = self.at(folder);
        let mut folders = vec![root.clone()];
        while let Some(folder) = folders.pop() {
            for entry in fs::read_dir(folder).unwrap() {
                let path = entry.unwrap().path();
                let below = path.strip_prefix(&root).unwrap();
                let parts: Vec<_> = below.iter().map(|part| part.to_string_lossy()).collect();
                found.push(parts.join("/"));
                if fs::symlink_metadata(&path).unwrap().is_dir() {
                    folders.push(path);
                }
            }
        }
        found.sort();
        found
    }

    /// The effects that undoing would take back, the first one first.
    fn effects(&self) -> Vec<Effect> {
        let undo = self.journal().undoable().unwrap();
        let effects = undo.map_or(vec![], |undo| undo.effects);
        effects.into_iter().rev().map(|(_, e)| e).collect()
    }

    fn run(&self, work: &mut dyn Work) -> (Vec<ErrorInfo>, Notes) {
        let (result, notes) = self.run_on(&self.disk(), work, &Conflicts::new(None));
        (result.unwrap(), notes)
    }

    fn run_on(
        &self,
        disk: &dyn Disk,
        work: &mut dyn Work,
        conflicts: &Conflicts,
    ) -> (Result<Vec<ErrorInfo>>, Notes) {
        let notes = Notes::default();
        let control = Control::new(Arc::default());
        let running = self.journal().begin(&summary(), Step::Do).unwrap();
        let contents = Contents::default();
        let room = Room::new(disk, &running, &control, &contents);
        let tools = Tools {
            disk: &room,
            control: &control,
            recorder: &running,
            watch: &notes,
            conflicts,
        };
        let result = work.run(&tools);
        room.close();
        running.finish(End::Done, 0).unwrap();
        assert_eq!(control.items() as i64, notes.items.load(Ordering::Relaxed));
        assert_eq!(control.bytes() as i64, notes.bytes.load(Ordering::Relaxed));
        // Every stamp that was recorded is what the disk says.
        for effect in self.effects() {
            if let Effect::Created { path, stamp, .. } = effect
                && !self.moved_into(&path)
            {
                let now = stamp_of(&self.disk(), &path, &mut || Ok(())).unwrap();
                assert_eq!(now, stamp, "{}", path.display());
            }
        }
        (result, notes)
    }

    fn moved_into(&self, folder: &Path) -> bool {
        self.effects().iter().any(|effect| match effect {
            Effect::Moved { to, .. } | Effect::Created { path: to, .. } => {
                to != folder && to.starts_with(folder)
            }
            _ => false,
        })
    }

    /// Whether the item that had this path is in the recycle bin, and that is recorded.
    fn is_kept(&self, path: &str) -> bool {
        let path = self.at(path);
        self.effects().iter().any(|effect| match effect {
            Effect::Recycled { path: from, bin } => *from == path && bin.exists(),
            _ => false,
        })
    }

    fn no_temporary_files(&self) {
        for path in self.tree("") {
            assert!(!path.contains("~gf-"), "{path}");
        }
    }
}

/// Creates a link to a folder, on Windows of the kind that needs no special right.
#[cfg(windows)]
fn link_folder(to: &Path, link: &Path) {
    let made = std::process::Command::new("cmd")
        .args(["/d", "/c", "mklink", "/J"])
        .args([shown(link), shown(to)])
        .output();
    let made = made.unwrap();
    assert!(made.status.success(), "{made:?}");
}

#[cfg(not(windows))]
fn link_folder(to: &Path, link: &Path) {
    std::os::unix::fs::symlink(to, link).unwrap();
}

#[cfg(not(windows))]
use std::os::unix::fs::symlink as make_file_link;
#[cfg(windows)]
use std::os::windows::fs::symlink_file as make_file_link;

fn link_file(to: &Path, link: &Path) {
    make_file_link(to, link).unwrap();
}

/// Wine cannot create links that work.
fn can_link() -> bool {
    cfg!(not(windows)) || std::env::var_os("CI").is_some()
}

impl Place {
    /// Without checking the progress, because counting leaves out what cannot be read.
    fn run_loosely(
        &self,
        disk: &dyn Disk,
        work: &mut dyn Work,
        conflicts: &Conflicts,
    ) -> (Result<Vec<ErrorInfo>>, Notes) {
        let notes = Notes::default();
        let running = self.journal().begin(&summary(), Step::Do).unwrap();
        let control = Control::new(Arc::default());
        let contents = Contents::default();
        let room = Room::new(disk, &running, &control, &contents);
        let tools = Tools {
            disk: &room,
            control: &control,
            recorder: &running,
            watch: &notes,
            conflicts,
        };
        let result = work.run(&tools);
        room.close();
        if running.finish(End::Done, 0).is_err() {
            // An error kept items beside the bin, which the application repairs in this way, too.
            assert_eq!(self.journal().recover().unwrap().waiting, 0);
        }
        (result, notes)
    }
}

impl Drop for Place {
    fn drop(&mut self) {
        self.journal = None;
        let _ = fs::remove_dir_all(&self.root);
    }
}

fn summary() -> OperationSummary {
    OperationSummary {
        kind: OperationKind::Create,
        origin: Origin::User,
        source: None,
        target: None,
        chosen_items: 0,
        sample: None,
        sample_kind: None,
    }
}

#[derive(Default)]
struct Notes {
    items: AtomicI64,
    bytes: AtomicI64,
    seen: Mutex<Vec<String>>,
    checksums: Mutex<Vec<(String, String)>>,
    differences: Mutex<Vec<Difference>>,
    /// Paths that were shown.
    current: Mutex<Vec<PathBuf>>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap()
}

impl Notes {
    fn note(&self, what: &str, path: &Path) {
        let name = path.file_name().unwrap().to_string_lossy();
        lock(&self.seen).push(format!("{what} {name}"));
    }
}

impl Watch for Notes {
    fn total(&self, items: i64, bytes: i64) {
        self.items.fetch_add(items, Ordering::Relaxed);
        self.bytes.fetch_add(bytes, Ordering::Relaxed);
    }
    fn current(&self, path: &Path) {
        lock(&self.current).push(path.to_owned());
    }
    fn phase(&self, _: Phase) {}
    fn conflicts(&self) {}
    fn created(&self, path: &Path) {
        self.note("created", path);
    }
    fn moved(&self, _: &Path, to: &Path) {
        self.note("moved", to);
    }
    fn removed(&self, path: &Path) {
        self.note("removed", path);
    }
    fn found(&self, found: Found) {
        match found {
            Found::Checksum(_, found) => lock(&self.checksums).push((found.path, found.value)),
            Found::Difference(found) => lock(&self.differences).push(found),
        }
    }
}

/// Makes shortcuts without the help of Windows.
struct Links(CreateShortcut);

impl Work for Links {
    fn run(&mut self, tools: &Tools<'_>) -> Result<Vec<ErrorInfo>> {
        self.0.create(tools, &|path: &Path| {
            let there = fs::metadata(path).map_err(|e| failed(&e, path));
            there.map(|_| shown(path).into_bytes())
        })
    }
}

fn picture() -> Content {
    Content {
        bytes: b"new".into(),
        extension: "png",
    }
}

/// `bin/0-a%b` came from `a/b`.
/// The number in front of the name says when it was deleted.
fn original(path: &Path) -> Result<(PathBuf, i64)> {
    let root = path.parent().and_then(Path::parent).unwrap();
    let name = path.file_name().unwrap().to_str().unwrap();
    let (number, path) = name.split_once('-').unwrap();
    let path = path.split('%');
    let path = path.fold(root.to_owned(), |path, part| path.join(part));
    Ok((path, number.parse().unwrap()))
}

fn is_read_only(path: &Path) -> bool {
    fs::metadata(path).unwrap().permissions().readonly()
}

fn set_read_only(path: &Path) {
    let mut permissions = fs::metadata(path).unwrap().permissions();
    permissions.set_readonly(true);
    fs::set_permissions(path, permissions).unwrap();
}

fn codes(errors: &[ErrorInfo]) -> Vec<ErrorCode> {
    errors.iter().map(|error| error.code).collect()
}
