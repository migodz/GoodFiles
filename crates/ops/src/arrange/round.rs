//! Carries out one plan.

mod crossing;

use super::plan::{Keys, Plan, Step};
use super::track::{Track, Tracking, join};
use super::{Decisions, List, Relocation, unfinished};
use crate::disk::{Disk, Facts};
use crate::effects::{Effect, Stamp};
use crate::names::{self, key};
use crate::paths::{failed, shown};
use crate::transfer::{Decision, Entry, Mode, Opened, Phase, Transfer};
use crate::work::Tools;
use crossing::Drives;
use gf_contracts::ops::Resolution;
use gf_contracts::{ErrorCode, ErrorInfo};
use gf_runtime::Result;
use std::collections::{HashMap, HashSet};
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

pub(super) struct Round<'a, 't> {
    tools: &'a Tools<'t>,
    list: &'a List,
    stuck: &'a HashSet<Vec<u16>>,
    decisions: &'a Decisions,
    track: &'a Track,
    verify: bool,
    /// Folders that are created were there before.
    reversing: bool,
    plan: Plan,
    moves: Vec<Move>,
    /// By event of the plan.
    events: Vec<Event>,
    /// Announced changes of folders, by event.
    folders: HashMap<usize, u64>,
    settled: Vec<(u64, Option<Effect>)>,
    /// Items that have to be flushed before they are settled.
    waited: Vec<(u64, PathBuf)>,
    /// Events by the keys of what leaves, see `know_leaving`.
    leaving: HashMap<Vec<u16>, usize>,
    /// Arrivals by the keys of the new paths, once an item is not where it was wanted.
    arriving: HashMap<Vec<u16>, usize>,
    /// Where these items are instead, by the event of their arrival.
    places: HashMap<usize, Goal>,
    /// How many items have a hidden name now.
    hidden: usize,
    /// When that was noticed during an exchange of names.
    cancelled: Option<Instant>,
    /// Why nothing more can be recorded.
    broken: Option<ErrorInfo>,
    done: Done,
}

/// What came of it.
#[derive(Default)]
pub(super) struct Done {
    pub failed: List,
    pub failed_entries: Vec<Entry>,
    pub opened: Vec<Opened>,
    pub errors: Vec<ErrorInfo>,
    /// Not tried, because something else failed before.
    pub blocked: List,
    pub blocked_errors: Vec<ErrorInfo>,
    /// For the transfer engine.
    pub entries: Vec<Entry>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Event {
    Open,
    Done,
    Failed(ErrorCode),
}

struct Move {
    to: Vec<u16>,
    /// `None` when the item could not be read.
    facts: Option<Facts>,
    /// Goes to another drive.
    crossing: bool,
    /// Announced and not settled.
    effect: Option<u64>,
    /// The hidden name that was announced.
    hidden: Option<PathBuf>,
    /// The name under which the item waits now.
    waits: Option<PathBuf>,
}

/// Where an item belongs, once it is known where the folders around it are.
#[derive(Clone)]
struct Goal {
    path: PathBuf,
    /// A folder around it waits for a decision about its own name, still under the old one.
    for_now: bool,
}

/// Why an item did not get to its place.
enum Cause {
    /// Something else has the name, and keeps it.
    Taken,
    /// An item before it in the plan did not move.
    Blocked(ErrorCode),
    Error(ErrorInfo),
}

impl<'a, 't> Round<'a, 't> {
    pub fn new(
        tools: &'a Tools<'t>,
        list: &'a List,
        stuck: &'a HashSet<Vec<u16>>,
        decisions: &'a Decisions,
        track: &'a Track,
        (verify, reversing): (bool, bool),
    ) -> Self {
        let path_key = |path: &PathBuf| key(path.as_os_str());
        let keys: Vec<Keys> = list
            .moves
            .iter()
            .map(|Relocation { from, to }| Keys {
                from: path_key(from),
                to: path_key(to),
            })
            .collect();
        let creates: Vec<_> = list
            .folders
            .iter()
            .map(|(path, _)| path_key(path))
            .collect();
        let removes: Vec<_> = list.removals.iter().map(path_key).collect();
        let mut drives = Drives {
            disk: tools.disk,
            new: keys.iter().map(|keys| &*keys.to).collect(),
            known: HashMap::new(),
        };
        drives.new.extend(creates.iter().map(Vec::as_slice));
        let mut errors = vec![];
        let moves: Vec<Move> = list
            .moves
            .iter()
            .enumerate()
            .map(|(index, Relocation { from, to })| {
                let facts = tools.disk.facts(from);
                let from_drive = facts.as_ref().ok().and_then(|f| f.id).map(|id| id.volume);
                let to_drive = to.parent().and_then(|folder| drives.of(folder));
                let differ = from_drive.zip(to_drive).is_some_and(|(a, b)| a != b);
                Move {
                    to: keys[index].to.clone(),
                    facts: facts
                        .map_err(|e| errors.push((index, failed(&e, from))))
                        .ok(),
                    crossing: differ,
                    effect: None,
                    hidden: None,
                    waits: None,
                }
            })
            .collect();
        let plan = Plan::new(&keys, &creates, &removes, |index| !moves[index].crossing);
        let events = vec![Event::Open; 2 * moves.len() + creates.len() + removes.len()];
        let mut round = Self {
            tools,
            list,
            stuck,
            decisions,
            track,
            verify,
            reversing,
            plan,
            moves,
            events,
            folders: HashMap::new(),
            settled: vec![],
            waited: vec![],
            leaving: HashMap::new(),
            arriving: HashMap::new(),
            places: HashMap::new(),
            hidden: 0,
            cancelled: None,
            broken: None,
            done: Done::default(),
        };
        for (index, error) in errors {
            round.fail(index, Cause::Error(error));
        }
        round
    }

