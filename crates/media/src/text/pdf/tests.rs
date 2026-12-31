//! Signs at exact places, as programs of every kind write them.

use super::super::testing::{collect, collect_file};
use super::{Pdf, Text, read_pages, read_some};
use std::fmt::Write;

/// Text, position from the lower left corner, and advance in thousandths of the size, which
/// is always 10.
type Sign<'a> = (&'a str, f64, f64, u32);

/// Text of a page on which the signs are written in this order.
fn read_signs(signs: &[Sign]) -> Vec<String> {
    read_page(signs, "0 Tr")
}

fn read_page(signs: &[Sign], mode: &str) -> Vec<String> {
    read_marked(signs, mode, &[])
}

/// Each mark is an operator that is written before the sign with this number.
fn read_marked(signs: &[Sign], mode: &str, marks: &[(usize, &str)]) -> Vec<String> {
    let mut contents = format!("BT {mode} /F 10 Tf ");
    let mut widths = String::new();
    let mut names = String::new();
    for (index, (text, x, y, width)) in signs.iter().enumerate() {
        for (_, mark) in marks.iter().filter(|(at, _)| *at == index) {
            contents.push_str(mark);
        }
        let code = index + 1;
        let _ = write!(contents, "1 0 0 1 {x} {y} Tm <{code:02X}> Tj ");
        let _ = write!(widths, "{width} ");
        let units: String = text.encode_utf16().map(|c| format!("{c:04X}")).collect();
        let _ = writeln!(names, "<{code:02X}> <{units}>");
    }
    for (_, mark) in marks.iter().filter(|(at, _)| *at == signs.len()) {
        contents.push_str(mark);
    }
    contents.push_str("ET");
    let count = signs.len();
    assert!(count < 256);
    let names = format!(
        "/CIDInit /ProcSet findresource begin 12 dict begin begincmap /CMapName /N def\n\
         1 begincodespacerange <00> <FF> endcodespacerange\n\
         {count} beginbfchar\n{names}endbfchar\nendcmap end end"
    );
    let stream = |text: &str| format!("<</Length {}>> stream\n{text}\nendstream", text.len());
    let objects = [
        "<</Type/Catalog/Pages 2 0 R>>".to_owned(),
        "<</Type/Pages/Count 1/Kids[3 0 R]>>".to_owned(),
        "<</Type/Page/Parent 2 0 R/MediaBox[0 0 400 400]/Contents 4 0 R\
         /Resources<</Font<</F 5 0 R>>/Properties<</Named<</ActualText(fi)>>>>>>>>"
            .to_owned(),
        stream(&contents),
        format!(
            "<</Type/Font/Subtype/TrueType/BaseFont/Helvetica/FirstChar 1/LastChar {count}\
             /Widths[{widths}]/ToUnicode 6 0 R>>"
        ),
        stream(&names),
    ];
    let mut file = "%PDF-1.4\n".to_owned();
    let mut places = String::new();
    for (index, object) in objects.iter().enumerate() {
        let _ = writeln!(places, "{:010} 00000 n ", file.len());
        let _ = write!(file, "{} 0 obj\n{object}\nendobj\n", index + 1);
    }
    let end = file.len();
    let _ = write!(
        file,
        "xref\n0 7\n0000000000 65535 f \n{places}trailer <</Size 7/Root 1 0 R>>\n\
         startxref\n{end}\n%%EOF"
    );
    let found = collect_file("signs.pdf", file.as_bytes()).unwrap();
    found.into_iter().map(|(text, _)| text).collect()
}

/// One sign after another, each half an em wide.
fn along<'a>(text: &[&'a str], x: f64, y: f64, step: f64) -> Vec<Sign<'a>> {
    let place = |(index, &text)| (text, x + index as f64 * step, y, 500);
    text.iter().enumerate().map(place).collect()
}

