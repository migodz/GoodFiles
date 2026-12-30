//! Searches by description. The index finds candidates, and the model judges them; it never
//! names a file itself, so it can only choose among what the search returned.

use crate::asking::{Data, ask, in_order, language, line, list, object};
use crate::clock::Date;
use crate::interpret::kind_name;
use crate::job::{Item, Job};
use crate::model::{PICTURE_TOKENS, Part, tokens};
use crate::reading::{divide, room};
use gf_contracts::ai::{AiUpdate, FindConditions, FoundItem, ReadCategory};
use gf_contracts::browse::ChineseCollation;
use gf_contracts::library::{FindTagged, GetTags, Tag, TagParams};
use gf_contracts::path::path_from_text;
use gf_contracts::search::{
    CancelSearch, QueryId, Search, SearchFilters, SearchHit, SearchParams, SearchScope, SearchSort,
    TextRange,
};
use gf_contracts::{Empty, ErrorCode, FileKind, ItemRef};
use gf_runtime::Result;
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

const CANDIDATES: usize = 200;
/// Candidates whose contents are looked at; for the others, the name has to do.
const OPENED: usize = 60;
const WORDS: usize = 6;
/// How long the search may look for more after its first answer.
const PATIENCE: Duration = Duration::from_secs(15);

const NAME_LENGTH: usize = 100;
const PASSAGE_TOKENS: usize = 80;
/// Tokens for what else is known about a candidate, and for the beginning of its text.
const ITEM_TOKENS: usize = 100;
const GLIMPSE_TOKENS: usize = 200;

const KINDS: [FileKind; 15] = [
    FileKind::Folder,
    FileKind::Image,
    FileKind::Video,
    FileKind::Audio,
    FileKind::Document,
    FileKind::Spreadsheet,
    FileKind::Presentation,
    FileKind::Pdf,
    FileKind::Text,
    FileKind::Code,
    FileKind::Archive,
    FileKind::Font,
    FileKind::Design,
    FileKind::Application,
    FileKind::Shortcut,
];

pub fn find(
    job: &Job,
    description: &str,
    within: Option<&str>,
    conditions: Option<FindConditions>,
) -> Result<bool> {
    allowed(job, within)?;
    let (title, mut conditions, words) = match conditions {
        Some(conditions) if conditions.about.is_none() => {
            (line(description, 40), conditions, vec![])
        }
        given => {
            let understood = understand(job, description, given.as_ref())?;
            let (title, conditions, words) = understood;
            (title, given.unwrap_or(conditions), words)
        }
    };
    conditions.filters.within = None;
    (job.report)(AiUpdate::Conditions {
        title,
        conditions: conditions.clone(),
    });
    conditions.filters.within = within.map(str::to_owned);
    let mut candidates = Candidates::new(job, &conditions.without_tags)?;
    candidates.search(&words, &conditions.filters, true)?;
    let hits = candidates.best()?;
    judge(job, hits, conditions.about.as_deref(), true)?;
    Ok(false)
}

pub fn similar(job: &Job, item: &ItemRef, within: Option<&str>) -> Result<bool> {
    allowed(job, within)?;
    let item = job.item(item)?;
    let (about, words) = describe(job, &item)?;
    let mut candidates = Candidates::new(job, &[])?;
    candidates.leave_out(&item);
    let mut filters = SearchFilters {
        within: within.map(str::to_owned),
        ..SearchFilters::default()
    };
    // A picture resembles pictures; a text can be in any kind of document.
    let visual = matches!(
        item.kind,
        FileKind::Image | FileKind::Video | FileKind::Audio
    );
    if visual {
        filters.kinds = vec![item.kind];
    }
    candidates.search(&words, &filters, false)?;
    if !visual {
        filters.kinds = vec![item.kind];
    }
    candidates.recent(&filters)?;
    let mut hits = candidates.best()?;
    hits.retain(|hit| hit.kind != FileKind::Folder);
    judge(job, hits, Some(&about), false)?;
    Ok(false)
}

/// Everything here shows names to the model.
fn allowed(job: &Job, within: Option<&str>) -> Result<()> {
    if !job.may_read(ReadCategory::Names) {
        return Err(ErrorCode::ConsentRequired.into());
    }
    if let Some(within) = within {
        job.closed.check(&path_from_text(within))?;
    }
    Ok(())
}