    /// Fails when nothing could be recorded, or when it was cancelled.
    pub fn go(&mut self) -> Result<()> {
        let steps = std::mem::take(&mut self.plan.steps);
        self.announce(&steps)?;
        self.tools.watch.phase(Phase::Running);
        let mut result = Ok(());
        for step in steps {
            if let Some(error) = self.broken.take() {
                result = Err(error);
                break;
            }
            // An exchange of names is brought to its end, but a long one only for a moment once it
            // is cancelled.
            if self.hidden == 0 || self.has_waited_enough() {
                result = self.tools.control.check();
                if result.is_err() {
                    break;
                }
            }
            match step {
                Step::Go(index) => self.move_item(index),
                Step::Leave(index) => self.leave(index),
                Step::Arrive(index) => self.arrive(index),
                Step::Create(index) => self.create(index),
                Step::Remove(index) => self.remove(index),
            }
            self.tools.watch.together(self.hidden > 0);
        }
        // Items that wait when it was cancelled. Where the old name is taken by now, they get one
        // like it.
        for index in 0..self.moves.len() {
            if self.moves[index].waits.is_some() {
                self.put_back(index, Cause::Blocked(ErrorCode::Cancelled));
            }
        }
        self.tools.watch.together(false);
        result
    }

    /// Whether it was cancelled some time ago.
    fn has_waited_enough(&mut self) -> bool {
        self.tools.control.is_cancelled()
            && self.cancelled.get_or_insert_with(Instant::now).elapsed() >= EXCHANGE
    }

    /// Settles everything that was announced.
    pub fn finish(mut self) -> Done {
        if !self.waited.is_empty() {
            // Should the new names get lost, the items would be hidden again. A folder that is
            // in use cannot be flushed; the recovery after a crash finds it all the same.
            let mut items: Vec<&Path> = self.waited.iter().map(|(_, path)| &**path).collect();
            if items.len() > FLUSHED {
                // A drive keeps the order of its own changes, so the last one brings all others.
                let last: HashMap<u64, &Path> = self
                    .waited
                    .iter()
                    .map(|(volume, path)| (*volume, &**path))
                    .collect();
                items = last.into_values().collect();
            }
            if self.tools.disk.flush(&items).is_err() {
                for item in items {
                    let _ = self.tools.disk.flush(&[item]);
                }
            }
        }
        // What was not tried, because it was cancelled or could not be recorded.
        for (index, relocation) in self.list.moves.iter().enumerate() {
            if self.events[self.plan.leave(index)] == Event::Open {
                self.done.failed.moves.push(relocation.clone());
            }
        }
        for (index, folder) in self.list.folders.iter().enumerate() {
            if self.events[self.plan.create(index)] == Event::Open {
                self.done.failed.folders.push(folder.clone());
            }
        }
        for (index, path) in self.list.removals.iter().enumerate() {
            if self.events[self.plan.remove(index)] == Event::Open {
                self.done.failed.removals.push(path.clone());
            }
        }
        let moves = self.moves.iter_mut().filter(|item| item.waits.is_none());
        let rest = moves.filter_map(|item| item.effect.take());
        self.settled.extend(rest.map(|effect| (effect, None)));
        self.settled
            .extend(self.folders.drain().map(|(_, effect)| (effect, None)));
        if !self.settled.is_empty() {
            // The disk is changed already. What is not settled now is after a restart.
            let settled = self.track.settle_round(&self.settled);
            let _ = self.tools.recorder.settle(&settled);
        }
        self.track.end_round();
        self.done
    }

