//! Summary, translation and tables of one document.

use crate::asking::{Data, ask, in_order, language, line, list, object};
use crate::job::{Item, Job};
use crate::model::{Part, Prompt, tokens};
use crate::reading::{Document, Text, chunks, divide, read, room, with_pages};
use gf_contracts::ai::{
    AiUpdate, BlockStyle, ExtractedTable, PageRange, ReadCategory, SummaryPoint, TextBlock,
};
use gf_contracts::media::{GetPreview, ItemParams, Paragraph, Preview};
use gf_contracts::{ErrorCode, FileKind, ItemRef};
use gf_runtime::Result;
use serde::Deserialize;
use serde_json::json;
use std::time::{Duration, Instant};

/// More of a document is not worth the wait and the cost; the rest is reported as left out.
const MOST_SUMMARISED: usize = 400_000;
const MOST_TRANSLATED: usize = 120_000;
const MOST_SEARCHED_FOR_TABLES: usize = 60_000;

const REPORT_EVERY: Duration = Duration::from_millis(100);

pub fn summarise(job: &Job, item: &ItemRef) -> Result<bool> {
    let item = job.item(item)?;
    let language = language(&job.language)?;
    let mut text = match read(job, &item)? {
        Document::Text(text) => text,
        Document::Picture { picture, pages } => {
            summary(job, &language, &Data::new(), Part::Picture(picture), 0)?;
            return Ok(pages);
        }
    };
    text.limit(MOST_SUMMARISED);
    let room = room(job, usize::MAX);
    let mut parts = chunks(&text.paragraphs, room);
    // Each round makes the text several times shorter.
    for _ in 0..4 {
        if parts.len() < 2 {
            break;
        }
        let mut notes = vec![];
        in_order(
            job,
            job.model.parallel(),
            &parts,
            |part| note(job, &language, part, text.pages > 0),
            |part| {
                notes.push(Paragraph {
                    text: part,
                    page: None,
                });
                Ok(())
            },
        )?;
        parts = chunks(&notes, room);
    }
    let data = Data::new();
    let first = parts.first().ok_or(ErrorCode::Unsupported)?;
    let document = Part::Text(data.wrap("document", &with_pages(first)));
    summary(job, &language, &data, document, text.pages)?;
    Ok(text.truncated || parts.len() > 1)
}

/// What one part of a long document says.
fn note(job: &Job, language: &str, part: &[Paragraph], pages: bool) -> Result<String> {
    let data = Data::new();
    let mut system = format!(
        "You get one part of a long document, or notes on it. Note its main statements, facts, \
         figures and decisions for a summary that is written later from all notes. Write in \
         {language}, at most twelve lines, each beginning with \"- \"."
    );
    if pages {
        system.push_str(PAGES);
    }
    let prompt = Prompt {
        system: system + &data.rule(),
        parts: vec![Part::Text(data.wrap("document", &with_pages(part)))],
        schema: None,
        longest: 700,
    };
    let answer = job.model.ask(&prompt, job.cancel, &mut |_| {})?;
    Ok(without_thoughts(&answer.text).to_owned())
}

const PAGES: &str = " End each of these lines with the pages it is based on in square brackets, \
                     such as [3] or [3-5]. Lines like [page 3] in the text say where a page \
                     begins.";

