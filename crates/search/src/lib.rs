//! File index and search. Contract: `gf_contracts::search`.
//!
//! [`location`] keeps the names below one folder in a [`store`] and follows changes on the
//! [`disk`]; [`index`] knows all locations. A query is read by [`syntax`] and answered by
//! [`query`]; [`live`] reads folders that are not indexed.

mod clock;
mod collate;
mod column;
mod crawl;
mod disk;
mod index;
mod live;
mod location;
mod map;
pub mod measure;
#[cfg(target_os = "linux")]
pub mod measure_memory;
mod paths;
mod query;
mod store;
mod syntax;

use crawl::lock;
use gf_contracts::library::{FindTagged, GetTags, TagParams};
use gf_contracts::search::{
    CancelSearch, CharacterReading, EstimateIndexing, GetIndexStatus, GetReadings,
    HighlightListing, Highlights, ListingHighlights, MatchTextList, MatchTexts, PauseIndexing,
    QueryId, ReadingParams, Readings, RebuildIndex, Search as SearchCommand, SearchFilters,
    SearchParams, SearchProgress, SearchResults, SearchScope, SetIndexLocations, TextMatch,
    TextMatches,
};
use gf_contracts::settings::{GetSettings, SettingsChanged, SettingsMap};
use gf_contracts::{Empty, ErrorCode, ErrorInfo, ItemRef, path_text};
use gf_matcher::{Name, Options, Query, Reading};
use gf_runtime::{Builder, CancelToken, Context, Module, Result, WindowId, data_folder, perf};
use index::Index;
use live::Live;
use location::{Location, Source, Times};
use paths::absolute;
use query::{ENOUGH, Order, Pass, Plan};
use rayon::ThreadPool;
use std::cmp::Reverse;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Condvar, Mutex, OnceLock, RwLock};
use std::time::Duration;
use store::{Store, begins_with, same_name};
use syntax::{Expression, Parsed};

pub struct Search {
    inner: Arc<Inner>,
}

struct Inner {
    index: Arc<Index>,
    options: RwLock<Options>,
    sessions: Mutex<HashMap<(WindowId, u32), Session>>,
    /// Its own threads, so that long work of other modules does not hold up a search.
    pool: OnceLock<Option<ThreadPool>>,
}

/// The last query of a place that shows results.
struct Session {
    number: u32,
    cancel: CancelToken,
    /// The folder outside the index in which it searches.
    live: Option<Arc<Live>>,
}

impl Default for Search {
    fn default() -> Self {
        Self::new(data_folder(), Times::default(), disk::default_folders)
    }
}

impl Search {
    fn new(data: PathBuf, times: Times, defaults: fn() -> Vec<String>) -> Self {
        Self {
            inner: Arc::new(Inner {
                index: Arc::new(Index::new(data.join("index"), times, defaults)),
                options: RwLock::default(),
                sessions: Mutex::default(),
                pool: OnceLock::new(),
            }),
        }
    }
}

impl Module for Search {
    fn name(&self) -> &'static str {
        "search"
    }

    fn register(self: Arc<Self>, builder: &mut Builder) {
        let inner = self.inner.clone();
        builder.command::<SearchCommand>(move |context, params| inner.search(context, params));
        let inner = self.inner.clone();
        builder.command::<CancelSearch>(move |context, id| {
            inner.cancel(context.window(), id);
            Ok(Empty {})
        });
        let inner = self.inner.clone();
        builder.command::<MatchTextList>(move |_, params| Ok(inner.match_texts(&params)));
        let inner = self.inner.clone();
        builder.command::<HighlightListing>(move |context, params| {
            Ok(inner.highlight(context, &params))
        });
        let inner = self.inner.clone();
        builder.command::<GetReadings>(move |_, params| Ok(inner.readings(&params)));
        let index = self.inner.index.clone();
        builder.command::<GetIndexStatus>(move |_, _| {
            index.refresh_drives();
            index.status()
        });
        let index = self.inner.index.clone();
        builder.command::<EstimateIndexing>(move |context, params| {
            index.estimate(context, &params.paths)
        });
        let index = self.inner.index.clone();
        builder.command::<SetIndexLocations>(move |context, params| {
            index.set_locations(context, &params)?;
            Ok(Empty {})
        });
        let index = self.inner.index.clone();
        builder.command::<RebuildIndex>(move |context, params| {
            index.rebuild(context, &params.paths)?;
            Ok(Empty {})
        });
        let index = self.inner.index.clone();
        builder.command::<PauseIndexing>(move |context, params| {
            index.pause(context, params.paused)?;
            Ok(Empty {})
        });
        let inner = self.inner.clone();
        builder.on::<SettingsChanged>(move |context, _| inner.read_settings(context));
    }

    fn start(&self, context: &Context) {
        let (inner, context) = (self.inner.clone(), context.clone());
        // Reads files, and drives may take a moment to answer.
        let _ = std::thread::Builder::new()
            .name("search-start".into())
            .spawn(move || {
                inner.index.read_settings();
                inner.read_settings(&context);
                inner.index.start(&context);
            });
    }

    fn window_closed(&self, window: WindowId) {
        self.inner.close(window);
        self.inner.index.end_estimate(window);
    }

    fn stop(&self) {
        self.inner.index.stop();
    }
}

