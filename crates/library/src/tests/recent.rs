//! Recent items and searches, and what the user has decided about them.

use super::*;
use gf_contracts::FileKind;
use gf_contracts::settings::SettingsChanged;
use serde_json::Value;
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};

const WAIT: Duration = Duration::from_secs(5);
const KEEP: &str = "settings.keepRecent";
const DAYS: &str = "settings.historyDays";
/// Settings and excluded folders that change during a test.
struct Decisions {
    settings: Mutex<BTreeMap<String, Value>>,
    excluded: Mutex<Result<Vec<String>>>,
    /// The next question for the excluded folders waits for this.
    gate: Mutex<Option<Receiver<()>>>,
    waiting: AtomicU32,
    asked: AtomicU32,
}

struct Deciding {
    decisions: Arc<Decisions>,
    search: bool,
}

impl Module for Deciding {
    fn name(&self) -> &'static str {
        "deciding"
    }
    fn register(self: Arc<Self>, builder: &mut Builder) {
        let decisions = self.decisions.clone();
        builder.command::<GetSettings>(move |_, _| {
            decisions.asked.fetch_add(1, Ordering::SeqCst);
            let values = lock(&decisions.settings).clone();
            Ok(SettingsMap { values })
        });
        if !self.search {
            return;
        }
        let decisions = self.decisions.clone();
        builder.command::<GetIndexStatus>(move |_, _| {
            decisions.asked.fetch_add(1, Ordering::SeqCst);
            let gate = lock(&decisions.gate).take();
            if let Some(gate) = gate {
                decisions.waiting.fetch_add(1, Ordering::SeqCst);
                let _ = gate.recv();
            }
            Ok(index_status(&lock(&decisions.excluded).clone()?, 0.0))
        });
    }
}

fn failure<T>() -> Result<T> {
    Err(ErrorCode::Internal.into())
}

struct World {
    test: Test,
    decisions: Arc<Decisions>,
}

impl World {
    fn new(name: &str) -> Self {
        Self::with(name, Ok(vec![]), true)
    }

    fn with(name: &str, excluded: Result<Vec<String>>, search: bool) -> Self {
        let folder = new_folder(&format!("recent-{name}"));
        let decisions = Arc::new(Decisions {
            settings: Mutex::default(),
            excluded: Mutex::new(excluded),
            gate: Mutex::default(),
            waiting: AtomicU32::new(0),
            asked: AtomicU32::new(0),
        });
        let library = Library::new(folder.join("data").join("library.db"));
        let inner = library.0.clone();
        let events = Arc::new(Events::default());
        let deciding = Deciding {
            decisions: decisions.clone(),
            search,
        };
        let runtime = Builder::new()
            .module(library)
            .module(deciding)
            .build(events.clone());
        let test = Test {
            folder,
            library: inner,
            events,
            runtime,
            owner: true,
        };
        Self { test, decisions }
    }

    /// As the settings module does it: stored first, then the event.
    fn set(&self, key: &str, value: Value) {
        let values = BTreeMap::from([(key.to_owned(), value)]);
        lock(&self.decisions.settings).extend(values.clone());
        let reset = vec![];
        let context = self.test.runtime.context();
        context.emit(SettingsChanged { values, reset });
    }

    fn reset(&self, key: &str) {
        lock(&self.decisions.settings).remove(key);
        self.test.runtime.context().emit(SettingsChanged {
            values: BTreeMap::new(),
            reset: strings(&[key]),
        });
    }

    fn exclude(&self, excluded: &[&str]) {
        *lock(&self.decisions.excluded) = Ok(strings(excluded));
        let context = self.test.runtime.context();
        context.emit(index_status(&strings(excluded), 0.0));
    }

    fn frequent(&self) -> Vec<String> {
        let found = self.test.ask::<GetFrequent>(RecentQuery { limit: 50 });
        let items = found.unwrap().items.into_iter();
        items.map(|item| item.path).collect()
    }

    fn history(&self) -> Vec<String> {
        let found = self
            .test
            .ask::<GetSearchHistory>(RecentQuery { limit: 1000 });
        found.unwrap().texts
    }

