//! Memory and times of an index that is read in its file, for `examples/memory.rs`. Linux tells
//! apart memory of the process (`RssAnon`) and pages of files (`RssFile`); on Windows, only the
//! first one is part of `WorkingSetPrivate`.

use crate::clock;
use crate::disk::Found;
use crate::measure::{Random, TEXTS, milliseconds, once, store_with};
use crate::query::Pass;
use crate::store::{Id, ROOT, Store, flags};
use gf_contracts::search::SearchSort;
use gf_matcher::Name;
use std::fs::File;
use std::io::Result;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};

// What differs from the version that has everything in memory.

fn load(path: &Path) -> Result<Store> {
    Store::open(path, true)
}

fn write(store: &Store, path: &Path) -> Result<()> {
    store.write(&mut File::create(path)?, false)
}

/// Uses the file, and returns for how long searches had to wait.
fn swap(store: &mut Store, path: &Path) -> Result<f64> {
    let saved = load(path)?;
    let began = Instant::now();
    let old = store.replace(saved);
    let time = milliseconds(began);
    drop(old);
    Ok(time)
}

// The same for both.

fn status(name: &str) -> u64 {
    let status = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
    let line = status.lines().find_map(|line| line.strip_prefix(name));
    let number = line.and_then(|line| line.split_whitespace().nth(1)?.parse::<u64>().ok());
    number.unwrap_or(0) * 1024
}

fn mb(bytes: u64) -> f64 {
    bytes as f64 / 1e6
}

fn memory(when: &str, store: &Store) {
    let (own, files) = (status("RssAnon"), status("RssFile"));
    println!(
        "{when:<34} RssAnon {:>6.1} MB  RssFile {:>6.1} MB  Store::bytes {:>6.2} MB",
        mb(own),
        mb(files),
        mb(store.bytes() as u64)
    );
}

/// The most memory of the process until it is asked for.
struct Peak {
    most: Arc<AtomicU64>,
    ended: Arc<AtomicBool>,
}

impl Peak {
    fn start() -> Self {
        let (most, ended) = (Arc::<AtomicU64>::default(), Arc::<AtomicBool>::default());
        let peak = Self {
            most: most.clone(),
            ended: ended.clone(),
        };
        std::thread::spawn(move || {
            while !ended.load(Ordering::Relaxed) {
                most.fetch_max(status("RssAnon"), Ordering::Relaxed);
                std::thread::sleep(Duration::from_millis(1));
            }
        });
        peak
    }

    fn end(self) -> f64 {
        self.ended.store(true, Ordering::Relaxed);
        mb(self.most.load(Ordering::Relaxed))
    }
}

/// Enters names and saves them. With `part`, what is known is written whenever there is more
/// memory than that, or half of what is in the file.
pub fn make(path: &Path, names: usize, part: Option<usize>) -> Result<()> {
    let peak = Peak::start();
    let began = Instant::now();
    let mut parts = 0;
    let store = store_with(names, |store| {
        if part.is_some_and(|part| {
            store.len() % 1024 == 0 && store.bytes() > part.max(store.mapped() / 2)
        }) {
            parts += 1;
            let _ = write(store, path).and_then(|()| swap(store, path));
            let _ = std::fs::remove_file(path);
        }
    });
    println!(
        "{names} entered in {:.0} ms, written {parts} times, at most {:.1} MB",
        milliseconds(began),
        peak.end()
    );
    memory("entered", &store);
    save(store, path, "first save")
}

fn save(mut store: Store, path: &Path, what: &str) -> Result<()> {
    let new = path.with_extension("new");
    let peak = Peak::start();
    let began = Instant::now();
    write(&store, &new)?;
    let written = milliseconds(began);
    File::open(&new)?.sync_all()?;
    let synced = milliseconds(began);
    let waited = swap(&mut store, &new)?;
    let done = milliseconds(began);
    std::fs::rename(&new, path)?;
    println!(
        "{what}: written {written:.1} ms, on the drive {synced:.1} ms, in use {done:.1} ms; \
         write lock {waited:.4} ms; at most {:.1} MB",
        peak.end()
    );
    memory(what, &store);
    Ok(())
}

/// Loads, and times each search `rounds` times; prints the shortest and the median time.
pub fn searches(path: &Path, rounds: usize) -> Result<()> {
    let before = (status("RssAnon"), status("RssFile"));
    println!("before: {:.1} {:.1}", mb(before.0), mb(before.1));
    let mut times = vec![];
    for _ in 0..rounds {
        let began = Instant::now();
        drop(load(path)?);
        times.push(milliseconds(began));
    }
    times.sort_by(f64::total_cmp);
    println!("load\t{:.1}\t{:.1}", times[0], times[rounds / 2]);
    let store = load(path)?;
    memory("loaded", &store);
    // The tables of the matcher are made at the first search.
    let began = Instant::now();
    drop(Name::new("重庆"));
    println!("tables {:.1} ms", milliseconds(began));
    let sorts = [SearchSort::Name, SearchSort::Modified, SearchSort::Size];
    let texts = TEXTS.map(|text| (text, SearchSort::Relevance));
    let texts = texts.into_iter().chain(sorts.map(|sort| ("e", sort)));
    for (text, sort) in texts {
        for pass in [Pass::Strict, Pass::Similar] {
            if pass == Pass::Similar && once(&store, text, sort, Pass::Strict) >= 200 {
                continue;
            }
            let mut times: Vec<f64> = (0..rounds)
                .map(|_| {
                    let began = Instant::now();
                    once(&store, text, sort, pass);
                    milliseconds(began)
                })
                .collect();
            times.sort_by(f64::total_cmp);
            let pass = if pass == Pass::Strict { "" } else { " ~" };
            let (least, middle) = (times[0], times[rounds / 2]);
            println!("{text} {sort:?}{pass}\t{least:.2}\t{middle:.2}");
        }
    }
    memory("after the searches", &store);
    Ok(())
}