fn options(settings: &SettingsMap) -> Options {
    let usual = Options::default();
    let value = |name: &str| settings.values.get(&format!("settings.{name}"));
    let switch = |name: &str, usual| {
        value(name)
            .and_then(|value| value.as_bool())
            .unwrap_or(usual)
    };
    let sounds = value("fuzzySounds").and_then(|value| value.as_array());
    Options {
        pinyin: switch("matchPinyin", usual.pinyin),
        all_readings: switch("matchAllReadings", usual.all_readings),
        sounds: sounds.map_or(usual.sounds, |sounds| {
            let sounds = sounds.iter().filter_map(|sound| sound.as_str());
            sounds.map(str::to_owned).collect()
        }),
    }
}

/// Where a query looks.
#[derive(Clone)]
enum Target {
    Index {
        locations: Vec<Source>,
        /// Some location is not known yet.
        incomplete: bool,
    },
    Live(Arc<Live>),
}

/// A query that is being answered.
struct Work {
    inner: Arc<Inner>,
    params: SearchParams,
    plan: Plan,
    /// Conditions that are not understood.
    ignored: Vec<String>,
    target: Target,
    cancel: CancelToken,
    began_ms: f64,
}

/// Hands results to the request, and to the window once the request is answered.
#[derive(Default)]
struct Answer {
    state: Mutex<AnswerState>,
    ready: Condvar,
}

#[derive(Default)]
struct AnswerState {
    results: Option<SearchResults>,
    answered: bool,
}

impl Inner {
    fn read_settings(&self, context: &Context) {
        // Without the settings module, as in tests of others, the defaults count.
        let settings = context.call::<GetSettings>(Empty {}).unwrap_or_default();
        *self.options.write().unwrap_or_else(|e| e.into_inner()) = options(&settings);
    }

