//! Text extraction from the command to the separate process and back.

mod common;

use common::{context, document, slow};
use gf_contracts::media::{CancelExtraction, ExtractText, ExtractTextParams, Extraction};
use gf_contracts::{ErrorCode, ErrorInfo, ItemRef};
use std::path::Path;
use std::time::{Duration, Instant};

fn params(path: &Path, extraction: u32) -> ExtractTextParams {
    ExtractTextParams {
        item: ItemRef::Path {
            path: path.to_string_lossy().into_owned(),
        },
        extraction,
    }
}

#[test]
fn documents_are_read_in_the_separate_process() {
    let context = context();
    for (name, page) in [
        ("report.docx", None),
        ("report.pdf", Some(2)),
        ("report.doc", None),
    ] {
        let found = context
            .call::<ExtractText>(params(&document(name), 1))
            .unwrap();
        assert!(!found.truncated);
        let title = found.paragraphs.iter().find(|p| p.text == "第二页的标题");
        assert_eq!(title.unwrap().page, page, "{name}");
    }
}

#[test]
fn failures_name_the_reason_and_the_file() {
    let context = context();
    let folder = document("");
    for (path, code) in [
        (document("locked.pdf"), ErrorCode::PasswordRequired),
        (document("missing.txt"), ErrorCode::NotFound),
        (folder, ErrorCode::Unsupported),
    ] {
        let error = context.call::<ExtractText>(params(&path, 1)).unwrap_err();
        assert_eq!(error.code, code);
        assert_eq!(error.path.as_deref(), path.to_str());
    }
}

#[test]
fn a_file_that_is_too_large_or_in_the_cloud_is_not_read() {
    let context = context();
    let large = Scratch::new("large.pdf", b"%PDF-1.4").unwrap();
    // Takes no room on the disk.
    let file = std::fs::OpenOptions::new().write(true).open(&large.0);
    file.unwrap().set_len((1 << 30) + 1).unwrap();
    let error = context.call::<ExtractText>(params(&large.0, 1));
    assert_eq!(error.unwrap_err().code, ErrorCode::TooLarge);

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let cloud = Scratch::new("cloud.txt", b"text").unwrap();
        // Stands for the attribute of Windows, see `only_in_cloud`.
        let mode = std::fs::Permissions::from_mode(0o1644);
        std::fs::set_permissions(&cloud.0, mode).unwrap();
        let error = context.call::<ExtractText>(params(&cloud.0, 1));
        let error = error.unwrap_err();
        assert_eq!(error.code, ErrorCode::OnlyInCloud);
        assert_eq!(error.path.as_deref(), cloud.0.to_str());
    }
}

/// Takes many seconds to read, without being large.
fn slow() -> std::io::Result<Scratch> {
    let mut contents = b"{\\rtf1 ".to_vec();
    contents.resize(200 << 20, b'{');
    Scratch::new("slow.rtf", &contents)
}

#[test]
fn an_extraction_can_be_cancelled() {
    let context = context();
    let file = slow().unwrap();
    std::thread::scope(|scope| {
        let running = scope.spawn(|| {
            let result = context.call::<ExtractText>(params(&file.0, 5));
            (result.map(|_| ()), Instant::now())
        });
        std::thread::sleep(Duration::from_millis(400));
        // A number that is in use belongs to the extraction that runs.
        let again = context.call::<ExtractText>(params(&file.0, 5));
        assert_eq!(again.unwrap_err().code, ErrorCode::InvalidRequest);
        let start = Instant::now();
        context
            .call::<CancelExtraction>(Extraction { extraction: 6 })
            .unwrap();
        context
            .call::<CancelExtraction>(Extraction { extraction: 5 })
            .unwrap();
        let (result, end) = running.join().unwrap();
        let cancelled = result.map_err(|error: ErrorInfo| error.code);
        assert_eq!(cancelled, Err(ErrorCode::Cancelled));
        assert!(end.duration_since(start) < Duration::from_millis(200));
    });
    // The number is free again.
    context
        .call::<ExtractText>(params(&document("report.odt"), 5))
        .unwrap();
}
