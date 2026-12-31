//! The journal together with the transfer engine: the power fails at every step, on drives of
//! different kinds.

use super::Step;
use crate::arrange::{Arrange, Relocation};
use crate::disk::faulty::Fault;
use crate::disk::{Disk, Facts};
use crate::testing::{Place, Transferring, attempt, reversal, side_by_side};
use crate::transfer::{Entry, Mode};
use gf_contracts::ops::Resolution;
use gf_runtime::Result;
use std::ffi::OsString;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;

const SECOND: i64 = 10_000_000;

/// A drive as others see it: the clock of a server, items that were made long ago, and no
/// identities.
struct Kind<D> {
    disk: Arc<D>,
    created: i64,
    ids: bool,
}

impl<D: Disk> Kind<D> {
    fn seen(&self, facts: Facts) -> Facts {
        Facts {
            created: facts.created + self.created,
            id: facts.id.filter(|_| self.ids),
            ..facts
        }
    }
}

impl<D: Disk> Disk for Kind<D> {
    fn facts(&self, path: &Path) -> io::Result<Facts> {
        self.disk.facts(path).map(|facts| self.seen(facts))
    }
    fn list(&self, folder: &Path) -> io::Result<Vec<(OsString, Facts)>> {
        let items = self.disk.list(folder)?.into_iter();
        Ok(items
            .map(|(name, facts)| (name, self.seen(facts)))
            .collect())
    }
    fn create_folder(&self, path: &Path, like: Option<&Path>) -> io::Result<()> {
        self.disk.create_folder(path, like)
    }
    fn copy(&self, from: &Path, to: &Path, step: &mut dyn FnMut(u64) -> Result<()>) -> Result<()> {
        self.disk.copy(from, to, step)
    }
    fn flush(&self, files: &[&Path]) -> io::Result<()> {
        self.disk.flush(files)
    }
    fn same_contents(
        &self,
        a: &Path,
        b: &Path,
        step: &mut dyn FnMut(u64) -> Result<()>,
    ) -> Result<bool> {
        self.disk.same_contents(a, b, step)
    }
    fn rename(&self, from: &Path, to: &Path) -> io::Result<()> {
        self.disk.rename(from, to)
    }
    fn replace(&self, from: &Path, to: &Path) -> io::Result<()> {
        self.disk.replace(from, to)
    }
    fn finish_folder(&self, path: &Path, like: &Facts) -> io::Result<()> {
        self.disk.finish_folder(path, like)
    }
    fn set_attributes(&self, path: &Path, attributes: u32) -> io::Result<()> {
        self.disk.set_attributes(path, attributes)
    }
    fn remove_file(&self, path: &Path, expected: &Facts) -> Result<()> {
        self.disk.remove_file(path, expected)
    }
    fn remove_folder(&self, path: &Path) -> io::Result<()> {
        self.disk.remove_folder(path)
    }
    fn bin_limit(&self, path: &Path) -> Option<u64> {
        self.disk.bin_limit(path)
    }

    fn recycle(&self, path: &Path) -> Result<PathBuf> {
        self.disk.recycle(path)
    }
    fn recycled(&self, path: &Path, since: i64) -> io::Result<Option<PathBuf>> {
        self.disk.recycled(path, since)
    }
    fn unrecycle(&self, recycled: &Path, to: &Path) -> io::Result<()> {
        self.disk.unrecycle(recycled, to)
    }
}

/// `items` are pairs of source and target; those of a restore are recycled from the first.
struct Case {
    mode: Mode,
    drives: bool,
    files: &'static [&'static str],
    items: &'static [(&'static str, &'static str)],
}

const CASES: [Case; 3] = [
    Case {
        mode: Mode::Copy,
        drives: false,
        files: &["a/f/x", "a/f/sub/y", "a/one", "b/one"],
        items: &[("a/f", "b/f"), ("a/one", "b/one")],
    },
    Case {
        mode: Mode::Move,
        drives: true,
        files: &["a/f/x", "a/f/sub/y", "a/one", "b/one"],
        items: &[("a/f", "b/f"), ("a/one", "b/one")],
    },
    Case {
        mode: Mode::Restore,
        drives: false,
        files: &["a/f/x", "a/one", "a/two", "a/three"],
        items: &[("a/f", "a/f"), ("a/one", "a/one"), ("a/two", "a/2")],
    },
];

