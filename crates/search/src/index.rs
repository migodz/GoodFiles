//! The locations that are indexed, and what the user has set for them.

use crate::crawl::{Excluded, Job, crawl, lock};
use crate::location::{Location, Setup, State, Times, first_effort, numbered, share};
use crate::paths::{absolute, covers, is_same};
use crate::store::{ROOT, Store};
use gf_contracts::search::{
    IndexEstimates, IndexLocation, IndexLocations, IndexStatus, IndexedLocation,
};
use gf_contracts::{ErrorCode, ErrorInfo};
use gf_runtime::{CancelToken, Context, Result, WindowId};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs::File;
use std::io::Write;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{RecvTimeoutError, channel};
use std::sync::{Arc, Condvar, Mutex, RwLock};
use std::time::{Duration, Instant};

/// What is stored in `locations.json`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct Config {
    /// All built-in drives until the user chooses.
    locations: Option<Vec<IndexLocation>>,
    excluded: Vec<String>,
    paused: bool,
}

pub struct Index {
    /// For the settings and the names.
    folder: PathBuf,
    /// Where everything of the application is kept; left out of the index.
    data: Option<String>,
    times: Times,
    defaults: fn() -> Vec<String>,
    /// `None` until it has been read.
    config: Mutex<Option<Config>>,
    configured: Condvar,
    /// Held while locations are started or ended.
    changing: Mutex<()>,
    locations: RwLock<Vec<Location>>,
    /// Whether `locations` are those that the settings ask for.
    settled: AtomicBool,
    /// Drives that can be indexed.
    drives: Mutex<Vec<String>>,
    estimates: Mutex<HashMap<WindowId, CancelToken>>,
}

impl Index {
    pub fn new(folder: PathBuf, times: Times, defaults: fn() -> Vec<String>) -> Self {
        Self {
            data: folder
                .parent()
                .and_then(|data| absolute(&gf_contracts::path_text(data))),
            folder,
            times,
            defaults,
            config: Mutex::default(),
            configured: Condvar::new(),
            changing: Mutex::new(()),
            locations: RwLock::default(),
            settled: AtomicBool::new(false),
            drives: Mutex::default(),
            estimates: Mutex::default(),
        }
    }

    /// Names of the same folder always go to the same file.
    fn file(&self, path: &str) -> PathBuf {
        let bytes = path.to_lowercase().into_bytes();
        let hash = bytes.iter().fold(0xCBF2_9CE4_8422_2325_u64, |hash, byte| {
            (hash ^ u64::from(*byte)).wrapping_mul(0x100_0000_01B3)
        });
        self.folder.join(format!("{hash:016x}.names"))
    }

    /// Reads what the user has set. Commands wait for this.
    pub fn read_settings(&self) {
        // The one before is kept in case the last one is damaged: nobody should find folders in
        // the index that they have excluded.
        let read = |name: &str| {
            let text = std::fs::read(self.folder.join(name)).ok()?;
            serde_json::from_slice::<Config>(&text).ok()
        };
        let config = read("locations.json").or_else(|| read("locations.old"));
        *lock(&self.config) = Some(config.unwrap_or_default());
        self.configured.notify_all();
    }

    pub fn start(self: &Arc<Self>, context: &Context) {
        let drives = (self.defaults)();
        // The user may be faster than this and choose others.
        let _changing = lock(&self.changing);
        *lock(&self.drives) = drives;
        let _ = self.apply(context, self.times.start);
    }

    fn config(&self) -> Result<Config> {
        let config = lock(&self.config);
        let time = Duration::from_secs(10);
        let waited = self
            .configured
            .wait_timeout_while(config, time, |config| config.is_none());
        let config = waited.unwrap_or_else(|e| e.into_inner()).0.clone();
        config.ok_or_else(|| ErrorCode::Unavailable.into())
    }

    /// `changing` is held.
    fn save(&self, config: Config) -> Result<()> {
        let file = self.folder.join("locations.json");
        let new = file.with_extension("new");
        let text = serde_json::to_vec_pretty(&config).unwrap_or_default();
        let write = || {
            std::fs::create_dir_all(&self.folder)?;
            let mut to = File::create(&new)?;
            to.write_all(&text)?;
            to.sync_all()?;
            if file.exists() {
                std::fs::rename(&file, file.with_extension("old"))?;
            }
            std::fs::rename(&new, &file)
        };
        write().map_err(|error| ErrorInfo::from_io(&error))?;
        *lock(&self.config) = Some(config);
        Ok(())
    }

