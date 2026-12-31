//! The documents are made by `tests/documents/make.py`.

use super::*;
use gf_contracts::media::{ArchiveEntry, PropertyValue};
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
fn only_the_last_documents_are_kept() {
    let library = Library::default();
    let documents: Vec<_> = (0..4)
        .map(|_| Scratch::new("a.zip", &archive_of(&[])))
        .collect();
    let first = || match library.document(&document("outline.pdf"), None, &|| {}) {
        Ok((_, Kept::Pdf(document))) => document,
        _ => panic!("no document"),
    };
    let open = |some: &[Scratch]| {
        for file in some {
            library.document(&file.0, None, &|| {}).unwrap();
        }
    };
    let kept = first();
    open(&documents[..3]);
    // Using it again makes it the last one.
    assert!(Rc::ptr_eq(&kept, &first()));
    open(&documents[1..]);
    assert!(Rc::ptr_eq(&kept, &first()));
    open(&documents);
    assert!(!Rc::ptr_eq(&kept, &first()));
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
    let expected = "Title 目录示例, Author GoodFiles, Pages 3";
    assert_eq!(all("outline.pdf"), expected);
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
    let file = std::fs::read(document("outline.pdf")).unwrap();
    for name in ["a.pdf", "a.docx", "a.dat", "a.txt"] {
        let (preview, _) = read_contents(name, &file).unwrap();
        assert!(matches!(preview, Preview::Pages { .. }), "{name}");
    }
    let report = std::fs::read(document("report.docx")).unwrap();
    for name in ["a.docx", "a.zip"] {
        let (preview, _) = read_contents(name, &report).unwrap();
        assert!(matches!(preview, Preview::None), "{name}");
    }
}

/// The separate process may end because of a damaged file, but it must not hang.
#[test]
fn damaged_files_end_in_an_answer() {
    let mut random = 11_u32;
    let name = "outline.pdf";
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
            if let Ok((_, Kept::Pdf(document))) = library.document(&file.0, None, &|| {}) {
                let _ = (document.draw(1, 300), document.text(1));
                document.find("page", 0, &|| {});
            }
        });
        assert!(start.elapsed().as_secs() < 20, "{name} in round {round}");
    }
}
