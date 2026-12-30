//! Measures how long it takes to open, sort, group and filter folders, and how much memory that
//! needs.
//!
//! `cargo run --release -p gf-browse --example large_folder` makes folders with 1,000, 10,000
//! and 100,000 empty files inside `target` and deletes them at the end. Numbers as arguments
//! ask for other sizes. The path of a folder as the argument measures this one instead, and
//! nothing is written anywhere then. `--rounds 20` repeats everything 20 times, not 100.
//! When it is interrupted, `target/large-folder-…` stays and has to be deleted by hand.
//!
//! Only results from Windows count: other systems read folders and sort names with code that
//! exists for development alone.

use gf_browse::Browse;
use gf_contracts::browse::{
    ChineseCollation, CloseListing, GroupKey, ListingParams, OpenListing, OpenListingParams,
    RefreshListing, SetView, SetViewParams, SortKey, ViewSpec,
};
use gf_contracts::library::{
    GetFolderRecords, GetTags, ItemRecord, ItemRecords, LibraryChanged, Tag, TagColor, TagList,
};
use gf_contracts::ops::ItemsChanged;
use gf_contracts::{ErrorInfo, FileKind, ListingId, TaskId, path_text};
use gf_runtime::{Builder, Context, EventData, Module, Sink, WindowId, WindowTask, perf};
use std::alloc::{GlobalAlloc, Layout, System};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicIsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::Duration;

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

struct Counting;

static USED: AtomicIsize = AtomicIsize::new(0);
/// The most that was in use since somebody set this to `USED`.
static PEAK: AtomicIsize = AtomicIsize::new(0);

fn count(bytes: isize) {
    let used = USED.fetch_add(bytes, Ordering::Relaxed) + bytes;
    PEAK.fetch_max(used, Ordering::Relaxed);
}

// SAFETY: every call goes to the system allocator unchanged; only sizes are added up.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        count(layout.size() as isize);
        // SAFETY: the caller keeps the rules of `alloc`.
        unsafe { System.alloc(layout) }
    }
    unsafe fn realloc(&self, memory: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        count(size as isize - layout.size() as isize);
        // SAFETY: the memory came from `alloc` or from here, with the same layout.
        unsafe { System.realloc(memory, layout, size) }
    }
    unsafe fn dealloc(&self, memory: *mut u8, layout: Layout) {
        count(-(layout.size() as isize));
        // SAFETY: the memory came from `alloc` or `realloc` above, with the same layout.
        unsafe { System.dealloc(memory, layout) }
    }
}

#[global_allocator]
static ALLOCATOR: Counting = Counting;

/// When row orders arrived. The frames are dropped, so that only what the module keeps counts.
#[derive(Default)]
struct Window(Mutex<Orders>, Condvar);

#[derive(Default)]
struct Orders {
    count: usize,
    first_ms: f64,
    last_ms: f64,
    /// The last one said that the listing is complete.
    complete: bool,
}

impl Sink for Window {
    fn event(&self, _: Option<WindowId>, _: &'static str, _: EventData) {}
    fn frame(&self, _: WindowId, bytes: Vec<u8>) {
        let word = |at: usize| bytes.get(at * 4).copied();
        if word(1) == Some(2) {
            let mut orders = self.orders();
            orders.last_ms = perf::now_ms();
            if orders.count == 0 {
                orders.first_ms = orders.last_ms;
            }
            orders.count += 1;
            orders.complete = word(7) == Some(1);
            self.1.notify_all();
        }
    }
    fn run(&self, _: WindowId, _: WindowTask) {}
}

impl Window {
    fn orders(&self) -> MutexGuard<'_, Orders> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn wait(&self, done: impl Fn(&Orders) -> bool) -> Result<MutexGuard<'_, Orders>> {
        let limit = Duration::from_secs(60);
        let waiting = self
            .1
            .wait_timeout_while(self.orders(), limit, |o| !done(o));
        let (orders, waited) = waiting.map_err(|_| "a frame could not be received")?;
        if waited.timed_out() {
            return Err("the rows did not arrive within a minute".into());
        }
        Ok(orders)
    }
}

/// Stands for the library: one tag, which every hundredth item has.
struct Library(Vec<String>);

impl Module for Library {
    fn name(&self) -> &'static str {
        "library"
    }
    fn register(self: Arc<Self>, builder: &mut Builder) {
        builder.command::<GetTags>(|_, _| {
            Ok(TagList {
                tags: vec![Tag {
                    id: "tag".into(),
                    name: "tag".into(),
                    color: TagColor::Blue,
                    sidebar: true,
                }],
            })
        });
        builder.command::<GetFolderRecords>(move |_, _| {
            let items = self.0.iter().map(|path| ItemRecord {
                path: path.clone(),
                tags: vec!["tag".into()],
                ..ItemRecord::default()
            });
            Ok(ItemRecords {
                items: items.collect(),
            })
        });
    }
}

