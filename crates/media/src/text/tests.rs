//! Every format gives the same text. The documents are made by `tests/documents/make.py`.

mod documents;

use super::testing::{collect_file, read_path};
use super::*;
use crate::source::Opened;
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
    read_path(&document(name)).map(|(found, _)| found)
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

#[test]
fn scripts_of_every_direction_are_read_from_a_pdf() {
    let expected = [
        "竖排的文字从上到下书写，各列从右到左排列，这一段有好几列。",
        "第二段含有 GoodFiles 名称。",
        "TRACKED HEADING",
        "分散对齐",
        "ภาษาไทย ที่นี่ น้ำ",
        "שלום עולם (12) סוף",
        "مرحبا بالعالم 45 ملفات",
        "Café naïve",
    ];
    assert_eq!(read_document("writing.pdf").unwrap(), on(1, &expected));
}

/// Their glyphs have the names of other characters, and the text stands beside them.
#[test]
fn joined_characters_of_a_pdf_are_read() {
    let thai = "ผู้ใช้ ความ น้ำ ที่นี่";
    let french = "résumé façade";
    let vietnamese = "tiếng Việt có dấu é";
    assert_eq!(
        read_document("joined.pdf").unwrap(),
        on(1, &[thai, thai, thai, french, vietnamese])
    );
    let last = format!("{french} {vietnamese}");
    assert_eq!(
        read_document("thai.pdf").unwrap(),
        on(1, &[thai, thai, &last])
    );
}

#[test]
fn fonts_do_not_divide_the_lines_of_a_pdf() {
    let expected = [
        on(
            1,
            &[
                "截至 12 月 30 日，GoodFiles 共整理 350 个文件，占 34%。",
                "截至12月30日，GoodFiles共整理350个文件。",
                "粗体 Bold 文字",
                "两端分散对齐",
                "序号",
                "名称",
                "说明",
                "1",
                "苹果",
                "这一格的说明文字很长，需要换行，因此这一行比较高",
            ],
        ),
        on(
            2,
            &["竖排的文字从上到下书写，各列从右到左排列。含有 GoodFiles 名称和 12 个数字。"],
        ),
    ]
    .concat();
    assert_eq!(read_document("mixed.pdf").unwrap(), expected);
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
    assert_eq!(collect_file("pages.docx", &contents).unwrap(), expected);
}

/// Changes the headers of a part. They are given at the place where the version stands, after
/// which both kinds have the same fields.
fn with_header(archive: &[u8], part: &str, change: impl Fn(&mut [u8])) -> Vec<u8> {
    let mut archive = archive.to_vec();
    for (mark, version, name) in [(b"PK\x03\x04", 4, 30), (b"PK\x01\x02", 6, 46)] {
        let at = (0..archive.len())
            .find(|at| {
                archive[*at..].starts_with(mark)
                    && archive[*at..].get(name..name + part.len()) == Some(part.as_bytes())
            })
            .unwrap();
        change(&mut archive[at + version..]);
    }
    archive
}

const FLAGS: usize = 2;
const METHOD: usize = 4;
const UNPACKED: usize = 18;

