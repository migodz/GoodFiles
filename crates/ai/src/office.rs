//! Writes the simplest documents that Word and Excel open.

use gf_contracts::ErrorInfo;
use gf_contracts::ai::{BlockStyle, ExtractedTable, TextBlock};
use gf_runtime::Result;
use std::fmt::Write as _;
use std::io::{Cursor, Write as _};
use zip::write::{SimpleFileOptions, ZipWriter};

const HEAD: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#;
const WORD: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
const SHEET: &str = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
const RELATION: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const RELATIONS: &str = "http://schemas.openxmlformats.org/package/2006/relationships";
const TYPES: &str = "http://schemas.openxmlformats.org/package/2006/content-types";
const KIND: &str = "application/vnd.openxmlformats-officedocument.";

/// Limits of Excel.
const MOST_ROWS: usize = 1_048_576;
const MOST_COLUMNS: usize = 16_384;
const LONGEST_CELL: usize = 32_767;

pub fn document(blocks: &[TextBlock]) -> Result<Vec<u8>> {
    let mut body = String::new();
    for block in blocks {
        let style = match block.style {
            BlockStyle::Heading { level } => {
                format!(r#"<w:pStyle w:val="Heading{}"/>"#, level.clamp(1, 6))
            }
            BlockStyle::Paragraph => String::new(),
            BlockStyle::ListItem => {
                r#"<w:numPr><w:ilvl w:val="0"/><w:numId w:val="1"/></w:numPr>"#.into()
            }
        };
        let _ = write!(body, "<w:p><w:pPr>{style}</w:pPr><w:r>");
        for (at, line) in block.text.lines().enumerate() {
            if at > 0 {
                body.push_str("<w:br/>");
            }
            let line = escaped(line);
            let _ = write!(body, r#"<w:t xml:space="preserve">{line}</w:t>"#);
        }
        body.push_str("</w:r></w:p>");
    }
    let document =
        format!(r#"{HEAD}<w:document xmlns:w="{WORD}"><w:body>{body}</w:body></w:document>"#);

    let mut styles = format!(
        r#"{HEAD}<w:styles xmlns:w="{WORD}"><w:docDefaults><w:rPrDefault><w:rPr><w:rFonts w:ascii="Calibri" w:hAnsi="Calibri" w:eastAsia="Microsoft YaHei"/><w:sz w:val="22"/></w:rPr></w:rPrDefault><w:pPrDefault><w:pPr><w:spacing w:after="120" w:line="300" w:lineRule="auto"/></w:pPr></w:pPrDefault></w:docDefaults><w:style w:type="paragraph" w:default="1" w:styleId="Normal"><w:name w:val="Normal"/></w:style>"#
    );
    for (level, size) in (1..).zip([36, 30, 26, 24, 22, 22]) {
        let outline = level - 1;
        let _ = write!(
            styles,
            r#"<w:style w:type="paragraph" w:styleId="Heading{level}"><w:name w:val="heading {level}"/><w:basedOn w:val="Normal"/><w:next w:val="Normal"/><w:pPr><w:keepNext/><w:spacing w:before="240"/><w:outlineLvl w:val="{outline}"/></w:pPr><w:rPr><w:b/><w:sz w:val="{size}"/></w:rPr></w:style>"#
        );
    }
    styles.push_str("</w:styles>");
    let numbering = format!(
        r#"{HEAD}<w:numbering xmlns:w="{WORD}"><w:abstractNum w:abstractNumId="0"><w:lvl w:ilvl="0"><w:start w:val="1"/><w:numFmt w:val="bullet"/><w:lvlText w:val="•"/><w:lvlJc w:val="left"/><w:pPr><w:ind w:left="440" w:hanging="440"/></w:pPr></w:lvl></w:abstractNum><w:num w:numId="1"><w:abstractNumId w:val="0"/></w:num></w:numbering>"#
    );
    package(
        "word",
        "wordprocessingml",
        ("document.xml", "document.main", document),
        vec![
            ("styles.xml".into(), "styles", styles),
            ("numbering.xml".into(), "numbering", numbering),
        ],
    )
}

/// One sheet for each table. `sheet` is what they are called, followed by their number.
pub fn workbook(tables: &[ExtractedTable], sheet: &str) -> Result<Vec<u8>> {
    let mut names = String::new();
    let mut parts = vec![];
    for (number, table) in (1..).zip(tables) {
        let _ = write!(
            names,
            r#"<sheet name="{sheet} {number}" sheetId="{number}" r:id="rId{number}"/>"#
        );
        let mut rows = String::new();
        for row in table.rows.iter().take(MOST_ROWS) {
            rows.push_str("<row>");
            for cell in row.iter().take(MOST_COLUMNS) {
                if is_number(cell) {
                    let _ = write!(rows, "<c><v>{cell}</v></c>");
                    continue;
                }
                // Never a formula, whatever it begins with.
                let text = escaped(shortened(cell));
                let _ = write!(
                    rows,
                    r#"<c t="inlineStr"><is><t xml:space="preserve">{text}</t></is></c>"#
                );
            }
            rows.push_str("</row>");
        }
        let text = format!(
            r#"{HEAD}<worksheet xmlns="{SHEET}"><sheetData>{rows}</sheetData></worksheet>"#
        );
        parts.push((format!("worksheets/sheet{number}.xml"), "worksheet", text));
    }
    let book = format!(
        r#"{HEAD}<workbook xmlns="{SHEET}" xmlns:r="{RELATION}"><sheets>{names}</sheets></workbook>"#
    );
    package(
        "xl",
        "spreadsheetml",
        ("workbook.xml", "sheet.main", book),
        parts,
    )
}

/// Only what Excel shows exactly as it is written here, so not `007`, `1.50` or a long
/// identifier.
fn is_number(cell: &str) -> bool {
    let value = cell.parse::<f64>().ok().filter(|value| value.is_finite());
    cell.len() <= 11 && value.is_some_and(|value| value.to_string() == cell)
}

fn shortened(cell: &str) -> &str {
    let mut length = 0;
    let end = cell.char_indices().find(|(_, c)| {
        length += c.len_utf16();
        length > LONGEST_CELL
    });
    end.map_or(cell, |(at, _)| &cell[..at])
}

/// Without what XML cannot hold.
fn escaped(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '\t' | '\n' => out.push(c),
            '\u{FFFE}' | '\u{FFFF}' => {}
            c if c.is_control() => {}
            c => out.push(c),
        }
    }
    out
}

/// `main` and `parts` are the name, the kind and the text of each file. The relations of `parts`
/// are called `rId1` and so on.
fn package(
    folder: &str,
    family: &str,
    main: (&str, &str, String),
    parts: Vec<(String, &str, String)>,
) -> Result<Vec<u8>> {
    let (main_name, main_kind, main_text) = main;
    let mut types = format!(
        r#"{HEAD}<Types xmlns="{TYPES}"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Override PartName="/{folder}/{main_name}" ContentType="{KIND}{family}.{main_kind}+xml"/>"#
    );
    let mut relations = format!(r#"{HEAD}<Relationships xmlns="{RELATIONS}">"#);
    for (number, (name, kind, _)) in (1..).zip(&parts) {
        let _ = write!(
            types,
            r#"<Override PartName="/{folder}/{name}" ContentType="{KIND}{family}.{kind}+xml"/>"#
        );
        let _ = write!(
            relations,
            r#"<Relationship Id="rId{number}" Type="{RELATION}/{kind}" Target="{name}"/>"#
        );
    }
    types.push_str("</Types>");
    relations.push_str("</Relationships>");
    let start = format!(
        r#"{HEAD}<Relationships xmlns="{RELATIONS}"><Relationship Id="rId1" Type="{RELATION}/officeDocument" Target="{folder}/{main_name}"/></Relationships>"#
    );

    let mut files = vec![
        ("[Content_Types].xml".to_owned(), types),
        ("_rels/.rels".to_owned(), start),
        (format!("{folder}/{main_name}"), main_text),
        (format!("{folder}/_rels/{main_name}.rels"), relations),
    ];
    files.extend(
        parts
            .into_iter()
            .map(|(name, _, text)| (format!("{folder}/{name}"), text)),
    );
    let mut archive = ZipWriter::new(Cursor::new(vec![]));
    let written = files.into_iter().try_for_each(|(name, text)| {
        archive.start_file(name, SimpleFileOptions::default())?;
        archive.write_all(text.as_bytes())
    });
    written
        .and_then(|()| Ok(archive.finish()?.into_inner()))
        .map_err(|error| ErrorInfo::from_io(&error))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;
    use zip::ZipArchive;

    fn part(file: Vec<u8>, name: &str) -> String {
        let mut text = String::new();
        let mut archive = ZipArchive::new(Cursor::new(file)).unwrap();
        archive
            .by_name(name)
            .unwrap()
            .read_to_string(&mut text)
            .unwrap();
        text
    }

    #[test]
    fn text_stays_text() {
        let block = |style, text: &str| TextBlock {
            style,
            text: text.into(),
        };
        let file = document(&[
            block(BlockStyle::Heading { level: 9 }, "A & <B>"),
            block(BlockStyle::ListItem, "one\ntwo\u{0}\u{b}"),
        ])
        .unwrap();
        let text = part(file, "word/document.xml");
        assert!(text.contains(r#"w:val="Heading6""#));
        assert!(text.contains("A &amp; &lt;B&gt;"));
        assert!(text.contains(">one</w:t><w:br/>"));
        assert!(text.contains(">two</w:t>"));
    }

    #[test]
    fn cells_are_never_formulas_and_numbers_keep_their_look() {
        for cell in ["12", "-3.5", "0.1"] {
            assert!(is_number(cell), "{cell}");
        }
        for cell in [
            "",
            "007",
            "1.50",
            "+1",
            "1e5",
            "NaN",
            "inf",
            "123456789012",
            " 1",
            "=1",
        ] {
            assert!(!is_number(cell), "{cell}");
        }
        let table = |cells: &[&str]| ExtractedTable {
            page: None,
            rows: vec![cells.iter().map(|cell| (*cell).into()).collect()],
        };
        let file = workbook(&[table(&["1"]), table(&["=1+1", "@a"])], "表格").unwrap();
        assert!(part(file.clone(), "xl/workbook.xml").contains(r#"name="表格 2""#));
        let sheet = part(file, "xl/worksheets/sheet2.xml");
        assert!(sheet.contains(r#"t="inlineStr"><is><t xml:space="preserve">=1+1<"#));
        assert!(!sheet.contains("<f>"));
    }

    #[test]
    fn a_cell_is_cut_at_the_limit_of_excel() {
        let long = "😀".repeat(LONGEST_CELL);
        assert_eq!(shortened(&long).chars().count(), LONGEST_CELL / 2);
        assert_eq!(shortened("a"), "a");
    }
}