fn view(sort: SortKey) -> ViewSpec {
    ViewSpec {
        sort,
        descending: false,
        folders_first: true,
        group: None,
        show_hidden: true,
        show_protected: true,
        collation: ChineseCollation::Pinyin,
        filter: String::new(),
        kinds: vec![],
        tags: vec![],
        modified_after_ms: None,
        modified_before_ms: None,
    }
}

/// Each one follows the one before it, so what is measured is the change.
fn views() -> Vec<(&'static str, ViewSpec)> {
    let name = || view(SortKey::Name);
    let filtered = |text: &str| ViewSpec {
        filter: text.into(),
        ..name()
    };
    let grouped = |group| ViewSpec {
        group: Some(group),
        ..name()
    };
    vec![
        ("sort by date modified", view(SortKey::Modified)),
        ("sort by date created", view(SortKey::Created)),
        ("sort by size", view(SortKey::Size)),
        ("sort by type", view(SortKey::Kind)),
        ("sort by tag", view(SortKey::Tag)),
        ("group by date modified", grouped(GroupKey::Modified)),
        ("group by type", grouped(GroupKey::Kind)),
        ("group by size", grouped(GroupKey::Size)),
        ("group by tag", grouped(GroupKey::Tag)),
        ("group by first letter", grouped(GroupKey::Initial)),
        (
            "sort by name, descending",
            ViewSpec {
                descending: true,
                ..name()
            },
        ),
        ("sort by name", name()),
        (
            "Chinese by strokes",
            ViewSpec {
                collation: ChineseCollation::Stroke,
                ..name()
            },
        ),
        ("Chinese by pinyin", name()),
        ("filter: a", filtered("a")),
        ("filter: h", filtered("h")),
        ("filter: hc", filtered("hc")),
        ("filter: hua", filtered("hua")),
        ("filter: ybao", filtered("ybao")),
        ("filter: 画", filtered("画")),
        ("filter: 画册", filtered("画册")),
        ("filter: scan", filtered("scan")),
        ("filter: huace", filtered("huace")),
        // Similar names, and then none.
        ("filter: huaec", filtered("huaec")),
        ("filter: no such name", filtered("no such name")),
        (
            "filter: hc, by date modified",
            ViewSpec {
                filter: "hc".into(),
                ..view(SortKey::Modified)
            },
        ),
        (
            "filter by type",
            ViewSpec {
                kinds: vec![FileKind::Image],
                ..name()
            },
        ),
        (
            "filter by tag",
            ViewSpec {
                tags: vec!["tag".into()],
                ..name()
            },
        ),
    ]
}

/// Durations in milliseconds by name, in the order in which the names came up.
#[derive(Default)]
struct Times(Vec<(String, Vec<f64>)>);

impl Times {
    fn add(&mut self, name: &str, took: f64) {
        match self.0.iter_mut().find(|(other, _)| other == name) {
            Some((_, times)) => times.push(took),
            None => self.0.push((name.to_owned(), vec![took])),
        }
    }

    /// What the module has measured itself.
    fn add_marks(&mut self, during: &str) {
        for mark in perf::take() {
            if let Some(took) = mark
                .duration_ms
                .filter(|_| mark.name.starts_with("browse:"))
            {
                self.add(&format!("{during}: {}", mark.name), took);
            }
        }
    }

    fn print(self) {
        for (name, mut took) in self.0 {
            took.sort_by(f64::total_cmp);
            let at = |part: f64| took[((took.len() - 1) as f64 * part).round() as usize];
            let (p50, p95) = (at(0.5), at(0.95));
            println!(
                "  {name:<28} P50 {p50:7.2}  P95 {p95:7.2}  ({})",
                took.len()
            );
        }
    }
}