/// The library may learn to unpack more for other modules. A document gives the same answer.
#[test]
fn parts_of_documents_are_only_read_when_programs_write_them_so() {
    let locked = |header: &mut [u8]| header[FLAGS] |= 1;
    let packed = |method: u8| move |header: &mut [u8]| header[METHOD] = method;
    for (name, parts) in [
        (
            "extras.docx",
            &["_rels/.rels", "word/document.xml", "word/footnotes.xml"][..],
        ),
        ("slides.pptx", &["ppt/slides/slide1.xml"]),
        ("report.odt", &["mimetype", "content.xml", "styles.xml"]),
        ("report.epub", &["META-INF/container.xml"]),
        (
            "notes.xlsx",
            &[
                "xl/workbook.xml",
                "xl/sharedStrings.xml",
                "xl/worksheets/sheet1.xml",
                "xl/comments1.xml",
            ],
        ),
        ("notes.ods", &["content.xml"]),
    ] {
        let whole = std::fs::read(document(name)).unwrap();
        for part in parts {
            let result = collect_file(name, &with_header(&whole, part, locked));
            assert_eq!(result, Err(ErrorCode::PasswordRequired), "{name} {part}");
            // Deflate64, bzip2, LZMA, Zstandard, XZ and PPMd.
            for method in [9, 12, 14, 93, 95, 98] {
                let result = collect_file(name, &with_header(&whole, part, packed(method)));
                assert_eq!(
                    result,
                    Err(ErrorCode::Unsupported),
                    "{name} {part} {method}"
                );
            }
        }
    }

    // The list of the sheets in a binary workbook is not XML.
    let links = r#"<Relationships><Relationship Id="rId1" Target="xl/workbook.bin"
        Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument"/>
        </Relationships>"#;
    let binary = archive(&[("_rels/.rels", links), ("xl/workbook.bin", "none")]);
    let result = collect_file("a.xlsb", &with_header(&binary, "xl/workbook.bin", locked));
    assert_eq!(result, Err(ErrorCode::PasswordRequired));
    for method in [9, 12, 14, 93, 95, 98] {
        let binary = with_header(&binary, "xl/workbook.bin", packed(method));
        let result = collect_file("a.xlsb", &binary);
        assert_eq!(result, Err(ErrorCode::Unsupported), "{method}");
    }

    // AES has a method of its own, and says in another field how the part was packed.
    let mut archive = zip::ZipWriter::new(Cursor::new(vec![]));
    let mut options = zip::write::FullFileOptions::default();
    let details = [2, 0, b'A', b'E', 3, 8, 0];
    options.add_extra_field(0x7A7A, details, false).unwrap();
    archive.start_file("_rels/.rels", options).unwrap();
    archive.write_all(&[7; 64]).unwrap();
    let archive = archive.finish().unwrap().into_inner();
    let mut archive = with_header(&archive, "_rels/.rels", |header| {
        header[FLAGS] |= 1;
        header[METHOD] = 99;
    });
    while let Some(at) = archive
        .windows(4)
        .position(|field| field == [0x7A, 0x7A, 7, 0])
    {
        archive[at..at + 2].copy_from_slice(&[1, 0x99]);
    }
    let result = collect_file("a.docx", &archive);
    assert_eq!(result, Err(ErrorCode::PasswordRequired));
}

/// What a library keeps in memory is refused before it is unpacked.
#[test]
fn workbooks_that_unpack_to_very_much_are_too_large() {
    let whole = std::fs::read(document("notes.xlsx")).unwrap();
    let large = |header: &mut [u8]| {
        header[UNPACKED..UNPACKED + 4].copy_from_slice(&(300_u32 << 20).to_le_bytes());
    };
    for part in [
        "xl/sharedStrings.xml",
        "xl/styles.xml",
        "xl/theme/theme1.xml",
    ] {
        let mut contents = with_header(&whole, part, large);
        assert_eq!(collect_file("a.xlsx", &contents), Err(ErrorCode::TooLarge));
        // The library that reads the cells also takes these names.
        while let Some(at) = contents
            .windows(part.len())
            .position(|w| w == part.as_bytes())
        {
            contents[at + 2] = b'\\';
        }
        assert_eq!(collect_file("a.xlsx", &contents), Err(ErrorCode::TooLarge));
    }
    // Cells are read one by one, however many there are.
    let sheet = with_header(&whole, "xl/worksheets/sheet1.xml", |header| {
        header[UNPACKED] = header[UNPACKED].wrapping_add(1);
    });
    assert_ne!(collect_file("a.xlsx", &sheet), Err(ErrorCode::TooLarge));
}

#[test]
fn documents_that_cannot_be_read_say_why() {
    assert_eq!(
        read_document("locked.pdf"),
        Err(ErrorCode::PasswordRequired)
    );
    assert_eq!(read_document("missing.pdf"), Err(ErrorCode::NotFound));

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
        ("unknown", b"\x7FELF\x02\x01\0", ErrorCode::Unsupported),
        (
            "video.ts",
            &[0x47, 0x40, 0, 0x10].repeat(1024),
            ErrorCode::Unsupported,
        ),
        ("empty.xls", b"", ErrorCode::Corrupt),
    ] {
        assert_eq!(collect_file(name, contents), Err(code), "{name}");
    }
}

