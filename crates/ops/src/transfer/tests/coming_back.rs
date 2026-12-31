//! What was copied, moved or arranged comes back completely when it is undone.

use crate::arrange::{Arrange, Relocation};
use crate::disk::faulty::Fault;
use crate::journal::Step;
use crate::testing::{Place, attempt, cancelled_at, reversal, side_by_side};
use crate::transfer::{Entry, Mode, Transfer};
use crate::work::{Tools, Work};
use gf_contracts::ErrorInfo;
use gf_contracts::ops::{Conflict, ConflictDecision, Resolution};
use gf_runtime::Result;
use std::collections::BTreeMap;
use std::io::ErrorKind;
use std::panic::catch_unwind;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// The same numbers for the same seed.
struct Dice(u64);

impl Dice {
    fn new(seed: u64) -> Self {
        Self(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1)
    }

    fn below(&mut self, end: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 32) as usize % end
    }

    fn of<T: Copy>(&mut self, items: &[T]) -> T {
        items[self.below(items.len())]
    }
}

/// The order in which files arrive depends on chance when there are several workers.
struct Transfers {
    mode: Mode,
    entries: Vec<Entry>,
    workers: usize,
}

impl Work for Transfers {
    fn run(&mut self, tools: &Tools<'_>) -> Result<Vec<ErrorInfo>> {
        let transfer = Transfer {
            workers: self.workers,
            ..Transfer::new(tools, self.mode)
        };
        let outcome = transfer.run(std::mem::take(&mut self.entries), vec![]);
        tools.control.check()?;
        let failures = outcome.failures.into_iter();
        Ok(failures.map(|failure| failure.error).collect())
    }
}

/// Set at the end, also when something panics.
struct Over<'a>(&'a AtomicBool);

impl Drop for Over<'_> {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Relaxed);
    }
}

/// Keeps both wherever the user is asked.
struct Answered(Box<dyn Work>);

impl Work for Answered {
    fn run(&mut self, tools: &Tools<'_>) -> Result<Vec<ErrorInfo>> {
        let over = AtomicBool::new(false);
        std::thread::scope(|scope| {
            scope.spawn(|| {
                while !over.load(Ordering::Relaxed) {
                    let keep = |open: Conflict| ConflictDecision {
                        conflict: open.id,
                        resolution: Resolution::KeepBoth,
                    };
                    let open: Vec<_> = tools.conflicts.open(9).into_iter().map(keep).collect();
                    let _ = tools.conflicts.decide(&open, None);
                    std::thread::sleep(Duration::from_millis(1));
                }
            });
            let _over = Over(&over);
            self.0.run(tools)
        })
    }
}

fn put(dice: &mut Dice) -> Place {
    let mut place = Place::new();
    place.drives = true;
    place.put(&["a/", "b/"]);
    for _ in 0..2 + dice.below(6) {
        let mut path = dice.of(&["a", "b"]).to_owned();
        for _ in 0..dice.below(3) {
            path = format!("{path}/{}", dice.of(&["d", "e"]));
        }
        path = format!("{path}/{}", dice.of(&["f", "g", "h"]));
        place.put(&[&path]);
    }
    place
}

/// Undoes everything after a restart. Returns what came of it when that is not nothing.
fn undo(place: &Place) -> Option<String> {
    let disk = place.disk();
    let journal = place.journal(disk.clone());
    let mut count = 0;
    while let Some(next) = journal.undoable().unwrap() {
        count += 1;
        if count > 5 {
            return Some(format!(
                "has no end, although nothing is wrong, {:#?}",
                next.effects
            ));
        }
        let effects = next.effects.clone();
        let (step, work) = reversal(next, false);
        let mut work = Answered(Box::new(work));
        let (result, _) = attempt(&mut work, &disk, &journal, step, None);
        if result != Ok(vec![]) {
            return Some(format!("{result:?} {effects:#?}"));
        }
    }
    None
}

