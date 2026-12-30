//! Carries out one plan.

use super::plan::{Keys, Plan, Step};
use super::{List, Relocation};
use crate::disk::{Disk, Facts};
use crate::effects::{Effect, Recorder, Stamp};
use crate::names::{self, key};
use crate::paths::{failed, shown};
use crate::transfer::{Entry, Found, Mode, Opened, Phase, Transfer, Watch};
use crate::work::Tools;
use gf_contracts::{ErrorCode, ErrorInfo};
use gf_runtime::Result;
use std::collections::{HashMap, HashSet};
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};

pub(super) struct Round<'a, 't> {
    tools: &'a Tools<'t>,
    list: &'a List,
    stuck: &'a HashSet<Vec<u16>>,
    verify: bool,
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
    /// How many items have a hidden name now.
    hidden: usize,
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
        verify: bool,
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
            verify,
            plan,
            moves,
            events,
            folders: HashMap::new(),
            settled: vec![],
            waited: vec![],
            leaving: HashMap::new(),
            hidden: 0,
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
            // An exchange of names is brought to its end.
            if self.hidden == 0 {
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
        // Items that wait under a visible name when it was cancelled.
        for index in 0..self.moves.len() {
            if self.moves[index].waits.is_some() {
                self.put_back(index, Cause::Blocked(ErrorCode::Cancelled));
            }
        }
        result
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
            let _ = self.tools.recorder.settle(&self.settled);
        }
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
        let Relocation { from, to } = &self.list.moves[index];
        self.tools.watch.current(from);
        if self.moves[index].facts.is_none() {
            return;
        }
        if let Some(cause) = self.blocked(index) {
            return self.fail(index, cause);
        }
        if from == to {
            return self.succeed(index);
        }
        if self.moves[index].crossing {
            if self.plan.is_last(index) {
                // Together with the others that nobody waits for.
                self.hand_over(index);
                return self.set(index, Event::Done);
            }
            return self.transfer(index, from);
        }
        match self.tools.disk.rename(from, to) {
            Ok(()) => {
                self.settle(index, Some(to.clone()));
                self.tools.watch.moved(from, to);
                self.succeed(index);
            }
            Err(e) if e.kind() == ErrorKind::CrossesDevices => {
                self.settle(index, None);
                self.transfer(index, from);
            }
            Err(e) => {
                let cause = self.cause(index, &e);
                self.fail(index, cause);
            }
        }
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
        let result = match self.moves[index].hidden.take() {
            Some(hidden) => {
                let renamed = self.tools.disk.rename(from, &hidden);
                renamed.map(|()| hidden).map_err(|e| failed(&e, from))
            }
            None => self.leave_visibly(index, from),
        };
        match result {
            Ok(name) => {
                self.hidden += usize::from(!self.moves[index].crossing);
                self.moves[index].waits = Some(name);
                self.events[leave] = Event::Done;
            }
            Err(error) => self.fail(index, Cause::Error(error)),
        }
    }

    /// For an item that goes to another drive, which can take long. Records its new name.
    fn leave_visibly(&mut self, index: usize, from: &Path) -> Result<PathBuf> {
        self.know_leaving();
        let folder = outside(from, &self.leaving);
        let (tools, facts) = (self.tools, self.moves[index].facts);
        let is_folder = facts.is_some_and(|facts| facts.is_folder());
        for number in 2..1000 {
            let name = names::numbered(from.file_name().unwrap_or_default(), is_folder, number);
            let to = folder.join(name);
            if tools.disk.facts(&to).is_ok() {
                continue;
            }
            let effect = self.moved(index, &to);
            let ids = tools.recorder.announce(&[(effect, None)])?;
            self.moves[index].effect = ids.first().copied();
            match tools.disk.rename(from, &to) {
                Ok(()) => return Ok(to),
                Err(e) => {
                    self.settle(index, None);
                    if e.kind() != ErrorKind::AlreadyExists {
                        return Err(failed(&e, from));
                    }
                }
            }
        }
        Err(ErrorInfo::new(ErrorCode::AlreadyExists).at(shown(from)))
    }

    fn arrive(&mut self, index: usize) {
        let Relocation { from, to } = &self.list.moves[index];
        let Some(waits) = self.moves[index].waits.clone() else {
            return;
        };
        if let Some(cause) = self.blocked(index) {
            return self.put_back(index, cause);
        }
        if self.moves[index].crossing {
            return self.transfer(index, &waits);
        }
        match self.tools.disk.rename(&waits, to) {
            Ok(()) => {
                self.shown_again(index, to);
                self.settle(index, Some(to.clone()));
                self.tools.watch.moved(from, to);
                self.succeed(index);
            }
            Err(e) => {
                let cause = self.cause(index, &e);
                self.put_back(index, cause);
            }
        }
    }

    fn shown_again(&mut self, index: usize, path: &Path) {
        self.moves[index].waits = None;
        if !self.moves[index].crossing {
            self.hidden -= 1;
            let id = self.moves[index].facts.and_then(|facts| facts.id);
            let volume = id.map_or(0, |id| id.volume);
            self.waited.push((volume, path.to_owned()));
        }
    }

    /// Ends the waiting of an item that cannot arrive.
    fn put_back(&mut self, index: usize, cause: Cause) {
        let Relocation { from, to } = &self.list.moves[index];
        let Some(waits) = self.moves[index].waits.clone() else {
            return;
        };
        let disk = self.tools.disk;
        let back = !self.folder_left(from);
        if back && disk.rename(&waits, from).is_ok() {
            self.shown_again(index, from);
            self.settle(index, None);
            return self.fail(index, cause);
        }
        // Another item has the old name already. The next attempt starts from another one.
        let now = if !self.moves[index].crossing {
            let beside = waits.with_file_name(from.file_name().unwrap_or_default());
            let Ok(name) = near(disk, &waits, to).or_else(|_| near(disk, &waits, &beside)) else {
                // The disk does not answer. The recovery finds the item, because its effect
                // stays unsettled.
                self.hidden -= 1;
                self.moves[index].waits = None;
                self.moves[index].effect = None;
                let error = ErrorInfo::new(ErrorCode::Internal).at(shown(&waits));
                self.done.errors.push(error);
                self.tools.control.finished_item();
                return self.set(index, Event::Failed(ErrorCode::Internal));
            };
            self.shown_again(index, &name);
            self.tools.watch.moved(from, &name);
            self.settle(index, Some(name.clone()));
            if name == *to {
                // The trouble was over in the meantime.
                return self.succeed(index);
            }
            name
        } else {
            self.moves[index].waits = None;
            self.tools.watch.moved(from, &waits);
            self.settle(index, Some(waits.clone()));
            waits
        };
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

    /// Whether a folder above an old path moved or was deleted. What has its name now is not
    /// where the item was.
    fn folder_left(&mut self, from: &Path) -> bool {
        self.know_leaving();
        let own = key(from.as_os_str());
        let mut events = names::folders(&own).filter_map(|folder| self.leaving.get(folder));
        events.any(|event| self.events[*event] == Event::Done)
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

    /// Has the transfer engine move one item that others wait for. `now` is where it is.
    fn transfer(&mut self, index: usize, now: &Path) {
        let Relocation { from, to } = &self.list.moves[index];
        let renamed = Renamed {
            tools: self.tools,
            now,
            before: from,
        };
        let tools = Tools {
            recorder: &renamed,
            watch: &renamed,
            ..*self.tools
        };
        tools.watch.total(-1, 0);
        let entry = Entry {
            source: now.to_owned(),
            target: to.clone(),
            decision: None,
        };
        let outcome = Transfer {
            verify: self.verify,
            ..Transfer::new(&tools, Mode::Move)
        }
        .run(vec![entry], vec![]);
        let mut place = now;
        let left = match self.tools.disk.facts(now) {
            Ok(_) => true,
            Err(e) => e.kind() != ErrorKind::NotFound && !outcome.failures.is_empty(),
        };
        if self.moves[index].waits.take().is_some() {
            let back = left && !self.folder_left(from);
            if back && self.tools.disk.rename(now, from).is_ok() {
                place = from;
                self.settle(index, None);
            } else {
                self.settle(index, left.then(|| now.to_owned()));
            }
        }
        for mut failure in outcome.failures {
            if let Ok(below) = failure.entry.source.strip_prefix(now) {
                failure.entry.source = join(place, below);
            }
            self.done.errors.push(failure.error);
            self.done.failed_entries.push(failure.entry);
        }
        self.done.opened.extend(outcome.folders);
        self.set(
            index,
            if left {
                Event::Failed(ErrorCode::AlreadyExists)
            } else {
                Event::Done
            },
        );
    }

    fn create(&mut self, index: usize) {
        let (path, attributes) = &self.list.folders[index];
        let event = self.plan.create(index);
        let disk = self.tools.disk;
        let effect = self.folders.remove(&event);
        let mut result = None;
        if let Some(code) = self.failed_before(event) {
            self.events[event] = Event::Failed(code);
            self.done.blocked.folders.push((path.clone(), *attributes));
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
                    self.tools.watch.created(path);
                    result = Some(new_folder(path));
                }
                Err(e)
                    if e.kind() == ErrorKind::AlreadyExists
                        && disk.facts(path).is_ok_and(|facts| facts.is_folder()) => {}
                Err(e) => {
                    let error = failed(&e, path);
                    self.events[event] = Event::Failed(error.code);
                    self.done.errors.push(error);
                    self.done.failed.folders.push((path.clone(), *attributes));
                }
            }
            self.tools.control.finished_item();
        }
        self.settled.extend(effect.map(|effect| (effect, result)));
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

    fn cause(&self, index: usize, error: &io::Error) -> Cause {
        let Relocation { from, to } = &self.list.moves[index];
        if error.kind() == ErrorKind::NotFound && self.tools.disk.facts(from).is_ok() {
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
                self.hand_over(index);
                ErrorCode::AlreadyExists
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

    fn hand_over(&mut self, index: usize) {
        let Relocation { from, to } = self.list.moves[index].clone();
        // Counted again over there.
        self.tools.watch.total(-1, 0);
        self.done.entries.push(Entry {
            source: from,
            target: to,
            decision: None,
        });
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

/// Renames to `to`, or to the next free name when that is taken.
fn near(disk: &dyn Disk, from: &Path, to: &Path) -> io::Result<PathBuf> {
    let name = to.file_name().unwrap_or_default();
    let folder = disk.facts(from)?.is_folder();
    let others = (2..1000).map(|n| to.with_file_name(names::numbered(name, folder, n)));
    for to in std::iter::once(to.to_owned()).chain(others) {
        match disk.rename(from, &to) {
            Ok(()) => return Ok(to),
            Err(error) if error.kind() == ErrorKind::AlreadyExists => {}
            Err(error) => return Err(error),
        }
    }
    Err(ErrorKind::AlreadyExists.into())
}

/// `join` would add a separator after an item that has nothing below it.
fn join(path: &Path, below: &Path) -> PathBuf {
    if below.as_os_str().is_empty() {
        path.to_owned()
    } else {
        path.join(below)
    }
}

/// Finds out on which drive a folder is, or will be.
struct Drives<'a> {
    disk: &'a dyn Disk,
    /// Names that something new gets. It is on the drive of the folder above.
    new: HashSet<&'a [u16]>,
    known: HashMap<PathBuf, Option<u64>>,
}

impl Drives<'_> {
    fn of(&mut self, folder: &Path) -> Option<u64> {
        if let Some(known) = self.known.get(folder) {
            return *known;
        }
        let new = self.new.contains(&*key(folder.as_os_str()));
        let found = if new {
            None
        } else {
            self.disk.facts(folder).ok()
        };
        let drive = match found {
            Some(facts) => facts.id.map(|id| id.volume),
            // It may come with a folder above it.
            None => folder.parent().and_then(|above| self.of(above)),
        };
        self.known.insert(folder.to_owned(), drive);
        drive
    }
}

/// Records what happens to an item as if it still had the name that it had before.
struct Renamed<'a, 't> {
    tools: &'a Tools<'t>,
    now: &'a Path,
    before: &'a Path,
}

impl Renamed<'_, '_> {
    fn path(&self, path: &Path) -> PathBuf {
        path.strip_prefix(self.now)
            .map_or_else(|_| path.to_owned(), |below| join(self.before, below))
    }
}

impl Recorder for Renamed<'_, '_> {
    fn prefix(&self) -> &str {
        self.tools.recorder.prefix()
    }

    fn staging(&self, folder: &Path) -> Result<()> {
        self.tools.recorder.staging(folder)
    }

    /// After a crash the names count that the disk has, so these stay as they are.
    fn announce(&self, changes: &[(Effect, Option<PathBuf>)]) -> Result<Vec<u64>> {
        self.tools.recorder.announce(changes)
    }

    fn settle(&self, results: &[(u64, Option<Effect>)]) -> Result<()> {
        let mut results = results.to_vec();
        for (_, effect) in &mut results {
            if let Some(
                Effect::Moved { from: path, .. }
                | Effect::FolderRemoved { path, .. }
                | Effect::Created {
                    source: Some(path), ..
                },
            ) = effect
            {
                *path = self.path(path);
            }
        }
        self.tools.recorder.settle(&results)
    }

    fn reversed(&self, effects: &[u64]) -> Result<()> {
        self.tools.recorder.reversed(effects)
    }

    fn kept(&self, effect: u64, stamp: Stamp) -> Result<()> {
        self.tools.recorder.kept(effect, stamp)
    }

    fn refine(&self, effect: u64, parts: &[Effect]) -> Result<Vec<u64>> {
        self.tools.recorder.refine(effect, parts)
    }
}

impl Watch for Renamed<'_, '_> {
    fn total(&self, items: i64, bytes: i64) {
        self.tools.watch.total(items, bytes);
    }
    fn current(&self, source: &Path) {
        self.tools.watch.current(&self.path(source));
    }
    fn phase(&self, phase: Phase) {
        self.tools.watch.phase(phase);
    }
    fn conflicts(&self) {
        self.tools.watch.conflicts();
    }
    fn created(&self, path: &Path) {
        self.tools.watch.created(path);
    }
    fn moved(&self, from: &Path, to: &Path) {
        self.tools.watch.moved(&self.path(from), to);
    }
    fn removed(&self, path: &Path) {
        self.tools.watch.removed(&self.path(path));
    }
    fn found(&self, found: Found) {
        self.tools.watch.found(found);
    }
}