/// Written as plain text and not as JSON, so that it can be shown while it is written.
fn summary(job: &Job, language: &str, data: &Data, document: Part, pages: u32) -> Result<()> {
    let mut system = format!(
        "Summarise the document for someone who has to know what it says without reading it. \
         Write in {language}, whatever language the document has. Begin with one paragraph of \
         two to four sentences, without a heading. Then list the three to six most important \
         points, each on a line of its own that begins with \"- \". No other formatting. State \
         only what the document says."
    );
    if pages > 0 {
        system.push_str(PAGES);
    }
    let prompt = Prompt {
        system: system + &data.rule(),
        parts: vec![document],
        schema: None,
        longest: 1_500,
    };
    let report = |(text, points)| (job.report)(AiUpdate::Summary { text, points });
    let mut written = String::new();
    let mut reported = Instant::now();
    let answer = job.model.ask(&prompt, job.cancel, &mut |piece| {
        written.push_str(piece);
        if reported.elapsed() >= REPORT_EVERY {
            reported = Instant::now();
            report(read_summary(&written, pages, false));
        }
    })?;
    let (text, points) = read_summary(&answer.text, pages, !answer.cut);
    if text.is_empty() && points.is_empty() {
        return Err(ErrorCode::Internal.into());
    }
    report((text, points));
    Ok(())
}

/// Some local models write down what they think first.
fn without_thoughts(text: &str) -> &str {
    match text.rsplit_once("</think>") {
        Some((_, rest)) => rest.trim(),
        None if text.trim_start().starts_with("<think>") => "",
        None => text.trim(),
    }
}

fn read_summary(text: &str, pages: u32, complete: bool) -> (String, Vec<SummaryPoint>) {
    let mut paragraph = String::new();
    let mut points = vec![];
    let mut lines = without_thoughts(text).lines().peekable();
    while let Some(written) = lines.next() {
        let mut written = written.trim();
        if !complete && lines.peek().is_none() {
            // The reference to a page is shown when it is whole.
            written = written
                .rsplit_once('[')
                .map_or(written, |(before, _)| before);
        }
        let written = written.trim_start_matches('#').replace("**", "");
        let point = ["- ", "* ", "• "]
            .iter()
            .find_map(|mark| written.trim_start().strip_prefix(mark));
        match point {
            Some(point) => {
                let (point, found) = split_pages(point, pages);
                let text = line(point, 1_000);
                if !text.is_empty() {
                    points.push(SummaryPoint { text, pages: found });
                }
            }
            None => {
                let more = line(&written, 4_000);
                if !more.is_empty() && more != "-" {
                    if !paragraph.is_empty() {
                        paragraph.push('\n');
                    }
                    paragraph.push_str(&more);
                }
            }
        }
    }
    (paragraph, points)
}

/// Takes a reference such as `[3-5]` off the end. Pages that the document does not have are
/// dropped.
fn split_pages(point: &str, pages: u32) -> (&str, Option<PageRange>) {
    let point = point.trim_end();
    let ended = point.trim_end_matches(['.', '。']);
    let found = ended
        .strip_suffix([']', '】'])
        .and_then(|text| text.rsplit_once(['[', '【']));
    let Some((before, reference)) = found.filter(|_| pages > 0) else {
        return (point, None);
    };
    let known = |c: char| c.is_ascii_digit() || " -–—,，、~pages.第页".contains(c);
    if !reference.chars().all(known) {
        return (point, None);
    }
    let numbers = reference
        .split(|c: char| !c.is_ascii_digit())
        .filter(|number| !number.is_empty())
        .map(|number| number.parse().unwrap_or(u32::MAX));
    let (first, last) = numbers.fold((u32::MAX, 0), |(first, last), number| {
        (first.min(number), last.max(number))
    });
    let range = PageRange { first, last };
    let valid = 1 <= first && first <= last && last <= pages;
    (before, valid.then_some(range))
}

/// The interface has these two languages.
fn other_language(tag: &str) -> &'static str {
    if primary(tag) == "zh" { "en" } else { "zh-CN" }
}

fn primary(tag: &str) -> String {
    tag.split('-').next().unwrap_or(tag).to_ascii_lowercase()
}

