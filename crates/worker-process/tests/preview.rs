//! Previews from the command to the separate process and back.

mod common;

use common::{Scratch, context, document, slow};
use gf_contracts::media::{
    Block, CancelPreview, FindInPages, FindParams, GetPageText, GetPreview, GetSheetRows,
    PICTURE_HOST, PageParams, Preview, PreviewParams, PreviewRequest, SheetQuery,
};
use gf_contracts::{ErrorCode, ErrorInfo, ItemRef};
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

#[test]
fn previews_come_from_the_separate_process() {
    let context = context();
    let show = |path: &Path| context.call::<GetPreview>(params(path, 1)).unwrap();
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
        Preview::Document { contents, cover } => {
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
fn rows_pages_and_matches_are_read_on_request() {
    let context = context();
    let rows = |sheet| {
        let query = SheetQuery {
            item: item(&document("formats.xlsx")),
            sheet,
            offset: 999,
            limit: 200,
        };
        context.call::<GetSheetRows>(query)
    };
    let found = rows(1).unwrap().rows;
    assert_eq!(found.len(), 1);
    assert_eq!(found[0][1].text, "第 1000 行");
    assert_eq!(rows(2).unwrap_err().code, ErrorCode::NotFound);

    let pdf = document("outline.pdf");
    let page = |page| {
        let item = item(&pdf);
        context.call::<GetPageText>(PageParams { item, page })
    };
    assert_eq!(page(2).unwrap().lines[0].text, "第一节");
    assert_eq!(page(4).unwrap_err().code, ErrorCode::NotFound);
    let found = context.call::<FindInPages>(FindParams {
        item: item(&pdf),
        request: 1,
        text: "COLOURS".into(),
    });
    assert_eq!(found.unwrap().items.len(), 3);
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
