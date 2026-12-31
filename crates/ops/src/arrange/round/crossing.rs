//! Items that go to another drive while others wait for them.

use super::*;

impl Round<'_, '_> {
    /// For an item that goes to another drive, which can take long. Records its new name.
    pub(super) fn leave_visibly(&mut self, index: usize, from: &Path) -> Result<PathBuf> {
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
            self.announce_one(index, &to)?;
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

    /// Has the transfer engine move one item that others wait for. `now` is where it is.
    pub(super) fn transfer(&mut self, index: usize, now: &Path, to: &Path) {
        let list = self.list;
        let from = &list.moves[index].from;
        self.track.begin(
            HashMap::from([(now.to_owned(), to.to_owned())]),
            HashSet::new(),
            HashSet::new(),
        );
        let recorder = Tracking {
            tools: self.tools,
            track: self.track,
        };
        let tools = Tools {
            recorder: &recorder,
            ..*self.tools
        };
        tools.watch.total(-1, 0);
        let entry = |target: &Path, decision| Entry {
            source: now.to_owned(),
            target: target.to_owned(),
            decision,
        };
        let transfer = Transfer {
            verify: self.verify,
            ..Transfer::new(&tools, Mode::Move)
        };
        let mut outcome = transfer.run(vec![entry(to, self.decision(now, to))], vec![]);
        if now != from
            && outcome.failures.is_empty()
            && self.track.went(now).is_none()
            && self.tools.control.check().is_ok()
            && let Some(home) = self.home(from).filter(|home| home != from)
        {
            // The user wants it to stay, but its folder is on the other drive already.
            outcome = transfer.run(
                vec![entry(&home, Some(Resolution::KeepBoth.into()))],
                vec![],
            );
        }
        let mut place = now.to_owned();
        let left = match self.tools.disk.facts(now) {
            Ok(_) => true,
            Err(e) => e.kind() != ErrorKind::NotFound && !outcome.failures.is_empty(),
        };
        if left
            && now != from
            && let Some(home) = self.home(from)
            && self.tools.disk.rename(now, &home).is_ok()
        {
            self.tools.watch.moved(now, &home);
            self.moves[index].effect = self.track.take(now);
            if home == *from {
                self.settle(index, None);
            } else {
                self.track_at(index, &home);
            }
            place = home;
        }
        let cancelled = self.tools.control.check().is_err();
        let failed = !outcome.failures.is_empty() || cancelled;
        for folder in &mut outcome.folders {
            folder.follow(now, &place);
        }
        if left && cancelled {
            let mut entry = entry(to, self.decision(now, to));
            entry.source.clone_from(&place);
            let mut rest = unfinished(self.tools.disk, entry, &outcome.folders);
            let failed = outcome.failures.iter().filter_map(|failure| {
                let below = failure.entry.source.strip_prefix(now).ok()?;
                Some(join(&place, below))
            });
            let failed: HashSet<PathBuf> = failed.collect();
            rest.retain(|entry| !failed.contains(&entry.source));
            self.done.failed_entries.extend(rest);
        }
        for mut failure in outcome.failures {
            if let Ok(below) = failure.entry.source.strip_prefix(now) {
                let source = join(&place, below);
                if failure.error.path == Some(shown(&failure.entry.source)) {
                    failure.error.path = Some(shown(&source));
                }
                failure.entry.source = source;
            }
            self.done.errors.push(failure.error);
            self.done.failed_entries.push(failure.entry);
        }
        self.done.opened.extend(outcome.folders);
        let goal = match self.track.went(now) {
            Some(went) => went,
            None if !left => to.to_owned(),
            None => place,
        };
        let (leave, arrive) = (self.plan.leave(index), self.plan.arrive(index));
        let stays = Event::Failed(ErrorCode::AlreadyExists);
        self.events[leave] = if left { stays } else { Event::Done };
        // What belongs into a folder that the user did not want to move stays in it, too.
        let nowhere = left && failed && self.track.went(now).is_none();
        self.events[arrive] = if nowhere { stays } else { Event::Done };
        if !nowhere && goal != self.list.moves[index].to {
            self.place(
                arrive,
                Goal {
                    path: goal,
                    for_now: false,
                },
            );
        }
    }
}

/// Finds out on which drive a folder is, or will be.
pub(super) struct Drives<'a> {
    pub disk: &'a dyn Disk,
    /// Names that something new gets. It is on the drive of the folder above.
    pub new: HashSet<&'a [u16]>,
    pub known: HashMap<PathBuf, Option<u64>>,
}

impl Drives<'_> {
    pub fn of(&mut self, folder: &Path) -> Option<u64> {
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
