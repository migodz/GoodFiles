//! The documents are made by `tests/documents/make.py`.

use super::rich::testing::outline;
use super::*;
use gf_contracts::media::{ArchiveEntry, PropertyValue, RichText, Sheet};
use std::io::Write;
use std::sync::atomic::{AtomicU32, Ordering};

fn document(name: &str) -> PathBuf {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR"));
    folder.join("tests/documents").join(name)
}

fn read(path: &Path) -> Result<(Preview, String), ErrorCode> {
    let result = Library::default().preview(path, &|| {});
    result.map_err(|error| error.code)
}

fn structure(name: &str) -> (RichText, Option<VisualInfo>) {
    match read(&document(name)) {
        Ok((Preview::Document { contents, cover }, _)) => (contents, cover),
        other => panic!("{name}: {other:?}"),
    }
}

/// A file with a name of its own, which is part of what is tested.
struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str, contents: &[u8]) -> Self {
        static NUMBER: AtomicU32 = AtomicU32::new(0);
        let number = NUMBER.fetch_add(1, Ordering::Relaxed);
        let folder = format!("gf-preview-{}-{number}", std::process::id());
        let folder = std::env::temp_dir().join(folder);
        std::fs::create_dir(&folder).unwrap();
        std::fs::write(folder.join(name), contents).unwrap();
        Self(folder.join(name))
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = self.0.parent().map(std::fs::remove_dir_all);
    }
}

fn read_contents(name: &str, contents: &[u8]) -> Result<(Preview, String), ErrorCode> {
    read(&Scratch::new(name, contents).0)
}

#[test]
fn reports_keep_their_structure() {
    let expected = |picture: &str| {
        format!(
            "# 产品说明\n# 第一章\n普通，**粗体**，_斜体_，+下划线+，~删除线~。\n## 步骤\n\
             1. 打开文件夹\n2. 选择文件\n- 图片\n- 照片\n\
             网站：[帮助](https://example.com/help)本机文件\n\
             picture {picture} 160x107 两种颜色的图\ntable 名称 | 大小 / 照片 | 3 MB\n"
        )
    };
    let picture = "Pictures/100000000000007800000050C6EAE728.png";
    for (name, picture) in [
        ("styled.docx", "word/media/image1.png"),
        ("styled.odt", picture),
    ] {
        let (contents, cover) = structure(name);
        assert_eq!(outline(&contents), expected(picture), "{name}");
        assert!(!contents.truncated);
        assert!(cover.is_some(), "{name}");
    }
    // LibreOffice writes books without headings.
    let book = outline(&structure("styled.epub").0);
    assert!(book.starts_with("产品说明\n第一章\n"), "{book}");
    assert!(
        book.contains("picture OEBPS/images/image0001.png 120x80"),
        "{book}"
    );
}

#[test]
fn slides_keep_their_structure() {
    let picture = "Pictures/100000000000007800000050C6EAE728.png";
    for (name, picture, header) in [
        ("styled.pptx", "ppt/media/image1.png", "!"),
        ("styled.odp", picture, ""),
    ] {
        let expected = format!(
            "page 1\n# 计划\n- 第一项\n  - 细节\npage 2\n\
             picture {picture} 160x107 两种颜色的图\ntable{header} 季度 | 数量 / 一 | 25\n"
        );
        assert_eq!(outline(&structure(name).0), expected, "{name}");
    }
}

#[test]
fn old_documents_are_shown_as_paragraphs() {
    for name in ["report.doc", "report.rtf"] {
        let shown = outline(&structure(name).0);
        assert!(
            shown.contains("\n参见链接文字\n第二页的标题\n名称\n"),
            "{shown}"
        );
    }
    let slides = outline(&structure("slides.ppt").0);
    assert!(
        slides.starts_with("page 1\n封面标题\n要点 1.1\n"),
        "{slides}"
    );
}