    fn search(&self, text: &str) {
        let text = text.into();
        self.test.ask::<RecordSearch>(SearchText { text }).unwrap();
    }

    fn sql(&self, change: &str) {
        let context = self.test.runtime.context();
        let run = |data: &Connection, _: &mut Changes| Ok(data.execute_batch(change)?);
        self.test.library.write(context, run).unwrap();
    }

    fn count(&self, table: &str) -> i64 {
        let ask = |data: &Connection| {
            let count = format!("SELECT count(*) FROM {table}");
            Ok(data.query_row(&count, [], |row| row.get(0))?)
        };
        let context = self.test.runtime.context();
        self.test.library.read(context, ask).unwrap()
    }

    /// Sends a request from a window, without waiting for its answer.
    fn send<C: Command>(&self, params: C::Params) -> Receiver<String> {
        let (done, answer) = channel();
        let message = json!({ "id": 1, "method": C::NAME, "params": json!(params) });
        let answered = move |text| {
            let _ = done.send(text);
        };
        let window = WindowId(1);
        let runtime = &self.test.runtime;
        runtime.receive(window, message.to_string(), answered);
        answer
    }

    fn send_open(&self, path: &str) -> Receiver<String> {
        let paths = strings(&[path]);
        self.send::<RecordOpened>(PathsParams { paths })
    }

    /// Lets the next request that needs the decisions wait, as one for a slow drive does.
    fn block(&self) -> Sender<()> {
        let (release, gate) = channel();
        *lock(&self.decisions.gate) = Some(gate);
        self.decisions.waiting.store(0, Ordering::SeqCst);
        release
    }

    fn wait_until_blocked(&self) {
        let start = Instant::now();
        while self.decisions.waiting.load(Ordering::SeqCst) == 0 {
            assert!(start.elapsed() < WAIT, "nothing waits");
            std::thread::sleep(Duration::from_millis(1));
        }
    }
}

fn answered(answer: &Receiver<String>) {
    let text = answer.recv_timeout(WAIT).expect("an answer in time");
    assert!(text.contains("result"), "{text}");
}

#[test]
fn nothing_is_recorded_or_shown_while_recent_items_are_turned_off() {
    let world = World::new("off");
    let test = &world.test;
    let (before, during) = (test.file("before.txt"), test.file("during.txt"));
    let folder = text(&test.folder);
    test.open(&[&folder, &before]);
    assert_eq!(world.frequent(), [folder.as_str()]);

    world.set(KEEP, json!(false));
    test.open(&[&during, &folder]);
    assert!(test.recent().is_empty());
    assert!(world.frequent().is_empty());
    assert_eq!(world.count("recent"), 2);

    // What was recorded before was only hidden.
    world.set(KEEP, json!(true));
    assert_eq!(test.recent(), [before.as_str(), folder.as_str()]);
    assert_eq!(world.frequent(), [folder.as_str()]);
}

#[test]
fn opening_a_file_creates_no_database_while_recent_items_are_turned_off() {
    let world = World::new("off-new");
    world.set(KEEP, json!(false));
    world.test.open(&[&world.test.file("a.txt")]);
    assert!(!world.test.database().exists());
}

#[test]
fn hidden_items_still_become_too_old_and_can_be_cleared() {
    let world = World::new("off-old");
    let test = &world.test;
    let (old, new) = (test.file("old.txt"), test.file("new.txt"));
    test.open(&[&old, &new]);
    world.set(KEEP, json!(false));
    world.sql(&format!(
        "UPDATE recent SET opened_ms = opened_ms - {} WHERE path LIKE '%old.txt'",
        31 * DAY_MS
    ));
    test.look();
    assert_eq!(world.count("recent"), 1);
    test.ask::<ClearRecent>(ClearRecentParams::default())
        .unwrap();
    world.set(KEEP, json!(true));
    assert!(test.recent().is_empty());
}

#[test]
fn nothing_is_excluded_when_there_is_no_search_module() {
    let world = World::with("no-search", Ok(vec![]), false);
    let path = world.test.file("a.txt");
    world.test.open(&[&path]);
    assert_eq!(world.test.recent(), [path.as_str()]);
}

