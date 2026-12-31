use super::recover::Recovered;
use super::*;
use crate::disk::{Facts, ItemKind};
use crate::effects::{Aside, Recorder, Stamp};
use crate::stamp::stamp_of;

use gf_contracts::ops::{JournalChangesQuery, JournalPart, JournalQuery};
use std::collections::HashSet;
use std::ffi::OsString;
use std::fs;
use std::io;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};

/// Folders `a` and `b` of the test folder are drives of their own.
struct Plain {
    root: PathBuf,
    /// Drives that are not connected.
    gone: Mutex<HashSet<PathBuf>>,
    /// Finds items also by names in another letter case, as Windows does.
    folds: AtomicBool,
    /// What the recycle bin takes.
    limit: AtomicU64,
}

impl Plain {
    /// Fails for paths on a drive that is not connected.
    fn there(&self, path: &Path) -> io::Result<()> {
        let gone = self.gone.lock().unwrap();
        // Nothing above the drives can be read while one is gone, like the root of a drive.
        let root = path.parent().is_none();
        if !gone.is_empty() && (root || gone.iter().any(|g| path.starts_with(g))) {
            return Err(io::ErrorKind::NotFound.into());
        }
        Ok(())
    }
}

fn ticks(time: io::Result<SystemTime>) -> i64 {
    let since = time.unwrap().duration_since(UNIX_EPOCH).unwrap();
    (since.as_nanos() / 100) as i64 + 116_444_736_000_000_000
}

impl Disk for Plain {
    fn facts(&self, path: &Path) -> io::Result<Facts> {
        self.there(path)?;
        let mut found = path.to_owned();
        if self.folds.load(Ordering::Relaxed) && !fs::exists(path)? {
            let key = |path: &Path| crate::names::key(path.as_os_str());
            let all = fs::read_dir(path.parent().unwrap())?.map(|item| item.unwrap().path());
            found = all
                .into_iter()
                .find(|there| key(there) == key(path))
                .unwrap_or(found);
        }
        let data = fs::symlink_metadata(found)?;
        Ok(Facts {
            kind: if data.is_dir() {
                ItemKind::Folder
            } else {
                ItemKind::File
            },
            size: if data.is_dir() { 0 } else { data.len() },
            modified: ticks(data.modified()),
            created: ticks(data.created()),
            attributes: u32::from(data.permissions().readonly()),
            id: identity(&data, path),
        })
    }
    fn list(&self, folder: &Path) -> io::Result<Vec<(OsString, Facts)>> {
        self.there(folder)?;
        fs::read_dir(folder)?
            .map(|item| {
                let item = item?;
                Ok((item.file_name(), self.facts(&item.path())?))
            })
            .collect()
    }
    fn rename(&self, from: &Path, to: &Path) -> io::Result<()> {
        if fs::exists(to)? {
            return Err(io::ErrorKind::AlreadyExists.into());
        }
        fs::rename(from, to)
    }
    fn remove_file(&self, path: &Path, _: &Facts) -> Result<()> {
        fs::remove_file(path).map_err(|e| paths::failed(&e, path))
    }
    fn remove_folder(&self, path: &Path) -> io::Result<()> {
        fs::remove_dir(path)
    }
    fn create_folder(&self, _: &Path, _: Option<&Path>) -> io::Result<()> {
        unreachable!()
    }
    fn copy(&self, _: &Path, _: &Path, _: &mut dyn FnMut(u64) -> Result<()>) -> Result<()> {
        unreachable!()
    }
    fn flush(&self, _: &[&Path]) -> io::Result<()> {
        unreachable!()
    }
    fn same_contents(
        &self,
        _: &Path,
        _: &Path,
        _: &mut dyn FnMut(u64) -> Result<()>,
    ) -> Result<bool> {
        unreachable!()
    }
    fn replace(&self, _: &Path, _: &Path) -> io::Result<()> {
        unreachable!()
    }
    fn finish_folder(&self, _: &Path, _: &Facts) -> io::Result<()> {
        unreachable!()
    }
    fn set_attributes(&self, _: &Path, _: u32) -> io::Result<()> {
        unreachable!()
    }
    fn bin_limit(&self, _: &Path) -> Option<u64> {
        Some(self.limit.load(Ordering::Relaxed))
    }

    fn recycle(&self, _: &Path) -> Result<PathBuf> {
        unreachable!()
    }
    fn unrecycle(&self, _: &Path, _: &Path) -> io::Result<()> {
        unreachable!()
    }
}

#[cfg(unix)]
fn identity(data: &fs::Metadata, _: &Path) -> Option<FileId> {
    use std::os::unix::fs::MetadataExt;
    Some(FileId {
        volume: data.dev(),
        file: data.ino().into(),
    })
}

/// Without identities, as on some file systems.
#[cfg(not(unix))]
fn identity(_: &fs::Metadata, _: &Path) -> Option<FileId> {
    None
}

struct Fixture {
    root: PathBuf,
    disk: Arc<Plain>,
    journal: Journal,
    /// Last, because Windows deletes no files that are open.
    _cleanup: Cleanup,
}

struct Cleanup(PathBuf);