fn crash_at_each_step(case: &Case, created: i64, ids: bool) {
    let name = format!("{:?}, created {created}, ids {ids}", case.mode);
    for step in 1.. {
        let mut place = Place::new();
        place.drives = case.drives;
        place.put(case.files);
        let replaced = place.at("b/one");
        if replaced.exists() {
            // Without identities, size and date have to tell them apart.
            fs::write(replaced, "was there before").unwrap();
        }
        let ready = place.disk();
        let entries = case.items.iter().map(|(from, to)| {
            let mut source = place.at(from);
            if case.mode == Mode::Restore {
                source = ready.recycle(&source).unwrap();
            }
            Entry {
                source,
                target: place.at(to),
                decision: None,
            }
        });
        let mut work = Transferring {
            mode: case.mode,
            entries: entries.collect(),
        };
        let (before, contents) = (place.tree(), place.contents());
        let disk = place.failing(step, Fault::Crash);
        let seen = |disk| Arc::new(Kind { disk, created, ids });
        let journal = place.journal_unrecovered(seen(disk.clone()));
        let rest = Some(Resolution::Replace);
        let _ = attempt(&mut work, &disk, &journal, Step::Do, rest);
        drop(journal);

        drop(place.journal(seen(place.disk())));
        let what = format!("{name}, step {step}: {:#?}", place.tree());
        assert_eq!(place.contents(), contents, "{what}");
        let hidden = place.tree().keys().any(|path| path.contains("~gf-"));
        assert!(!hidden, "{what}");
        // Everything that happened is recorded.
        place.undo(&what);
        assert_eq!(place.tree(), before, "{what}");
        if !disk.reached() {
            assert!(step > 5, "{name}");
            break;
        }
    }
}

#[test]
fn after_a_crash_everything_is_recorded_whatever_the_drive_tells() {
    let created = [-86_400 * SECOND, -10 * SECOND, 10 * SECOND];
    let ways = created.map(|created| [(created, true), (created, false)]);
    let all = CASES
        .iter()
        .flat_map(|case| ways.into_iter().flatten().map(move |way| (case, way)));
    side_by_side(all, |(case, (created, ids))| {
        crash_at_each_step(case, created, ids);
    });
}

/// A long change is written in parts. Whichever of them is the last one before a power failure,
/// nothing is lost and everything can be undone.
#[test]
fn a_crash_between_the_parts_of_a_change_loses_nothing() {
    let files = [
        "a/1", "a/2", "a/3", "a/4", "a/5", "a/g/x", "a/g/y", "b/1", "c/",
    ];
    let moves = [
        // An exchange, a chain, and a folder with items that leave it and come into it.
        ("a/1", "a/2"),
        ("a/2", "a/1"),
        ("a/3", "a/4"),
        ("a/4", "a/5"),
        ("a/5", "new/5"),
        ("a/g", "c/g"),
        ("a/g/x", "a/3"),
        ("b/1", "c/g/1"),
    ];
    let crash = |part: usize, undoing: bool| {
        for writes in 1.. {
            let place = Place::new();
            place.put(&files);
            let (before, contents) = (place.tree(), place.contents());
            let disk = place.disk();
            let journal = place.journal_unrecovered(disk.clone());
            let relocations = moves.iter().map(|(from, to)| Relocation {
                from: place.at(from),
                to: place.at(to),
            });
            let folders = vec![place.at("new")];
            let mut work = Arrange::new(folders, relocations.collect(), false);
            if !undoing {
                journal.limit(part, writes);
            }
            let (result, _) = attempt(&mut work, &disk, &journal, Step::Do, None);
            if undoing {
                assert_eq!(result, Ok(vec![]));
                let next = journal.undoable().unwrap().unwrap();
                let step = Step::Undo(next.entry);
                let mut work = reversal(next, false).1;
                journal.limit(part, writes);
                let _ = attempt(&mut work, &disk, &journal, step, None);
            }
            let ended = journal.writes_left() > 0;
            drop(journal);

            let what = format!("parts of {part}, undoing {undoing}, after {writes}");
            drop(place.journal(place.disk()));
            assert_eq!(place.contents(), contents, "{what}");
            let hidden = place.tree().keys().any(|path| path.contains("~gf-"));
            assert!(!hidden, "{what}: {:#?}", place.tree());
            place.undo(&what);
            assert_eq!(place.tree(), before, "{what}");
            if ended {
                assert!(writes > 8, "{what}");
                break;
            }
        }
    };
    side_by_side(
        [(1, false), (1, true), (3, false), (3, true)],
        |(part, undoing)| {
            crash(part, undoing);
        },
    );
}