/// Texts have very many extensions, or none.
#[test]
fn unknown_files_are_read_when_they_are_text() {
    let text = "第一行 text\r\n第二行";
    let utf16: Vec<u8> = text.encode_utf16().flat_map(u16::to_le_bytes).collect();
    for name in [
        "README",
        "Dockerfile",
        "paper.tex",
        "a.srt",
        "a.jsonl",
        "a.properties",
        "a.zzz",
    ] {
        for bytes in [text.as_bytes(), &utf16] {
            let found = collect_file(name, bytes);
            assert_eq!(found, Ok(on(0, &["第一行 text", "第二行"])), "{name}");
        }
    }
    // The beginning that is looked at ends in the middle of a character.
    for encoding in [encoding_rs::SHIFT_JIS, encoding_rs::GBK, encoding_rs::BIG5] {
        for start in ["", "a"] {
            let text = format!("{start}{}", "一二三四五六七八九十".repeat(300));
            let found = collect_file("README", &encoding.encode(&text).0).unwrap();
            assert_eq!(found[0].0, text, "{}", encoding.name());
        }
    }
    assert_eq!(collect_file("empty", b""), Ok(vec![]));
    let page = b"\n<!DOCTYPE html><title>one</title><p>two</p>";
    assert_eq!(collect_file("page", page), Ok(on(0, &["one", "two"])));
    let mail = b"MIME-Version: 1.0\nSubject: one\n\ntwo";
    assert_eq!(collect_file("a.eml", mail), Ok(on(0, &["one", "two"])));
}

/// Whoever converts an old page to UTF-8 often leaves what it says about itself.
#[test]
fn a_mark_tells_more_about_the_encoding_than_the_page() {
    let page = r#"<html><meta charset="gb2312"><table><tr><td>姓名</td><td>张三</td></tr>
        </table></html>"#;
    let mhtml = format!(
        "MIME-Version: 1.0\r\nContent-Type: text/html; charset=\"gbk\"\r\n\r\n\u{FEFF}{page}"
    );
    let marked = format!("\u{FEFF}{page}");
    let wide = |bytes: fn(u16) -> [u8; 2]| marked.encode_utf16().flat_map(bytes).collect();
    let (little, big): (Vec<u8>, Vec<u8>) = (wide(u16::to_le_bytes), wide(u16::to_be_bytes));
    for (name, contents) in [
        ("a.html", marked.as_bytes()),
        ("a.html", &little),
        ("a.html", &big),
        ("a.xls", marked.as_bytes()),
        ("a.mht", mhtml.as_bytes()),
    ] {
        let found = collect_file(name, contents).unwrap();
        let found: Vec<&str> = found.iter().map(|(text, _)| &**text).collect();
        assert_eq!(found.join(" "), "姓名 张三", "{name}");
    }
}

/// The application ends a process that is silent for a while, and takes the file for damaged.
#[test]
fn long_files_with_little_text_do_not_look_like_a_process_that_hangs() {
    const COUNT: usize = 200_000;
    let mail = format!("Subject: a\n{}\n\nb", "X-A: \u{E9}\n".repeat(COUNT));
    let parts = format!(
        "MIME-Version: 1.0\nContent-Type: multipart/mixed; boundary=b\n\n{}",
        "\n".repeat(COUNT)
    );
    let xml = format!(
        "<office:document>{}</office:document>",
        "<a/>".repeat(COUNT)
    );
    let page = format!("<html>{}", "<b>".repeat(COUNT));
    let lines = "\n".repeat(COUNT);
    let calls = std::cell::Cell::new(0);
    let alive = || calls.set(calls.get() + 1);
    let check = |name, read: &dyn Fn(&mut Text) -> Result<(), Stop>| {
        calls.set(0);
        let mut text = Text::new(&alive, Trouble::default(), Duration::MAX);
        read(&mut text).unwrap();
        assert!(calls.get() >= COUNT / 5000, "{name}: {}", calls.get());
    };
    check("headers", &|text| mime::read(mail.as_bytes(), text));
    check("parts", &|text| mime::read(parts.as_bytes(), text));
    check("XML", &|text| open::read_flat(&xml, text));
    check("page", &|text| html::read(page.as_bytes(), text));
    check("lines", &|text| plain::read(lines.as_bytes(), text));
}