#[test]
fn signs_without_a_width_are_kept() {
    // Marks stand on the character before them.
    let thai = [
        ("ท", 50.0, 300.0, 600),
        ("ี", 56.0, 300.0, 0),
        ("่", 56.0, 300.0, 0),
        ("น", 56.0, 300.0, 600),
        ("ี", 62.0, 300.0, 0),
    ];
    assert_eq!(read_signs(&thai), ["ที่นี"]);
    // The vowel am in two parts, with a tone mark between them.
    let water = [
        ("น", 50.0, 300.0, 600),
        ("\u{0E4D}", 56.0, 300.0, 0),
        ("้", 56.0, 300.0, 0),
        ("า", 56.0, 300.0, 500),
    ];
    assert_eq!(read_signs(&water), ["น้ำ"]);
    // A font that does not tell the width of anything.
    let unknown = [
        ("竖", 50.0, 300.0, 0),
        ("m", 60.0, 300.0, 0),
        ("i", 67.5, 300.0, 0),
        ("d", 70.0, 300.0, 0),
    ];
    assert_eq!(read_signs(&unknown), ["竖mid"]);
}

#[test]
fn text_that_is_drawn_again_for_bold_letters_counts_once() {
    let word = ["b", "o", "o", "k"];
    let once = along(&word, 50.0, 300.0, 5.0);
    assert_eq!(read_page(&once, "2 Tr 0.3 w"), ["book"]);
    let mut again = once.clone();
    again.extend(along(&word, 50.3, 300.0, 5.0));
    again.extend(along(&word, 50.0, 299.8, 5.0));
    assert_eq!(read_signs(&again), ["book"]);
    // Sign by sign.
    let each: Vec<_> = once
        .iter()
        .flat_map(|&(c, x, y, width)| [(c, x, y, width), (c, x + 0.3, y, width)])
        .collect();
    assert_eq!(read_signs(&each), ["book"]);
    // The first line again after the second.
    let mut lines = along(&["1", "2", "3"], 50.0, 300.0, 5.0);
    lines.extend(along(&["4", "5", "6"], 50.0, 250.0, 5.0));
    lines.extend(along(&["1", "2", "3"], 50.2, 300.0, 5.0));
    assert_eq!(read_signs(&lines), ["123", "456"]);
}

#[test]
fn the_order_of_drawing_does_not_matter_within_a_line() {
    // LibreOffice writes the spaces of another font first.
    let signs = [
        (" ", 70.0, 300.0, 250),
        ("月", 60.0, 300.0, 1000),
        (" ", 57.5, 300.0, 250),
        ("1", 50.0, 300.0, 375),
        ("2", 53.8, 300.0, 375),
        ("A", 72.5, 300.0, 600),
    ];
    assert_eq!(read_signs(&signs), ["12 月 A"]);
    // All Chinese characters of the page, then all Latin letters into the gaps.
    let signs = [
        ("在", 50.0, 300.0, 1000),
        ("中", 90.0, 300.0, 1000),
        ("尾", 50.0, 250.0, 1000),
        ("W", 62.0, 300.0, 1000),
        ("i", 72.0, 300.0, 600),
        ("n", 78.0, 300.0, 1000),
    ];
    assert_eq!(read_signs(&signs), ["在Win中", "尾"]);
}

#[test]
fn columns_and_cells_stay_apart() {
    // Two columns, one after the other, on the same lines and close together.
    let mut signs = along(&["l", "e", "f", "t"], 50.0, 300.0, 5.0);
    signs.extend(along(&["m", "o", "r", "e"], 50.0, 288.0, 5.0));
    signs.extend(along(&["n", "e", "x", "t"], 82.0, 300.0, 5.0));
    signs.extend(along(&["l", "a", "s", "t"], 82.0, 288.0, 5.0));
    assert_eq!(read_signs(&signs), ["left more", "next last"]);
    // Rows of a table with narrow columns.
    let mut signs = along(&["1"], 50.0, 300.0, 5.0);
    signs.extend(along(&["苹", "果"], 90.0, 300.0, 10.0));
    signs.extend(along(&["2"], 50.0, 286.0, 5.0));
    signs.extend(along(&["梨", "子"], 90.0, 286.0, 10.0));
    signs.extend(along(&["3"], 62.0, 272.0, 5.0));
    assert_eq!(read_signs(&signs), ["1", "苹果", "2", "梨子", "3"]);
    // Cells whose text stands at different heights.
    let mut signs = along(&["a", "b", "c", "d"], 50.0, 300.0, 5.0);
    signs.extend(along(&["e", "f", "g"], 76.0, 292.0, 5.0));
    signs.extend(along(&["h", "i", "j"], 48.0, 285.0, 5.0));
    assert_eq!(read_signs(&signs), ["abcd", "efg", "hij"]);
}

