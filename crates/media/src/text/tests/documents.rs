//! What stands beside the main text, and contents that are unusual or damaged.

use super::super::testing::read_file;
use super::*;

const LINKS: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";

/// Relationships, given by kind and target. Their numbers are `r1` and so on.
fn links(all: &[(&str, &str)]) -> String {
    let all = (1..).zip(all).map(|(number, (kind, target))| {
        format!(r#"<Relationship Id="r{number}" Type="{LINKS}/{kind}" Target="{target}"/>"#)
    });
    format!("<Relationships>{}</Relationships>", all.collect::<String>())
}

fn word(body: &str, others: &[(&str, &str)]) -> Vec<u8> {
    let main = links(&[("officeDocument", "word/document.xml")]);
    let body = format!("<w:document><w:body>{body}</w:body></w:document>");
    let mut parts = vec![("_rels/.rels", &*main), ("word/document.xml", &*body)];
    parts.extend(others);
    archive(&parts)
}

fn workbook(sheet: &str, others: &[(&str, &str)]) -> Vec<u8> {
    let main = links(&[("officeDocument", "xl/workbook.xml")]);
    let sheets = r#"<workbook><sheets><sheet name="A" sheetId="7" r:id="r1"/></sheets></workbook>"#;
    let parts = links(&[("worksheet", "worksheets/sheet1.xml")]);
    let sheet = format!("<worksheet><sheetData>{sheet}</sheetData></worksheet>");
    let mut all = vec![
        ("_rels/.rels", &*main),
        ("xl/workbook.xml", sheets),
        ("xl/_rels/workbook.xml.rels", &*parts),
        ("xl/worksheets/sheet1.xml", &*sheet),
    ];
    all.extend(others);
    archive(&all)
}

fn open_document(kind: &str, contents: &str, others: &[(&str, &str)]) -> Vec<u8> {
    let kind = format!("application/vnd.oasis.opendocument.{kind}");
    let mut parts = vec![("mimetype", &*kind), ("content.xml", contents)];
    parts.extend(others);
    archive(&parts)
}

const CHART: &str = "<c:chartSpace><c:title><a:p><a:r><a:t>图表的标题</a:t></a:r></a:p></c:title>
    <c:ser><c:tx><c:strRef><c:strCache><c:pt><c:v>销量</c:v></c:pt></c:strCache></c:strRef></c:tx>
    <c:cat><c:strCache><c:pt><c:v>一月</c:v></c:pt><c:pt><c:v>二月</c:v></c:pt></c:strCache></c:cat>
    <c:val><c:numCache><c:pt><c:v>12345</c:v></c:pt></c:numCache></c:val></c:ser>
    <c:ser><c:cat><c:strCache><c:pt><c:v>一月</c:v></c:pt></c:strCache></c:cat></c:ser>
    </c:chartSpace>";
const DIAGRAM: &str =
    "<dgm:dataModel><dgm:pt><dgm:t><a:p><a:r><a:t>步骤一</a:t></a:r></a:p></dgm:t>
    </dgm:pt></dgm:dataModel>";

#[test]
fn cells_look_as_in_the_program_and_what_stands_beside_them_follows() {
    let cells = [
        "格式",
        "百分比 12.5%",
        "编号 007",
        "时间 09:00",
        "时长 36:00:00",
        "日期时间 2026-12-30 18:00",
        "普通 1234.5",
    ];
    for name in ["notes.xlsx", "notes.xls", "notes.ods", "notes.fods"] {
        let mut found = read_document(name).unwrap();
        // Each program has its own order of these.
        found[cells.len()..].sort();
        let others = ["单元格的批注", "图表的标题", "表格中的文本框"];
        assert_eq!(found, on(1, &[&cells[..], &others].concat()), "{name}");
    }
}

#[test]
fn a_sheet_with_a_password_says_so() {
    assert_eq!(
        read_document("locked.xls"),
        Err(ErrorCode::PasswordRequired)
    );
}

/// A sheet of Excel 97 with a number in each of these cells.
fn old_workbook(cells: &[(u16, u16)]) -> Vec<u8> {
    let record = |kind: u16, contents: &[u8]| {
        let length = (contents.len() as u16).to_le_bytes();
        [&kind.to_le_bytes()[..], &length, contents].concat()
    };
    let begin = |kind: u8| record(0x0809, &[0, 6, kind, 0]);
    let end = record(0x000A, &[]);
    let length = begin(5).len() + 4 + 9 + end.len();
    let name = [&(length as u32).to_le_bytes()[..], &[0, 0, 1, 0, b'A']].concat();
    let mut stream = [begin(5), record(0x0085, &name), end.clone(), begin(0x10)].concat();
    for (row, column) in cells {
        let place = [row.to_le_bytes(), column.to_le_bytes(), [0, 0]].concat();
        stream.extend(record(0x0203, &[&place[..], &5_f64.to_le_bytes()].concat()));
    }
    stream.extend(end);
    let mut file = cfb::CompoundFile::create(Cursor::new(vec![])).unwrap();
    let mut workbook = file.create_stream("Workbook").unwrap();
    workbook.write_all(&stream).unwrap();
    drop(workbook);
    file.into_inner().into_inner()
}

/// Whoever makes a table of all cells between these needs more memory than any computer has.
#[test]
fn cells_far_apart_are_read() {
    let corners = r#"<row r="1"><c r="A1"><v>5</v></c></row>
        <row r="1048576"><c r="XFD1048576"><v>5</v></c></row>"#;
    let corners = workbook(corners, &[]);
    let gap = r#"<table:table table:name="A">
        <table:table-row><table:table-cell><text:p>5</text:p></table:table-cell></table:table-row>
        <table:table-row table:number-rows-repeated="1048574">
            <table:table-cell table:number-columns-repeated="16384"/></table:table-row>
        <table:table-row><table:table-cell table:number-columns-repeated="16383"/>
            <table:table-cell><text:p>5</text:p></table:table-cell></table:table-row>
        </table:table>"#;
    let gap = open_document("spreadsheet", gap, &[]);
    let old = old_workbook(&[(0, 0), (u16::MAX, 255)]);
    for (name, contents) in [("a.xlsx", corners), ("a.ods", gap), ("a.xls", old)] {
        let found = read_file(name, &contents);
        assert_eq!(found, Ok((on(1, &["A", "5", "5"]), false)), "{name}");
    }

    let column = |number: u8| match number / 26 {
        0 => char::from(b'A' + number).to_string(),
        tens => format!(
            "{}{}",
            char::from(b'@' + tens),
            char::from(b'A' + number % 26)
        ),
    };
    let row = |row: u32, columns: &mut dyn Iterator<Item = u8>| {
        let cells = columns.map(|c| format!(r#"<c r="{}{row}"><v>5</v></c>"#, column(c)));
        format!(r#"<row r="{row}">{}</row>"#, cells.collect::<String>())
    };
    let wide = row(1, &mut (0..1)) + &row(1_048_576, &mut (0..90));
    let found = collect_file("wide.xlsx", &workbook(&wide, &[])).unwrap();
    assert_eq!(found, on(1, &["A", "5", &["5"; 90].join(" ")]));
}

#[test]
fn repeated_cells_of_an_open_document_count() {
    let sheet = r#"<table:table table:name="A">
        <table:table-row table:number-rows-repeated="2">
            <table:table-cell table:number-columns-repeated="3"><text:p>a<text:s/>b</text:p>
            </table:table-cell></table:table-row></table:table>"#;
    let sheet = open_document("spreadsheet", sheet, &[]);
    let row = "a b a b a b";
    assert_eq!(collect_file("a.ods", &sheet), Ok(on(1, &["A", row, row])));
}

#[test]
fn the_xml_format_of_excel_2003_is_read() {
    let sheet = r#"<?xml version="1.0"?>
        <Workbook xmlns="urn:schemas-microsoft-com:office:spreadsheet"
            xmlns:ss="urn:schemas-microsoft-com:office:spreadsheet"><Worksheet ss:Name="销售">
        <Table><Row><Cell><Data ss:Type="String">重庆</Data></Cell>
        <Cell><Data ss:Type="DateTime">2026-12-30T00:00:00.000</Data></Cell></Row></Table>
        </Worksheet></Workbook>"#;
    let expected = on(1, &["销售", "重庆 2026-12-30"]);
    assert_eq!(collect_file("a.xls", sheet.as_bytes()), Ok(expected));
}

const EXTRAS: [&str; 10] = [
    "带脚注的段落和尾注",
    "脚注的文字",
    "尾注的文字",
    "带批注的段落",
    "批注的文字",
    "带文本框的段落",
    "文本框的文字",
    "留下字",
    "可以分开的词",
    "漢字",
];
const LAST_PAGES: [&str; 4] = [
    "第二页的标题",
    "第二页的正文",
    "第三页的标题",
    "第三页的正文",
];
const MARGINS: [&str; 2] = ["页眉文字", "页脚文字"];

#[test]
fn notes_do_not_divide_words_and_named_styles_begin_pages() {
    let expected = [
        on(1, &EXTRAS),
        on(2, &LAST_PAGES[..2]),
        on(3, &LAST_PAGES[2..]),
        on(0, &MARGINS),
    ]
    .concat();
    for name in ["extras.odt", "extras.fodt"] {
        assert_eq!(read_document(name).unwrap(), expected, "{name}");
    }
}

#[test]
fn notes_and_margins_of_older_formats_are_read() {
    for name in ["extras.docx", "extras.doc", "extras.rtf"] {
        let mut expected = [on(0, &EXTRAS), on(0, &LAST_PAGES), on(0, &MARGINS)].concat();
        if name.ends_with("rtf") {
            // LibreOffice writes an empty comment.
            expected.retain(|(text, _)| text != "批注的文字");
        }
        let mut found = read_document(name).unwrap();
        // Each format keeps them in another place.
        found.sort();
        expected.sort();
        assert_eq!(found, expected, "{name}");
    }
}

fn text_document(styles: &str, body: &str) -> String {
    format!(
        "<office:document-content><office:automatic-styles>{styles}</office:automatic-styles>
        <office:body><office:text>{body}</office:text></office:body></office:document-content>"
    )
}

#[test]
fn pages_of_an_open_document_are_right_or_unknown() {
    let named = r#"<style:style style:name="H" style:family="paragraph">
        <style:paragraph-properties fo:break-before="page"/></style:style>
        <style:style style:name="Child" style:family="paragraph" style:parent-style-name="H"/>"#;
    let own = r#"<style:style style:name="P1" style:family="paragraph" style:parent-style-name="H">
        <style:paragraph-properties fo:break-before="auto"/></style:style>
        <style:style style:name="P2" style:family="paragraph" style:master-page-name="Wide"/>
        <style:style style:name="P3" style:family="paragraph" style:master-page-name=""/>
        <style:style style:name="P4" style:family="paragraph">
        <style:paragraph-properties fo:break-after="page"/></style:style>
        <style:style style:name="T" style:family="table">
        <style:table-properties fo:break-before="page"/></style:style>"#;
    let body = r#"<text:h text:style-name="Child">one</text:h>
        <text:p text:style-name="P1">one</text:p><text:p text:style-name="P3">one</text:p>
        <text:p text:style-name="Child">two</text:p><text:p text:style-name="P2">three</text:p>
        <text:p text:style-name="P4">three</text:p><text:p>four</text:p>
        <table:table table:style-name="T"><table:table-row><table:table-cell>
        <text:p text:style-name="H">five</text:p></table:table-cell></table:table-row></table:table>"#;
    let contents = text_document(own, body);
    let read = |pages: &str| {
        let meta = format!(r#"<meta:document-statistic meta:page-count="{pages}"/>"#);
        let others = [("styles.xml", named), ("meta.xml", &*meta)];
        collect_file("a.odt", &open_document("text", &contents, &others)).unwrap()
    };
    let expected = [
        on(1, &["one", "one", "one"]),
        on(2, &["two"]),
        on(3, &["three", "three"]),
        on(4, &["four"]),
        on(5, &["five"]),
    ]
    .concat();
    assert_eq!(read("5"), expected);
    // Cut off within a paragraph, or within a note of it.
    for end in ["<text:p>end", "<text:p>end<text:note><text:p>note"] {
        let body = format!("<text:p>one</text:p>{end}");
        let cut = text_document(own, &body);
        let cut = cut.split("</office:text>").next().unwrap();
        for contents in [cut, &cut[..cut.len() - 1]] {
            let found = collect_file("a.odt", &open_document("text", contents, &[])).unwrap();
            assert!(found.len() > 1 && found.iter().all(|(_, page)| *page == 0));
        }
    }
    // Pages also ended because they were full, and nobody noted where.
    let unknown = read("9");
    assert_eq!(unknown.len(), expected.len());
    assert!(unknown.iter().all(|(_, page)| *page == 0));
}

#[test]
fn formulas_and_charts_of_an_open_document_are_read() {
    let object = |number| {
        format!(
            r#"<text:p>见<draw:frame> <draw:object xlink:href="./Object {number}"/>
            <svg:title>说明</svg:title></draw:frame>图</text:p>"#
        )
    };
    let body = object(1) + &object(2);
    let formula = r#"<math><semantics><mrow><mi>E</mi> <mo>=</mo>
        <mrow><mi>m</mi><msup><mi>c</mi><mn>2</mn></msup></mrow></mrow>
        <annotation encoding="StarMath 5.0">E = m c^2</annotation></semantics></math>"#;
    let chart = r#"<office:chart><chart:title><text:p>图表的标题</text:p></chart:title>
        <table:table table:name="local-table"><table:table-row>
        <table:table-cell office:value-type="string"><text:p>销量</text:p></table:table-cell>
        <table:table-cell office:value-type="float"><text:p>12345</text:p></table:table-cell>
        </table:table-row></table:table></office:chart>"#;
    let others = [
        ("Object 1/content.xml", formula),
        ("Object 2/content.xml", chart),
    ];
    let contents = open_document("text", &text_document("", &body), &others);
    let expected = [
        "见图",
        "E=mc2",
        "说明",
        "见图",
        "图表的标题",
        "销量",
        "说明",
    ];
    let found = collect_file("a.odt", &contents).unwrap();
    let found: Vec<_> = found.iter().map(|(text, _)| text.as_str()).collect();
    assert_eq!(found, expected);
}

#[test]
fn diagrams_charts_and_comments_of_slides_are_read() {
    let main = links(&[("officeDocument", "ppt/presentation.xml")]);
    let presentation = r#"<p:presentation><p:sldId id="256" r:id="r1"/></p:presentation>"#;
    let slide = "<p:sld><a:p><a:r><a:t>标题</a:t></a:r></a:p></p:sld>";
    let old = "<p:cmLst><p:cm><p:text>批注</p:text></p:cm></p:cmLst>";
    let new = "<p188:cmLst><p188:cm><p188:txBody><a:p><a:r><a:t>回复</a:t></a:r></a:p>
        </p188:txBody></p188:cm></p188:cmLst>";
    let contents = archive(&[
        ("_rels/.rels", &main),
        ("ppt/presentation.xml", presentation),
        (
            "ppt/_rels/presentation.xml.rels",
            &links(&[("slide", "slides/slide1.xml")]),
        ),
        ("ppt/slides/slide1.xml", slide),
        (
            "ppt/slides/_rels/slide1.xml.rels",
            &links(&[
                ("comments", "../comments/comment1.xml"),
                ("comments", "../comments/modern.xml"),
                ("diagramData", "../diagrams/data1.xml"),
                ("chart", "../charts/chart1.xml"),
            ]),
        ),
        ("ppt/comments/comment1.xml", old),
        ("ppt/comments/modern.xml", new),
        ("ppt/diagrams/data1.xml", DIAGRAM),
        ("ppt/charts/chart1.xml", CHART),
    ]);
    let expected = [
        "标题",
        "批注",
        "回复",
        "步骤一",
        "图表的标题",
        "销量",
        "一月",
        "二月",
    ];
    assert_eq!(collect_file("a.pptx", &contents), Ok(on(1, &expected)));
}

#[test]
fn diagrams_and_charts_of_a_text_are_read() {
    let parts = links(&[
        ("diagramData", "diagrams/data1.xml"),
        ("chart", "charts/chart1.xml"),
    ]);
    let contents = word(
        "<w:p><w:r><w:t>正文</w:t></w:r></w:p>",
        &[
            ("word/_rels/document.xml.rels", &parts),
            ("word/diagrams/data1.xml", DIAGRAM),
            ("word/charts/chart1.xml", CHART),
        ],
    );
    let expected = ["正文", "步骤一", "图表的标题", "销量", "一月", "二月"];
    assert_eq!(collect_file("a.docx", &contents), Ok(on(0, &expected)));
}

#[test]
fn hyphens_readings_and_moved_text_of_word() {
    let body = "<w:p><w:r><w:t>x</w:t><w:noBreakHyphen/><w:t>ray co\u{AD}op</w:t><w:softHyphen/>
        <w:t>erate</w:t></w:r></w:p>
        <w:p><w:ruby><w:rt><w:r><w:t>かんじ</w:t></w:r></w:rt><w:rubyBase><w:r><w:t>漢字</w:t>
        </w:r></w:rubyBase></w:ruby><w:moveFrom><w:r><w:t>old</w:t></w:r></w:moveFrom></w:p>";
    let found = collect_file("a.docx", &word(body, &[]));
    assert_eq!(found, Ok(on(0, &["x-ray cooperate", "漢字"])));
}

#[test]
fn comments_with_answers_are_read_once() {
    let parts = links(&[
        ("comments", "../comments1.xml"),
        ("threadedComment", "../threaded.xml"),
    ]);
    let comments = r#"<comments><authors><author>tc={1}</author><author>GoodFiles</author></authors>
        <commentList><comment authorId="0"><text><t>[Threaded comment] 问</t></text></comment>
        <comment authorId="1"><text><r><t>批</t></r><r><t>注</t></r></text></comment>
        </commentList></comments>"#;
    let threaded = "<ThreadedComments><threadedComment><text>问</text></threadedComment>
        <threadedComment><text>答</text></threadedComment></ThreadedComments>";
    let contents = workbook(
        r#"<row r="1"><c r="A1"><v>0.1234567890123456</v></c><c r="B1" t="b"><v>1</v></c></row>"#,
        &[
            ("xl/worksheets/_rels/sheet1.xml.rels", &parts),
            ("xl/comments1.xml", comments),
            ("xl/threaded.xml", threaded),
        ],
    );
    let expected = ["A", "0.123456789012346 TRUE", "批注", "问", "答"];
    assert_eq!(collect_file("a.xlsx", &contents), Ok(on(1, &expected)));
}

#[test]
fn damage_is_never_silent() {
    let start = "<w:p><w:r><w:t>第一段</w:t></w:r></w:p>";
    let cut = |body: &str| {
        let main = links(&[("officeDocument", "word/document.xml")]);
        archive(&[("_rels/.rels", &*main), ("word/document.xml", body)])
    };
    let some = cut(&format!("<w:document><w:body>{start}<w:p><w:r><w:t>第二"));
    let found = read_file("a.docx", &some);
    assert_eq!(found, Ok((on(0, &["第一段", "第二"]), true)));
    let broken = cut(&format!("<w:document><w:body>{start}<w:p <<</w:p>"));
    assert_eq!(read_file("a.docx", &broken), Ok((on(0, &["第一段"]), true)));
    for nothing in ["", "<w:document><w:body><w:p <<", "\0\0\0"] {
        let found = read_file("a.docx", &cut(nothing));
        assert_eq!(found, Err(ErrorCode::Corrupt), "{nothing:?}");
    }
    let empty = word("<w:p/>", &[]);
    assert_eq!(read_file("a.docx", &empty), Ok((vec![], false)));

    let contents = r#"<text:p>one</text:p><text:p>two"#;
    let contents = open_document("text", &format!("<office:body>{contents}"), &[]);
    let (found, truncated) = read_file("a.odt", &contents).unwrap();
    assert_eq!((found.len(), truncated), (2, true));
    let sheet = r#"<row r="1"><c r="A1"><v>5</v></c></row><row r="2"><c r="A2"><v>6</v></c><"#;
    let (found, truncated) = read_file("a.xlsx", &workbook(sheet, &[])).unwrap();
    assert_eq!((found, truncated), (on(1, &["A", "5", "6"]), true));
    let rtf = br"{\rtf1 one\par two";
    assert_eq!(read_file("a.rtf", rtf), Ok((on(0, &["one", "two"]), true)));
}

#[test]
fn encrypted_chapters_are_found_under_any_spelling() {
    let container = r#"<container><rootfile full-path="O E/a.opf"/></container>"#;
    let package = r#"<package><item id="a" href="%E4%B8%80.html"/><itemref idref="a"/></package>"#;
    let book = |encrypted: &str| {
        let encryption =
            format!(r#"<encryption><CipherReference URI="{encrypted}"/></encryption>"#);
        archive(&[
            ("mimetype", "application/epub+zip"),
            ("META-INF/container.xml", container),
            ("O E/a.opf", package),
            ("O E/一.html", "<p>一</p>"),
            ("META-INF/encryption.xml", &encryption),
        ])
    };
    let found = collect_file("a.epub", &book("O%20E/font.otf"));
    assert_eq!(found, Ok(on(0, &["一"])));
    for address in ["O%20E/%E4%B8%80.html", "./O E/一.html"] {
        let found = collect_file("a.epub", &book(address));
        assert_eq!(found, Err(ErrorCode::Unsupported), "{address}");
    }
}

/// Otherwise the host takes a long workbook for a location that does not answer.
#[test]
fn a_long_sheet_shows_signs_of_life() {
    let cells = r#"<c><v>5</v></c>"#.repeat(100_000);
    let contents = workbook(&format!(r#"<row r="1">{cells}</row>"#), &[]);
    let folder = std::env::temp_dir().join(format!("gf-media-alive-{}", std::process::id()));
    std::fs::create_dir(&folder).unwrap();
    let path = folder.join("long.xlsx");
    std::fs::write(&path, contents).unwrap();
    let signs = std::cell::Cell::new(0);
    let alive = || signs.set(signs.get() + 1);
    let found = extract(&path, &alive).map(|text| text.paragraphs().count());
    std::fs::remove_dir_all(&folder).unwrap();
    assert!(found.unwrap() > 1);
    assert!(signs.get() > 20, "{}", signs.get());
}

/// A small file that refers to the same contents again and again would keep others from being
/// read for hours.
#[test]
fn work_on_one_file_has_an_end() {
    const TIMES: usize = 20_000;
    let long = format!("<p>one</p>{}", "<i></i>".repeat(20_000));
    let package = format!(
        r#"<package><item id="a" href="a.html"/>{}</package>"#,
        r#"<itemref idref="a"/>"#.repeat(TIMES)
    );
    let book = archive(&[
        ("mimetype", "application/epub+zip"),
        ("META-INF/container.xml", r#"<rootfile full-path="a.opf"/>"#),
        ("a.opf", &package),
        ("a.html", &long),
    ]);
    let chart = links(&vec![("chart", "chart.xml"); TIMES]);
    let text = word(
        "<w:p><w:r><w:t>one</w:t></w:r></w:p>",
        &[
            ("word/_rels/document.xml.rels", &chart),
            ("word/chart.xml", &long),
        ],
    );
    for (name, contents) in [("a.epub", book), ("a.docx", text)] {
        let length = contents.len() as u64;
        let open = move || {
            Ok(Opened {
                length,
                modified: None,
                read: Box::new(move |block, start, length| {
                    let rest = contents.get(start as usize..).unwrap_or_default();
                    block.extend_from_slice(&rest[..rest.len().min(length)]);
                    Ok(())
                }),
            })
        };
        let start = std::time::Instant::now();
        let trouble = Trouble::within(Duration::from_secs(1));
        let file = Source::start(open, Duration::from_secs(9), &|| {}, trouble.clone()).unwrap();
        let text = extract_from(file, Path::new(name), &trouble, &|| {}).unwrap();
        assert!(text.truncated && text.paragraphs().count() > 0, "{name}");
        assert!(start.elapsed().as_secs() < 9, "{name}");
    }
}

/// Nobody can compare what is left with the number of pages.
#[test]
fn an_open_document_that_was_cut_has_no_doubtful_pages() {
    let styles = r#"<style:style style:name="P" style:family="paragraph">
        <style:paragraph-properties fo:break-before="page"/></style:style>"#;
    let body = r#"<text:p>one</text:p><text:p text:style-name="P">two</text:p>
        <text:p text:style-name="P">three</text:p>"#;
    let whole = text_document(styles, body);
    let meta = r#"<meta:document-statistic meta:page-count="2"/>"#;
    let read = |contents: &str| {
        let contents = open_document("text", contents, &[("meta.xml", meta)]);
        let (found, truncated) = read_file("a.odt", &contents).unwrap();
        assert!(truncated);
        found
    };
    let cut = whole.split("three").next().unwrap();
    let cut = &cut[..cut.rfind("<text:p").unwrap()];
    assert_eq!(read(cut), on(0, &["one", "two"]));
    // The program noted where they began.
    let noted = cut.replace(
        "<office:text>",
        r#"<office:text text:use-soft-page-breaks="true">"#,
    );
    let expected = [on(1, &["one"]), on(2, &["two"])].concat();
    assert_eq!(read(&noted), expected);
}