    fn announce(&mut self, steps: &[Step]) -> Result<()> {
        if steps.iter().any(|step| matches!(step, Step::Leave(_))) {
            self.know_leaving();
        }
        let mut changes = vec![];
        let mut events = vec![];
        let mut folders = HashSet::new();
        for step in steps {
            let (event, change, through) = match *step {
                Step::Go(index) | Step::Leave(index) => {
                    let item = &self.moves[index];
                    let Some(facts) = item.facts.filter(|_| !item.crossing) else {
                        continue;
                    };
                    let Relocation { from, to } = &self.list.moves[index];
                    let mut through = None;
                    if matches!(step, Step::Leave(_)) {
                        let folder = outside(from, &self.leaving);
                        let name = names::waiting(
                            self.tools.recorder.prefix(),
                            index,
                            from.file_name().unwrap_or_default(),
                        );
                        through = Some(folder.join(name));
                        folders.insert(folder);
                    } else if from == to {
                        continue;
                    }
                    let change = Effect::Moved {
                        from: from.clone(),
                        to: to.clone(),
                        stamp: Stamp::of(Path::new(""), &facts),
                    };
                    (index, change, through)
                }
                Step::Create(index) => {
                    let event = self.plan.create(index);
                    (event, new_folder(&self.list.folders[index].0), None)
                }
                Step::Remove(index) => {
                    let path = self.list.removals[index].clone();
                    let attributes = self.tools.disk.facts(&path).map_or(0, |f| f.attributes);
                    let change = Effect::FolderRemoved { path, attributes };
                    (self.plan.remove(index), change, None)
                }
                Step::Arrive(_) => continue,
            };
            events.push(event);
            changes.push((change, through));
        }
        if changes.is_empty() {
            return Ok(());
        }
        for folder in folders {
            self.tools.recorder.staging(&folder)?;
        }
        let ids = self.tools.recorder.announce(&changes)?;
        if ids.len() != changes.len() {
            return Err(ErrorCode::Internal.into());
        }
        for ((event, id), (_, through)) in events.into_iter().zip(ids).zip(changes) {
            if let Some(item) = self.moves.get_mut(event) {
                item.effect = Some(id);
                item.hidden = through;
            } else {
                self.folders.insert(event, id);
            }
        }
        Ok(())
    }

    fn move_item(&mut self, index: usize) {
        let from = &self.list.moves[index].from;
        self.tools.watch.current(from);
        if self.moves[index].facts.is_none() {
            return;
        }
        if let Some(cause) = self.blocked(index) {
            return self.fail(index, cause);
        }
        if self.is_left_out(index) {
            return self.fail(index, Cause::Taken);
        }
        let goal = self.goal(index);
        if *from == goal.path {
            self.settle(index, None);
            return self.arrived(index, goal);
        }
        if self.moves[index].crossing {
            if goal.for_now {
                // Copying everything twice helps nobody.
                return self.fail(index, Cause::Blocked(ErrorCode::AlreadyExists));
            }
            if self.plan.is_last(index) {
                // Together with the others that nobody waits for.
                self.hand_over(from.clone(), goal.path);
                return self.set(index, Event::Done);
            }
            return self.transfer(index, from, &goal.path);
        }
        if self.moves[index].effect.is_none()
            && let Err(error) = self.announce_one(index, &goal.path)
        {
            return self.fail(index, Cause::Error(error));
        }
        match self.tools.disk.rename(from, &goal.path) {
            Ok(()) => {
                self.tools.watch.moved(from, &goal.path);
                self.keep(index, &goal);
                self.arrived(index, goal);
            }
            Err(e) if e.kind() == ErrorKind::CrossesDevices && !goal.for_now => {
                self.settle(index, None);
                self.transfer(index, from, &goal.path);
            }
            Err(e) => match self.cause(from, from, &goal.path, &e) {
                Cause::Taken => {
                    self.settle(index, None);
                    self.ask(index, from.clone(), goal.path);
                }
                cause => self.fail(index, cause),
            },
        }
    }

