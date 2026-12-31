//! Summary, translation and tables of one document.

use crate::asking::{Data, ask, in_order, language, line, list, object, position};
use crate::job::{Item, Job};
use crate::model::{Part, Prompt, tokens};
use crate::reading::{Text, chunks, divide, read, room, with_pages};
use gf_contracts::ai::{
    AiUpdate, BlockStyle, ExtractedTable, PageRange, ReadCategory, SummaryPoint, TextBlock,
};
use gf_contracts::media::{GetPreview, ItemParams, Paragraph, Preview};
use gf_contracts::{ErrorCode, FileKind, ItemRef};
use gf_runtime::Result;
use serde::Deserialize;
use serde_json::json;
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use std::time::{Duration, Instant};

/// How much of a document is searched for tables, as [`Text::limit`] counts it: 60,000 Chinese
/// characters or 180,000 letters and digits. More is not worth the cost; [`Questions`] limits
/// the time. What is left out is reported.
const MOST: usize = 60_000;
/// Numbers alone are not translated.
const MOST_TRANSLATED: usize = 2 * MOST;
/// The answers are short.
const MOST_SUMMARISED: usize = 7 * MOST;

/// What one task may still ask, counting the parts that are asked again or in halves.
///
/// The user waits for the questions and not for the characters. Without a graphics card, the
/// model on this computer can need a minute for one, so 60 already are up to an hour. That is
/// enough for a summary of 250,000 Chinese characters and for the tables in 60,000. A service
/// is faster and answers several at the same time.
struct Questions(AtomicUsize);

impl Questions {
    fn new(job: &Job) -> Self {
        let one_by_one = job.model.parallel() == 1;
        Self(AtomicUsize::new(if one_by_one { 60 } else { 150 }))
    }

    /// False when there is none left.
    fn take(&self) -> bool {
        let left = |left: usize| left.checked_sub(1);
        self.0.try_update(Relaxed, Relaxed, left).is_ok()
    }

    fn left(&self) -> usize {
        self.0.load(Relaxed)
    }
}

const REPORT_EVERY: Duration = Duration::from_millis(100);

