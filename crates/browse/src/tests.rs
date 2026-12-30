use super::*;
use crate::folder::Folder;
use gf_contracts::browse::{ChineseCollation, GetLocations, ListingParams, SortKey, ViewSpec};
use gf_contracts::library::{GetFolderRecords, GetTags};
use gf_contracts::settings::{GetSettings, SettingsMap};
use gf_runtime::{Context, Sink, WindowTask};
use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::hash::BuildHasher;
use std::ops::Range;
use std::sync::atomic::AtomicBool;
use std::time::Instant;

#[derive(Default)]
struct Frames(Mutex<Vec<Vec<u8>>>);

impl Sink for Frames {
    fn event(&self, _: Option<WindowId>, _: &'static str, _: gf_runtime::EventData) {}
    fn frame(&self, _: WindowId, bytes: Vec<u8>) {
        self.0.lock().unwrap().push(bytes);
    }
    fn run(&self, _: WindowId, _: WindowTask) {}
}

fn view(filter: &str) -> ViewSpec {
    ViewSpec {
        sort: SortKey::Name,
        descending: false,
        folders_first: true,
        show_hidden: false,
        collation: ChineseCollation::Pinyin,
        filter: filter.into(),
        group: None,
        show_protected: false,
        kinds: vec![],
        tags: vec![],
        modified_after_ms: None,
        modified_before_ms: None,
    }
}

/// The same as the interface sends it.
fn view_text(filter: &str) -> String {
    format!(
        r#"{{"sort":"name","descending":false,"foldersFirst":true,"group":null,
        "showHidden":false,"showProtected":false,"collation":"pinyin","filter":{filter:?},
        "kinds":[],"tags":[],"modifiedAfterMs":null,"modifiedBeforeMs":null}}"#
    )
}

/// Makes a new folder. Its name is not used again: numbers of processes are, and a test that was
/// ended leaves its folder behind.
pub fn new_folder(name: &str) -> PathBuf {
    let random = std::hash::RandomState::new().hash_one(name);
    let folder = std::env::temp_dir().join(format!("gf-browse-{name}-{random:016x}"));
    fs::create_dir(&folder).unwrap();
    folder
}

/// Order carried by a frame: numbers follow the 32-byte header.
fn order(frame: &[u8]) -> Vec<u32> {
    let numbers: Vec<u32> = frame
        .as_chunks::<4>()
        .0
        .iter()
        .map(|b| u32::from_le_bytes(*b))
        .collect();
    assert_eq!(numbers[1], 2, "an order frame");
    numbers[8..8 + numbers[5] as usize].to_vec()
}

#[test]
fn a_folder_is_sent_sorted_and_its_entries_have_paths() {
    let folder = new_folder("sorted");
    fs::create_dir(folder.join("样片")).unwrap();
    fs::write(folder.join("b.PDF"), "12345").unwrap();
    fs::write(folder.join("a.txt"), "").unwrap();

    let frames = Arc::new(Frames::default());
    let runtime = Builder::new()
        .module(Browse::default())
        .build(frames.clone());
    let context = runtime.context().for_window(WindowId(1));
    let opened = context
        .call::<OpenListing>(gf_contracts::browse::OpenListingParams {
            path: folder.to_string_lossy().into_owned(),
            view: view(""),
            elevated: false,
        })
        .unwrap();
    assert_eq!(
        opened.breadcrumbs.last().unwrap().label,
        folder.file_name().unwrap().to_string_lossy()
    );

    let paths = |frame: &[u8]| -> Vec<String> {
        order(frame)
            .into_iter()
            .map(|entry| {
                let item = gf_contracts::ItemRef::Entry {
                    listing: opened.listing,
                    entry,
                };
                let path = context.path_of(&item).unwrap();
                path.file_name().unwrap().to_string_lossy().into_owned()
            })
            .collect()
    };
    let last = || frames.0.lock().unwrap().last().unwrap().clone();
    assert_eq!(paths(&last()), ["样片", "a.txt", "b.PDF"]);

    context
        .call::<SetView>(gf_contracts::browse::SetViewParams {
            listing: opened.listing,
            view: view("PDF"),
        })
        .unwrap();
    assert_eq!(paths(&last()), ["b.PDF"]);

    runtime.window_closed(WindowId(1));
    let gone = gf_contracts::ItemRef::Entry {
        listing: opened.listing,
        entry: 0,
    };
    assert_eq!(
        context.path_of(&gone).unwrap_err().code,
        ErrorCode::NotFound
    );
    fs::remove_dir_all(folder).unwrap();
}

#[test]
fn a_folder_that_cannot_be_opened_is_reported_with_its_path_and_forgotten() {
    let browse = Arc::new(Browse::default());
    let runtime = Builder::new()
        .module(Shared(browse.clone()))
        .build(Arc::new(Frames::default()));
    let folder = new_folder("wrong");
    let (missing, file) = (folder.join("missing"), folder.join("file"));
    fs::write(&file, "").unwrap();
    for (path, code) in [
        (missing, ErrorCode::NotFound),
        (file.clone(), ErrorCode::NotAFolder),
    ] {
        let error = runtime
            .context()
            .call::<OpenListing>(gf_contracts::browse::OpenListingParams {
                path: path.to_string_lossy().into_owned(),
                view: view(""),
                elevated: false,
            })
            .unwrap_err();
        assert_eq!(error.code, code);
        assert_eq!(error.path.as_deref(), path.to_str());
    }
    assert!(lock(&browse.open).is_empty());
    assert!(runtime.context().call::<GetLocations>(Empty {}).is_ok());
    fs::remove_dir_all(folder).unwrap();
}

/// Registers a module that the test also looks into.
struct Shared(Arc<Browse>);

impl Module for Shared {
    fn name(&self) -> &'static str {
        self.0.name()
    }
    fn register(self: Arc<Self>, builder: &mut Builder) {
        self.0.clone().register(builder);
    }
    fn window_closed(&self, window: WindowId) {
        self.0.window_closed(window);
    }
}

/// Opens a new folder with these files in window 1.
fn open(name: &str, files: &[&str]) -> (PathBuf, Arc<Frames>, gf_runtime::Runtime, ListingId) {
    let folder = new_folder(name);
    for file in files {
        fs::write(folder.join(file), "").unwrap();
    }
    let frames = Arc::new(Frames::default());
    let runtime = Builder::new()
        .module(Browse::default())
        .build(frames.clone());
    let opened = runtime
        .context()
        .for_window(WindowId(1))
        .call::<OpenListing>(gf_contracts::browse::OpenListingParams {
            path: folder.to_string_lossy().into_owned(),
            view: view(""),
            elevated: false,
        })
        .unwrap();
    (folder, frames, runtime, opened.listing)
}

fn word(frame: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(frame[at * 4..][..4].try_into().unwrap())
}

#[test]
fn a_refresh_keeps_the_numbers_of_entries() {
    let (folder, frames, runtime, listing) = open("numbers", &["a", "b", "c"]);
    let context = runtime.context().for_window(WindowId(1));
    let name = |entry| {
        let item = gf_contracts::ItemRef::Entry { listing, entry };
        let path = context.path_of(&item).ok()?;
        Some(path.file_name()?.to_string_lossy().into_owned())
    };
    let before: Vec<_> = (0..3).map(name).collect();
    let b = before
        .iter()
        .position(|n| n.as_deref() == Some("b"))
        .unwrap();

    // In this order: some file systems give a new file what a deleted one was known by.
    fs::write(folder.join("aa"), "").unwrap();
    fs::remove_file(folder.join("b")).unwrap();
    context
        .call::<RefreshListing>(ListingParams { listing })
        .unwrap();

    for entry in (0..3).filter(|&entry| entry != b) {
        assert_eq!(name(entry as u32), before[entry]);
    }
    assert_eq!(name(b as u32), None);
    assert_eq!(name(3).as_deref(), Some("aa"));
    let frames = frames.0.lock().unwrap();
    let [.., entries, last] = &frames[..] else {
        panic!("two frames for every reading")
    };
    // Kind, first and count: only the item that is new.
    assert_eq!([1, 4, 5].map(|at| word(entries, at)), [1, 3, 1]);
    assert_eq!(order(last).len(), 3);
    assert!(!order(last).contains(&(b as u32)));
    fs::remove_dir_all(folder).unwrap();
}

#[test]
fn a_refresh_shows_items_as_they_are_now() {
    let (folder, frames, runtime, listing) = open("changed", &["a"]);
    // Columns of the only item: size, times and attributes, eight bytes each.
    let item = |frame: &[u8]| {
        let column = |at: usize| f64::from_le_bytes(frame[32 + at * 8..][..8].try_into().unwrap());
        (column(0), column(1), word(frame, 14))
    };
    let before = item(&frames.0.lock().unwrap()[0]);
    let path = folder.join("a");
    fs::write(&path, "123").unwrap();
    let time = std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1000);
    let file = fs::File::options().write(true).open(&path).unwrap();
    file.set_modified(time).unwrap();
    let mut permissions = file.metadata().unwrap().permissions();
    drop(file);
    permissions.set_readonly(true);
    fs::set_permissions(&path, permissions.clone()).unwrap();
    runtime
        .context()
        .for_window(WindowId(1))
        .call::<RefreshListing>(ListingParams { listing })
        .unwrap();
    // Windows does not delete it otherwise.
    #[expect(clippy::permissions_set_readonly_false, reason = "it is deleted next")]
    permissions.set_readonly(false);
    fs::set_permissions(&path, permissions).unwrap();
    fs::remove_dir_all(folder).unwrap();
    let after = item(&frames.0.lock().unwrap()[2]);
    assert_eq!((before.0, before.2), (0.0, 0));
    let read_only = gf_contracts::listing::attributes::READ_ONLY;
    assert_eq!(after, (3.0, 1_000_000.0, read_only));
}

#[test]
fn frames_leave_in_order_and_the_last_view_stays() {
    let files: Vec<String> = (0..200).map(|i| format!("{i:03}")).collect();
    let (folder, frames, runtime, listing) = open(
        "order",
        &files.iter().map(String::as_str).collect::<Vec<_>>(),
    );
    let context = runtime.context().for_window(WindowId(1));
    std::thread::scope(|scope| {
        for _ in 0..4 {
            scope.spawn(|| {
                for _ in 0..20 {
                    context
                        .call::<RefreshListing>(ListingParams { listing })
                        .unwrap();
                }
            });
        }
        let mut descending = view("");
        descending.descending = true;
        context
            .call::<SetView>(gf_contracts::browse::SetViewParams {
                listing,
                view: descending,
            })
            .unwrap();
    });
    let frames = frames.0.lock().unwrap();
    assert!(frames.is_sorted_by_key(|frame| word(frame, 3)));
    let first = gf_contracts::ItemRef::Entry {
        listing,
        entry: order(frames.last().unwrap())[0],
    };
    assert!(context.path_of(&first).unwrap().ends_with("199"));
    fs::remove_dir_all(folder).unwrap();
}

#[test]
fn refreshes_that_wait_are_answered_by_one_reading() {
    let folder = new_folder("one");
    let browse = Arc::new(Browse::default());
    let frames = Arc::new(Frames::default());
    let runtime = Builder::new()
        .module(Shared(browse.clone()))
        .build(frames.clone());
    let listing = runtime
        .context()
        .for_window(WindowId(1))
        .call::<OpenListing>(gf_contracts::browse::OpenListingParams {
            path: path_text(&folder),
            view: view(""),
            elevated: false,
        })
        .unwrap()
        .listing;
    let (send, answers) = std::sync::mpsc::channel();
    {
        // Another reading is under way while F5 is held down.
        let open = browse.get(listing).unwrap();
        let _busy = lock(&open.reading);
        for id in 0..90 {
            let send = send.clone();
            let message = format!(
                r#"{{"id":{id},"method":"browse.refresh","params":{{"listing":{}}}}}"#,
                listing.0
            );
            runtime.receive(WindowId(1), message, move |answer| {
                let _ = send.send(answer);
            });
        }
    }
    for _ in 0..90 {
        let limit = std::time::Duration::from_secs(10);
        let answer = answers.recv_timeout(limit).unwrap();
        assert!(answer.contains("result"), "{answer}");
    }
    // The order of an empty folder when it was opened, and one more for all requests.
    assert_eq!(frames.0.lock().unwrap().len(), 2);
    fs::remove_dir_all(folder).unwrap();
}

#[test]
fn of_two_readings_the_later_one_stays() {
    // Two requests at the same moment read one after the other, never at the same time.
    let (folder, frames, runtime, listing) = open("serial", &["a"]);
    std::thread::scope(|scope| {
        for writer in 0..4 {
            let (runtime, folder) = (&runtime, &folder);
            scope.spawn(move || {
                for i in 0..25 {
                    fs::write(folder.join(format!("{writer}-{i}")), "").unwrap();
                    let context = runtime.context().for_window(WindowId(1));
                    context
                        .call::<RefreshListing>(ListingParams { listing })
                        .unwrap();
                }
            });
        }
    });
    // What the last request saw includes every file, also those of other requests.
    assert_eq!(order(frames.0.lock().unwrap().last().unwrap()).len(), 101);
    fs::remove_dir_all(folder).unwrap();
}