/// `zh` or `en`; every other language is `None`.
fn language_of(text: &str) -> Option<&'static str> {
    let (mut han, mut kana, mut latin, mut other) = (0, 0, 0, 0);
    for c in text.chars().filter(|c| c.is_alphabetic()) {
        match c {
            '\u{3400}'..='\u{9FFF}' | '\u{20000}'..='\u{3FFFF}' => han += 1,
            '\u{3040}'..='\u{30FF}' | '\u{AC00}'..='\u{D7AF}' => kana += 1,
            'a'..='z' | 'A'..='Z' => latin += 1,
            _ => other += 1,
        }
    }
    // A Chinese word has about two characters, an English one about five letters.
    if han > 0 && kana * 10 < han && han * 5 > latin * 2 && han > other {
        return Some("zh");
    }
    if latin == 0 || (han + kana) * 5 > latin || other * 20 > latin {
        return None;
    }
    const COMMON: [&str; 10] = [
        "the", "and", "of", "to", "is", "for", "with", "that", "this", "are",
    ];
    let words = text.split(|c: char| !c.is_alphabetic());
    let (all, common) = words
        .filter(|word| !word.is_empty())
        .fold((0, 0), |sum, word| {
            let common = COMMON.iter().any(|w| w.eq_ignore_ascii_case(word));
            (sum.0 + 1, sum.1 + usize::from(common))
        });
    // Titles and labels have few of these words.
    (common * 20 >= all || (all < 20 && other == 0)).then_some("en")
}

/// Part of a paragraph.
struct Piece<'a> {
    paragraph: usize,
    last: bool,
    text: &'a str,
    /// Numbers and lines need no translation.
    is_text: bool,
}

#[derive(Deserialize)]
struct Translated {
    id: usize,
    level: i64,
    text: String,
}

pub fn translate(job: &Job, item: &ItemRef, target: Option<&str>) -> Result<bool> {
    if let Some(target) = target {
        language(target)?;
    }
    let item = job.item(item)?;
    let mut text = match read(job, &item)? {
        Document::Text(text) => text,
        Document::Picture { picture, pages } => {
            translate_picture(job, Part::Picture(picture), target)?;
            return Ok(pages);
        }
    };
    text.limit(MOST_TRANSLATED);
    let sample: String = text
        .paragraphs
        .iter()
        .flat_map(|paragraph| [&*paragraph.text, " "])
        .flat_map(str::chars)
        .take(20_000)
        .collect();
    let target = match target {
        Some(target) => target,
        None if language_of(&sample) == Some(&primary(&job.language)) => {
            other_language(&job.language)
        }
        None => &job.language,
    };
    translate_text(job, &text, target)?;
    Ok(text.truncated)
}

fn translate_text(job: &Job, text: &Text, target: &str) -> Result<()> {
    const BULLETS: [char; 9] = ['•', '·', '◦', '▪', '●', '○', '■', '–', '-'];
    // The translation can be longer than the original and has to fit in the answer.
    let most = room(job, 1_200);
    let sources: Vec<(bool, &str)> = text
        .paragraphs
        .iter()
        .map(|paragraph| {
            let text = paragraph.text.trim();
            let rest = text.trim_start_matches(BULLETS);
            let bullet = rest.len() < text.len() && rest.starts_with(char::is_whitespace);
            (bullet, if bullet { rest.trim_start() } else { text })
        })
        .filter(|(_, text)| !text.is_empty())
        .collect();
    let mut batches: Vec<Vec<Piece>> = vec![vec![]];
    let mut left = most;
    for (paragraph, (_, text)) in sources.iter().enumerate() {
        let pieces = divide(text, most);
        let count = pieces.len();
        for (index, text) in pieces.into_iter().enumerate() {
            // With what JSON adds.
            let size = tokens(text) + 8;
            if size > left && batches.last().is_some_and(|batch| !batch.is_empty()) {
                batches.push(vec![]);
                left = most;
            }
            left = left.saturating_sub(size);
            if let Some(batch) = batches.last_mut() {
                batch.push(Piece {
                    paragraph,
                    last: index + 1 == count,
                    text,
                    is_text: text.chars().any(char::is_alphabetic),
                });
            }
        }
    }
    let language = language(target)?;
    let between = if ["zh", "ja"].contains(&&*primary(target)) {
        ""
    } else {
        " "
    };
    let mut begun = String::new();
    in_order(
        job,
        job.model.parallel(),
        &batches,
        |batch| {
            let asked: Vec<&str> = batch.iter().filter(|p| p.is_text).map(|p| p.text).collect();
            let mut answers = translate_pieces(job, &language, &asked)?.into_iter();
            let answers = batch.iter().map(|piece| {
                let answer = piece.is_text.then(|| answers.next().flatten()).flatten();
                // What the model left out twice stays as it is, which the reader notices. A
                // gap would go unnoticed, and failing would discard the rest.
                let (level, text) = answer.unwrap_or_else(|| (0, piece.text.to_owned()));
                (piece.paragraph, piece.last, level, text)
            });
            Ok(answers.collect::<Vec<_>>())
        },
        |batch| {
            let mut blocks = vec![];
            for (paragraph, last, level, text) in batch {
                let whole = begun.is_empty() && last;
                if !begun.is_empty() {
                    begun.push_str(between);
                }
                begun.push_str(text.trim());
                if last {
                    let style = match level {
                        _ if sources[paragraph].0 => BlockStyle::ListItem,
                        1..=6 if whole => BlockStyle::Heading { level },
                        _ => BlockStyle::Paragraph,
                    };
                    let text = std::mem::take(&mut begun);
                    blocks.push(TextBlock { style, text });
                }
            }
            if !blocks.is_empty() {
                let target = target.to_owned();
                (job.report)(AiUpdate::Translation { target, blocks });
            }
            Ok(())
        },
    )
}