    /// What the user has chosen, and the drives that can be chosen as well.
    fn locations(&self, config: &Config) -> Vec<IndexLocation> {
        let mut all = config.locations.clone().unwrap_or_default();
        for path in lock(&self.drives).iter() {
            if !all.iter().any(|known| is_same(&known.path, path)) {
                all.push(IndexLocation {
                    path: path.clone(),
                    enabled: config.locations.is_none(),
                });
            }
        }
        all
    }

    /// Those that are indexed on their own: without those below another one.
    fn outermost(locations: &[IndexLocation]) -> Vec<String> {
        let mut kept: Vec<String> = vec![];
        for IndexLocation { path, enabled } in locations {
            if *enabled && !kept.iter().any(|outer| covers(outer, path)) {
                kept.retain(|inner| !covers(path, inner));
                kept.push(path.clone());
            }
        }
        kept
    }

    fn all_excluded(&self, config: &Config) -> Excluded {
        let mut folders = config.excluded.clone();
        folders.extend(self.data.clone());
        Excluded(folders)
    }

    pub fn excluded(&self) -> Result<Excluded> {
        Ok(self.all_excluded(&self.config()?))
    }

    /// Starts and ends locations as the settings say. Those that are new begin to read after
    /// `delay`. `changing` is held.
    fn apply(self: &Arc<Self>, context: &Context, delay: Duration) -> Result<()> {
        let config = self.config()?;
        self.settled.store(false, Ordering::Relaxed);
        let excluded = self.all_excluded(&config);
        let mut paths = Self::outermost(&self.locations(&config));
        paths.retain(|path| !excluded.contains(path));
        let mut locations = self.locations.write().unwrap_or_else(|e| e.into_inner());
        let (kept, ended): (Vec<Location>, Vec<Location>) = std::mem::take(&mut *locations)
            .into_iter()
            .partition(|location| {
                location.excluded.0 == excluded.0 && paths.contains(&location.path)
            });
        *locations = kept;
        // Their threads may be about to ask for the status.
        drop(locations);
        ended.iter().for_each(Location::stop);
        drop(ended);
        for path in paths {
            if self.with(|known| known.iter().any(|location| location.path == path)) {
                continue;
            }
            let quiet = context.downgrade();
            let (index, context) = (Arc::downgrade(self), context.downgrade());
            let started = Location::start(Setup {
                file: self.file(&path),
                path,
                excluded: excluded.clone(),
                paused: config.paused,
                times: self.times,
                delay,
                quiet_for: Box::new(move || {
                    quiet
                        .upgrade()
                        .map_or(Duration::MAX, |context| context.quiet_for())
                }),
                changed: Box::new(move || {
                    if let (Some(index), Some(context)) = (index.upgrade(), context.upgrade())
                        && let Ok(status) = index.status()
                    {
                        context.emit(status);
                    }
                }),
            });
            let mut locations = self.locations.write().unwrap_or_else(|e| e.into_inner());
            locations.extend(started);
        }
        self.settled.store(true, Ordering::Relaxed);
        Ok(())
    }

    pub fn set_locations(self: &Arc<Self>, context: &Context, new: &IndexLocations) -> Result<()> {
        let usual = |path: &String| {
            absolute(path).ok_or_else(|| ErrorInfo::from(ErrorCode::InvalidRequest).at(path))
        };
        let mut locations: Vec<IndexLocation> = vec![];
        for IndexLocation { path, enabled } in &new.locations {
            let path = usual(path)?;
            match locations
                .iter_mut()
                .find(|known| is_same(&known.path, &path))
            {
                Some(known) => known.enabled |= enabled,
                None => locations.push(IndexLocation {
                    path,
                    enabled: *enabled,
                }),
            }
        }
        let excluded = new.excluded.iter().map(usual).collect::<Result<_>>()?;
        self.end_estimate(context.window());
        let _changing = lock(&self.changing);
        self.save(Config {
            locations: Some(locations),
            excluded,
            paused: self.config()?.paused,
        })?;
        self.apply(context, Duration::ZERO)?;
        self.remove_old_files();
        context.emit(self.status()?);
        Ok(())
    }

