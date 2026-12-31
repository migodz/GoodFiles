//! Tells the modules and the interface that a drive goes, so that they let go of it first.
//!
//! The same removal is seen twice: by the command that asks for it, and when Windows tells
//! of it. Everybody else gets each phase once.

use crate::native;
use gf_contracts::shell::{DriveRemoval, RemovalPhase};
use gf_runtime::Context;
use std::collections::HashMap;
use std::sync::mpsc::{Sender, channel};
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

/// For what modules do before their listener returns.
const PATIENCE: Duration = Duration::from_secs(1);

/// Who found out about a removal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    /// A command of this application, which also knows how it ends.
    Command,
    Windows,
}

#[derive(Default)]
pub struct Removals {
    drives: Mutex<Drives>,
    queue: Mutex<Option<Sender<Notice>>>,
}

/// One event, and what is told when all listeners have returned.
struct Notice(Context, DriveRemoval, Sender<()>);

impl Removals {
    /// Events arrive in the order of these calls. `Requested` returns when the drives are free,
    /// or after a second. Not for the window thread.
    pub fn tell(&self, context: &Context, letters: &[char], source: Source, phase: RemovalPhase) {
        let (done, wait) = channel();
        // Held until the events are in the queue, so that they cannot change places.
        let mut drives = self.drives.lock().unwrap_or_else(PoisonError::into_inner);
        for &letter in letters {
            if let Some(phase) = drives.enter(letter, source, phase) {
                let path = native::root(letter);
                let event = DriveRemoval { path, phase };
                self.send(Notice(context.clone(), event, done.clone()));
            }
        }
        drop((drives, done));
        if phase == RemovalPhase::Requested {
            let start = std::time::Instant::now();
            // Ends early when every notice, with its `done`, is gone.
            while wait
                .recv_timeout(PATIENCE.saturating_sub(start.elapsed()))
                .is_ok()
            {}
        }
    }

