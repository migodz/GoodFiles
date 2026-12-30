//! Searching and reading for an application.

use crate::lock;
use crate::reach::Reach;
use crate::words::{kind, reason, time};
use gf_contracts::browse::ChineseCollation;
use gf_contracts::media::{
    CancelExtraction, ExtractText, ExtractTextParams, Extraction, GetProperties, ItemParams,
    PropertyValue,
};
use gf_contracts::path::path_text;
use gf_contracts::search::{
    CancelSearch, MatchMethod, QueryId, Search, SearchFilters, SearchHit, SearchParams,
    SearchResults, SearchScope, SearchSort,
};
use gf_contracts::{ErrorCode, ErrorInfo, FileKind, ItemRef};
use gf_mcp_server::tools::{ReadPreview, SearchFiles, USUALLY_FOUND};
use gf_runtime::{CancelToken, Context, Result};
use serde_json::{Map, Value, json};
use std::collections::{HashMap, HashSet};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};

type Answer = std::result::Result<Value, String>;

const TICK: Duration = Duration::from_millis(50);
/// How long folders outside the index are looked through.
const LONGEST_SEARCH: Duration = Duration::from_secs(20);
/// Characters in one answer.
const PAGE: usize = 20_000;

/// A number that no other module uses for its work at the same time.
fn number() -> u32 {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    // `search` and `media` leave the choice to those who ask; `ai` counts from the middle.
    0x4D00_0000 | (NEXT.fetch_add(1, Ordering::Relaxed) & 0x00FF_FFFF)
}

/// Calls another module. After `cancel` it repeats `stop` until the module has ended: only then
/// can the application begin something else in its place.
fn ask<T: Send + 'static>(
    ctx: &Context,
    cancel: &CancelToken,
    call: impl FnOnce(&Context) -> Result<T> + Send + 'static,
    stop: impl Fn(),
) -> Result<T> {
    let (answer, answered) = mpsc::channel();
    let ctx = ctx.clone();
    std::thread::Builder::new()
        .name("mcp-ask".into())
        .spawn(move || {
            let _ = answer.send(call(&ctx));
        })
        .map_err(|_| ErrorCode::OutOfMemory)?;
    loop {
        match answered.recv_timeout(TICK) {
            Err(RecvTimeoutError::Timeout) if cancel.is_cancelled() => stop(),
            Err(RecvTimeoutError::Timeout) => {}
            _ if cancel.is_cancelled() => return Err(ErrorCode::Cancelled.into()),
            Ok(answer) => return answer,
            Err(RecvTimeoutError::Disconnected) => return Err(ErrorCode::Internal.into()),
        }
    }
}

pub fn search(
    searches: &Searches,
    ctx: &Context,
    reach: &Reach,
    request: &SearchFiles,
    cancel: &CancelToken,
) -> Answer {
    let within = match &request.folder {
        Some(folder) => vec![path_text(reach.find(folder)?)],
        None => {
            let folders = reach.folders();
            let there = folders.iter().filter_map(|folder| reach.find(folder).ok());
            there.map(path_text).collect()
        }
    };
    if within.is_empty() {
        return Err(reach.allowed());
    }
    let limit = request.limit.unwrap_or(USUALLY_FOUND) as usize;
    let deadline = Instant::now() + LONGEST_SEARCH;
    let (mut hits, mut incomplete) = (vec![], false);
    for scope in [SearchScope::Names, SearchScope::Contents] {
        for folder in &within {
            if Instant::now() >= deadline {
                incomplete = true;
                break;
            }
            let query = SearchParams {
                id: QueryId {
                    session: number(),
                    number: 1,
                },
                text: request.query.clone(),
                scope,
                filters: SearchFilters {
                    within: Some(folder.clone()),
                    ..SearchFilters::default()
                },
                sort: SearchSort::Relevance,
                descending: false,
                collation: ChineseCollation::Pinyin,
                offset: 0,
                limit: limit as u32,
            };
            match run(searches, ctx, query, cancel, deadline) {
                Ok(results) => {
                    incomplete |= results.more || results.incomplete || results.error.is_some();
                    hits.extend(results.hits);
                }
                Err(error) if error.code == ErrorCode::Cancelled => {
                    return Err("The search was cancelled.".into());
                }
                // Names alone are still an answer.
                Err(_) if scope == SearchScope::Contents => incomplete = true,
                Err(error) => {
                    return Err(format!("The search failed: {}.", reason(error.code)));
                }
            }
        }
        if hits.len() >= limit {
            break;
        }
    }
    // Best first across the folders; what is equally good stays in its order.
    hits.sort_by_key(|hit| hit.method);
    let reach = Reach::new(ctx, &reach.folders()).map_err(|error| reason(error.code))?;
    let mut seen = HashSet::new();
    let results: Vec<Value> = hits
        .iter()
        .filter_map(|hit| {
            // The index can be older than the exclusion of a folder, or lead through a link.
            let path = path_text(reach.find(&hit.path).ok()?);
            seen.insert(path.clone()).then(|| found(hit, path))
        })
        .take(limit)
        .collect();
    let mut answer = json!({ "results": results });
    if incomplete {
        answer["note"] =
            "Not everything was searched. Search again later, or in a smaller folder.".into();
    }
    Ok(answer)
}

fn found(hit: &SearchHit, path: String) -> Value {
    let mut found = json!({ "name": hit.name, "path": path, "kind": kind(hit.kind) });
    if let Some(size) = hit.size {
        found["size"] = json!(size as u64);
    }
    if let Some(modified) = hit.modified_ms {
        found["modified"] = time(modified).into();
    }
    if let (MatchMethod::Content, Some(excerpt)) = (hit.method, &hit.excerpt) {
        found["excerpt"] = excerpt.text.chars().take(500).collect::<String>().into();
        if let Some(page) = excerpt.page {
            found["page"] = page.into();
        }
    }
    found
}