#[test]
fn small_gaps_beside_chinese_are_no_spaces() {
    let signs = [
        ("1", 50.0, 300.0, 500),
        ("2", 55.0, 300.0, 500),
        ("月", 62.5, 300.0, 1000),
        ("3", 75.0, 300.0, 500),
        ("0", 80.0, 300.0, 500),
        ("日", 87.5, 300.0, 1000),
    ];
    assert_eq!(read_signs(&signs), ["12月30日"]);
}

#[test]
fn equal_gaps_do_not_divide_a_word() {
    let signs = [
        along(&["T", "R", "A", "C", "K"], 50.0, 300.0, 9.0),
        // The space of the document, with the same distance added.
        vec![(" ", 95.0, 300.0, 250)],
        along(&["E", "D"], 101.5, 300.0, 9.0),
        along(&["O", "N", "E"], 50.0, 260.0, 9.0),
        // No space character, only a larger distance.
        along(&["T", "W", "O"], 82.0, 260.0, 9.0),
    ]
    .concat();
    assert_eq!(read_signs(&signs), ["TRACK ED", "ONE TWO"]);
    let title = |step: f64| -> Vec<Sign> {
        let place = |(index, text)| (text, 50.0 + index as f64 * step, 300.0, 1000);
        ["分", "散", "对", "齐"]
            .into_iter()
            .enumerate()
            .map(place)
            .collect()
    };
    for step in [15.0, 30.0, 60.0] {
        assert_eq!(read_signs(&title(step)), ["分散对齐"], "{step}");
    }
    // Numbers beside each other are numbers.
    let numbers = along(&["1", "2", "3", "4"], 50.0, 300.0, 12.0);
    assert_eq!(read_signs(&numbers), ["1 2 3 4"]);
}

#[test]
fn vertical_writing_goes_down_and_to_the_left() {
    let column = |text: &'static str, x: f64| {
        let place =
            move |(index, c): (usize, &'static str)| (c, x, 300.0 - index as f64 * 18.0, 1000);
        let signs = text.split_inclusive(|_: char| true).enumerate();
        signs.map(place).collect::<Vec<Sign>>()
    };
    let mut signs = column("竖排文字︐从", 200.0);
    signs.extend(column("右到左︒", 182.0));
    assert_eq!(read_signs(&signs), ["竖排文字，从右到左。"]);
}

#[test]
fn right_to_left_writing_is_in_logical_order() {
    // As seen from left to right. A number behind Latin letters belongs to them.
    let signs = [
        "(", "ם", "י", ")", " ", "a", "b", " ", "1", ".", "3", " ", "ם", "ו", "ל", "ש",
    ];
    let left_first = along(&signs, 50.0, 300.0, 5.0);
    assert_eq!(read_signs(&left_first), ["שלום ab 1.3 (ים)"]);
    let mut right_first = left_first;
    right_first.reverse();
    assert_eq!(read_signs(&right_first), ["שלום ab 1.3 (ים)"]);
    // A word within an English line.
    let signs = ["s", "a", "y", " ", "ם", "ו", "ל", "ש", " ", "n", "o", "w"];
    assert_eq!(
        read_signs(&along(&signs, 50.0, 300.0, 5.0)),
        ["say שלום now"]
    );
    // Shapes of Arabic letters, with a mark on the last one and a joined pair.
    let signs = [
        ("ﺎ", 50.0, 300.0, 300),
        ("ﺒ", 53.0, 300.0, 300),
        ("ﺣ", 56.0, 300.0, 500),
        ("ً", 51.0, 300.0, 0),
        ("ﺮ", 61.0, 300.0, 400),
        ("ﻣ", 65.0, 300.0, 500),
        ("ﻼ", 72.5, 300.0, 500),
        ("ﺳ", 77.5, 300.0, 500),
    ];
    assert_eq!(read_signs(&signs), ["سلا مرحباً"]);
}

