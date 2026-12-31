//! The journal together with the transfer engine: the power fails at every step, on drives of
//! different kinds.

use super::Step;
use crate::arrange::{Arrange, Relocation};
use crate::disk::faulty::{Fault, Faulty};
use crate::disk::{Disk, Facts};
use crate::testing::{Place, Transferring, attempt, reversal, side_by_side};
use crate::transfer::{Entry, Mode};
use gf_contracts::ops::{JournalPart, JournalQuery, Resolution};
use gf_runtime::Result;
use std::ffi::OsString;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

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

/// A folder goes into another one, from which a file goes to the same path on its own. The user
/// leaves alone what is taken.
#[test]
fn a_crash_in_a_move_into_a_folder_that_is_moved_too_leaves_nothing_open() {
    let items = ["a/g/x", "b/y/g/f"];
    let targets = [("b/y", "b/y/g/f"), ("b/y/g", "b/y/g/f"), ("b/y", "b/f")];
    let crash = |((folder, file), rest, undoing): ((&str, &str), Resolution, bool)| {
        for step in 1.. {
            let mut place = Place::new();
            place.drives = true;
            place.put(&items);
            let (before, contents) = (place.tree(), place.contents());
            let entries = [("a/g", folder), ("b/y/g/f", file)].map(|(from, to)| Entry {
                source: place.at(from),
                target: place.at(to),
                decision: None,
            });
            let mut work = Transferring {
                mode: Mode::Move,
                entries: entries.into(),
            };
            let what = format!("{folder}, {file}, {rest:?}, undoing {undoing}, step {step}");
            if undoing {
                let (disk, rest) = (place.disk(), Some(rest));
                let journal = place.journal(disk.clone());
                let _ = attempt(&mut work, &disk, &journal, Step::Do, rest);
            }
            let disk = place.failing(step, Fault::Crash);
            let journal = place.journal_unrecovered(disk.clone());
            if undoing {
                let Some(next) = journal.undoable().unwrap() else {
                    // Everything was left alone.
                    break;
                };
                let (step, mut work) = reversal(next, false);
                let _ = attempt(&mut work, &disk, &journal, step, None);
            } else {
                let _ = attempt(&mut work, &disk, &journal, Step::Do, Some(rest));
            }
            drop(journal);
            let recovered = place.journal_unrecovered(place.disk()).recover().unwrap();
            let what = format!("{what}: {:#?}", place.tree());
            assert_eq!(recovered.waiting, 0, "{what}");
            assert_eq!(place.contents(), contents, "{what}");
            let hidden = place.tree().keys().any(|path| path.contains("~gf-"));
            assert!(!hidden, "{what}");
            place.undo(&what);
            assert_eq!(place.tree(), before, "{what}");
            if !disk.reached() {
                assert!(step > 5, "{what}");
                break;
            }
        }
    };
    let rests = [Resolution::Skip, Resolution::KeepBoth, Resolution::Replace];
    let all = targets.into_iter().flat_map(|target| {
        let ways = rests
            .into_iter()
            .flat_map(|rest| [(rest, false), (rest, true)]);
        ways.map(move |(rest, undoing)| (target, rest, undoing))
    });
    side_by_side(all, crash);
}

/// The names of files that were copied last are not on the drive yet when the power fails. Those
/// copies are gone, although the journal has them as done.
#[test]
fn copies_that_a_power_failure_took_back_do_not_count() {
    // What was copied is given its name after half a second at the latest.
    let slow = |from: &Path, _: &Path| {
        if from.ends_with("slow") {
            std::thread::sleep(Duration::from_millis(500));
        }
    };
    let crash = |(folders, ids): (bool, bool)| {
        let names = ["a/f/1", "a/f/slow", "a/g/1", "a/g/2"];
        let chosen = if folders { &["a/f", "a/g"] } else { &names[..] };
        let try_it = |at: usize| {
            let place = Place::new();
            place.put(&names);
            place.put(&["b/"]);
            let entries = chosen.iter().map(|name| Entry {
                source: place.at(name),
                target: place.at(&format!("b/{}", name[2..].replace('/', " "))),
                decision: None,
            });
            let mut work = Transferring {
                mode: Mode::Copy,
                entries: entries.collect(),
            };
            let before = place.tree();
            let disk = Faulty::new(place.real(), at, Fault::Crash);
            let disk = Arc::new(disk.quick().after_copy(slow));
            let seen = |disk| {
                Arc::new(Kind {
                    disk,
                    created: 0,
                    ids,
                })
            };
            let journal = place.journal_unrecovered(seen(disk.clone()));
            let _ = attempt(&mut work, &disk, &journal, Step::Do, None);
            drop(journal);
            if at == 0 {
                return disk.steps();
            }
            let journal = place.journal_unrecovered(seen(place.disk()));
            let recovered = journal.recover().unwrap();
            assert_eq!(recovered.waiting, 0);
            if recovered.finished == 0 {
                // The operation had ended before.
                return 0;
            }
            let after = place.tree();
            let what = format!("folders {folders}, ids {ids}, step {at}: {after:#?}");
            let hidden = after.keys().any(|path| path.contains("~gf-"));
            assert!(!hidden, "{what}");
            let query = JournalQuery {
                limit: 1,
                part: JournalPart::All,
                before: None,
            };
            let entries = journal.entries(&query).unwrap().entries;
            let items = entries.first().map_or(0, |entry| entry.items as usize);
            let new = after.keys().filter(|path| !before.contains_key(*path));
            let there = new.filter(|path| path[2..].trim_end_matches('/').find('/').is_none());
            assert_eq!(items, there.count(), "{what}");
            drop(journal);
            place.undo(&what);
            assert_eq!(place.tree(), before, "{what}");
            0
        };
        let steps = try_it(0);
        for at in steps - 20..=steps {
            try_it(at);
        }
    };
    side_by_side(
        [(false, true), (false, false), (true, true), (true, false)],
        crash,
    );
}
