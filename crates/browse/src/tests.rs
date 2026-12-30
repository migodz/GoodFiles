use super::*;
use gf_contracts::browse::{ChineseCollation, GetLocations, ListingParams, SortKey};
use gf_runtime::{Sink, WindowTask};
use std::fs;

mod commands;

#[derive(Default)]
pub(crate) struct Frames(Mutex<Vec<Vec<u8>>>);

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
    let folder = std::env::temp_dir().join(format!("gf-browse-{}", std::process::id()));
    fs::create_dir_all(folder.join("样片")).unwrap();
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
    let missing = std::env::temp_dir().join("gf-does-not-exist");
    let file = std::env::temp_dir().join(format!("gf-browse-file-{}", std::process::id()));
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
    fs::remove_file(file).unwrap();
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
    let folder = std::env::temp_dir().join(format!("gf-browse-{name}-{}", std::process::id()));
    fs::create_dir_all(&folder).unwrap();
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
    let folder = std::env::temp_dir().join(format!("gf-browse-one-{}", std::process::id()));
    fs::create_dir_all(&folder).unwrap();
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
    let folder = std::env::temp_dir().join(format!("gf-browse-ends-{}", std::process::id()));
    fs::create_dir_all(&folder).unwrap();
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
    // The items that remain are not read.
    assert_eq!(Folder::read(&folder, &open.closed).unwrap().len(), 0);
    fs::remove_dir_all(folder).unwrap();
}

#[test]
fn a_window_that_closes_before_its_request_runs_leaves_no_listing() {
    let folder = std::env::temp_dir().join(format!("gf-browse-late-{}", std::process::id()));
    fs::create_dir_all(&folder).unwrap();
    let browse = Arc::new(Browse::default());
    let runtime = Builder::new()
        .module(Shared(browse.clone()))
        .build(Arc::new(Frames::default()));
    let path = path_text(&folder);
    let message = format!(
        r#"{{"id":1,"method":"browse.open","params":{{"path":{path:?},"view":{{
        "sort":"name","descending":false,"foldersFirst":true,"group":null,"showHidden":false,
        "showProtected":false,"collation":"pinyin","filter":"","kinds":[],"tags":[],
        "modifiedAfterMs":null,"modifiedBeforeMs":null}}}}}}"#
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