    /// Names of folders that are no longer indexed.
    fn remove_old_files(&self) {
        let used: Vec<PathBuf> = self.with(|locations| {
            let files = locations.iter().map(|location| self.file(&location.path));
            files.collect()
        });
        let files = std::fs::read_dir(&self.folder).into_iter().flatten();
        for file in files.flatten().map(|file| file.path()) {
            const EXTENSIONS: [&str; 5] = ["names", "new", "part1", "part2", "failed"];
            let extension = file.extension().and_then(|extension| extension.to_str());
            let ours = extension.is_some_and(|extension| EXTENSIONS.contains(&extension));
            let numbered = numbered(&file).map(|(usual, _)| usual);
            let usual = numbered
                .unwrap_or_else(|| file.clone())
                .with_extension("names");
            if ours && !used.contains(&usual) {
                let _ = std::fs::remove_file(file);
            }
        }
    }

    pub fn pause(&self, context: &Context, paused: bool) -> Result<()> {
        let _changing = lock(&self.changing);
        self.save(Config {
            paused,
            ..self.config()?
        })?;
        self.with(|locations| locations.iter().for_each(|location| location.pause(paused)));
        context.emit(self.status()?);
        Ok(())
    }

    pub fn rebuild(&self, context: &Context, paths: &[String]) -> Result<()> {
        let known = self.locations(&self.config()?);
        let mut wanted = vec![];
        for path in paths {
            let named = absolute(path).filter(|path| {
                let mut known = known.iter();
                known.any(|known| known.enabled && is_same(&known.path, path))
            });
            wanted.push(named.ok_or_else(|| ErrorInfo::from(ErrorCode::NotFound).at(path))?);
        }
        self.with(|locations| {
            for location in locations {
                if paths.is_empty() || wanted.iter().any(|path| covers(&location.path, path)) {
                    location.rebuild();
                }
            }
        });
        self.pause(context, false)
    }

    pub fn with<T>(&self, read: impl FnOnce(&[Location]) -> T) -> T {
        read(&self.locations.read().unwrap_or_else(|e| e.into_inner()))
    }

    /// Whether all locations have been started.
    pub fn is_settled(&self) -> bool {
        self.settled.load(Ordering::Relaxed)
    }

    pub fn status(&self) -> Result<IndexStatus> {
        let config = self.config()?;
        let all = self.locations(&config);
        let outermost = Self::outermost(&all);
        let locations = all.into_iter().map(|IndexLocation { path, enabled }| {
            let part_of = outermost
                .iter()
                .find(|outer| covers(outer, &path) && !is_same(outer, &path));
            let indexed = part_of.unwrap_or(&path);
            let state = self.with(|locations| {
                let mut locations = locations.iter();
                let location = locations.find(|location| is_same(&location.path, indexed));
                location.map(Location::state)
            });
            // Before its thread is there, when it is switched off or when it is excluded.
            let state = state.unwrap_or(State::new());
            IndexedLocation {
                enabled,
                state: state.state,
                items: if part_of.is_some() { 0 } else { state.items },
                progress: state.progress,
                updated_ms: state.updated_ms,
                check_minutes: state
                    .check
                    .map(|check| check.as_millis().div_ceil(60_000) as u32),
                part_of: part_of.cloned(),
                path,
            }
        });
        let locations = locations.collect();
        let files = std::fs::read_dir(&self.folder).into_iter().flatten();
        let bytes = files.flatten().filter_map(|file| file.metadata().ok());
        Ok(IndexStatus {
            locations,
            excluded: config.excluded,
            pending_contents: 0,
            paused: config.paused,
            disk_bytes: bytes.map(|file| file.len() as f64).sum(),
        })
    }

    /// Looks for new drives. They can be chosen; the index changes when the user does so.
    pub fn refresh_drives(&self) {
        *lock(&self.drives) = (self.defaults)();
    }

