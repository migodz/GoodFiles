//! Previews from the command to the separate process and back.

mod common;

use common::{Scratch, context, document};
use gf_contracts::media::{
    ArchiveQuery, CancelPreview, FindInPages, FindParams, GetArchiveEntries, GetPageText,
    GetPreview, GetProperties, PICTURE_HOST, PageParams, Preview, PreviewParams, PreviewRequest,
    Previewed, PropertiesParams, PropertyKey, PropertyValue,
};
use gf_contracts::{ErrorCode, ErrorInfo, ItemRef};
use gf_runtime::Context;
use std::path::Path;
use std::time::{Duration, Instant};

fn item(path: &Path) -> ItemRef {
    ItemRef::Path {
        path: path.to_string_lossy().into_owned(),
    }
}

fn params(path: &Path, request: u32) -> PreviewParams {
    PreviewParams {
        item: item(path),
        request,
    }
}

fn show(context: &Context, path: &Path) -> Result<Previewed, ErrorInfo> {
    context.call::<GetPreview>(params(path, 1))
}

#[test]
fn previews_come_from_the_separate_process() {
    let context = context();
    let show = |path: &Path| show(&context, path).unwrap().preview;
    let ours = |url: &str| url.starts_with(&format!("https://{PICTURE_HOST}/"));

    let text = Scratch::new("a.rs", "// 注释\r\nfn a() {}\r\n".as_bytes()).unwrap();
    match show(&text.0) {
        Preview::Text { text, language, .. } => {
            assert_eq!(text, "// 注释\nfn a() {}\n");
            assert_eq!(language.as_deref(), Some("rust"));
        }
        other => panic!("{other:?}"),
    }
    match show(&document("outline.pdf")) {
        Preview::Pages { url, sizes, .. } => {
            assert!(ours(&url));
            assert_eq!(sizes.len(), 3);
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn the_contents_are_read_part_by_part() {
    let context = context();
    let pdf = document("outline.pdf");
    let version = show(&context, &pdf).unwrap().version;
    let page = |page| {
        let item = item(&pdf);
        let request = 1;
        context.call::<GetPageText>(PageParams {
            item,
            version: version.clone(),
            page,
            request,
        })
    };
    assert_eq!(page(2).unwrap().lines[0].text, "第一节");
    assert_eq!(page(4).unwrap_err().code, ErrorCode::NotFound);
    let found = context.call::<FindInPages>(FindParams {
        item: item(&pdf),
        version: version.clone(),
        request: 1,
        text: "COLOURS".into(),
        offset: 1,
    });
    let found = found.unwrap();
    assert_eq!((found.items.len(), found.total), (2, 3));
}

#[test]
fn an_archive_is_read_folder_by_folder() {
    let context = context();
    let mut contents = Vec::from(b"PK\x03\x04");
    contents.extend([0; 26]);
    let name = b"a/b.txt";
    contents[26] = name.len() as u8;
    contents.extend(name);
    let start = contents.len() as u32;
    contents.extend(b"PK\x01\x02");
    contents.extend([0; 42]);
    contents[start as usize + 28] = name.len() as u8;
    contents.extend(name);
    let length = contents.len() as u32 - start;
    contents.extend(b"PK\x05\x06\0\0\0\0\x01\0\x01\0");
    contents.extend([length.to_le_bytes(), start.to_le_bytes()].concat());
    contents.extend([0, 0]);
    let file = Scratch::new("a.zip", &contents).unwrap();
    let Previewed { version, preview } = show(&context, &file.0).unwrap();
    let [Preview::Archive { files, folders, .. }] = [preview] else {
        panic!("no archive");
    };
    assert_eq!((files, folders), (1, 1));
    let open = |folder: &str| {
        let query = ArchiveQuery {
            item: item(&file.0),
            version: version.clone(),
            folder: folder.into(),
            offset: 0,
            limit: 200,
            password: None,
            request: 1,
        };
        let entries = context.call::<GetArchiveEntries>(query)?.entries;
        Ok::<_, ErrorInfo>(entries[0].path.clone())
    };
    assert_eq!(open("").unwrap(), "a");
    assert_eq!(open("a").unwrap(), "a/b.txt");
    assert_eq!(open("c").unwrap_err().code, ErrorCode::NotFound);
}

#[test]
fn properties_of_many_files_come_together() {
    let context = context();
    let read = |keys: Vec<PropertyKey>, names: &[&str]| {
        let items = names.iter().map(|name| item(&document(name))).collect();
        let params = PropertiesParams {
            items,
            keys,
            request: 1,
        };
        context.call::<GetProperties>(params)
    };
    let names = ["report.pdf", "missing.pdf", "locked.pdf", "", "outline.pdf"];
    let found = read(vec![PropertyKey::Pages], &names).unwrap().items;
    let codes: Vec<_> = found
        .iter()
        .map(|file| file.error.as_ref().map(|error| error.code))
        .collect();
    let (missing, locked) = (ErrorCode::NotFound, ErrorCode::PasswordRequired);
    assert_eq!(codes, [None, Some(missing), Some(locked), None, None]);
    let path = found[1].error.as_ref().unwrap().path.as_deref();
    assert_eq!(path, document("missing.pdf").to_str());
    assert!(found[3].items.is_empty());
    let [pages] = found[4].items.as_slice() else {
        panic!("{found:?}");
    };
    assert!(matches!(pages.value, PropertyValue::Number(3.0)));

    let many = vec!["outline.pdf"; 200];
    let found = read(vec![], &many).unwrap().items;
    assert_eq!(found.len(), 200);
    assert!(found.iter().all(|file| file.items.len() == 3));
    let error = read(vec![], &["a"; 201]).unwrap_err();
    assert_eq!(error.code, ErrorCode::InvalidRequest);
}

#[test]
fn failures_name_the_reason_and_the_file() {
    let context = context();
    let damaged = Scratch::new("damaged.docx", b"PK\x03\x04 cut off").unwrap();
    for (path, code) in [
        (document("locked.pdf"), ErrorCode::PasswordRequired),
        (document("missing.txt"), ErrorCode::NotFound),
        (damaged.0.clone(), ErrorCode::Corrupt),
    ] {
        let error = context.call::<GetPreview>(params(&path, 1)).unwrap_err();
        assert_eq!(error.code, code);
        assert_eq!(error.path.as_deref(), path.to_str());
    }
}

#[test]
fn a_preview_can_be_cancelled() {
    let context = context();
    // Without a list of its objects, which are then searched for.
    let mut contents = b"%PDF-1.7\n".to_vec();
    contents.extend(b"1 0 obj <<\n".repeat(6 << 20));
    let file = Scratch::new("slow.pdf", &contents).unwrap();
    std::thread::scope(|scope| {
        let running = scope.spawn(|| {
            let result = context.call::<GetPreview>(params(&file.0, 5));
            (result.map(|_| ()), Instant::now())
        });
        std::thread::sleep(Duration::from_millis(400));
        // Another preview does not wait for the one that takes long.
        let start = Instant::now();
        let other = params(&document("outline.pdf"), 6);
        context.call::<GetPreview>(other).unwrap();
        assert!(start.elapsed() < Duration::from_secs(2));
        let start = Instant::now();
        context
            .call::<CancelPreview>(PreviewRequest { request: 5 })
            .unwrap();
        let (result, end) = running.join().unwrap();
        let cancelled = result.map_err(|error: ErrorInfo| error.code);
        assert_eq!(cancelled, Err(ErrorCode::Cancelled));
        assert!(end.duration_since(start) < Duration::from_millis(200));
    });
}