impl Drop for Cleanup {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

impl Fixture {
    fn new() -> Self {
        static LAST: AtomicU32 = AtomicU32::new(0);
        let number = LAST.fetch_add(1, Ordering::Relaxed);
        let root = std::env::temp_dir().join(format!("gf-journal-{}-{number}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("a")).unwrap();
        fs::create_dir_all(root.join("b")).unwrap();
        let disk = Arc::new(Plain {
            root: root.clone(),
            gone: Mutex::default(),
            folds: AtomicBool::new(false),
            limit: AtomicU64::new(u64::MAX),
        });
        let journal = Journal::open(&root.join("journal.db"), disk.clone()).unwrap();
        Self {
            _cleanup: Cleanup(root.clone()),
            root,
            disk,
            journal,
        }
    }

    /// Another copy of the application that uses the same file.
    fn other(&self) -> Journal {
        Journal::open(&self.root.join("journal.db"), self.disk.clone()).unwrap()
    }

    fn path(&self, path: &str) -> PathBuf {
        path.split('/')
            .fold(self.root.clone(), |all, part| all.join(part))
    }

    fn write(&self, path: &str, text: &str) -> PathBuf {
        let path = self.path(path);
        fs::write(&path, text).unwrap();
        path
    }

    fn stamp(&self, path: &Path) -> Stamp {
        stamp_of(&*self.disk, path, &mut || Ok(())).unwrap()
    }

    fn created(&self, path: &str) -> Effect {
        Effect::Created {
            path: self.path(path),
            source: None,
            stamp: Stamp::default(),
        }
    }

    fn moved(&self, from: &str, to: &str, size: u64) -> Effect {
        Effect::Moved {
            from: self.path(from),
            to: self.path(to),
            stamp: Stamp {
                items: 1,
                bytes: size,
                digest: 0,
            },
        }
    }

    /// Carries out an operation that has these effects.
    fn run(&self, step: Step, effects: &[Effect]) -> (String, bool) {
        let running = self.journal.begin(&user(), step).unwrap();
        let ids = running.announce(&plain(effects)).unwrap();
        let done = effects.iter().cloned().map(Some);
        running
            .settle(&ids.into_iter().zip(done).collect::<Vec<_>>())
            .unwrap();
        let entry = running.entry();
        (entry.to_string(), running.finish(End::Done, 1).unwrap())
    }

    fn files(&self, folder: &str) -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(self.path(folder))
            .unwrap()
            .map(|item| item.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    }

    fn read(&self, path: &str) -> String {
        fs::read_to_string(self.path(path)).unwrap()
    }

    /// The effects that undoing would take back, the first one first.
    fn left(&self) -> Vec<Effect> {
        let undo = self.journal.undoable().unwrap();
        let effects = undo.map_or(vec![], |undo| undo.effects);
        effects.into_iter().rev().map(|(_, e)| e).collect()
    }
}

fn plain(effects: &[Effect]) -> Vec<(Effect, Option<PathBuf>)> {
    effects.iter().map(|e| (e.clone(), None)).collect()
}

fn user() -> OperationSummary {
    by(Origin::User)
}

fn by(origin: Origin) -> OperationSummary {
    OperationSummary {
        kind: OperationKind::Move,
        origin,
        source: None,
        target: None,
        chosen_items: 0,
        sample: None,
        sample_kind: None,
    }
}

fn query(automated_only: bool) -> JournalQuery {
    JournalQuery {
        limit: 10,
        part: if automated_only {
            JournalPart::Automated
        } else {
            JournalPart::All
        },
        before: None,
    }
}

fn recovered(finished: u32, waiting: u32) -> Recovered {
    Recovered { finished, waiting }
}

#[test]
fn changes_are_undone_and_redone_in_order_until_a_new_one_is_made() {
    let f = Fixture::new();
    let (first, can_undo) = f.run(Step::Do, &[f.moved("a/1", "a/2", 0), f.created("a/3")]);
    assert!(can_undo);
    let (second, _) = f.run(Step::Do, &[f.created("b/1")]);

    let undo = f.journal.undoable().unwrap().unwrap();
    assert_eq!(undo.entry.to_string(), second);
    let bin = |path: &str| Effect::Recycled {
        path: f.path(path),
        bin: f.path("bin"),
    };
    assert!(!f.run(Step::Undo(undo.entry), &[bin("b/1")]).1);
    let undo = f.journal.undoable().unwrap().unwrap();
    assert_eq!(undo.entry.to_string(), first);
    let wanted = [f.created("a/3"), f.moved("a/1", "a/2", 0)];
    assert!(undo.effects.iter().map(|(_, e)| e).eq(&wanted));
    f.run(
        Step::Undo(undo.entry),
        &[bin("a/3"), f.moved("a/2", "a/1", 0)],
    );
    assert!(f.journal.undoable().unwrap().is_none());

    // The one that was undone last comes first.
    let redo = f.journal.redoable().unwrap().unwrap();
    assert_eq!(redo.entry.to_string(), first);
    assert_eq!(redo.effects[0].1, f.moved("a/2", "a/1", 0));
    f.run(
        Step::Redo(redo.entry),
        &[f.moved("a/1", "a/2", 0), f.created("a/3")],
    );
    let redo = f.journal.redoable().unwrap().unwrap();
    assert_eq!(redo.entry.to_string(), second);
    assert_eq!(f.left().len(), 2);

    let entries = f.journal.entries(&query(false)).unwrap().entries;
    let shown = entries.iter().map(|e| (&e.id, e.undone, e.can_undo));
    assert!(shown.eq([(&second, true, false), (&first, false, true)]));

    // An operation without effects changes nothing about that, a new change does.
    f.run(Step::Do, &[]);
    assert!(f.journal.redoable().unwrap().is_some());
    f.run(Step::Do, &[f.created("a/4")]);
    assert!(f.journal.redoable().unwrap().is_none());
}

#[test]
fn an_undo_that_broke_off_can_be_continued() {
    let f = Fixture::new();
    f.run(
        Step::Do,
        &[f.moved("a/1", "b/1", 0), f.moved("a/2", "b/2", 0)],
    );
    let entry = f.journal.undoable().unwrap().unwrap().entry;
    let (_, can_undo) = f.run(Step::Undo(entry), &[f.moved("b/2", "a/2", 0)]);
    assert!(can_undo);
    assert!(f.journal.redoable().unwrap().is_none());
    assert_eq!(f.left(), [f.moved("a/1", "b/1", 0)]);

    // One that leaves no trace, such as a copy that is deleted for good.
    let undo = f.journal.undoable().unwrap().unwrap();
    let running = f.journal.begin(&user(), Step::Undo(entry)).unwrap();
    let again = f.journal.begin(&user(), Step::Undo(entry));
    assert_eq!(again.err().unwrap().code, ErrorCode::InUse);
    assert!(f.journal.undoable().unwrap().is_none(), "being undone");
    running.reversed(&[undo.effects[0].0]).unwrap();
    assert!(!running.finish(End::Done, 1).unwrap());
    assert!(f.journal.redoable().unwrap().is_some());
}

#[test]
fn an_older_change_is_undone_alone_only_when_no_later_one_concerns_its_files() {
    let f = Fixture::new();
    let attributes = |path: &str| Effect::Attributes {
        path: f.path(path),
        before: 0,
        after: 1,
    };
    for (earlier, later, related) in [
        (f.moved("a/x", "a/y", 0), f.moved("a/Y", "a/z", 0), true),
        (f.moved("a/x", "a/y", 0), f.moved("a/y2", "a/z", 0), false),
        // A folder above, and an item below.
        (f.moved("a/x", "a/d/y", 0), f.moved("a/d", "b/d", 0), true),
        (f.created("a/d"), f.created("a/d/e/new"), true),
        (f.created("a/d"), f.created("a/new"), false),
        (attributes("a/d"), f.created("a/d/new"), false),
        (f.created("a/d/new"), attributes("a/d"), false),
        (f.created("a/d"), attributes("a/d/e"), true),
    ] {
        let (entry, _) = f.run(Step::Do, std::slice::from_ref(&earlier));
        let (last, _) = f.run(Step::Do, std::slice::from_ref(&later));
        let result = f.journal.undoable_entry(&entry).map(|_| ());
        let wanted = if related {
            Err(ErrorCode::Superseded.into())
        } else {
            Ok(())
        };
        assert_eq!(result, wanted, "{earlier:?} {later:?}");

        // Passing over the later one does not make the earlier one reachable.
        f.journal.pass_over(last.parse().unwrap()).unwrap();
        let next = f.journal.undoable().unwrap().map(|undo| undo.entry);
        assert_eq!(next, (!related).then(|| entry.parse().unwrap()));
        f.journal.clear().unwrap();
    }
    let missing = f.journal.undoable_entry("99").err().unwrap();
    assert_eq!(missing.code, ErrorCode::NotFound);
}

/// The time grows with the number of effects, not with the number of pairs. Compares two amounts
/// instead of asking for a time, and takes the fastest of several attempts, because other tests
/// use the processors, too.
#[test]
fn many_effects_are_compared_quickly() {
    const FEW: usize = 6_250;
    const TIMES: usize = 16;
    let f = Fixture::new();
    let two = |name: &str, count: usize| {
        let many = |folder: &str| -> Vec<Effect> {
            (0..count)
                .map(|i| f.created(&format!("a/{name} {folder}/{i}")))
                .collect()
        };
        let (entry, _) = f.run(Step::Do, &many("one"));
        f.run(Step::Do, &many("two"));
        entry
    };
    let time = |entry: &str, count: usize| {
        let start = Instant::now();
        let undo = f.journal.undoable_entry(entry).unwrap();
        assert_eq!(undo.effects.len(), count);
        start.elapsed()
    };
    let few = two("few", FEW);
    let many = two("many", FEW * TIMES);
    let mut least = [Duration::MAX; 2];
    for _ in 0..10 {
        for (least, (entry, count)) in least.iter_mut().zip([(&few, FEW), (&many, FEW * TIMES)]) {
            *least = time(entry, count).min(*least);
        }
        // Each pair would take 256 times as long.
        if least[1] < least[0] * 3 * TIMES as u32 {
            return;
        }
    }
    panic!("{least:?}");
}

/// Everything that an entry made counts together, whatever the attempt.
#[test]
fn an_entry_that_the_bin_does_not_take_back_cannot_be_undone() {
    let f = Fixture::new();
    let new = |path: &str, bytes| Effect::Created {
        path: f.path(path),
        source: None,
        stamp: Stamp {
            items: 1,
            bytes,
            digest: 1,
        },
    };
    f.disk.limit.store(100, Ordering::Relaxed);
    let (entry, can) = f.run(Step::Do, &[new("a/1", 60)]);
    assert!(can);
    let again = Step::Again(entry.parse().unwrap());
    assert!(f.run(again, &[new("a/2", 40)]).1);
    assert!(!f.run(again, &[new("a/3", 1)]).1);
    let entries = f.journal.entries(&query(false)).unwrap().entries;
    assert!(!entries[0].can_undo);
    // What was moved goes back without the bin.
    let (_, can) = f.run(Step::Do, &[f.moved("a/4", "b/4", 200), new("a/5", 100)]);
    assert!(can);
}

/// The list shows what all attempts did, also those that the user asked for after some items had
/// failed, and not what undoing did.
#[test]
fn the_changes_of_an_entry_are_those_of_all_attempts() {
    let f = Fixture::new();
    let gone = |path: &str| Effect::Recycled {
        path: f.path(path),
        bin: f.path("bin"),
    };
    let (entry, _) = f.run(Step::Do, &[gone("a/1")]);
    let number = entry.parse().unwrap();
    f.run(Step::Do, &[gone("a/of another")]);
    f.run(Step::Again(number), &[gone("a/2"), gone("a/3")]);
    let paths = |offset, limit| {
        let query = JournalChangesQuery {
            entry: entry.clone(),
            offset,
            limit,
        };
        let changes = f.journal.changes(&query).unwrap().changes;
        let before = changes.into_iter().map(|change| change.before.unwrap());
        before.collect::<Vec<_>>()
    };
    let shown = |path| paths::shown(&f.path(path));
    let all = [shown("a/1"), shown("a/2"), shown("a/3")];
    assert_eq!(paths(0, 10), all);
    assert_eq!(paths(1, 1), all[1..2]);
    f.run(Step::Undo(number), &[f.created("a/1")]);
    assert_eq!(paths(0, 10), all);
}

#[test]
fn the_list_shows_what_ai_did_and_every_item() {
    let f = Fixture::new();
    let ai = by(Origin::Ai { plan: "p".into() });
    let running = f.journal.begin(&ai, Step::Do).unwrap();
    let effects = [f.moved("a/1", "a/2", 0), f.created("a/3")];
    let ids = running.announce(&plain(&effects)).unwrap();
    assert!(f.journal.entries(&query(false)).unwrap().entries.is_empty());
    let entry = running.entry();
    running
        .settle(&[(ids[0], Some(effects[0].clone())), (ids[1], None)])
        .unwrap();
    running.finish(End::Partial, 7).unwrap();
    f.run(Step::Do, &[f.created("a/4")]);

    assert_eq!(f.journal.entries(&query(false)).unwrap().entries.len(), 2);
    let entries = f.journal.entries(&query(true)).unwrap().entries;
    assert_eq!((entries.len(), entries[0].items), (1, 7));
    assert_eq!(entries[0].operation.origin, ai.origin);
    let page = |offset| {
        let query = JournalChangesQuery {
            entry: entry.to_string(),
            offset,
            limit: 500,
        };
        f.journal.changes(&query).unwrap().changes
    };
    assert_eq!(page(0).len(), 1);
    let shown = |path| Some(paths::shown(&f.path(path)));
    assert_eq!(page(0)[0].before, shown("a/1"));
    assert_eq!(page(0)[0].after, shown("a/2"));
    assert!(page(1).is_empty());
}

#[test]
fn clearing_and_expiry_leave_running_operations() {
    let f = Fixture::new();
    f.run(Step::Do, &[f.created("a/1")]);
    let running = f.journal.begin(&user(), Step::Do).unwrap();
    f.journal.expire(1).unwrap();
    assert_eq!(f.journal.entries(&query(false)).unwrap().entries.len(), 1);
    f.journal.clear().unwrap();
    assert!(f.journal.entries(&query(false)).unwrap().entries.is_empty());
    running.finish(End::Done, 1).unwrap();
    assert_eq!(f.journal.entries(&query(false)).unwrap().entries.len(), 1);
}

#[test]
fn a_damaged_file_is_set_aside_and_a_newer_one_refused() {
    let f = Fixture::new();
    f.run(Step::Do, &[f.created("a/1")]);
    let disk = f.disk.clone();
    let file = f.path("other.db");
    fs::write(
        &file,
        "not a database, but longer than its header".repeat(9),
    )
    .unwrap();
    let journal = Journal::open(&file, disk.clone()).unwrap();
    assert!(journal.undoable().unwrap().is_none());
    assert!(f.read("other.damaged").starts_with("not a database"));
    drop(journal);

    Connection::open(&file)
        .unwrap()
        .pragma_update(None, "user_version", 99)
        .unwrap();
    let before = fs::read(&file).unwrap();
    let error = Journal::open(&file, disk).err().unwrap();
    assert_eq!(error.code, ErrorCode::Unsupported);
    assert_eq!(fs::read(&file).unwrap(), before);
}

#[test]
fn paths_are_stored_exactly() {
    #[cfg(unix)]
    let name: OsString = std::os::unix::ffi::OsStringExt::from_vec(vec![b'/', 0xff, b' ', b'.']);
    #[cfg(windows)]
    let name: OsString = std::os::windows::ffi::OsStringExt::from_wide(&[0x43, 0xd800, 0x20, 0x2e]);
    let path = PathBuf::from(name);
    let f = Fixture::new();
    let effect = Effect::Recycled {
        path: path.clone(),
        bin: path,
    };
    f.run(Step::Do, std::slice::from_ref(&effect));
    assert_eq!(f.left(), [effect]);
}

#[test]
fn a_crash_leaves_a_new_file_either_complete_or_absent() {
    let f = Fixture::new();
    // Per file: whether it has its final name, its temporary one, or the name is taken.
    let running = f.journal.begin(&user(), Step::Do).unwrap();
    let temporary = |n: u32| format!("a/{}{n}", running.prefix());
    running.staging(&f.path("a")).unwrap();
    let mut effects = vec![];
    for n in 0..4 {
        let through = f.write(&temporary(n), "data");
        let stamp = f.stamp(&through);
        let path = f.path(&format!("a/{n}"));
        effects.push((
            Effect::Created {
                path,
                source: None,
                stamp,
            },
            Some(through),
        ));
    }
    running.announce(&effects).unwrap();
    fs::rename(f.path(&temporary(0)), f.path("a/0")).unwrap();
    f.write("a/1", "of someone else");
    fs::remove_file(f.path(&temporary(2))).unwrap();
    f.write(&temporary(9), "unfinished");
    fs::create_dir_all(f.path(&temporary(10)).join("sub")).unwrap();
    fs::write(f.path(&temporary(10)).join("sub/file"), "").unwrap();
    f.write("a/~gf-other", "");

    // Alive: nobody touches it.
    assert_eq!(f.journal.recover().unwrap(), recovered(0, 0));
    assert_eq!(f.other().recover().unwrap(), recovered(0, 0));
    drop(running);
    assert_eq!(f.other().recover().unwrap(), recovered(1, 0));
    assert_eq!(f.files("a"), ["0", "1", "3", "~gf-other"]);
    assert_eq!(f.read("a/1"), "of someone else");
    let left = f.left();
    let created: Vec<_> = left
        .iter()
        .map(|effect| touched(effect).next().unwrap().0.clone())
        .collect();
    assert_eq!(created, [f.path("a/0"), f.path("a/3")]);
    let entry = f.journal.entries(&query(false)).unwrap().entries.remove(0);
    assert_eq!((entry.state, entry.items), (OperationState::Partial, 2));
    assert_eq!(f.journal.recover().unwrap(), recovered(0, 0));
}

#[test]
fn only_a_process_that_ended_loses_its_operations_to_others() {
    let f = Fixture::new();
    let other = f.other();
    let running = other.begin(&user(), Step::Do).unwrap();
    f.write(&format!("a/{}0", running.prefix()), "unfinished");
    running.staging(&f.path("a")).unwrap();
    assert_eq!(f.journal.recover().unwrap(), recovered(0, 0));
    assert_eq!(f.files("a").len(), 1);
    // The system releases the lock when a process ends, however that happens.
    // Wine reports an error although it releases it, too.
    let _ = other.0.lock.unlock();
    assert_eq!(f.journal.recover().unwrap(), recovered(1, 0));
    assert!(f.files("a").is_empty());
}

#[test]
fn a_replacement_is_finished_when_the_old_file_is_in_the_recycle_bin() {
    let f = Fixture::new();
    f.write("b/source", "new");
    f.write("a/old", "old");
    f.write("a/kept", "old");
    let running = f.journal.begin(&user(), Step::Do).unwrap();
    running.staging(&f.path("a")).unwrap();
    for name in ["a/old", "a/kept"] {
        let recycled = Effect::Recycled {
            path: f.path(name),
            bin: PathBuf::new(),
        };
        running.announce(&[(recycled, None)]).unwrap();
        let through = f.write(&format!("a/{}{}", running.prefix(), &name[2..]), "new");
        let effect = f.moved("b/source", name, 3);
        running.announce(&[(effect, Some(through))]).unwrap();
    }
    fs::remove_file(f.path("a/old")).unwrap();
    drop(running);
    f.journal.recover().unwrap();
    assert_eq!(
        (f.read("a/old"), f.read("a/kept")),
        ("new".into(), "old".into())
    );
    assert_eq!(f.files("a"), ["kept", "old"]);
    // The original is still there, so it was a copy.
    assert_eq!(f.read("b/source"), "new");
    let left = f.left();
    assert!(matches!(&left[0], Effect::Recycled { path, .. } if *path == f.path("a/old")));
    let stamp = f.stamp(&f.path("a/old"));
    let path = f.path("a/old");
    assert_eq!(
        left[1..],
        [Effect::Created {
            path,
            source: Some(f.path("b/source")),
            stamp
        }]
    );
}

/// Two files exchange their names in three steps; the crash comes after each of them.
#[test]
fn a_crash_in_an_exchange_of_names_loses_neither_file() {
    for steps in 0..=3 {
        let f = Fixture::new();
        f.write("a/x", "first");
        f.write("a/y", "other");
        let running = f.journal.begin(&user(), Step::Do).unwrap();
        running.staging(&f.path("a")).unwrap();
        let through = f.path(&format!("a/{}0", running.prefix()));
        let first = (f.moved("a/x", "a/y", 5), Some(through.clone()));
        running.announce(&[first]).unwrap();
        running
            .announce(&[(f.moved("a/y", "a/x", 5), None)])
            .unwrap();
        let renames = [
            (f.path("a/x"), through.clone()),
            (f.path("a/y"), f.path("a/x")),
            (through, f.path("a/y")),
        ];
        for (from, to) in &renames[..steps] {
            fs::rename(from, to).unwrap();
        }
        drop(running);
        assert_eq!(f.journal.recover().unwrap(), recovered(1, 0));
        assert_eq!(f.files("a"), ["x", "y"]);
        // Identities tell the files apart although they have the same size.
        if cfg!(unix) {
            let exchanged = steps >= 2;
            assert_eq!(f.read("a/x") == "other", exchanged, "{steps}");
            assert_eq!(f.left().len(), if exchanged { 2 } else { 0 }, "{steps}");
        }
    }
}

/// Moving to another drive: copy, final name, deletion of the original.
#[test]
fn a_crash_while_moving_to_another_drive_keeps_the_file_and_tells_what_happened() {
    for steps in 0..=2 {
        let f = Fixture::new();
        let from = f.write("a/file", "data");
        let running = f.journal.begin(&user(), Step::Do).unwrap();
        running.staging(&f.path("b")).unwrap();
        let through = f.write(&format!("b/{}0", running.prefix()), "data");
        let moved = f.moved("a/file", "b/file", 4);
        running
            .announce(&[(moved.clone(), Some(through.clone()))])
            .unwrap();
        if steps > 0 {
            fs::rename(&through, f.path("b/file")).unwrap();
        }
        if steps > 1 {
            fs::remove_file(&from).unwrap();
        }
        drop(running);
        assert_eq!(f.journal.recover().unwrap(), recovered(1, 0));
        assert_eq!(f.files("a").len(), usize::from(steps < 2));
        assert_eq!(f.files("b").len(), usize::from(steps > 0));
        let left = f.left();
        match steps {
            0 => assert!(left.is_empty()),
            1 => assert!(matches!(left[..], [Effect::Created { .. }])),
            _ => assert_eq!(left, [moved]),
        }
    }
}

#[test]
fn a_file_that_is_only_under_its_temporary_name_is_never_deleted() {
    let f = Fixture::new();
    f.write("a/x", "only");
    let running = f.journal.begin(&user(), Step::Do).unwrap();
    running.staging(&f.path("a")).unwrap();
    // Announced without the temporary name, against the rules.
    running
        .announce(&[(f.moved("a/x", "a/y", 4), None)])
        .unwrap();
    let through = format!("{}0", running.prefix());
    fs::rename(f.path("a/x"), f.path("a").join(&through)).unwrap();
    drop(running);
    f.journal.recover().unwrap();
    if cfg!(unix) {
        assert_eq!(f.files("a"), [through]);
    }
}

#[test]
fn a_drive_that_is_not_connected_keeps_its_work_for_later() {
    let f = Fixture::new();
    let running = f.journal.begin(&user(), Step::Do).unwrap();
    running.staging(&f.path("a")).unwrap();
    let through = f.write(&format!("a/{}0", running.prefix()), "data");
    let effect = Effect::Created {
        source: None,
        path: f.path("a/file"),
        stamp: f.stamp(&through),
    };
    running.announce(&[(effect, Some(through))]).unwrap();
    drop(running);
    f.disk.gone.lock().unwrap().insert(f.disk.root.join("a"));
    assert_eq!(f.journal.recover().unwrap(), recovered(0, 1));
    f.journal.clear().unwrap();
    f.disk.gone.lock().unwrap().clear();
    assert_eq!(f.journal.recover().unwrap(), recovered(1, 0));
    assert_eq!(f.files("a"), ["file"]);
    assert_eq!(f.left().len(), 1);
}

/// One of two that were taken out of the way when the power failed. Windows deletes records
/// without items, and shows no items without records.
#[test]
fn items_beside_the_recycle_bin_go_back_as_soon_as_their_drive_is_there() {
    for has_record in [false, true] {
        let f = Fixture::new();
        let places = ["a/$Ritem", "b/$Ritem"].map(|path| f.write(path, "deleted"));
        let volume = f.disk.volume(&places[0]);
        let running = f.journal.begin(&user(), Step::Do).unwrap();
        let known = places.clone().map(|place| Aside {
            record: Some(format!("record of {}", place.display()).into()),
            place,
            volume,
        });
        running.set_aside(&known).unwrap();
        for place in &places {
            fs::rename(place, crate::room::aside(place)).unwrap();
        }
        if has_record {
            f.write("b/$Iitem", "the old one");
        }
        // Not without them.
        assert!(running.finish(End::Done, 0).is_err());
        f.disk.gone.lock().unwrap().insert(f.disk.root.join("a"));
        assert_eq!(f.journal.recover().unwrap(), recovered(0, 1));
        assert_eq!(f.files("b"), ["$Iitem", "$Ritem"]);
        let record = |place: &Path| format!("record of {}", place.display());
        if has_record {
            assert_eq!(f.read("b/$Iitem"), "the old one");
        } else {
            assert_eq!(f.read("b/$Iitem"), record(&places[1]));
        }
        f.disk.gone.lock().unwrap().clear();
        // Somebody took one of them meanwhile.
        fs::remove_file(f.path("b/$Iitem")).unwrap();
        fs::remove_file(f.path("b/$Ritem")).unwrap();
        assert_eq!(f.journal.recover().unwrap(), recovered(1, 0));
        assert_eq!(f.files("a"), ["$Iitem", "$Ritem"]);
        assert_eq!(f.read("a/$Iitem"), record(&places[0]));
        assert_eq!(f.files("b"), [""; 0]);
    }
}

/// Nobody starts the application again after connecting a drive.
#[test]
fn what_waits_for_a_drive_is_recovered_when_the_journal_is_used_again() {
    let f = Fixture::new();
    let running = f.journal.begin(&user(), Step::Do).unwrap();
    running.announce(&plain(&[f.created("a/new")])).unwrap();
    drop(running);
    fs::create_dir(f.path("a/new")).unwrap();
    let drive = f.disk.root.join("a");
    f.disk.gone.lock().unwrap().insert(drive);
    assert_eq!(f.journal.recover().unwrap(), recovered(0, 1));
    let entries = || f.journal.entries(&query(false)).unwrap().entries.len();
    let pause = || std::thread::sleep(Duration::from_millis(150));
    pause();
    f.journal.recover_waiting();
    assert_eq!(entries(), 0);
    f.disk.gone.lock().unwrap().clear();
    pause();
    f.journal.recover_waiting();
    assert_eq!(entries(), 1);
    assert_eq!(f.left().len(), 1);
}

#[test]
fn an_undo_that_a_crash_ended_counts_as_far_as_it_came() {
    let f = Fixture::new();
    f.run(
        Step::Do,
        &[f.moved("a/1", "a/2", 1), f.moved("b/1", "b/2", 1)],
    );
    f.write("a/2", "1");
    f.write("b/2", "1");
    let undo = f.journal.undoable().unwrap().unwrap();
    let running = f
        .journal
        .begin(&undo.summary, Step::Undo(undo.entry))
        .unwrap();
    let back = [f.moved("b/2", "b/1", 1), f.moved("a/2", "a/1", 1)];
    running.announce(&plain(&back)).unwrap();
    fs::rename(f.path("b/2"), f.path("b/1")).unwrap();
    drop(running);
    f.journal.recover().unwrap();
    assert_eq!(f.left(), [f.moved("a/1", "a/2", 1)]);
}

#[test]
fn an_undo_that_changed_nothing_does_not_come_before_later_changes() {
    let f = Fixture::new();
    let (first, _) = f.run(Step::Do, &[f.moved("a/1", "a/2", 0)]);
    let (second, _) = f.run(Step::Do, &[f.moved("b/1", "b/2", 0)]);
    let undo = Step::Undo(first.parse().unwrap());
    let running = f.journal.begin(&user(), undo).unwrap();
    running.finish(End::Failed, 0).unwrap();
    let next = f.journal.undoable().unwrap().unwrap();
    assert_eq!(next.entry.to_string(), second);
    // It can be tried again, and counts once it did something.
    let (_, can_undo) = f.run(undo, &[f.moved("a/2", "a/1", 0)]);
    assert!(!can_undo);
    let redo = f.journal.redoable().unwrap().unwrap();
    assert_eq!(redo.entry.to_string(), first);
}

#[test]
fn old_entries_expire_and_old_operations_that_still_run_stay() {
    let f = Fixture::new();
    let (old, _) = f.run(Step::Do, &[f.created("a/1")]);
    let (recent, _) = f.run(Step::Do, &[f.created("a/2")]);
    let running = f.journal.begin(&user(), Step::Do).unwrap();
    let days = |days: i64| now_ms() - days * 24 * 60 * 60 * 1000;
    for (entry, at) in [
        (old, days(3) - 1000),
        (recent.clone(), days(3) + 60_000),
        (running.entry().to_string(), days(9)),
    ] {
        let db = f.journal.0.lock();
        let entry: i64 = entry.parse().unwrap();
        db.execute(
            "UPDATE operations SET at_ms = ?2 WHERE id = ?1",
            [entry, at],
        )
        .unwrap();
    }
    f.journal.expire(3).unwrap();
    let ids = || -> Vec<String> {
        let entries = f.journal.entries(&query(false)).unwrap().entries;
        entries.into_iter().map(|entry| entry.id).collect()
    };
    assert_eq!(ids(), [recent]);
    running.finish(End::Done, 1).unwrap();
    assert_eq!(ids().len(), 2);
}

#[test]
fn an_error_with_one_operation_leaves_it_for_later_and_the_others_go_on() {
    let f = Fixture::new();
    let mut prefixes = vec![];
    for n in 0..3 {
        let running = f.journal.begin(&user(), Step::Do).unwrap();
        running.staging(&f.path("a")).unwrap();
        f.write(&format!("a/{}{n}", running.prefix()), "unfinished");
        prefixes.push(running.prefix().to_owned());
        if n == 2 {
            // Nothing can be written when it is dropped, either.
            let db = f.journal.0.lock();
            db.execute_batch(
                "CREATE TEMP TRIGGER full BEFORE UPDATE ON operations
                 BEGIN SELECT RAISE(ABORT, 'full'); END",
            )
            .unwrap();
        }
    }
    let fails = |condition: &str| {
        let db = f.journal.0.lock();
        db.execute_batch(&format!(
            "DROP TRIGGER temp.full; CREATE TEMP TRIGGER full BEFORE UPDATE OF state ON operations
             WHEN {condition} BEGIN SELECT RAISE(ABORT, 'full'); END"
        ))
        .unwrap();
    };
    assert_eq!(f.journal.recover().unwrap(), recovered(0, 0));
    assert_eq!(f.files("a").len(), 3);
    fails("old.id = 2");
    assert_eq!(f.journal.recover().unwrap(), recovered(2, 1));
    fails("0");
    assert_eq!(f.journal.recover().unwrap(), recovered(1, 0));
    assert!(f.files("a").is_empty());
}

#[test]
fn damaged_files_are_kept_apart_until_the_history_is_cleared() {
    let f = Fixture::new();
    let file = f.path("other.db");
    for text in ["first", "second"] {
        for part in ["", "-wal", "-shm"] {
            f.write(&format!("other.db{part}"), &format!("{text}{part}"));
        }
        store::set_aside(&file).unwrap();
        assert!(!f.files("").iter().any(|name| name.starts_with("other.db")));
    }
    for part in ["", "-wal", "-shm"] {
        assert_eq!(
            f.read(&format!("other.damaged{part}")),
            format!("first{part}")
        );
        assert_eq!(
            f.read(&format!("other.2.damaged{part}")),
            format!("second{part}")
        );
    }
    f.write("other.damaged.txt", "of the user");
    f.write("others.damaged", "of the user");
    let journal = Journal::open(&file, f.disk.clone()).unwrap();
    journal.clear().unwrap();
    let left = f
        .files("")
        .into_iter()
        .filter(|name| name.contains("damaged"));
    assert_eq!(
        left.collect::<Vec<_>>(),
        ["other.damaged.txt", "others.damaged"]
    );
}

#[test]
fn a_new_letter_case_is_recorded_only_when_the_item_has_it() {
    let f = Fixture::new();
    f.disk.folds.store(true, Ordering::Relaxed);
    for (number, renamed) in [false, true].into_iter().enumerate() {
        let (old, new) = (format!("a/name{number}"), format!("a/NAME{number}"));
        f.write(&old, "1");
        let running = f.journal.begin(&user(), Step::Do).unwrap();
        let change = f.moved(&old, &new, 1);
        running.announce(&[(change.clone(), None)]).unwrap();
        if renamed {
            fs::rename(f.path(&old), f.path(&new)).unwrap();
        }
        drop(running);
        assert_eq!(f.journal.recover().unwrap(), recovered(1, 0));
        let wanted = if renamed { vec![change] } else { vec![] };
        assert_eq!(f.left(), wanted, "{renamed}");
    }
}

#[test]
fn many_processes_can_create_the_file_at_the_same_moment() {
    let f = Fixture::new();
    for round in 0..20 {
        let file = f.path(&format!("new{round}.db"));
        std::thread::scope(|scope| {
            for _ in 0..6 {
                scope.spawn(|| Journal::open(&file, f.disk.clone()).unwrap());
            }
        });
    }
}

#[test]
fn a_change_cannot_be_undone_alone_when_its_old_folder_is_gone() {
    let f = Fixture::new();
    let (entry, _) = f.run(Step::Do, &[f.moved("a/d/x", "b/x", 0)]);
    let removed = Effect::FolderRemoved {
        path: f.path("a/d"),
        attributes: 0,
    };
    f.run(Step::Do, &[f.moved("a/d/y", "b/y", 0), removed]);
    let error = f.journal.undoable_entry(&entry).err().unwrap();
    assert_eq!(error.code, ErrorCode::Superseded);
}

/// A name that was free at the announcement holds the new item afterwards; one that was taken
/// does only when something else is there now.
#[test]
fn a_new_folder_is_told_from_one_that_was_there() {
    let f = Fixture::new();
    fs::create_dir(f.path("a/old")).unwrap();
    f.write("a/old/theirs", "theirs");
    let running = f.journal.begin(&user(), Step::Do).unwrap();
    let filled = |path: &str| Effect::Created {
        path: f.path(path),
        source: None,
        stamp: Stamp::default(),
    };
    let empty = |path: &str| Effect::Created {
        path: f.path(path),
        source: None,
        stamp: Stamp {
            items: 1,
            ..Stamp::default()
        },
    };
    let effects = [
        filled("a/old"),
        filled("a/new"),
        empty("a/old"),
        empty("a/empty"),
    ];
    running.announce(&plain(&effects)).unwrap();
    for new in ["a/new", "a/empty"] {
        fs::create_dir(f.path(new)).unwrap();
    }
    f.write("a/new/complete", "1");
    f.write(&format!("a/new/{}1.tmp", running.prefix()), "unfinished");
    drop(running);
    assert_eq!(f.journal.recover().unwrap(), recovered(1, 0));
    assert_eq!(f.files("a/new"), ["complete"]);
    let left = f.left();
    let paths: Vec<_> = left
        .iter()
        .map(|effect| touched(effect).next().unwrap().0.clone())
        .collect();
    assert_eq!(paths, [f.path("a/new"), f.path("a/empty")]);
}

/// The disk that recovery uses first may not be allowed to read what the operation changes.
#[test]
fn items_are_recognised_with_the_disk_of_the_operation() {
    let f = Fixture::new();
    f.write("a/file", "old");
    let helper = Arc::new(Plain {
        root: f.root.clone(),
        gone: Mutex::default(),
        folds: AtomicBool::new(false),
        limit: AtomicU64::new(u64::MAX),
    });
    f.disk.gone.lock().unwrap().insert(f.path("a"));
    let running = f.journal.begin_on(&user(), Step::Do, helper).unwrap();
    let recycled = Effect::Recycled {
        path: f.path("a/file"),
        bin: PathBuf::new(),
    };
    running.announce(&[(recycled.clone(), None)]).unwrap();
    fs::rename(f.path("a/file"), f.path("b/bin")).unwrap();
    f.write("a/file", "new");
    drop(running);
    f.disk.gone.lock().unwrap().clear();
    assert_eq!(f.journal.recover().unwrap(), recovered(1, 0));
    assert_eq!(f.left(), [recycled]);
}

/// While thousands of changes are written, others can begin and end their operations, and read.
#[test]
fn a_long_change_lets_others_write_in_between() {
    let place = crate::testing::Place::new();
    let journal = place.journal(place.disk());
    let changes: Vec<_> = (0..40_000)
        .map(|number| {
            let path = place.at(&format!("missing/{number}"));
            let to = path.with_extension("new");
            let stamp = Stamp::default();
            (
                Effect::Moved {
                    from: path,
                    to,
                    stamp,
                },
                None,
            )
        })
        .collect();
    let summary = OperationSummary {
        kind: OperationKind::Rename,
        origin: Origin::User,
        source: None,
        target: None,
        chosen_items: 1,
        sample: None,
        sample_kind: None,
    };
    let long = journal.begin(&summary, Step::Do).unwrap();
    let ids = long.announce(&changes).unwrap();
    let results: Vec<_> = ids.into_iter().zip(changes).collect();
    let results: Vec<_> = results
        .into_iter()
        .map(|(id, (e, _))| (id, Some(e)))
        .collect();
    // Small ones, so that speed does not matter.
    journal.limit(20, usize::MAX);
    let ended = AtomicBool::new(false);
    let others = std::thread::scope(|scope| {
        scope.spawn(|| {
            long.settle(&results).unwrap();
            ended.store(true, Ordering::Relaxed);
        });
        let mut others = 0;
        while !ended.load(Ordering::Relaxed) {
            let other = journal.begin(&summary, Step::Do).unwrap();
            other.finish(End::Done, 1).unwrap();
            assert!(journal.undoable().unwrap().is_none());
            others += 1;
        }
        others
    });
    // One waits for the other in turn: three times for each, and for one part each time.
    assert!(others >= 50, "{others}");
}

#[test]
fn a_part_of_a_change_ends_when_it_takes_long() {
    let place = crate::testing::Place::new();
    let journal = place.journal(place.disk());
    let items: Vec<u32> = (0..320).collect();
    let before = journal.writes_left();
    let (results, result) = journal.0.write_parts(&items, |_, item| {
        std::thread::sleep(Duration::from_millis(1));
        Ok(*item)
    });
    result.unwrap();
    assert_eq!(results, items);
    assert_eq!(before - journal.writes_left(), 5);
}