#[test]
fn a_listing_closed_while_it_is_read_stays_closed() {
    let files: Vec<String> = (0..500).map(|i| i.to_string()).collect();
    let (folder, _, runtime, listing) = open(
        "closed",
        &files.iter().map(String::as_str).collect::<Vec<_>>(),
    );
    let context = runtime.context().for_window(WindowId(1));
    std::thread::scope(|scope| {
        let refresh = scope.spawn(|| {
            while context
                .call::<RefreshListing>(ListingParams { listing })
                .is_ok()
            {}
        });
        std::thread::sleep(std::time::Duration::from_millis(5));
        context
            .call::<CloseListing>(ListingParams { listing })
            .unwrap();
        refresh.join().unwrap();
    });
    let item = gf_contracts::ItemRef::Entry { listing, entry: 0 };
    assert!(context.path_of(&item).is_err());
    fs::remove_dir_all(folder).unwrap();
}

#[test]
fn closing_a_listing_ends_its_reading() {
    let folder = new_folder("ends");
    fs::write(folder.join("a"), "").unwrap();
    let browse = Arc::new(Browse::default());
    let frames = Arc::new(Frames::default());
    let runtime = Builder::new()
        .module(Shared(browse.clone()))
        .build(frames.clone());
    let context = runtime.context().for_window(WindowId(1));
    let listing = context
        .call::<OpenListing>(gf_contracts::browse::OpenListingParams {
            path: path_text(&folder),
            view: view(""),
            elevated: false,
        })
        .unwrap()
        .listing;
    // A request that found the listing just before it was closed.
    let open = browse.get(listing).unwrap();
    let sent = frames.0.lock().unwrap().len();
    context
        .call::<CloseListing>(ListingParams { listing })
        .unwrap();
    // Arrives now, so the first reading does not answer it.
    let request = context.downgrade().upgrade().unwrap();
    let error = open.refresh(&request).unwrap_err();
    assert_eq!(error.code, ErrorCode::Cancelled);
    // The part that was read is not shown as if it were the whole folder.
    assert_eq!(frames.0.lock().unwrap().len(), sent);
    assert!(lock(&open.views.sorting).is_cancelled());
    // The items that remain are not read.
    assert_eq!(
        read::folder(&folder, &open.closed, &mut |_| ())
            .unwrap()
            .len(),
        0
    );
    fs::remove_dir_all(folder).unwrap();
}

#[test]
fn a_window_that_closes_before_its_request_runs_leaves_no_listing() {
    let folder = new_folder("late");
    let browse = Arc::new(Browse::default());
    let runtime = Builder::new()
        .module(Shared(browse.clone()))
        .build(Arc::new(Frames::default()));
    let path = path_text(&folder);
    let message = format!(
        r#"{{"id":1,"method":"browse.open","params":{{"path":{path:?},"view":{}}}}}"#,
        view_text("")
    );
    let (send, answers) = std::sync::mpsc::channel();
    for number in 1..=200 {
        let window = WindowId(number);
        let send = send.clone();
        runtime.receive(window, message.clone(), move |answer| {
            let _ = send.send(answer);
        });
        runtime.window_closed(window);
    }
    for _ in 0..200 {
        let limit = std::time::Duration::from_secs(10);
        let answer = answers.recv_timeout(limit).unwrap();
        assert!(!answer.contains("invalidRequest"), "{answer}");
    }
    assert_eq!(lock(&browse.open).len(), 0);

    // The same without chance: the window is gone before the request begins.
    let late = runtime.context().for_window(WindowId(1));
    let params = gf_contracts::browse::OpenListingParams {
        path,
        view: view(""),
        elevated: false,
    };
    let error = late.call::<OpenListing>(params).unwrap_err();
    assert_eq!(error.code, ErrorCode::Cancelled);
    assert_eq!(lock(&browse.open).len(), 0);
    fs::remove_dir_all(folder).unwrap();
}

#[cfg(unix)]
#[test]
fn a_link_to_a_folder_is_a_folder() {
    let (folder, frames, runtime, listing) = open("links", &["a.txt"]);
    fs::create_dir(folder.join("z")).unwrap();
    std::os::unix::fs::symlink(folder.join("z"), folder.join("z.link")).unwrap();
    let context = runtime.context().for_window(WindowId(1));
    context
        .call::<RefreshListing>(ListingParams { listing })
        .unwrap();
    // Folders come first, and the file was entry 0.
    assert_eq!(order(frames.0.lock().unwrap().last().unwrap())[2], 0);
    fs::remove_dir_all(folder).unwrap();
}

/// Knows one tag, `blue`, and the names of the items that have it, wherever they are.
#[derive(Default)]
struct Tagged {
    names: Mutex<Vec<&'static str>>,
    /// Number of times it was asked.
    asked: AtomicU32,
    /// Happens once, after it has found an answer and before it gives it.
    #[expect(clippy::type_complexity)]
    meanwhile: Mutex<Option<Box<dyn FnOnce(&Context) + Send>>>,
}

struct Library(Arc<Tagged>);

impl Module for Library {
    fn name(&self) -> &'static str {
        "library"
    }
    fn register(self: Arc<Self>, builder: &mut Builder) {
        use gf_contracts::library::{ItemRecord, ItemRecords, Tag, TagColor, TagList};
        builder.command::<GetTags>(|_, _| {
            Ok(TagList {
                tags: vec![Tag {
                    id: "blue".into(),
                    name: "蓝色".into(),
                    color: TagColor::Blue,
                    sidebar: true,
                }],
            })
        });
        builder.command::<GetFolderRecords>(move |context, params| {
            self.0.asked.fetch_add(1, Ordering::Relaxed);
            let folder = path_from_text(&params.path);
            let names = lock(&self.0.names).clone();
            let items = names.into_iter().map(|name| ItemRecord {
                path: path_text(folder.join(name)),
                tags: vec!["blue".into()],
                ..ItemRecord::default()
            });
            let answer = ItemRecords {
                items: items.collect(),
            };
            let meanwhile = lock(&self.0.meanwhile).take();
            if let Some(meanwhile) = meanwhile {
                meanwhile(context);
            }
            Ok(answer)
        });
    }
}

/// The files `A.txt`, `b.txt` and `c.txt` in window 1; the first one has the tag.
struct WithTags {
    folder: PathBuf,
    library: Arc<Tagged>,
    reports: Arc<Reports>,
    browse: Arc<Browse>,
    frames: Arc<Frames>,
    runtime: gf_runtime::Runtime,
    listing: ListingId,
}

impl WithTags {
    fn new(name: &str, view: ViewSpec) -> Self {
        let folder = new_folder(name);
        for name in ["A.txt", "b.txt", "c.txt"] {
            fs::write(folder.join(name), "").unwrap();
        }
        let library = Arc::new(Tagged::default());
        // Windows does not tell letter cases apart.
        lock(&library.names).push("a.txt");
        let reports = Arc::new(Reports::default());
        let browse = Arc::new(Browse::new(reports.clone(), LONG, None));
        let frames = Arc::new(Frames::default());
        let runtime = Builder::new()
            .module(Shared(browse.clone()))
            .module(Library(library.clone()))
            .build(frames.clone());
        let opened = runtime
            .context()
            .for_window(WindowId(1))
            .call::<OpenListing>(gf_contracts::browse::OpenListingParams {
                path: path_text(&folder),
                view,
                elevated: false,
            })
            .unwrap();
        Self {
            folder,
            library,
            reports,
            browse,
            frames,
            runtime,
            listing: opened.listing,
        }
    }

    fn context(&self) -> Context {
        self.runtime.context().for_window(WindowId(1))
    }

    fn set_view(&self, view: ViewSpec) {
        set_view(&self.context(), self.listing, view);
    }

    fn refresh(&self) {
        let listing = self.listing;
        self.context()
            .call::<RefreshListing>(ListingParams { listing })
            .unwrap();
    }

    fn shown(&self) -> Vec<String> {
        let frame = lock(&self.frames.0).last().unwrap().clone();
        let names = order(&frame).into_iter().map(|entry| {
            let item = gf_contracts::ItemRef::Entry {
                listing: self.listing,
                entry,
            };
            let path = self.context().path_of(&item).unwrap();
            path_text(path.file_name().unwrap())
        });
        names.collect()
    }

    /// The library tells that something about this item has changed.
    fn changed(&self, path: impl AsRef<Path>) {
        self.runtime.context().emit(library_changed(path));
    }

    /// Number of times the library was asked since the last time.
    fn asked(&self) -> u32 {
        self.library.asked.swap(0, Ordering::Relaxed)
    }

    fn meanwhile(&self, action: impl FnOnce(&Context) + Send + 'static) {
        *lock(&self.library.meanwhile) = Some(Box::new(action));
    }

    fn sent(&self) -> usize {
        lock(&self.frames.0).len()
    }

