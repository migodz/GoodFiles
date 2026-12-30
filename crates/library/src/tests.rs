use super::*;
use crate::follow as following;
use crate::identity::pretend;
use gf_contracts::ErrorCode;
use gf_contracts::library::{
    AssignTags, ClearRecentParams, ItemRecord, LibraryChanged, PathsParams, RecentItemsQuery,
    RecentQuery, SavedSearch, SearchText, SetFavoritesParams, SetFolderView, SetNote, Tag,
    TagColor, TagParams,
};
use gf_contracts::ops::{PathChange, RestoredItem};
use gf_contracts::search::IndexStatus;
use gf_contracts::settings::SettingsMap;
use gf_contracts::{Command, TaskId, browse::PathParams};
use gf_runtime::{EventData, Runtime, Sink, WindowId, WindowTask};
use serde_json::json;
use std::fs;
use std::hash::{BuildHasher, Hasher, RandomState};
use std::path::Path;

mod follow;
mod kinds;
mod places;
mod recent;
mod restored;
mod store;
mod work;

#[derive(Default)]
struct Events(Mutex<Vec<LibraryChanged>>);

impl Sink for Events {
    fn event(&self, _: Option<WindowId>, name: &'static str, data: EventData) {
        if name == "library.changed" {
            lock(&self.0).push(serde_json::from_value(data).unwrap());
        }
    }
    fn frame(&self, _: WindowId, _: Vec<u8>) {}
    fn run(&self, _: WindowId, _: WindowTask) {}
}

/// Settings and excluded folders, which other modules own.
#[derive(Default)]
struct Others {
    days: Option<u32>,
    excluded: Vec<String>,
}

impl Module for Others {
    fn name(&self) -> &'static str {
        "others"
    }
    fn register(self: Arc<Self>, builder: &mut Builder) {
        let days = self.days;
        builder.command::<GetSettings>(move |_, _| {
            let stored = days.map(|days| ("settings.historyDays".into(), json!(days)));
            Ok(SettingsMap {
                values: stored.into_iter().collect(),
            })
        });
        builder.command::<GetIndexStatus>(move |_, _| Ok(index_status(&self.excluded, 0.0)));
    }
}

/// Only the excluded folders matter here, whatever else the search module tells.
fn index_status(excluded: &[String], disk_bytes: f64) -> IndexStatus {
    serde_json::from_value(json!({
        "locations": [],
        "excluded": excluded,
        "pendingContents": 0,
        "paused": false,
        "diskBytes": disk_bytes,
    }))
    .unwrap()
}

/// The module with a database in a folder of its own, where tests also put files.
struct Test {
    folder: PathBuf,
    library: Arc<Inner>,
    events: Arc<Events>,
    runtime: Runtime,
    /// Removes the folder at the end.
    owner: bool,
}

impl Test {
    fn new(name: &str) -> Self {
        Self::with(name, Others::default())
    }

    fn with(name: &str, others: Others) -> Self {
        Self::start(new_folder(name), others, true)
    }

    fn start(folder: PathBuf, others: Others, owner: bool) -> Self {
        let library = Library::new(folder.join("data").join("library.db"));
        let inner = library.0.clone();
        let events = Arc::new(Events::default());
        let runtime = Builder::new()
            .module(library)
            .module(others)
            .build(events.clone());
        Self {
            folder,
            library: inner,
            events,
            runtime,
            owner,
        }
    }

    /// Another instance with the same database: like another process, or a later start.
    fn again(&self) -> Self {
        Self::start(self.folder.clone(), Others::default(), false)
    }

    fn ask<C: Command>(&self, params: C::Params) -> Result<C::Result> {
        self.runtime.context().call::<C>(params)
    }

