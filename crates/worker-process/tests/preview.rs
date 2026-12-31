//! Previews from the command to the separate process and back.

mod common;

use common::{Scratch, context, document, slow};
use gf_contracts::media::{
    ArchiveQuery, Block, CancelPreview, FindInPages, FindParams, GetArchiveEntries, GetPageText,
    GetPreview, GetProperties, GetRichText, GetSheetCells, PICTURE_HOST, PageParams, Preview,
    PreviewParams, PreviewRequest, Previewed, PropertiesParams, PropertyKey, PropertyValue,
    RichTextQuery, SheetQuery,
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
    match show(&document("styled.docx")) {
        Preview::Document {
            contents,
            cover,
            outline,
            ..
        } => {
            let outline: Vec<_> = outline.iter().map(|h| (h.level, h.block)).collect();
            assert_eq!(outline, [(0, 0), (0, 1), (1, 3)]);
            let pictures = contents.blocks.iter().filter_map(|block| match block {
                Block::Picture { visual, .. } => Some(visual),
                _ => None,
            });
            let urls: Vec<_> = pictures
                .chain(&cover)
                .map(|visual| visual.url.as_deref().unwrap())
                .collect();
            assert_eq!(urls.len(), 2);
            assert!(urls.into_iter().all(ours));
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
    let book = document("formats.xlsx");
    let version = show(&context, &book).unwrap().version;
    let cells = |sheet| {
        context.call::<GetSheetCells>(SheetQuery {
            item: item(&book),
            version: version.clone(),
            sheet,
            first_row: 999,
            first_column: 1,
            rows: 200,
            columns: 50,
            request: 1,
        })
    };
    let found = cells(1).unwrap().rows;
    assert_eq!((found.len(), found[0].len()), (1, 1));
    assert_eq!(found[0][0].text, "第 1000 行");
    assert_eq!(cells(2).unwrap_err().code, ErrorCode::NotFound);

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

    let long = "# 标题\n\n文字 [链接](https://example.com)\n\n".repeat(300);
    let long = Scratch::new("long.md", long.as_bytes()).unwrap();
    let Previewed { version, preview } = show(&context, &long.0).unwrap();
    let Preview::Text { formatted, .. } = preview else {
        panic!("{preview:?}");
    };
    assert_eq!(formatted.unwrap().next, Some(200));
    let more = || {
        context.call::<GetRichText>(RichTextQuery {
            item: item(&long.0),
            version: version.clone(),
            from: 599,
            request: 1,
        })
    };
    let changed = more;
    let more = more().unwrap();
    let [Block::Paragraph { text }] = more.blocks.as_slice() else {
        panic!("{more:?}");
    };
    assert_eq!(text[1].link.as_deref(), Some("https://example.com"));
    assert_eq!(more.next, None);
    std::fs::write(&long.0, b"# Another text").unwrap();
    let error = changed().unwrap_err();
    assert_eq!(error.code, ErrorCode::Changed);
    assert_eq!(error.path.as_deref(), long.0.to_str());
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
    let names = [
        "styled.docx",
        "missing.pdf",
        "locked.pdf",
        "",
        "outline.pdf",
    ];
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

    let many = vec!["sheets.xls"; 200];
    let found = read(vec![], &many).unwrap().items;
    assert_eq!(found.len(), 200);
    assert!(found.iter().all(|file| file.items.len() == 2));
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
    let file = slow().unwrap();
    std::thread::scope(|scope| {
        let running = scope.spawn(|| {
            let result = context.call::<GetPreview>(params(&file.0, 5));
            (result.map(|_| ()), Instant::now())
        });
        std::thread::sleep(Duration::from_millis(400));
        // Another preview does not wait for the one that takes long.
        let start = Instant::now();
        let other = params(&document("styled.docx"), 6);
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