/// Something random is done to random files, and is disturbed in a random way. Returns what is
/// wrong after it was undone.
fn once(seed: u64) -> Option<String> {
    let mut dice = Dice::new(seed);
    let place = put(&mut dice);
    let before = place.tree();
    let paths: Vec<String> = (before.keys())
        .map(|path| path.trim_end_matches('/').to_owned())
        .collect();
    let items: Vec<&String> = paths.iter().filter(|path| path.contains('/')).collect();
    let folders: Vec<&str> = (before.keys())
        .filter_map(|path| path.strip_suffix('/'))
        .collect();
    let rest = dice.of(&[
        Resolution::KeepBoth,
        Resolution::Replace,
        Resolution::Merge,
        Resolution::Skip,
    ]);
    let count = 1 + dice.below(3);
    let kind = dice.below(4);
    let mut pairs: Vec<(String, String)> = vec![];
    let folder = dice.of(&folders);
    for _ in 0..count {
        let from = dice.of(&items).clone();
        let name = from.rsplit('/').next().unwrap();
        let to = if kind < 2 {
            format!("{folder}/{name}")
        } else if dice.below(2) == 0 {
            dice.of(&items).clone()
        } else {
            format!("{}/{}", dice.of(&folders), dice.of(&["f", "g", "new"]))
        };
        if pairs.iter().all(|(other, _)| *other != from) {
            pairs.push((from, to));
        }
    }
    let merge = rest == Resolution::Merge;
    let rest = if merge { Resolution::KeepBoth } else { rest };
    let mode = dice.of(&[Mode::Move, Mode::Move, Mode::Copy]);
    let work: Box<dyn Work> = if kind < 2 {
        let entries = pairs.iter().map(|(from, to)| Entry {
            source: place.at(from),
            target: place.at(to),
            decision: merge.then_some(Resolution::Merge.into()),
        });
        Box::new(Transfers {
            workers: dice.of(&[1, 4]),
            mode,
            entries: entries.collect(),
        })
    } else {
        let moves = pairs.iter().map(|(from, to)| Relocation {
            from: place.at(from),
            to: place.at(to),
        });
        Box::new(Arrange::new(vec![], moves.collect(), false))
    };
    let mut work = Answered(work);
    let (at, mut trouble) = (1 + dice.below(40), dice.below(4));
    if kind < 2 && mode == Mode::Copy && trouble == 0 {
        // The names of copies that were finished right before can get lost then, while the
        // journal has them. The originals are there, so nothing waits for the disk.
        trouble = 1;
    }
    let fault = match trouble {
        0 => Fault::Crash,
        _ => Fault::Error(dice.of(&[ErrorKind::PermissionDenied, ErrorKind::StorageFull])),
    };
    let what = format!("{kind} {rest:?} {pairs:?} {at} {trouble} {before:#?}");
    let disk = match trouble {
        0 | 1 => place.failing(at, fault),
        _ => place.disk(),
    };
    let journal = place.journal(disk.clone());
    let rest = Some(rest);
    if trouble == 2 {
        let _ = cancelled_at(&mut work, &disk, &journal, Step::Do, rest, at);
    } else {
        let _ = attempt(&mut work, &disk, &journal, Step::Do, rest);
    }
    drop(journal);
    comes_back(&place, &before, &what)
}

/// `SEEDS=400-9000` tries others.
#[test]
fn whatever_happened_is_undone_completely() {
    let seeds = std::env::var("SEEDS").map_or(0..400, |seeds| {
        let (from, to) = seeds.split_once('-').unwrap();
        from.parse().unwrap()..to.parse().unwrap()
    });
    let bad = Mutex::new(vec![]);
    side_by_side(0..4u64, |part| {
        for seed in seeds.clone().filter(|seed| seed % 4 == part) {
            if let Some(what) = catch_unwind(|| once(seed)).unwrap_or(Some(String::new())) {
                bad.lock().unwrap().push(format!("{seed}: {what}"));
            }
        }
    });
    let bad = bad.into_inner().unwrap();
    assert!(bad.is_empty(), "{} are bad\n{}", bad.len(), bad.join("\n"));
}

/// Undoes everything, and tells what is wrong then.
fn comes_back(place: &Place, before: &BTreeMap<String, String>, what: &str) -> Option<String> {
    let after = place.tree();
    let result = undo(place);
    let now = place.tree();
    (result.is_some() || now != *before)
        .then(|| format!("{what}\nafter {after:#?}\nundone {now:#?}\n{result:?}"))
}