    fn announce_one(&mut self, index: usize, to: &Path) -> Result<()> {
        let ids = self
            .tools
            .recorder
            .announce(&[(self.moved(index, to), None)])?;
        self.moves[index].effect = ids.first().copied();
        Ok(())
    }

    /// The item gets a name that nobody else wants.
    fn leave(&mut self, index: usize) {
        let from = &self.list.moves[index].from;
        self.tools.watch.current(from);
        if self.moves[index].facts.is_none() {
            return;
        }
        let leave = self.plan.leave(index);
        if let Some(code) = self.failed_before(leave) {
            return self.fail(index, Cause::Blocked(code));
        }
        if self.is_left_out(index) {
            return self.fail(index, Cause::Taken);
        }
        let result = match self.moves[index].hidden.take() {
            Some(hidden) => {
                let renamed = self.tools.disk.rename(from, &hidden);
                renamed.map(|()| hidden).map_err(|e| failed(&e, from))
            }
            None => self.leave_visibly(index, from),
        };
        match result {
            Ok(name) => {
                if self.moves[index].crossing {
                    self.track_at(index, &name);
                    self.tools.watch.moved(from, &name);
                } else {
                    self.hidden += 1;
                }
                self.moves[index].waits = Some(name);
                self.events[leave] = Event::Done;
            }
            Err(error) => self.fail(index, Cause::Error(error)),
        }
    }

    fn arrive(&mut self, index: usize) {
        let from = &self.list.moves[index].from;
        let Some(waits) = self.moves[index].waits.clone() else {
            return;
        };
        if let Some(cause) = self.blocked(index) {
            return self.put_back(index, cause);
        }
        let goal = self.goal(index);
        if self.moves[index].crossing {
            if goal.for_now {
                return self.put_back(index, Cause::Blocked(ErrorCode::AlreadyExists));
            }
            self.moves[index].waits = None;
            return self.transfer(index, &waits, &goal.path);
        }
        match self.tools.disk.rename(&waits, &goal.path) {
            Ok(()) => {
                self.shown_again(index, &goal.path);
                if *from == goal.path && self.home(from).as_ref() == Some(from) {
                    // It never left, as far as anybody can tell.
                    self.settle(index, None);
                } else {
                    self.tools.watch.moved(from, &goal.path);
                    self.keep(index, &goal);
                }
                self.arrived(index, goal);
            }
            Err(e) if e.kind() == ErrorKind::CrossesDevices && !goal.for_now => {
                // A folder above is a link to another drive. Copying can take long.
                if let Some(now) = self.show(index, &waits, &goal.path) {
                    self.transfer(index, &now, &goal.path);
                }
            }
            Err(e) => {
                let cause = self.cause(from, &waits, &goal.path, &e);
                self.put_back(index, cause);
            }
        }
    }

    fn shown_again(&mut self, index: usize, path: &Path) {
        self.moves[index].waits = None;
        self.hidden -= 1;
        let id = self.moves[index].facts.and_then(|facts| facts.id);
        let volume = id.map_or(0, |id| id.volume);
        self.waited.push((volume, path.to_owned()));
    }

    /// The item is where it belongs, as far as the folders around it are.
    fn arrived(&mut self, index: usize, goal: Goal) {
        if self.moves[index]
            .facts
            .is_some_and(|facts| facts.is_folder())
        {
            self.track.came(&self.list.moves[index].from, &goal.path);
        }
        self.succeed(index);
        if goal.path != self.list.moves[index].to {
            self.place(self.plan.arrive(index), goal);
        }
    }

