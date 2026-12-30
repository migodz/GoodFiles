//! Every format gives the same text. The documents are made by `tests/documents/make.py`.

use super::testing::collect;
use super::*;
use std::io::{Cursor, Write};
use std::path::PathBuf;

const LONG: &str = "文件管理器在中文文件名中搜索时，可以输入汉字、全拼或者拼音首字母，\
    也可以把它们混合在一起。这一段文字很长，在页面上会占用好几行，\
    因此提取出来的结果必须重新连接成一个完整的段落，中间不能出现多余的空格。";
const ENGLISH: &str = "The quick brown fox jumps over the lazy dog, and this sentence goes on for \
    long enough that every program has to continue it on another line of the page, where the \
    words must still be separated by spaces.";
const FIRST_PAGE: [&str; 4] = ["季度报告", LONG, ENGLISH, "参见链接文字"];
const SECOND_PAGE: [&str; 5] = ["第二页的标题", "名称", "数量", "照片 & 图片", "5 < 6"];
const HEADER: &str = "页眉文字";

fn document(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/documents")
        .join(name)
}

fn read_document(name: &str) -> Result<Vec<(String, u32)>, ErrorCode> {
    collect(|text| read(&document(name), text, Trouble::default()))
}

fn on(page: u32, paragraphs: &[&str]) -> Vec<(String, u32)> {
    paragraphs
        .iter()
        .map(|&text| (text.to_owned(), page))
        .collect()
}

/// Headers belong to no place in the order of the text.
fn without_headers(name: &str) -> Vec<(String, u32)> {
    let mut found = read_document(name).unwrap();
    let all = found.len();
    found.retain(|(text, _)| text != HEADER);
    assert!(
        all > found.len() || name.ends_with("epub") || name.ends_with("odt"),
        "{name}"
    );
    found
}

#[test]
fn reports_of_every_format_have_the_same_paragraphs() {
    let unpaged = [on(0, &FIRST_PAGE), on(0, &SECOND_PAGE)].concat();
    for name in ["report.docx", "report.doc", "report.rtf", "report.epub"] {
        assert_eq!(without_headers(name), unpaged, "{name}");
    }
    let paged = [on(1, &FIRST_PAGE), on(2, &SECOND_PAGE)].concat();
    for name in ["report.pdf", "report.odt"] {
        assert_eq!(without_headers(name), paged, "{name}");
    }
}

#[test]
fn slides_of_every_format_have_their_numbers() {
    let titles = ["封面标题", "第二张幻灯片"];
    for name in ["slides.pptx", "slides.ppt", "slides.odp"] {
        let mut found = read_document(name).unwrap();
        // The old format keeps notes in a place of their own.
        found.retain(|(text, _)| !text.starts_with("备注"));
        let expected: Vec<_> = (1..)
            .zip(titles)
            .flat_map(|(page, title)| {
                let points = [format!("要点 {page}.1"), format!("要点 {page}.2")];
                on(
                    page,
                    &[title, &points[0], &points[1], &format!("文本框 {page}")],
                )
            })
            .collect();
        assert_eq!(found, expected, "{name}");
    }
    let notes = ("备注 2".to_owned(), 2);
    assert!(read_document("slides.pptx").unwrap().contains(&notes));
}

#[test]
fn workbooks_of_every_format_give_rows_and_sheets() {
    let expected = [
        on(1, &["销售", "城市 金额 日期", "重庆 12.5 2026-12-30"]),
        on(2, &["空表"]),
        on(3, &["明细", "第三张工作表"]),
    ]
    .concat();
    for name in ["sheets.xlsx", "sheets.xls", "sheets.ods"] {
        assert_eq!(read_document(name).unwrap(), expected, "{name}");
    }
}

#[test]
fn columns_words_and_rotated_pages_of_a_pdf_are_read_as_a_person_does() {
    let expected = [
        on(
            1,
            &[
                "Left column starts here and continues below without a gap.",
                "Second left para.",
                "Right column is read after the left one.",
                "Placed word by word",
            ],
        ),
        on(2, &["Upright on a rotated page and its second line."]),
    ]
    .concat();
    assert_eq!(read_document("layout.pdf").unwrap(), expected);
}

struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str, contents: &[u8]) -> Self {
        let folder = std::env::temp_dir().join(format!("gf-media-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let path = folder.join(name);
        std::fs::write(&path, contents).unwrap();
        Self(path)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

fn read_contents(name: &str, contents: &[u8]) -> Result<Vec<(String, u32)>, ErrorCode> {
    let file = Scratch::new(name, contents);
    collect(|text| read(&file.0, text, Trouble::default()))
}

fn archive(parts: &[(&str, &str)]) -> Vec<u8> {
    let mut archive = zip::ZipWriter::new(Cursor::new(vec![]));
    for (name, contents) in parts {
        let options = zip::write::SimpleFileOptions::default();
        archive.start_file(*name, options).unwrap();
        archive.write_all(contents.as_bytes()).unwrap();
    }
    archive.finish().unwrap().into_inner()
}

/// As Word writes it, with the places where pages began.
#[test]
fn pages_noted_by_word_are_used() {
    let links = r#"<Relationships><Relationship Id="rId1" Target="word/document.xml"
        Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument"/>
        </Relationships>"#;
    let body = r#"<w:document><w:body>
        <w:p><w:r><w:t>第一页</w:t></w:r></w:p>
        <w:p><w:r><w:t xml:space="preserve">开始 </w:t></w:r><w:r><w:lastRenderedPageBreak/>
            <w:t>结束</w:t></w:r><w:del><w:r><w:delText>已删除</w:delText></w:r></w:del></w:p>
        <w:p><w:r><w:lastRenderedPageBreak/><w:t>第三页</w:t></w:r>
            <w:r><mc:AlternateContent><mc:Choice><w:txbxContent>
                <w:p><w:r><w:t>文本框</w:t></w:r></w:p></w:txbxContent></mc:Choice>
            <mc:Fallback><w:p><w:r><w:t>文本框</w:t></w:r></w:p></mc:Fallback>
            </mc:AlternateContent></w:r></w:p>
        </w:body></w:document>"#;
    let notes = "<w:footnotes><w:p><w:r><w:t>脚注</w:t></w:r></w:p></w:footnotes>";
    let contents = archive(&[
        ("_rels/.rels", links),
        ("word/document.xml", body),
        ("word/footnotes.xml", notes),
    ]);
    let expected = [
        on(1, &["第一页", "开始 结束"]),
        on(3, &["文本框", "第三页"]),
        on(0, &["脚注"]),
    ]
    .concat();
    assert_eq!(read_contents("pages.docx", &contents).unwrap(), expected);
}

#[test]
fn documents_that_cannot_be_read_say_why() {
    assert_eq!(
        read_document("locked.pdf"),
        Err(ErrorCode::PasswordRequired)
    );
    let missing = collect(|text| read(&document("missing.pdf"), text, Trouble::default()));
    assert_eq!(missing, Err(ErrorCode::NotFound));

    let mut locked = cfb::CompoundFile::create(Cursor::new(vec![])).unwrap();
    locked.create_stream("EncryptedPackage").unwrap();
    let locked = locked.into_inner().into_inner();
    let kind = "application/vnd.oasis.opendocument.text";
    let manifest = "<manifest:encryption-data/>";
    let open_locked = archive(&[("mimetype", kind), ("META-INF/manifest.xml", manifest)]);
    for (name, contents, code) in [
        (
            "locked.docx",
            locked.as_slice(),
            ErrorCode::PasswordRequired,
        ),
        ("locked.odt", &open_locked, ErrorCode::PasswordRequired),
        ("empty.docx", b"", ErrorCode::Corrupt),
        ("wrong.pdf", b"not a document", ErrorCode::Corrupt),
        ("cut.docx", b"PK\x03\x04 cut off", ErrorCode::Corrupt),
        (
            "photos.zip",
            &archive(&[("a.txt", "a")]),
            ErrorCode::Unsupported,
        ),
        ("picture.png", b"\x89PNG", ErrorCode::Unsupported),
        ("unknown", b"text", ErrorCode::Unsupported),
    ] {
        assert_eq!(read_contents(name, contents), Err(code), "{name}");
    }
}

/// Whatever is damaged, reading ends. A panic in a library ends only the separate process's
/// call, so it is allowed here; one of our own readers is not.
#[test]
fn damaged_documents_end_in_an_answer() {
    let mut random = 7_u32;
    for name in [
        "report.doc",
        "report.docx",
        "report.odt",
        "report.rtf",
        "report.epub",
        "report.pdf",
        "layout.pdf",
        "slides.pptx",
        "slides.odp",
        "sheets.xls",
        "sheets.xlsx",
    ] {
        let whole = std::fs::read(document(name)).unwrap();
        for round in 0..24 {
            let mut contents = whole.clone();
            let mut next = |below: usize| {
                random = random.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                (random >> 8) as usize % below
            };
            if round % 4 == 0 {
                contents.truncate(next(whole.len()));
            } else {
                for _ in 0..round {
                    let at = next(whole.len() - 8) + 8;
                    contents[at] = next(256) as u8;
                }
            }
            let start = std::time::Instant::now();
            let ours = name.ends_with("doc") || name.ends_with("rtf");
            let result = std::panic::catch_unwind(|| read_contents(name, &contents));
            assert!(result.is_ok() || !ours, "{name} in round {round}");
            assert!(start.elapsed().as_secs() < 20, "{name} in round {round}");
        }
    }
}