/// Lets go of the pages of the file, and with `drive` also of what the system has kept of it.
fn forget(store: &Store, path: &Path, drive: bool) -> Result<()> {
    use std::ffi::{c_int, c_void};
    use std::os::fd::AsRawFd;
    // SAFETY: as declared by POSIX for systems with 64 bits; the standard library links them.
    unsafe extern "C" {
        fn madvise(start: *mut c_void, length: usize, advice: c_int) -> c_int;
        fn posix_fadvise(file: c_int, offset: i64, length: i64, advice: c_int) -> c_int;
    }
    const DONTNEED: c_int = 4;
    let (start, length) = store.place();
    // SAFETY: the pages are those of a file that is only read, so they come back unchanged.
    unsafe { madvise(start.cast_mut().cast(), length, DONTNEED) };
    if drive {
        let file = File::open(path)?;
        file.sync_all()?;
        // SAFETY: the file is open.
        unsafe { posix_fadvise(file.as_raw_fd(), 0, 0, DONTNEED) };
    }
    Ok(())
}

/// Times the first search after the pages were taken away.
pub fn cold(path: &Path, rounds: usize) -> Result<()> {
    let store = load(path)?;
    println!("text\twarm\tpages gone\tread from the drive, shortest\tmedian\tRssFile");
    for text in ["e", "zy", "hcbs", "项目 2026", "nothing", "size:>200MB"] {
        let time = || {
            let began = Instant::now();
            once(&store, text, SearchSort::Relevance, Pass::Strict);
            milliseconds(began)
        };
        let mut times = [vec![], vec![], vec![]];
        let mut pages = 0;
        for _ in 0..rounds {
            time();
            times[0].push(time());
            forget(&store, path, false)?;
            times[1].push(time());
            forget(&store, path, true)?;
            let before = status("RssFile");
            times[2].push(time());
            pages = status("RssFile").saturating_sub(before);
        }
        times
            .iter_mut()
            .for_each(|times| times.sort_by(f64::total_cmp));
        println!(
            "{text}\t{:.1}\t{:.1}\t{:.1}\t{:.1}\t{:.1}",
            times[0][0],
            times[1][0],
            times[2][0],
            times[2][rounds / 2],
            mb(pages)
        );
    }
    // The same for a start: the file is not in the memory of the system.
    let mut times = vec![];
    for _ in 0..rounds {
        forget(&store, path, true)?;
        let began = Instant::now();
        drop(load(path)?);
        times.push(milliseconds(began));
    }
    times.sort_by(f64::total_cmp);
    println!(
        "load from the drive\t{:.1}\t{:.1}",
        times[0],
        times[rounds / 2]
    );
    Ok(())
}

fn found(store: &Store, id: Id) -> Found {
    let modified = store.modified_seconds(id);
    Found {
        name: store.name(id).to_owned(),
        fingerprint: store.fingerprint(id),
        folder: store.is_folder(id),
        flags: store.flags(id) & !flags::QUIET,
        size: store.size(id).unwrap_or(0),
        modified_ms: modified.map(|seconds| i64::from(seconds) * 1000),
    }
}

/// Changes a loaded index in one way and saves it.
pub fn change(path: &Path, what: &str, count: usize) -> Result<()> {
    let mut store = load(path)?;
    once(&store, "e", SearchSort::Relevance, Pass::Strict);
    let mut random = Random(0x9E37_79B9_7F4A_7C15);
    memory("loaded", &store);
    let before = status("RssAnon");
    let slots = store.slots() as usize;
    let began = Instant::now();
    match what {
        // As when everything is read again and nothing has changed.
        "again" => {
            for id in 1..store.slots() {
                let found = found(&store, id);
                store.put(store.parent(id), &found);
            }
            store.settle();
        }
        // Files far from each other, or next to each other, were written.
        "far" | "near" => {
            let first = random.below(slots - count - 1);
            for number in 0..count {
                let id = match what {
                    "far" => 1 + random.below(slots - 1),
                    _ => 1 + first + number,
                };
                let mut found = found(&store, id as Id);
                found.size += 1;
                found.modified_ms = Some(clock::start(clock::today()));
                store.put(store.parent(id as Id), &found);
            }
        }
        "new" | "gone" | "renamed" => {
            for number in 0..count {
                let id = (1 + random.below(slots - 1)) as Id;
                let name = format!("新建 report {number}.docx");
                match what {
                    "gone" => store.remove(id),
                    "renamed" => store.rename(id, store.parent(id), &name),
                    _ => {
                        let mut found = found(&store, id);
                        found.fingerprint = Name::new(&name).fingerprint();
                        (found.name, found.folder) = (name, false);
                        store.put(ROOT, &found);
                    }
                }
            }
            store.settle();
        }
        _ => return Ok(()),
    }
    let time = milliseconds(began);
    let own = status("RssAnon").saturating_sub(before);
    println!(
        "{what} {count}: {time:.1} ms, RssAnon +{:.2} MB, Store::bytes {:.2} MB",
        mb(own),
        mb(store.bytes() as u64)
    );
    let mut times: Vec<f64> = (0..7)
        .map(|_| {
            let began = Instant::now();
            once(&store, "zy", SearchSort::Relevance, Pass::Strict);
            milliseconds(began)
        })
        .collect();
    times.sort_by(f64::total_cmp);
    println!("zy after that: {:.1} ms", times[0]);
    save(store, &path.with_extension("changed"), "saved")
}