/// Programs write the text beside glyphs that cannot be told apart, or that stand for several
/// characters.
#[test]
fn text_given_for_glyphs_replaces_theirs() {
    const END: &str = "EMC ";
    let word = along(&["o", "x", "y", "c", "e"], 50.0, 300.0, 5.0);
    let read = |marks: &[(usize, &str)]| read_marked(&word, "0 Tr", marks);
    let direct = "/Span <</ActualText <FEFF0066>>> BDC ";
    assert_eq!(read(&[(1, direct), (3, END)]), ["ofce"]);
    assert_eq!(read(&[(1, "/Span /Named BDC "), (3, END)]), ["ofice"]);
    let utf8 = "/Span <</ActualText (\\357\\273\\277\\303\\251)>> BDC ";
    assert_eq!(read(&[(1, utf8), (3, END)]), ["oéce"]);
    // The encoding for the strings of PDF itself.
    let own = "/Span <</ActualText <41809384A09E30FF>>> BDC ";
    assert_eq!(read(&[(1, own), (3, END)]), ["oA•fi—€ž0ÿce"]);
    // The outer one counts, and others give no text.
    let nested = [
        (0, "/P BMC "),
        (1, direct),
        (2, "/Span /Named BDC "),
        (3, END),
        (4, END),
    ];
    assert_eq!(read(&[&nested[..], &[(5, END)]].concat()), ["ofe"]);
    // Nothing, or an end that is missing or too many.
    assert_eq!(
        read(&[(1, "/Span <</ActualText ()>> BDC "), (3, END)]),
        ["o ce"]
    );
    assert_eq!(read(&[(1, direct)]), ["of"]);
    assert_eq!(read(&[(0, END), (1, direct), (3, END), (3, END)]), ["ofce"]);
    // As large as all its glyphs together, whatever their order.
    let signs = [
        ("b", 60.0, 300.0, 500),
        ("a", 50.0, 300.0, 500),
        ("x", 55.0, 300.0, 500),
        ("c", 65.0, 300.0, 500),
        ("d", 45.0, 300.0, 500),
    ];
    let long = "/Span <</ActualText (ax b)>> BDC ";
    assert_eq!(
        read_marked(&signs, "0 Tr", &[(0, long), (3, END)]),
        ["dax bc"]
    );
}

/// A long document is opened again and again, so that not all of it stays in memory.
#[test]
fn pages_are_the_same_however_much_stays_in_memory() {
    for name in ["mixed.pdf", "report.pdf", "layout.pdf", "joined.pdf"] {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/documents");
        let bytes = std::fs::read(path.join(name)).unwrap();
        let open = || Pdf::new(bytes.clone()).unwrap();
        let read = |most| collect(|text| read_pages(open(), most, text)).unwrap();
        let whole = read(usize::MAX);
        assert!(!whole.is_empty());
        assert_eq!(read(0), whole, "{name}");
        let mut text = Text::unlimited();
        assert_eq!(read_some(&open(), 0, 0, &mut text).unwrap(), 1);
    }
}

/// Fonts for Windows have shifted Thai marks under numbers of their own.
#[test]
fn private_thai_characters_become_ordinary_ones() {
    let signs = [
        ("ช", 50.0, 300.0, 600),
        ("\u{F70B}", 56.0, 300.0, 0),
        ("\u{F70F}", 56.0, 300.0, 600),
        ("\u{F71A}", 62.0, 300.0, 0),
    ];
    assert_eq!(read_signs(&signs), ["ช้ญฺ"]);
}

/// A paragraph keeps the space at the end of a line where the scripts change.
#[test]
fn lines_are_joined_as_they_were_written() {
    let read = |first: &[&str], second: &[&str]| {
        let mut signs = along(first, 50.0, 300.0, 10.0);
        signs.extend(along(second, 50.0, 286.0, 10.0));
        for sign in &mut signs {
            sign.3 = 1000;
        }
        read_signs(&signs)
    };
    assert_eq!(read(&["页", "码", "的", " "], &["i", "d"]), ["页码的 id"]);
    assert_eq!(read(&["页", "码", "的"], &["i", "d"]), ["页码的id"]);
    assert_eq!(read(&["o", "f", " "], &["页", "码"]), ["of 页码"]);
    assert_eq!(
        read(&["页", "码", "的", " "], &["内", "容"]),
        ["页码的内容"]
    );
}

/// Tables without spaces and contents made on purpose.
#[test]
fn a_very_long_line_takes_no_longer_than_its_length() {
    let mut signs = vec![("ש", ()), ("1", ())];
    signs.resize(200_000, ("1", ()));
    signs.push(("a", ()));
    let start = std::time::Instant::now();
    assert_eq!(
        super::script::reorder(&signs, |()| false).0.len(),
        signs.len()
    );
    assert!(start.elapsed().as_secs() < 3);
}