/// Passes later results on to whoever asked.
#[derive(Default)]
pub struct Searches(Mutex<HashMap<u32, Sender<SearchResults>>>);

struct Following<'a> {
    searches: &'a Searches,
    session: u32,
    updates: Receiver<SearchResults>,
}

impl Searches {
    pub fn update(&self, results: SearchResults) {
        if let Some(to) = lock(&self.0).get(&results.id.session) {
            let _ = to.send(results);
        }
    }

    fn follow(&self, session: u32) -> Following<'_> {
        let (sender, updates) = mpsc::channel();
        lock(&self.0).insert(session, sender);
        Following {
            searches: self,
            session,
            updates,
        }
    }
}

impl Drop for Following<'_> {
    fn drop(&mut self) {
        lock(&self.searches.0).remove(&self.session);
    }
}

/// The last results of a query, or those so far when it takes too long.
fn run(
    searches: &Searches,
    ctx: &Context,
    query: SearchParams,
    cancel: &CancelToken,
    deadline: Instant,
) -> Result<SearchResults> {
    let id = query.id;
    let following = searches.follow(id.session);
    let stop = || {
        let _ = ctx.call::<CancelSearch>(id);
    };
    let mut results = ask(ctx, cancel, move |ctx| ctx.call::<Search>(query), stop)?;
    while results.more {
        match following.updates.recv_timeout(TICK) {
            Ok(update) => results = update,
            Err(_) if cancel.is_cancelled() => {
                stop();
                return Err(ErrorCode::Cancelled.into());
            }
            Err(_) if Instant::now() >= deadline => {
                stop();
                break;
            }
            Err(_) => {}
        }
    }
    Ok(results)
}

pub fn preview(
    ctx: &Context,
    reach: &Reach,
    request: &ReadPreview,
    cancel: &CancelToken,
) -> Answer {
    let path = reach.find(&request.path)?;
    let failed = |error| format!("{:?} cannot be read: {error}.", request.path);
    let info = path
        .symlink_metadata()
        .map_err(|error| failed(reason(ErrorInfo::from_io(&error).code)))?;
    if info.is_dir() {
        return Err(format!(
            "{:?} is a folder. Use `search_files` to find what is in it.",
            request.path
        ));
    }
    let extension = path.extension().unwrap_or_default().to_string_lossy();
    let file = FileKind::of_extension(&extension);
    let item = || ItemRef::Path {
        path: path_text(&path),
    };
    let mut answer = json!({
        "path": path_text(&path),
        "kind": kind(file),
        "size": info.len(),
    });
    if let Some(modified) = modified(&info) {
        answer["modified"] = modified.into();
    }
    let params = ItemParams { item: item() };
    match ask(
        ctx,
        cancel,
        move |ctx| ctx.call::<GetProperties>(params),
        || {},
    ) {
        Ok(properties) => {
            let values: Map<_, _> = properties
                .items
                .into_iter()
                .map(|property| (property.key, value(property.value)))
                .collect();
            answer["properties"] = values.into();
        }
        Err(error) if error.code == ErrorCode::Cancelled => return Err(failed(reason(error.code))),
        Err(_) => {}
    }
    if !matches!(
        file,
        FileKind::Document
            | FileKind::Spreadsheet
            | FileKind::Presentation
            | FileKind::Pdf
            | FileKind::Text
            | FileKind::Code
            | FileKind::Other
    ) {
        return Ok(answer);
    }
    let extraction = number();
    let params = ExtractTextParams {
        item: item(),
        extraction,
    };
    let stop = || {
        let _ = ctx.call::<CancelExtraction>(Extraction { extraction });
    };
    let text = match ask(
        ctx,
        cancel,
        move |ctx| ctx.call::<ExtractText>(params),
        stop,
    ) {
        Ok(text) => text,
        Err(error) if error.code == ErrorCode::Unsupported => return Ok(answer),
        Err(error) => return Err(failed(reason(error.code))),
    };
    // It may have been moved or closed while it was read.
    let reach = Reach::new(ctx, &reach.folders()).map_err(|error| failed(reason(error.code)))?;
    if reach.find(&request.path)? != path {
        return Err(reach.refusal(&request.path));
    }
    let skip = usize::try_from(request.offset).unwrap_or(usize::MAX);
    let mut characters = text
        .paragraphs
        .iter()
        .flat_map(|paragraph| paragraph.text.chars().chain(['\n']))
        .skip(skip);
    let page: String = characters.by_ref().take(PAGE).collect();
    if characters.next().is_some() {
        answer["next_offset"] = (skip + PAGE).into();
    } else if text.truncated {
        answer["note"] = "The rest of this document is too long to be read.".into();
    }
    answer["text"] = page.into();
    Ok(answer)
}

fn modified(info: &std::fs::Metadata) -> Option<String> {
    let since = info.modified().ok()?;
    let since = since.duration_since(std::time::UNIX_EPOCH).ok()?;
    Some(time(i64::try_from(since.as_millis()).ok()?))
}

fn value(value: PropertyValue) -> Value {
    match value {
        PropertyValue::Text(text) => text.into(),
        PropertyValue::Number(number) | PropertyValue::Bytes(number) => json!(number),
        PropertyValue::DurationMs(ms) => format!("{:.1} seconds", ms / 1_000.0).into(),
        PropertyValue::Time(ms) => time(ms).into(),
        PropertyValue::Dimensions { width, height } => {
            json!({ "width": width, "height": height })
        }
    }
}