    /// Notes that something, mostly a folder, is not where it was wanted. What was announced to
    /// come into it is announced again, with the place that it really gets.
    fn place(&mut self, event: usize, place: Goal) {
        self.places.insert(event, place);
        let mut changes = vec![];
        let mut events = vec![];
        let waiting: Vec<usize> = self.plan.after(event).collect();
        for event in waiting {
            if self.events[event] != Event::Open {
                continue;
            }
            if let Some(index) = event.checked_sub(self.moves.len())
                && index < self.moves.len()
            {
                let goal = self.goal(index).path;
                let relocation = &self.list.moves[index];
                if self.moves[index].effect.is_some()
                    && goal != relocation.to
                    && goal != relocation.from
                {
                    let through = self.moves[index].waits.clone();
                    changes.push((self.moved(index, &goal), through));
                    events.push((event, relocation.to.clone()));
                }
            } else if let Some((path, _)) = self
                .list
                .folders
                .get(event.wrapping_sub(self.plan.create(0)))
            {
                changes.push((new_folder(&self.within(path).path), None));
                events.push((event, path.clone()));
            }
        }
        if changes.is_empty() {
            return;
        }
        match self.tools.recorder.announce(&changes) {
            Ok(ids) => {
                for ((event, before), id) in events.into_iter().zip(ids) {
                    let index = event - self.moves.len();
                    let earlier = match self.moves.get_mut(index) {
                        Some(item) => item.effect.replace(id),
                        None => self.folders.insert(event, id),
                    };
                    if let Some(earlier) = earlier {
                        self.track.instead(id, earlier, before);
                    }
                }
            }
            Err(error) => self.broken = Some(error),
        }
    }

    /// Notes that an item arrived, for good or with a folder that goes somewhere else.
    fn keep(&mut self, index: usize, goal: &Goal) {
        if goal.for_now {
            self.track_at(index, &goal.path);
        } else {
            self.settle(index, Some(goal.path.clone()));
        }
    }

    /// The effect stays open until it is clear what becomes of the item.
    fn track_at(&mut self, index: usize, now: &Path) {
        let id = self.moves[index].effect.take();
        let results = self.track.add(id, self.moved(index, now));
        self.settled.extend(results);
    }

    /// Where an item belongs now.
    fn goal(&mut self, index: usize) -> Goal {
        let to = &self.list.moves[index].to;
        self.within(to)
    }

    /// Translates a new path when a folder in it is not where it was wanted.
    fn within(&mut self, to: &Path) -> Goal {
        if !self.places.is_empty() {
            if self.arriving.is_empty() {
                let moves = self.list.moves.iter().map(|relocation| &relocation.to);
                let moves = moves.zip((0..).map(|index| self.plan.arrive(index)));
                let folders = self.list.folders.iter().map(|(path, _)| path);
                let all = moves.chain(folders.zip((0..).map(|index| self.plan.create(index))));
                self.arriving = all
                    .map(|(path, event)| (key(path.as_os_str()), event))
                    .collect();
            }
            let own = key(to.as_os_str());
            let folders = names::folders(&own).zip(to.ancestors().skip(1));
            let mut arriving =
                folders.filter_map(|(key, path)| Some((*self.arriving.get(key)?, path)));
            // The innermost one knows where the others are.
            if let Some((event, folder)) = arriving.next()
                && let Some(place) = self.places.get(&event)
                && let Ok(below) = to.strip_prefix(folder)
            {
                return Goal {
                    path: place.path.join(below),
                    ..*place
                };
            }
        }
        Goal {
            path: to.to_owned(),
            for_now: false,
        }
    }

    /// Ends the waiting of an item that cannot arrive.
    fn put_back(&mut self, index: usize, cause: Cause) {
        let Relocation { from, to } = &self.list.moves[index];
        let Some(waits) = self.moves[index].waits.clone() else {
            return;
        };
        let Some(now) = self.show(index, &waits, to) else {
            return;
        };
        let goal = self.goal(index);
        if now == goal.path && !matches!(cause, Cause::Blocked(_)) {
            // The trouble was over in the meantime.
            self.moves[index].effect = self.track.take(&now);
            self.keep(index, &goal);
            return self.arrived(index, goal);
        }
        if let Cause::Taken = cause {
            return self.ask(index, now, goal.path);
        }
        if now == *from {
            return self.fail(index, cause);
        }
        // The next attempt starts from there.
        self.done.failed.moves.push(Relocation {
            from: now,
            to: to.clone(),
        });
        let error = match cause {
            Cause::Error(error) => error,
            Cause::Taken => ErrorInfo::new(ErrorCode::AlreadyExists).at(shown(to)),
            Cause::Blocked(code) => ErrorInfo::new(code).at(shown(from)),
        };
        self.done.errors.push(error);
        self.tools.control.finished_item();
        self.set(index, Event::Failed(ErrorCode::AlreadyExists));
    }