#[test]
fn pictures_within_documents_are_read_by_their_part() {
    for name in ["styled.docx", "styled.odp"] {
        let (contents, _) = structure(name);
        let part = outline(&contents);
        let part = part.lines().find_map(|line| line.strip_prefix("picture "));
        let part = part.unwrap().split(' ').next().unwrap().to_owned();
        let read = |part: Option<&str>| {
            with_file(&document(name), &|| {}, |file| {
                let mut archive = open_archive(file)?;
                let cover = parts::cover(&mut archive)?.unwrap();
                parts::read(&mut archive, part.unwrap_or(&cover))
            })
        };
        assert!(read(Some(&part)).unwrap().starts_with(b"\x89PNG"));
        let cover = read(None).unwrap();
        assert!(cover.starts_with(b"\x89PNG") || cover.starts_with(b"\xFF\xD8"));
        assert_eq!(read(Some("nothing")).unwrap_err().code, ErrorCode::NotFound);
    }
}

fn sheets(name: &str) -> Vec<Sheet> {
    match read(&document(name)) {
        Ok((Preview::Sheets { sheets }, _)) => sheets,
        other => panic!("{name}: {other:?}"),
    }
}

#[test]
fn cells_look_as_in_the_program() {
    let expected = [
        ("1,234,567.89", Some(1_234_567.891)),
        ("25.6%", Some(0.256)),
        ("2026-03-05", None),
        ("14:07:09", None),
        ("2026年3月5日", None),
        ("(¥1,234.50)", Some(-1234.5)),
        ("0.3", Some(0.1 + 0.2)),
        ("1.23E+04", Some(12_345.0)),
        ("TRUE", None),
        ("00123", None),
        ("36:00", None),
    ];
    for name in ["formats.xlsx", "formats.xls", "formats.ods"] {
        let sheets = sheets(name);
        let first = &sheets[0];
        assert_eq!(first.name, "格式");
        assert_eq!((first.total_rows, first.total_columns), (11, 2), "{name}");
        for (row, (text, number)) in first.rows.iter().zip(expected) {
            assert_eq!(row[0].text, "");
            assert_eq!(row[1].text, text, "{name}");
            assert_eq!(row[1].number.is_some(), number.is_some(), "{name}: {text}");
            let difference = row[1].number.unwrap_or(0.0) - number.unwrap_or(0.0);
            assert!(difference.abs() < 1e-9, "{name}: {text}");
        }
        let many = &sheets[1];
        assert_eq!((many.total_rows, many.rows.len()), (1000, 200), "{name}");
    }
    let names: Vec<_> = sheets("sheets.ods").into_iter().map(|s| s.name).collect();
    assert_eq!(names, ["销售", "空表", "明细"]);
}

#[test]
fn further_rows_come_from_the_workbook_in_memory() {
    let library = Library::default();
    for name in ["formats.xlsx", "formats.xls", "formats.ods"] {
        let path = document(name);
        library.preview(&path, &|| {}).unwrap();
        let book = library.book(&path, &|| {}).unwrap().unwrap();
        let again = library.book(&path, &|| {}).unwrap().unwrap();
        assert!(Rc::ptr_eq(&book, &again), "{name}");
        let rows = book.rows(1, 998, 100).unwrap();
        let texts: Vec<_> = rows.iter().map(|row| row[1].text.as_str()).collect();
        assert_eq!(texts, ["第 999 行", "第 1000 行"], "{name}");
        assert!(book.rows(1, 5000, 10).unwrap().is_empty());
        assert!(book.rows(2, 0, 10).is_none());
    }
    // The file may be saved again meanwhile.
    let file = Scratch::new("values.csv", b"a,b\n1,2\n");
    let rows = |library: &Library| {
        let book = library.book(&file.0, &|| {}).unwrap().unwrap();
        book.rows(0, 1, 1).unwrap()[0][0].text.clone()
    };
    assert_eq!(rows(&library), "1");
    std::fs::write(&file.0, b"a,b\n777,2\n").unwrap();
    assert_eq!(rows(&library), "777");
}

#[test]
fn separated_values_are_a_sheet() {
    let text = "城市;金额\r\n重庆;\"1,5\"\r\n成都;\"多;行\r\n文字\"\r\n";
    let (gb18030, ..) = encoding_rs::GB18030.encode(text);
    let Ok((Preview::Sheets { sheets }, _)) = read_contents("销售.csv", &gb18030) else {
        panic!("no sheet");
    };
    let [sheet] = sheets.as_slice() else {
        panic!("{sheets:?}");
    };
    assert_eq!((sheet.total_rows, sheet.total_columns), (3, 2));
    assert_eq!(sheet.name, "销售");
    assert_eq!(sheet.rows[2][1].text, "多;行\n文字");
}