/// Turns the description into a title, conditions and words to search for.
fn understand(
    job: &Job,
    description: &str,
    given: Option<&FindConditions>,
) -> Result<(String, FindConditions, Vec<String>)> {
    #[derive(Deserialize)]
    struct Answer {
        title: String,
        kinds: Vec<String>,
        extensions: Vec<String>,
        modified_after: Option<String>,
        modified_before: Option<String>,
        min_megabytes: Option<f64>,
        max_megabytes: Option<f64>,
        tags: Vec<String>,
        without_tags: Vec<String>,
        about: Option<String>,
        words: Vec<String>,
    }
    let tags = job.wait(|ctx| ctx.call::<GetTags>(Empty {}), || {})?.tags;
    let data = Data::new();
    let today = Date::today();
    let system = format!(
        "The user of a file manager describes files they are looking for. Turn the description \
         into conditions. Set only what it says or clearly implies, and leave the other lists \
         empty and the other values null.\n\
         title: the description in a few words, in {language}.\n\
         kinds, extensions: types of files; extensions without the dot, only if they are named.\n\
         modified_after, modified_before: first and last day of the period, as YYYY-MM-DD. Today \
         is {weekday}, {today}.\n\
         min_megabytes, max_megabytes: limits of the size.\n\
         tags, without_tags: tags that the files have or must not have, exactly as in the list \
         of tags. Use a tag only if the description speaks of tags or of a state that is one.\n\
         about: what the files are about or show, in a few words in {language}; null if the \
         other conditions say everything.\n\
         words: up to {WORDS} single words or short names that probably occur in the names or \
         texts of these files, the most telling ones first, in the languages that the files may \
         have; empty if about is null.",
        language = language(&job.language)?,
        weekday = today.weekday(),
    );
    let schema = object(json!({
        "title": {"type": "string"},
        "kinds": list(json!({"type": "string", "enum": KINDS.map(kind_name)})),
        "extensions": strings(),
        "modified_after": {"type": ["string", "null"]},
        "modified_before": {"type": ["string", "null"]},
        "min_megabytes": {"type": ["number", "null"]},
        "max_megabytes": {"type": ["number", "null"]},
        "tags": strings(),
        "without_tags": strings(),
        "about": {"type": ["string", "null"]},
        "words": strings(),
    }));
    let names: Vec<_> = tags
        .iter()
        .take(300)
        .map(|tag| line(&tag.name, 60))
        .collect();
    let mut request = format!("The user looks for: {description}");
    if let Some(about) = given.and_then(|given| given.about.as_ref()) {
        request.push_str(&format!("\nThe files have to be about: {about}"));
    }
    let parts = vec![
        Part::Text(data.wrap("tags", &json!(names).to_string())),
        Part::Text(request),
    ];
    let answer = ask::<Answer>(job, system + &data.rule(), parts, schema, 1_000)?
        .ok_or(ErrorCode::Internal)?;

    let day = |text: Option<String>| text.as_deref().and_then(Date::parse);
    let bytes = |megabytes: Option<f64>| {
        let valid = megabytes.filter(|size| size.is_finite() && *size > 0.0);
        valid.map(|size| (size * 1_048_576.0).round())
    };
    let about = answer.about.map(|about| line(&about, 100));
    let conditions = FindConditions {
        filters: SearchFilters {
            within: None,
            kinds: KINDS
                .into_iter()
                .filter(|kind| answer.kinds.iter().any(|name| name == kind_name(*kind)))
                .collect(),
            extensions: extensions(&answer.extensions),
            tags: known_tags(&answer.tags, &tags),
            modified_after_ms: day(answer.modified_after).map(Date::start),
            modified_before_ms: day(answer.modified_before).map(|day| day.next().start()),
            min_bytes: bytes(answer.min_megabytes),
            max_bytes: bytes(answer.max_megabytes),
        },
        without_tags: known_tags(&answer.without_tags, &tags),
        about: about.filter(|about| !about.is_empty()),
    };
    let title = Some(line(&answer.title, 40)).filter(|title| !title.is_empty());
    Ok((
        title.unwrap_or_else(|| line(description, 40)),
        conditions,
        usable_words(answer.words),
    ))
}