struct Measured<'a> {
    folder: &'a Path,
    window: Arc<Window>,
    context: Context,
    times: Times,
}

impl Measured<'_> {
    /// Returns once all rows are there.
    fn open(&mut self) -> Result<ListingId> {
        *self.window.orders() = Orders::default();
        let start = perf::now_ms();
        let opened = self.context.call::<OpenListing>(OpenListingParams {
            path: path_text(self.folder),
            view: view(SortKey::Name),
            elevated: false,
        });
        let listing = opened.map_err(failed)?.listing;
        let orders = self.window.wait(|orders| orders.complete)?;
        let (first, last) = (orders.first_ms - start, orders.last_ms - start);
        drop(orders);
        self.times.add("open: first rows", first);
        self.times.add("open: all rows", last);
        self.times.add_marks("open");
        Ok(listing)
    }

    fn close(&self, listing: ListingId) -> Result<()> {
        let closed = self.context.call::<CloseListing>(ListingParams { listing });
        closed.map_err(failed)?;
        Ok(())
    }

    fn views(&mut self, listing: ListingId) -> Result<()> {
        for (name, view) in views() {
            let by_tag = view.sort == SortKey::Tag;
            self.set_view(name, listing, view)?;
            if by_tag {
                self.change_tags()?;
            }
        }
        perf::take();
        Ok(())
    }

    fn set_view(&mut self, name: &str, listing: ListingId, view: ViewSpec) -> Result<()> {
        let start = perf::now_ms();
        let set = self
            .context
            .call::<SetView>(SetViewParams { listing, view });
        set.map_err(failed)?;
        self.times.add(name, perf::now_ms() - start);
        Ok(())
    }

    /// From the message of the library to the new order.
    fn change_tags(&mut self) -> Result<()> {
        let before = self.window.orders().count;
        let start = perf::now_ms();
        self.context.emit(LibraryChanged {
            tags: true,
            favorites: false,
            recent: false,
            searches: false,
            paths: vec![],
            more: false,
        });
        let last = self.window.wait(|orders| orders.count > before)?.last_ms;
        self.times.add("a tag changes", last - start);
        Ok(())
    }

    /// From a new or deleted file to the new order.
    fn changes(&mut self, rounds: usize) -> Result<()> {
        let new = self.folder.join("new file");
        for round in 0..rounds * 2 {
            // Changes that follow at once wait for each other.
            std::thread::sleep(Duration::from_millis(500));
            let before = self.window.orders().count;
            let start = perf::now_ms();
            let mut changed = ItemsChanged {
                task: TaskId(0),
                started_ms: 0,
                destination: None,
                created: vec![],
                moved: vec![],
                restored: vec![],
                removed: vec![],
            };
            if round % 2 == 0 {
                std::fs::File::create_new(&new)?;
                changed.created.push(path_text(&new));
            } else {
                std::fs::remove_file(&new)?;
                changed.removed.push(path_text(&new));
            }
            // As after an operation in the application, for systems that report nothing.
            self.context.emit(changed);
            let last = self.window.wait(|orders| orders.count > before)?.last_ms;
            self.times.add("one file changes", last - start);
            self.times.add_marks("one file");
        }
        Ok(())
    }
}

fn failed(error: ErrorInfo) -> String {
    format!("{error:?}")
}