/// Items that are inside each other change places, and get other names than were wanted.
#[test]
fn arrangements_that_are_disturbed_anywhere_come_back() {
    type Case<'a> = (&'a [&'a str], &'a [(&'a str, &'a str)], Resolution);
    let cases: [Case<'_>; 4] = [
        // The item that waits gets a name like its old one.
        (
            &["a/d/e/f", "a/e/g", "a/g"],
            &[("a/d", "a/d/g"), ("a/e", "a/d")],
            Resolution::KeepBoth,
        ),
        // Something in the folder that becomes part of another one gets a new name with that.
        (
            &["a/d/e/f", "a/d/e/h", "a/d/h"],
            &[("a/d/e", "a/d"), ("a/d/e/h", "a/d/f")],
            Resolution::Replace,
        ),
        // Another folder that did not move is where one was that moved.
        (
            &["b/d/d/f", "b/d/e/f", "b/d/f"],
            &[("b/d/d", "b/d"), ("b/d/e", "b/d/e")],
            Resolution::Replace,
        ),
        // An item that has to wait goes with its folder first.
        (
            &["b/d/e/h"],
            &[("b/d/e", "b/d"), ("b/d/e/h", "b/d/e")],
            Resolution::Replace,
        ),
    ];
    for (files, moves, rest) in cases {
        for error in [None, Some(ErrorKind::PermissionDenied)] {
            let fault = error.map_or(Fault::Crash, Fault::Error);
            for at in 1.. {
                let place = Place::new();
                place.put(files);
                let before = place.tree();
                let moves = moves.iter().map(|(from, to)| Relocation {
                    from: place.at(from),
                    to: place.at(to),
                });
                let mut work = Arrange::new(vec![], moves.collect(), false);
                let disk = place.failing(at, fault);
                let journal = place.journal(disk.clone());
                let _ = attempt(&mut work, &disk, &journal, Step::Do, Some(rest));
                drop(journal);
                let what = format!("{files:?} {error:?} {at}");
                let bad = comes_back(&place, &before, &what);
                assert!(bad.is_none(), "{}", bad.unwrap());
                if !disk.reached() {
                    // Nothing was disturbed.
                    break;
                }
            }
        }
    }
}

/// Two folders of the same name from different places become one on another drive. Which of the
/// files with the same name keeps it depends on who is first, also when it is the one of the folder
/// that counts as moved as a whole.
#[test]
fn names_that_were_changed_in_a_moved_folder_come_back() {
    let mut renamed = 0;
    for round in 0..60 {
        let mut place = Place::new();
        place.drives = true;
        place.put(&["b/d/f", "b/d/g/x", "b/d/g/y", "b/c/d/f", "b/c/d/g", "a/"]);
        let before = place.tree();
        let entry = |from: &str| Entry {
            source: place.at(from),
            target: place.at("a/d"),
            decision: None,
        };
        let entries = vec![entry("b/d"), entry("b/c/d")];
        let mut work = Answered(Box::new(Transfers {
            mode: Mode::Move,
            entries,
            workers: 4,
        }));
        // The first file arrives late, or the second one does.
        let late = place.at(if round % 2 == 0 { "b/d/f" } else { "b/c/d/f" });
        let disk = Arc::into_inner(place.disk()).unwrap();
        let disk = Arc::new(disk.after_copy(move |source, _| {
            if source == late {
                std::thread::sleep(Duration::from_millis(15));
            }
        }));
        let journal = place.journal(disk.clone());
        let rest = Some(Resolution::Replace);
        let (result, _) = attempt(&mut work, &disk, &journal, Step::Do, rest);
        assert_eq!(result, Ok(vec![]));
        let after = place.tree();
        let other = after.get("a/d/f (2)").map(String::as_str);
        renamed += usize::from(other == Some("contents of b/d/f"));
        drop(journal);
        assert_eq!(undo(&place), None, "{after:#?}");
        assert_eq!(place.tree(), before, "{after:#?}");
        // And once more there and back.
        let journal = place.journal(disk.clone());
        let (step, mut work) = reversal(journal.redoable().unwrap().unwrap(), true);
        let (result, _) = attempt(&mut work, &disk, &journal, step, None);
        assert_eq!(result, Ok(vec![]));
        assert_eq!(place.tree(), after);
        drop(journal);
        assert_eq!(undo(&place), None, "{after:#?}");
        assert_eq!(place.tree(), before, "{after:#?}");
    }
    assert!(renamed > 0);
}