fn strings() -> Value {
    list(json!({"type": "string"}))
}

fn extensions(written: &[String]) -> Vec<String> {
    let clean = |text: &String| text.trim().trim_start_matches(['*', '.']).to_lowercase();
    let mut all: Vec<_> = written
        .iter()
        .map(clean)
        .filter(|text| (1..=15).contains(&text.len()) && text.chars().all(char::is_alphanumeric))
        .collect();
    all.dedup();
    all
}

/// Identifiers of the tags with these names. A name that no tag has is left out.
fn known_tags(names: &[String], tags: &[Tag]) -> Vec<String> {
    let named = |tag: &&Tag| {
        let name = line(&tag.name, 60).to_lowercase();
        names.iter().any(|n| n.trim().to_lowercase() == name)
    };
    tags.iter()
        .filter(named)
        .map(|tag| tag.id.clone())
        .collect()
}

fn usable_words(words: Vec<String>) -> Vec<String> {
    let mut usable: Vec<String> = vec![];
    for word in words {
        let word = line(&word, 40);
        if !word.is_empty() && !usable.contains(&word) && usable.len() < WORDS {
            usable.push(word);
        }
    }
    usable
}

/// What the item is about, and words to search for.
fn describe(job: &Job, item: &Item) -> Result<(String, Vec<String>)> {
    #[derive(Deserialize)]
    struct Answer {
        about: String,
        words: Vec<String>,
    }
    let picture = match item.kind {
        FileKind::Folder => return Err(ErrorCode::Unsupported.into()),
        // The name of a photo says nothing, so there is no way around looking at it.
        FileKind::Image => Some(Part::Picture(job.picture(item)?)),
        _ => None,
    };
    let seen = match picture {
        Some(picture) => Some(picture),
        None => readable(job.glimpse(item, room(job, 3_000)))?,
    };
    let data = Data::new();
    let system = format!(
        "Someone looks for files that resemble one file. Say what is characteristic of it.\n\
         about: subject, purpose and kind of the file in one short sentence in {}, so that \
         others can be compared with it; no single numbers or dates.\n\
         words: up to {WORDS} single words or short names that probably occur in the names or \
         texts of similar files, the most telling ones first, in the language of the file.",
        language(&job.language)?
    );
    let schema = object(json!({"about": {"type": "string"}, "words": strings()}));
    let known = json!({"name": line(&item.name, 150), "kind": kind_name(item.kind)});
    let mut parts = vec![Part::Text(data.wrap("file", &known.to_string()))];
    match seen {
        Some(Part::Text(text)) => parts.push(Part::Text(data.wrap("beginning", &text))),
        picture => parts.extend(picture),
    }
    let answer = ask::<Answer>(job, system + &data.rule(), parts, schema, 600)?
        .ok_or(ErrorCode::Internal)?;
    Ok((line(&answer.about, 300), usable_words(answer.words)))
}

/// One file that cannot be read must not end a search.
fn readable(seen: Result<Option<Part>>) -> Result<Option<Part>> {
    match seen {
        Err(error) if error.code != ErrorCode::Cancelled => Ok(None),
        seen => seen,
    }
}

/// What the searches of one task found, without what may not be shown.
struct Candidates<'a> {
    job: &'a Job<'a>,
    session: u32,
    number: u32,
    found: Vec<(f64, SearchHit)>,
    places: HashMap<String, usize>,
    left_out: HashSet<String>,
}

impl<'a> Candidates<'a> {
    fn new(job: &'a Job<'a>, without_tags: &[String]) -> Result<Self> {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let mut left_out = HashSet::new();
        for tag in without_tags {
            let params = TagParams { tag: tag.clone() };
            let tagged = job.wait(move |ctx| ctx.call::<FindTagged>(params), || {})?;
            left_out.extend(tagged.items.iter().map(|item| item.path.to_lowercase()));
        }
        Ok(Self {
            job,
            // Others count from 1,000.
            session: (1 << 30) | NEXT.fetch_add(1, Ordering::Relaxed),
            number: 0,
            found: vec![],
            places: HashMap::new(),
            left_out,
        })
    }