pub fn summarise(job: &Job, item: &ItemRef) -> Result<bool> {
    let item = job.item(item)?;
    let language = language(&job.language)?;
    let mut text = read(job, &item)?;
    text.limit(MOST_SUMMARISED);
    let room = room(job, usize::MAX);
    let mut parts = chunks(&text.paragraphs, room);
    let questions = Questions::new(job);
    let mut left_out = text.truncated;
    // Each round makes the text several times shorter.
    for _ in 0..4 {
        // A sixth is for the notes on notes, and the last question for the summary.
        let left = questions.left();
        let most = (left - left.div_ceil(6)).max(1);
        left_out |= parts.len() > most;
        parts.truncate(most);
        if parts.len() < 2 {
            break;
        }
        let mut notes = vec![];
        in_order(
            job,
            job.model.parallel(),
            &parts,
            |job, part| {
                questions.take();
                note(job, &language, part, text.pages > 0)
            },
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
    Ok(left_out || parts.len() > 1)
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
    let answer = job.ask(&prompt, &mut |_| {})?;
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
    let answer = job.ask(&prompt, &mut |piece| {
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

/// Takes references such as `[3-5]` off the end. Pages that the document does not have are
/// dropped.
fn split_pages(point: &str, pages: u32) -> (&str, Option<PageRange>) {
    let mut rest = point.trim_end();
    let mut all: Option<PageRange> = None;
    while let Some((before, found)) = split_reference(rest).filter(|_| pages > 0) {
        rest = before;
        if 1 <= found.first && found.first <= found.last && found.last <= pages {
            all = Some(all.map_or(found, |all| PageRange {
                first: all.first.min(found.first),
                last: all.last.max(found.last),
            }));
        }
    }
    (rest, all)
}

/// What is before the last reference, and its pages.
fn split_reference(point: &str) -> Option<(&str, PageRange)> {
    let ended = point.trim_end_matches([' ', '.', '。', ',', '，', '、']);
    let (before, reference) = ended.strip_suffix([']', '】'])?.rsplit_once(['[', '【'])?;
    let known = |c: char| c.is_ascii_digit() || " -–—,，、~pages.第页".contains(c);
    if !reference.chars().all(known) || !reference.contains(|c: char| c.is_ascii_digit()) {
        return None;
    }
    let numbers = reference
        .split(|c: char| !c.is_ascii_digit())
        .filter(|number| !number.is_empty())
        .map(|number| number.parse().unwrap_or(u32::MAX));
    let (first, last) = numbers.fold((u32::MAX, 0), |(first, last), number| {
        (first.min(number), last.max(number))
    });
    Some((before, PageRange { first, last }))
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
    #[serde(deserialize_with = "position")]
    id: Option<usize>,
    level: i64,
    text: String,
}

pub fn translate(job: &Job, item: &ItemRef, target: Option<&str>) -> Result<bool> {
    if let Some(target) = target {
        language(target)?;
    }
    let item = job.item(item)?;
    let mut text = read(job, &item)?;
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
    let whole = translate_text(job, &text, target)?;
    Ok(text.truncated || !whole)
}

/// Whether there were enough questions for all of it.
fn translate_text(job: &Job, text: &Text, target: &str) -> Result<bool> {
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
    let questions = Questions::new(job);
    let mut whole = true;
    let report = |blocks: Vec<TextBlock>| {
        if !blocks.is_empty() {
            let target = target.to_owned();
            (job.report)(AiUpdate::Translation { target, blocks });
        }
    };
    let list_item = |paragraph: usize| sources[paragraph].0;
    let mut current = 0;
    in_order(
        job,
        job.model.parallel(),
        &batches,
        |job, batch| {
            let asked: Vec<&str> = batch.iter().filter(|p| p.is_text).map(|p| p.text).collect();
            let Some(answers) = translate_pieces(job, &questions, &language, &asked)? else {
                return Ok(None);
            };
            let mut answers = answers.into_iter();
            let answers = batch.iter().map(|piece| {
                let answer = piece.is_text.then(|| answers.next().flatten()).flatten();
                // What the model left out twice stays as it is, which the reader notices. A
                // gap would go unnoticed, and failing would discard the rest.
                let (level, text) = answer.unwrap_or_else(|| (0, piece.text.to_owned()));
                (piece.paragraph, piece.last, level, text)
            });
            Ok(Some(answers.collect::<Vec<_>>()))
        },
        |batch| {
            // What comes after a gap is left out too.
            let Some(batch) = batch.filter(|_| whole) else {
                whole = false;
                return Ok(());
            };
            let mut blocks = vec![];
            for (paragraph, last, level, text) in batch {
                let whole = begun.is_empty() && last;
                if !begun.is_empty() {
                    begun.push_str(between);
                }
                begun.push_str(text.trim());
                current = paragraph;
                if last {
                    let style = match level {
                        _ if list_item(paragraph) => BlockStyle::ListItem,
                        1..=6 if whole => BlockStyle::Heading { level },
                        _ => BlockStyle::Paragraph,
                    };
                    let text = std::mem::take(&mut begun);
                    blocks.push(TextBlock { style, text });
                }
            }
            report(blocks);
            Ok(())
        },
    )?;
    if !begun.is_empty() {
        let style = match list_item(current) {
            true => BlockStyle::ListItem,
            false => BlockStyle::Paragraph,
        };
        report(vec![TextBlock { style, text: begun }]);
    }
    Ok(whole)
}

/// A translation with the level of a heading or 0.
type Block = Option<(u8, String)>;

/// One result for each piece. `None` for what the model did
/// not translate, also when asked again. Nothing at all when there are not enough questions.
fn translate_pieces(
    job: &Job,
    questions: &Questions,
    language: &str,
    pieces: &[&str],
) -> Result<Option<Vec<Block>>> {
    let mut results: Vec<Block> = vec![None; pieces.len()];
    for again in [false, true] {
        let missing: Vec<usize> = (0..pieces.len())
            .filter(|&i| results[i].is_none())
            .collect();
        if missing.is_empty() {
            break;
        }
        if !questions.take() {
            if again {
                break;
            }
            return Ok(None);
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
                    let Some(translated) = translate_pieces(job, questions, language, &texts)?
                    else {
                        return Ok(None);
                    };
                    for (&index, result) in half.iter().zip(translated) {
                        results[index] = result;
                    }
                }
            }
            break;
        };
        for block in answer.blocks {
            let Some(&index) = block.id.and_then(|id| missing.get(id)) else {
                continue;
            };
            if results[index].is_none() && !block.text.trim().is_empty() {
                let level = u8::try_from(block.level).ok().filter(|level| *level <= 6);
                results[index] = Some((level.unwrap_or(0), block.text));
            }
        }
    }
    Ok(Some(results))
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
    let mut text = read(job, &item)?;
    text.limit(MOST);
    let parts = chunks(&text.paragraphs, room(job, 2_000));
    let questions = Questions::new(job);
    let mut found = Tables::default();
    in_order(
        job,
        job.model.parallel(),
        &parts,
        |job, part| tables_in(job, &questions, part),
        |more| {
            found.append(more);
            let complete = found.all.len().saturating_sub(1);
            report_tables(job, found.all.drain(..complete));
            Ok(())
        },
    )?;
    report_tables(job, found.all);
    Ok(text.truncated || found.ended)
}

/// Tables in one part of a document or in several that follow each other.
#[derive(Default)]
struct Tables {
    all: Vec<ExtractedTable>,
    /// The first one began before this part.
    continues: bool,
    /// The last one can go on in the next part.
    open: bool,
    /// There were not enough questions. What comes later is left out, so that there is no gap.
    ended: bool,
}

impl Tables {
    /// Adds those of the next part.
    fn append(&mut self, more: Tables) {
        if self.ended {
            return;
        }
        self.ended = more.ended;
        let mut tables = more.all.into_iter();
        if self.open
            && more.continues
            && let Some(open) = self.all.last_mut()
            && let Some(rest) = tables.next()
        {
            open.rows.extend(rest.rows);
            // Either part can lack the last columns, when nothing is in them there.
            let width = open.rows.iter().map(Vec::len).max().unwrap_or(0);
            for row in &mut open.rows {
                row.resize(width, String::new());
            }
        }
        self.all.extend(tables);
        self.open = more.open;
    }
}

fn report_tables(job: &Job, tables: impl IntoIterator<Item = ExtractedTable>) {
    // Text in one column is no table.
    let wide = |table: &ExtractedTable| table.rows[0].len() > 1;
    let tables: Vec<_> = tables.into_iter().filter(wide).collect();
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
    report_tables(job, tables);
    Ok(Some(truncated))
}

fn tables_in(job: &Job, questions: &Questions, part: &[Paragraph]) -> Result<Tables> {
    if !questions.take() {
        return Ok(Tables {
            ended: true,
            ..Tables::default()
        });
    }
    let data = Data::new();
    let document = data.wrap("document", &with_pages(part));
    let found = match find_tables(job, &data, document) {
        // The answer was too long: the tables in half of the text make a shorter one.
        Err(error) if error.code == ErrorCode::TooLarge && part.len() > 1 => {
            let (first, second) = part.split_at(part.len() / 2);
            let mut found = tables_in(job, questions, first)?;
            found.append(tables_in(job, questions, second)?);
            return Ok(found);
        }
        found => found?,
    };
    let on_page = |page: Option<i64>| {
        let page = page.and_then(|page| u32::try_from(page).ok());
        let known = page.filter(|page| part.iter().any(|p| p.page == Some(*page)));
        known.or(part.first().and_then(|p| p.page))
    };
    let tables = found.into_iter();
    let (continues, all): (Vec<_>, Vec<_>) = tables
        .filter_map(|found| Some((found.continues, table(on_page(found.page), found.rows)?)))
        .unzip();
    Ok(Tables {
        continues: continues.first() == Some(&true),
        open: !all.is_empty(),
        all,
        ended: false,
    })
}

/// Fails with `tooLarge` when they do not fit in an answer.
fn find_tables(job: &Job, data: &Data, document: String) -> Result<Vec<FoundTable>> {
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
    let system = system.to_owned() + &data.rule();
    let parts = vec![Part::Text(document)];
    let answer = ask::<Answer>(job, system, parts, schema, 4_000)?;
    Ok(answer.ok_or(ErrorCode::TooLarge)?.tables)
}

/// Fills up short rows and leaves out empty rows and columns at the end. `None` when nothing is
/// left.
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
    let width = rows.iter().map(used).max()?;
    for row in &mut rows {
        row.resize(width, String::new());
    }
    Some(ExtractedTable { page, rows })
}

#[cfg(test)]
#[path = "documents_tests.rs"]
mod tests;