    fn wait_for(&self, rows: &[&str]) {
        let limit = Instant::now() + Duration::from_secs(10);
        while self.shown() != rows {
            assert!(Instant::now() < limit, "{:?}", self.shown());
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// Sends the request like a window. The answer follows.
    fn request_view(&self, filter: &str) -> std::sync::mpsc::Receiver<String> {
        let (send, answer) = std::sync::mpsc::channel();
        let message = format!(
            r#"{{"id":1,"method":"browse.setView","params":{{"listing":{},"view":{}}}}}"#,
            self.listing.0,
            view_text(filter)
        );
        self.runtime.receive(WindowId(1), message, move |text| {
            let _ = send.send(text);
        });
        answer
    }

    fn end(self) {
        fs::remove_dir_all(self.folder).unwrap();
    }
}

fn set_view(context: &Context, listing: ListingId, view: ViewSpec) {
    context
        .call::<SetView>(gf_contracts::browse::SetViewParams { listing, view })
        .unwrap();
}

fn library_changed(path: impl AsRef<Path>) -> LibraryChanged {
    LibraryChanged {
        tags: false,
        favorites: false,
        recent: false,
        searches: false,
        paths: vec![path_text(path)],
        more: false,
    }
}

fn blue() -> ViewSpec {
    let mut blue = view("");
    blue.tags = vec!["blue".into()];
    blue
}

#[test]
fn rows_follow_the_tags_of_the_library() {
    let test = WithTags::new("tags", blue());
    assert_eq!(test.shown(), ["A.txt"]);
    lock(&test.library.names).push("c.txt");
    // Windows does not tell letter cases apart.
    test.changed(path_text(test.folder.join("C.txt")).to_uppercase());
    test.wait_for(&["A.txt", "c.txt"]);
    test.end();
}

#[test]
fn changes_in_other_folders_are_of_no_interest() {
    let test = WithTags::new("elsewhere", blue());
    test.asked();
    let folder = &test.folder;
    let elsewhere = folder.with_file_name("elsewhere").join("c.txt");
    for item in [
        folder.clone(),
        folder.join("inner").join("a.txt"),
        elsewhere,
    ] {
        test.changed(item);
    }
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(test.asked(), 0);
    // These can concern any item.
    for (tags, more) in [(true, false), (false, true)] {
        lock(&test.library.names).push(if tags { "b.txt" } else { "c.txt" });
        test.runtime.context().emit(LibraryChanged {
            tags,
            more,
            ..library_changed("")
        });
        let all = ["A.txt", "b.txt", "c.txt"];
        test.wait_for(if tags { &all[..2] } else { &all });
    }
    test.end();
}

#[cfg(windows)]
#[test]
fn the_items_of_a_share_are_in_it_however_it_is_written() {
    for (folder, item, expected) in [
        (r"\\nas\studio", r"\\nas\studio\a.txt", true),
        (r"\\nas\studio\", r"\\NAS\Studio\a.txt", true),
        (r"\\?\UNC\nas\studio", r"\\?\UNC\nas\studio\a.txt", true),
        (r"\\nas\studio\x", r"\\nas\studio\X\a.txt", true),
        (r"\\nas\studio", r"\\nas\studio\x\a.txt", false),
        (r"\\nas\studio", r"\\nas\studio2\a.txt", false),
        (r"\\nas\studio", r"\\nas\studio", false),
        (r"D:\", r"d:\a.txt", true),
        (r"D:\", r"C:\a.txt", false),
        (r"D:\x\", r"D:\x\a.txt", true),
    ] {
        let found = is_in(item.as_ref(), folder.as_ref());
        assert_eq!(found, expected, "{item} in {folder}");
    }
}

#[test]
fn a_view_does_not_wait_while_tags_keep_changing() {
    let test = WithTags::new("flood", blue());
    let (item, library) = (test.folder.join("c.txt"), test.library.clone());
    test.asked();
    // The library takes its time to answer, and many changes follow meanwhile.
    let (release, blocked) = std::sync::mpsc::channel::<()>();
    test.meanwhile(move |_| {
        let _ = blocked.recv();
    });
    test.changed(&item);
    let limit = Instant::now() + Duration::from_secs(10);
    while library.asked.load(Ordering::Relaxed) == 0 {
        assert!(Instant::now() < limit);
        std::thread::sleep(Duration::from_millis(5));
    }
    for _ in 0..100 {
        test.changed(&item);
    }
    let mut view = blue();
    view.filter = "a".into();
    test.set_view(view);
    assert_eq!(test.shown(), ["A.txt"]);
    test.set_view(blue());
    lock(&library.names).push("c.txt");
    test.changed(&item);
    drop(release);
    test.wait_for(&["A.txt", "c.txt"]);
    // Of all these only one more question followed the first.
    std::thread::sleep(open::PAUSE * 2);
    assert_eq!(test.asked(), 2);
    // Nobody waits any more, so the next change shows as well.
    lock(&library.names).push("b.txt");
    test.changed(&item);
    test.wait_for(&["A.txt", "b.txt", "c.txt"]);
    test.end();
}

#[test]
fn a_view_that_is_overtaken_is_not_sorted() {
    let test = WithTags::new("typing", view(""));
    let (open, sent) = (test.browse.get(test.listing).unwrap(), test.sent());
    let before = lock(&open.views.sorting).clone();
    let answers = {
        // The first one cannot go on for the time being.
        let _busy = lock(&open.shown);
        let answers = ["t", "tx", "b"].map(|filter| test.request_view(filter));
        let limit = Instant::now() + Duration::from_secs(10);
        while open.views.requests.arrived.load(Ordering::Relaxed) < 3 {
            assert!(Instant::now() < limit);
            std::thread::sleep(Duration::from_millis(5));
        }
        answers
    };
    let answers = answers.map(|answer| answer.recv_timeout(Duration::from_secs(10)).unwrap());
    assert_eq!(
        answers.map(|answer| answer.contains("cancelled")),
        [true, true, false]
    );
    assert_eq!(
        (test.sent(), test.shown()),
        (sent + 1, vec!["b.txt".into()])
    );
    // Sorting that already runs ends as well.
    assert!(before.is_cancelled());
    test.end();
}

#[test]
fn a_refresh_that_a_view_overtakes_has_not_failed() {
    let test = WithTags::new("passed", view(""));
    let (open, sent) = (test.browse.get(test.listing).unwrap(), test.sent());
    fs::write(test.folder.join("d.txt"), "").unwrap();
    // The request for the view has arrived and has not begun.
    open.expect_view();
    test.refresh();
    // The new item, and no order.
    assert_eq!(test.sent(), sent + 1);
    test.set_view(view("d"));
    assert_eq!(
        (test.sent(), test.shown()),
        (sent + 2, vec!["d.txt".into()])
    );
    test.end();
}

#[test]
fn a_view_of_a_listing_that_is_closed_is_not_sorted() {
    let test = WithTags::new("closing", view(""));
    let (context, listing) = (test.context(), test.listing);
    // The request found the listing just before it was closed.
    let open = test.browse.get(listing).unwrap();
    context
        .call::<CloseListing>(ListingParams { listing })
        .unwrap();
    let sent = test.sent();
    let error = open.set_view(&context, view("a")).unwrap_err();
    assert_eq!((error.code, test.sent()), (ErrorCode::Cancelled, sent));
    test.end();
}

#[test]
fn the_library_rests_between_two_questions_about_tags() {
    let test = WithTags::new("rests", blue());
    test.asked();
    let began = Instant::now();
    while began.elapsed() < open::PAUSE * 3 {
        test.changed(test.folder.join("c.txt"));
        std::thread::sleep(Duration::from_millis(2));
    }
    let asked = test.asked();
    let most = began.elapsed().as_millis() / open::PAUSE.as_millis() + 1;
    assert!((1..=most).contains(&u128::from(asked)), "{asked} of {most}");
    test.end();
}

#[test]
fn an_item_found_in_another_view_has_its_tags_at_once() {
    let test = WithTags::new("found", view(""));
    lock(&test.library.names).push("d.txt");
    test.set_view(blue());
    test.set_view(view(""));
    fs::write(test.folder.join("d.txt"), "").unwrap();
    test.refresh();
    // What the library answers from now on comes too late.
    let (release, blocked) = std::sync::mpsc::channel::<()>();
    test.meanwhile(move |_| {
        let _ = blocked.recv();
    });
    test.set_view(blue());
    assert_eq!(test.shown(), ["A.txt", "d.txt"]);
    drop(release);
    test.end();
}

#[test]
fn the_library_is_asked_only_when_tags_are_needed_or_may_have_changed() {
    let test = WithTags::new("kept", view(""));
    test.refresh();
    assert_eq!(test.asked(), 0);
    test.set_view(blue());
    for filter in ["t", "tx", ""] {
        let mut view = blue();
        view.filter = filter.into();
        test.set_view(view);
    }
    assert_eq!((test.asked(), test.shown()), (1, vec!["A.txt".into()]));
    // A new file, and tags that changed without a notice.
    fs::write(test.folder.join("d.txt"), "").unwrap();
    lock(&test.library.names).push("D.txt");
    test.refresh();
    let shown = vec!["A.txt".to_owned(), "d.txt".into()];
    assert_eq!((test.asked(), test.shown()), (1, shown));
    test.end();
}

#[test]
fn tags_stay_with_their_items_when_others_are_forgotten() {
    let test = WithTags::new("forgotten", blue());
    let names: Vec<String> = (0..5000).map(|i| format!("{i}.tmp")).collect();
    let open = test.browse.get(test.listing).unwrap();
    // Reads the folder and waits until it has this many items and entries.
    let read = |items: usize, entries: usize| {
        test.reports.tell(changes::Changes::read_all);
        let limit = Instant::now() + LONG;
        let now = || {
            let shown = lock(&open.shown);
            (shown.folder.len(), shown.folder.entries().len())
        };
        while now() != (items, entries) {
            assert!(Instant::now() < limit, "{:?}", now());
            std::thread::sleep(Duration::from_millis(5));
        }
    };
    for name in &names {
        fs::write(test.folder.join(name), "").unwrap();
    }
    read(5003, 5003);
    lock(&test.library.names).push("z.txt");
    fs::write(test.folder.join("z.txt"), "").unwrap();
    test.refresh();
    test.asked();
    for name in &names {
        fs::remove_file(test.folder.join(name)).unwrap();
    }
    read(4, 5004);
    // Nothing has changed this time.
    read(4, 4);
    test.set_view(blue());
    assert_eq!(test.asked(), 0);
    assert_eq!(test.shown(), ["A.txt", "z.txt"]);
    test.end();
}

#[test]
fn an_answer_that_is_overtaken_does_not_replace_a_newer_one() {
    // While a refresh asks for tags, one is added, which is asked for and shown as well.
    let test = WithTags::new("overtaken", blue());
    let (item, library) = (test.folder.join("c.txt"), test.library.clone());
    let frames = test.frames.clone();
    test.meanwhile(move |context| {
        lock(&library.names).push("c.txt");
        context.emit(library_changed(item));
        let limit = Instant::now() + Duration::from_secs(10);
        while order(lock(&frames.0).last().unwrap()).len() != 2 && Instant::now() < limit {
            std::thread::sleep(Duration::from_millis(5));
        }
    });
    test.refresh();
    assert_eq!(test.shown(), ["A.txt", "c.txt"]);
    test.end();

    // The same when nothing is known about tags yet.
    let test = WithTags::new("overtaken", view(""));
    let (listing, library) = (test.listing, test.library.clone());
    test.meanwhile(move |context| {
        lock(&library.names).push("c.txt");
        set_view(context, listing, blue());
    });
    let mut view = blue();
    view.descending = true;
    test.set_view(view);
    assert_eq!(test.shown(), ["c.txt", "A.txt"]);
    test.end();
}

#[test]
fn a_view_begins_with_the_tags_that_are_known_and_takes_over_the_others() {
    let test = WithTags::new("known", blue());
    test.set_view(view(""));
    test.asked();
    lock(&test.library.names).push("c.txt");
    test.changed(test.folder.join("c.txt"));
    std::thread::sleep(Duration::from_millis(50));
    assert_eq!(test.asked(), 0);
    test.set_view(blue());
    test.wait_for(&["A.txt", "c.txt"]);
    assert_eq!(test.asked(), 1);
    test.end();
}

#[test]
fn a_view_that_changes_while_tags_are_read_again_stays() {
    let test = WithTags::new("meanwhile", blue());
    let (sent, listing) = (test.sent(), test.listing);
    let (done, view_is_set) = std::sync::mpsc::channel();
    test.meanwhile(move |context| {
        set_view(context, listing, view(""));
        done.send(()).unwrap();
    });
    test.changed(test.folder.join("A.txt"));
    view_is_set
        .recv_timeout(std::time::Duration::from_secs(10))
        .unwrap();
    std::thread::sleep(std::time::Duration::from_millis(100));
    // One order for the new view; the tags do not matter to it.
    assert_eq!((test.sent(), test.shown().len()), (sent + 1, 3));
    test.end();
}

/// Stands for the settings module, and counts how often it was asked.
#[derive(Default)]
struct Preferences(Mutex<SettingsMap>, AtomicU32);

struct SharedPreferences(Arc<Preferences>);

impl Module for SharedPreferences {
    fn name(&self) -> &'static str {
        "settings"
    }
    fn register(self: Arc<Self>, builder: &mut Builder) {
        builder.command::<GetSettings>(move |_, _| {
            self.0.1.fetch_add(1, Ordering::Relaxed);
            Ok(lock(&self.0.0).clone())
        });
    }
}

#[test]
fn the_filter_follows_the_settings_for_pinyin() {
    let folder = new_folder("settings");
    for name in ["a.txt", "重庆.txt"] {
        fs::write(folder.join(name), "").unwrap();
    }
    let preferences = Arc::new(Preferences::default());
    let frames = Arc::new(Frames::default());
    let runtime = Builder::new()
        .module(Browse::default())
        .module(SharedPreferences(preferences.clone()))
        .build(frames.clone());
    let context = runtime.context().for_window(WindowId(1));
    let opened = context.call::<OpenListing>(gf_contracts::browse::OpenListingParams {
        path: path_text(&folder),
        view: view(""),
        elevated: false,
    });
    let listing = opened.unwrap().listing;
    let asked = || preferences.1.load(Ordering::Relaxed);
    let sent = || lock(&frames.0).len();
    let rows = || order(lock(&frames.0).last().unwrap()).len();
    let change = |key: &str, value: Option<serde_json::Value>| {
        let mut changed = SettingsChanged {
            values: BTreeMap::new(),
            reset: vec![],
        };
        let values = &mut lock(&preferences.0).values;
        match value {
            Some(value) => {
                values.insert(key.into(), value.clone());
                changed.values.insert(key.into(), value);
            }
            None => {
                values.remove(key);
                changed.reset.push(key.into());
            }
        }
        changed
    };
    let wait = |before: usize| {
        let limit = Instant::now() + Duration::from_secs(10);
        while sent() == before {
            assert!(Instant::now() < limit);
            std::thread::sleep(Duration::from_millis(5));
        }
    };
    // Nobody needs them without a filter.
    context.emit(change("settings.matchAllReadings", Some(false.into())));
    assert_eq!(asked(), 0);
    // The first character is usually read with a `zh`.
    set_view(&context, listing, view("c"));
    set_view(&context, listing, view("cq"));
    assert_eq!((asked(), rows()), (1, 0));
    for (key, value, expected) in [
        ("settings.matchAllReadings", None, 1),
        ("settings.matchPinyin", Some(false.into()), 0),
        ("settings.matchPinyin", Some(true.into()), 1),
    ] {
        let before = sent();
        context.emit(change(key, value));
        wait(before);
        assert_eq!((sent(), rows()), (before + 1, expected), "{key}");
    }
    let before = (asked(), sent());
    context.emit(change("settings.theme", Some("dark".into())));
    set_view(&context, listing, view(""));
    // They are not read again, and views without a filter do not change.
    context.emit(change("settings.matchPinyin", None));
    std::thread::sleep(Duration::from_millis(50));
    assert_eq!((asked(), sent()), (before.0, before.1 + 1));
    fs::remove_dir_all(folder).unwrap();
}

/// Names that are not Unicode are allowed in Windows.
#[cfg(windows)]
#[test]
fn an_item_whose_name_is_not_text_has_its_exact_path() {
    let (folder, frames, runtime, listing) = open("not-text", &["a"]);
    let odd = folder.join(folder::os_string(&[0xD83D, 0x61]));
    fs::write(&odd, "").unwrap();
    let context = runtime.context().for_window(WindowId(1));
    context
        .call::<RefreshListing>(ListingParams { listing })
        .unwrap();
    let shown = order(frames.0.lock().unwrap().last().unwrap());
    let mut paths = shown.into_iter().map(|entry| {
        let item = gf_contracts::ItemRef::Entry { listing, entry };
        context.path_of(&item).unwrap()
    });
    let found = paths.any(|path| path == odd);
    fs::remove_dir_all(folder).unwrap();
    assert!(found);
}

/// Names of events and kinds of frames, with their revisions, in the order in which they leave.
#[derive(Default)]
struct Sent(Mutex<Vec<(String, u64)>>);

impl Sink for Sent {
    fn event(&self, _: Option<WindowId>, name: &'static str, data: gf_runtime::EventData) {
        let revision = data["revision"].as_u64().unwrap_or_default();
        self.0.lock().unwrap().push((name.into(), revision));
    }
    fn frame(&self, _: WindowId, bytes: Vec<u8>) {
        let kind = ["", "entries", "order"][word(&bytes, 1) as usize];
        let revision = u64::from(word(&bytes, 3));
        self.0.lock().unwrap().push((kind.into(), revision));
    }
    fn run(&self, _: WindowId, _: WindowTask) {}
}

#[test]
fn groups_leave_just_before_the_order_with_the_same_revision() {
    let folder = new_folder("groups");
    fs::write(folder.join("a.txt"), "").unwrap();
    let sent = Arc::new(Sent::default());
    let runtime = Builder::new().module(Browse::default()).build(sent.clone());
    let context = runtime.context().for_window(WindowId(1));
    let mut grouped = view("");
    grouped.group = Some(gf_contracts::browse::GroupKey::Kind);
    let listing = context
        .call::<OpenListing>(gf_contracts::browse::OpenListingParams {
            path: path_text(&folder),
            view: view(""),
            elevated: false,
        })
        .unwrap()
        .listing;
    context
        .call::<SetView>(gf_contracts::browse::SetViewParams {
            listing,
            view: grouped,
        })
        .unwrap();
    let sent = sent.0.lock().unwrap();
    let sent: Vec<_> = sent.iter().map(|(what, at)| (what.as_str(), *at)).collect();
    let expected = [
        ("entries", 1),
        ("order", 1),
        ("browse.groups", 2),
        ("order", 2),
    ];
    assert_eq!(sent, expected);
    fs::remove_dir_all(folder).unwrap();
}

/// Reports what a test tells it to, and counts the folders that are watched.
#[derive(Default)]
struct Reports(Mutex<Vec<watch::Listener>>, Arc<AtomicU32>, Network);

/// Set when the folders are on a network.
#[derive(Default)]
struct Network {
    used: AtomicBool,
    gone: AtomicBool,
    /// They are on drives that have their letters only while they are connected.
    letters: AtomicBool,
    /// While it is locked, folders with `silent` in their names do not answer.
    silent: Mutex<()>,
    /// Happens once, while a folder is read.
    meanwhile: Mutex<Option<Box<dyn FnOnce() + Send>>>,
}

struct Watching(Arc<AtomicU32>);

impl Drop for Watching {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::Relaxed);
    }
}

impl Source for Reports {
    fn watch(&self, folder: &Path, listener: watch::Listener) -> std::io::Result<Box<dyn Send>> {
        if folder.to_string_lossy().contains("silent") {
            drop(lock(&self.2.silent));
        }
        fs::metadata(folder)?;
        lock(&self.0).push(listener);
        self.1.fetch_add(1, Ordering::Relaxed);
        Ok(Box::new(Watching(self.1.clone())))
    }

    fn place(&self, _: &Path) -> place::Place {
        if self.2.letters.load(Ordering::Relaxed) && self.2.gone.load(Ordering::Relaxed) {
            place::Place::Missing
        } else if self.2.used.load(Ordering::Relaxed) {
            place::Place::Network
        } else {
            place::Place::Local
        }
    }

    fn is_connected(&self, _: &Path) -> bool {
        !self.2.gone.load(Ordering::Relaxed)
    }

    fn read(
        &self,
        folder: &Path,
        cancel: &gf_runtime::CancelToken,
        meanwhile: &mut dyn FnMut(&mut Folder),
    ) -> std::io::Result<Folder> {
        let found = read::folder(folder, cancel, meanwhile)?;
        if let Some(event) = lock(&self.2.meanwhile).take() {
            event();
        }
        Ok(found)
    }
}

impl Reports {
    fn tell(&self, report: impl FnOnce(&mut changes::Changes)) {
        lock(&self.0).last().unwrap().tell(report);
    }

    fn watched(&self) -> u32 {
        self.1.load(Ordering::Relaxed)
    }
}

/// Everything that one window received.
#[derive(Default)]
struct Received {
    frames: Vec<Vec<u8>>,
    /// Errors of `browse.progress`, `None` when all is well again.
    progress: Vec<Option<String>>,
    /// Times of `browse.sourceChanged`.
    sources: Vec<Option<i64>>,
}

#[derive(Default)]
struct Window(Mutex<Received>);

impl Sink for Window {
    fn event(&self, _: Option<WindowId>, name: &'static str, data: gf_runtime::EventData) {
        if name == "browse.progress" {
            let code = data["error"]["code"].as_str().map(str::to_owned);
            lock(&self.0).progress.push(code);
        }
        if name == "browse.sourceChanged" {
            lock(&self.0).sources.push(data["cachedAtMs"].as_i64());
        }
    }
    fn frame(&self, _: WindowId, bytes: Vec<u8>) {
        lock(&self.0).frames.push(bytes);
    }
    fn run(&self, _: WindowId, _: WindowTask) {}
}

/// A folder in window 1 whose changes are reported by the test, or not at all.
struct Live {
    folder: PathBuf,
    reports: Arc<Reports>,
    browse: Arc<Browse>,
    library: Arc<Tagged>,
    window: Arc<Window>,
    runtime: gf_runtime::Runtime,
    listing: ListingId,
}

const LONG: Duration = Duration::from_secs(20);

impl Live {
    fn new(name: &str, files: &[&str], source: Option<Arc<dyn Source>>, check: Duration) -> Self {
        let folder = new_folder(name);
        for file in files {
            fs::write(folder.join(file), "").unwrap();
        }
        let reports = Arc::new(Reports::default());
        let source = source.unwrap_or_else(|| reports.clone());
        let cache = folder.with_extension("cache");
        let browse = Arc::new(Browse::new(source, check, Some(cache)));
        let library = Arc::new(Tagged::default());
        let window = Arc::new(Window::default());
        let runtime = Builder::new()
            .module(Shared(browse.clone()))
            .module(Library(library.clone()))
            .build(window.clone());
        let opened = runtime
            .context()
            .for_window(WindowId(1))
            .call::<OpenListing>(gf_contracts::browse::OpenListingParams {
                path: path_text(&folder),
                view: view(""),
                elevated: false,
            })
            .unwrap();
        Self {
            folder,
            reports,
            browse,
            library,
            window,
            runtime,
            listing: opened.listing,
        }
    }

    /// Entry numbers and names of the rows, top to bottom.
    fn rows(&self) -> Vec<(u32, String)> {
        let last = {
            let received = lock(&self.window.0);
            let orders = received.frames.iter().rev();
            order(
                orders
                    .into_iter()
                    .find(|frame| word(frame, 1) == 2)
                    .unwrap(),
            )
        };
        let open = self.browse.get(self.listing).unwrap();
        let name = |entry| Some(path_text(open.path_of(entry)?.file_name()?));
        let named = |entry| Some((entry, name(entry)?));
        last.into_iter().filter_map(named).collect()
    }

    fn names(&self) -> Vec<String> {
        self.rows().into_iter().map(|(_, name)| name).collect()
    }

    /// The names of the rows as the interface puts them together from the frames, and the
    /// number of frames that it has to keep for that.
    fn received(&self) -> (Vec<String>, usize) {
        let received = lock(&self.window.0);
        let mut chunks: Vec<(Range<u32>, Vec<String>)> = vec![];
        let mut rows = vec![];
        for frame in &received.frames {
            if word(frame, 1) == 2 {
                rows = order(frame);
                continue;
            }
            let (first, end) = (word(frame, 4), word(frame, 4) + word(frame, 5));
            chunks.retain(|(old, _)| old.start < first || end < old.end);
            chunks.push((first..end, names_in(frame)));
        }
        let name = |number: &u32| {
            let mut chunks = chunks.iter().rev();
            let (numbers, names) = chunks.find(|(numbers, _)| numbers.contains(number))?;
            names.get((number - numbers.start) as usize).cloned()
        };
        (rows.iter().filter_map(name).collect(), chunks.len())
    }

    /// Sum of the sizes of the frames with entries since there were `sent` frames.
    fn bytes_since(&self, sent: usize) -> usize {
        let received = lock(&self.window.0);
        let entries = received.frames[sent..].iter().filter(|f| word(f, 1) == 1);
        entries.map(Vec::len).sum()
    }

    fn refresh(&self) {
        let context = self.runtime.context().for_window(WindowId(1));
        let listing = self.listing;
        let answer = context.call::<RefreshListing>(ListingParams { listing });
        answer.unwrap();
    }

    /// Only the test looks at the folder from now on.
    fn follow_by_hand(&self) -> (Arc<Open>, Context) {
        self.browse.services.schedule.remove(self.listing);
        let open = self.browse.get(self.listing).unwrap();
        (open, self.runtime.context().for_window(WindowId(1)))
    }

    fn wait(&self, what: &str, done: impl Fn(&Self) -> bool) {
        let limit = Instant::now() + LONG;
        while !done(self) {
            assert!(Instant::now() < limit, "{what}: {} rows", self.rows().len());
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn progress(&self) -> Vec<Option<String>> {
        lock(&self.window.0).progress.clone()
    }

    fn end(self) {
        self.runtime.window_closed(WindowId(1));
        let _ = fs::remove_dir_all(&self.folder);
        let cache = self.folder.with_extension("cache");
        if cache.exists() {
            // A listing that was closed can still be storing its contents.
            std::thread::sleep(Duration::from_millis(100));
            let _ = fs::remove_dir_all(cache);
        }
    }

    /// A folder on a network, stored for the time without a connection.
    fn network(name: &str, files: &[&str]) -> Self {
        let reports = Arc::new(Reports::default());
        reports.2.used.store(true, Ordering::Relaxed);
        let source = Some(reports.clone() as Arc<dyn Source>);
        let mut live = Self::new(name, files, source, Duration::from_millis(500));
        live.reports = reports;
        live.wait("a stored folder", |live| live.stored() == 1);
        live
    }

    fn stored(&self) -> usize {
        fs::read_dir(self.folder.with_extension("cache")).map_or(0, |files| {
            files
                .filter(|file| {
                    let path = file.as_ref().unwrap().path();
                    path.extension().is_some_and(|e| e == "folder")
                })
                .count()
        })
    }

    fn disconnect(&self) {
        self.reports.2.gone.store(true, Ordering::Relaxed);
        move_folder(&self.folder, &self.folder.with_extension("away"));
    }

    fn connect(&self) {
        move_folder(&self.folder.with_extension("away"), &self.folder);
        self.reports.2.gone.store(false, Ordering::Relaxed);
    }

    fn open_again(&mut self, view: ViewSpec) -> Result<ListingOpened> {
        let context = self.runtime.context().for_window(WindowId(1));
        let listing = self.listing;
        context.call::<CloseListing>(ListingParams { listing })?;
        *lock(&self.window.0) = Received::default();
        let opened = context.call::<OpenListing>(gf_contracts::browse::OpenListingParams {
            path: path_text(&self.folder),
            view,
            elevated: false,
        })?;
        self.listing = opened.listing;
        Ok(opened)
    }

    fn sources(&self) -> Vec<Option<i64>> {
        lock(&self.window.0).sources.clone()
    }
}

/// The names in a frame with entries; see `listing::encode_entries`.
fn names_in(frame: &[u8]) -> Vec<String> {
    let count = word(frame, 5) as usize;
    let offsets = 32 + count * 24 + (count * 4).next_multiple_of(8);
    let extensions = offsets + ((count + 1) * 4).next_multiple_of(8);
    let kinds = extensions + (count * 2).next_multiple_of(8);
    let names = kinds + count.next_multiple_of(8);
    let offset = |i: usize| names + word(&frame[offsets..], i) as usize * 2;
    let name = |i| -> String {
        let (units, _) = frame[offset(i)..offset(i + 1)].as_chunks::<2>();
        String::from_utf16_lossy(
            &units
                .iter()
                .map(|u| u16::from_le_bytes(*u))
                .collect::<Vec<_>>(),
        )
    };
    (0..count).map(name).collect()
}

/// Gives a folder another name. Windows refuses that while somebody, for example a virus
/// scanner, has a file inside open.
fn move_folder(from: &Path, to: &Path) {
    let limit = Instant::now() + LONG;
    while let Err(error) = fs::rename(from, to) {
        assert!(Instant::now() < limit, "{error}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn units(text: &str) -> Vec<u16> {
    text.encode_utf16().collect()
}

#[test]
fn reported_changes_are_sent_with_the_rows_concerned() {
    let files: Vec<String> = (0..500).map(|i| format!("{i:03}")).collect();
    let files: Vec<&str> = files.iter().map(String::as_str).collect();
    let live = Live::new("live", &files, None, LONG);
    let number = |name: &str| {
        let mut rows = live.rows().into_iter();
        rows.find(|(_, other)| other == name)
            .map(|(entry, _)| entry)
    };
    let (renamed, removed) = (number("250").unwrap(), number("007").unwrap());
    let sent = lock(&live.window.0).frames.len();

    fs::rename(live.folder.join("250"), live.folder.join("新名称")).unwrap();
    fs::remove_file(live.folder.join("007")).unwrap();
    fs::write(live.folder.join("new"), "1").unwrap();
    live.reports.tell(|changes| {
        changes.rename(&units("250"), &units("新名称"));
        for name in ["007", "new", "never seen"] {
            changes.touch(&units(name));
        }
    });
    live.wait("three changes", |live| live.names().contains(&"new".into()));
    assert_eq!((number("新名称"), number("007")), (Some(renamed), None));
    assert_eq!((number("new"), live.rows().len()), (Some(500), 500));
    assert!(live.rows().iter().all(|(entry, _)| *entry != removed));
    {
        // Not all rows again, only those that are new or different.
        let received = lock(&live.window.0);
        let entries = received.frames[sent..].iter().filter(|f| word(f, 1) == 1);
        let count: u32 = entries.map(|frame| word(frame, 5)).sum();
        assert!((2..=66).contains(&count), "{count}");
    }
    // Reports about things that are as they were lead to nothing.
    let sent = lock(&live.window.0).frames.len();
    live.reports.tell(|changes| changes.touch(&units("new")));
    std::thread::sleep(Duration::from_millis(400));
    assert_eq!(lock(&live.window.0).frames.len(), sent);
    let mut times = [0, 1, 2, 3, 4].map(|i| {
        let name = format!("later {i}");
        fs::write(live.folder.join(&name), "").unwrap();
        let began = Instant::now();
        live.reports.tell(|changes| changes.touch(&units(&name)));
        live.wait("a new file", |live| live.names().contains(&name));
        began.elapsed()
    });
    // A runner that others use as well can be slow now and then.
    times.sort();
    assert!(times[2] < Duration::from_millis(500), "{times:?}");
    live.end();
}

#[test]
fn ten_thousand_files_in_a_second_all_arrive() {
    let live = Live::new("many", &["first"], None, LONG);
    let mut most = 0;
    let began = Instant::now();
    for i in 0..10_000 {
        let name = format!("{i}.txt");
        fs::write(live.folder.join(&name), "").unwrap();
        live.reports.tell(|changes| {
            changes.touch(&units(&name));
            most = most.max(changes.names.len());
        });
    }
    for i in (0..10_000).step_by(2) {
        let name = format!("{i}.txt");
        fs::remove_file(live.folder.join(&name)).unwrap();
        live.reports.tell(|changes| changes.touch(&units(&name)));
    }
    live.wait("all changes", |live| live.rows().len() == 5001);
    assert!(most <= changes::NAMES);
    // Rows did not wait for the end, and there was not a frame for every file.
    let frames = lock(&live.window.0).frames.len();
    // Two for each look, and those are 200 ms apart.
    let most = 2 * (began.elapsed().as_millis() / 200 + 2);
    assert!((4..=most as usize).contains(&frames), "{frames} {most}");
    let (names, kept) = live.received();
    assert!(names == live.names() && kept <= 66, "{kept}");
    live.end();
}

#[test]
fn names_that_keep_changing_take_no_more_and_more_room() {
    const FILES: usize = 200;
    const ROUNDS: usize = 45;
    let name = |round: usize, i: usize| format!("{round} {i}.tmp");
    let live = Live::new("rounds", &["kept"], None, LONG);
    let open = live.browse.get(live.listing).unwrap();
    let (mut entries, mut bytes) = (vec![], vec![]);
    for round in 1..=ROUNDS {
        let sent = lock(&live.window.0).frames.len();
        for i in 0..FILES {
            fs::write(live.folder.join(name(round, i)), "").unwrap();
        }
        // After that, so that no new file is known by what one of these was.
        for i in (0..FILES).filter(|_| round > 1) {
            fs::remove_file(live.folder.join(name(round - 1, i))).unwrap();
        }
        live.refresh();
        let names = live.names();
        assert!(names.len() == FILES + 1 && names.contains(&name(round, 0)));
        assert_eq!(live.received().0, names, "{round}");
        entries.push(lock(&open.shown).folder.entries().len());
        bytes.push(live.bytes_since(sent));
    }
    // There is a limit, although no number is used twice.
    let most = |of: &[usize]| of.iter().copied().max().unwrap();
    assert!(most(&entries) <= 4096 + 3 * FILES + 1, "{entries:?}");
    assert!(most(&bytes) < 100 * (FILES + 64) * 2, "{bytes:?}");
    let last = live.rows().iter().map(|(number, _)| *number).max();
    assert!(last >= Some((FILES * ROUNDS) as u32));
    assert!(live.received().1 <= 66);
    live.end();
}

#[test]
fn a_new_name_that_nobody_reported_leaves_the_item_its_number() {
    let live = Live::new("new-names", &["a.txt", "b.txt", "照片.jpg"], None, LONG);
    let mut before = live.rows();
    for (from, to) in [
        ("a.txt", "z.txt"),
        ("b.txt", "B.TXT"),
        ("照片.jpg", "a.jpg"),
    ] {
        // In two steps, because not every system takes a new letter case for a new name.
        fs::rename(live.folder.join(from), live.folder.join("between")).unwrap();
        fs::rename(live.folder.join("between"), live.folder.join(to)).unwrap();
        before.iter_mut().find(|row| row.1 == from).unwrap().1 = to.to_owned();
    }
    live.refresh();
    let mut after = live.rows();
    let names: Vec<_> = after.iter().map(|(_, name)| name.as_str()).collect();
    assert_eq!(names, ["a.jpg", "B.TXT", "z.txt"]);
    assert_eq!(live.received().0, names);
    before.sort();
    after.sort();
    assert_eq!(after, before);
    live.end();
}

#[test]
fn a_folder_that_disappears_is_reported_and_comes_back() {
    let live = Live::new("lost", &["a"], None, Duration::from_millis(200));
    let elsewhere = live.folder.with_extension("moved");
    move_folder(&live.folder, &elsewhere);
    live.reports.tell(|changes| changes.lost = true);
    live.wait("an error", |live| live.progress().len() == 1);
    assert_eq!(live.progress(), [Some("notFound".into())]);
    assert_eq!(live.reports.watched(), 0);
    // The rows stay meanwhile.
    assert_eq!(live.names(), ["a"]);

    fs::write(elsewhere.join("b"), "").unwrap();
    move_folder(&elsewhere, &live.folder);
    live.wait("the folder", |live| live.names() == ["a", "b"]);
    live.wait("the end of the error", |live| live.progress().len() == 2);
    assert_eq!(live.progress()[1], None);
    assert_eq!(live.reports.watched(), 1);
    live.end();
}

/// The recycle bin takes folders in the same way: Windows has nothing to report then.
#[test]
fn a_folder_that_is_moved_away_without_a_report_is_noticed() {
    let live = Live::new("away", &["a"], None, Duration::from_millis(200));
    let elsewhere = live.folder.with_extension("moved");
    move_folder(&live.folder, &elsewhere);
    live.wait("an error", |live| !live.progress().is_empty());
    assert_eq!(live.progress(), [Some("notFound".into())]);
    assert_eq!(
        (live.reports.watched(), live.names()),
        (0, vec!["a".into()])
    );

    // It comes back, and is exchanged for another one before anybody looks.
    move_folder(&elsewhere, &live.folder);
    live.wait("the folder", |live| live.reports.watched() == 1);
    let other = live.folder.with_extension("other");
    fs::create_dir(&other).unwrap();
    fs::write(other.join("b"), "").unwrap();
    move_folder(&live.folder, &elsewhere);
    move_folder(&other, &live.folder);
    live.wait("the other folder", |live| live.names() == ["b"]);
    live.wait("its reports", |live| live.reports.watched() == 1);
    fs::remove_dir_all(elsewhere).unwrap();
    live.end();
}

#[test]
fn another_reason_why_a_folder_cannot_be_read_is_told_as_well() {
    let live = Live::new("reasons", &["a"], None, Duration::from_millis(200));
    let elsewhere = live.folder.with_extension("moved");
    move_folder(&live.folder, &elsewhere);
    fs::write(&live.folder, "").unwrap();
    live.reports.tell(|changes| changes.lost = true);
    let told = |live: &Live, code: Option<&str>| {
        let last = live.progress().last().cloned();
        last.is_some_and(|last| last.as_deref() == code)
    };
    live.wait("a file", |live| told(live, Some("notAFolder")));
    fs::remove_file(&live.folder).unwrap();
    live.wait("nothing", |live| told(live, Some("notFound")));
    move_folder(&elsewhere, &live.folder);
    live.wait("the folder", |live| told(live, None));
    live.end();
}

#[test]
fn a_moved_folder_is_noticed_when_something_changes_in_it() {
    // Reports go on, because the folder is still the same one.
    let live = Live::new("renamed", &["a"], None, LONG);
    let elsewhere = live.folder.with_extension("moved");
    move_folder(&live.folder, &elsewhere);
    live.reports.tell(|changes| changes.touch(&units("a")));
    live.wait("an error", |live| !live.progress().is_empty());
    assert_eq!(live.names(), ["a"]);
    fs::remove_dir_all(elsewhere).unwrap();
    live.end();
}

#[test]
fn closing_ends_the_reports() {
    let live = Live::new("ends-reports", &["a"], None, LONG);
    assert_eq!(live.reports.watched(), 1);
    let context = live.runtime.context().for_window(WindowId(1));
    let listing = live.listing;
    context
        .call::<CloseListing>(ListingParams { listing })
        .unwrap();
    live.wait("the end of the reports", |live| live.reports.watched() == 0);
    // One that is still on its way.
    let sent = lock(&live.window.0).frames.len();
    live.reports.tell(|changes| changes.read_all());
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(lock(&live.window.0).frames.len(), sent);
    live.end();
}

/// Whatever is reported while the folder is being looked at.
#[test]
fn reports_that_arrive_at_any_moment_are_not_lost() {
    let reports: [fn(&mut changes::Changes); 2] =
        [|changes| changes.read_all(), |changes| changes.lost = true];
    let live = Live::new("moments", &["a"], None, LONG * 2);
    let (open, context) = live.follow_by_hand();
    for i in 0..600_u32 {
        let name = i.to_string();
        fs::write(live.folder.join(&name), "").unwrap();
        live.reports.tell(|changes| changes.touch(&units("a")));
        let start = std::sync::Barrier::new(2);
        std::thread::scope(|scope| {
            scope.spawn(|| {
                start.wait();
                (0..i % 60 * 40).for_each(|_| std::hint::spin_loop());
                live.reports.tell(reports[i as usize % 2]);
            });
            start.wait();
            open.follow(&context);
        });
        open.follow(&context);
        let rows = lock(&open.shown).folder.len();
        assert_eq!((rows, live.reports.watched()), (i as usize + 2, 1));
        fs::remove_file(live.folder.join(&name)).unwrap();
        fs::write(live.folder.join(format!("{name} kept")), "").unwrap();
        live.reports.tell(|changes| {
            changes.touch(&units(&name));
            changes.touch(&units(&format!("{name} kept")));
        });
        open.follow(&context);
    }
    live.end();
}

#[test]
fn reports_that_end_although_the_folder_is_there_begin_again() {
    let live = Live::new("again", &["a"], None, LONG * 2);
    let watched = |live: &Live| lock(&live.reports.0).len();
    // A drive is to be ejected, and nobody opens anything on it until that is over.
    let time = Duration::from_millis(600);
    let began = Instant::now();
    live.reports.tell(|changes| {
        changes.lost = true;
        changes.not_before = Some(began + time);
    });
    fs::write(live.folder.join("b"), "").unwrap();
    live.wait("the folder", |live| live.names() == ["a", "b"]);
    assert!(began.elapsed() >= time);
    assert_eq!((watched(&live), live.reports.watched()), (2, 1));
    // It could not be ejected.
    live.reports.tell(|changes| {
        changes.lost = true;
        changes.not_before = Some(Instant::now() + LONG * 2);
    });
    live.reports.tell(|changes| changes.not_before = None);
    live.wait("new reports", |live| watched(live) == 3);
    fs::write(live.folder.join("c"), "").unwrap();
    live.reports.tell(|changes| changes.touch(&units("c")));
    live.wait("a new file", |live| live.names().len() == 3);
    live.end();
}

#[test]
fn a_short_name_in_a_report_leads_to_the_item() {
    let live = Live::new("short", &["a"], None, LONG * 2);
    fs::write(live.folder.join("a long name.html"), "").unwrap();
    live.reports
        .tell(|changes| changes.touch(&units("ALONGN~1.HTM")));
    live.wait("a new file", |live| live.names().len() == 2);
    live.end();
}

/// Its handles are not closed before the lock is free.
struct Stuck(Arc<Mutex<()>>);

struct StuckHandle(Arc<Mutex<()>>);

impl Drop for StuckHandle {
    fn drop(&mut self) {
        drop(lock(&self.0));
    }
}

impl Source for Stuck {
    fn watch(&self, _: &Path, _: watch::Listener) -> std::io::Result<Box<dyn Send>> {
        Ok(Box::new(StuckHandle(self.0.clone())))
    }
}

#[test]
fn a_window_closes_although_a_drive_does_not_let_go() {
    let stuck = Arc::new(Mutex::new(()));
    let source = Arc::new(Stuck(stuck.clone()));
    let live = Live::new("stuck", &["a"], Some(source), LONG);
    let held = lock(&stuck);
    let (send, closed) = std::sync::mpsc::channel();
    std::thread::scope(|scope| {
        scope.spawn(|| {
            live.runtime.window_closed(WindowId(1));
            send.send(()).unwrap();
        });
        let closed = closed.recv_timeout(LONG);
        drop(held);
        assert_eq!(closed, Ok(()));
    });
    live.end();
}

/// Numbers that look random and are the same every time.
pub struct Random(pub u64);

impl Random {
    pub fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    pub fn below(&mut self, limit: usize) -> usize {
        (self.next() % limit as u64) as usize
    }
}

/// A folder on the disk that changes at random, and what is known about it.
struct Changing<'a> {
    live: &'a Live,
    reports: watch::Listener,
    random: Random,
    /// Names, and a number for every file, by what is the same name for Windows.
    items: BTreeMap<String, (String, u64)>,
    files: u64,
    /// Something was not reported.
    secret: bool,
}

impl Changing<'_> {
    fn name(&mut self) -> String {
        let number = self.random.below(300);
        let start = ["a", "É", "报告 ", "行 ", "z-"][number % 5];
        let end = [".txt", "", ".JPG"][number % 3];
        format!("{start}{number}{end}")
    }

    fn free_name(&mut self) -> String {
        loop {
            let name = self.name();
            if !self.items.contains_key(&name.to_lowercase()) {
                return name;
            }
        }
    }

    /// Takes one of the files out.
    fn any(&mut self) -> (String, u64) {
        let place = self.random.below(self.items.len());
        let key = self.items.keys().nth(place).unwrap().clone();
        self.items.remove(&key).unwrap()
    }

    fn put(&mut self, name: String, file: u64) {
        self.items.insert(name.to_lowercase(), (name, file));
    }

    fn write(&mut self, name: &str) -> u64 {
        self.files += 1;
        let contents = vec![b'.'; self.files as usize % 1000];
        fs::write(self.live.folder.join(name), contents).unwrap();
        self.tell(|changes| changes.touch(&units(name)));
        self.files
    }

    fn delete(&self, name: &str) {
        fs::remove_file(self.live.folder.join(name)).unwrap();
        self.tell(|changes| changes.touch(&units(name)));
    }

    fn rename(&self, from: &str, to: &str) {
        let folder = &self.live.folder;
        fs::rename(folder.join(from), folder.join(to)).unwrap();
        self.tell(|changes| changes.rename(&units(from), &units(to)));
    }

    fn tell(&self, report: impl FnOnce(&mut changes::Changes)) {
        if !self.secret {
            self.reports.tell(report);
        }
    }

    fn change(&mut self) {
        match self.random.below(8) {
            0 | 1 => {
                let name = self.free_name();
                let file = self.write(&name);
                self.put(name, file);
            }
            2 => {
                let (name, _) = self.any();
                self.delete(&name);
            }
            3 => {
                let to = self.free_name();
                let (from, file) = self.any();
                self.rename(&from, &to);
                self.put(to, file);
            }
            4 => {
                // Onto another one, which is gone then.
                let ((from, file), (to, _)) = (self.any(), self.any());
                self.rename(&from, &to);
                self.put(to, file);
            }
            5 => {
                let ((a, first), (b, second)) = (self.any(), self.any());
                for (from, to) in [(&*a, "between"), (&*b, &*a), ("between", &*b)] {
                    self.rename(from, to);
                }
                self.put(b, first);
                self.put(a, second);
            }
            6 => {
                let (from, file) = self.any();
                let to = from.to_lowercase();
                let to = if from == to { from.to_uppercase() } else { to };
                // Not every system takes a new letter case for a new name.
                self.rename(&from, "between");
                self.rename("between", &to);
                self.put(to, file);
            }
            _ => {
                // As some programs save.
                let (name, _) = self.any();
                let file = self.write("new.tmp");
                self.rename(&name, "old.tmp");
                self.rename("new.tmp", &name);
                self.delete("old.tmp");
                self.put(name, file);
            }
        }
    }
}

/// Rows as `browse.open` shows them now.
fn opened_again(live: &Live, view: &ViewSpec) -> Vec<String> {
    let context = live.runtime.context().for_window(WindowId(2));
    let before = lock(&live.window.0).frames.len();
    let opened = context.call::<OpenListing>(gf_contracts::browse::OpenListingParams {
        path: path_text(&live.folder),
        view: view.clone(),
        elevated: false,
    });
    let listing = opened.unwrap().listing;
    let frames = lock(&live.window.0).frames.split_off(before);
    let rows = described(live, listing, &order(frames.last().unwrap()));
    let params = ListingParams { listing };
    context.call::<CloseListing>(params).unwrap();
    rows
}

/// Everything about the rows with these numbers, which are different ones.
fn described(live: &Live, listing: ListingId, numbers: &[u32]) -> Vec<String> {
    assert_eq!(numbers.iter().collect::<HashSet<_>>().len(), numbers.len());
    let open = live.browse.get(listing).unwrap();
    let shown = lock(&open.shown);
    let row = |&number: &u32| {
        let row = &shown.folder.rows(number..number + 1)[0];
        let name = String::from_utf16_lossy(row.name);
        let times = (row.created_ms, row.modified_ms);
        format!("{name} {:?} {:?} {times:?}", row.size, row.kind)
    };
    numbers.iter().map(row).collect()
}

fn some_view(random: &mut Random) -> ViewSpec {
    let mut view = view(["", "", "", "a", "1", "bg", "hang", "baogoa"][random.below(8)]);
    view.sort = [SortKey::Name, SortKey::Name, SortKey::Size, SortKey::Kind][random.below(4)];
    view.descending = random.below(2) == 0;
    if random.below(3) == 0 {
        view.collation = ChineseCollation::Stroke;
    }
    view
}

/// After any changes the rows are the same as when the folder is opened again, and no number
/// passes from a file that is still there to another one.
///
/// `BROWSE_SEEDS=5000 cargo test -p gf-browse random_changes_end` tries more of them.
#[test]
fn random_changes_end_like_opening_the_folder_again() {
    let seeds = std::env::var("BROWSE_SEEDS").map_or(8, |seeds| seeds.parse().unwrap());
    for seed in 1..=seeds {
        random_changes(seed);
    }
}

fn random_changes(seed: u64) {
    const STEPS: usize = 60;
    let live = Live::new(&format!("random-{seed}"), &[], None, LONG * 2);
    let (open, context) = live.follow_by_hand();
    let mut changing = Changing {
        live: &live,
        reports: lock(&live.reports.0)[0].clone(),
        random: Random(seed * 0x9E37_79B9),
        items: BTreeMap::new(),
        files: 0,
        secret: true,
    };
    for _ in 0..150 {
        let name = changing.free_name();
        let file = changing.write(&name);
        changing.put(name, file);
    }
    live.refresh();
    let mut shown_view = view("");
    // The file that every number stands for.
    let mut known: HashMap<u32, u64> = HashMap::new();
    for step in 0..STEPS {
        changing.secret = changing.random.below(10) == 0;
        let changes = 1 + changing.random.below(4) * changing.random.below(2);
        for _ in 0..changes {
            changing.change();
        }
        if changing.random.below(4) == 0 {
            shown_view = some_view(&mut changing.random);
            set_view(&context, live.listing, shown_view.clone());
        }
        let stopped = changing.random.below(8) == 0;
        if stopped {
            let (context, listing) = (context.clone(), live.listing);
            let params = ListingParams { listing };
            *lock(&live.reports.2.meanwhile) = Some(Box::new({
                let context = context.clone();
                move || drop(context.call::<StopListing>(params))
            }));
            let ended = context.call::<RefreshListing>(ListingParams { listing });
            assert_eq!(ended.unwrap_err().code, ErrorCode::Cancelled);
            // Single changes still show, and the rest with the next refresh.
            changing.change();
            open.follow(&context);
        }
        if changing.secret || stopped || changing.random.below(6) == 0 {
            live.refresh();
        } else {
            open.follow(&context);
        }

        let rows = live.rows();
        let numbers: Vec<u32> = rows.iter().map(|(number, _)| *number).collect();
        let now = described(&live, live.listing, &numbers);
        let expected = opened_again(&live, &shown_view);
        let differs = now.iter().zip(&expected).find(|(row, other)| row != other);
        assert!(now == expected, "seed {seed}, step {step}: {differs:?}");
        let names: Vec<_> = rows.iter().map(|(_, name)| name.clone()).collect();
        assert_eq!(live.received().0, names, "seed {seed}, step {step}");
        if shown_view.filter.is_empty() {
            assert_eq!(rows.len(), changing.items.len());
        }
        if changing.secret || stopped {
            // Only the names tell which item is which then.
            known.clear();
        }
        let files: HashSet<u64> = changing.items.values().map(|(_, file)| *file).collect();
        for (number, name) in rows {
            let file = changing.items[&name.to_lowercase()].1;
            let before = known.insert(number, file).filter(|&before| before != file);
            let passed_on = before.is_some_and(|before| files.contains(&before));
            assert!(!passed_on, "seed {seed}, step {step}: {name}");
        }
    }
    live.end();
}

/// Like a network drive that reports nothing.
struct Silent;

impl Source for Silent {
    fn watch(&self, _: &Path, _: watch::Listener) -> std::io::Result<Box<dyn Send>> {
        Err(std::io::ErrorKind::Unsupported.into())
    }
}

#[test]
fn a_new_file_changes_the_time_of_its_folder() {
    let check = Duration::from_millis(500);
    let live = Live::new("time", &["a"], Some(Arc::new(Silent)), check);
    let write = |name: &str| fs::write(live.folder.join(name), "").unwrap();
    for i in 0..5 {
        if i < 4 {
            // Both files come within one step of the clock, and only the first one is read.
            write(&format!("{i} before"));
            live.refresh();
        } else {
            std::thread::sleep(check * 6);
        }
        let began = Instant::now();
        let time = fs::metadata(&live.folder).unwrap().modified().unwrap();
        write(&format!("{i} after"));
        // The steps of Windows are long enough.
        if cfg!(unix) && i < 4 {
            let folder = fs::File::open(&live.folder).unwrap();
            folder.set_modified(time).unwrap();
        }
        let count = 2 * (i + 1) + usize::from(i < 4);
        live.wait("a new file", |live| live.names().len() == count);
        // Without the time it would be found when everything is read again, after twelve checks.
        assert!(began.elapsed() < check * 9, "{i}");
    }
    live.end();
}

#[test]
fn a_folder_without_reports_is_checked() {
    let check = Duration::from_millis(100);
    let live = Live::new("checked", &["a"], Some(Arc::new(Silent)), check);
    fs::write(live.folder.join("b"), "").unwrap();
    live.wait("a new file", |live| live.names() == ["a", "b"]);
    // The time of the folder does not tell about this one.
    let entries = |live: &Live| {
        let received = lock(&live.window.0);
        let entries = received.frames.iter().filter(|frame| word(frame, 1) == 1);
        entries.count()
    };
    let sent = entries(&live);
    fs::write(live.folder.join("a"), "123").unwrap();
    live.wait("a new size", |live| entries(live) > sent);
    live.end();
}

#[test]
fn operations_of_the_application_show_at_once_without_reports() {
    let files = ["a", "b", "x", "y"];
    // A check would come too late.
    let live = Live::new("operated", &files, Some(Arc::new(Silent)), LONG * 2);
    let before = live.rows();
    let path = |name: &str| path_text(live.folder.join(name));
    let change = |from: &str, to: &str| gf_contracts::ops::PathChange {
        from: path(from),
        to: path(to),
    };
    for (from, to) in [("a", "c"), ("x", "between"), ("y", "x"), ("between", "y")] {
        fs::rename(live.folder.join(from), live.folder.join(to)).unwrap();
    }
    fs::remove_file(live.folder.join("b")).unwrap();
    for new in ["d", "e"] {
        fs::write(live.folder.join(new), "").unwrap();
    }
    live.runtime.context().emit(ItemsChanged {
        task: gf_contracts::TaskId(1),
        started_ms: 0,
        destination: None,
        created: vec![path("d")],
        moved: vec![change("a", "c"), change("x", "y"), change("y", "x")],
        restored: vec![gf_contracts::ops::RestoredItem {
            from: path("elsewhere/e"),
            to: path("e"),
            deleted_ms: Some(1),
        }],
        removed: vec![path("b")],
    });
    live.wait("the result", |live| {
        live.names() == ["c", "d", "e", "x", "y"]
    });
    let number = |row: usize| live.rows()[row].0;
    let renamed = [0, 3, 2].map(|row| before[row].0);
    assert_eq!([number(0), number(3), number(4)], renamed);
    live.end();
}

#[test]
fn stored_contents_are_shown_without_a_connection() {
    let mut live = Live::network("offline", &["a", "b"]);
    live.disconnect();
    let opened = live.open_again(view("")).unwrap();
    assert!(opened.cached_at_ms.is_some() && opened.capabilities.is_network);
    assert!(!opened.capabilities.can_write);
    assert_eq!(live.names(), ["a", "b"]);
    let numbers = live.rows();
    lock(&live.library.names).push("b");
    live.open_again(blue()).unwrap();
    assert_eq!(live.names(), ["b"]);
    live.open_again(view("")).unwrap();

    fs::write(live.folder.with_extension("away").join("c"), "").unwrap();
    live.connect();
    live.wait("the folder itself", |live| live.names() == ["a", "b", "c"]);
    assert_eq!(live.rows()[..2], numbers);
    assert_eq!(live.sources(), [None]);
    assert_eq!(live.progress(), []);
    assert!(live.open_again(view("")).unwrap().capabilities.can_write);
    live.end();
}

#[test]
fn a_drive_without_its_letter_is_the_one_that_was_there() {
    let mut live = Live::network("letters", &["a"]);
    live.reports.2.letters.store(true, Ordering::Relaxed);
    live.disconnect();
    let opened = live.open_again(view("")).unwrap();
    assert!(opened.cached_at_ms.is_some() && opened.capabilities.is_network);
    // Longer than until it is tried again.
    std::thread::sleep(Duration::from_millis(400));
    assert_eq!((live.sources(), live.progress()), (vec![], vec![]));
    live.connect();
    live.wait("the connection", |live| live.sources() == [None]);
    // From here on it is stored and checked as before.
    let stored = || live.browse.services.cache.as_ref()?.read(&live.folder);
    let before = stored().unwrap().read_at;
    fs::write(live.folder.join("b"), "").unwrap();
    live.wait("a new file", |live| live.names() == ["a", "b"]);
    live.disconnect();
    live.wait("the loss", |live| live.sources().len() == 2);
    // Closing stores what is not stored yet.
    live.runtime.window_closed(WindowId(1));
    let two = || stored().is_some_and(|stored| stored.folder.len() == 2);
    let limit = Instant::now() + LONG;
    while !two() {
        assert!(Instant::now() < limit);
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(stored().unwrap().read_at > before);
    live.connect();
    live.end();
}

#[test]
fn stored_contents_do_not_replace_those_that_were_read() {
    let live = Live::network("overtaken", &["a"]);
    let open = live.browse.get(live.listing).unwrap();
    let context = live.runtime.context().for_window(WindowId(1));
    let sent = lock(&live.window.0).frames.len();
    assert_eq!(open.show_stored(&context), None);
    assert_eq!(lock(&live.window.0).frames.len(), sent);
    live.end();
}

#[test]
fn contents_that_keep_changing_are_stored_now_and_then() {
    let live = Live::network("interval", &["a"]);
    let stored = || {
        let stored = live.browse.services.cache.as_ref()?.read(&live.folder);
        stored.map(|stored| stored.folder.len())
    };
    fs::write(live.folder.join("b"), "").unwrap();
    live.reports.tell(|changes| changes.touch(&units("b")));
    live.wait("a new file", |live| live.names().len() == 2);
    // It is not written to the disk with every change.
    assert_eq!(stored(), Some(1));
    live.wait("the new contents", |_| stored() == Some(2));
    live.end();
}

/// What goes wrong when a folder on a network is read.
struct Failing {
    /// Number of an error of Windows, or 0 when everything is well.
    error: AtomicU32,
    readings: AtomicU32,
}

impl Source for Failing {
    fn watch(&self, _: &Path, _: watch::Listener) -> std::io::Result<Box<dyn Send>> {
        Err(std::io::ErrorKind::Unsupported.into())
    }
    fn read(
        &self,
        folder: &Path,
        cancel: &gf_runtime::CancelToken,
        meanwhile: &mut dyn FnMut(&mut Folder),
    ) -> std::io::Result<Folder> {
        self.readings.fetch_add(1, Ordering::Relaxed);
        match self.error.load(Ordering::Relaxed) {
            0 => read::folder(folder, cancel, meanwhile),
            error => Err(std::io::Error::from_raw_os_error(error as i32)),
        }
    }
    fn place(&self, _: &Path) -> place::Place {
        place::Place::Network
    }
}

#[test]
fn a_login_that_is_refused_is_not_tried_again() {
    const LOGON_FAILURE: u32 = 1326;
    let source = Arc::new(Failing {
        error: AtomicU32::new(0),
        readings: AtomicU32::new(0),
    });
    let check = Duration::from_millis(200);
    let mut live = Live::new("login", &["a"], Some(source.clone()), check);
    live.wait("a stored folder", |live| live.stored() == 1);
    source.error.store(LOGON_FAILURE, Ordering::Relaxed);
    let refused = [Some("unauthorized".into())];
    // While it is open, when it is opened with stored contents, and without them.
    live.wait("an error", |live| live.progress() == refused);
    assert_eq!(live.sources().len(), 1);
    assert!(live.open_again(view("")).unwrap().cached_at_ms.is_some());
    assert_eq!(
        (live.names(), live.progress()),
        (vec!["a".into()], refused.into())
    );
    let readings = source.readings.load(Ordering::Relaxed);
    std::thread::sleep(check * 3);
    assert_eq!(source.readings.load(Ordering::Relaxed), readings);

    source.error.store(0, Ordering::Relaxed);
    live.refresh();
    assert_eq!(
        (live.sources(), live.progress().last()),
        (vec![None], Some(&None))
    );
    source.error.store(LOGON_FAILURE, Ordering::Relaxed);
    live.browse.get(live.listing).unwrap().store();
    live.browse
        .services
        .cache
        .as_ref()
        .unwrap()
        .clear()
        .unwrap();
    let error = live.open_again(view("")).unwrap_err();
    assert_eq!(error.code, ErrorCode::Unauthorized);
    live.end();
}

#[test]
fn a_reading_that_fails_unexpectedly_is_answered() {
    struct Broken;
    impl Source for Broken {
        fn watch(&self, _: &Path, _: watch::Listener) -> std::io::Result<Box<dyn Send>> {
            panic!("as this test wants it")
        }
    }
    let browse = Browse::new(Arc::new(Broken), LONG, None);
    let runtime = Builder::new()
        .module(browse)
        .build(Arc::new(Frames::default()));
    let context = runtime.context().for_window(WindowId(1));
    let (send, answer) = std::sync::mpsc::channel();
    std::thread::scope(|scope| {
        scope.spawn(move || {
            let opened = context.call::<OpenListing>(gf_contracts::browse::OpenListingParams {
                path: path_text(std::env::temp_dir()),
                view: view(""),
                elevated: false,
            });
            let _ = send.send(opened.map_err(|error| error.code));
        });
        let answer = answer.recv_timeout(LONG);
        runtime.window_closed(WindowId(1));
        assert_eq!(answer.unwrap().err(), Some(ErrorCode::Internal));
    });
}

#[test]
fn a_connection_that_is_lost_is_told_once_and_the_rows_stay() {
    let live = Live::network("dropped", &["a", "b"]);
    let before = SystemTimeMs::now();
    live.disconnect();
    live.wait("the loss", |live| !live.sources().is_empty());
    let at = live.sources()[0].unwrap();
    assert!((before.0 - 60_000..=SystemTimeMs::now().0).contains(&at));
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!((live.sources().len(), live.names().len()), (1, 2));
    live.connect();
    live.wait("the connection", |live| live.sources().len() == 2);
    assert_eq!((live.sources()[1], live.progress()), (None, vec![]));
    // The server is there, but not the folder.
    fs::remove_dir_all(&live.folder).unwrap();
    live.wait("an error", |live| !live.progress().is_empty());
    assert_eq!(live.progress(), [Some("notFound".into())]);
    assert_eq!(live.sources().len(), 2);
    live.end();
}

struct SystemTimeMs(i64);

impl SystemTimeMs {
    fn now() -> Self {
        let since = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
        Self(since.unwrap().as_millis() as i64)
    }
}

#[test]
fn stored_contents_can_be_cleared() {
    let mut live = Live::network("cleared", &["a"]);
    let clear = |live: &Live| live.runtime.context().call::<ClearCached>(Empty {});
    clear(&live).unwrap();
    assert_eq!(live.stored(), 0);
    live.disconnect();
    let error = live.open_again(view("")).unwrap_err();
    assert_eq!(error.code, ErrorCode::Offline);
    // What Windows said.
    assert_eq!(error.os_code.is_some(), cfg!(windows));
    live.connect();
    live.end();
}

#[test]
fn folders_on_local_drives_are_not_stored() {
    let live = Live::new("local", &["a"], None, Duration::from_millis(100));
    fs::write(live.folder.join("b"), "").unwrap();
    live.reports.tell(|changes| changes.read_all());
    live.wait("a change", |live| live.names().len() == 2);
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(live.stored(), 0);
    live.end();
}

#[test]
fn a_folder_that_does_not_answer_holds_up_nothing_else() {
    let mut live = Live::network("silent", &["a"]);
    let reports = live.reports.clone();
    let silent = lock(&reports.2.silent);
    let began = std::time::Instant::now();
    // Its stored contents come instead.
    assert!(live.open_again(view("")).unwrap().cached_at_ms.is_some());
    assert_eq!(live.names(), ["a"]);

    // Another listing opens, changes its view and closes meanwhile.
    let other = new_folder("other");
    let params = |path: &Path| gf_contracts::browse::OpenListingParams {
        path: path_text(path),
        view: view(""),
        elevated: false,
    };
    let context = live.runtime.context().for_window(WindowId(2));
    let opened = context.call::<OpenListing>(params(&other)).unwrap();
    assert!(opened.cached_at_ms.is_none());
    let listing = opened.listing;
    let view = view("a");
    context
        .call::<SetView>(gf_contracts::browse::SetViewParams { listing, view })
        .unwrap();
    context
        .call::<CloseListing>(ListingParams { listing })
        .unwrap();

    // Without stored contents an opening waits, until its window closes.
    live.runtime
        .context()
        .call::<ClearCached>(Empty {})
        .unwrap();
    std::thread::scope(|scope| {
        let context = live.runtime.context().for_window(WindowId(3));
        let params = params(&live.folder);
        let opening = scope.spawn(move || context.call::<OpenListing>(params));
        std::thread::sleep(Duration::from_millis(200));
        assert!(!opening.is_finished());
        live.runtime.window_closed(WindowId(3));
        let error = opening.join().unwrap().unwrap_err();
        assert_eq!(error.code, ErrorCode::Cancelled);
    });
    assert!(began.elapsed() < LONG / 2);
    drop(silent);
    live.wait("an answer", |live| live.sources() == [None]);
    fs::remove_dir_all(other).unwrap();
    live.end();
}

/// A disk that needs its time: 2,000 files, 50 of them every 10 milliseconds. The second half
/// follows when the test allows it, however long that takes.
#[derive(Default)]
struct Slow {
    released: AtomicBool,
    /// It does not notice that a reading is cancelled while it waits.
    deaf: AtomicBool,
    /// Time in milliseconds until the first files.
    late: AtomicU32,
    /// The first one is not there any more.
    changed: AtomicBool,
    network: AtomicBool,
    gone: AtomicBool,
    /// After this many files, when it is not 0. The ones before have been taken over then.
    breaks_off: AtomicU32,
    readings: AtomicU32,
}

impl Source for Slow {
    fn watch(&self, _: &Path, _: watch::Listener) -> std::io::Result<Box<dyn Send>> {
        Ok(Box::new(()))
    }

    fn read(
        &self,
        _: &Path,
        cancel: &gf_runtime::CancelToken,
        meanwhile: &mut dyn FnMut(&mut Folder),
    ) -> std::io::Result<Folder> {
        let first = self.readings.fetch_add(1, Ordering::Relaxed) == 0;
        let is = |state: &AtomicBool| state.load(Ordering::Relaxed);
        if is(&self.gone) {
            return Err(std::io::ErrorKind::NetworkUnreachable.into());
        }
        std::thread::sleep(Duration::from_millis(
            self.late.load(Ordering::Relaxed).into(),
        ));
        let mut found = Folder::default();
        for i in u32::from(is(&self.changed))..2000 {
            while i == 1000 && !is(&self.released) && (is(&self.deaf) || !cancel.is_cancelled()) {
                std::thread::sleep(Duration::from_millis(10));
            }
            if cancel.is_cancelled() {
                break;
            }
            // Not in the order in which they are shown.
            let name = units(&format!("{:04}", (i * 7) % 2000));
            found.push(&read::row(&name, false), u64::from(i) + 1);
            if i % 50 == 49 {
                meanwhile(&mut found);
                std::thread::sleep(Duration::from_millis(10));
            }
            if i + 1 == self.breaks_off.load(Ordering::Relaxed) {
                while first && found.len() > 0 {
                    std::thread::sleep(Duration::from_millis(10));
                    meanwhile(&mut found);
                }
                return Err(if is(&self.network) {
                    self.gone.store(true, Ordering::Relaxed);
                    std::io::ErrorKind::NetworkUnreachable.into()
                } else {
                    std::io::ErrorKind::PermissionDenied.into()
                });
            }
        }
        Ok(found)
    }

    fn place(&self, _: &Path) -> place::Place {
        if self.network.load(Ordering::Relaxed) {
            place::Place::Network
        } else {
            place::Place::Local
        }
    }

    fn is_connected(&self, _: &Path) -> bool {
        !self.gone.load(Ordering::Relaxed)
    }
}

/// Whether the last order says that the listing is complete.
fn is_complete(live: &Live) -> bool {
    let received = lock(&live.window.0);
    let last = received.frames.iter().rfind(|frame| word(frame, 1) == 2);
    word(last.unwrap(), 7) == 1
}

#[test]
fn the_first_rows_of_a_large_folder_do_not_wait_for_the_others() {
    let slow = Arc::new(Slow::default());
    let live = Live::new("batches", &[], Some(slow.clone()), LONG);
    assert!(!is_complete(&live));
    let first = live.rows();
    assert!((1..=1000).contains(&first.len()), "{}", first.len());
    // One of the first files has the tag, and the last one.
    *lock(&live.library.names) = vec!["0007", "1993"];
    let context = live.runtime.context().for_window(WindowId(1));
    set_view(&context, live.listing, blue());
    assert_eq!(live.names(), ["0007"]);
    slow.released.store(true, Ordering::Relaxed);
    live.wait("all rows", is_complete);
    assert_eq!(live.names(), ["0007", "1993"]);
    set_view(&context, live.listing, view(""));
    let all = live.rows();
    let names: Vec<String> = (0..2000).map(|i| format!("{i:04}")).collect();
    assert_eq!(live.names(), names);
    // Numbers of the first rows are the same, and nothing was sent twice.
    assert!(first.iter().all(|row| all.contains(row)));
    let received = lock(&live.window.0);
    let entries = received.frames.iter().filter(|frame| word(frame, 1) == 1);
    assert_eq!(entries.map(|frame| word(frame, 5)).sum::<u32>(), 2000);
    assert!(received.frames.is_sorted_by_key(|frame| word(frame, 3)));
    // It took longer than 300 ms, so there was a progress and an end of it.
    assert!(received.progress.len() >= 2 && received.progress.iter().all(Option::is_none));
    drop(received);
    live.end();
}

/// Ends the reading, and returns how long that took.
fn stop(live: &Live) -> Duration {
    let context = live.runtime.context().for_window(WindowId(1));
    let began = std::time::Instant::now();
    let listing = live.listing;
    context
        .call::<StopListing>(ListingParams { listing })
        .unwrap();
    let stopped = [Some("cancelled".into())];
    live.wait("the end", |live| live.progress().ends_with(&stopped));
    began.elapsed()
}

#[test]
fn a_folder_that_is_gone_is_noticed_also_after_stopping() {
    let slow = Arc::new(Slow::default());
    let check = Duration::from_millis(200);
    let live = Live::new("stopped-gone", &[], Some(slow.clone()), check);
    stop(&live);
    let elsewhere = live.folder.with_extension("moved");
    move_folder(&live.folder, &elsewhere);
    let missing = [Some("notFound".into())];
    live.wait("an error", |live| live.progress().ends_with(&missing));
    assert!(!live.rows().is_empty() && !is_complete(&live));
    assert_eq!(slow.readings.load(Ordering::Relaxed), 1);
    fs::remove_dir_all(elsewhere).unwrap();
    live.end();
}

/// Sends requests as the interface does, without waiting for the answers.
fn request(live: &Live, methods: &[&str]) -> std::sync::mpsc::Receiver<String> {
    let (send, answers) = std::sync::mpsc::channel();
    for method in methods {
        let listing = live.listing.0;
        let message = format!(r#"{{"id":1,"method":"{method}","params":{{"listing":{listing}}}}}"#);
        let send = send.clone();
        live.runtime
            .receive(WindowId(1), message, move |answer| drop(send.send(answer)));
    }
    answers
}

#[test]
fn every_reading_that_the_user_ends_is_reported() {
    let slow = Arc::new(Slow::default());
    let live = Live::new("stopped-again", &[], Some(slow.clone()), LONG);
    stop(&live);
    let (rows, stopped) = (live.rows(), Some("cancelled".to_owned()));
    let count = || {
        live.progress()
            .iter()
            .filter(|error| **error == stopped)
            .count()
    };
    for i in 0..20 {
        // At once, or when it is under way.
        let answers = request(&live, &["browse.refresh"]);
        std::thread::sleep(Duration::from_millis(i % 5 * 5));
        let stopping = request(&live, &["browse.stop"]);
        assert!(answers.recv_timeout(LONG).unwrap().contains("cancelled"));
        assert!(stopping.recv_timeout(LONG).unwrap().contains("result"));
        assert_eq!(count(), i as usize + 2);
        assert_eq!(live.progress().last(), Some(&stopped));
    }
    // Nothing is left to be ended.
    stop(&live);
    assert_eq!((count(), live.rows()), (21, rows));
    slow.released.store(true, Ordering::Relaxed);
    live.refresh();
    assert!(is_complete(&live) && live.progress().last() == Some(&None));
    // The rows of a whole reading stay as well.
    slow.released.store(false, Ordering::Relaxed);
    let readings = slow.readings.load(Ordering::Relaxed);
    let answers = request(&live, &["browse.refresh"]);
    let begun = |_: &Live| slow.readings.load(Ordering::Relaxed) > readings;
    live.wait("a reading", begun);
    stop(&live);
    assert!(answers.recv_timeout(LONG).unwrap().contains("cancelled"));
    assert_eq!((live.rows().len(), count()), (2000, 22));
    live.end();
}

#[test]
fn a_reading_ends_for_the_user_although_the_disk_does_not_answer() {
    let mut times = vec![];
    for i in 0..3 {
        let slow = Arc::new(Slow::default());
        slow.deaf.store(true, Ordering::Relaxed);
        let live = Live::new(&format!("deaf-{i}"), &[], Some(slow.clone()), LONG);
        // Until it waits for the disk.
        std::thread::sleep(Duration::from_millis(400));
        times.push(stop(&live));
        let (rows, sent) = (live.rows(), lock(&live.window.0).frames.len());
        // The next reading waits for the first one, and can be ended all the same.
        let _answers = request(&live, &["browse.refresh"]);
        std::thread::sleep(Duration::from_millis(50));
        let reports = live.progress().len();
        times.push(stop(&live));
        assert_eq!(live.progress().len(), reports + 1);
        // What comes late is not shown.
        slow.released.store(true, Ordering::Relaxed);
        std::thread::sleep(Duration::from_millis(400));
        assert_eq!(lock(&live.window.0).frames.len(), sent);
        assert_eq!((live.rows(), live.progress().len()), (rows, reports + 1));
        assert_eq!(slow.readings.load(Ordering::Relaxed), 1);
        live.refresh();
        assert!(is_complete(&live) && live.rows().len() == 2000);
        live.end();
    }
    // A runner that others use as well can be slow now and then.
    times.sort();
    assert!(times[3] < Duration::from_millis(200), "{times:?}");
}

#[test]
fn a_connection_that_breaks_during_the_first_reading_is_told() {
    let slow = Arc::new(Slow::default());
    slow.released.store(true, Ordering::Relaxed);
    slow.network.store(true, Ordering::Relaxed);
    slow.breaks_off.store(1500, Ordering::Relaxed);
    let check = Duration::from_millis(500);
    let live = Live::new("broken-network", &[], Some(slow.clone()), check);
    let offline = [Some("offline".into())];
    live.wait("an error", |live| live.progress().ends_with(&offline));
    assert_eq!((live.rows().len(), live.sources().len()), (1500, 1));
    assert!(!is_complete(&live));
    slow.breaks_off.store(0, Ordering::Relaxed);
    slow.gone.store(false, Ordering::Relaxed);
    live.wait("the rest", is_complete);
    live.wait("the end", |live| live.progress().ends_with(&[None]));
    assert_eq!(
        (live.rows().len(), live.sources().last()),
        (2000, Some(&None))
    );
    live.end();
}

#[test]
fn rows_that_come_after_the_stored_ones_take_their_place() {
    let slow = Arc::new(Slow::default());
    slow.released.store(true, Ordering::Relaxed);
    slow.network.store(true, Ordering::Relaxed);
    let check = Duration::from_millis(500);
    let mut live = Live::new("late", &[], Some(slow.clone()), check);
    live.wait("stored rows", |live| live.stored() == 1);
    slow.late.store(500, Ordering::Relaxed);
    slow.changed.store(true, Ordering::Relaxed);
    assert!(live.open_again(view("")).unwrap().cached_at_ms.is_some());
    let before = live.rows();
    assert_eq!(before.len(), 2000);
    live.wait("the folder", |live| live.sources() == [None]);
    // The same rows but for the one that is gone, and none of them twice.
    assert_eq!(live.rows(), before[1..]);
    assert_eq!(live.received().0.len(), 1999);
    live.end();
}

#[test]
fn a_network_that_is_gone_after_stopping_is_told_until_it_is_back() {
    let live = Live::network("stopped-network", &["a"]);
    let context = live.runtime.context().for_window(WindowId(1));
    let (listing, reports) = (live.listing, live.reports.clone());
    *lock(&reports.2.meanwhile) = Some(Box::new(move || {
        context
            .call::<StopListing>(ListingParams { listing })
            .unwrap();
    }));
    let answer = request(&live, &["browse.refresh"]);
    assert!(answer.recv_timeout(LONG).unwrap().contains("cancelled"));
    let stopped = Some("cancelled".to_owned());
    assert_eq!(live.progress(), std::slice::from_ref(&stopped));
    fs::write(live.folder.join("b"), "").unwrap();
    live.disconnect();
    live.wait("the loss", |live| live.sources().len() == 1);
    live.connect();
    live.wait("the connection", |live| live.sources().len() == 2);
    assert_eq!(live.sources()[1], None);
    assert_eq!(
        (live.progress().last(), live.names().len()),
        (Some(&stopped), 1)
    );
    live.refresh();
    assert_eq!(
        (live.names().len(), live.progress().last()),
        (2, Some(&None))
    );
    live.end();
}

#[test]
fn stopping_keeps_the_rows_until_a_refresh() {
    let mut times = vec![];
    for i in 0..2 {
        let slow = Arc::new(Slow::default());
        let live = Live::new(&format!("stopped-{i}"), &[], Some(slow), LONG);
        times.push(stop(&live));
        live.end();
    }
    let slow = Arc::new(Slow::default());
    let live = Live::new("stopped", &[], Some(slow.clone()), LONG);
    let context = live.runtime.context().for_window(WindowId(1));
    let params = ListingParams {
        listing: live.listing,
    };
    times.push(stop(&live));
    // A runner that others use as well can be slow now and then.
    times.sort();
    assert!(times[1] < Duration::from_millis(200), "{times:?}");
    let count = live.rows().len();
    assert!((1..=1000).contains(&count) && !is_complete(&live));

    // A change of the view keeps it so, and nothing is read without being asked for.
    let view = view("1");
    context
        .call::<SetView>(gf_contracts::browse::SetViewParams {
            listing: live.listing,
            view,
        })
        .unwrap();
    let open = live.browse.get(live.listing).unwrap();
    assert!(!is_complete(&live) && open.follow(&context).is_some());
    assert_eq!(slow.readings.load(Ordering::Relaxed), 1);

    slow.released.store(true, Ordering::Relaxed);
    context.call::<RefreshListing>(params).unwrap();
    assert!(is_complete(&live));
    // Every name with a 1 in it.
    assert_eq!(live.rows().len(), 1000 + 271);
    live.end();
}

#[test]
fn a_reading_that_breaks_off_keeps_the_rows_and_is_tried_again() {
    // Also when no item was missing.
    for after in [1500, 2000] {
        let slow = Arc::new(Slow::default());
        slow.released.store(true, Ordering::Relaxed);
        slow.breaks_off.store(after, Ordering::Relaxed);
        let check = Duration::from_millis(500);
        let live = Live::new(&format!("broken-{after}"), &[], Some(slow.clone()), check);
        let error = [Some("accessDenied".into())];
        live.wait("an error", |live| live.progress().ends_with(&error));
        assert_eq!(
            (live.rows().len(), is_complete(&live)),
            (after as usize, false)
        );
        slow.breaks_off.store(0, Ordering::Relaxed);
        live.wait("the rest", is_complete);
        assert_eq!(live.received().0.len(), 2000);
        live.end();
    }
}

/// With the reports of Windows.
#[cfg(windows)]
mod windows_reports {
    use super::*;

    fn live(name: &str, files: &[&str]) -> Live {
        // Checks come too late to be mistaken for reports.
        Live::new(name, files, Some(Arc::new(System)), LONG * 10)
    }

    #[test]
    fn changes_show_within_half_a_second() {
        let live = live("reported", &["a.txt", "b.txt"]);
        let number = live.rows()[0].0;
        let path = |name: &str| live.folder.join(name);
        let mut times = vec![];
        let mut wait = |names: &[&str]| {
            let began = std::time::Instant::now();
            live.wait("a change", |live| live.names() == names);
            times.push(began.elapsed());
        };
        fs::write(path("c.txt"), "").unwrap();
        wait(&["a.txt", "b.txt", "c.txt"]);
        fs::rename(path("a.txt"), path("新.txt")).unwrap();
        wait(&["b.txt", "c.txt", "新.txt"]);
        assert_eq!(live.rows()[2].0, number);
        fs::remove_file(path("b.txt")).unwrap();
        wait(&["c.txt", "新.txt"]);
        fs::create_dir(path("folder")).unwrap();
        wait(&["folder", "c.txt", "新.txt"]);
        fs::rename(path("folder"), path("文件夹")).unwrap();
        wait(&["文件夹", "c.txt", "新.txt"]);
        // A runner that others use as well can be slow now and then.
        times.sort();
        assert!(times[2] < Duration::from_millis(500), "{times:?}");
        live.end();
    }

    #[test]
    fn ten_thousand_files_at_once_all_arrive() {
        let live = live("burst", &[]);
        std::thread::scope(|scope| {
            for writer in 0..4 {
                let folder = &live.folder;
                scope.spawn(move || {
                    for i in 0..2500 {
                        let path = folder.join(format!("{writer}-{i}.txt"));
                        fs::write(&path, "").unwrap();
                        if i % 2 == 0 {
                            fs::remove_file(path).unwrap();
                        }
                    }
                });
            }
        });
        live.wait("all files", |live| live.rows().len() == 5000);
        live.end();
    }

    #[test]
    fn an_open_folder_can_be_deleted_and_comes_back() {
        let live = live("deleted", &["a"]);
        fs::remove_dir_all(&live.folder).unwrap();
        let missing = [Some("notFound".into())];
        live.wait("an error", |live| live.progress().ends_with(&missing));
        live.wait("its name to be free", |live| {
            fs::create_dir(&live.folder).is_ok()
        });
        fs::write(live.folder.join("b"), "").unwrap();
        live.runtime
            .context()
            .for_window(WindowId(1))
            .call::<RefreshListing>(ListingParams {
                listing: live.listing,
            })
            .unwrap();
        fs::write(live.folder.join("c"), "").unwrap();
        live.wait("the new folder", |live| live.names() == ["b", "c"]);
        live.end();
    }

    #[test]
    fn an_open_folder_can_be_moved_away_and_exchanged() {
        let check = Duration::from_millis(200);
        let live = Live::new("exchanged", &["a"], Some(Arc::new(System)), check);
        let elsewhere = live.folder.with_extension("moved");
        move_folder(&live.folder, &elsewhere);
        let missing = [Some("notFound".into())];
        live.wait("an error", |live| live.progress().ends_with(&missing));
        fs::create_dir(&live.folder).unwrap();
        live.wait("the new folder", |live| live.names().is_empty());
        // Reported by the new one, not by the one that is elsewhere.
        fs::write(elsewhere.join("b"), "").unwrap();
        fs::write(live.folder.join("c"), "").unwrap();
        live.wait("a new file", |live| live.names() == ["c"]);
        fs::remove_dir_all(elsewhere).unwrap();
        live.end();
    }

    #[test]
    fn closing_lets_go_of_the_folder() {
        let live = live("released", &[]);
        fs::create_dir(live.folder.join("inner")).unwrap();
        let context = live.runtime.context().for_window(WindowId(1));
        let inner = context
            .call::<OpenListing>(gf_contracts::browse::OpenListingParams {
                path: path_text(live.folder.join("inner")),
                view: view(""),
                elevated: false,
            })
            .unwrap();
        context
            .call::<CloseListing>(ListingParams {
                listing: inner.listing,
            })
            .unwrap();
        context
            .call::<CloseListing>(ListingParams {
                listing: live.listing,
            })
            .unwrap();
        // Not possible while something inside is open.
        let moved = live.folder.with_extension("moved");
        move_folder(&live.folder, &moved);
        fs::remove_dir_all(moved).unwrap();
        live.end();
    }
}