fn pdf(name: &str) -> pdf::Document {
    let fonts = Arc::new(system_fonts::Fonts::new(None));
    let read = |file| pdf::Document::read(file, fonts);
    with_file(&document(name), &|| {}, read).unwrap()
}

fn near(found: [f32; 4], expected: [f32; 4]) -> bool {
    let pairs = found.iter().zip(expected);
    pairs.into_iter().all(|(a, b)| (a - b).abs() < 0.005)
}

#[test]
fn a_pdf_shows_its_pages_and_outline() {
    let Preview::Pages { sizes, outline, .. } = pdf("outline.pdf").show() else {
        panic!("no pages");
    };
    assert_eq!(sizes, [(595.0, 842.0), (595.0, 842.0), (842.0, 595.0)]);
    let outline: Vec<_> = outline
        .iter()
        .map(|item| (item.title.as_str(), item.page, item.level))
        .collect();
    assert_eq!(
        outline,
        [("第一章", 1, 0), ("第一节", 2, 1), ("第二章", 3, 0)]
    );
}

#[test]
fn a_page_is_drawn_upright_at_the_size_that_is_asked_for() {
    let document = pdf("outline.pdf");
    let color = |drawn: &pdf::Drawn, x: f32, y: f32| {
        let (x, y) = (x * drawn.width as f32, y * drawn.height as f32);
        let at = (y as usize * drawn.width as usize + x as usize) * 4;
        <[u8; 4]>::try_from(&drawn.pixels[at..at + 4]).unwrap()
    };
    const BLUE: [u8; 4] = [47, 111, 222, 255];
    const YELLOW: [u8; 4] = [242, 182, 50, 255];
    const WHITE: [u8; 4] = [255; 4];
    // The four quarters of the picture on the page, of which only one is yellow.
    let quarter = |drawn: &pdf::Drawn, x, y| {
        let found = color(drawn, x, y);
        [BLUE, YELLOW, WHITE]
            .into_iter()
            .position(|known| (0..4).all(|i| found[i].abs_diff(known[i]) < 4))
    };
    let page = document.draw(1, 400).ok().unwrap();
    assert_eq!((page.width, page.height), (400, 566));
    assert_eq!(page.pixels.len(), 400 * 566 * 4);
    assert_eq!(quarter(&page, 0.53, 0.26), Some(1));
    assert_eq!(quarter(&page, 0.68, 0.26), Some(0));
    assert_eq!(quarter(&page, 0.53, 0.32), Some(0));
    assert_eq!(quarter(&page, 0.99, 0.99), Some(2));
    // The third page is turned clockwise by its own setting.
    let page = document.draw(3, 842).ok().unwrap();
    assert_eq!((page.width, page.height), (842, 595));
    assert_eq!(quarter(&page, 0.74, 0.53), Some(1));
    assert_eq!(quarter(&page, 0.74, 0.68), Some(0));
    assert_eq!(quarter(&page, 0.68, 0.53), Some(0));
    // Nobody can ask for more memory than there is.
    let page = document.draw(1, u32::MAX).ok().unwrap();
    assert!(page.pixels.len() <= 200 << 20);
    assert_eq!(document.draw(1, 0).ok().unwrap().width, 1);
    assert!(document.draw(0, 100).is_err() && document.draw(4, 100).is_err());
}

#[test]
fn text_of_a_page_has_its_places() {
    let document = pdf("outline.pdf");
    let lines = document.text(1).ok().unwrap().lines;
    let texts: Vec<_> = lines.iter().map(|line| line.text.as_str()).collect();
    let second = "tinues here. Colours and lines follow.";
    let first = "Page 1 of the example, with a word that con-";
    assert_eq!(texts, ["第一章", first, second]);
    // The baseline is at 740 of 842 points, the letters have 24 points.
    let area = lines[0].area;
    let area = [area.x, area.y, area.width, area.height];
    assert!(near(area, [0.121, 0.097, 0.121, 0.033]), "{area:?}");
    assert_eq!(lines[0].angle, 0.0);
    let turned = document.text(3).ok().unwrap().lines;
    assert_eq!(turned[1].angle, 90.0);
    assert!(document.text(4).is_err());
}