    fn file(&self, name: &str) -> String {
        let path = self.folder.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, name).unwrap();
        text(&path)
    }

    fn define(&self, names: &[&str]) {
        let tags = names.iter().map(|name| tag(name)).collect();
        self.ask::<SetTags>(TagList { tags }).unwrap();
    }

    fn delete_tag(&self, tag: &str) {
        let tag = tag.into();
        self.ask::<DeleteTag>(TagParams { tag }).unwrap();
    }

    fn tags(&self) -> Vec<String> {
        let found = self.ask::<GetTags>(Empty {}).unwrap().tags;
        found.into_iter().map(|tag| tag.id).collect()
    }

    fn assign(&self, path: &str, tag: &str) {
        self.ask::<AssignItemTags>(AssignTags {
            paths: vec![path.into()],
            add: vec![tag.into()],
            remove: vec![],
        })
        .unwrap();
    }

    fn note(&self, path: &str, note: &str) {
        let (path, note) = (path.into(), note.into());
        self.ask::<SetItemNote>(SetNote { path, note }).unwrap();
    }

    /// Many notes, which are stored at once: every change by itself waits for the disk.
    fn note_all(&self, notes: impl IntoIterator<Item = (String, String)>) {
        let notes: Vec<_> = notes.into_iter().collect();
        let context = self.runtime.context();
        let store = |data: &Connection, changes: &mut Changes| {
            let mut notes = notes.iter();
            notes.try_for_each(|(path, note)| items::set_note(data, path, note, changes))
        };
        self.library.write(context, store).unwrap();
        self.library.wake(context, false);
    }

    fn record(&self, path: &str) -> Option<ItemRecord> {
        let paths = vec![path.to_owned()];
        let found = self.ask::<GetRecords>(PathsParams { paths }).unwrap();
        found.items.into_iter().next()
    }

    fn noted(&self, path: &str) -> Option<String> {
        self.record(path)?.note
    }

    fn tagged(&self, tag: &str) -> Vec<String> {
        let tag = tag.into();
        let found = self.ask::<FindTagged>(TagParams { tag }).unwrap();
        found.items.into_iter().map(|item| item.path).collect()
    }

    fn favorites(&self) -> Vec<String> {
        let found = self.ask::<GetFavorites>(Empty {}).unwrap();
        found.items.into_iter().map(|item| item.path).collect()
    }

    fn set_favorites(&self, paths: &[&str]) {
        let paths = strings(paths);
        self.ask::<SetFavorites>(SetFavoritesParams { paths })
            .unwrap();
    }

    fn recent(&self) -> Vec<String> {
        self.latest(None)
    }

    fn latest(&self, folders: Option<bool>) -> Vec<String> {
        let limit = 50;
        let found = self.ask::<GetRecent>(RecentItemsQuery { limit, folders });
        let items = found.unwrap().items.into_iter();
        items.map(|item| item.path).collect()
    }

    fn open(&self, paths: &[&str]) {
        let paths = strings(paths);
        self.ask::<RecordOpened>(PathsParams { paths }).unwrap();
        // The backup that follows keeps others from reading the files of the database.
        self.settle();
    }

    /// Reports what an operation has done that has just begun.
    fn happens(&self, created: &[&str], moved: &[(&str, &str)], removed: &[&str]) {
        self.happens_since(now_ms(), created, moved, removed);
    }

    fn happens_since(
        &self,
        started_ms: i64,
        created: &[&str],
        moved: &[(&str, &str)],
        removed: &[&str],
    ) {
        self.runtime.context().emit(ItemsChanged {
            task: TaskId(1),
            started_ms,
            destination: None,
            created: strings(created),
            moved: path_changes(moved),
            restored: vec![],
            removed: strings(removed),
        });
    }

    fn restores(&self, restored: &[(&str, &str)], removed: &[&str]) {
        self.undoes(restored, &[], removed);
    }

    /// Without the time of the deletion.
    fn undoes(&self, restored: &[(&str, &str)], moved: &[(&str, &str)], removed: &[&str]) {
        let restored: Vec<_> = restored
            .iter()
            .map(|&(from, to)| (from, to, None))
            .collect();
        self.brings_back(&restored, moved, removed);
    }

    /// Each item with the time at which it was deleted.
    fn brings_back(
        &self,
        restored: &[(&str, &str, Option<i64>)],
        moved: &[(&str, &str)],
        removed: &[&str],
    ) {
        let item = |&(from, to, deleted_ms): &(&str, &str, _)| RestoredItem {
            from: from.into(),
            to: to.into(),
            deleted_ms,
        };
        self.runtime.context().emit(ItemsChanged {
            task: TaskId(1),
            started_ms: now_ms(),
            destination: None,
            created: vec![],
            moved: path_changes(moved),
            restored: restored.iter().map(item).collect(),
            removed: strings(removed),
        });
    }

    /// Waits until the background has looked at all files.
    fn look(&self) {
        self.settle();
        self.look_after(Duration::ZERO);
        self.library.wake(self.runtime.context(), true);
        self.settle();
    }

    /// Lets the background look at all files as soon as this time has passed and somebody has
    /// asked.
    fn look_after(&self, time: Duration) {
        lock(&self.library.work).all_after = Some(Instant::now() + time);
        self.library.idle.notify_all();
    }

    /// Waits until the background has nothing to do.
    fn settle(&self) {
        let work = lock(&self.library.work);
        let limit = Duration::from_secs(20);
        let (_work, waited) = self
            .library
            .idle
            .wait_timeout_while(work, limit, |work| !work.is_idle())
            .unwrap();
        assert!(!waited.timed_out());
    }

    fn events(&self) -> Vec<LibraryChanged> {
        std::mem::take(&mut lock(&self.events.0))
    }

    fn database(&self) -> PathBuf {
        self.library.file.clone()
    }

    /// The last changes can have come after the backup that the background made.
    fn renew_backup(&self) {
        let file = self.database();
        fs::remove_file(file.with_extension("backup.db")).unwrap();
        crate::store::back_up(&file, &|| false).ok().unwrap();
    }
}

impl Test {
    /// Changes the database directly: time that has passed, or another drive.
    fn set(&self, sql: &str) -> usize {
        self.library
            .write(self.runtime.context(), |data, _| Ok(data.execute(sql, [])?))
            .unwrap()
    }

    fn number(&self, sql: &str) -> i64 {
        self.library
            .read(self.runtime.context(), |data| {
                Ok(data.query_row(sql, [], |row| row.get(0))?)
            })
            .unwrap()
    }

    fn at(&self, name: &str) -> String {
        text(&self.folder.join(name))
    }

    /// A file with a note that is its first name, known to the background.
    fn known(&self, name: &str) -> String {
        let path = self.file(name);
        self.note(&path, name);
        self.settle();
        path
    }

    /// Deletes a file for good. Another one gets its number, where that is given out again, so
    /// that the next file of the test does not look like it.
    fn delete(&self, path: &str) {
        let number = identity::Identity::of(Path::new(path)).unwrap();
        fs::remove_file(path).unwrap();
        for i in 0..20 {
            let next = self.folder.join(format!("deleted-{i}-{}", now_ms()));
            fs::write(&next, "").unwrap();
            let next = identity::Identity::of(&next).unwrap();
            if pretend::is_windows() || next.has_number_of(&number) {
                return;
            }
        }
    }

    /// Another process that writes until the answer is dropped.
    fn busy(&self) -> Connection {
        let data = Connection::open(self.database()).unwrap();
        data.busy_timeout(Duration::from_secs(5)).unwrap();
        data.execute_batch("BEGIN IMMEDIATE").unwrap();
        data
    }