    fn leave_out(&mut self, item: &Item) {
        let mut paths = vec![item.path.clone()];
        paths.extend(gf_access::real(&item.path));
        let written = paths.iter().map(gf_contracts::path::path_text);
        self.left_out
            .extend(written.map(|path| path.to_lowercase()));
    }

    /// Finds the words in names and, as far as allowed, in contents. `everything`: also what
    /// only meets the filters, if they say anything.
    fn search(
        &mut self,
        words: &[String],
        filters: &SearchFilters,
        everything: bool,
    ) -> Result<()> {
        for word in words {
            self.add(word, SearchScope::Names, filters, 1.0)?;
            if self.job.may_read(ReadCategory::Contents) {
                self.add(word, SearchScope::Contents, filters, 1.2)?;
            }
        }
        let limited = filters.within.is_some()
            || !filters.kinds.is_empty()
            || !filters.extensions.is_empty()
            || !filters.tags.is_empty()
            || filters.modified_after_ms.is_some()
            || filters.modified_before_ms.is_some()
            || filters.min_bytes.is_some()
            || filters.max_bytes.is_some();
        // Names such as IMG_1234 contain none of the words.
        if everything && (limited || self.found.is_empty()) {
            self.recent(filters)?;
        }
        Ok(())
    }

    fn recent(&mut self, filters: &SearchFilters) -> Result<()> {
        self.add("", SearchScope::Names, filters, 0.4)
    }

    fn add(
        &mut self,
        text: &str,
        scope: SearchScope,
        filters: &SearchFilters,
        weight: f64,
    ) -> Result<()> {
        for (index, hit) in self.query(text, scope, filters)?.into_iter().enumerate() {
            let path = hit.path.to_lowercase();
            if self.left_out.contains(&path) || self.job.closed.contain(&path_from_text(&hit.path))
            {
                continue;
            }
            let score = weight / (10.0 + index as f64);
            match self.places.get(&path) {
                Some(&at) => {
                    let (sum, known) = &mut self.found[at];
                    *sum += score;
                    if known.excerpt.is_none() && hit.excerpt.is_some() {
                        *known = hit;
                    }
                }
                None => {
                    self.places.insert(path, self.found.len());
                    self.found.push((score, hit));
                }
            }
        }
        Ok(())
    }

    /// Asks again while the search still looks for more, less and less often.
    fn query(
        &mut self,
        text: &str,
        scope: SearchScope,
        filters: &SearchFilters,
    ) -> Result<Vec<SearchHit>> {
        let begun = Instant::now();
        let mut pause = Duration::from_millis(300);
        let mut most = vec![];
        loop {
            self.number += 1;
            let id = QueryId {
                session: self.session,
                number: self.number,
            };
            let params = SearchParams {
                id,
                text: text.to_owned(),
                scope,
                filters: filters.clone(),
                sort: if text.is_empty() {
                    SearchSort::Modified
                } else {
                    SearchSort::Relevance
                },
                descending: true,
                collation: ChineseCollation::Pinyin,
                offset: 0,
                limit: CANDIDATES as u32,
            };
            let stop = || {
                let _ = self.job.ctx.call::<CancelSearch>(id);
            };
            let results = self.job.wait(move |ctx| ctx.call::<Search>(params), stop)?;
            // A search that begins anew can have found less than the one before.
            if results.hits.len() >= most.len() {
                most = results.hits;
            }
            if !results.more || most.len() >= CANDIDATES || begun.elapsed() > PATIENCE {
                if results.more {
                    stop();
                }
                return Ok(most);
            }
            self.job.wait(
                move |_| {
                    std::thread::sleep(pause);
                    Ok(())
                },
                stop,
            )?;
            pause *= 2;
        }
    }

