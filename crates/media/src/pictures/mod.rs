//! Thumbnails and pictures at full size, for `https://<PICTURE_HOST>/<token>`.
//!
//! What happens where:
//!
//! - `media.visuals` gives out addresses together with the size of each picture. Both come
//!   from memory or from the cache on the disk; only unknown files go to the separate process.
//! - An address is `/<token>` for the picture of a file, `/<token>/file` for the file as it is,
//!   `/<token>/page/<n>` for a page of a document and `/<token>/inside/<n>` for a picture that
//!   lies inside a document or an archive. `playable` has those that a player needs.
//! - It is answered from the cache, with the file itself, or by decoding. This process
//!   passes bytes on and looks at the first few to tell formats apart, but never parses them.
//! - Only `isolated` reads the contents. It runs in the separate process.
//! - Nothing downloads a file. One whose contents are in the cloud shows what is in the cache or
//!   the thumbnail that Windows has; one on a location that is not connected, what is in the
//!   cache.

mod cache;
pub mod contents;
mod facts;
pub mod isolated;
mod playable;
mod reduced;
mod released;
#[cfg(test)]
mod scrolling;
mod serve;
mod tokens;
pub mod turns;

use crate::Media;
use cache::{Cache, key_of_part};
pub use cache::{Key, Stored, key_of};
pub use facts::{Facts, State, Version};
use gf_contracts::media::{
    CacheInfo, ClearCache, GetCacheInfo, GetVisuals, PICTURE_HOST, Release, VisualInfo, Visuals,
};
use gf_contracts::settings::{GetSettings, SettingsChanged};
use gf_contracts::{Empty, ErrorCode, ErrorInfo, FileKind, ItemRef};
use gf_runtime::{Builder, CancelToken, Context, Result};
use gf_worker::{Answer, Failure, FilePath, Profile, Services, Workers};
use isolated::{Measure, Measured};
pub use reduced::Reduced;
pub use serve::Missing;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{RecvTimeoutError, channel};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

const ORIGIN: &str = "https://thumb.goodfiles.example";
/// More than one process per processor only makes all of them slower, and memory grows with
/// their number.
const MOST_PROCESSES: usize = 8;
/// As promised in the contract.
const MOST_ITEMS: usize = 200;
/// Files that one call measures. A crash costs repeating the others.
const BATCH: usize = 16;
/// Threads that ask the system about files. Each request to a network drive takes its time.
const LOOKERS: usize = 4;
/// Between two looks at whether a request was cancelled.
const LOOK: Duration = Duration::from_millis(50);
/// Longer side of the largest picture that is ever decoded.
const LARGEST: u32 = 8192;
/// Pages that are drawn at the same time. The pages of one document are drawn one after the
/// other, and the latest should not wait behind more than one that is not visible any more.
const PAGES: usize = 2;
/// Bytes. Without it, the limit is 1 GB.
const LIMIT_SETTING: &str = "settings.thumbnailCacheLimit";

pub struct Pictures {
    workers: Workers,
    turns: turns::Turns,
    /// For pages of documents, which wait for the process that has the document.
    drawing: turns::Turns,
    decoding: turns::Flights<(Key, u32), serve::Decoded>,
    tokens: tokens::Tokens,
    released: released::Released,
    /// The folder of the application's data, unless a test names another.
    data: Option<PathBuf>,
    /// Opened when it is first needed.
    cache: OnceLock<Cache>,
}

/// The token in the address of a picture.
pub fn token_of(address: &str) -> &str {
    address.rsplit('/').next().unwrap_or_default()
}

/// Where the interface loads what belongs to one version of a file.
pub struct Address(String);

impl Address {
    pub fn picture(&self) -> String {
        self.0.clone()
    }

    /// The file as it is.
    pub fn file(&self) -> String {
        format!("{}/file", self.0)
    }

    /// `/<page>` is added to it, from 1.
    pub fn pages(&self) -> String {
        format!("{}/page", self.0)
    }

    /// A picture inside the file, by its number there.
    pub fn inside(&self, number: u32) -> String {
        format!("{}/inside/{number}", self.0)
    }

    /// Of an album, or a picture from a video.
    pub fn cover(&self) -> String {
        format!("{}/cover", self.0)
    }

    /// A picture from a video, by its time in milliseconds.
    pub fn frame(&self, time: u32) -> String {
        format!("{}/frame/{time}", self.0)
    }

    /// A file beside a video.
    pub fn subtitles(&self, id: u64) -> String {
        format!("{}/subtitles/{id:x}", self.0)
    }
}