/// `temporary` when files may be added to the folder.
fn measure(folder: &Path, rounds: usize, temporary: bool) -> Result<()> {
    let names = std::fs::read_dir(folder)?.map(|item| Ok(path_text(item?.path())));
    let names = names.collect::<std::io::Result<Vec<_>>>()?;
    let items = names.len();
    let library = Library(names.into_iter().step_by(100).collect());
    let window = Arc::new(Window::default());
    let runtime = Builder::new()
        .module(Browse::without_cache())
        .module(library)
        .build(window.clone());
    let mut measured = Measured {
        folder,
        window,
        context: runtime.context().for_window(WindowId(1)),
        times: Times::default(),
    };
    // Not counted: the first time, Windows reads the folder from the disk.
    let listing = measured.open()?;
    measured.close(listing)?;
    measured.times = Times::default();
    // What it takes is let go of in the background.
    std::thread::sleep(Duration::from_millis(500));

    let before = USED.load(Ordering::Relaxed);
    PEAK.store(before, Ordering::Relaxed);
    let listing = measured.open()?;
    let peak = PEAK.load(Ordering::Relaxed) - before;
    let opened = USED.load(Ordering::Relaxed) - before;
    for _ in 0..rounds {
        measured.views(listing)?;
        let start = perf::now_ms();
        let refreshed = measured
            .context
            .call::<RefreshListing>(ListingParams { listing });
        refreshed.map_err(failed)?;
        measured.times.add("refresh", perf::now_ms() - start);
        measured.times.add_marks("refresh");
    }
    if temporary {
        measured.changes(rounds.min(20))?;
    }
    let kept = USED.load(Ordering::Relaxed) - before;
    measured.close(listing)?;
    for _ in 1..rounds {
        let listing = measured.open()?;
        // What the filter needs to know about the names is found out now.
        let view = ViewSpec {
            filter: "h".into(),
            ..view(SortKey::Name)
        };
        measured.set_view("first filter", listing, view)?;
        measured.close(listing)?;
    }
    println!("{items} items, times in milliseconds");
    measured.times.print();
    let mb = |bytes: isize| bytes as f64 / 1e6;
    println!(
        "  memory: {:.1} MB open, {:.1} MB after all views, {:.1} MB at most while opening",
        mb(opened),
        mb(kept),
        mb(peak)
    );
    Ok(())
}

/// Deleted when it goes out of scope.
struct Temporary(PathBuf);

impl Drop for Temporary {
    fn drop(&mut self) {
        if let Err(error) = std::fs::remove_dir_all(&self.0) {
            eprintln!("{} is still there: {error}", self.0.display());
        }
    }
}

impl Temporary {
    fn new(files: usize) -> Result<Self> {
        const WORDS: [&str; 16] = [
            "秋季", "画册", "预算", "版式", "重庆", "素材", "照片", "合同", "report", "final",
            "photo", "scan", "Design", "notes", "备份", "报价",
        ];
        const ENDS: [&str; 8] = [".docx", ".jpg", ".png", ".pdf", ".txt", ".mp4", ".json", ""];
        let project = Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("..");
        if !project.join("Cargo.toml").exists() {
            return Err("without the project next to it, a folder must be named".into());
        }
        let target = project.join("target");
        std::fs::create_dir_all(&target)?;
        // Fails when there is one already, so nothing else is ever measured or deleted.
        let folder = target.join(format!("large-folder-{}-{files}", std::process::id()));
        std::fs::create_dir(&folder)?;
        let folder = Self(folder);
        for i in 0..files {
            let word = |by: usize| WORDS[(i / by) % WORDS.len()];
            let end = ENDS[i % ENDS.len()];
            std::fs::File::create_new(folder.0.join(format!("{}_{} {i}{end}", word(1), word(7))))?;
        }
        let found = std::fs::read_dir(&folder.0)?.count();
        if found != files {
            return Err(format!("{found} files instead of {files}").into());
        }
        Ok(folder)
    }
}

fn main() -> Result<()> {
    let mut rounds = 100;
    let mut sizes = vec![];
    let mut folder = None;
    let mut arguments = std::env::args_os().skip(1);
    while let Some(argument) = arguments.next() {
        let number = |text: &std::ffi::OsStr| text.to_str()?.parse::<usize>().ok();
        if argument == "--rounds" {
            let next = arguments.next().and_then(|text| number(&text));
            rounds = next.filter(|&n| n > 0).ok_or("--rounds needs a number")?;
        } else if let Some(size) = number(&argument) {
            sizes.push(size);
        } else {
            folder = Some(PathBuf::from(argument));
        }
    }
    if !cfg!(windows) {
        println!("Only results from Windows count. These show no more than a direction.");
    }
    perf::keep();
    if let Some(folder) = folder {
        return measure(&folder, rounds, false);
    }
    if sizes.is_empty() {
        sizes = vec![1_000, 10_000, 100_000];
    }
    for size in sizes {
        measure(&Temporary::new(size)?.0, rounds, true)?;
    }
    Ok(())
}
