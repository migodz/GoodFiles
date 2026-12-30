//! Drives and other places where browsing starts.
//!
//! The list is there at once. Whether a place can be reached, its name and its space are
//! found on a thread of its own for each place, so that one that does not answer delays only
//! itself.

use crate::reach;
use gf_contracts::browse::{Location, LocationKind, Locations};
use gf_runtime::{Context, WeakContext};
use std::collections::HashMap;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, Once};
use std::time::{Duration, Instant};

/// Most places answer within this time. It is spent waiting before the list is given out, so
/// that it usually appears complete.
const GRACE: Duration = Duration::from_millis(50);

/// An event waits this long after a list was given out as an answer, because it is newer and
/// would otherwise reach the window first.
const SETTLE: Duration = Duration::from_millis(100);

/// What has to be asked of the place itself.
#[derive(Debug, Clone, Default)]
pub struct Facts {
    pub online: bool,
    /// Better name than the one in the list.
    pub label: Option<String>,
    pub total_bytes: Option<f64>,
    pub free_bytes: Option<f64>,
}

#[derive(Debug, Clone)]
pub enum Change {
    /// Places came or went, or a connection did.
    #[cfg_attr(
        not(any(windows, test)),
        expect(dead_code, reason = "Windows reports it")
    )]
    Places,
    /// The name, the contents or the free space of drives, bit 0 for `A:`.
    #[cfg_attr(
        not(any(windows, test)),
        expect(dead_code, reason = "Windows reports it")
    )]
    Drives(u32),
    /// Someone noticed that this drive or share does not answer, or does again.
    Connection(String),
}

impl Change {
    /// Disks that are not concerned are left alone, because asking could wake them up. One that
    /// could not be read may have been unlocked.
    fn concerns(&self, location: &Location) -> bool {
        match self {
            Self::Places => location.kind != LocationKind::Fixed || !location.online,
            Self::Drives(drives) => match location.path.to_ascii_uppercase().as_bytes() {
                [letter @ b'A'..=b'Z', b':', b'\\'] => drives & (1 << (letter - b'A')) != 0,
                _ => false,
            },
            Self::Connection(place) => reach::place(&location.path) == *place,
        }
    }
}

pub type Changed = Box<dyn Fn(Change) + Send>;

pub trait Source: Send + Sync + 'static {
    /// All places but the libraries in display order. Asks only what Windows knows without
    /// reaching them.
    fn list(&self) -> Vec<Location>;
    /// The libraries, complete. The folder that holds them can be on a network too.
    fn libraries(&self) -> Vec<Location>;
    /// May take as long as a network needs to give up.
    fn check(&self, location: &Location) -> Facts;
    /// Calls `changed` from now on. Returns at once.
    fn watch(&self, changed: Changed);
}

pub struct Places<S = platform::System> {
    shared: Arc<Shared<S>>,
    watching: Once,
}

struct Shared<S> {
    source: S,
    /// Time in which most places answer.
    grace: Duration,
    settle: Duration,
    known: Mutex<Known>,
    /// A thread has ended.
    asked: Condvar,
    announced: Mutex<Announced>,
}

/// The list that the interface has. Locked while an event is sent, so that the last event
/// carries the latest list.
#[derive(Default)]
struct Announced {
    text: Option<String>,
    /// When it was last given out as an answer.
    given: Option<Instant>,
}

#[derive(Default)]
struct Known {
    listed: Vec<Location>,
    libraries: Vec<Location>,
    /// What was found out, by path, and the kind of place that was asked. Several places can
    /// have one path, such as a drive and the documents of the user.
    facts: HashMap<String, (LocationKind, Facts)>,
    /// What threads are asking right now, and whether it changed meanwhile and has to be asked
    /// again. There is never a second thread for a path, however long the first one takes.
    asking: HashMap<String, bool>,
    /// Those who wait for answers and will give out the list themselves.
    waiting: usize,
}

/// What stands for the libraries in `Known::asking`, where all others are paths.
const LIBRARIES: &str = "";

