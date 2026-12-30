//! The documents are made by `tests/documents/make.py`.

use super::rich::testing::outline;
use super::*;
use gf_contracts::media::{
    ArchiveEntry, Block, Heading, PropertyValue, RichText, Sheet, SheetCell, VisualInfo,
};
use std::io::Write;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};

fn document(name: &str) -> PathBuf {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR"));
    folder.join("tests/documents").join(name)
}

fn read(path: &Path) -> Result<(Preview, String), ErrorCode> {
    let shown = show(&Library::default(), path);
    shown.map(|shown| (shown.preview, shown.text))
}

fn show(library: &Library, path: &Path) -> Result<library::Shown, ErrorCode> {
    let alive = || {};
    let found = look(path, &alive).map_err(|error| error.code)?;
    let shown = library.preview(path, &found, &alive);
    shown.map_err(|error| error.code)
}

/// The place of a part, which is its address here.
fn place(name: &str, part: &str) -> usize {
    let file = std::fs::File::open(document(name)).unwrap();
    let archive = ZipArchive::new(file).unwrap();
    archive.index_for_name(part).unwrap()
}

fn structure(name: &str) -> (RichText, Option<VisualInfo>) {
    match read(&document(name)) {
        Ok((
            Preview::Document {
                contents, cover, ..
            },
            _,
        )) => (contents, cover),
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
    let expected = |picture: usize| {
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
        assert_eq!(outline(&contents), expected(place(name, picture)), "{name}");
        assert_eq!(contents.next, None);
        assert!(cover.is_some(), "{name}");
    }
    // LibreOffice writes books without headings.
    let book = outline(&structure("styled.epub").0);
    assert!(book.starts_with("产品说明\n第一章\n"), "{book}");
    let picture = place("styled.epub", "OEBPS/images/image0001.png");
    let picture = format!("picture {picture} 120x80");
    assert!(book.contains(&picture), "{book}");
}

#[test]
fn slides_keep_their_structure() {
    let picture = "Pictures/100000000000007800000050C6EAE728.png";
    for (name, picture, header) in [
        ("styled.pptx", "ppt/media/image1.png", "!"),
        ("styled.odp", picture, ""),
    ] {
        let picture = place(name, picture);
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
fn pictures_within_documents_are_read_by_their_number() {
    for name in ["styled.docx", "styled.odp", "styled.epub"] {
        let (contents, cover) = structure(name);
        let inside = contents.blocks.into_iter().find_map(|block| match block {
            Block::Picture { visual, .. } => visual.url,
            _ => None,
        });
        let read = |number: usize| {
            with_file(&document(name), &|| {}, |file| {
                parts::read(&mut open_archive(file)?, number)
            })
        };
        let number = |url: Option<String>| url.unwrap().parse().unwrap();
        let (part, picture) = read(number(inside)).unwrap();
        assert!(part.ends_with(".png") && picture.starts_with(b"\x89PNG"));
        if let Some(cover) = cover {
            let (_, cover) = read(number(cover.url)).unwrap();
            assert!(cover.starts_with(b"\x89PNG") || cover.starts_with(b"\xFF\xD8"));
        }
        assert_eq!(read(10_000).unwrap_err().code, ErrorCode::NotFound);
    }
}

fn sheets(name: &str) -> Vec<Sheet> {
    match read(&document(name)) {
        Ok((Preview::Sheets { sheets }, _)) => sheets,
        other => panic!("{name}: {other:?}"),
    }
}

fn book(library: &Library, path: &Path) -> Rc<sheets::Book> {
    match library.document(path, None, &|| {}) {
        Ok((_, Kept::Book(book))) => book,
        _ => panic!("{path:?} is no workbook"),
    }
}

/// From the first row and column on.
fn cells(book: &sheets::Book, sheet: u32, rows: u32, columns: u32) -> Vec<Vec<SheetCell>> {
    let area = Area {
        rows: 0..rows,
        columns: 0..columns,
    };
    book.cells(sheet, &area, &|| {}).ok().unwrap()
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
        assert_eq!(sheets[0].name, "格式");
        assert_eq!((sheets[0].rows, sheets[0].columns), (11, 2), "{name}");
        assert_eq!((sheets[1].rows, sheets[1].columns), (1000, 2), "{name}");
        let rows = cells(&book(&Library::default(), &document(name)), 0, 200, 50);
        assert_eq!(rows.len(), 11);
        for (row, (text, number)) in rows.iter().zip(expected) {
            assert_eq!(row[0].text, "");
            assert_eq!(row[1].text, text, "{name}");
            assert_eq!(row[1].number.is_some(), number.is_some(), "{name}: {text}");
            let difference = row[1].number.unwrap_or(0.0) - number.unwrap_or(0.0);
            assert!(difference.abs() < 1e-9, "{name}: {text}");
        }
    }
    for name in ["sheets.ods", "sheets.xls", "sheets.xlsx"] {
        let sheets = sheets(name);
        let names: Vec<_> = sheets.iter().map(|sheet| sheet.name.as_str()).collect();
        assert_eq!(names, ["销售", "空表", "明细"]);
        assert_eq!((sheets[1].rows, sheets[1].columns), (0, 0), "{name}");
    }
}

#[test]
fn any_part_of_a_sheet_comes_from_the_workbook_in_memory() {
    let library = Library::default();
    for name in ["formats.xlsx", "formats.xls", "formats.ods"] {
        let path = document(name);
        show(&library, &path).unwrap();
        let book = book(&library, &path);
        assert!(Rc::ptr_eq(&book, &self::book(&library, &path)), "{name}");
        let part = |sheet, rows, columns| {
            let rows = book.cells(sheet, &Area { rows, columns }, &|| {}).ok()?;
            let texts = rows.into_iter().flatten().map(|cell| cell.text);
            Some(texts.collect::<Vec<_>>())
        };
        // The first rows, the last ones, and the first ones again.
        for _ in 0..2 {
            assert_eq!(part(1, 1..2, 0..9).unwrap(), ["2", "第 2 行"], "{name}");
            assert_eq!(
                part(1, 998..2000, 1..2).unwrap(),
                ["第 999 行", "第 1000 行"]
            );
        }
        assert_eq!(part(1, 0..1000, 0..1).unwrap().len(), 200);
        assert!(part(1, 5000..5010, 0..1).unwrap().is_empty());
        assert!(part(1, u32::MAX..u32::MAX, 0..1).unwrap().is_empty());
        assert!(part(1, 0..1, 700..750).unwrap().is_empty());
        assert!(part(2, 0..1, 0..1).is_none());
    }
    // The file may be saved again meanwhile.
    let file = Scratch::new("values.csv", b"a,b\n1,2\n");
    let first = || cells(&book(&library, &file.0), 0, 2, 1)[1][0].text.clone();
    assert_eq!(first(), "1");
    let stamp = || look(&file.0, &|| {}).unwrap().stamp();
    let old = stamp();
    std::fs::write(&file.0, b"a,b\n777,2\n").unwrap();
    assert_eq!(first(), "777");
    let ask = |stamp: &str| {
        let kept = library.document(&file.0, Some(stamp), &|| {});
        kept.map(|_| ()).map_err(|error| error.code)
    };
    assert_eq!(ask(&stamp()), Ok(()));
    assert_eq!(ask(&old), Err(ErrorCode::Changed));
}

/// Changes a part of a document.
fn with_part(name: &str, part: &str, change: impl Fn(&str) -> String) -> Vec<u8> {
    let file = std::fs::File::open(document(name)).unwrap();
    let mut from = ZipArchive::new(file).unwrap();
    let mut to = zip::ZipWriter::new(std::io::Cursor::new(vec![]));
    for index in 0..from.len() {
        let mut entry = from.by_index(index).unwrap();
        let entry_name = entry.name().unwrap().into_owned();
        let mut contents = vec![];
        std::io::Read::read_to_end(&mut entry, &mut contents).unwrap();
        if entry_name == part {
            contents = change(std::str::from_utf8(&contents).unwrap()).into_bytes();
        }
        let options = zip::write::SimpleFileOptions::default();
        to.start_file(entry_name, options).unwrap();
        to.write_all(&contents).unwrap();
    }
    to.finish().unwrap().into_inner()
}

#[test]
fn a_sheet_that_does_not_tell_its_size_is_measured() {
    let changed = with_part("formats.xlsx", "xl/worksheets/sheet2.xml", |sheet| {
        let start = sheet.find("<dimension").unwrap();
        let end = start + sheet[start..].find("/>").unwrap() + 2;
        format!("{}{}", &sheet[..start], &sheet[end..])
    });
    let Ok((Preview::Sheets { sheets }, _)) = read_contents("a.xlsx", &changed) else {
        panic!("no sheets");
    };
    assert_eq!((sheets[1].rows, sheets[1].columns), (1000, 2));
}

#[test]
fn a_long_sheet_is_read_as_far_as_somebody_looks() {
    let long = with_part("formats.xlsx", "xl/worksheets/sheet2.xml", |_| {
        let row = |row| format!(r#"<row r="{row}"><c r="A{row}"><v>{row}</v></c></row>"#);
        let rows: String = (1..=9000).map(row).collect();
        // Some programs state the largest possible size.
        format!(
            r#"<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><dimension ref="A1:A1048576"/><sheetData>{rows}</sheetData></worksheet>"#
        )
    });
    let file = Scratch::new("long.xlsx", &long);
    let library = Library::default();
    let book = book(&library, &file.0);
    let first = |rows| {
        let area = Area {
            rows,
            columns: 0..1,
        };
        let rows = book.cells(1, &area, &|| {}).ok().unwrap();
        rows.first()
            .map_or(String::new(), |row| row[0].text.clone())
    };
    for row in [0, 999, 1000, 7999, 8000, 8999, 3, 9000] {
        let expected = match row {
            9000 => String::new(),
            _ => (row + 1).to_string(),
        };
        assert_eq!(first(row..row + 1), expected);
    }
    assert_eq!(first(1_048_575..1_048_576), "");
}

#[test]
fn separated_values_are_a_sheet() {
    let text = "城市;金额\r\n重庆;\"1,5\"\r\n成都;\"多;行\r\n文字\"\r\n";
    let (gb18030, ..) = encoding_rs::GB18030.encode(text);
    let file = Scratch::new("销售.csv", &gb18030);
    let library = Library::default();
    let sheets = book(&library, &file.0).show();
    assert_eq!((sheets[0].rows, sheets[0].columns), (3, 2));
    assert_eq!((sheets.len(), sheets[0].name.as_str()), (1, "销售"));
    let rows = cells(&book(&library, &file.0), 0, 10, 10);
    assert_eq!(rows[2][1].text, "多;行\n文字");
}

#[test]
fn only_the_last_documents_are_kept() {
    let library = Library::default();
    let first = book(&library, &document("sheets.xlsx"));
    for name in ["styled.docx", "styled.odt", "outline.pdf"] {
        library.document(&document(name), None, &|| {}).unwrap();
    }
    // Using it again makes it the last one.
    assert!(Rc::ptr_eq(
        &first,
        &book(&library, &document("sheets.xlsx"))
    ));
    for name in ["styled.pptx", "styled.odp", "report.pdf"] {
        library.document(&document(name), None, &|| {}).unwrap();
    }
    assert!(Rc::ptr_eq(
        &first,
        &book(&library, &document("sheets.xlsx"))
    ));
    for name in ["styled.pptx", "styled.odp", "report.pdf", "sheets.xls"] {
        library.document(&document(name), None, &|| {}).unwrap();
    }
    assert!(!Rc::ptr_eq(
        &first,
        &book(&library, &document("sheets.xlsx"))
    ));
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
    let find = |text: &str| document.find(text, 0, &|| {}).items;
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
    // Every page has some, of which the rest is asked for.
    let all = document.find("e", 0, &|| {});
    let rest = document.find("e", 5, &|| {});
    assert_eq!(
        (all.total, all.items.len()),
        (rest.total, rest.items.len() + 5)
    );
    assert_eq!(all.items[5].areas, rest.items[0].areas);
    assert!(document.find("e", 1000, &|| {}).items.is_empty());
    let report = pdf("report.pdf");
    let matches = report.find("必须重新连接成一个", 0, &|| {});
    assert_eq!(matches.items[0].areas.len(), 2);
    assert_eq!(matches.total, 1);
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
        ("sheets.xls", "Author GoodFiles, Sheets 3"),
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
    let long = "# 标题\n\n文字\n\n".repeat(150);
    let (preview, _) = read_contents("read.me.md", long.as_bytes()).unwrap();
    let Preview::Text {
        formatted: Some(formatted),
        outline: headings,
        ..
    } = preview
    else {
        panic!("{preview:?}");
    };
    assert!(outline(&formatted).starts_with("# 标题\n文字\n"));
    // Also of the part that is not shown yet.
    let last = headings.last().unwrap();
    assert_eq!((headings.len(), last.block, last.page), (150, 298, None));
}

#[test]
fn headings_know_their_page() {
    let headings = |name: &str| match read(&document(name)) {
        Ok((Preview::Document { outline, .. }, _)) => outline,
        other => panic!("{name}: {other:?}"),
    };
    let pages = |headings: Vec<Heading>| headings.iter().map(|h| h.page).collect::<Vec<_>>();
    assert_eq!(pages(headings("styled.pptx")), [Some(1)]);
    // Nothing in the file tells where its pages end.
    assert_eq!(pages(headings("styled.odt")), [None; 3]);
}

fn picture(name: &str) -> PathBuf {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR"));
    folder.join("tests/pictures").join(name)
}

#[test]
fn pictures_say_what_can_be_done_with_them() {
    for (name, expected) in [
        // Whether it moves, and whether it can be replaced.
        ("turned.jpg", (false, true)),
        ("turned.tif", (false, true)),
        ("clear.png", (false, true)),
        ("moving.gif", (true, false)),
        ("moving.png", (true, false)),
        ("moving.webp", (true, false)),
        ("pages.tif", (false, false)),
        ("layers.psd", (false, false)),
        ("layers.psb", (false, false)),
        ("camera.dng", (false, false)),
    ] {
        let shown = show(&Library::default(), &picture(name)).unwrap();
        let Preview::Image {
            width,
            height,
            animated,
            replaceable,
            layers,
            ..
        } = shown.preview
        else {
            panic!("{name}: {:?}", shown.preview);
        };
        assert_eq!((animated, replaceable), expected, "{name}");
        let facts = shown.facts.unwrap();
        assert_eq!((facts.width, facts.height), (width, height));
        assert!(width > 0 && height > 0, "{name}");
        assert_eq!(layers.is_some(), name.starts_with("layers"), "{name}");
    }
    // The contents count, but a page with a drawing is no drawing.
    let png = std::fs::read(picture("moving.png")).unwrap();
    let (preview, _) = read_contents("a.docx", &png).unwrap();
    assert!(matches!(preview, Preview::Image { .. }), "{preview:?}");
    let drawing = br#"<svg xmlns="http://www.w3.org/2000/svg" width="4" height="3"/>"#;
    let (preview, _) = read_contents("a.svg", drawing).unwrap();
    assert!(matches!(preview, Preview::Image { width: 4, .. }));
    let (preview, _) = read_contents("a.html", drawing).unwrap();
    assert!(matches!(preview, Preview::Text { .. }));
    assert_eq!(read_contents("a.jpg", b"").unwrap_err(), ErrorCode::Corrupt);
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
    assert!(contents.starts_with(&text) && text.len() > (1 << 20) - 4);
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

fn listing(contents: &[u8]) -> Rc<archive::Listing> {
    let file = Scratch::new("files.zip", contents);
    match Library::default().document(&file.0, None, &|| {}) {
        Ok((_, Kept::Archive(listing))) => listing,
        _ => panic!("no archive"),
    }
}

fn entries(listing: &archive::Listing, folder: &str) -> Vec<ArchiveEntry> {
    listing.entries(folder, 0, 200).unwrap().entries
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
        let list: Vec<_> = raw.iter().map(|name| (name.as_slice(), 0, 7)).collect();
        let listing = listing(&archive_of(&list));
        assert_eq!(entries(&listing, "").len(), 2);
        let (folder, _) = names[2].split_once('/').unwrap();
        assert_eq!(entries(&listing, folder)[0].path, names[2]);
        assert!(matches!(
            listing.show(),
            Preview::Archive {
                files: 2,
                folders: 2,
                bytes: 14.0,
                encrypted: false,
                ..
            }
        ));
    }
    // One name says what it is, the other only that it is encrypted.
    let list = [("说明.txt".as_bytes(), 1 << 11, 5), (b"b\\a.txt", 1, 20)];
    let listing = listing(&archive_of(&list));
    assert!(matches!(
        listing.show(),
        Preview::Archive {
            encrypted: true,
            ..
        }
    ));
    let root = entries(&listing, "");
    assert_eq!((root[0].path.as_str(), root[0].items), ("b", Some(1)));
    assert_eq!((root[1].path.as_str(), root[1].bytes), ("说明.txt", 5.0));
    let inside = entries(&listing, "b");
    assert_eq!(inside[0].path, "b/a.txt");
    #[cfg(not(windows))]
    assert_eq!(inside[0].modified_ms, Some(1_772_717_420_000));
    // An empty archive is one as well.
    assert!(entries(&self::listing(&archive_of(&[])), "").is_empty());
}

#[test]
fn a_long_folder_in_an_archive_is_read_in_parts() {
    let names: Vec<_> = (0..12_000).map(|i| format!("a/{i}.txt")).collect();
    let list: Vec<_> = names.iter().map(|name| (name.as_bytes(), 0, 1)).collect();
    let listing = listing(&archive_of(&list));
    let part = listing.entries("a", 11_900, u32::MAX).unwrap();
    assert_eq!((part.entries.len(), part.total), (100, 12_000));
    assert_eq!(part.entries[99].path, "a/11999.txt");
    assert_eq!(entries(&listing, "a").len(), 200);
}

#[test]
fn folders_have_no_preview() {
    let file = Scratch::new("a.txt", b"");
    let (preview, _) = read(file.0.parent().unwrap()).unwrap();
    assert!(matches!(preview, Preview::None));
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
                let _ = show(&library, &file.0);
                let _ = properties(&file.0, &|| {});
                match library.document(&file.0, None, &|| {}).map(|found| found.1) {
                    Ok(Kept::Pdf(document)) => {
                        let _ = (document.draw(1, 300), document.text(1));
                        document.find("page", 0, &|| {});
                    }
                    Ok(Kept::Book(book)) => {
                        let area = Area {
                            rows: 0..2000,
                            columns: 0..50,
                        };
                        let _ = book.cells(0, &area, &|| {});
                    }
                    _ => {}
                }
            });
            assert!(start.elapsed().as_secs() < 20, "{name} in round {round}");
        }
    }
}
