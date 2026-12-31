//! Bins of drives that are folders in fact, so that any computer has some.

use super::records::{self, read_all, records, remove};
use super::*;
use crate::disk::since_1601;
use crate::paths::{exact, shown};
use bins::Drives;
use gf_contracts::browse::ChineseCollation;
use gf_contracts::ops::{RecycleBinChanged, RecycledQuery, RecycledSortKey};
use gf_contracts::{ErrorCode, FileKind};
use std::collections::HashSet;
use std::fs;
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant, UNIX_EPOCH};

const SECOND: i64 = 10_000_000;

struct Folder(PathBuf);

impl Folder {
    fn new() -> Self {
        static LAST: AtomicUsize = AtomicUsize::new(0);
        let name = format!(
            "gf-bins-{}-{}",
            std::process::id(),
            LAST.fetch_add(1, Relaxed)
        );
        let folder = std::env::temp_dir().join(name);
        // Left behind by a run that was stopped.
        let _ = fs::remove_dir_all(&folder);
        for drive in ["C", "D", "E"] {
            fs::create_dir_all(folder.join(drive)).unwrap();
        }
        Self(exact(&folder).unwrap())
    }

    fn drive(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

struct Pretended(Vec<PathBuf>);

impl Drives for Pretended {
    fn roots(&self) -> Vec<PathBuf> {
        self.0.clone()
    }

    fn settings(&self, root: &Path) -> Settings {
        Settings {
            enabled: !root.ends_with("D"),
            capacity: root.ends_with("C").then_some(1000),
        }
    }
}

pub fn start() -> i64 {
    since_1601(1_800_000_000_000)
}

/// Puts an item with its record where the bin of a drive would have it.
fn put_sized(root: &Path, ending: &str, original: &Path, deleted: i64, size: u64) -> PathBuf {
    let bin = root.join(BIN).join(user().unwrap());
    fs::create_dir_all(&bin).unwrap();
    let name = crate::names::wide(shown(original).as_ref());
    let name: Vec<u16> = name.into_iter().chain([0]).collect();
    let mut bytes = 2u64.to_le_bytes().to_vec();
    bytes.extend(size.to_le_bytes());
    bytes.extend(deleted.to_le_bytes());
    bytes.extend((name.len() as u32).to_le_bytes());
    bytes.extend(name.iter().flat_map(|unit| unit.to_le_bytes()));
    let record = bin.join(format!("$I{ending}"));
    fs::write(&record, bytes).unwrap();
    let time = UNIX_EPOCH + Duration::from_nanos((deleted - since_1601(0)) as u64 * 100);
    let file = fs::File::options().write(true).open(record).unwrap();
    file.set_modified(time).unwrap();
    let place = bin.join(format!("$R{ending}"));
    fs::write(&place, "").unwrap();
    place
}

pub fn put(root: &Path, ending: &str, original: &Path, deleted: i64) -> PathBuf {
    put_sized(root, ending, original, deleted, 7)
}

/// Changes the bin of a drive, which then has another time also where files are written faster
/// than times change.
fn noticeably(root: &Path, change: impl FnOnce()) {
    let before = records::stamp(root);
    change();
    let probe = root.join(BIN).join(user().unwrap()).join("probe");
    while records::stamp(root) == before {
        std::thread::sleep(Duration::from_millis(1));
        fs::write(&probe, "").unwrap();
        fs::remove_file(&probe).unwrap();
    }
}

fn query() -> RecycledQuery {
    RecycledQuery {
        scope: RecycleScope::All {},
        sort: RecycledSortKey::Deleted,
        descending: true,
        collation: ChineseCollation::Pinyin,
        filter: String::new(),
        kinds: vec![],
        deleted_after_ms: None,
        deleted_before_ms: None,
        limit: 200,
        after: None,
    }
}

fn bins(folder: &Folder) -> Bins {
    Bins::new(Box::new(Pretended(
        ["C", "D", "E"].map(|name| folder.drive(name)).into(),
    )))
}

fn names(bins: &Bins, query: &RecycledQuery) -> Vec<String> {
    let page = bins.page(query, &|| Ok(()), |_| {}).unwrap();
    page.items.into_iter().map(|item| item.name).collect()
}

/// All pages, with `between` called before each but the first.
fn ids(bins: &Bins, query: &RecycledQuery, mut between: impl FnMut(usize)) -> Vec<String> {
    let mut query = query.clone();
    let mut found = vec![];
    let mut pages = 0;
    loop {
        let page = bins.page(&query, &|| Ok(()), |_| {}).unwrap();
        found.extend(page.items.into_iter().map(|item| item.id));
        let Some(next) = page.next else {
            return found;
        };
        query.after = Some(next);
        pages += 1;
        between(pages);
    }
}

const KEYS: [RecycledSortKey; 5] = [
    RecycledSortKey::Name,
    RecycledSortKey::OriginalPath,
    RecycledSortKey::Deleted,
    RecycledSortKey::Kind,
    RecycledSortKey::Size,
];

/// 450 items on two drives, several of the same name, time and size.
fn many(folder: &Folder) -> Vec<PathBuf> {
    let place = |number: i64| {
        let drive = folder.drive(["C", "D"][number as usize % 2]);
        let kind = ["txt", "jpg", "zip"][number as usize % 3];
        let original = drive.join(format!("{}/{}.{kind}", number % 4, number % 50));
        let deleted = start() + number / 7 * SECOND;
        put_sized(
            &drive,
            &format!("{number:06}.{kind}"),
            &original,
            deleted,
            number as u64 / 9,
        )
    };
    (0..450).map(place).collect()
}

#[test]
fn pages_continue_for_every_order_also_when_the_last_item_is_gone() {
    let folder = Folder::new();
    many(&folder);
    let bins = bins(&folder);
    for sort in KEYS {
        for descending in [false, true] {
            let query = RecycledQuery {
                sort,
                descending,
                limit: 97,
                ..query()
            };
            let all = ids(&bins, &query, |_| {});
            assert_eq!(all.len(), 450, "{sort:?}");
            assert_eq!(all.iter().collect::<HashSet<_>>().len(), 450, "{sort:?}");
            // Longer pages than allowed are cut.
            let long = RecycledQuery {
                limit: 9999,
                ..query.clone()
            };
            assert_eq!(ids(&bins, &long, |_| {}), all, "{sort:?}");

            // Another view comes between, as when the interface reads the bin again, and the
            // last item of the first page is gone by then.
            let last = from_id(&all[96]);
            let record = record_of(&last).unwrap();
            let kept = (
                fs::read(&record).unwrap(),
                fs::metadata(&record).unwrap().modified(),
            );
            let root = last.ancestors().nth(3).unwrap();
            let paged = ids(&bins, &query, |pages| {
                if pages == 1 {
                    noticeably(root, || {
                        fs::remove_file(&last).unwrap();
                        fs::remove_file(&record).unwrap();
                    });
                    let whole = RecycledQuery {
                        after: None,
                        ..query.clone()
                    };
                    let page = bins.page(&whole, &|| Ok(()), |_| {}).unwrap();
                    assert_eq!(page.total_items, 449);
                }
            });
            assert_eq!(paged, all, "{sort:?}");
            noticeably(root, || {
                fs::write(&last, "").unwrap();
                fs::write(&record, kept.0).unwrap();
                let file = fs::File::options().write(true).open(&record).unwrap();
                file.set_modified(kept.1.unwrap()).unwrap();
            });
        }
    }
    let nonsense = RecycledQuery {
        after: Some("nonsense".into()),
        ..query()
    };
    let error = bins.page(&nonsense, &|| Ok(()), |_| {}).unwrap_err();
    assert_eq!(error.code, ErrorCode::InvalidRequest);
}

fn from_id(id: &str) -> PathBuf {
    crate::paths::from_text(id).unwrap()
}

#[test]
fn each_drive_has_its_own_bin() {
    let folder = Folder::new();
    many(&folder);
    let bins = bins(&folder);
    let all = bins.all(&|| Ok(()), |_| {}).unwrap().bins;
    let drive = |name| shown(&folder.drive(name));
    assert_eq!(
        all.iter().map(|bin| bin.drive.clone()).collect::<Vec<_>>(),
        ["C", "D", "E"].map(drive)
    );
    assert_eq!([225, 225, 0], [0, 1, 2].map(|n: usize| all[n].items));
    assert_eq!(
        [true, false, true],
        [0, 1, 2].map(|n: usize| all[n].enabled)
    );
    assert_eq!(
        [Some(1000.0), None, None],
        [0, 1, 2].map(|n: usize| all[n].capacity)
    );
    let bytes: u64 = (0..450).map(|number| number / 9).sum();
    assert_eq!(all[0].bytes + all[1].bytes, bytes as f64);

    let of = |drive: String| RecycledQuery {
        scope: RecycleScope::Drive { drive },
        ..query()
    };
    let found = ids(&bins, &of(drive("D")), |_| {});
    assert_eq!(found.len(), 225);
    assert!(found.iter().all(|id| id.starts_with(&drive("D"))));
    assert!(ids(&bins, &of(drive("E")), |_| {}).is_empty());
    let missing = bins.page(&of(drive("X")), &|| Ok(()), |_| {}).unwrap_err();
    assert_eq!(missing.code, ErrorCode::NotFound);
}

#[test]
fn only_the_exact_name_of_a_drive_stands_for_it() {
    let roots: Vec<PathBuf> = if cfg!(windows) {
        [r"\\?\C:\", r"\\?\D:\"].map(PathBuf::from).into()
    } else {
        ["/C", "/D"].map(PathBuf::from).into()
    };
    let of = |drive: &str| {
        let scope = RecycleScope::Drive {
            drive: drive.into(),
        };
        super::bins::choose(&roots, &scope)
    };
    let known = shown(&roots[1]);
    assert_eq!(of(&known).unwrap(), roots[1..]);
    let inside = roots[1].join("folder");
    let almost = [
        String::new(),
        known.to_lowercase(),
        known.trim_end_matches('\\').to_owned() + "/",
        format!("{known} "),
        shown(&inside),
        "D:".into(),
        "D".into(),
        "*".into(),
    ];
    for other in almost {
        assert_eq!(of(&other).unwrap_err().code, ErrorCode::NotFound, "{other}");
    }
    // Also the one that is switched off.
    let all = super::bins::choose(&roots, &RecycleScope::All {});
    assert_eq!(all.unwrap(), roots);
}

#[test]
fn conditions_choose_items_and_the_kinds_are_counted() {
    let folder = Folder::new();
    let root = folder.drive("C");
    fs::create_dir(root.join("there")).unwrap();
    fs::write(root.join("there/报告.docx"), "").unwrap();
    let item = |number: i64, original: &str| {
        put(
            &root,
            &format!("{number:06}"),
            &root.join(original),
            start() + number * SECOND,
        )
    };
    item(1, "there/报告.docx");
    item(2, "there/a10.txt");
    item(3, "gone/a9.txt");
    let folder_place = item(4, "there/报纸");
    fs::remove_file(&folder_place).unwrap();
    fs::create_dir(&folder_place).unwrap();
    let bins = bins(&folder);

    let page = bins.page(&query(), &|| Ok(()), |_| {}).unwrap();
    let states: Vec<_> = page
        .items
        .iter()
        .map(|item| (&*item.name, item.original_folder_exists, item.name_taken))
        .collect();
    assert_eq!(
        states,
        [
            ("报纸", true, false),
            ("a9.txt", false, false),
            ("a10.txt", true, false),
            ("报告.docx", true, true)
        ]
    );
    assert_eq!(page.items[0].kind, FileKind::Folder);

    let by_name = RecycledQuery {
        sort: RecycledSortKey::Name,
        descending: false,
        ..query()
    };
    if !cfg!(windows) || std::env::var_os("CI").is_some() {
        assert_eq!(names(&bins, &by_name)[..2], ["a9.txt", "a10.txt"]);
    }
    for filter in ["baog", "报告"] {
        let query = RecycledQuery {
            filter: filter.into(),
            ..query()
        };
        assert_eq!(names(&bins, &query), ["报告.docx"], "{filter}");
    }
    let query = RecycledQuery {
        kinds: vec![FileKind::Text],
        deleted_after_ms: Some(1_800_000_002_000),
        deleted_before_ms: Some(1_800_000_004_000),
        ..query()
    };
    let page = bins.page(&query, &|| Ok(()), |_| {}).unwrap();
    assert_eq!((page.total_items, page.total_bytes), (2, 14.0));
    let kinds = |page: &gf_contracts::ops::RecycledItems| -> Vec<_> {
        page.kinds
            .iter()
            .map(|kind| (kind.kind, kind.items))
            .collect()
    };
    assert_eq!(kinds(&page), [(FileKind::Text, 2)]);
    let query = RecycledQuery {
        deleted_after_ms: None,
        deleted_before_ms: None,
        ..query
    };
    let page = bins.page(&query, &|| Ok(()), |_| {}).unwrap();
    assert_eq!(page.total_items, 2);
    // Also those that `kinds` leaves out.
    assert_eq!(
        kinds(&page),
        [
            (FileKind::Folder, 1),
            (FileKind::Document, 1),
            (FileKind::Text, 2)
        ]
    );
}

#[test]
fn another_order_reads_nothing_and_a_new_item_is_read_alone() {
    let folder = Folder::new();
    let places = many(&folder);
    let bins = bins(&folder);
    let reads = |query: &RecycledQuery| {
        let checks = AtomicUsize::new(0);
        let count = || {
            checks.fetch_add(1, Relaxed);
            Ok(())
        };
        let page = bins.page(query, &count, |_| {}).unwrap();
        (page.total_items, checks.into_inner())
    };
    assert!(reads(&query()).1 > 450);
    for sort in KEYS {
        // One check for each group of items that is sorted.
        assert!(reads(&RecycledQuery { sort, ..query() }).1 < 10);
    }
    // Contents of a record are read once: this one is only listed again.
    let record = record_of(&places[0]).unwrap();
    let written = fs::metadata(&record).unwrap().modified().unwrap();
    fs::write(&record, "?").unwrap();
    let file = fs::File::options().write(true).open(&record).unwrap();
    file.set_modified(written).unwrap();
    put(
        &folder.drive("C"),
        "NEW",
        &folder.drive("C").join("new"),
        start(),
    );
    assert_eq!(reads(&query()).0, 451);
    fs::remove_file(&places[1]).unwrap();
    assert_eq!(reads(&query()).0, 450);
}

#[test]
fn reading_a_large_bin_can_be_cancelled_and_its_pages_come_at_once() {
    /// Creating more would take most of the time of all tests.
    const ITEMS: i64 = if cfg!(windows) { 2_000 } else { 10_000 };
    let folder = Folder::new();
    let root = folder.drive("C");
    for number in 0..ITEMS {
        let original = root.join(format!("{}/照片 {number}.jpg", number % 100));
        put(
            &root,
            &format!("{number:06}"),
            &original,
            start() + number * SECOND,
        );
    }
    let bins = bins(&folder);
    let stopped = bins.page(&query(), &|| Err(ErrorCode::Cancelled.into()), |_| {});
    assert_eq!(stopped.unwrap_err().code, ErrorCode::Cancelled);
    let time = |query: &RecycledQuery| {
        let start = Instant::now();
        let page = bins.page(query, &|| Ok(()), |_| {}).unwrap();
        (page.next, start.elapsed())
    };
    let (next, first) = time(&query());
    let second = time(&RecycledQuery {
        after: next,
        ..query()
    })
    .1;
    let sorted = time(&RecycledQuery {
        sort: RecycledSortKey::Name,
        ..query()
    })
    .1;
    println!("{ITEMS} items: first {first:?}, next {second:?}, by name {sorted:?}");
    // Several times what an optimised build needs.
    assert!(second < Duration::from_millis(50), "{second:?}");
}

fn listen(bins: &Bins) -> Receiver<(Instant, RecycleBinChanged)> {
    let (send, changes) = channel();
    let tell = move |change| {
        let _ = send.send((Instant::now(), change));
    };
    bins.all(&|| Ok(()), tell).unwrap();
    changes
}

#[test]
fn changes_are_told_at_most_once_a_second_until_the_end() {
    const LONG: Duration = Duration::from_secs(20);
    let folder = Folder::new();
    let bins = bins(&folder);
    let changes = listen(&bins);
    let add = |drive: &str, name: &str| {
        let root = folder.drive(drive);
        put(&root, name, &root.join(name), start())
    };
    // Also in a bin that did not exist yet.
    let first = add("C", "1");
    let (at, change) = changes.recv_timeout(LONG).unwrap();
    assert_eq!(change.drives, [shown(&folder.drive("C"))]);
    assert_eq!(names(&bins, &query()), ["1"]);
    for number in 0..5 {
        add("C", &format!("more{number}"));
        add("D", &format!("more{number}"));
        std::thread::sleep(Duration::from_millis(50));
    }
    let (next, change) = changes.recv_timeout(LONG).unwrap();
    assert!(next - at >= Duration::from_millis(990), "{:?}", next - at);
    assert_eq!(
        change.drives,
        ["C", "D"].map(|name| shown(&folder.drive(name)))
    );
    let page = bins.page(&query(), &|| Ok(()), |_| {}).unwrap();
    assert_eq!(page.total_items, 11);
    fs::remove_file(first).unwrap();
    changes.recv_timeout(LONG).unwrap();

    bins.stop();
    add("C", "late");
    let silent = changes.recv_timeout(Duration::from_millis(1500));
    assert!(silent.is_err(), "{silent:?}");
}

/// FAT32 and exFAT do not change the date of a folder when something is put into it. See
/// `windows_only` for such drives themselves.
#[cfg(not(windows))]
#[test]
fn changes_are_noticed_where_folders_keep_their_date() {
    let folder = Folder::new();
    let root = folder.drive("C");
    let first = put(&root, "a", &root.join("a"), start());
    let bins = bins(&folder);
    let changes = listen(&bins);
    assert_eq!(names(&bins, &query()), ["a"]);

    let bin = first.parent().unwrap();
    let date = fs::metadata(bin).unwrap().modified().unwrap();
    let unseen = |change: &dyn Fn()| {
        change();
        fs::File::open(bin).unwrap().set_modified(date).unwrap();
    };
    unseen(&|| {
        put(&root, "b", &root.join("b"), start());
    });
    assert_eq!(names(&bins, &query()).len(), 2);
    let (_, change) = changes.recv_timeout(Duration::from_secs(20)).unwrap();
    assert_eq!(change.drives, [shown(&root)]);
    unseen(&|| fs::remove_file(&first).unwrap());
    assert_eq!(names(&bins, &query()), ["b"]);
    changes.recv_timeout(Duration::from_secs(20)).unwrap();
}

#[test]
fn what_is_in_a_bin_is_recognised_whatever_the_path() {
    let inside = [
        "C:/$Recycle.Bin",
        "C:/$RECYCLE.BIN/S-1/$RAB",
        "mnt/$recycle.bin/$RAB/x",
    ];
    assert!(inside.iter().all(|path| is_inside(Path::new(path))));
    let outside = ["C:/Recycle.Bin/x", "C:/$Recycle.Bin.old/x", "C:/"];
    assert!(outside.iter().all(|path| !is_inside(Path::new(path))));
}

#[test]
fn the_records_tell_what_was_deleted_and_when() {
    let folder = Folder::new();
    let root = folder.drive("C");
    let original = root.join("a.txt");
    let start = start();
    let old = put(&root, "AAAAAA.txt", &original, start);
    let new = put(&root, "BBBBBB.txt", &original, start + 60 * SECOND);
    for number in 0..200 {
        let other = root.join(format!("{number}.txt"));
        put(&root, &format!("{number}.txt"), &other, start + 90 * SECOND);
    }
    // Without its item, without its record, and damaged.
    let alone = put(&root, "CCCCCC.txt", &original, start + 70 * SECOND);
    fs::remove_file(&alone).unwrap();
    fs::write(alone.with_file_name("$RDDDDDD.txt"), "").unwrap();
    fs::write(alone.with_file_name("$REEEEEE.txt"), "").unwrap();
    fs::write(alone.with_file_name("$IEEEEEE.txt"), "?").unwrap();

    let latest = |since| records::latest(&root, &original, since).unwrap();
    assert_eq!(latest(0).as_ref(), Some(&new));
    assert_eq!(latest(start + 60 * SECOND).as_ref(), Some(&new));
    // The only one of that name is older than the deletion in question.
    assert_eq!(latest(start + 61 * SECOND), None);
    assert_eq!(latest(start + 1000 * SECOND), None);
    fs::remove_file(&new).unwrap();
    assert_eq!(latest(0).as_ref(), Some(&old));
    assert_eq!(latest(start + SECOND), None);

    let found = records(&root, &|| Ok(())).unwrap();
    let mut items = read_all(&found, &|| Ok(())).unwrap();
    items.sort_by_key(|(_, item)| item.deleted);
    assert_eq!(items.len(), 201);
    let wanted = Recycled {
        place: old,
        original,
        folder: false,
        size: 7,
        deleted: start,
    };
    assert_eq!(items[0].1, wanted);

    let checks = AtomicUsize::new(0);
    let stopped = read_all(&found, &|| match checks.fetch_add(1, Relaxed) {
        0..50 => Ok(()),
        _ => Err(ErrorCode::Cancelled.into()),
    });
    assert_eq!(stopped.unwrap_err().code, ErrorCode::Cancelled);
    assert!(checks.into_inner() < 70);
}

#[test]
fn folders_in_folders_are_deleted_at_any_depth() {
    let folder = Folder::new();
    let top = folder.0.join("top");
    let mut deep = top.clone();
    for _ in 0..1800 {
        deep.push("d");
    }
    // Each level one by one: the usual function for all calls itself.
    let levels: Vec<&Path> = deep.ancestors().take(1801).collect();
    for level in levels.iter().rev() {
        fs::create_dir(level).unwrap();
    }
    fs::write(deep.join("file"), "1").unwrap();
    let doomed = top.clone();
    let work = move || {
        let mut steps = 0;
        let count = &mut || {
            steps += 1;
            Ok(())
        };
        remove(&*crate::disk::system(), &doomed, count).map(|()| steps)
    };
    // So little that a function that calls itself would not get far.
    let thread = std::thread::Builder::new().stack_size(128 << 10);
    let steps = thread.spawn(work).unwrap().join().unwrap();
    assert_eq!(steps.unwrap(), 1802);
    assert!(!top.exists());
}
