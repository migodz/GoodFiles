//! The background: looks at the files that something is stored for. Never holds the database
//! while it does so, and never waits long for it.

use crate::changes::Changes;
use crate::follow::{self, Look, Seen, TABLES};
use crate::identity::{self, Found, Identity, Quiet};
use crate::{DAY_MS, Inner, items, lock, now_ms, paths, recent, store};
use gf_contracts::{ErrorCode, path_from_text};
use gf_runtime::{Context, Result, WeakContext};
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// What the background thread does. It exists only while there is something.
#[derive(Default)]
pub struct Work {
    pub running: bool,
    pub stopping: bool,
    /// Something new begins at this time.
    asked: Option<Instant>,
    /// Look at all files, not only at new ones, but not before `all_after`.
    all: bool,
    pub all_after: Option<Instant>,
    /// The thread waits only for `all_after`.
    #[cfg(test)]
    pub resting: bool,
}

/// Files that other applications moved are looked for at most this often, and only after
/// stored information was asked for.
const LOOK_PAUSE: Duration = Duration::from_secs(30);

/// An operation with many files reports them in groups. Those of this time are stored together,
/// so that requests get their turn in between.
pub const GATHER: Duration = Duration::from_millis(75);

/// An application that saves a file can give it another name for a moment. Only what is still
/// so after this time counts.
const CONFIRM: Duration = if cfg!(test) {
    Duration::from_millis(500)
} else {
    Duration::from_secs(5)
};

/// What could not be stored is tried again after this time, then after twice as long and so on.
const RETRY: Duration = if cfg!(test) {
    Duration::from_millis(100)
} else {
    Duration::from_secs(1)
};
const RETRIES: u32 = 8;

/// Rows that are read and stored together, so that requests get their turn in between.
const PORTION: u32 = 200;

/// A file that is written anew within this time after the old one was deleted goes on with what
/// was stored: version control does that when it changes to another branch, and so do many
/// exports. The price: something unrelated that gets the name in this time has it too.
const REWRITTEN_MS: i64 = 7 * DAY_MS;

/// An application that puts a file aside has written the new one by then.
const SAVED_MS: i64 = DAY_MS;

/// A file that is not where it was, or another one in its place. Several of them together tell
/// what has happened.
struct Doubt {
    table: &'static str,
    row: Look,
    seen: Seen,
    since: Instant,
}

/// What the background thread waits for.
#[derive(Default)]
struct Waiting {
    doubts: Vec<Doubt>,
    failures: u32,
    retry_at: Option<Instant>,
}

impl Waiting {
    /// What was seen before does not have to wait longer because it is seen again.
    fn add(&mut self, mut new: Vec<Doubt>) {
        let mut before: HashMap<_, _> = std::mem::take(&mut self.doubts)
            .into_iter()
            .map(|doubt| ((doubt.table, doubt.row.id), doubt))
            .collect();
        for doubt in &mut new {
            if let Some(last) = before.remove(&(doubt.table, doubt.row.id))
                && last.seen == doubt.seen
            {
                doubt.since = last.since;
            }
        }
        self.doubts = new;
        self.doubts.extend(before.into_values());
    }

    /// Only what can be better the next time is tried again.
    fn note<T>(&mut self, result: Result<T>) -> Option<T> {
        use ErrorCode::{AccessDenied, DiskFull, InUse, ReadOnly};
        self.retry_at = None;
        match result {
            Ok(done) => Some(done),
            Err(error) => {
                let passes = [AccessDenied, DiskFull, InUse, ReadOnly].contains(&error.code);
                if passes && self.failures < RETRIES {
                    self.retry_at = Some(Instant::now() + RETRY * 2_u32.pow(self.failures));
                }
                self.failures += 1;
                None
            }
        }
    }

    fn confirm_at(&self) -> Option<Instant> {
        let first = self.doubts.iter().map(|doubt| doubt.since).min()?;
        // What stays where it is does not have to wait for others.
        let wait = if self.doubts.iter().any(Doubt::has_moved) {
            CONFIRM
        } else {
            Duration::ZERO
        };
        Some((first + wait).max(self.retry_at.unwrap_or(first)))
    }