    /// Waits for the background without asking for anything, which could wake it.
    fn wait_until_told(&self, path: &str) {
        let start = Instant::now();
        let told = |event: &LibraryChanged| event.paths.iter().any(|told| told == path);
        while !lock(&self.events.0).iter().any(told) {
            assert!(start.elapsed() < Duration::from_secs(15), "{path}");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn wait_for_note(&self, path: &str, note: &str) {
        let start = Instant::now();
        while self.noted(path).as_deref() != Some(note) {
            assert!(start.elapsed() < Duration::from_secs(10), "{path}");
            std::thread::sleep(Duration::from_millis(5));
        }
    }
}

impl Drop for Test {
    fn drop(&mut self) {
        self.runtime.stop();
        if self.owner {
            let _ = fs::remove_dir_all(&self.folder);
        }
    }
}

/// An empty folder, named as Windows names it: the one for temporary files can have a short name.
/// No other run has used it: one that was interrupted leaves its folders, and processes get the
/// numbers of earlier ones.
fn new_folder(name: &str) -> PathBuf {
    let all = std::env::temp_dir().canonicalize().unwrap();
    let all = PathBuf::from(text(&all).trim_start_matches(r"\\?\"));
    let random = RandomState::new().build_hasher().finish();
    let folder = all.join(format!("gf-library-{name}-{random:016x}"));
    fs::create_dir(&folder).unwrap();
    folder
}

/// Runs `act` for each of them, eight at a time: mostly they wait for the disk or the clock.
fn at_once<T: Sync>(all: &[T], act: impl Fn(&T) + Sync) {
    std::thread::scope(|scope| {
        for first in 0..8 {
            let act = &act;
            scope.spawn(move || all.iter().skip(first).step_by(8).for_each(act));
        }
    });
}

fn path_changes(all: &[(&str, &str)]) -> Vec<PathChange> {
    let change = |(from, to): &(&str, &str)| PathChange {
        from: (*from).into(),
        to: (*to).into(),
    };
    all.iter().map(change).collect()
}

fn text(path: &Path) -> String {
    gf_contracts::path_text(path)
}

/// Counts items that were not there at the last look.
const MISSING: &str = "SELECT count(*) FROM items WHERE missing_ms NOTNULL";

fn strings(all: &[&str]) -> Vec<String> {
    all.iter().map(|&one| one.into()).collect()
}

fn tag(name: &str) -> Tag {
    Tag {
        id: name.into(),
        name: format!("标签 {name}"),
        color: TagColor::Rose,
        sidebar: true,
    }
}

#[test]
fn everything_survives_a_restart() {
    let test = Test::new("restart");
    let path = test.file("样片/海 边.jpg");
    let hidden = Tag {
        sidebar: false,
        ..tag("a")
    };
    let tags = vec![tag("b"), hidden];
    test.ask::<SetTags>(TagList { tags }).unwrap();
    test.assign(&path, "a");
    test.assign(&path, "b");
    test.note(&path, "封面备选\n第二行");
    let folder = text(&test.folder);
    let view = json!({ "sort": "size", "columns": [1, 2] });
    let set = |view| {
        let path = folder.clone();
        test.ask::<SetView>(SetFolderView { path, view }).unwrap();
    };
    set(view.clone());
    test.set_favorites(&[&folder, "D:\\工作"]);
    test.open(&[&path]);
    let search = SavedSearch {
        id: "1".into(),
        name: "合同".into(),
        query: json!({ "text": "ht" }),
    };
    let searches = vec![search];
    test.ask::<SetSavedSearches>(SavedSearches { searches })
        .unwrap();
    let text = "画册".into();
    test.ask::<RecordSearch>(SearchText { text }).unwrap();
    test.runtime.stop();

    let later = test.again();
    let tags = later.ask::<GetTags>(Empty {}).unwrap().tags;
    let names: Vec<_> = tags.iter().map(|tag| tag.name.as_str()).collect();
    assert_eq!(names, ["标签 b", "标签 a"]);
    assert_eq!(tags[0].color, TagColor::Rose);
    assert!(tags[0].sidebar && !tags[1].sidebar);
    let record = later.record(&path).unwrap();
    // In the order of the tag list.
    assert_eq!(record.tags, ["b", "a"]);
    assert_eq!(record.note.as_deref(), Some("封面备选\n第二行"));
    assert_eq!(later.record(&folder).unwrap().view, Some(view));
    assert_eq!(later.favorites(), [&folder, "D:\\工作"]);
    assert_eq!(later.recent(), [path.as_str()]);
    let saved = later.ask::<GetSavedSearches>(Empty {}).unwrap().searches;
    assert_eq!(saved[0].query, json!({ "text": "ht" }));
    let limit = 5;
    let history = later.ask::<GetSearchHistory>(RecentQuery { limit });
    assert_eq!(history.unwrap().texts, ["画册"]);

    // `null` returns to the default, and nothing is left of the record.
    set(json!(null));
    assert!(test.record(&folder).is_none());
}

#[test]
fn a_path_is_found_in_any_spelling_and_answered_as_asked() {
    let test = Test::new("spelling");
    test.define(&["a"]);
    test.assign(r"D:\Projekte\Übung.txt", "a");
    let asked = strings(&[
        r"E:\none",
        r"d:\projekte\ÜBUNG.TXT",
        r"\\?\D:\Projekte\Übung.txt",
    ]);
    let paths = asked.clone();
    let found = test.ask::<GetRecords>(PathsParams { paths }).unwrap();
    let found: Vec<_> = found.items.into_iter().map(|item| item.path).collect();
    assert_eq!(found, asked[1..]);

    let long = format!(r"\\server\share\{}", "长".repeat(400));
    let broken = r"D:\a<D83D>";
    for path in [&long, broken] {
        test.assign(path, "a");
        assert_eq!(test.record(path).unwrap().tags, ["a"]);
    }
    assert_eq!(test.tagged("a").len(), 3);
}

#[test]
fn a_folder_lists_only_what_is_directly_in_it() {
    let test = Test::new("folder");
    for path in [
        r"D:\a",
        r"D:\a\1",
        r"D:\a\2%",
        r"D:\a\b\3",
        r"D:\a_\4",
        r"D:\ab\5",
    ] {
        test.note(path, "x");
    }
    let list = |path: &str| -> Vec<String> {
        let path = path.into();
        let found = test.ask::<GetFolderRecords>(PathParams { path }).unwrap();
        found.items.into_iter().map(|item| item.path).collect()
    };
    assert_eq!(list(r"d:\A\"), [r"D:\a\1", r"D:\a\2%"]);
    assert_eq!(list(r"D:\"), [r"D:\a"]);
    assert_eq!(list(r"D:\a\b\3"), [""; 0]);
}

#[test]
fn requests_that_make_no_sense_are_refused_and_change_nothing() {
    let test = Test::new("refused");
    test.define(&["a"]);
    test.events();
    fn code<T: std::fmt::Debug>(result: Result<T>) -> ErrorCode {
        result.unwrap_err().code
    }
    let set = |tags: Vec<Tag>| test.ask::<SetTags>(TagList { tags });
    assert_eq!(
        code(set(vec![tag("a"), tag("a")])),
        ErrorCode::InvalidRequest
    );
    assert_eq!(code(set(vec![tag("")])), ErrorCode::InvalidRequest);
    let named = |id: &str, name: &str| Tag {
        name: name.into(),
        ..tag(id)
    };
    assert_eq!(code(set(vec![named("b", "  ")])), ErrorCode::InvalidName);
    let same = vec![named("b", "Work"), named("c", " work ")];
    assert_eq!(code(set(same)), ErrorCode::AlreadyExists);
    // Also the name of a tag that is not in the list.
    let known = tag("a").name.to_uppercase();
    let error = code(set(vec![named("b", &known)]));
    assert_eq!(error, ErrorCode::AlreadyExists);
    assert_eq!(test.tags(), ["a"]);

    let assign = |paths: &[&str], add: &str| {
        test.ask::<AssignItemTags>(AssignTags {
            paths: strings(paths),
            add: strings(&[add]),
            remove: vec![],
        })
    };
    assert_eq!(code(assign(&[r"D:\x"], "gone")), ErrorCode::NotFound);
    // The first path is not stored either.
    assert_eq!(code(assign(&[r"D:\x", ""], "a")), ErrorCode::InvalidRequest);
    assert!(test.tagged("a").is_empty());
    let tag = "gone".into();
    let error = test.ask::<FindTagged>(TagParams { tag }).unwrap_err();
    assert_eq!(error.code, ErrorCode::NotFound);

    let search = |id: &str, name: &str| SavedSearch {
        id: id.into(),
        name: name.into(),
        query: json!(1),
    };
    let save = |searches| test.ask::<SetSavedSearches>(SavedSearches { searches });
    let twice = vec![search("1", "a"), search("1", "b")];
    assert_eq!(code(save(twice)), ErrorCode::InvalidRequest);
    assert_eq!(code(save(vec![search("1", "")])), ErrorCode::InvalidName);
    assert!(test.events().is_empty());
}

#[test]
fn an_event_names_what_changed_and_is_sent_only_then() {
    let test = Test::new("events");
    let tags = || TagList {
        tags: vec![tag("a"), tag("b")],
    };
    test.ask::<SetTags>(tags()).unwrap();
    assert!(test.events()[0].tags);
    let mut hidden = tags();
    hidden.tags[0].sidebar = false;
    test.ask::<SetTags>(hidden).unwrap();
    assert!(test.events()[0].tags);
    test.ask::<SetTags>(tags()).unwrap();
    test.events();
    test.ask::<SetTags>(tags()).unwrap();
    test.assign(r"D:\1", "a");
    let [changed] = &test.events()[..] else {
        panic!("one event")
    };
    assert_eq!(changed.paths, [r"D:\1"]);
    assert!(!changed.tags && !changed.more && !changed.favorites && !changed.recent);

    // Nothing of this is new.
    test.assign(r"D:\1", "a");
    test.note(r"D:\1", "  ");
    test.set_favorites(&[]);
    test.ask::<ClearRecent>(ClearRecentParams::default())
        .unwrap();
    test.ask::<ClearSearchHistory>(Empty {}).unwrap();
    test.happens(&[r"D:\5"], &[(r"D:\6", r"D:\7")], &[r"D:\8"]);
    test.settle();
    assert!(test.events().is_empty());

    let paths: Vec<String> = (0..500).map(|i| format!(r"D:\many\{i}")).collect();
    let (add, remove) = (strings(&["b"]), vec![]);
    test.ask::<AssignItemTags>(AssignTags { paths, add, remove })
        .unwrap();
    let [changed] = &test.events()[..] else {
        panic!("one event")
    };
    assert_eq!(changed.paths.len(), 200);
    assert!(changed.more);

    // A deleted tag disappears from its items.
    test.delete_tag("a");
    let changed = test.events().remove(0);
    assert!(changed.tags);
    assert_eq!(changed.paths, [r"D:\1"]);
    assert!(test.record(r"D:\1").is_none());
    test.settle();
    test.events();
    test.delete_tag("a");
    test.settle();
    assert!(test.events().is_empty());
}

/// A window that does not know of a new tag yet must not delete it.
#[test]
fn only_a_tag_that_is_deleted_itself_leaves_its_items() {
    let test = Test::new("tags");
    test.define(&["a", "b", "c", "d"]);
    test.assign(r"D:\1", "c");
    test.assign(r"D:\1", "b");
    test.assign(r"D:\2", "b");
    test.note(r"D:\1", "x");
    // The others stay behind these, in their former order.
    test.define(&["d", "e", "b"]);
    assert_eq!(test.tags(), ["d", "e", "b", "a", "c"]);
    assert_eq!(test.record(r"D:\1").unwrap().tags, ["b", "c"]);
    test.settle();
    test.events();
    test.define(&["d", "e"]);
    test.define(&[]);
    assert!(test.events().is_empty());
    assert_eq!(test.tags(), ["d", "e", "b", "a", "c"]);

    // Also from what waits for a deleted file to come back.
    test.happens(&[], &[], &[r"D:\2"]);
    test.delete_tag("b");
    assert_eq!(test.tags(), ["d", "e", "a", "c"]);
    assert_eq!(test.record(r"D:\1").unwrap().tags, ["c"]);
    test.restores(&[(r"D:\2", r"D:\2")], &[]);
    assert!(test.record(r"D:\2").is_none());
}

/// A window that does not know yet that a tag was deleted must not bring it back.
#[test]
fn a_deleted_tag_is_not_made_again() {
    let test = Test::new("deleted-tags");
    test.define(&["a", "b", "c"]);
    test.assign(r"D:\1", "b");
    test.delete_tag("b");
    test.settle();
    test.events();
    test.define(&["a", "b", "c"]);
    assert_eq!(test.tags(), ["a", "c"]);
    assert!(test.events().is_empty());
    // What else such a window has changed is stored. A new tag can have the name of the old one.
    let named = Tag {
        name: tag("b").name,
        ..tag("d")
    };
    let tags = vec![tag("c"), tag("b"), named, tag("a")];
    test.ask::<SetTags>(TagList { tags }).unwrap();
    assert_eq!(test.tags(), ["c", "d", "a"]);
    let positions = "SELECT max(position) FROM tags";
    assert_eq!(test.number(positions), 2);

    // Also after a restart, and after a repair that knows only the backup.
    test.settle();
    test.runtime.stop();
    test.renew_backup();
    fs::write(test.database(), vec![0x5A; 20_000]).unwrap();
    let later = test.again();
    later.define(&["b", "a"]);
    assert_eq!(later.tags(), ["a", "c", "d"]);

    // For a year.
    later.look();
    later.set(&format!(
        "UPDATE deleted_tags SET at_ms = at_ms - {}",
        364 * DAY_MS
    ));
    later.look();
    later.define(&["b", "a"]);
    assert_eq!(later.tags(), ["a", "c", "d"]);
    later.set(&format!(
        "UPDATE deleted_tags SET at_ms = at_ms - {}",
        2 * DAY_MS
    ));
    later.look();
    assert_eq!(later.number("SELECT count(*) FROM deleted_tags"), 0);
}

#[test]
fn stored_information_follows_a_moved_folder_and_leaves_its_neighbours() {
    let test = Test::new("follows");
    let all = [
        r"D:\a\b",
        r"D:\a\b\x\1.txt",
        r"D:\a\bc",
        r"D:\a\b c\2",
        r"D:\a\B_",
    ];
    for path in all {
        test.note(path, path);
    }
    test.set_favorites(&[r"D:\a\b\x", r"D:\a\bc"]);
    test.events();
    test.happens(&[], &[(r"d:\A\B", r"E:\Neu\100%")], &[]);
    assert_eq!(test.noted(r"E:\Neu\100%").as_deref(), Some(all[0]));
    assert_eq!(test.noted(r"E:\neu\100%\x\1.txt").as_deref(), Some(all[1]));
    for path in &all[..2] {
        assert_eq!(test.noted(path), None);
    }
    for path in &all[2..] {
        assert_eq!(test.noted(path).as_deref(), Some(*path));
    }
    assert_eq!(test.favorites(), [r"E:\Neu\100%\x", r"D:\a\bc"]);
    let path = r"E:\Neu\100%\x".into();
    let found = test.ask::<GetFolderRecords>(PathParams { path }).unwrap();
    assert_eq!(found.items[0].path, r"E:\Neu\100%\x\1.txt");
    // Whoever stored it tells so afterwards; that can be the background.
    test.settle();
    let changed = test.events().into_iter().find(|event| event.favorites);
    assert_eq!(changed.unwrap().paths.len(), 4);
}

#[test]
fn moves_of_one_operation_take_effect_together() {
    let test = Test::new("at-once");
    for path in [
        r"D:\1",
        r"D:\2",
        r"D:\3",
        r"D:\f\in",
        r"D:\f\out",
        r"D:\case",
        r"D:\old",
    ] {
        test.note(path, path);
    }
    test.happens(
        &[],
        &[
            (r"D:\1", r"D:\2"),
            (r"D:\2", r"D:\3"),
            (r"D:\3", r"D:\1"),
            (r"D:\f", r"D:\g"),
            (r"D:\f\out", r"D:\out"),
            (r"D:\case", r"D:\CASE"),
        ],
        &[],
    );
    for (now, before) in [
        (r"D:\2", r"D:\1"),
        (r"D:\3", r"D:\2"),
        (r"D:\1", r"D:\3"),
        (r"D:\g\in", r"D:\f\in"),
        (r"D:\out", r"D:\f\out"),
        (r"D:\CASE", r"D:\case"),
    ] {
        assert_eq!(test.noted(now).as_deref(), Some(before));
    }
    // The new spelling is stored.
    let path = r"D:\".into();
    let found = test.ask::<GetFolderRecords>(PathParams { path }).unwrap();
    assert!(found.items.iter().any(|item| item.path == r"D:\CASE"));

    // Of what was in a folder that has moved, something was deleted. Another folder has the
    // name now.
    for path in [r"D:\h\gone", r"D:\h\left", r"D:\i\gone"] {
        test.note(path, path);
    }
    let moves = [(r"D:\h", r"D:\j"), (r"D:\i", r"D:\h")];
    test.happens(&[], &moves, &[r"D:\h\gone"]);
    assert_eq!(test.noted(r"D:\j\left").as_deref(), Some(r"D:\h\left"));
    assert_eq!(test.noted(r"D:\j\gone"), None);
    assert_eq!(test.noted(r"D:\h\gone").as_deref(), Some(r"D:\i\gone"));
    test.restores(&[(r"D:\h\gone", r"D:\j\gone")], &[]);
    assert_eq!(test.noted(r"D:\j\gone").as_deref(), Some(r"D:\h\gone"));

    // A file that takes the place of another one keeps its own information.
    test.happens(&[], &[(r"D:\1", r"D:\old")], &[]);
    assert_eq!(test.noted(r"D:\old").as_deref(), Some(r"D:\3"));
}

#[test]
fn a_deleted_file_that_is_put_back_has_its_tags_and_a_new_one_has_none() {
    let test = Test::new("undo");
    test.define(&["a"]);
    let (path, other) = (test.file("in/文件.txt"), test.file("other.txt"));
    let folder = text(&test.folder.join("in"));
    test.assign(&path, "a");
    test.assign(&other, "a");
    test.set_favorites(&[&folder]);
    test.open(&[&path]);
    test.settle();

    // The recycle bin is a move on the same drive.
    let bin = test.folder.join("bin");
    fs::rename(&folder, &bin).unwrap();
    test.happens(&[], &[], &[&folder]);
    assert_eq!(test.tagged("a"), [other.as_str()]);
    assert!(test.record(&path).is_none());
    assert!(test.favorites().is_empty() && test.recent().is_empty());

    fs::rename(&bin, &folder).unwrap();
    test.events();
    test.restores(&[(&folder, &folder)], &[]);
    test.settle();
    assert_eq!(test.record(&path).unwrap().tags, ["a"]);
    assert_eq!(test.recent(), [path.as_str()]);
    let told = |event: &LibraryChanged| event.paths.contains(&path);
    assert!(test.events().iter().any(told));

    // Something else with the same name.
    let bin = test.folder.join("bin.txt");
    fs::rename(&other, &bin).unwrap();
    test.happens(&[], &[], &[&other]);
    std::thread::sleep(Duration::from_millis(5));
    fs::write(&other, "new").unwrap();
    test.happens(&[&other], &[], &[]);
    test.settle();
    assert!(test.record(&other).is_none());
    // A note on it does not mix with what is stored for the old one.
    test.note(&other, "new");
    assert!(test.record(&other).unwrap().tags.is_empty());
}

#[test]
fn a_file_that_another_application_moved_is_found_again() {
    let test = Test::new("found");
    test.define(&["a"]);
    let path = test.file("one/1.txt");
    test.assign(&path, "a");
    let folder = text(&test.folder.join("one"));
    test.set_favorites(&[&folder]);
    test.settle();

    fs::create_dir_all(test.folder.join("two")).unwrap();
    let moved = test.folder.join("two").join("2.txt");
    fs::rename(&path, &moved).unwrap();
    test.events();
    test.look();
    assert_eq!(test.tagged("a"), [text(&moved)]);
    assert!(test.events()[0].paths.contains(&text(&moved)));

    // It was tagged under its new name before it was found.
    test.note(&text(&moved), "old");
    let third = test.folder.join("two").join("3.txt");
    fs::rename(&moved, &third).unwrap();
    test.note(&text(&third), "new");
    test.look();
    let record = test.record(&text(&third)).unwrap();
    assert_eq!(
        (record.tags.len(), record.note.as_deref()),
        (1, Some("new"))
    );

    // Gone, and back.
    let away = test.folder.join("deep").join("er").join("away");
    fs::create_dir_all(away.parent().unwrap().join("x")).unwrap();
    let hidden = away.parent().unwrap().join("x").join("3.txt");
    fs::rename(&third, &hidden).unwrap();
    test.look();
    if test.tagged("a") != [text(&hidden)] {
        assert_eq!(test.number(MISSING), 1);
        fs::rename(&hidden, &third).unwrap();
        test.look();
        assert_eq!(test.tagged("a"), [text(&third)]);
        assert_eq!(test.number(MISSING), 0);
    }
}

#[test]
fn a_file_that_is_saved_by_replacing_it_keeps_its_tags() {
    let test = Test::new("saved");
    test.define(&["a"]);
    let path = test.file("text.txt");
    test.assign(&path, "a");
    test.settle();
    let new = test.folder.join("text.tmp");
    fs::write(&new, "new contents").unwrap();
    let created = fs::metadata(&path).unwrap().created().unwrap();
    fs::rename(&path, test.folder.join("text.bak")).unwrap();
    fs::rename(&new, &path).unwrap();
    pretend::tunnelled(Path::new(&path), created);
    test.look();
    assert_eq!(test.tagged("a"), [path.as_str()]);

    // The new file is the one that is followed from now on.
    let renamed = test.folder.join("renamed.txt");
    fs::rename(&path, &renamed).unwrap();
    pretend::tunnelled(&renamed, created);
    test.look();
    assert_eq!(test.tagged("a"), [text(&renamed)]);
}

#[test]
fn a_damaged_database_is_kept_and_replaced_by_the_backup() {
    let test = Test::new("damaged");
    test.define(&["a"]);
    test.assign(r"D:\1", "a");
    test.settle();
    test.runtime.stop();
    let file = test.database();
    let folder = file.parent().unwrap();
    assert!(folder.join("library.backup.db").exists());
    test.renew_backup();
    let garbage = vec![0x5A; 20_000];
    fs::write(&file, &garbage).unwrap();

    let later = test.again();
    assert_eq!(later.tagged("a"), [r"D:\1"]);
    // Whoever has asked before asks again.
    let changed = later.events().remove(0);
    assert!(changed.tags && changed.favorites && changed.recent && changed.more);
    let kept = fs::read_dir(folder)
        .unwrap()
        .map(|item| item.unwrap().path())
        .find(|path| text(path).contains("library.damaged-"))
        .unwrap();
    assert_eq!(fs::read(kept).unwrap(), garbage);
    later.note(r"D:\2", "works");
    later.runtime.stop();

    // Without a backup it starts empty.
    fs::remove_file(folder.join("library.backup.db")).unwrap();
    fs::write(&file, &garbage).unwrap();
    let last = test.again();
    assert!(last.ask::<GetTags>(Empty {}).unwrap().tags.is_empty());
}

#[test]
fn what_can_be_read_from_a_damaged_database_is_newer_than_the_backup() {
    let test = Test::new("salvage");
    test.define(&["a"]);
    test.settle();
    test.note_all((0..300).map(|i| (format!(r"D:\{i}"), "note ".repeat(20))));
    test.settle();
    test.runtime.stop();
    let file = test.database();
    let page = {
        let data = Connection::open(&file).unwrap();
        data.query_row(
            "SELECT rootpage FROM sqlite_schema WHERE name = 'items_parent'",
            [],
            |row| row.get::<_, i64>(0),
        )
        .unwrap() as usize
    };
    let mut bytes = fs::read(&file).unwrap();
    bytes[(page - 1) * 4096..page * 4096].fill(0x5A);
    fs::write(&file, bytes).unwrap();

    let later = test.again();
    let path = r"D:\".into();
    let found = later.ask::<GetFolderRecords>(PathParams { path }).unwrap();
    assert_eq!(found.items.len(), 300);
}

#[test]
fn a_database_of_a_newer_version_is_left_alone() {
    let test = Test::new("newer");
    test.define(&["a"]);
    test.runtime.stop();
    let file = test.database();
    let data = Connection::open(&file).unwrap();
    data.execute_batch("PRAGMA user_version = 99").unwrap();
    drop(data);
    let before = fs::read(&file).unwrap();
    let later = test.again();
    let error = later.ask::<GetTags>(Empty {}).unwrap_err();
    assert_eq!(error.code, ErrorCode::Unsupported);
    later.happens(&[], &[], &[r"D:\1"]);
    later.settle();
    drop(later);
    assert_eq!(fs::read(&file).unwrap(), before);
}

#[test]
fn two_processes_store_side_by_side() {
    let one = Test::new("processes");
    let other = one.again();
    one.define(&["a"]);
    std::thread::scope(|scope| {
        for (name, test) in [("x", &one), ("y", &other)] {
            scope.spawn(move || {
                for i in 0..40 {
                    test.assign(&format!(r"D:\{name}{i}"), "a");
                }
            });
        }
    });
    assert_eq!(one.tagged("a").len(), 80);
    assert_eq!(other.tagged("a").len(), 80);
}

#[test]
fn recent_items_appear_once_and_can_be_forgotten() {
    let test = Test::new("recent");
    let (a, b) = (test.file("a.txt"), test.file("b.txt"));
    let folder = text(&test.folder);
    let missing = text(&test.folder.join("missing"));
    test.open(&[&a, &b, &missing]);
    test.open(&[&folder]);
    test.open(&[&a]);
    assert_eq!(test.recent(), [a.as_str(), folder.as_str(), b.as_str()]);
    let query = RecentItemsQuery {
        limit: 1,
        folders: None,
    };
    let one = test.ask::<GetRecent>(query).unwrap();
    assert!(one.items.len() == 1 && !one.items[0].folder);
    assert_eq!(one.total, 3);
    let paths = vec![a.clone()];
    test.ask::<ForgetRecent>(PathsParams { paths }).unwrap();
    assert_eq!(test.recent(), [folder.as_str(), b.as_str()]);
    assert!(Path::new(&a).exists());
    test.ask::<ClearRecent>(ClearRecentParams::default())
        .unwrap();
    assert!(test.recent().is_empty());
}

#[test]
fn frequent_folders_count_how_often_and_how_lately() {
    let test = Test::new("frequent");
    let folders = ["often", "once", "long ago"].map(|name| {
        test.file(&format!("{name}/x"));
        text(&test.folder.join(name))
    });
    for _ in 0..3 {
        test.open(&[&folders[0]]);
    }
    for _ in 0..5 {
        test.open(&[&folders[2]]);
    }
    test.open(&[&folders[1], &test.file("file")]);
    test.library
        .write(test.runtime.context(), |data, _| {
            let key = paths::key(&folders[2]);
            let month = 28_i64 * 24 * 60 * 60 * 1000;
            data.execute(
                "UPDATE recent SET opened_ms = opened_ms - ?2 WHERE key = ?1",
                rusqlite::params![key, month],
            )?;
            Ok(())
        })
        .unwrap();
    let limit = 10;
    let found = test.ask::<GetFrequent>(RecentQuery { limit }).unwrap();
    let found: Vec<_> = found.items.into_iter().map(|item| item.path).collect();
    assert_eq!(found, folders);
}

#[test]
fn old_and_excluded_items_do_not_appear() {
    let folder = new_folder("rules");
    let others = Others {
        days: Some(7),
        excluded: vec![text(&folder.join("secret"))],
    };
    let test = Test::start(folder, others, true);
    let (seen, hidden) = (test.file("secret.txt"), test.file("secret/a.txt"));
    let old = test.file("old.txt");
    // The background removes what is too old for good.
    test.look_after(Duration::from_secs(60));
    test.open(&[&seen, &hidden, &old]);
    let text = "old".into();
    test.ask::<RecordSearch>(SearchText { text }).unwrap();
    assert_eq!(test.recent(), [old.as_str(), seen.as_str()]);
    test.library
        .write(test.runtime.context(), |data, _| {
            let week = 8_i64 * 24 * 60 * 60 * 1000;
            data.execute("UPDATE search_history SET at_ms = at_ms - ?1", [week])?;
            data.execute(
                "UPDATE recent SET opened_ms = opened_ms - ?2 WHERE key = ?1",
                rusqlite::params![paths::key(&old), week],
            )?;
            Ok(())
        })
        .unwrap();
    assert_eq!(test.recent(), [seen.as_str()]);
    let limit = 5;
    let history = test.ask::<GetSearchHistory>(RecentQuery { limit });
    assert!(history.unwrap().texts.is_empty());

    // `0` keeps everything, and shows what was only hidden.
    test.runtime.stop();
    let others = Others {
        days: Some(0),
        excluded: vec![],
    };
    let all = Test::start(test.folder.clone(), others, false);
    assert_eq!(all.recent(), [seen.as_str(), old.as_str()]);
}

#[test]
fn searches_are_remembered_once_with_the_latest_first() {
    let test = Test::new("searches");
    let search = |text: &str| {
        let text = text.into();
        test.ask::<RecordSearch>(SearchText { text }).unwrap();
    };
    for text in ["one", " two ", "", "one"] {
        search(text);
    }
    search(&"x".repeat(5000));
    let history = |limit| {
        let found = test.ask::<GetSearchHistory>(RecentQuery { limit });
        found.unwrap().texts
    };
    assert_eq!(history(10), ["one", "two"]);
    // At once, because every search by itself waits for the disk.
    let many = |data: &Connection, changes: &mut Changes| {
        let mut texts = (0..150).map(|i| i.to_string());
        texts.try_for_each(|text| crate::recent::record_search(data, &text, now_ms(), changes))
    };
    let context = test.runtime.context();
    test.library.write(context, many).unwrap();
    assert_eq!(history(1000).len(), 100);
    assert_eq!(history(1), ["149"]);
    test.ask::<ClearSearchHistory>(Empty {}).unwrap();
    assert!(history(10).is_empty());
}

#[test]
fn deleted_items_are_forgotten_after_three_months() {
    let test = Test::new("forget");
    test.note(r"D:\1", "x");
    test.note(r"D:\2", "x");
    test.happens(&[], &[], &[r"D:\1"]);
    assert!(test.record(r"D:\1").is_none());
    let count = |later_days: i64| {
        let day = 24_i64 * 60 * 60 * 1000;
        let write = |data: &Connection, _: &mut Changes| {
            following::forget(data, now_ms() + later_days * day, Some(30))?;
            Ok(data.query_row("SELECT count(*) FROM items", [], |row| row.get::<_, i64>(0))?)
        };
        test.library.write(test.runtime.context(), write).unwrap()
    };
    assert_eq!(count(89), 2);
    assert_eq!(count(91), 1);
    assert_eq!(test.noted(r"D:\2").as_deref(), Some("x"));
}

#[test]
fn many_items_are_tagged_and_listed_quickly() {
    let test = Test::new("many");
    test.define(&["a"]);
    let paths: Vec<String> = (0..10_000)
        .map(|i| format!(r"D:\照片\{}\IMG_{i:05}.jpg", i % 100))
        .collect();
    let (add, remove) = (strings(&["a"]), vec![]);
    let start = Instant::now();
    test.ask::<AssignItemTags>(AssignTags { paths, add, remove })
        .unwrap();
    let tagging = start.elapsed();
    let start = Instant::now();
    let path = r"D:\照片\7".into();
    let found = test.ask::<GetFolderRecords>(PathParams { path }).unwrap();
    let listing = start.elapsed();
    assert_eq!(found.items.len(), 100);
    let start = Instant::now();
    test.happens(&[], &[(r"D:\照片", r"E:\照片")], &[]);
    assert_eq!(test.tagged("a").len(), 10_000);
    let moving = start.elapsed();
    eprintln!("10,000 items: tag {tagging:?}, list one folder {listing:?}, move {moving:?}");
    // Far above what is measured; finds only a missing index.
    let limit = Duration::from_secs(5);
    assert!(tagging < limit && listing < limit && moving < limit);
}

/// What the modules that store data rely on, whatever version is built in.
#[test]
fn the_built_in_sqlite_has_full_text_search_json_and_write_ahead_logs() {
    // The one that is built in, not one that the system happens to have.
    assert!(rusqlite::version_number() >= 3_050_000);
    let folder = new_folder("sqlite");
    let data = Connection::open(folder.join("资料.db")).unwrap();
    let mode: String = data
        .query_row("PRAGMA journal_mode = WAL", [], |row| row.get(0))
        .unwrap();
    assert_eq!(mode, "wal");
    // Three characters are the least that this tokenizer finds.
    data.execute_batch(
        "CREATE VIRTUAL TABLE text USING fts5(body, tokenize = 'trigram');
         INSERT INTO text VALUES ('秋季画册的印刷预算');",
    )
    .unwrap();
    let found: i64 = data
        .query_row(
            "SELECT count(*) FROM text WHERE text MATCH '印刷预'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(found, 1);
    let name: String = data
        .query_row("SELECT '{\"name\":\"标签\"}' ->> 'name'", [], |row| {
            row.get(0)
        })
        .unwrap();
    assert_eq!(name, "标签");
    drop(data);
    fs::remove_dir_all(folder).unwrap();
}

#[test]
fn items_with_a_tag_are_listed_also_when_they_are_not_there_now() {
    let test = Test::new("listed");
    test.define(&["b", "a", "none"]);
    let missing = test.file("1.txt");
    for path in [&missing, r"D:\2", r"D:\3", r"D:\4"] {
        test.assign(path, "a");
    }
    test.assign(r"D:\3", "b");
    test.settle();
    fs::remove_file(&missing).unwrap();
    test.look();
    test.happens(&[], &[], &[r"D:\4"]);
    let found = test.tagged("a");
    assert_eq!(found.len(), 3);
    assert!(
        [&missing, r"D:\2", r"D:\3"]
            .iter()
            .all(|path| found.iter().any(|item| item == path))
    );
    assert_eq!(test.tagged("b"), [r"D:\3"]);
    assert!(test.tagged("none").is_empty());
}

#[test]
fn all_folders_return_to_the_default_view_and_keep_the_rest() {
    let test = Test::new("views");
    test.define(&["a"]);
    for path in [r"D:\1", r"D:\2", r"D:\3", r"D:\4"] {
        let (path, view) = (path.into(), json!({ "sort": "size" }));
        test.ask::<SetView>(SetFolderView { path, view }).unwrap();
    }
    test.note(r"D:\1", "note");
    test.assign(r"D:\2", "a");
    test.happens(&[], &[], &[r"D:\4"]);
    test.settle();
    test.events();
    test.ask::<ClearViews>(Empty {}).unwrap();
    let mut changed = test.events().remove(0).paths;
    changed.sort();
    assert_eq!(changed, [r"D:\1", r"D:\2", r"D:\3"]);
    let record = test.record(r"D:\1").unwrap();
    assert!(record.view.is_none() && record.note.is_some());
    let record = test.record(r"D:\2").unwrap();
    assert!(record.view.is_none() && record.tags == ["a"]);
    assert!(test.record(r"D:\3").is_none());
    // Also what comes back later.
    test.restores(&[(r"D:\4", r"D:\4")], &[]);
    assert!(test.record(r"D:\4").is_none());
}