/// Where the contents of a file are.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Place {
    Here,
    /// Only in the cloud; reading would download them.
    Cloud,
    /// On a location that is not connected.
    Away,
}

/// A file that may have a picture, as it is now.
struct Item {
    path: PathBuf,
    /// `None` when its location cannot say.
    version: Option<Version>,
    place: Place,
}

/// Under which a thumbnail is kept that is no picture of the contents. Once they are here, it
/// must not stand for them.
fn thumbnail_key(path: &Path) -> Key {
    key_of_part(path, "thumbnail", 0)
}

/// Whether a file cannot be reached, which is not the same as one that is gone: a drive that was
/// unplugged has no files either.
fn is_away(path: &Path, error: &std::io::Error) -> bool {
    match ErrorInfo::from_io(error).code {
        ErrorCode::Offline => true,
        ErrorCode::NotFound => {
            let root = path.ancestors().last().filter(|root| root.has_root());
            root.is_some_and(|root| std::fs::metadata(root).is_err())
        }
        _ => false,
    }
}

pub fn register_isolated(services: &mut Services) {
    isolated::register(services);
}

pub fn register(media: &Arc<Media>, builder: &mut Builder) {
    let this = media.clone();
    builder.command::<GetVisuals>(move |context, params| {
        let paths = paths_of(context, &params.items)?;
        this.requests.run(context, params.request, |cancel| {
            let items = this.pictures.visuals(context, paths, cancel)?;
            Ok(Visuals { items })
        })
    });
    let this = media.clone();
    builder.command::<Release>(move |context, params| {
        let pictures = &this.pictures;
        pictures.released.add(&params.urls, context.arrived_ms());
        pictures.turns.look();
        pictures.drawing.look();
        Ok(Empty {})
    });
    let this = media.clone();
    builder.command::<GetCacheInfo>(move |context, _| Ok(cache_info(this.pictures.cache(context))));
    let this = media.clone();
    builder.command::<ClearCache>(move |context, _| {
        let cache = this.pictures.cache(context);
        cache.clear();
        this.pictures.tokens.forget_paths();
        Ok(cache_info(cache))
    });
    let this = media.clone();
    builder.on::<SettingsChanged>(move |_, changed| {
        let reset = changed.reset.iter().any(|key| key == LIMIT_SETTING);
        if (reset || changed.values.contains_key(LIMIT_SETTING))
            && let Some(cache) = this.pictures.cache.get()
        {
            cache.set_limit(limit_in(&changed.values));
        }
    });
    let this = media.clone();
    builder.resources(PICTURE_HOST, move |context, request| {
        let playable = this.pictures.playable(&this.playback, context, request);
        playable.unwrap_or_else(|| {
            let (previews, edits) = (&this.previews, &this.edits);
            this.pictures.answer(context, previews, edits, request)
        })
    });
}

/// An item that is gone has an empty path, so that the others keep their places.
fn paths_of(context: &Context, items: &[ItemRef]) -> Result<Vec<PathBuf>> {
    if items.len() > MOST_ITEMS {
        return Err(ErrorCode::InvalidRequest.into());
    }
    let path = |item| context.path_of(item).unwrap_or_default();
    Ok(items.iter().map(path).collect())
}

fn cache_info(cache: &Cache) -> CacheInfo {
    let (bytes, limit) = cache.size();
    CacheInfo {
        bytes: bytes as f64,
        limit_bytes: limit as f64,
    }
}

fn limit_in(settings: &BTreeMap<String, gf_runtime::EventData>) -> Option<u64> {
    settings.get(LIMIT_SETTING)?.as_u64()
}

/// The one place that decides whether pictures of a file may be shown, for the folders that
/// the user excludes from search and preview (12.12). They are kept by the search module; as
/// long as it does not offer them, everything may be read.
pub fn may_read(_path: &Path) -> bool {
    true
}

impl Pictures {
    pub fn new(program: Option<PathBuf>, data: Option<PathBuf>) -> Self {
        let processors = std::thread::available_parallelism().map_or(4, Into::into);
        let processes = processors.min(MOST_PROCESSES);
        let workers = Workers::new(Profile::Files, processes);
        Self {
            workers: match program {
                Some(program) => workers.program(program),
                None => workers,
            },
            turns: turns::Turns::new(processes),
            drawing: turns::Turns::new(PAGES),
            decoding: turns::Flights::default(),
            tokens: tokens::Tokens::default(),
            released: released::Released::default(),
            data,
            cache: OnceLock::new(),
        }
    }