    /// Reads a part of each location to find out how long all of it takes.
    pub fn estimate(&self, context: &Context, paths: &[String]) -> Result<IndexEstimates> {
        let excluded = self.excluded()?;
        let cancel = CancelToken::new();
        let before = lock(&self.estimates).insert(context.window(), cancel.clone());
        if let Some(before) = before {
            before.cancel();
        }
        if context.window_closed() {
            cancel.cancel();
        }
        let minutes = std::thread::scope(|scope| {
            let threads = paths.iter().map(|path| {
                let (excluded, cancel) = (&excluded, &cancel);
                scope.spawn(move || minutes(&absolute(path)?, excluded, cancel))
            });
            let threads: Vec<_> = threads.collect();
            let minutes = threads.into_iter().map(|thread| thread.join().ok()?);
            minutes.collect()
        });
        if cancel.is_cancelled() {
            return Err(ErrorCode::Cancelled.into());
        }
        Ok(IndexEstimates { minutes })
    }

    pub fn end_estimate(&self, window: WindowId) {
        if let Some(cancel) = lock(&self.estimates).remove(&window) {
            cancel.cancel();
        }
    }

    /// Ends all threads, after they have saved.
    pub fn stop(&self) {
        let _changing = lock(&self.changing);
        lock(&self.estimates).values().for_each(CancelToken::cancel);
        let locations =
            std::mem::take(&mut *self.locations.write().unwrap_or_else(|e| e.into_inner()));
        locations.iter().for_each(Location::stop);
    }
}

fn minutes(path: &str, excluded: &Excluded, cancel: &CancelToken) -> Option<u32> {
    /// The first seconds already show how fast a drive is.
    const TIME: Duration = Duration::from_secs(4);
    let began = Instant::now();
    let enough = CancelToken::new();
    // On a thread of its own: a drive that does not answer must not hold this up.
    let (send, resolved) = channel();
    let (all, there) = (excluded.clone(), path.to_owned());
    let reader = std::thread::Builder::new().name("search-read".into());
    let _ = reader.spawn(move || send.send(all.resolved(&there)));
    let excluded = loop {
        match resolved.recv_timeout(Duration::from_millis(50)) {
            Ok(Some(excluded)) => break excluded,
            Ok(None) => return Some(0),
            Err(RecvTimeoutError::Timeout) if !cancel.is_cancelled() && began.elapsed() < TIME => {}
            Err(_) => return None,
        }
    };
    let store = RwLock::new(Store::new(path));
    let jobs = vec![Job::new(ROOT, path.to_owned(), true)];
    let outcome = crawl(&store, jobs, first_effort(), &excluded, &enough, |_, _| {
        if cancel.is_cancelled() || began.elapsed() >= TIME {
            enough.cancel();
        }
        // As when it is read later, or else the time would be wrong.
        share()
    });
    if outcome.error.is_some() {
        return None;
    }
    let done = outcome.progress.done.clamp(0.001, 1.0);
    Some((began.elapsed().as_secs_f64() / done / 60.0).ceil() as u32)
}

#[cfg(test)]
mod tests {
    use super::*;
    use gf_runtime::{Builder, EventData, Sink, WindowTask};

    struct Nowhere;

    impl Sink for Nowhere {
        fn event(&self, _to: Option<WindowId>, _name: &'static str, _data: EventData) {}
        fn frame(&self, _to: WindowId, _bytes: Vec<u8>) {}
        fn run(&self, _on: WindowId, _task: WindowTask) {}
    }

    #[test]
    fn an_estimate_ends_when_nobody_waits_for_it_any_more() {
        let folder = std::env::temp_dir().join(format!("gf-search-index-{}", std::process::id()));
        let index = Arc::new(Index::new(folder.join("index"), Times::default(), Vec::new));
        index.read_settings();
        let runtime = Builder::new().build(Arc::new(Nowhere));
        let (one, other) = (WindowId(1), WindowId(2));
        let context = runtime.context().for_window(one);
        let begin = |window| {
            let cancel = CancelToken::new();
            lock(&index.estimates).insert(window, cancel.clone());
            cancel
        };
        let (first, others) = (begin(one), begin(other));
        index.estimate(&context, &[]).unwrap();
        assert!(first.is_cancelled());
        let second = begin(one);
        let chosen = IndexLocations {
            locations: vec![],
            excluded: vec![],
        };
        index.set_locations(&context, &chosen).unwrap();
        assert!(second.is_cancelled());
        let third = begin(one);
        index.end_estimate(one);
        assert!(third.is_cancelled() && !others.is_cancelled());
        let _ = std::fs::remove_dir_all(folder);
    }
}