    /// Gives an item that waits a name that the user knows: its old one, in the folder in which
    /// it was, wherever that is now, or one like it. Returns its path.
    fn show(&mut self, index: usize, waits: &Path, to: &Path) -> Option<PathBuf> {
        let from = &self.list.moves[index].from;
        let disk = self.tools.disk;
        let home = self.home(from);
        let is_home = home.as_ref() == Some(from);
        let back = home.filter(|home| disk.rename(waits, home).is_ok());
        if self.moves[index].crossing {
            // Has a proper name already.
            self.moves[index].waits = None;
            let Some(back) = back else {
                return Some(waits.to_owned());
            };
            let id = self.track.take(waits);
            self.moves[index].effect = id;
            self.tools.watch.moved(waits, &back);
            if is_home {
                self.settle(index, None);
            } else {
                self.track_at(index, &back);
            }
            return Some(back);
        }
        let beside = waits.with_file_name(from.file_name().unwrap_or_default());
        let now = back.or_else(|| {
            let places = self.home(from).into_iter().chain([beside, to.to_owned()]);
            let places: Vec<PathBuf> = places.collect();
            let mut places = places.iter();
            places.find_map(|place| self.show_near(index, waits, place).ok())
        });
        let Some(now) = now else {
            // The disk does not answer. The recovery finds the item, because its effect stays
            // unsettled.
            self.hidden -= 1;
            self.moves[index].waits = None;
            self.moves[index].effect = None;
            let error = ErrorInfo::new(ErrorCode::Internal).at(shown(waits));
            self.done.errors.push(error);
            self.tools.control.finished_item();
            self.set(index, Event::Failed(ErrorCode::Internal));
            return None;
        };
        self.shown_again(index, &now);
        if now == *from && is_home {
            self.settle(index, None);
        } else {
            self.tools.watch.moved(from, &now);
            self.track_at(index, &now);
        }
        Some(now)
    }

    /// Gives an item that waits the name `to`, or the next free one when that is taken. Each is
    /// announced, because after a crash nothing else would tell where the item came from.
    fn show_near(&mut self, index: usize, waits: &Path, to: &Path) -> io::Result<PathBuf> {
        let disk = self.tools.disk;
        let name = to.file_name().unwrap_or_default();
        let folder = disk.facts(waits)?.is_folder();
        let others = (2..1000).map(|n| to.with_file_name(names::numbered(name, folder, n)));
        for to in std::iter::once(to.to_owned()).chain(others) {
            if disk.facts(&to).is_ok() {
                continue;
            }
            let change = (self.moved(index, &to), Some(waits.to_owned()));
            // Without a record it still must not stay hidden.
            if let Ok(ids) = self.tools.recorder.announce(&[change])
                && let Some(id) = ids.first()
                && let Some(earlier) = self.moves[index].effect.replace(*id)
            {
                let before = self.list.moves[index].to.clone();
                self.track.instead(*id, earlier, before);
            }
            match disk.rename(waits, &to) {
                Ok(()) => return Ok(to),
                Err(error) if error.kind() == ErrorKind::AlreadyExists => {}
                Err(error) => return Err(error),
            }
        }
        Err(ErrorKind::AlreadyExists.into())
    }

    /// Where an old path leads now. `None` when its folder waits itself, or was deleted.
    fn home(&mut self, from: &Path) -> Option<PathBuf> {
        self.know_leaving();
        let own = key(from.as_os_str());
        let folders = names::folders(&own).zip(from.ancestors().skip(1));
        let mut left = folders.filter_map(|(key, path)| Some((*self.leaving.get(key)?, path)));
        // The innermost folder that left.
        let left = left.find(|(event, _)| self.events[*event] == Event::Done);
        let Some((event, folder)) = left else {
            return Some(from.to_owned());
        };
        let relocation = self.list.moves.get(event)?;
        if self.events[self.plan.arrive(event)] != Event::Done {
            return None;
        }
        let now = match self.places.get(&self.plan.arrive(event)) {
            Some(place) => &place.path,
            None => &relocation.to,
        };
        Some(now.join(from.strip_prefix(folder).ok()?))
    }

    /// Only few plans need these.
    fn know_leaving(&mut self) {
        if self.leaving.is_empty() {
            let moves = self.list.moves.iter().map(|relocation| &relocation.from);
            let moves = moves.zip((0..).map(|index| self.plan.leave(index)));
            let removals = self.list.removals.iter();
            let all = moves.chain(removals.zip((0..).map(|index| self.plan.remove(index))));
            self.leaving = all
                .map(|(path, event)| (key(path.as_os_str()), event))
                .collect();
        }
    }