    pub fn stop(&self) {
        if let Some(cache) = self.cache.get() {
            cache.close(Duration::from_millis(800));
        }
    }

    fn cache(&self, context: &Context) -> &Cache {
        self.cache.get_or_init(|| {
            let data = self.data.clone().unwrap_or_else(gf_runtime::data_folder);
            let cache = Cache::open(data.join("cache").join("pictures.db"));
            let settings = context.call::<GetSettings>(Empty {});
            if let Some(limit) = settings.ok().and_then(|all| limit_in(&all.values)) {
                cache.set_limit(Some(limit));
            }
            cache
        })
    }

    /// Address of a file for a preview, which has read its `facts` if it is a picture. `None`
    /// without a source of random numbers.
    pub fn address(&self, path: &Path, version: Version, facts: Option<Facts>) -> Option<Address> {
        let token = match (self.tokens.known(path, version), facts) {
            // Decoding has told more, or nothing is asked about the picture.
            (Some((token, known)), facts)
                if facts.is_none()
                    || !matches!(
                        known.state,
                        State::Unknown | State::Nothing | State::Thumbnail
                    ) =>
            {
                token
            }
            (_, facts) => {
                let facts = facts.unwrap_or(Facts::without_picture(State::Unknown));
                self.tokens.give(path, version, facts)?
            }
        };
        Some(Address(format!("{ORIGIN}/{token}")))
    }

    /// Another address for the same version of the same file. The old one stays valid.
    pub fn another_address(&self, address: &str) -> Option<String> {
        let token = self.tokens.renew(token_of(address))?;
        Some(format!("{ORIGIN}/{token}"))
    }

    /// Whether decoding the picture of a file has failed before.
    pub fn is_damaged(&self, path: &Path, version: Version) -> bool {
        let known = self.tokens.known(path, version);
        known.is_some_and(|(_, facts)| facts.state == State::Damaged)
    }

    /// Address and size of the pictures of some files, in the same order. An empty path or a
    /// file without a picture has none. Fails only when it is cancelled.
    pub fn visuals(
        &self,
        context: &Context,
        paths: Vec<PathBuf>,
        cancel: &CancelToken,
    ) -> Result<Vec<VisualInfo>> {
        let items = look_at(paths, cancel)?;
        let mut visuals: Vec<_> = items.iter().map(|_| nothing()).collect();
        // Files of which this process knows nothing yet. Those that are not here are asked for
        // every time: what is at hand of them may be gone.
        let mut unknown = Vec::new();
        let mut distant = Vec::new();
        for (at, item) in items.iter().enumerate() {
            let Some(item) = item else { continue };
            let Some(version) = item.version.filter(|_| item.place == Place::Here) else {
                distant.push((at, item));
                continue;
            };
            match self.tokens.known(&item.path, version) {
                Some((token, facts))
                    if !matches!(facts.state, State::Unknown | State::Thumbnail) =>
                {
                    visuals[at] = visual(Some(token), facts);
                }
                _ => unknown.push((at, item, version)),
            }
        }
        if unknown.is_empty() && distant.is_empty() {
            return Ok(visuals);
        }
        let cache = self.cache(context);
        let mut show = |at: usize, item: &Item, version, facts: Facts| {
            let token = self.tokens.give(&item.path, version, facts);
            visuals[at] = visual(token, facts);
        };
        let keys: Vec<_> = unknown
            .iter()
            .map(|(_, item, version)| (key_of(&item.path), *version))
            .collect();
        let mut missing = Vec::new();
        for ((at, item, version), facts) in unknown.into_iter().zip(cache.facts(&keys)) {
            match facts {
                Some(facts) => show(at, item, version, facts),
                None => missing.push((at, item, version)),
            }
        }
        for (at, item) in distant {
            match at_hand(cache, item) {
                Some((version, facts)) => show(at, item, version, facts),
                // Windows may have a thumbnail.
                None => missing.extend(
                    item.version
                        .filter(|_| item.place == Place::Cloud)
                        .map(|version| (at, item, version)),
                ),
            }
        }
        let files: Vec<_> = missing.iter().map(|(_, item, _)| &*item.path).collect();
        let measured = self.measure(context.arrived_ms(), &files, cancel);
        for ((at, item, version), (facts, cover)) in missing.into_iter().zip(measured) {
            // The one that hangs may only have been unlucky, so the disk does not learn it.
            if let Some(facts) = facts {
                keep(cache, &item.path, version, facts, cover.map(Arc::new));
            }
            let facts = facts.unwrap_or(Facts::without_picture(State::Damaged));
            // A failure would say nothing about contents that are not here.
            let has_picture = !matches!(facts.state, State::Unknown | State::Damaged);
            if item.place == Place::Here || has_picture {
                show(at, item, version, facts);
            }
        }
        // What was read is known when the interface asks again.
        cancel.check()?;
        Ok(visuals)
    }