    /// The most promising ones that still exist and are not closed, wherever a link leads.
    fn best(mut self) -> Result<Vec<SearchHit>> {
        self.found.sort_by(|a, b| b.0.total_cmp(&a.0));
        self.found.truncate(CANDIDATES);
        let closed = self.job.closed.clone();
        let refused = [ErrorCode::Excluded, ErrorCode::NotFound];
        let open = move |hit: &SearchHit| match closed.check(&path_from_text(&hit.path)) {
            Ok(_) => true,
            Err(error) => !refused.contains(&error.code),
        };
        let hits = self.found.into_iter().map(|(_, hit)| hit);
        let hits: Vec<_> = hits.collect();
        // A drive can take long to answer.
        self.job
            .wait(move |_| Ok(hits.into_iter().filter(open).collect()), || {})
    }
}

#[derive(Deserialize)]
struct Verdict {
    id: usize,
    #[serde(rename = "match")]
    fit: String,
    reason: String,
    emphasis: Option<String>,
}

/// Reports what fits, the best first. Without `about`, everything fits and gets a description.
fn judge(job: &Job, hits: Vec<SearchHit>, about: Option<&str>, tell_about: bool) -> Result<()> {
    let tell = about.filter(|_| tell_about);
    let mut found: Vec<Option<(u8, FoundItem)>> = hits
        .iter()
        .map(|hit| {
            about
                .is_none()
                .then(|| (0, as_found(hit, String::new(), vec![], None)))
        })
        .collect();
    let report = |found: &[Option<(u8, FoundItem)>]| {
        let mut items: Vec<_> = found.iter().flatten().collect();
        items.sort_by_key(|(fit, _)| *fit);
        let items = items.into_iter().map(|(_, item)| item.clone()).collect();
        (job.report)(AiUpdate::Found { items });
    };
    report(&found);
    let judged = if about.is_some() {
        hits.len()
    } else {
        hits.len().min(OPENED)
    };
    let batches = batches(job, &hits[..judged]);
    let mut done = 0;
    in_order(
        job,
        &batches,
        |batch| Ok((batch.len(), verdicts(job, batch, about)?)),
        |(count, verdicts)| {
            for (index, verdict) in verdicts {
                let hit = &hits[index];
                let reason = line(&verdict.reason, 200);
                let highlights = verdict
                    .emphasis
                    .and_then(|words| range_of(&reason, words.trim()))
                    .into_iter()
                    .collect();
                let fit = u8::from(verdict.fit != "strong" && about.is_some());
                let about = tell.map(|_| reason.clone());
                found[index] = Some((fit, as_found(hit, reason, highlights, about)));
            }
            done += count;
            (job.report)(AiUpdate::Reading {
                done: done as u32,
                total: judged as u32,
            });
            report(&found);
            Ok(())
        },
    )
}

fn as_found(
    hit: &SearchHit,
    reason: String,
    highlights: Vec<TextRange>,
    about: Option<String>,
) -> FoundItem {
    FoundItem {
        page: hit
            .excerpt
            .as_ref()
            .and_then(|excerpt| excerpt.page)
            .filter(|_| about.is_some()),
        hit: hit.clone(),
        reason,
        highlights,
        about,
    }
}

/// Where the words are, in UTF-16 units.
fn range_of(text: &str, words: &str) -> Option<TextRange> {
    let at = text.find(words).filter(|_| !words.is_empty())?;
    let units = |text: &str| text.encode_utf16().count() as u32;
    let start = units(&text[..at]);
    Some(TextRange {
        start,
        end: start + units(words),
    })
}

type Batch<'a> = Vec<(usize, &'a SearchHit)>;

/// Candidates that fit in one prompt with everything that is shown of them.
fn batches<'a>(job: &Job, hits: &'a [SearchHit]) -> Vec<Batch<'a>> {
    let room = room(job, 12_000);
    let mut batches: Vec<Batch> = vec![];
    let mut left = 0;
    for (index, hit) in hits.iter().enumerate() {
        let seen = match hit.kind {
            _ if index >= OPENED => 0,
            FileKind::Image | FileKind::Video | FileKind::Design
                if job.may_read(ReadCategory::Images) =>
            {
                PICTURE_TOKENS + 20
            }
            _ => GLIMPSE_TOKENS,
        };
        let passage = hit.excerpt.as_ref().map_or(0, |_| PASSAGE_TOKENS);
        let size = ITEM_TOKENS + tokens(&hit.name).min(NAME_LENGTH) + passage + seen;
        match batches
            .last_mut()
            .filter(|batch| size <= left && batch.len() < 20)
        {
            Some(batch) => batch.push((index, hit)),
            None => {
                batches.push(vec![(index, hit)]);
                left = room;
            }
        }
        left = left.saturating_sub(size);
    }
    batches
}