    fn options(&self) -> Options {
        self.options
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    fn pool(&self) -> Option<&ThreadPool> {
        let pool = self.pool.get_or_init(|| {
            rayon::ThreadPoolBuilder::new()
                .thread_name(|number| format!("search-{number}"))
                .build()
                .ok()
        });
        pool.as_ref()
    }

    /// Ends the query before this one. Fails when a later one has arrived already.
    fn begin(&self, window: WindowId, id: QueryId) -> Result<CancelToken> {
        let mut sessions = lock(&self.sessions);
        let cancel = CancelToken::new();
        let session = sessions.entry((window, id.session)).or_insert(Session {
            number: 0,
            cancel: CancelToken::new(),
            live: None,
        });
        if id.number < session.number || id.number == session.number && session.number > 0 {
            return Err(ErrorCode::Cancelled.into());
        }
        session.number = id.number;
        std::mem::replace(&mut session.cancel, cancel.clone()).cancel();
        Ok(cancel)
    }

    fn cancel(&self, window: WindowId, id: QueryId) {
        let mut sessions = lock(&self.sessions);
        let session = sessions.entry((window, id.session)).or_insert(Session {
            number: 0,
            cancel: CancelToken::new(),
            live: None,
        });
        if id.number >= session.number {
            session.number = id.number;
            session.cancel.cancel();
            if let Some(live) = session.live.take() {
                live.close();
            }
        }
    }

    fn close(&self, window: WindowId) {
        lock(&self.sessions).retain(|(owner, _), session| {
            if *owner == window {
                session.cancel.cancel();
                if let Some(live) = session.live.take() {
                    live.close();
                }
            }
            *owner != window
        });
    }

    /// The paths of the items that have a tag.
    fn tagged(context: &Context, tag: &str) -> Vec<String> {
        let found = context.call::<FindTagged>(TagParams {
            tag: tag.to_owned(),
        });
        let items = found.map(|found| found.items).unwrap_or_default();
        items.into_iter().map(|item| item.path).collect()
    }

    /// Also the conditions that are not understood.
    fn plan(&self, context: &Context, params: &mut SearchParams) -> Result<(Plan, Vec<String>)> {
        let Parsed {
            expression,
            ignored,
        } = syntax::parse(&params.text, clock::today());
        let filters = &mut params.filters;
        let folders = filters.outside.iter_mut().chain(&mut filters.without);
        for path in folders.chain(&mut filters.within) {
            let usual = absolute(path);
            *path = usual.ok_or_else(|| ErrorInfo::from(ErrorCode::InvalidRequest).at(&**path))?;
        }
        // A folder outside the index can be named in the text as well.
        let parts = match &expression {
            Expression::All(parts) => &parts[..],
            single => std::slice::from_ref(single),
        };
        if params.filters.within.is_none() {
            params.filters.within = parts.iter().find_map(|part| match part {
                Expression::In(path) => absolute(path),
                _ => None,
            });
        }
        let tagged = |name: &str| {
            let tags = context.call::<GetTags>(Empty {});
            let tags = tags.map(|list| list.tags).unwrap_or_default();
            // While a name is typed, all tags that begin like that.
            let exists = tags.iter().any(|tag| same_name(&tag.name, name));
            let named = tags.iter().filter(|tag| match exists {
                true => same_name(&tag.name, name),
                false => begins_with(&tag.name, name),
            });
            named
                .flat_map(|tag| Self::tagged(context, &tag.id))
                .collect()
        };
        let plan = Plan::new(&expression, &params.filters, &self.options(), &tagged);
        let items = |tags: &[String]| {
            let items = tags.iter().flat_map(|tag| Self::tagged(context, tag));
            items.collect::<Vec<_>>()
        };
        let mut plan = plan;
        if !params.filters.tags.is_empty() {
            plan = plan.only(items(&params.filters.tags));
        }
        if !params.filters.without_tags.is_empty() {
            plan = plan.except(items(&params.filters.without_tags));
        }
        Ok((plan, ignored))
    }

    /// Where to look, and what was read of it before.
    fn target(&self, window: WindowId, params: &SearchParams) -> Result<Target> {
        let excluded = self.index.excluded()?;
        let before = lock(&self.sessions)
            .get_mut(&(window, params.id.session))
            .filter(|session| session.number == params.id.number)
            .and_then(|session| session.live.take());
        let target = match &params.filters.within {
            None => {
                // Before and after the locations: they may be started or ended meanwhile.
                let before = self.index.is_settled();
                let sources = |all: &[Location]| all.iter().map(Location::source).collect();
                let locations = self.index.with(sources);
                Target::Index {
                    locations,
                    incomplete: !(before && self.index.is_settled()),
                }
            }
            Some(folder) if excluded.contains(folder) => Target::Index {
                locations: vec![],
                incomplete: false,
            },
            Some(folder) => {
                let known = self.index.with(|locations| {
                    let mut known = locations.iter().map(Location::source);
                    known.find(|location| is_indexed(&location.store, folder))
                });
                match known {
                    Some(location) => Target::Index {
                        locations: vec![location],
                        incomplete: false,
                    },
                    None => Target::Live(match &before {
                        Some(live) if live.is_for(folder, &excluded) => live.clone(),
                        _ => Live::new(folder, excluded),
                    }),
                }
            }
        };
        let live = match &target {
            Target::Live(live) => Some(live.clone()),
            Target::Index { .. } => None,
        };
        if let Some(before) = before
            && live.as_ref().is_none_or(|live| !Arc::ptr_eq(live, &before))
        {
            before.close();
        }
        if let Some(live) = live {
            let mut sessions = lock(&self.sessions);
            let session = sessions.get_mut(&(window, params.id.session));
            match session.filter(|session| session.number == params.id.number) {
                Some(session) if !session.cancel.is_cancelled() => {
                    session.live = Some(live.clone());
                    live.refresh();
                }
                // Replaced or cancelled meanwhile.
                _ => live.close(),
            }
        }
        Ok(target)
    }

    fn search(
        self: &Arc<Self>,
        context: &Context,
        mut params: SearchParams,
    ) -> Result<SearchResults> {
        /// Similar names that are found in this time are part of the answer. Leaves enough of
        /// the 50 ms between a key press and the results on the screen.
        const PATIENCE: f64 = 25.0;
        if params.scope == SearchScope::Contents {
            return Err(ErrorCode::Unavailable.into());
        }
        params.limit = params.limit.min(200);
        let cancel = self.begin(context.window(), params.id)?;
        if context.window_closed() {
            self.close(context.window());
            return Err(ErrorCode::Cancelled.into());
        }
        let (plan, ignored) = self.plan(context, &mut params)?;
        let work = Work {
            target: self.target(context.window(), &params)?,
            inner: self.clone(),
            params,
            plan,
            ignored,
            cancel,
            began_ms: context.arrived_ms(),
        };
        let mut results = work.results(Pass::Strict)?;
        let similar = work.plan.has_words() && results.total < ENOUGH;
        let reading = match &work.target {
            Target::Live(live) => live.state().reading,
            Target::Index { .. } => false,
        };
        // Results that were found while the folder was read may lack what was read last.
        if !(similar || reading || results.more) {
            return Ok(results);
        }
        results.more = true;
        let began_ms = work.began_ms;
        let answer = Arc::new(Answer::default());
        let (shared, context) = (answer.clone(), context.clone());
        let thread = std::thread::Builder::new().name("search-more".into());
        let follow = thread.spawn(move || work.follow(&context, &shared));
        if follow.is_err() {
            results.more = false;
            return Ok(results);
        }
        let left = (PATIENCE - (perf::now_ms() - began_ms)).max(2.0);
        let state = lock(&answer.state);
        let waited = answer.ready.wait_timeout_while(
            state,
            Duration::from_micros((left * 1000.0) as u64),
            |state| state.results.is_none() && !state.answered,
        );
        let mut state = waited.unwrap_or_else(|e| e.into_inner()).0;
        // Also set when the query has ended without results.
        let ended = std::mem::replace(&mut state.answered, true);
        match state.results.take() {
            Some(results) => Ok(results),
            None if ended => Err(ErrorCode::Cancelled.into()),
            None => Ok(results),
        }
    }

    fn match_texts(&self, params: &MatchTexts) -> TextMatches {
        let query = Query::with(&params.text, &self.options());
        let mut name = Name::default();
        let mut matches: Vec<_> = (0..)
            .zip(&params.candidates)
            .filter_map(|(candidate, text)| {
                name.set(text);
                let found = query.find(&name).or_else(|| query.find_loosely(&name))?;
                let highlights = query.highlight(&name);
                Some((
                    found.rank,
                    TextMatch {
                        candidate,
                        method: found.method,
                        highlights,
                    },
                ))
            })
            .collect();
        matches.sort_by_key(|(rank, _)| Reverse(*rank));
        TextMatches {
            matches: matches.into_iter().map(|(_, found)| found).collect(),
        }
    }

    fn readings(&self, params: &ReadingParams) -> Readings {
        let expression = syntax::parse(&params.text, clock::today()).expression;
        let filters = SearchFilters::default();
        let plan = Plan::new(&expression, &filters, &self.options(), &|_| vec![]);
        let character = |reading: Reading| {
            let units = params
                .name
                .encode_utf16()
                .skip(reading.range.start as usize);
            let units = units.take((reading.range.end - reading.range.start) as usize);
            CharacterReading {
                character: char::decode_utf16(units).filter_map(|c| c.ok()).collect(),
                range: reading.range,
                pinyin: reading.pinyin,
                highlights: reading.typed,
            }
        };
        Readings {
            characters: plan.readings(&params.name).map(character).collect(),
        }
    }

    fn highlight(&self, context: &Context, params: &ListingHighlights) -> Highlights {
        let query = Query::with(&params.text, &self.options());
        let mut name = Name::default();
        let ranges = params.entries.iter().map(|&entry| {
            let item = ItemRef::Entry {
                listing: params.listing,
                entry,
            };
            let path = context.path_of(&item).ok();
            let Some(text) = path.as_ref().and_then(|path| path.file_name()) else {
                return vec![];
            };
            name.set(&path_text(text));
            query.highlight(&name)
        });
        Highlights {
            ranges: ranges.collect(),
        }
    }
}

/// Whether the index knows what is in a folder. What a link leads to is not indexed.
fn is_indexed(store: &RwLock<Store>, folder: &str) -> bool {
    let store = store.read().unwrap_or_else(|e| e.into_inner());
    store
        .find(folder)
        .is_some_and(|id| store.is_folder(id) && store.flags(id) & store::flags::LINK == 0)
}

impl Work {
    fn results(&self, last: Pass) -> Result<SearchResults> {
        let stores = match &self.target {
            Target::Index { locations, .. } => locations.iter().map(|one| &one.store).collect(),
            Target::Live(live) => vec![&live.store],
        };
        // Before the names are looked through, so that nothing is said to be complete that
        // was not.
        let live = match &self.target {
            Target::Live(live) => Some(live.state()),
            Target::Index { .. } => None,
        };
        let incomplete = match &self.target {
            Target::Live(_) => false,
            Target::Index {
                locations,
                incomplete,
            } => *incomplete || locations.iter().any(Source::is_incomplete),
        };
        // Here and not in the pool: a thread of the pool that waits for others takes up the
        // next search meanwhile, and that would wait for a writer that waits for this one.
        let guards: Vec<_> = stores
            .iter()
            .map(|store| store.read().unwrap_or_else(|e| e.into_inner()))
            .collect();
        let stores: Vec<&Store> = guards.iter().map(|store| &**store).collect();
        let find = || {
            let _span = perf::span("search:find");
            let params = &self.params;
            let order = Order {
                sort: params.sort,
                descending: params.descending,
                collation: params.collation,
            };
            let start = params.offset as usize;
            let range = start..start + params.limit as usize;
            let run = |pass, range| self.plan.run(&stores, pass, order, range, &self.cancel);
            let mut found = run(Pass::Strict, range.clone())?;
            if last == Pass::Similar && self.plan.has_words() && found.total < ENOUGH {
                let before = found.total as usize;
                let range = range.start.saturating_sub(before)..range.end.saturating_sub(before);
                let similar = run(Pass::Similar, range)?;
                found.total += similar.total;
                found.hits.extend(similar.hits);
            }
            let hits = found.hits.iter();
            let hits = hits.map(|hit| self.plan.describe(stores[hit.store], hit));
            Some((found.total, hits.collect()))
        };
        // Everything, when nothing was typed: that is no search.
        let found = if self.plan.is_empty() {
            Some((0, vec![]))
        } else {
            match self.inner.pool() {
                Some(pool) => pool.install(find),
                None => find(),
            }
        };
        let (total, hits) = found.ok_or(ErrorCode::Cancelled)?;
        let live = live.unwrap_or_default();
        Ok(SearchResults {
            id: self.params.id,
            hits,
            total,
            elapsed_ms: perf::now_ms() - self.began_ms,
            more: live.reading,
            incomplete,
            reading: live.reading.then_some(SearchProgress {
                items: live.progress.items,
                folder: live.progress.folder,
            }),
            skipped: live.progress.skipped,
            error: live.error,
            ignored: self.ignored.clone(),
        })
    }

    /// Finds what takes longer.
    fn follow(&self, context: &Context, answer: &Answer) {
        /// Results are sent at most five times a second.
        const PAUSE: Duration = Duration::from_millis(250);
        loop {
            let ended = match &self.target {
                Target::Live(live) => live.wait(PAUSE),
                Target::Index { .. } => true,
            };
            let results = self.results(Pass::Similar);
            let mut state = lock(&answer.state);
            let Ok(mut results) = results else {
                state.answered = true;
                answer.ready.notify_all();
                return;
            };
            results.more = !ended;
            if !state.answered {
                state.results = Some(results);
                answer.ready.notify_all();
            } else if !self.cancel.is_cancelled() {
                drop(state);
                context.emit_to_window(results);
            }
            if ended {
                return;
            }
        }
    }
}

#[cfg(test)]
mod tests;