    fn next(&self) -> Option<Instant> {
        self.confirm_at().into_iter().chain(self.retry_at).min()
    }
}

/// `true` for a time that has come.
fn is_due(at: Option<Instant>) -> bool {
    at.is_some_and(|at| at <= Instant::now())
}

impl Work {
    fn all_at(&self) -> Option<Instant> {
        let at = || self.all_after.unwrap_or_else(Instant::now);
        self.all.then(at)
    }

    /// Whether nothing happens until time has passed or somebody asks.
    #[cfg(test)]
    pub fn is_idle(&self) -> bool {
        let rests = self.resting && self.asked.is_none() && !is_due(self.all_at());
        !self.running || rests
    }
}

impl Inner {
    /// Lets the background thread do what is left: always what happened to files and files
    /// that are new here, with `all` also looking for files that are not where they were.
    pub fn wake(self: &Arc<Self>, context: &Context, all: bool) {
        self.wake_at(context, Instant::now(), all);
    }

    pub fn wake_at(self: &Arc<Self>, context: &Context, at: Instant, all: bool) {
        let mut work = lock(&self.work);
        if work.stopping || (all && work.all) {
            return;
        }
        if all {
            work.all = true;
        } else {
            work.asked = Some(work.asked.map_or(at, |before| before.min(at)));
        }
        if work.running {
            self.idle.notify_all();
            return;
        }
        let (this, context) = (self.clone(), context.downgrade());
        let started = std::thread::Builder::new()
            .name("library".into())
            .spawn(move || this.work(&context));
        work.running = started.is_ok();
        if !work.running {
            // Out of threads: the next request tries again.
            (work.asked, work.all) = (None, false);
        }
    }

    /// Waits until there is something to do. `None` when that will not happen, else whether
    /// somebody has asked, and whether to look at all files.
    fn next(&self, at: Option<Instant>) -> Option<(bool, bool)> {
        let mut work = lock(&self.work);
        loop {
            let all_at = work.all_at();
            let next = [work.asked, all_at, at].into_iter().flatten().min();
            let Some(next) = next.filter(|_| !work.stopping) else {
                work.running = false;
                self.idle.notify_all();
                return None;
            };
            let left = next.saturating_duration_since(Instant::now());
            if left.is_zero() {
                let all = is_due(all_at);
                let asked = is_due(work.asked);
                if asked || all {
                    work.asked = None;
                }
                return Some((asked, all));
            }
            #[cfg(test)]
            {
                work.resting = work.asked.is_none() && at.is_none();
                self.idle.notify_all();
            }
            let waited = self.idle.wait_timeout(work, left);
            work = waited.unwrap_or_else(|e| e.into_inner()).0;
            #[cfg(test)]
            {
                work.resting = false;
            }
        }
    }

    fn work(self: &Arc<Self>, context: &WeakContext) {
        let mut waiting = Waiting::default();
        while let Some((asked, all)) = self.next(waiting.next()) {
            let start = Instant::now();
            // A failure is reported to the next request that meets it.
            if let Some(context) = context.upgrade() {
                if asked || all || is_due(waiting.retry_at) {
                    let result = self.look(&context, all);
                    let new = waiting.note(result);
                    waiting.add(new.unwrap_or_default());
                }
                if is_due(waiting.confirm_at()) {
                    let doubts = std::mem::take(&mut waiting.doubts);
                    let result = self.confirm(&context, &doubts);
                    let left = waiting.note(result);
                    let again = waiting.retry_at.is_some();
                    waiting.doubts = left.unwrap_or(if again { doubts } else { vec![] });
                }
                if waiting.retry_at.is_none() {
                    waiting.failures = 0;
                }
                self.back_up(&context);
            }
            if all {
                let mut work = lock(&self.work);
                // Large collections do not keep the disk busy.
                let pause = Instant::now() + LOOK_PAUSE.max(start.elapsed() * 50);
                work.all = waiting.retry_at.is_some();
                work.all_after = waiting.retry_at.or(Some(pause));
            }
        }
    }