    /// Reads the files in the separate process, several at the same time. `None` for those at
    /// which it hangs.
    fn measure(
        &self,
        arrived: f64,
        files: &[&Path],
        cancel: &CancelToken,
    ) -> Vec<(Option<Facts>, Option<Stored>)> {
        let batches: Vec<_> = files.chunks(BATCH).collect();
        let done = in_parallel(&batches, MOST_PROCESSES, |batch| {
            self.measure_batch(arrived, batch, cancel)
        });
        done.into_iter().flatten().collect()
    }

    fn measure_batch(
        &self,
        arrived: f64,
        files: &[&Path],
        cancel: &CancelToken,
    ) -> Vec<(Option<Facts>, Option<Stored>)> {
        let paths: Vec<_> = files.iter().map(|&path| FilePath::from(path)).collect();
        let measure = |paths: &[FilePath]| {
            let turn = self.turns.take(arrived, &|| cancel.is_cancelled());
            let _turn = turn.ok_or(Failure::Cancelled)?;
            let answer = self.workers.call::<Measure>(&paths.to_vec(), cancel)?;
            // Another number of files than was asked for is an answer that makes no sense.
            split(answer, paths.len()).ok_or(Failure::Crashed)
        };
        match measure(&paths) {
            Ok(measured) => return measured,
            // Says nothing about the files.
            Err(Failure::NotStarted(_) | Failure::Cancelled) => {
                let unknown = (Some(Facts::without_picture(State::Unknown)), None);
                return paths.iter().map(|_| unknown.clone()).collect();
            }
            Err(_) => {}
        }
        // One of them ended the process. Alone, each is responsible only for itself.
        let alone = |path| match measure(std::slice::from_ref(path)) {
            Ok(mut measured) => measured.swap_remove(0),
            Err(failure) => (after(&failure).map(Facts::without_picture), None),
        };
        paths.iter().map(alone).collect()
    }
}

/// Remembers what was measured, together with the picture that came along.
fn keep(cache: &Cache, path: &Path, version: Version, facts: Facts, cover: Option<Arc<Stored>>) {
    let key = match facts.state {
        State::Thumbnail => thumbnail_key(path),
        _ => key_of(path),
    };
    cache.keep_facts(key, version, facts);
    if let Some(cover) = cover {
        // A larger one than what Windows makes of a small document does not exist.
        let step = match facts.approximate {
            true => isolated::COVER,
            false => isolated::COVER.min(facts.longer_side()),
        };
        cache.keep_picture(key, version, step, cover);
    }
}

/// Version and size of a file whose contents are not here, if there is a picture in the cache.
fn at_hand(cache: &Cache, item: &Item) -> Option<(Version, Facts)> {
    // The size from the contents themselves comes first.
    [key_of(&item.path), thumbnail_key(&item.path)]
        .iter()
        .find_map(|key| {
            let version = item.version.or_else(|| cache.version(key))?;
            let facts = cache.facts(&[(*key, version)]).pop().flatten()?;
            let is_shown = facts.state.can_be_shown() && cache.has_picture(key, version);
            let state = State::Thumbnail;
            is_shown.then_some((version, Facts { state, ..facts }))
        })
}

/// What a failed call says about its only file. `None` when the process hung: the file may be
/// damaged, but another program may also have kept it waiting.
fn after(failure: &Failure) -> Option<State> {
    match failure {
        Failure::Refused(error) => Some(State::after(error.code)),
        Failure::Crashed => Some(State::Damaged),
        Failure::NoAnswer => None,
        Failure::Cancelled | Failure::NotStarted(_) => Some(State::Unknown),
    }
}