/// With the positions in all candidates.
fn verdicts(
    job: &Job,
    batch: &[(usize, &SearchHit)],
    about: Option<&str>,
) -> Result<Vec<(usize, Verdict)>> {
    let mut shown = vec![];
    let mut pictures = vec![];
    for (id, (index, hit)) in batch.iter().enumerate() {
        let path = path_from_text(&hit.path);
        let folder = path.parent().and_then(|folder| folder.file_name());
        let mut known = json!({
            "id": id,
            "name": line(&hit.name, NAME_LENGTH),
            "kind": kind_name(hit.kind),
            "folder": folder.map(|name| line(&name.to_string_lossy(), 40)),
            "bytes": hit.size,
            "modified": hit.modified_ms.map(|time| Date::of(time).to_string()),
        });
        if let Some(excerpt) = hit
            .excerpt
            .as_ref()
            .filter(|_| job.may_read(ReadCategory::Contents))
        {
            known["passage"] = json!(shorten(&excerpt.text, PASSAGE_TOKENS));
        }
        if *index < OPENED && hit.kind != FileKind::Folder {
            let reference = ItemRef::Path {
                path: hit.path.clone(),
            };
            let seen = job.item(&reference);
            let seen = seen.and_then(|item| job.glimpse(&item, GLIMPSE_TOKENS));
            match readable(seen)? {
                Some(Part::Text(text)) => known["beginning"] = json!(text),
                Some(picture) => pictures.push((id, picture)),
                None => {}
            }
        }
        shown.push(known);
    }
    let data = Data::new();
    let task = match about {
        Some(_) => {
            "You get files that a search found, and what the user looks for. Return only the \
             files that fit: strong if the file clearly is what the user looks for, partial if \
             it only touches it or is hard to judge from what you see. Leave out all others; \
             most of them may not fit."
        }
        None => "You get files that a search found. Return every file, with strong as match.",
    };
    let system = format!(
        "{task}\n\
         reason: what in the file {what}, in one short phrase in {language}. Say what you see \
         in the data and nothing else, without the name of the file.\n\
         emphasis: the few words of the reason that matter most, copied exactly from it, or \
         null.",
        what = if about.is_some() {
            "fits"
        } else {
            "is to be found"
        },
        language = language(&job.language)?,
    );
    let schema = object(json!({"files": list(object(json!({
        "id": {"type": "integer"},
        "match": {"type": "string", "enum": ["strong", "partial"]},
        "reason": {"type": "string"},
        "emphasis": {"type": ["string", "null"]},
    })))}));
    let mut parts = vec![Part::Text(data.wrap("files", &json!(shown).to_string()))];
    for (id, picture) in pictures {
        parts.push(Part::Text(format!("Picture of the file with id {id}:")));
        parts.push(picture);
    }
    if let Some(about) = about {
        // What a file is about was written by the model from that file.
        parts.push(Part::Text(data.wrap("wanted", about)));
    }
    #[derive(Deserialize)]
    struct Answer {
        files: Vec<Verdict>,
    }
    let Some(answer) = ask::<Answer>(job, system + &data.rule(), parts, schema, 2_000)? else {
        // Too long for one answer.
        let (first, second) = batch.split_at(batch.len() / 2);
        if first.is_empty() {
            return Ok(vec![]);
        }
        let mut all = verdicts(job, first, about)?;
        all.extend(verdicts(job, second, about)?);
        return Ok(all);
    };
    let mut seen = HashSet::new();
    let files = answer.files.into_iter();
    Ok(files
        .filter(|verdict| seen.insert(verdict.id))
        .filter_map(|verdict| Some((batch.get(verdict.id)?.0, verdict)))
        .collect())
}

fn shorten(text: &str, longest: usize) -> &str {
    divide(text, longest).first().copied().unwrap_or_default()
}

#[cfg(test)]
#[path = "find_tests.rs"]
mod tests;