    pub fn is_stopping(&self) -> bool {
        lock(&self.work).stopping
    }

    /// Looks at the files and stores what is certain. Returns what has to be confirmed.
    fn look(&self, context: &Context, all: bool) -> Result<Vec<Doubt>> {
        let mut drives = Drives::default();
        let mut doubts = vec![];
        for table in TABLES {
            let mut after = 0;
            loop {
                let rows = self.read_behind(context, |data| {
                    follow::to_look_at(data, table, all, after, PORTION)
                })?;
                let Some(last) = rows.last() else { break };
                after = last.id;
                let mut news = vec![];
                {
                    let _quiet = Quiet::begin();
                    for row in rows {
                        if self.is_stopping() {
                            return Ok(vec![]);
                        }
                        let seen = drives.is_near(&row).then(|| look_at(table, &row)).flatten();
                        // A file that cannot be read now is seen when all are looked at.
                        let seen = seen.unwrap_or(Seen::Nothing);
                        if is_doubtful(&seen) {
                            let since = Instant::now();
                            doubts.push(Doubt {
                                table,
                                row,
                                seen,
                                since,
                            });
                        } else if is_news(&row, &seen) {
                            news.push((table, row, seen));
                        }
                    }
                }
                self.saw(context, &news)?;
            }
        }
        if all {
            let rules = self.rules(context);
            self.write_behind(context, |data, _| {
                follow::forget(data, now_ms(), rules.days)?;
                items::forget_deleted(data, now_ms())?;
                recent::expire(data, &rules, now_ms())
            })?;
            self.behind(context, |data, _| store::tidy(data, &self.file, rules.days))?;
        }
        make_room(&mut doubts);
        Ok(doubts)
    }

    fn saw(&self, context: &Context, news: &[(&str, Look, Seen)]) -> Result<()> {
        if news.is_empty() {
            return Ok(());
        }
        self.write_behind(context, |data, changes| {
            for (table, row, seen) in news {
                follow::saw(data, table, row, seen, now_ms(), changes)?;
            }
            Ok(())
        })
    }

    /// Looks again at the files that were in doubt, and stores what has been so for long
    /// enough. Returns the others.
    fn confirm(&self, context: &Context, doubts: &[Doubt]) -> Result<Vec<Doubt>> {
        if !doubts.iter().any(Doubt::has_moved) {
            self.settle(context, doubts, &HashMap::new())?;
            return Ok(vec![]);
        }
        let now = Instant::now();
        let (mut again, mut news) = (vec![], vec![]);
        // Rows whose files may be elsewhere. No other file is taken for their replacement.
        let mut open = HashSet::new();
        {
            let _quiet = Quiet::begin();
            for Doubt {
                table, row, since, ..
            } in doubts
            {
                if self.is_stopping() {
                    return Ok(vec![]);
                }
                let (row, since) = (row.clone(), *since);
                match look_at(table, &row) {
                    Some(seen) if is_doubtful(&seen) => again.push(Doubt {
                        table,
                        row,
                        seen,
                        since,
                    }),
                    Some(seen) => news.push((*table, row, seen)),
                    None => {
                        open.insert((*table, row.key));
                    }
                }
            }
        }
        make_room(&mut again);
        let before: HashMap<_, _> = doubts
            .iter()
            .map(|doubt| ((doubt.table, doubt.row.id), &doubt.seen))
            .collect();
        let (mut settled, mut rest) = (vec![], vec![]);
        for mut doubt in again {
            let same = before.get(&(doubt.table, doubt.row.id)) == Some(&&doubt.seen);
            if same && doubt.since + CONFIRM <= now {
                settled.push(doubt);
                continue;
            }
            if !same {
                doubt.since = now;
            }
            open.insert((doubt.table, doubt.row.key.clone()));
            rest.push(doubt);
        }
        loop {
            let waits = |doubt: &Doubt| match &doubt.seen {
                Seen::Moved(to) => open.contains(&(doubt.table, paths::key(to))),
                _ => false,
            };
            let (wait, go): (Vec<_>, Vec<_>) = settled.into_iter().partition(waits);
            settled = go;
            if wait.is_empty() {
                break;
            }
            open.extend(
                wait.iter()
                    .map(|doubt| (doubt.table, doubt.row.key.clone())),
            );
            rest.extend(wait);
        }
        let Some(inside) = self.inside(context, doubts, &settled)? else {
            return Ok(vec![]);
        };
        self.saw(context, &news)?;
        self.settle(context, &settled, &inside)?;
        Ok(rest)
    }