#[test]
fn a_mail_without_the_line_that_says_so_is_recognised_by_its_name() {
    let mail = "From: a@example.com\r\nSubject: =?utf-8?B?5a2j5bqm?=\r\n\r\nPrices: 5\r\n";
    let expected = on(0, &["季度", "a@example.com", "Prices: 5"]);
    assert_eq!(collect_file("a.eml", mail.as_bytes()), Ok(expected));
    // Notes can begin in the same way, and other files are named so by mistake.
    assert_eq!(collect_file("a.txt", mail.as_bytes()).unwrap().len(), 3);
    let notes = on(0, &["Subject: one", "two"]);
    assert_eq!(collect_file("a.eml", b"Subject: one\n\ntwo"), Ok(notes));
}

/// Every server that a mail passes adds some lines before it.
#[test]
fn a_mail_with_many_headers_is_recognised() {
    let route = "Received: from a.example.com (a.example.com [192.0.2.1])\r\n\tby b; date\r\n";
    let subject = "Subject: one\r\nMIME-Version: 1.0\r\n";
    let body = "Content-Type: text/html\r\n\r\n<p>two</p>\r\n";
    let mail = [&route.repeat(200), subject, body].concat();
    let expected = Ok(on(0, &["one", "two"]));
    assert_eq!(collect_file("a.eml", mail.as_bytes()), expected);
}

/// Business systems write them, and Word and Excel open them.
#[test]
fn old_documents_may_hold_pages_and_plain_text() {
    let page = "<html><table><tr><th>城市</th><th>金额</th></tr>\
        <tr><td>重庆</td><td>12.5</td></tr></table><p>end</p></html>";
    let gbk = encoding_rs::GBK.encode(page).0;
    for contents in [page.as_bytes(), &gbk] {
        let found = collect_file("export.xls", contents);
        assert_eq!(found, Ok(on(0, &["城市 金额", "重庆 12.5", "end"])));
    }
    let found = collect_file("export.doc", page.as_bytes());
    assert_eq!(found.unwrap().first(), Some(&("城市".to_owned(), 0)));
    let tabs = "城市\t金额\r\n重庆\t12.5";
    let found = collect_file("export.xls", tabs.as_bytes());
    assert_eq!(found, Ok(on(0, &["城市 金额", "重庆 12.5"])));
    let saved = "MIME-Version: 1.0\nContent-Type: text/html\n\n<p>重庆</p>";
    let found = collect_file("export.doc", saved.as_bytes());
    assert_eq!(found, Ok(on(0, &["重庆"])));
}

/// The rest of the file cannot be reached. What a library then says about its contents does
/// not count.
#[test]
fn a_connection_that_breaks_is_not_taken_for_damage() {
    for name in ["report.docx", "report.pdf", "sheets.xlsx", "report.rtf"] {
        let contents = std::fs::read(document(name)).unwrap();
        let length = contents.len() as u64 + (1 << 20);
        let open = move || {
            Ok(Opened {
                length,
                modified: None,
                read: Box::new(move |block, start, _| {
                    if start > 0 {
                        return Err(std::io::ErrorKind::NetworkUnreachable.into());
                    }
                    block.extend_from_slice(&contents);
                    Ok(())
                }),
            })
        };
        let trouble = Trouble::default();
        let patience = std::time::Duration::from_secs(30);
        let file = Source::start(open, patience, &|| {}, trouble.clone()).unwrap();
        let failed = extract_from(file, Path::new(name), &trouble, &|| {});
        assert_eq!(failed.err().unwrap().code, ErrorCode::Offline, "{name}");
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
        "extras.doc",
        "extras.rtf",
        "extras.fodt",
        "slides.pptx",
        "slides.odp",
        "slides.ppt",
        "sheets.xls",
        "sheets.xlsx",
        "sheets.ods",
        "notes.xls",
        "notes.fods",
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
            let ours = ["doc", "rtf", "xls", "ppt", "odt", "fodt", "ods", "fods"];
            let ours = ours.iter().any(|kind| name.ends_with(kind));
            let result = std::panic::catch_unwind(|| collect_file(name, &contents));
            assert!(result.is_ok() || !ours, "{name} in round {round}");
            assert!(start.elapsed().as_secs() < 20, "{name} in round {round}");
        }
    }
}