#[test]
fn matches_are_found_across_lines_and_in_every_notation() {
    let document = pdf("outline.pdf");
    let find = |text: &str| document.find(text, &|| {}).items;
    // Divided at the end of the line, in capital letters and in wide ones.
    for text in [
        "continues here",
        "CONTINUES  Here",
        "ｃｏｎｔｉｎｕｅｓ here",
    ] {
        let found = find(text);
        let pages: Vec<_> = found.iter().map(|found| found.page).collect();
        assert_eq!(pages, [1, 2, 3], "{text}");
        assert!(found.iter().all(|found| found.areas.len() == 2));
        // Upright areas also on the page that is turned.
        let area = found[2].areas[1];
        let area = [area.x, area.y, area.width, area.height];
        assert!(near(area, [0.805, 0.121, 0.019, 0.116]), "{area:?}");
    }
    assert_eq!(find("第一章").len(), 1);
    assert!(find("").is_empty() && find(" ").is_empty());
    let report = pdf("report.pdf");
    let matches = report.find("必须重新连接成一个", &|| {});
    assert_eq!(matches.items[0].areas.len(), 2);
    assert!(!matches.truncated);
}

#[test]
fn documents_say_what_they_are() {
    let all = |name: &str| {
        let found = properties(&document(name), &|| {}).unwrap();
        let text = |property: Property| match property.value {
            PropertyValue::Text(text) => format!("{:?} {text}", property.key),
            PropertyValue::Number(number) => format!("{:?} {number}", property.key),
            other => panic!("{other:?}"),
        };
        found.into_iter().map(text).collect::<Vec<_>>().join(", ")
    };
    for (name, expected) in [
        ("styled.docx", "Title 产品说明, Author GoodFiles, Pages 1"),
        (
            "styled.odt",
            "Title 产品说明, Author GoodFiles, Pages 1, Words 60",
        ),
        ("styled.epub", "Title 产品说明, Author GoodFiles"),
        ("styled.odp", "Author GoodFiles, Slides 2"),
        ("sheets.xlsx", "Author GoodFiles, Sheets 3"),
        ("report.doc", "Author GoodFiles"),
        ("outline.pdf", "Title 目录示例, Author GoodFiles, Pages 3"),
    ] {
        assert_eq!(all(name), expected, "{name}");
    }
}

#[test]
fn text_is_shown_with_its_encoding_and_lines() {
    let (gb18030, ..) = encoding_rs::GB18030.encode("第一行文字\r\n第二行文字\r\n");
    let utf_16 = |text: &str| {
        let units = std::iter::once(0xFEFF).chain(text.encode_utf16());
        units.flat_map(u16::to_le_bytes).collect::<Vec<_>>()
    };
    for (name, contents, language, encoding, text) in [
        (
            "说明.txt",
            gb18030.to_vec(),
            None,
            "GBK",
            "第一行文字\n第二行文字\n",
        ),
        (
            "main.rs",
            b"fn a() {}\n\n".to_vec(),
            Some("rust"),
            "UTF-8",
            "fn a() {}\n\n",
        ),
        (
            "Dockerfile",
            b"FROM a\rRUN b".to_vec(),
            Some("docker"),
            "UTF-8",
            "FROM a\nRUN b",
        ),
        (
            "a.log",
            utf_16("甲\r\n乙"),
            Some("log"),
            "UTF-16LE",
            "甲\n乙",
        ),
        ("LICENSE", b"Any\ntext".to_vec(), None, "UTF-8", "Any\ntext"),
    ] {
        let (preview, shown) = read_contents(name, &contents).unwrap();
        assert_eq!(shown, text, "{name}");
        let Preview::Text {
            language: l,
            encoding: e,
            lines,
            truncated,
            ..
        } = preview
        else {
            panic!("{name}: {preview:?}");
        };
        assert_eq!(
            (l.as_deref(), e.to_ascii_lowercase()),
            (language, encoding.to_lowercase())
        );
        assert_eq!((lines, truncated), (Some(2), false), "{name}");
    }
    let (preview, _) = read_contents("read.me.md", "# 标题\n\n文字".as_bytes()).unwrap();
    let Preview::Text {
        formatted: Some(formatted),
        ..
    } = preview
    else {
        panic!("{preview:?}");
    };
    assert_eq!(outline(&formatted), "# 标题\n文字\n");
}

