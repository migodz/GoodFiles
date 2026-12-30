use super::*;
use gf_contracts::browse::{ChineseCollation, GetLocations, SortKey};
use gf_runtime::{Sink, WindowTask};
use std::fs;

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
fn a_missing_folder_is_reported_with_its_path() {
    let runtime = Builder::new()
        .module(Browse::default())
        .build(Arc::new(Frames::default()));
    let path = std::env::temp_dir().join("gf-does-not-exist");
    let error = runtime
        .context()
        .call::<OpenListing>(gf_contracts::browse::OpenListingParams {
            path: path.to_string_lossy().into_owned(),
            view: view(""),
        })
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::NotFound);
    assert_eq!(error.path.as_deref(), path.to_str());
    assert!(runtime.context().call::<GetLocations>(Empty {}).is_ok());
}