/// One result for each piece, with the level of a heading or 0. `None` for what the model did
/// not translate, also when asked again.
fn translate_pieces(
    job: &Job,
    language: &str,
    pieces: &[&str],
) -> Result<Vec<Option<(u8, String)>>> {
    let mut results: Vec<Option<(u8, String)>> = vec![None; pieces.len()];
    for _ in 0..2 {
        let missing: Vec<usize> = (0..pieces.len())
            .filter(|&i| results[i].is_none())
            .collect();
        if missing.is_empty() {
            break;
        }
        let data = Data::new();
        let blocks: Vec<_> = missing
            .iter()
            .enumerate()
            .map(|(id, &index)| json!({"id": id, "text": pieces[index]}))
            .collect();
        let system = format!(
            "Translate every block of the document into {language}. Return each block with its \
             id, completely and in natural wording; keep names, numbers, codes and the line \
             breaks inside a block. Set level from 1 to 6 for a block that is a heading of the \
             document, and 0 for every other. A block that already is in that language stays as \
             it is."
        );
        let schema = object(json!({"blocks": list(object(json!({
            "id": {"type": "integer"},
            "level": {"type": "integer"},
            "text": {"type": "string"},
        })))}));
        #[derive(Deserialize)]
        struct Answer {
            blocks: Vec<Translated>,
        }
        let document = data.wrap("document", &json!(blocks).to_string());
        let parts = vec![Part::Text(document)];
        let Some(answer) = ask::<Answer>(job, system + &data.rule(), parts, schema, 4_000)? else {
            // Too long for one answer.
            if missing.len() > 1 {
                for half in missing.chunks(missing.len().div_ceil(2)) {
                    let texts: Vec<_> = half.iter().map(|&index| pieces[index]).collect();
                    let translated = translate_pieces(job, language, &texts)?;
                    for (&index, result) in half.iter().zip(translated) {
                        results[index] = result;
                    }
                }
            }
            break;
        };
        for block in answer.blocks {
            let Some(&index) = missing.get(block.id) else {
                continue;
            };
            if results[index].is_none() && !block.text.trim().is_empty() {
                let level = u8::try_from(block.level).ok().filter(|level| *level <= 6);
                results[index] = Some((level.unwrap_or(0), block.text));
            }
        }
    }
    Ok(results)
}