/// The path as it stands in `Known`: Windows does not tell letter cases apart.
fn key(location: &Location) -> String {
    location.path.to_lowercase()
}

impl Known {
    fn items(&self) -> Vec<Location> {
        let listed = self.listed.iter().map(|listed| self.with_facts(listed));
        let mut items: Vec<Location> = listed.chain(self.libraries.iter().cloned()).collect();
        // The other systems come after the libraries.
        items.sort_by_key(|item| item.kind == LocationKind::Linux);
        items
    }

    fn with_facts(&self, listed: &Location) -> Location {
        let mut item = listed.clone();
        match self.facts.get(&key(listed)) {
            None => item.checking = true,
            Some((kind, facts)) => {
                item.online = facts.online;
                // A folder keeps its own name when it is a whole drive.
                if *kind == item.kind {
                    item.label = facts.label.clone().unwrap_or(item.label);
                    item.total_bytes = facts.total_bytes;
                    item.free_bytes = facts.free_bytes;
                }
            }
        }
        item
    }

    /// The place to ask about a path. Drives, which know the most, are listed first.
    fn place(&self, path: &str) -> Option<&Location> {
        self.listed.iter().find(|item| key(item) == path)
    }

    /// Paths of new places and of those that `change` concerns, or of all without a change.
    fn unclear(&self, change: Option<&Change>) -> Vec<String> {
        let mut paths = vec![];
        for item in self.listed.iter().map(|listed| self.with_facts(listed)) {
            let path = key(&item);
            let concerned = change.is_none_or(|change| change.concerns(&item));
            if (item.checking || concerned) && !paths.contains(&path) {
                paths.push(path);
            }
        }
        if matches!(change, None | Some(Change::Places)) {
            paths.push(LIBRARIES.to_owned());
        }
        paths
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

impl Default for Places {
    fn default() -> Self {
        Self::new(platform::System, GRACE, SETTLE)
    }
}

impl<S: Source> Places<S> {
    fn new(source: S, grace: Duration, settle: Duration) -> Self {
        Self {
            shared: Arc::new(Shared {
                source,
                grace,
                settle,
                known: Mutex::default(),
                asked: Condvar::new(),
                announced: Mutex::default(),
            }),
            watching: Once::new(),
        }
    }

    /// The list with what is known by now. Events complete it.
    pub fn get(&self, context: &Context) -> Locations {
        self.watching.call_once(|| {
            let (shared, context) = (Arc::downgrade(&self.shared), context.downgrade());
            self.shared.source.watch(Box::new(move |change| {
                if let (Some(shared), Some(context)) = (shared.upgrade(), context.upgrade()) {
                    shared.refresh(&context, Some(&change));
                    shared.announce(&context);
                }
            }));
        });
        self.shared.refresh(context, None);
        let mut announced = lock(&self.shared.announced);
        // Other windows may have an older one.
        let items = self.shared.send(context, &mut announced);
        announced.given = Some(Instant::now());
        Locations { items }
    }

    /// For those who read folders and notice that the drive or share of `path` does not answer,
    /// or does again. Returns at once.
    pub fn connection_changed(&self, context: &Context, path: &str) {
        // Nobody has the list yet.
        if !lock(&self.shared.known).listed.is_empty() {
            let change = Change::Connection(reach::place(path));
            self.shared.ask(context, Some(&change));
        }
    }
}

impl<S: Source> Shared<S> {
    /// Lists the places again and asks on threads what is unclear. Gives the paths that were
    /// not being asked before.
    fn ask(self: &Arc<Self>, context: &Context, change: Option<&Change>) -> Vec<String> {
        let started: Vec<String> = {
            let mut known = lock(&self.known);
            known.listed = self.source.list();
            // Another place may have got the letter of a drive.
            let mut facts = std::mem::take(&mut known.facts);
            facts.retain(|path, (kind, _)| known.place(path).is_some_and(|now| now.kind == *kind));
            known.facts = facts;
            let mut paths = known.unclear(change);
            paths.retain(|path| match known.asking.get_mut(path) {
                Some(again) => {
                    *again |= change.is_some();
                    false
                }
                None => true,
            });
            for path in &paths {
                known.asking.insert(path.clone(), false);
            }
            paths
        };
        for path in &started {
            let asking = Asking {
                shared: self.clone(),
                path: path.clone(),
                ended: false,
            };
            let context = context.downgrade();
            // Without a thread, the place stays unknown until the list is asked for again.
            reach::start("location", move || asking.run(&context));
        }
        started
    }

    /// Asks what is unclear and waits a moment for the answers.
    fn refresh(self: &Arc<Self>, context: &Context, change: Option<&Change>) {
        lock(&self.known).waiting += 1;
        let paths = self.ask(context, change);
        let start = Instant::now();
        let mut known = lock(&self.known);
        while paths.iter().any(|path| known.asking.contains_key(path))
            && let Some(left) = self.grace.checked_sub(start.elapsed())
        {
            let (back, _) = self
                .asked
                .wait_timeout(known, left)
                .unwrap_or_else(|e| e.into_inner());
            known = back;
        }
        known.waiting -= 1;
    }

    fn announce(&self, context: &Context) {
        loop {
            let mut announced = lock(&self.announced);
            let given = announced.given;
            let Some(left) = given.and_then(|given| self.settle.checked_sub(given.elapsed()))
            else {
                // Before the first answer, nobody has a list that could be old.
                if announced.text.is_some() {
                    self.send(context, &mut announced);
                }
                return;
            };
            drop(announced);
            std::thread::sleep(left);
        }
    }

    /// Sends the list unless it is the one that was sent last, and gives it back.
    fn send(&self, context: &Context, announced: &mut Announced) -> Vec<Location> {
        let items = lock(&self.known).items();
        // To see whether two lists are the same.
        let text = format!("{items:?}");
        let changed = announced.text.as_ref().is_some_and(|sent| *sent != text);
        announced.text = Some(text);
        if changed {
            let items = items.clone();
            context.emit(Locations { items });
        }
        items
    }
}

/// A thread that asks about one path.
struct Asking<S: Source> {
    shared: Arc<Shared<S>>,
    path: String,
    /// It has already left `Known::asking`.
    ended: bool,
}

impl<S: Source> Asking<S> {
    fn run(mut self, context: &WeakContext) {
        while !self.ended {
            if self.path == LIBRARIES {
                let libraries = self.shared.source.libraries();
                self.learn(|known| known.libraries = libraries);
            } else {
                let mut known = lock(&self.shared.known);
                let Some(place) = known.place(&self.path).cloned() else {
                    // In one step, so that it is asked again when it comes back.
                    known.asking.remove(&self.path);
                    self.ended = true;
                    self.shared.asked.notify_all();
                    return;
                };
                drop(known);
                let facts = self.shared.source.check(&place);
                let path = self.path.clone();
                self.learn(|known| match known.place(&path).map(|now| now.kind) {
                    Some(kind) if kind == place.kind => {
                        known.facts.insert(path, (kind, facts));
                    }
                    // It became another one in the meantime.
                    Some(_) => {
                        known.asking.insert(path, true);
                    }
                    None => {}
                });
            }
            let Some(context) = context.upgrade() else {
                return;
            };
            // Those who wait give out the list themselves.
            if lock(&self.shared.known).waiting == 0 {
                self.shared.announce(&context);
            }
        }
    }

    /// Takes over an answer. It ends the thread in the same moment, unless something changed
    /// while the question was open.
    fn learn(&mut self, learn: impl FnOnce(&mut Known)) {
        let mut known = lock(&self.shared.known);
        learn(&mut known);
        match known.asking.get_mut(&self.path) {
            Some(again) if *again => *again = false,
            _ => {
                known.asking.remove(&self.path);
                self.ended = true;
                self.shared.asked.notify_all();
            }
        }
    }
}

impl<S: Source> Drop for Asking<S> {
    /// In case the thread did not start or has panicked.
    fn drop(&mut self) {
        if !self.ended {
            lock(&self.shared.known).asking.remove(&self.path);
            self.shared.asked.notify_all();
        }
    }
}

fn location(kind: LocationKind, path: String, label: String) -> Location {
    Location {
        kind,
        known: None,
        path,
        label,
        online: false,
        checking: false,
        total_bytes: None,
        free_bytes: None,
    }
}

/// `工作 (D:)`, or only the letter of a drive without a name.
#[cfg(any(windows, test))]
fn drive_label(name: &str, path: &str) -> String {
    let letter = path.trim_end_matches('\\');
    match name.trim() {
        "" => letter.to_owned(),
        name => format!("{name} ({letter})"),
    }
}

#[cfg(windows)]
#[path = "locations/windows.rs"]
mod platform;

#[cfg(windows)]
pub use platform::drives;

/// Stands in while developing on other systems.
#[cfg(not(windows))]
mod platform {
    use super::{Changed, Facts, Location, LocationKind, Source, location};

    pub struct System;

    impl Source for System {
        fn list(&self) -> Vec<Location> {
            vec![location(LocationKind::Fixed, "/".into(), "/".into())]
        }

        fn libraries(&self) -> Vec<Location> {
            vec![]
        }

        fn check(&self, location: &Location) -> Facts {
            Facts {
                online: std::path::Path::new(&location.path).is_dir(),
                ..Facts::default()
            }
        }

        fn watch(&self, _: Changed) {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gf_contracts::Empty;
    use gf_contracts::browse::{GetLocations, KnownFolder};
    use gf_runtime::{Builder, EventData, Module, Runtime, Sink, WindowId, WindowTask};
    use std::sync::atomic::{AtomicU32, Ordering};
    use std::sync::mpsc::{Receiver, Sender, channel};

    const LONG: Duration = Duration::from_secs(10);

    #[derive(Default)]
    struct Events(Mutex<Vec<EventData>>);

    impl Sink for Events {
        fn event(&self, to: Option<WindowId>, name: &'static str, data: EventData) {
            // To every window.
            assert_eq!((to, name), (None, "browse.locationsChanged"));
            lock(&self.0).push(data);
        }
        fn frame(&self, _: WindowId, _: Vec<u8>) {}
        fn run(&self, _: WindowId, _: WindowTask) {}
    }

    impl Events {
        fn last(&self) -> Vec<Location> {
            lock(&self.0).last().map(items_of).unwrap_or_default()
        }
    }

    /// The runtime hands out events as JSON.
    fn items_of(event: &EventData) -> Vec<Location> {
        let items = event["items"].as_array().cloned().unwrap_or_default();
        items
            .iter()
            .map(|item| Location {
                online: item["online"] == true,
                checking: item["checking"] == true,
                free_bytes: item["freeBytes"].as_f64(),
                total_bytes: item["totalBytes"].as_f64(),
                ..location(
                    LocationKind::Fixed,
                    item["path"].as_str().unwrap().into(),
                    item["label"].as_str().unwrap().into(),
                )
            })
            .collect()
    }

    /// Fixed drives answer at once and network drives when the test allows it, with what it
    /// says. So do the libraries, unless they are `quick`.
    #[derive(Clone)]
    struct Sample(Arc<Inner>);

    struct Inner {
        listed: Mutex<Vec<Location>>,
        answer: Mutex<Receiver<bool>>,
        libraries: Mutex<Option<Receiver<()>>>,
        checks: AtomicU32,
        free: AtomicU32,
        changed: Mutex<Option<Changed>>,
    }

    impl Source for Sample {
        fn list(&self) -> Vec<Location> {
            lock(&self.0.listed).clone()
        }

        fn libraries(&self) -> Vec<Location> {
            if let Some(wait) = &*lock(&self.0.libraries) {
                wait.recv().unwrap();
            }
            vec![location(LocationKind::Library, "a".into(), "a".into())]
        }

        fn check(&self, location: &Location) -> Facts {
            self.0.checks.fetch_add(1, Ordering::Relaxed);
            let online = match location.kind {
                LocationKind::Network => lock(&self.0.answer).recv().unwrap(),
                _ => true,
            };
            let drive = location.kind != LocationKind::KnownFolder;
            let free = f64::from(self.0.free.load(Ordering::Relaxed));
            Facts {
                online,
                label: drive.then(|| drive_label("Name", &location.path)),
                total_bytes: drive.then_some(100.0),
                free_bytes: drive.then_some(free),
            }
        }

        fn watch(&self, changed: Changed) {
            *lock(&self.0.changed) = Some(changed);
        }
    }

    impl Sample {
        fn checks(&self) -> u32 {
            self.0.checks.load(Ordering::Relaxed)
        }

        fn changed(&self, change: Change) {
            lock(&self.0.changed).as_ref().unwrap()(change);
        }
    }

    /// `Z:` is on the network.
    fn drive(letter: char) -> Location {
        let kind = match letter {
            'Z' => LocationKind::Network,
            _ => LocationKind::Fixed,
        };
        location(kind, format!("{letter}:\\"), format!("{letter}:"))
    }

    fn folder(known: KnownFolder, path: &str) -> Location {
        Location {
            known: Some(known),
            ..location(LocationKind::KnownFolder, path.into(), format!("{known:?}"))
        }
    }

    struct Test {
        source: Sample,
        answer: Sender<bool>,
        events: Arc<Events>,
        runtime: Runtime,
        places: Arc<Places<Sample>>,
    }

    struct Commands(Arc<Places<Sample>>);

    impl Module for Commands {
        fn name(&self) -> &'static str {
            "browse"
        }
        fn register(self: Arc<Self>, builder: &mut Builder) {
            builder.command::<GetLocations>(move |context, _| Ok(self.0.get(context)));
        }
    }

    /// Fixed drives always answer within the longer grace, which is then never waited in full.
    fn test(listed: Vec<Location>, grace: Duration, settle: Duration) -> Test {
        let (send, answer) = channel();
        let source = Sample(Arc::new(Inner {
            listed: Mutex::new(listed),
            answer: Mutex::new(answer),
            libraries: Mutex::default(),
            checks: AtomicU32::new(0),
            free: AtomicU32::new(50),
            changed: Mutex::default(),
        }));
        let places = Arc::new(Places::new(source.clone(), grace, settle));
        let events = Arc::new(Events::default());
        let builder = Builder::new().module(Commands(places.clone()));
        Test {
            source,
            answer: send,
            runtime: builder.build(events.clone()),
            events,
            places,
        }
    }

    impl Test {
        fn get(&self) -> Vec<Location> {
            let context = self.runtime.context();
            context.call::<GetLocations>(Empty {}).unwrap().items
        }

        fn idle(&self) -> bool {
            lock(&self.places.shared.known).asking.is_empty()
        }
    }

    fn until(done: impl Fn() -> bool) {
        let start = Instant::now();
        while !done() {
            assert!(start.elapsed() < LONG, "takes too long");
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    fn states(items: &[Location]) -> Vec<(&str, bool, bool)> {
        let states = items.iter();
        states
            .map(|item| (item.label.as_str(), item.online, item.checking))
            .collect()
    }

    #[test]
    fn a_place_that_does_not_answer_delays_only_itself() {
        // Enough for `C:` on a busy computer; waited in full for `Z:`.
        let grace = Duration::from_millis(500);
        let test = test(vec![drive('C'), drive('Z')], grace, Duration::ZERO);
        let start = Instant::now();
        let items = test.get();
        assert!(start.elapsed() < Duration::from_secs(5));
        let expected = [
            ("Name (C:)", true, false),
            ("Z:", false, true),
            ("a", false, false),
        ];
        assert_eq!(states(&items), expected);

        // Asked for again and again, it still occupies one thread only.
        for _ in 0..3 {
            test.get();
        }
        assert_eq!(test.source.checks(), 4 + 1);
        assert!(lock(&test.events.0).is_empty(), "nothing new so far");

        test.answer.send(true).unwrap();
        until(|| !lock(&test.events.0).is_empty());
        assert_eq!(states(&test.events.last())[1], ("Name (Z:)", true, false));
        assert!(test.idle());
        assert_eq!(test.source.checks(), 4 + 1);
    }

    #[test]
    fn the_folder_of_the_libraries_delays_only_the_libraries() {
        let grace = Duration::from_millis(500);
        let linux = location(LocationKind::Linux, "l".into(), "l".into());
        let test = test(vec![drive('C'), linux], grace, Duration::ZERO);
        let (send, wait) = channel();
        *lock(&test.source.0.libraries) = Some(wait);
        let paths = |items: Vec<Location>| -> Vec<String> {
            items.into_iter().map(|item| item.path).collect()
        };
        assert_eq!(paths(test.get()), ["C:\\", "l"]);
        send.send(()).unwrap();
        until(|| test.idle() && paths(test.events.last()) == ["C:\\", "a", "l"]);
    }

    #[test]
    fn places_with_the_same_path_stay_apart() {
        let listed = vec![
            drive('D'),
            folder(KnownFolder::Documents, "D:\\"),
            folder(KnownFolder::Pictures, "E:\\Media"),
            folder(KnownFolder::Videos, "e:\\media"),
        ];
        let test = test(listed, LONG, Duration::ZERO);
        // At first, asked for again, and after a change.
        for round in 1..=3 {
            let items = test.get();
            let expected = [
                ("Name (D:)", true, false),
                ("Documents", true, false),
                ("Pictures", true, false),
                ("Videos", true, false),
            ];
            assert_eq!(states(&items)[..4], expected, "{round}");
            assert_eq!(items[1].known, Some(KnownFolder::Documents));
            assert_eq!(items[3].known, Some(KnownFolder::Videos));
            assert_eq!(
                (items[0].free_bytes, items[1].free_bytes),
                (Some(50.0), None)
            );
            test.source.changed(Change::Places);
        }
        // One thread for each path: `D:` is asked as the drive, which tells more.
        assert_eq!(test.source.checks(), 6 * 2);
    }

    #[test]
    fn a_change_during_a_check_is_not_missed() {
        let test = test(vec![drive('Z')], Duration::from_millis(20), Duration::ZERO);
        assert_eq!(states(&test.get())[0], ("Z:", false, true));
        // The connection is back while the old check still waits for it.
        test.source.changed(Change::Places);
        test.source.changed(Change::Places);
        assert_eq!(test.source.checks(), 1);
        test.answer.send(false).unwrap();
        test.answer.send(true).unwrap();
        until(|| test.idle());
        until(|| states(&test.events.last())[0] == ("Name (Z:)", true, false));
        assert_eq!(test.source.checks(), 2);
    }

    #[test]
    fn a_letter_that_stands_for_another_place_is_asked_again() {
        let test = test(vec![drive('Z')], Duration::from_millis(20), Duration::ZERO);
        test.get();
        let fixed = LocationKind::Fixed;
        *lock(&test.source.0.listed) = vec![location(fixed, "Z:\\".into(), "Z:".into())];
        // Of the network drive, which is still being asked.
        test.answer.send(false).unwrap();
        until(|| test.idle());
        assert_eq!(states(&test.get())[0], ("Name (Z:)", true, false));
        // Back again: what is known about the disk does not count.
        *lock(&test.source.0.listed) = vec![drive('Z')];
        assert_eq!(states(&test.get())[0], ("Z:", false, true));
        test.answer.send(true).unwrap();
        until(|| test.idle());
    }

    /// Threads that end their checks at the same time as others begin some.
    #[test]
    fn no_place_is_left_in_doubt() {
        let test = test(vec![drive('C')], Duration::ZERO, Duration::ZERO);
        test.get();
        std::thread::scope(|scope| {
            for changes in 0..4 {
                let test = &test;
                scope.spawn(move || {
                    for i in 0..100 {
                        let there = (i + changes) % 2 == 0;
                        *lock(&test.source.0.listed) = match there {
                            true => vec![drive('C'), drive('D')],
                            false => vec![drive('C')],
                        };
                        let context = test.runtime.context();
                        test.places.shared.refresh(context, Some(&Change::Places));
                    }
                });
            }
        });
        until(|| test.idle());
        let items = lock(&test.places.shared.known).items();
        assert!(items.iter().all(|item| !item.checking), "{items:?}");
    }

    #[test]
    fn changes_are_announced_and_other_disks_are_left_alone() {
        let test = test(vec![drive('C'), drive('D')], LONG, Duration::ZERO);
        let checks = || test.source.checks();
        test.get();
        assert_eq!(checks(), 2);

        // Only `D:`, and nothing is sent because its space is the same.
        test.source.changed(Change::Drives(1 << 3));
        assert_eq!(checks(), 3);
        assert!(lock(&test.events.0).is_empty());
        test.source.0.free.store(40, Ordering::Relaxed);
        test.source.changed(Change::Drives(1 << 3));
        let free = |items: &[Location]| -> Vec<Option<f64>> {
            items.iter().map(|item| item.free_bytes).collect()
        };
        assert_eq!(free(&test.events.last())[..2], [Some(50.0), Some(40.0)]);
        assert_eq!(test.events.last()[1].total_bytes, Some(100.0));

        lock(&test.source.0.listed).push(drive('Z'));
        test.answer.send(true).unwrap();
        test.source.changed(Change::Places);
        assert_eq!(checks(), 5);
        assert!(test.events.last()[2].online);

        lock(&test.source.0.listed).pop();
        test.source.changed(Change::Places);
        assert_eq!(checks(), 5);
        assert_eq!(test.events.last().len(), 2 + 1);
    }

    /// Such as one that has been unlocked.
    #[test]
    fn a_disk_that_could_not_be_read_is_asked_again() {
        let mut disk = drive('D');
        assert!(Change::Places.concerns(&disk));
        disk.online = true;
        assert!(!Change::Places.concerns(&disk));
        assert!(Change::Places.concerns(&drive('Z')));
        assert!(Change::Drives(1 << 3).concerns(&disk) && !Change::Drives(1 << 2).concerns(&disk));
    }

    #[test]
    fn a_list_for_one_window_is_news_for_the_others() {
        let test = test(vec![drive('C')], LONG, Duration::ZERO);
        test.get();
        lock(&test.source.0.listed).push(drive('D'));
        assert_eq!(test.get().len(), 3);
        assert_eq!(test.events.last().len(), 3);
        assert_eq!(lock(&test.events.0).len(), 1);
    }

    #[test]
    fn a_connection_that_someone_else_notices_is_asked_about() {
        let share = |path: &str| location(LocationKind::Cloud, path.into(), path.into());
        let listed = vec![drive('C'), share(r"\\nas\studio\a"), share(r"\\nas\other")];
        let test = test(listed, LONG, Duration::ZERO);
        let context = test.runtime.context();
        test.places.connection_changed(context, r"\\nas\studio");
        assert_eq!(test.source.checks(), 0, "nobody has asked for the list");
        test.get();
        test.source.0.free.store(40, Ordering::Relaxed);
        test.places.connection_changed(context, r"\\NAS\studio\b\c");
        until(|| {
            test.events
                .last()
                .get(1)
                .is_some_and(|a| a.free_bytes == Some(40.0))
        });
        assert_eq!(test.source.checks(), 3 + 1);
    }

    #[test]
    fn an_event_does_not_overtake_an_older_answer() {
        // The answer needs a moment to arrive.
        let settle = Duration::from_millis(300);
        let test = test(vec![drive('Z')], Duration::ZERO, settle);
        let items = test.get();
        let given = Instant::now();
        assert!(items[0].checking);
        test.answer.send(true).unwrap();
        until(|| !lock(&test.events.0).is_empty());
        assert!(given.elapsed() > settle / 2, "{:?}", given.elapsed());
        assert!(test.events.last()[0].online);
    }

    #[test]
    fn a_drive_without_a_name_shows_its_letter() {
        assert_eq!(drive_label("工作", "D:\\"), "工作 (D:)");
        assert_eq!(drive_label("  ", "D:\\"), "D:");
    }
}