/// Assigns the covers to their files. The answer comes from a process that is not trusted.
fn split(
    answer: Answer<Vec<Measured>>,
    files: usize,
) -> Option<Vec<(Option<Facts>, Option<Stored>)>> {
    let mut rest = answer.bytes.as_slice();
    let mut all = Vec::with_capacity(files);
    for measured in answer.result {
        let cover = match measured.cover {
            Some(cover) => {
                let (bytes, next) = rest.split_at_checked(cover.length as usize)?;
                rest = next;
                Some(Stored {
                    encoding: cover.encoding,
                    bytes: bytes.to_owned(),
                })
            }
            None => None,
        };
        all.push((Some(measured.facts.checked()), cover));
    }
    (all.len() == files).then_some(all)
}

fn nothing() -> VisualInfo {
    VisualInfo {
        url: None,
        width: 0,
        height: 0,
        duration_ms: None,
        approximate: false,
    }
}

/// A file whose state is unknown keeps its address: it may be readable when it is shown.
fn visual(token: Option<String>, facts: Facts) -> VisualInfo {
    let token = token.filter(|_| facts.state.can_be_shown());
    VisualInfo {
        url: token.map(|token| format!("{ORIGIN}/{token}")),
        width: facts.width,
        height: facts.height,
        duration_ms: (facts.duration_ms > 0).then(|| facts.duration_ms.into()),
        approximate: facts.approximate,
    }
}

/// Whether a file of this kind is worth opening. A document may contain its first page.
fn may_have_picture(kind: FileKind) -> bool {
    matches!(
        kind,
        FileKind::Image
            | FileKind::Video
            | FileKind::Audio
            | FileKind::Document
            | FileKind::Spreadsheet
            | FileKind::Presentation
            | FileKind::Pdf
            | FileKind::Design
    )
}

fn kind_of(path: &Path) -> FileKind {
    let extension = path.extension().and_then(|text| text.to_str());
    extension.map_or(FileKind::Other, FileKind::of_extension)
}

/// Asks the system about files, without opening them, on threads that nobody has to wait for:
/// nothing interrupts a question to a server that does not answer. `None` for what has no
/// picture.
fn look_at(paths: Vec<PathBuf>, cancel: &CancelToken) -> Result<Vec<Option<Item>>> {
    let mut items: Vec<_> = paths.iter().map(|_| None).collect();
    let paths = Arc::new(paths);
    let next = Arc::new(AtomicUsize::new(0));
    let (found, news) = channel();
    for _ in 0..paths.len().min(LOOKERS) {
        let (paths, next, found) = (paths.clone(), next.clone(), found.clone());
        let look = move || {
            while let place = next.fetch_add(1, Ordering::Relaxed)
                && let Some(path) = paths.get(place)
            {
                if found.send((place, look_at_one(path))).is_err() {
                    return;
                }
            }
        };
        let _ = std::thread::Builder::new().name("look".into()).spawn(look);
    }
    drop(found);
    loop {
        cancel.check()?;
        match news.recv_timeout(LOOK) {
            Ok((place, item)) => items[place] = item,
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return Ok(items),
        }
    }
}

fn look_at_one(path: &Path) -> Option<Item> {
    if !may_have_picture(kind_of(path)) || !may_read(path) {
        return None;
    }
    let (version, place) = match std::fs::metadata(path) {
        Ok(metadata) if !metadata.is_file() => return None,
        Ok(metadata) => {
            let place = match crate::source::only_in_cloud(&metadata) {
                true => Place::Cloud,
                false => Place::Here,
            };
            (Some(Version::of(&metadata)), place)
        }
        Err(error) if is_away(path, &error) => (None, Place::Away),
        Err(_) => return None,
    };
    Some(Item {
        path: path.to_owned(),
        version,
        place,
    })
}