    /// Windows says that the drive is there, perhaps again.
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "used by the changes that follow")
    )]
    pub fn arrived(&self, letter: char) {
        let mut drives = self.drives.lock().unwrap_or_else(PoisonError::into_inner);
        drives.arrived(letter);
    }

    /// Windows says that a drive without an event of its own is gone.
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "used by the changes that follow")
    )]
    pub fn left(&self, letter: char) {
        let mut drives = self.drives.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(State::Gone { heard }) = drives.0.get_mut(&letter) {
            *heard = true;
        }
    }

    pub fn stop(&self) {
        let mut queue = self.queue.lock().unwrap_or_else(PoisonError::into_inner);
        *queue = None;
    }

    /// Listeners run on a thread of their own, because nothing keeps them from taking longer
    /// than they should.
    fn send(&self, notice: Notice) {
        let mut queue = self.queue.lock().unwrap_or_else(PoisonError::into_inner);
        let queue = queue.get_or_insert_with(|| {
            let (send, notices) = channel::<Notice>();
            std::thread::spawn(move || {
                for Notice(context, event, _done) in notices {
                    context.emit(event);
                }
            });
            send
        });
        let _ = queue.send(notice);
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum State {
    /// `gone` when Windows has already taken it away for the command, which is not done yet: a
    /// mounted image can appear once more before its file is let go.
    Leaving { by: Source, gone: bool },
    /// `heard` when Windows has told of it. Until then, what it says is older than the removal.
    Gone { heard: bool },
}

/// The drives that do not simply stay.
#[derive(Default)]
struct Drives(HashMap<char, State>);

impl Drives {
    /// What is news about the drive.
    fn enter(&mut self, letter: char, by: Source, phase: RemovalPhase) -> Option<RemovalPhase> {
        use State::{Gone, Leaving};
        let state = self.0.get(&letter).copied();
        let (next, news) = match (phase, state) {
            (RemovalPhase::Requested, Some(Leaving { .. })) => return None,
            (RemovalPhase::Requested, _) => (Some(Leaving { by, gone: false }), true),
            // The command failed, but the drive is not there.
            (
                RemovalPhase::Failed,
                Some(Leaving {
                    by: own,
                    gone: true,
                }),
            ) if own == by => {
                self.0.insert(letter, Gone { heard: true });
                return Some(RemovalPhase::Removed);
            }
            (RemovalPhase::Failed, Some(Leaving { by: own, .. })) if own == by => (None, true),
            // Windows may say so only after the command has asked again.
            (RemovalPhase::Failed, _) => return None,
            (RemovalPhase::Removed, Some(Gone { heard })) => {
                let heard = heard || by == Source::Windows;
                (Some(Gone { heard }), false)
            }
            // The command tells of it when it is done.
            (RemovalPhase::Removed, Some(Leaving { by: own, .. }))
                if own == Source::Command && by == Source::Windows =>
            {
                (
                    Some(Leaving {
                        by: own,
                        gone: true,
                    }),
                    false,
                )
            }
            (RemovalPhase::Removed, Some(Leaving { gone, .. })) => {
                let heard = gone || by == Source::Windows;
                (Some(Gone { heard }), true)
            }
            (RemovalPhase::Removed, None) => {
                let heard = by == Source::Windows;
                (Some(Gone { heard }), true)
            }
        };
        match next {
            Some(next) => self.0.insert(letter, next),
            None => self.0.remove(&letter),
        };
        news.then_some(phase)
    }

    fn arrived(&mut self, letter: char) {
        match self.0.get_mut(&letter) {
            Some(State::Leaving { gone, .. }) => *gone = false,
            Some(State::Gone { heard: true }) => {
                self.0.remove(&letter);
            }
            Some(State::Gone { heard: false }) | None => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::Events;
    use RemovalPhase::{Failed, Removed, Requested};
    use Source::{Command, Windows};
    use std::time::Instant;

    #[test]
    fn a_removal_seen_twice_is_told_once() {
        let mut drives = Drives::default();
        let mut enter = |source, phase| drives.enter('E', source, phase);
        // Windows refuses what the command asked for.
        assert_eq!(enter(Command, Requested), Some(Requested));
        assert_eq!(enter(Windows, Requested), None);
        assert_eq!(enter(Windows, Failed), None);
        assert_eq!(enter(Command, Failed), Some(Failed));
        assert_eq!(enter(Windows, Failed), None);
        // The second attempt succeeds. The command tells of it when it is done.
        assert_eq!(enter(Command, Requested), Some(Requested));
        assert_eq!(enter(Windows, Removed), None);
        assert_eq!(enter(Command, Removed), Some(Removed));
        assert_eq!(enter(Windows, Removed), None);
        // The letter belongs to a disc drive, which stays there and can be opened again.
        assert_eq!(enter(Windows, Requested), Some(Requested));
        assert_eq!(enter(Windows, Failed), Some(Failed));
        // Pulled out without a word.
        assert_eq!(enter(Windows, Removed), Some(Removed));
        assert_eq!(enter(Windows, Removed), None);
    }

    /// The disk of an image goes and comes back while the command lets go of the file.
    #[test]
    fn a_drive_that_appears_again_during_the_command_is_removed_once() {
        let mut drives = Drives::default();
        assert!(drives.enter('E', Command, Requested).is_some());
        assert_eq!(drives.enter('E', Windows, Removed), None);
        drives.arrived('E');
        assert_eq!(drives.enter('E', Command, Removed), Some(Removed));
        assert_eq!(drives.enter('E', Windows, Removed), None);
        // It really comes back.
        drives.arrived('E');
        assert_eq!(drives.enter('E', Windows, Removed), Some(Removed));
    }

    #[test]
    fn old_news_after_the_command_does_not_bring_the_drive_back() {
        let mut drives = Drives::default();
        assert!(drives.enter('E', Command, Requested).is_some());
        assert_eq!(drives.enter('E', Command, Removed), Some(Removed));
        drives.arrived('E');
        assert_eq!(drives.enter('E', Windows, Removed), None);
    }

    #[test]
    fn a_failed_command_without_a_drive_is_a_removal() {
        let mut drives = Drives::default();
        assert!(drives.enter('E', Command, Requested).is_some());
        assert_eq!(drives.enter('E', Windows, Removed), None);
        assert_eq!(drives.enter('E', Command, Failed), Some(Removed));
        // It came back in time.
        drives.arrived('E');
        assert!(drives.enter('E', Command, Requested).is_some());
        assert_eq!(drives.enter('E', Windows, Removed), None);
        drives.arrived('E');
        assert_eq!(drives.enter('E', Command, Failed), Some(Failed));
    }

    /// Nobody watches a network drive, and its letter can belong to another drive later.
    #[test]
    fn a_letter_can_go_again_after_a_drive_that_was_not_watched() {
        let events = Events::default();
        let runtime = events.runtime(|_| ());
        let removals = Removals::default();
        removals.tell(runtime.context(), &['E'], Command, Removed);
        removals.left('E');
        removals.arrived('E');
        removals.tell(runtime.context(), &['E'], Windows, Removed);
        removals.tell(runtime.context(), &['G'], Windows, Requested);
        let sent = events.removals();
        let paths: Vec<_> = sent.iter().map(|(_, event)| &event["path"]).collect();
        assert_eq!(paths, ["E:\\", "E:\\", "G:\\"]);
    }

    #[test]
    fn a_new_drive_with_the_same_letter_can_go_again() {
        let events = Events::default();
        let runtime = events.runtime(|_| ());
        let removals = Removals::default();
        for _ in 0..2 {
            removals.tell(runtime.context(), &['E', 'F'], Windows, Removed);
        }
        removals.arrived('E');
        removals.tell(runtime.context(), &['E', 'F'], Windows, Removed);
        // The last one is waited for, and with it all the others.
        removals.tell(runtime.context(), &['G'], Windows, Requested);
        let sent = events.removals();
        let paths: Vec<_> = sent.iter().map(|(_, event)| &event["path"]).collect();
        assert_eq!(paths, ["E:\\", "F:\\", "E:\\", "G:\\"]);
    }

    #[test]
    fn listeners_are_waited_for_but_not_forever() {
        for (work, least, most) in [(100, 100, 900), (1500, 1000, 1400)] {
            let events = Events::default();
            let runtime = events.runtime(move |builder| {
                builder.on::<DriveRemoval>(move |_, _| {
                    std::thread::sleep(Duration::from_millis(work));
                });
            });
            let start = Instant::now();
            Removals::default().tell(runtime.context(), &['E'], Command, Requested);
            let waited = start.elapsed().as_millis();
            assert!((least..most).contains(&waited), "{waited}");
        }
    }
}