fn translate_picture(job: &Job, picture: Part, target: Option<&str>) -> Result<()> {
    let first = target.unwrap_or(&job.language);
    let second = target.unwrap_or_else(|| other_language(&job.language));
    let mut system = format!(
        "Translate all text in the picture into {}.",
        language(first)?
    );
    if first != second {
        system.push_str(&format!(
            " If it already is in that language, translate it into {} instead.",
            language(second)?
        ));
    }
    system.push_str(
        " Tell the target you used, and return the text in reading order, one block for each \
         heading, paragraph and list item. Set level from 1 to 6 for headings and 0 for others.",
    );
    #[derive(Deserialize)]
    struct Block {
        level: i64,
        list: bool,
        text: String,
    }
    #[derive(Deserialize)]
    struct Answer {
        target: String,
        blocks: Vec<Block>,
    }
    let schema = object(json!({
        "target": {"type": "string", "enum": if first == second { vec![first] } else { vec![first, second] }},
        "blocks": list(object(json!({
            "level": {"type": "integer"},
            "list": {"type": "boolean"},
            "text": {"type": "string"},
        }))),
    }));
    let system = system + &Data::new().rule();
    let answer =
        ask::<Answer>(job, system, vec![picture], schema, 4_000)?.ok_or(ErrorCode::TooLarge)?;
    let blocks: Vec<_> = answer
        .blocks
        .into_iter()
        .filter(|block| !block.text.trim().is_empty())
        .map(|block| TextBlock {
            style: match block.level {
                _ if block.list => BlockStyle::ListItem,
                level @ 1..=6 => BlockStyle::Heading { level: level as u8 },
                _ => BlockStyle::Paragraph,
            },
            text: block.text.trim().to_owned(),
        })
        .collect();
    if blocks.is_empty() {
        return Err(ErrorCode::Unsupported.into());
    }
    (job.report)(AiUpdate::Translation {
        target: answer.target,
        blocks,
    });
    Ok(())
}

#[derive(Deserialize)]
struct FoundTable {
    page: Option<i64>,
    continues: bool,
    rows: Vec<Vec<String>>,
}

pub fn tables(job: &Job, item: &ItemRef) -> Result<bool> {
    let item = job.item(item)?;
    if item.kind == FileKind::Spreadsheet
        && let Some(truncated) = sheets(job, &item)?
    {
        return Ok(truncated);
    }
    let mut text = match read(job, &item)? {
        Document::Text(text) => text,
        Document::Picture { picture, pages } => {
            let found = find_tables(job, &Data::new(), vec![Part::Picture(picture)])?;
            let page = pages.then_some(1);
            let tables = found.into_iter().filter_map(|t| table(page, t.rows));
            report_tables(job, tables.collect());
            return Ok(pages);
        }
    };
    text.limit(MOST_SEARCHED_FOR_TABLES);
    let parts = chunks(&text.paragraphs, room(job, 2_000));
    // The last table of a part can go on in the next one.
    let mut open: Option<ExtractedTable> = None;
    in_order(
        job,
        job.model.parallel(),
        &parts,
        |part| tables_in(job, part),
        |found| {
            let mut ready = vec![];
            for (index, (table, continues)) in found.into_iter().enumerate() {
                match &mut open {
                    Some(open)
                        if index == 0 && continues && open.rows[0].len() == table.rows[0].len() =>
                    {
                        open.rows.extend(table.rows);
                    }
                    _ => ready.extend(open.replace(table)),
                }
            }
            report_tables(job, ready);
            Ok(())
        },
    )?;
    report_tables(job, open.into_iter().collect());
    Ok(text.truncated)
}

fn report_tables(job: &Job, tables: Vec<ExtractedTable>) {
    if !tables.is_empty() {
        (job.report)(AiUpdate::Tables { tables });
    }
}