/// Does the same with every item on at most `threads` threads, and keeps their order. Few
/// items that take no time are not worth a thread.
fn in_parallel<'a, T: Sync, R: Send>(
    items: &'a [T],
    threads: usize,
    work: impl Fn(&'a T) -> R + Sync,
) -> Vec<R> {
    if items.len() < 2 || threads < 2 {
        return items.iter().map(work).collect();
    }
    let next = AtomicUsize::new(0);
    let done = Mutex::new(Vec::with_capacity(items.len()));
    let run = || {
        while let place = next.fetch_add(1, Ordering::Relaxed)
            && let Some(item) = items.get(place)
        {
            let result = work(item);
            let mut done = done.lock().unwrap_or_else(|e| e.into_inner());
            done.push((place, result));
        }
    };
    std::thread::scope(|scope| {
        for _ in 1..threads.min(items.len()) {
            // Without another thread this one does more.
            let _ = std::thread::Builder::new().spawn_scoped(scope, run);
        }
        run();
    });
    let mut done = done.into_inner().unwrap_or_else(|e| e.into_inner());
    done.sort_unstable_by_key(|(place, _)| *place);
    done.into_iter().map(|(_, result)| result).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_begin_with_the_host_of_the_contract() {
        assert_eq!(ORIGIN, format!("https://{PICTURE_HOST}"));
    }

    #[test]
    fn work_on_several_threads_keeps_its_order() {
        let numbers: Vec<u32> = (0..1000).collect();
        for threads in [1, 4] {
            let doubled = in_parallel(&numbers, threads, |n| n * 2);
            assert!(doubled.iter().copied().eq((0..1000).map(|n| n * 2)));
        }
    }

    #[test]
    fn an_answer_that_makes_no_sense_is_refused() {
        use isolated::{Cover, Encoding};
        let facts = Facts {
            state: State::Picture,
            width: 4,
            height: 3,
            duration_ms: 0,
            approximate: false,
        };
        let encoding = Encoding::Jpeg;
        let measured = |length| Measured {
            facts,
            cover: Some(Cover { encoding, length }),
        };
        let answer = |lengths: &[u32]| Answer {
            result: lengths.iter().copied().map(measured).collect(),
            bytes: vec![1, 2, 3],
        };
        let found = split(answer(&[1, 2]), 2).unwrap();
        assert_eq!(found[1].1.as_ref().unwrap().bytes, [2, 3]);
        assert!(split(answer(&[1, 3]), 2).is_none());
        assert!(split(answer(&[u32::MAX]), 1).is_none());
        assert!(split(answer(&[1]), 2).is_none());
        // Without a size there is nothing to lay out.
        let empty = Facts { width: 0, ..facts };
        assert_eq!(empty.checked().state, State::Damaged);
    }

    #[test]
    fn what_is_in_the_cache_is_at_hand_while_the_file_is_not() {
        let folder = std::env::temp_dir().join(format!("gf-at-hand-{}", std::process::id()));
        let cache = Cache::open(folder.join("pictures.db"));
        let version = Version {
            size: 5,
            modified: 7,
        };
        let facts = |state, width, approximate| Facts {
            state,
            width,
            height: 300,
            duration_ms: 0,
            approximate,
        };
        let cover = |byte| {
            Some(Arc::new(Stored {
                encoding: isolated::Encoding::Jpeg,
                bytes: vec![byte],
            }))
        };
        let [both, small, size_only] = ["both.jpg", "small.jpg", "size.jpg"].map(Path::new);
        let own = facts(State::Picture, 4000, false);
        let thumbnail = facts(State::Thumbnail, 256, true);
        keep(&cache, both, version, own, cover(1));
        keep(&cache, both, version, thumbnail, cover(2));
        keep(&cache, small, version, thumbnail, cover(2));
        keep(&cache, size_only, version, own, None);
        cache.settle(Duration::from_secs(20));
        let known = |path: &Path, version| {
            let place = Place::Away;
            let path = path.to_owned();
            at_hand(
                &cache,
                &Item {
                    path,
                    version,
                    place,
                },
            )
        };
        let as_thumbnail = facts(State::Thumbnail, 4000, false);
        // The version from the cache counts when the location cannot tell.
        for asked in [None, Some(version)] {
            assert_eq!(known(both, asked), Some((version, as_thumbnail)));
            assert_eq!(known(small, asked), Some((version, thumbnail)));
            assert_eq!(known(size_only, asked), None);
        }
        let changed = Version { size: 6, ..version };
        assert_eq!(known(both, Some(changed)), None);
        // The contents, once they are here, are not taken for the thumbnail.
        assert_eq!(cache.facts(&[(key_of(small), version)]), [None]);
        cache.close(Duration::from_secs(20));
        let _ = std::fs::remove_dir_all(&folder);
    }

    #[test]
    fn a_file_that_is_gone_is_not_away() {
        let away = |path: &str, kind| is_away(Path::new(path), &std::io::Error::from(kind));
        let missing = std::io::ErrorKind::NotFound;
        let here = std::env::temp_dir().join("gf-missing.jpg");
        assert!(!is_away(&here, &missing.into()));
        assert!(!away("missing.jpg", missing));
        assert!(away("missing.jpg", std::io::ErrorKind::NetworkDown));
        assert!(!away("missing.jpg", std::io::ErrorKind::PermissionDenied));
        // A drive that hardly any computer has.
        #[cfg(windows)]
        assert!(away("B:\\folder\\a.jpg", missing));
    }
}