    fn create(&mut self, index: usize) {
        let (wanted, attributes) = &self.list.folders[index];
        let event = self.plan.create(index);
        let goal = self.within(wanted);
        let path = &goal.path;
        let disk = self.tools.disk;
        let effect = self.folders.remove(&event);
        let mut result = None;
        if let Some(code) = self.failed_before(event) {
            self.events[event] = Event::Failed(code);
            self.done
                .blocked
                .folders
                .push((wanted.clone(), *attributes));
            let error = ErrorInfo::new(code).at(shown(path));
            self.done.blocked_errors.push(error);
        } else {
            self.events[event] = Event::Done;
            match disk.create_folder(path, None) {
                Ok(()) => {
                    // Shows in the folder's icon at most, so a failure does not matter.
                    if attributes & !DIRECTORY != 0 {
                        let _ = disk.set_attributes(path, *attributes);
                    }
                    if self.reversing {
                        self.tools.watch.restored(path, path, None);
                    } else {
                        self.tools.watch.created(path);
                    }
                    result = Some(new_folder(path));
                }
                Err(e)
                    if e.kind() == ErrorKind::AlreadyExists
                        && disk.facts(path).is_ok_and(|facts| facts.is_folder()) => {}
                Err(e) => {
                    let error = failed(&e, path);
                    self.events[event] = Event::Failed(error.code);
                    self.done.errors.push(error);
                    self.done.failed.folders.push((wanted.clone(), *attributes));
                }
            }
            self.tools.control.finished_item();
            if path != wanted {
                self.place(event, goal.clone());
            }
        }
        match (effect, result) {
            (Some(id), Some(effect)) if goal.for_now => {
                self.settled.extend(self.track.add(Some(id), effect));
            }
            (Some(id), result) => self.settled.push((id, result)),
            (None, _) => {}
        }
    }

    fn remove(&mut self, index: usize) {
        let path = &self.list.removals[index];
        let event = self.plan.remove(index);
        let effect = self.folders.remove(&event);
        let mut result = None;
        if let Some(code) = self.failed_before(event) {
            // It is not empty, and that was said about what is in it.
            self.events[event] = Event::Failed(code);
            self.done.blocked.removals.push(path.clone());
        } else {
            self.events[event] = Event::Done;
            let attributes = self.tools.disk.facts(path).map_or(0, |f| f.attributes);
            match self.tools.disk.remove_folder(path) {
                Ok(()) => {
                    self.tools.watch.removed(path);
                    result = Some(Effect::FolderRemoved {
                        path: path.clone(),
                        attributes,
                    });
                }
                Err(e) if e.kind() == ErrorKind::NotFound => {}
                Err(e) => {
                    let mut error = failed(&e, path);
                    if e.kind() == ErrorKind::DirectoryNotEmpty {
                        error.code = ErrorCode::Changed;
                    }
                    self.events[event] = Event::Failed(error.code);
                    self.done.errors.push(error);
                    self.done.failed.removals.push(path.clone());
                }
            }
            self.tools.control.finished_item();
        }
        self.settled.extend(effect.map(|effect| (effect, result)));
    }

    /// The code of an earlier event that failed and that this one needs.
    fn failed_before(&self, event: usize) -> Option<ErrorCode> {
        self.plan.before(event).find_map(|before| {
            let Event::Failed(code) = self.events[before] else {
                return None;
            };
            // An item that did not leave has the name; a folder that did not arrive is missing
            // for the same reason.
            let leaves = before < self.moves.len();
            Some(if leaves {
                ErrorCode::AlreadyExists
            } else {
                code
            })
        })
    }

    fn blocked(&self, index: usize) -> Option<Cause> {
        let stuck = self.stuck.contains(&self.moves[index].to);
        stuck
            .then_some(ErrorCode::AlreadyExists)
            .or_else(|| self.failed_before(self.plan.leave(index)))
            .or_else(|| self.failed_before(self.plan.arrive(index)))
            .map(Cause::Blocked)
    }

    /// `now` is where the item is, under a name that says nothing to the user.
    fn cause(&self, from: &Path, now: &Path, to: &Path, error: &io::Error) -> Cause {
        if error.kind() == ErrorKind::NotFound && self.tools.disk.facts(now).is_ok() {
            // The folder that the item should come into is missing.
            Cause::Error(failed(error, to))
        } else if error.kind() != ErrorKind::AlreadyExists {
            Cause::Error(failed(error, from))
        } else {
            Cause::Taken
        }
    }