#[test]
fn only_the_beginning_of_a_long_text_is_shown() {
    // The limit lies within a character.
    let contents = "a中文\n".repeat(600_000);
    let (preview, text) = read_contents("long.txt", contents.as_bytes()).unwrap();
    let Preview::Text {
        lines, truncated, ..
    } = preview
    else {
        panic!("{preview:?}");
    };
    assert!(truncated);
    assert!(lines.is_none_or(|lines| lines == 600_000));
    assert!(contents.starts_with(&text) && text.len() > (2 << 20) - 4);
}

#[test]
fn files_that_only_look_like_text_are_not_shown() {
    let binary: Vec<u8> = (0..5000_u32).map(|i| ((i * i) >> 3) as u8).collect();
    for name in [
        "data.txt",
        "data.md",
        "data.csv",
        "data",
        "data.unknown",
        "data.7z",
    ] {
        let (preview, _) = read_contents(name, &binary).unwrap();
        assert!(matches!(preview, Preview::None), "{name}: {preview:?}");
    }
}

/// An archive as programs write it that do not say how they encode names.
fn archive_of(entries: &[(&[u8], u16, u32)]) -> Vec<u8> {
    let mut contents = Vec::new();
    let mut directory = Vec::new();
    for (name, flags, size) in entries {
        let at = contents.len() as u32;
        let mut common = Vec::new();
        common.extend(20_u16.to_le_bytes());
        common.extend(flags.to_le_bytes());
        common.extend(0_u16.to_le_bytes());
        // 13:30:20 on 5 March 2026.
        common.extend((13_u16 << 11 | 30 << 5 | 10).to_le_bytes());
        common.extend((46_u16 << 9 | 3 << 5 | 5).to_le_bytes());
        common.extend(0_u32.to_le_bytes());
        common.extend(size.to_le_bytes());
        common.extend(size.to_le_bytes());
        common.extend((name.len() as u16).to_le_bytes());
        common.extend(0_u16.to_le_bytes());
        contents.extend(b"PK\x03\x04");
        contents.extend(&common);
        contents.extend(*name);
        contents.resize(contents.len() + *size as usize, b'x');
        directory.extend(b"PK\x01\x02\x14\0");
        directory.extend(&common);
        directory.extend([0; 10]);
        directory.extend(at.to_le_bytes());
        directory.extend(*name);
    }
    let (at, count) = (contents.len() as u32, entries.len() as u16);
    let length = directory.len() as u32;
    contents.extend(directory);
    contents.extend(b"PK\x05\x06\0\0\0\0");
    contents.extend([count.to_le_bytes(), count.to_le_bytes()].concat());
    contents.extend([length.to_le_bytes(), at.to_le_bytes()].concat());
    contents.extend([0, 0]);
    contents
}

