use super::*;
use gf_contracts::browse::{ChineseCollation, GetLocations, ListingParams, SortKey};
use gf_runtime::{Sink, WindowTask};
use std::fs;
use std::hash::BuildHasher;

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

    fs::remove_file(folder.join("b")).unwrap();
    fs::write(folder.join("aa"), "").unwrap();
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
    // Kind, first and count: every number from 0, also the one that is gone.
    assert_eq!([1, 4, 5].map(|at| word(entries, at)), [1, 0, 4]);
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
    // Two frames for each reading: one when the folder was opened and one for all requests.
    assert_eq!(frames.0.lock().unwrap().len(), 4);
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
    assert_eq!(read::folder(&folder, &open.closed).unwrap().len(), 0);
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
        let browse = Arc::new(Browse::default());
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
    std::thread::sleep(PAUSE * 2);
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
        while open.views.arrived.load(Ordering::Relaxed) < 3 {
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
    while began.elapsed() < PAUSE * 3 {
        test.changed(test.folder.join("c.txt"));
        std::thread::sleep(Duration::from_millis(2));
    }
    let asked = test.asked();
    let most = began.elapsed().as_millis() / PAUSE.as_millis() + 1;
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