#[test]
fn nothing_is_recorded_or_shown_before_the_excluded_folders_are_known() {
    let world = World::with("unknown", failure(), true);
    let test = &world.test;
    let (a, b) = (test.file("a.txt"), test.file("b.txt"));
    test.open(&[&a]);
    assert!(test.recent().is_empty());

    world.exclude(&[]);
    assert!(test.recent().is_empty());
    test.open(&[&b]);
    assert_eq!(test.recent(), [b.as_str()]);
}

#[test]
fn the_last_known_excluded_folders_count_while_there_is_no_answer() {
    let world = World::new("last-known");
    let test = &world.test;
    let (seen, hidden) = (test.file("seen.txt"), test.file("secret/a.txt"));
    let later = test.file("secret/b.txt");
    test.open(&[&seen, &hidden]);
    world.exclude(&[&text(&test.folder.join("secret"))]);
    assert_eq!(test.recent(), [seen.as_str()]);

    *lock(&world.decisions.excluded) = failure();
    let new = test.file("new.txt");
    test.open(&[&later, &new]);
    assert_eq!(test.recent(), [new.as_str(), seen.as_str()]);
    assert_eq!(world.count("recent"), 3);
}

#[test]
fn a_changed_decision_is_announced_once_and_only_when_it_matters() {
    let world = World::new("announced");
    let test = &world.test;
    let secret = text(&test.folder.join("secret"));
    test.open(&[&test.file("a.txt")]);
    assert_eq!(test.recent().len(), 1);
    test.settle();
    test.events();
    let asked = world.decisions.asked.load(Ordering::SeqCst);
    let announced = |what: &str| {
        let [changed] = &test.events()[..] else {
            panic!("one event for {what}")
        };
        assert!(changed.recent && changed.searches, "{what}");
        assert!(!changed.tags && !changed.favorites && !changed.more);
    };

    world.set(KEEP, json!(false));
    announced("turning off");
    world.reset(KEEP);
    announced("the default");
    world.set(DAYS, json!(7));
    announced("another time");
    world.exclude(&[&secret, r"D:\b"]);
    announced("excluded folders");

    // None of this makes a difference.
    world.set("settings.theme", json!("dark"));
    world.set(KEEP, json!(true));
    world.set(DAYS, json!(7));
    world.reset(KEEP);
    world.exclude(&[r"d:\B\", &secret]);
    let progress = index_status(&strings(&[&secret, r"D:\b"]), 5.0);
    test.runtime.context().emit(progress);
    assert!(test.events().is_empty());

    // Whoever changes a setting does not wait for other modules or the disk.
    assert_eq!(world.decisions.asked.load(Ordering::SeqCst), asked);
}

#[test]
fn a_change_that_a_request_finds_first_is_announced_too() {
    let world = World::new("found");
    world.test.open(&[&world.test.file("a.txt")]);
    assert_eq!(world.test.recent().len(), 1);
    world.test.settle();
    world.test.events();
    // Stored, but the event is still on its way.
    lock(&world.decisions.settings).insert(KEEP.into(), json!(false));
    assert!(world.test.recent().is_empty());
    let changed = world.test.events();
    assert!(changed.len() == 1 && changed[0].recent && changed[0].searches);
}

#[test]
fn decisions_leave_an_unused_library_alone() {
    let world = World::new("unused");
    world.set(KEEP, json!(false));
    world.set(DAYS, json!(7));
    world.exclude(&[r"D:\a"]);
    world.test.settle();
    assert!(!world.test.database().exists());
    assert!(lock(&world.test.library.data).is_none());
    assert!(world.test.events().is_empty());
}

#[test]
fn a_list_follows_a_decision_that_was_made_while_it_was_put_together() {
    let world = World::new("meanwhile");
    world.test.open(&[&world.test.file("a.txt")]);
    let release = world.block();
    let query = RecentItemsQuery {
        limit: 5,
        folders: None,
    };
    let answer = world.send::<GetRecent>(query);
    world.wait_until_blocked();
    world.set(KEEP, json!(false));
    drop(release);
    let text = answer.recv_timeout(WAIT).unwrap();
    assert!(text.contains(r#""items":[]"#), "{text}");
}

#[test]
fn many_opened_folders_leave_the_recent_files() {
    let world = World::new("kinds");
    let test = &world.test;
    let file = test.file("a.txt");
    test.open(&[&file]);
    let folders: Vec<String> = (0..1001)
        .map(|i| {
            let folder = test.folder.join(format!("many/{i}"));
            fs::create_dir_all(&folder).unwrap();
            text(&folder)
        })
        .collect();
    let paths = folders.clone();
    test.ask::<RecordOpened>(PathsParams { paths }).unwrap();
    let query = RecentItemsQuery {
        limit: 5000,
        folders: None,
    };
    let found = test.ask::<GetRecent>(query).unwrap().items;
    assert_eq!(found.len(), 1001);
    assert_eq!(found[1000].path, file);
    // The first folder is the oldest one.
    assert!(!found.iter().any(|item| item.path == folders[0]));
}

#[test]
fn missing_items_are_left_out_until_they_are_back() {
    let world = World::new("missing");
    let test = &world.test;
    let file = test.file("a.txt");
    let folder = text(&test.folder);
    test.open(&[&file, &folder]);
    let miss = || world.sql(&format!("UPDATE recent SET missing_ms = {}", now_ms()));
    // Otherwise the background could find that they are there.
    test.settle();
    miss();
    assert!(test.recent().is_empty());
    assert!(world.frequent().is_empty());

    world.sql("UPDATE recent SET missing_ms = NULL");
    assert_eq!(test.recent(), [folder.as_str(), file.as_str()]);
    assert_eq!(world.frequent(), [folder.as_str()]);

    // What can be opened is there.
    miss();
    test.open(&[&file]);
    assert_eq!(test.recent()[0], file);
}

#[test]
fn clearing_does_not_wait_for_slow_drives_and_nothing_comes_back() {
    let world = World::new("clear");
    let test = &world.test;
    let [before, slow, queued, after] = ["before", "slow", "queued", "after"].map(|n| test.file(n));
    test.open(&[&before]);
    let release = world.block();
    let first = world.send_open(&slow);
    world.wait_until_blocked();
    let second = world.send_open(&queued);
    answered(&world.send::<ClearRecent>(ClearRecentParams::default()));
    assert!(test.recent().is_empty());
    let third = world.send_open(&after);
    drop(release);
    [first, second, third].iter().for_each(answered);
    assert_eq!(test.recent(), [after.as_str()]);
}

#[test]
fn removing_an_item_does_not_wait_for_slow_drives_and_it_does_not_come_back() {
    let world = World::new("forget");
    let test = &world.test;
    let (slow, other) = (test.file("slow"), test.file("other"));
    test.open(&[&slow]);
    let release = world.block();
    let first = world.send_open(&slow);
    world.wait_until_blocked();
    let second = world.send_open(&other);
    let paths = vec![slow.clone()];
    answered(&world.send::<ForgetRecent>(PathsParams { paths }));
    answered(&second);
    assert_eq!(test.recent(), [other.as_str()]);
    drop(release);
    answered(&first);
    assert_eq!(test.recent(), [other.as_str()]);
    answered(&world.send_open(&slow));
    assert_eq!(test.recent(), [slow.as_str(), other.as_str()]);
}

#[test]
fn an_item_that_was_removed_with_many_others_does_not_come_back() {
    let world = World::new("forget-many");
    let test = &world.test;
    let slow = test.file("slow");
    let release = world.block();
    let first = world.send_open(&slow);
    world.wait_until_blocked();
    let others = (0..3000).map(|i| format!(r"D:\{i}"));
    let paths = std::iter::once(slow.clone()).chain(others).collect();
    answered(&world.send::<ForgetRecent>(PathsParams { paths }));
    drop(release);
    answered(&first);
    assert!(test.recent().is_empty());
    answered(&world.send_open(&slow));
    assert_eq!(test.recent(), [slow.as_str()]);
}

#[test]
fn items_stay_in_the_order_in_which_they_were_opened() {
    let world = World::new("order");
    let test = &world.test;
    let (slow, fast) = (test.file("slow"), test.file("fast"));
    let release = world.block();
    let first = world.send_open(&slow);
    world.wait_until_blocked();
    let second = world.send_open(&fast);
    drop(release);
    [first, second].iter().for_each(answered);
    assert_eq!(test.recent(), [fast.as_str(), slow.as_str()]);
}

#[test]
fn what_is_opened_after_clearing_stays() {
    let world = World::new("after");
    let test = &world.test;
    let (old, new) = (test.file("old"), test.file("new"));
    for _ in 0..30 {
        test.open(&[&old]);
        // Both wait for the database, and either can get it first.
        let data = lock(&test.library.data);
        let clear = world.send::<ClearRecent>(ClearRecentParams::default());
        let open = world.send_open(&new);
        std::thread::sleep(Duration::from_millis(5));
        drop(data);
        answered(&clear);
        answered(&open);
        assert_eq!(test.recent(), [new.as_str()]);
    }
}

#[test]
fn what_is_too_old_to_be_shown_is_deleted_and_nothing_else() {
    let world = World::new("too-old");
    let test = &world.test;
    let (old, new) = (test.file("old.txt"), test.file("new.txt"));
    // Half a day from the limit: tests do not choose the present.
    for (limit, half_days, left) in [(0, 9999, 2), (7, 13, 2), (7, 15, 1)] {
        world.set(DAYS, json!(limit));
        test.open(&[&old, &new]);
        world.search("old");
        world.search("new");
        let then = now_ms() - half_days * DAY_MS / 2;
        world.sql(&format!(
            "UPDATE recent SET opened_ms = {then} WHERE path LIKE '%old.txt';
             UPDATE search_history SET at_ms = {then} WHERE text = 'old'"
        ));
        assert_eq!(test.recent(), [new.as_str(), old.as_str()][..left]);
        assert_eq!(world.history(), ["new", "old"][..left]);
        test.look();
        assert_eq!(world.count("recent"), left as i64);
        assert_eq!(world.count("search_history"), left as i64);
    }
}

#[test]
fn recent_items_can_be_only_files_or_only_folders() {
    let world = World::new("only");
    let test = &world.test;
    let (file, folder) = (test.file("a.txt"), text(&test.folder));
    test.open(&[&file, &folder]);
    assert_eq!(test.latest(Some(false)), [file.as_str()]);
    assert_eq!(test.latest(Some(true)), [folder.as_str()]);
    assert_eq!(test.latest(None), [folder.as_str(), file.as_str()]);
    // Folders do not count when only files are wanted.
    let query = RecentItemsQuery {
        limit: 1,
        folders: Some(false),
    };
    let found = test.ask::<GetRecent>(query).unwrap();
    assert_eq!(found.items[0].kind, FileKind::Text);
    assert_eq!((found.items.len(), found.total), (1, 1));
    let query = RecentItemsQuery {
        limit: 1,
        folders: None,
    };
    let found = test.ask::<GetRecent>(query).unwrap();
    assert_eq!(found.items[0].kind, FileKind::Folder);
    assert_eq!((found.items.len(), found.total), (1, 2));
}

#[test]
fn only_what_was_used_last_since_a_time_is_cleared() {
    let world = World::new("since");
    let test = &world.test;
    let files = ["old", "secret-new"].map(|name| test.file(&format!("{name}/a.txt")));
    let folders = ["old", "secret-new"].map(|name| test.at(name));
    let [old, new] = [0, 1].map(|i| [folders[i].as_str(), files[i].as_str()]);
    let hour = 60 * 60 * 1000;
    let since = |ms| ClearRecentParams { since_ms: Some(ms) };
    test.open(&old);
    // The folder was opened before, too.
    test.open(&new[..1]);
    world.sql(&format!("UPDATE recent SET opened_ms = opened_ms - {hour}"));
    let limit = now_ms();
    test.open(&new);
    // It is only not shown.
    let deleted = test.file("secret-new/deleted.txt");
    test.open(&[&deleted]);
    test.happens(&[], &[], &[&deleted]);
    test.settle();
    test.events();

    test.ask::<ClearRecent>(since(now_ms() + hour)).unwrap();
    assert!(test.events().is_empty());
    assert_eq!(world.count("recent"), 5);
    test.ask::<ClearRecent>(since(limit)).unwrap();
    assert!(test.events()[0].recent);
    assert_eq!(test.recent(), [old[1], old[0]]);
    assert_eq!(world.frequent(), [old[0]]);
    assert_eq!(test.containing("secret"), Vec::<PathBuf>::new());

    // The time itself is included.
    let opened = "SELECT opened_ms FROM recent ORDER BY opened_ms DESC";
    let last = test.number(opened);
    test.ask::<ClearRecent>(since(last)).unwrap();
    assert_eq!(test.recent(), [old[0]]);
}

#[test]
fn hidden_folders_are_not_among_the_frequent_ones() {
    let world = World::new("hidden");
    let test = &world.test;
    let folders = ["a", "b", "b/c"].map(|name| {
        test.file(&format!("{name}/x"));
        text(&test.folder.join(name))
    });
    let [a, b, c] = &folders;
    test.open(&[a, b, c]);
    let hide = |paths: &[&str]| {
        let paths = strings(paths);
        test.ask::<SetHiddenFolders>(HiddenFolders { paths })
            .unwrap();
    };
    let hidden = || test.ask::<GetHiddenFolders>(Empty {}).unwrap().paths;
    test.settle();
    test.events();
    hide(&[b]);
    assert!(test.events()[0].recent);
    hide(&[b]);
    assert!(test.events().is_empty());
    assert_eq!(hidden(), [b.as_str()]);
    assert_eq!(world.frequent().len(), 2);
    assert!(!world.frequent().contains(b));
    assert_eq!(test.recent().len(), 3);

    // It stays hidden under its new name, and when it comes back.
    test.look();
    let (moved, bin) = (test.at("moved"), test.at("bin"));
    fs::rename(b, &moved).unwrap();
    test.happens(&[], &[(b, &moved)], &[]);
    assert_eq!(hidden(), [moved.as_str()]);
    assert_eq!(world.frequent().len(), 2);
    fs::rename(&moved, &bin).unwrap();
    test.happens(&[], &[], &[&moved]);
    assert!(hidden().is_empty());
    fs::rename(&bin, &moved).unwrap();
    test.restores(&[(&moved, &moved)], &[]);
    assert_eq!(hidden(), [moved.as_str()]);
    fs::rename(&moved, b).unwrap();
    test.look();
    assert_eq!(hidden(), [b.as_str()]);
    hide(&[]);
    assert_eq!(world.frequent().len(), 3);
}

#[test]
fn a_search_that_the_user_removes_is_in_no_file_any_more() {
    let world = World::new("forget-search");
    let test = &world.test;
    for text in ["kept", "secret words", "other"] {
        world.search(text);
    }
    let text = " secret words ".into();
    test.settle();
    test.events();
    test.ask::<ForgetSearch>(SearchText { text }).unwrap();
    assert!(test.events()[0].searches);
    assert_eq!(world.history(), ["other", "kept"]);
    assert_eq!(test.containing("secret words"), Vec::<PathBuf>::new());
    // It was not there.
    let text = "none".into();
    test.ask::<ForgetSearch>(SearchText { text }).unwrap();
    assert!(test.events().is_empty());
}

#[test]
fn nothing_waits_for_a_file_on_a_slow_drive() {
    let world = World::new("slow");
    let test = &world.test;
    let [before, slow, after] = ["before", "slow", "after"].map(|name| test.file(name));
    test.open(&[&before]);
    let release = world.block();
    let first = world.send_open(&slow);
    world.wait_until_blocked();
    answered(&world.send_open(&after));
    assert_eq!(test.recent(), [after.as_str(), before.as_str()]);
    drop(release);
    answered(&first);
    // In the order in which they were opened.
    let all = [after.as_str(), slow.as_str(), before.as_str()];
    assert_eq!(test.recent(), all);
    // The background asks for the rules as well.
    test.settle();

    let _release = world.block();
    let _first = world.send_open(&slow);
    world.wait_until_blocked();
    let start = Instant::now();
    test.runtime.stop();
    assert!(start.elapsed() < Duration::from_millis(500));
}