fn entries(contents: &[u8]) -> (Vec<ArchiveEntry>, bool) {
    match read_contents("files.zip", contents) {
        Ok((
            Preview::Archive {
                entries,
                encrypted,
                total_items,
                total_bytes,
                truncated: false,
            },
            _,
        )) => {
            assert_eq!(total_items as usize, entries.len());
            assert_eq!(
                total_bytes,
                entries.iter().map(|entry| entry.size).sum::<f64>()
            );
            (entries, encrypted)
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn names_in_archives_are_readable_in_every_encoding() {
    let names = [
        "照片/",
        "照片/重庆的夜景.jpg",
        "文档/季度报告（最终版）.docx",
    ];
    let japanese = ["写真/", "写真/ひまわり.jpg", "資料/報告書のコピー.docx"];
    for (names, encoding) in [
        (names, encoding_rs::GBK),
        (japanese, encoding_rs::SHIFT_JIS),
    ] {
        let raw = names.map(|name| encoding.encode(name).0.into_owned());
        let list: Vec<_> = raw.iter().map(|name| (name.as_slice(), 0, 0)).collect();
        let (entries, encrypted) = entries(&archive_of(&list));
        let found: Vec<_> = entries.iter().map(|entry| entry.path.as_str()).collect();
        assert_eq!(found, names.map(|name| name.trim_end_matches('/')));
        let folders: Vec<_> = entries.iter().map(|entry| entry.folder).collect();
        assert_eq!(folders, [true, false, false]);
        assert!(!encrypted);
    }
    // One name says what it is, the other only that it is encrypted.
    let list = [("说明.txt".as_bytes(), 1 << 11, 5), (b"b\\a.txt", 1, 20)];
    let (entries, encrypted) = entries(&archive_of(&list));
    assert!(encrypted);
    assert_eq!(
        (entries[0].path.as_str(), entries[0].size),
        ("说明.txt", 5.0)
    );
    assert_eq!(entries[1].path, "b/a.txt");
    #[cfg(not(windows))]
    assert_eq!(entries[1].modified_ms, Some(1_772_717_420_000));
    // An empty archive is one as well.
    assert!(self::entries(&archive_of(&[])).0.is_empty());
}

#[test]
fn a_long_archive_is_counted_to_its_end() {
    let names: Vec<_> = (0..12_000).map(|i| format!("{i}.txt")).collect();
    let list: Vec<_> = names.iter().map(|name| (name.as_bytes(), 0, 1)).collect();
    match read_contents("many.zip", &archive_of(&list)) {
        Ok((
            Preview::Archive {
                entries,
                truncated,
                total_items,
                total_bytes,
                ..
            },
            _,
        )) => {
            assert_eq!((entries.len(), truncated), (10_000, true));
            assert_eq!((total_items, total_bytes), (12_000, 12_000.0));
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_folder_says_what_lies_in_it() {
    let file = Scratch::new("a.txt", b"");
    let folder = file.0.parent().unwrap();
    std::fs::create_dir(folder.join("b")).unwrap();
    let (preview, _) = read(folder).unwrap();
    assert!(matches!(
        preview,
        Preview::Folder {
            folders: 1,
            files: 1
        }
    ));
}

#[test]
fn files_that_cannot_be_shown_say_why() {
    let locked = |parts: &[&str]| {
        let mut file = cfb::CompoundFile::create(std::io::Cursor::new(Vec::new())).unwrap();
        for part in parts {
            let mut stream = file.create_stream(part).unwrap();
            stream.write_all(b"secret").unwrap();
        }
        file.into_inner().into_inner()
    };
    let locked = locked(&["EncryptedPackage", "EncryptionInfo"]);
    for name in ["a.xlsx", "a.docx", "a.pptx"] {
        let error = read_contents(name, &locked).unwrap_err();
        assert_eq!(error, ErrorCode::PasswordRequired, "{name}");
    }
    let error = read(&document("locked.pdf")).unwrap_err();
    assert_eq!(error, ErrorCode::PasswordRequired);
    let error = read(&document("missing.pdf")).unwrap_err();
    assert_eq!(error, ErrorCode::NotFound);
    for name in ["a.pdf", "a.docx", "a.xlsx", "a.zip", "a.ttf"] {
        let error = read_contents(name, b"").unwrap_err();
        assert_eq!(error, ErrorCode::Corrupt, "{name}");
    }
}

#[test]
fn the_contents_decide_and_not_the_name() {
    let report = std::fs::read(document("styled.docx")).unwrap();
    for name in ["a.zip", "a.docx", "a.dat", "a.txt"] {
        let (preview, _) = read_contents(name, &report).unwrap();
        assert!(matches!(preview, Preview::Document { .. }), "{name}");
    }
    let workbook = std::fs::read(document("sheets.xls")).unwrap();
    let (preview, _) = read_contents("a.xlsx", &workbook).unwrap();
    assert!(matches!(preview, Preview::Sheets { .. }));
}

/// The separate process may end because of a damaged file, but it must not hang.
#[test]
fn damaged_files_end_in_an_answer() {
    let mut random = 11_u32;
    for name in [
        "styled.docx",
        "styled.odt",
        "styled.epub",
        "styled.pptx",
        "styled.odp",
        "formats.xls",
        "sheets.xlsx",
        "sheets.ods",
        "report.doc",
        "slides.ppt",
        "outline.pdf",
    ] {
        let whole = std::fs::read(document(name)).unwrap();
        for round in 0..16 {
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
            let file = Scratch::new(name, &contents);
            let start = std::time::Instant::now();
            let _ = std::panic::catch_unwind(|| {
                let library = Library::default();
                let _ = library.preview(&file.0, &|| {});
                let _ = properties(&file.0, &|| {});
                if let Ok(document) = library.pdf(&file.0, &|| {}) {
                    let _ = (document.draw(1, 300), document.text(1));
                    document.find("page", &|| {});
                }
            });
            assert!(start.elapsed().as_secs() < 20, "{name} in round {round}");
        }
    }
}