    /// The item is where it was.
    fn fail(&mut self, index: usize, cause: Cause) {
        self.settle(index, None);
        let relocation = self.list.moves[index].clone();
        let code = match cause {
            Cause::Taken => {
                return self.ask(index, relocation.from, relocation.to);
            }
            Cause::Blocked(code) => {
                let error = ErrorInfo::new(code).at(shown(&relocation.from));
                self.done.blocked_errors.push(error);
                self.done.blocked.moves.push(relocation);
                code
            }
            Cause::Error(error) => {
                let code = error.code;
                self.done.errors.push(error);
                self.done.failed.moves.push(relocation);
                self.tools.control.finished_item();
                code
            }
        };
        self.set(index, Event::Failed(code));
    }

    fn succeed(&mut self, index: usize) {
        self.tools.control.finished_item();
        self.set(index, Event::Done);
    }

    fn set(&mut self, index: usize, event: Event) {
        let (leave, arrive) = (self.plan.leave(index), self.plan.arrive(index));
        self.events[leave] = event;
        self.events[arrive] = event;
    }

    fn hand_over(&mut self, now: PathBuf, to: PathBuf) {
        // Counted again over there.
        self.tools.watch.total(-1, 0);
        self.done.entries.push(Entry {
            decision: self.decision(&now, &to),
            source: now,
            target: to,
        });
    }

    /// Whether the user chose to leave an item where it is, because of another one that had the
    /// name. That may be gone by now. The transfer engine counts it.
    fn is_left_out(&self, index: usize) -> bool {
        let Relocation { from, to } = &self.list.moves[index];
        let decision = self.decision(from, to);
        decision.is_some_and(|decision| decision.resolution == Resolution::Skip)
    }

    /// What the user decided in an earlier attempt.
    fn decision(&self, now: &Path, to: &Path) -> Option<Decision> {
        if self.decisions.is_empty() {
            return None;
        }
        let names = (now.to_owned(), to.to_owned());
        self.decisions.get(&names).copied()
    }

    /// The name is taken, so the item stays where it is until that is decided. What belongs
    /// into a folder waits in there, and goes with it.
    fn ask(&mut self, index: usize, now: PathBuf, to: PathBuf) {
        let taken = Event::Failed(ErrorCode::AlreadyExists);
        self.set(index, taken);
        if self.moves[index]
            .facts
            .is_some_and(|facts| facts.is_folder())
        {
            let arrive = self.plan.arrive(index);
            self.events[arrive] = Event::Done;
            self.place(
                arrive,
                Goal {
                    path: now.clone(),
                    for_now: true,
                },
            );
        }
        self.hand_over(now, to);
    }

    /// Notes that the item went to `to`, or nowhere.
    fn settle(&mut self, index: usize, to: Option<PathBuf>) {
        let effect = to.map(|to| self.moved(index, &to));
        if let Some(id) = self.moves[index].effect.take() {
            self.settled.push((id, effect));
        }
    }

    fn moved(&self, index: usize, to: &Path) -> Effect {
        let facts = self.moves[index].facts;
        Effect::Moved {
            from: self.list.moves[index].from.clone(),
            to: to.to_owned(),
            stamp: facts.map_or_else(Stamp::default, |f| Stamp::of(Path::new(""), &f)),
        }
    }
}

const DIRECTORY: u32 = 0x10;
/// How long an exchange of names goes on after it was cancelled. Most have ended by then, so that
/// no item has to get a third name.
const EXCHANGE: Duration = Duration::from_millis(100);
/// Flushing takes milliseconds for each item.
const FLUSHED: usize = 256;

fn new_folder(path: &Path) -> Effect {
    Effect::Created {
        path: path.to_owned(),
        source: None,
        stamp: Stamp::empty_folder(),
    }
}

/// The folder nearest to an item that stays where it is.
fn outside(path: &Path, leaving: &HashMap<Vec<u16>, usize>) -> PathBuf {
    let mut folder = path.parent().unwrap_or(path);
    for above in folder.ancestors() {
        if leaving.contains_key(&key(above.as_os_str())) {
            folder = above.parent().unwrap_or(above);
        }
    }
    folder.to_owned()
}