    /// What was in a folder that has moved goes with it, unless it is still in the old place.
    /// `None` when the application ends.
    fn inside(
        &self,
        context: &Context,
        doubts: &[Doubt],
        settled: &[Doubt],
    ) -> Result<Option<HashMap<&'static str, Vec<Look>>>> {
        let mut inside = HashMap::new();
        for table in TABLES {
            let of_table = |doubt: &&Doubt| doubt.table == table;
            let known: HashSet<i64> = doubts
                .iter()
                .filter(of_table)
                .map(|doubt| doubt.row.id)
                .collect();
            let folders: Vec<&str> = settled
                .iter()
                .filter(of_table)
                .filter(|doubt| doubt.has_moved())
                .map(|doubt| doubt.row.key.as_str())
                .collect();
            if folders.is_empty() {
                continue;
            }
            let rows = self.read_behind(context, |data| {
                let mut rows = HashMap::new();
                for folder in &folders {
                    let found = follow::rows_within(data, table, folder)?;
                    rows.extend(found.into_iter().map(|row| (row.id, row)));
                }
                Ok(rows)
            })?;
            let _quiet = Quiet::begin();
            let mut along = vec![];
            for row in rows.into_values().filter(|row| !known.contains(&row.id)) {
                if self.is_stopping() {
                    return Ok(None);
                }
                if matches!(look_at(table, &row), None | Some(Seen::Missing)) {
                    along.push(row);
                }
            }
            inside.insert(table, along);
        }
        Ok(Some(inside))
    }

    fn settle(
        &self,
        context: &Context,
        doubts: &[Doubt],
        inside: &HashMap<&str, Vec<Look>>,
    ) -> Result<()> {
        if doubts.is_empty() {
            return Ok(());
        }
        self.write_behind(context, |data, changes| {
            for table in TABLES {
                let of_table = doubts.iter().filter(|doubt| doubt.table == table);
                let rows: Vec<_> = of_table.map(|doubt| (&doubt.row, &doubt.seen)).collect();
                let inside = inside.get(table).map_or(&[][..], Vec::as_slice);
                follow::settle(data, table, &rows, inside, now_ms(), changes)?;
            }
            Ok(())
        })
    }

    fn read_behind<T>(
        &self,
        context: &Context,
        ask: impl Fn(&rusqlite::Connection) -> store::Done<T>,
    ) -> Result<T> {
        self.behind(context, |data, _| ask(data))
    }

    fn write_behind(
        &self,
        context: &Context,
        change: impl Fn(&rusqlite::Connection, &mut Changes) -> store::Done<()>,
    ) -> Result<()> {
        self.behind(context, |data, changes| {
            crate::change(data, changes, &change)
        })
    }
}

impl Doubt {
    fn has_moved(&self) -> bool {
        matches!(self.seen, Seen::Moved(_))
    }
}

/// Which drives answer at once.
#[derive(Default)]
struct Drives(HashMap<String, bool>);

impl Drives {
    fn is_near(&mut self, row: &Look) -> bool {
        let path = path_from_text(&row.path);
        #[cfg(test)]
        if identity::pretend::is_far(&path) {
            return false;
        }
        let root = paths::root(&row.key).to_owned();
        let near = self.0.entry(root);
        *near.or_insert_with(|| identity::is_local(&path))
    }
}

fn is_doubtful(seen: &Seen) -> bool {
    matches!(seen, Seen::Moved(_) | Seen::Other { .. })
}