/// Every sheet of a workbook is a table already. `None` when it cannot be shown as such.
fn sheets(job: &Job, item: &Item) -> Result<Option<bool>> {
    if !job.may_read(ReadCategory::Contents) {
        return Err(ErrorCode::ConsentRequired.into());
    }
    let params = ItemParams {
        item: item.reference(),
    };
    let preview = job.wait(move |ctx| ctx.call::<GetPreview>(params), || {});
    let sheets = match preview {
        Ok(Preview::Sheet { sheets }) => sheets,
        Ok(_) => return Ok(None),
        Err(error) if error.code == ErrorCode::Unsupported => return Ok(None),
        Err(error) => return Err(error),
    };
    let truncated = sheets.iter().any(|sheet| sheet.truncated);
    let tables = (1..)
        .zip(sheets)
        .filter_map(|(page, sheet)| table(Some(page), sheet.rows));
    report_tables(job, tables.collect());
    Ok(Some(truncated))
}

fn tables_in(job: &Job, part: &[Paragraph]) -> Result<Vec<(ExtractedTable, bool)>> {
    let data = Data::new();
    let document = data.wrap("document", &with_pages(part));
    let found = match find_tables(job, &data, vec![Part::Text(document)]) {
        // The answer was too long: the tables in half of the text make a shorter one.
        Err(error) if error.code == ErrorCode::TooLarge && part.len() > 1 => {
            let (first, second) = part.split_at(part.len() / 2);
            let mut found = tables_in(job, first)?;
            found.extend(tables_in(job, second)?);
            return Ok(found);
        }
        found => found?,
    };
    let on_page = |page: Option<i64>| {
        let page = page.and_then(|page| u32::try_from(page).ok());
        let known = page.filter(|page| part.iter().any(|p| p.page == Some(*page)));
        known.or(part.first().and_then(|p| p.page))
    };
    Ok(found
        .into_iter()
        .filter_map(|t| Some((table(on_page(t.page), t.rows)?, t.continues)))
        .collect())
}

/// Fails with `tooLarge` when they do not fit in an answer.
fn find_tables(job: &Job, data: &Data, parts: Vec<Part>) -> Result<Vec<FoundTable>> {
    #[derive(Deserialize)]
    struct Answer {
        tables: Vec<FoundTable>,
    }
    let system = "Find the tables in the document: values that are arranged in rows and columns, \
                  even if the text has lost the lines between them. Return every table in \
                  reading order with all its rows, the headings of the columns as the first row, \
                  and an empty string for an empty cell. Copy the cells exactly; never \
                  translate, calculate or complete anything. Lists and running text are no \
                  tables. Set page to the number in the line such as [page 3] before the table, \
                  or to null without one, and continues to true when the text begins in the \
                  middle of this table. Return an empty list when there is no table.";
    let schema = object(json!({"tables": list(object(json!({
        "page": {"type": ["integer", "null"]},
        "continues": {"type": "boolean"},
        "rows": list(list(json!({"type": "string"}))),
    })))}));
    let answer = ask::<Answer>(job, system.to_owned() + &data.rule(), parts, schema, 4_000)?;
    Ok(answer.ok_or(ErrorCode::TooLarge)?.tables)
}

/// Fills up short rows and leaves out empty rows and columns at the end. `None` for what is no
/// table.
fn table(page: Option<u32>, rows: Vec<Vec<String>>) -> Option<ExtractedTable> {
    let mut rows: Vec<Vec<String>> = rows
        .into_iter()
        .map(|row| row.iter().map(|cell| cell.trim().to_owned()).collect())
        .collect();
    rows.retain(|row: &Vec<String>| row.iter().any(|cell| !cell.is_empty()));
    let used = |row: &Vec<String>| {
        let last = row.iter().rposition(|cell| !cell.is_empty());
        last.map_or(0, |last| last + 1)
    };
    let width = rows.iter().map(used).max().filter(|width| *width > 1)?;
    for row in &mut rows {
        row.resize(width, String::new());
    }
    Some(ExtractedTable { page, rows })
}

#[cfg(test)]
#[path = "documents_tests.rs"]
mod tests;