/// A look that finds everything as it was writes nothing.
fn is_news(row: &Look, seen: &Seen) -> bool {
    match seen {
        Seen::There(now) => row.unseen || row.missing_ms.is_some() || *now != row.identity,
        Seen::Nothing => row.unseen,
        // Also decides when it is forgotten.
        Seen::Missing | Seen::Replaced | Seen::Back(_) => true,
        Seen::Moved(_) | Seen::Other { .. } => false,
    }
}

/// `None` when nothing can be said about the file.
fn look_at(table: &str, row: &Look) -> Option<Seen> {
    let path = path_from_text(&row.path);
    let now = match Identity::of(&path) {
        Ok(now) => Some(now),
        Err(error) if identity::is_absent(&error) => None,
        Err(_) => return None,
    };
    // Another drive can have the letter by now. Its files say nothing about this one.
    let volume = match &now {
        Some(now) => now.volume(),
        None => identity::volume_around(&path)?,
    };
    if row.identity.volume().is_some() && row.identity.volume() != volume {
        return None;
    }
    if row.removed_ms.is_some() {
        let back = now.filter(|now| row.identity.is_certainly(now, &path));
        return Some(back.map_or(Seen::Nothing, Seen::Back));
    }
    if let Some(now) = &now
        && (row.identity.has_number_of(now) || row.identity.is_like(now))
    {
        return Some(Seen::There(now.clone()));
    }
    // A favorite or recent item that leads to a new file does no harm.
    let is_list = table != "items";
    let same_date = |now: &Identity| row.identity.has_date_of(now);
    Some(match (row.identity.find(&path), now) {
        (Found::Somewhere, _) => return None,
        // Saved by an application that has put the old file aside, or a new one with the name
        // of a renamed file: Windows gives both the date of the old one. The name of the old
        // file tells which it is.
        (Found::At(to), Some(now))
            if same_date(&now) && paths::is_put_aside(&row.key, &paths::key(&to)) =>
        {
            Seen::Other {
                now,
                backup: Some(to),
            }
        }
        (Found::At(to), _) => Seen::Moved(to),
        (Found::Nowhere, None) => saved_at(row).map_or(Seen::Missing, Seen::Moved),
        (Found::Recycled, None) => Seen::Missing,
        (Found::Recycled, Some(now)) if is_list => Seen::Other { now, backup: None },
        (Found::Recycled, Some(_)) => Seen::Replaced,
        (Found::Nowhere, Some(now)) => {
            let deleted_long_ago = row
                .missing_ms
                .is_some_and(|ms| ms < now_ms() - REWRITTEN_MS);
            // Without a number, nobody knows whether it was deleted.
            if !is_list && deleted_long_ago && row.identity.file.is_some() && !same_date(&now) {
                Seen::Replaced
            } else {
                Seen::Other { now, backup: None }
            }
        }
    })
}

/// Where the new version of a file is that an application has put aside and then deleted.
fn saved_at(row: &Look) -> Option<String> {
    let origin = row.origin.as_ref()?;
    let lately = row.seen_ms.is_some_and(|ms| ms > now_ms() - SAVED_MS);
    let is_there = lately && Identity::of(Path::new(&path_from_text(origin))).is_ok();
    is_there.then(|| origin.clone())
}

/// A file that was only put aside has nevertheless moved when another known file has moved to
/// its place.
fn make_room(doubts: &mut [Doubt]) {
    let place = |table, to: &str| (table, paths::key(to));
    let mut taken: HashSet<_> = doubts
        .iter()
        .filter_map(|doubt| match &doubt.seen {
            Seen::Moved(to) => Some(place(doubt.table, to)),
            _ => None,
        })
        .collect();
    loop {
        let before = taken.len();
        for doubt in &mut *doubts {
            if let Seen::Other {
                backup: Some(backup),
                ..
            } = &doubt.seen
                && taken.contains(&(doubt.table, doubt.row.key.clone()))
            {
                taken.insert(place(doubt.table, backup));
                doubt.seen = Seen::Moved(backup.clone());
            }
        }
        if taken.len() == before {
            return;
        }
    }
}
