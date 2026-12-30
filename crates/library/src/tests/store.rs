//! What happens to the database file when it is missing, damaged or replaced.

use super::*;
use crate::store::{open, repair, trouble};
use rusqlite::params;

mod damage;
mod drive;

const DAY: Duration = Duration::from_secs(24 * 60 * 60);

impl Test {
    /// A stopped library with a tag, `count` notes and a backup of them.
    fn filled(name: &str, count: usize) -> Self {
        let test = Self::new(name);
        test.define(&["a"]);
        test.note_all((0..count).map(numbered));
        test.assign(r"D:\0", "a");
        test.settle();
        test.runtime.stop();
        test.renew_backup();
        assert_eq!(notes(&test.beside("backup")), count);
        test
    }

    fn beside(&self, name: &str) -> PathBuf {
        self.database().with_extension(format!("{name}.db"))
    }

    /// The files whose name starts like this one.
    fn files(&self, start: &str) -> Vec<PathBuf> {
        let folder = self.database().parent().unwrap().to_owned();
        let mut found: Vec<PathBuf> = fs::read_dir(folder)
            .unwrap()
            .map(|item| item.unwrap().path())
            .filter(|path| {
                let name = path.file_name().unwrap().to_string_lossy();
                name.starts_with(start)
            })
            .collect();
        found.sort();
        found
    }

    /// Notes that a new start finds.
    fn found(&self, count: usize) -> usize {
        let later = self.again();
        let found = (0..count)
            .filter(|&i| later.noted(&format!(r"D:\{i}")) == Some(note(i)))
            .count();
        later.runtime.stop();
        found
    }

    /// The database files that contain this text, whatever SQLite thinks of it.
    pub fn containing(&self, wanted: &str) -> Vec<PathBuf> {
        let mut found = self.files("library");
        found.retain(|file| {
            // They have only numbers of pages, or nothing, and can be locked.
            if text(file).ends_with("-shm") || text(file).ends_with(".lock") {
                return false;
            }
            let bytes = fs::read(file).unwrap();
            bytes
                .windows(wanted.len())
                .any(|part| part == wanted.as_bytes())
        });
        found
    }
}

fn back_up(file: &Path) {
    let _ = crate::store::back_up(file, &|| false);
}

fn note(i: usize) -> String {
    format!("note {i} {}", "text ".repeat(20))
}

/// The path of a note and its text.
fn numbered(i: usize) -> (String, String) {
    (format!(r"D:\{i}"), note(i))
}

fn notes(file: &Path) -> usize {
    let data = Connection::open(file).unwrap();
    data.query_row("SELECT count(note) FROM items", [], |row| {
        row.get::<_, i64>(0)
    })
    .unwrap() as usize
}

fn age(file: &Path, age: Duration) {
    let changed = fs::OpenOptions::new().write(true).open(file).unwrap();
    changed.set_modified(SystemTime::now() - age).unwrap();
}

/// Pages that a table or an index is stored in.
fn pages(file: &Path, name: &str) -> Vec<usize> {
    let data = Connection::open(file).unwrap();
    let mut find = data
        .prepare("SELECT pageno FROM dbstat WHERE name = ?1 AND pagetype = 'leaf' ORDER BY path")
        .unwrap();
    find.query_map([name], |row| row.get::<_, i64>(0))
        .unwrap()
        .map(|page| page.unwrap() as usize)
        .collect()
}

fn spoil(file: &Path, page: usize) {
    let mut bytes = fs::read(file).unwrap();
    bytes[(page - 1) * 4096..page * 4096].fill(0x5A);
    fs::write(file, bytes).unwrap();
}

#[test]
fn a_repair_that_was_interrupted_is_finished() {
    for empty in [false, true] {
        let test = Test::filled("interrupted", 50);
        let file = test.database();
        // The backup is older than what the repair has saved.
        let later = test.again();
        later.note(r"D:\50", &note(50));
        later.settle();
        later.runtime.stop();
        fs::copy(&file, test.beside("saved")).unwrap();
        fs::rename(&file, test.beside("damaged-1")).unwrap();
        if empty {
            fs::write(&file, "").unwrap();
        }
        assert_eq!(test.found(51), 51);
        assert!(!test.beside("saved").exists());
        assert_eq!(notes(&test.beside("backup")), 50);
    }
}

#[test]
fn a_missing_or_empty_database_is_restored_from_the_backup() {
    for empty in [false, true] {
        let test = Test::filled("missing", 50);
        let file = test.database();
        fs::remove_file(&file).unwrap();
        if empty {
            fs::write(&file, "").unwrap();
        }
        // It is worth nothing without its database, and would spoil another one.
        fs::write(test.database().with_extension("db-wal"), "stray").unwrap();
        let later = test.again();
        assert_eq!(later.tagged("a"), [r"D:\0"]);
        later.runtime.stop();
        assert_eq!(test.found(50), 50);
        assert_eq!(notes(&test.beside("backup")), 50);
    }
}

#[test]
fn a_backup_that_cannot_be_read_is_not_replaced_by_an_empty_database() {
    let test = Test::filled("unreadable", 5);
    let garbage = vec![0x5A; 20_000];
    fs::write(test.beside("backup"), &garbage).unwrap();
    fs::remove_file(test.database()).unwrap();
    let later = test.again();
    for _ in 0..2 {
        let error = later.ask::<GetTags>(Empty {}).unwrap_err();
        assert_eq!(error.code, ErrorCode::Corrupt);
    }
    later.runtime.stop();
    assert!(!test.database().exists());
    assert_eq!(fs::read(test.beside("backup")).unwrap(), garbage);
}

#[test]
fn processes_that_start_together_all_find_what_was_restored() {
    let test = Test::filled("together", 50);
    fs::remove_file(test.database()).unwrap();
    std::thread::scope(|scope| {
        for i in 0..6 {
            let test = &test;
            scope.spawn(move || {
                let later = test.again();
                assert_eq!(later.noted(r"D:\49"), Some(note(49)));
                later.note(&format!(r"E:\{i}"), "new");
                later.runtime.stop();
            });
        }
    });
    assert_eq!(notes(&test.database()), 56);
}

#[test]
fn content_that_disappears_stays_in_a_backup() {
    let test = Test::filled("disappears", 50);
    let file = test.database();
    let data = Connection::open(&file).unwrap();
    data.execute_batch("DELETE FROM items").unwrap();
    for day in 0..5 {
        data.execute(
            "INSERT INTO items (path, key, parent, note) VALUES (?1, ?1, '', 'x')",
            [day.to_string()],
        )
        .unwrap();
        for backup in test.files("library.backup") {
            let changed = fs::metadata(&backup).unwrap().modified().unwrap();
            age(
                &backup,
                SystemTime::now().duration_since(changed).unwrap() + DAY,
            );
        }
        back_up(&file);
        assert_eq!(notes(&test.beside("backup")), day + 1);
        let most = test
            .files("library.backup")
            .iter()
            .map(|file| notes(file))
            .max();
        assert_eq!(most, Some(50), "after {day} days");
    }
}

#[test]
fn damage_to_recent_items_and_searches_loses_nothing_else() {
    at_once(&["recent", "search_history"], |&table| {
        let test = Test::filled(&format!("damaged-{table}"), 20);
        let later = test.again();
        later.note_all((20..50).map(numbered));
        let path = later.file("opened.txt");
        later.open(&[&path]);
        let text = "searched".into();
        later.ask::<RecordSearch>(SearchText { text }).unwrap();
        later.settle();
        later.runtime.stop();
        let file = test.database();
        spoil(&file, pages(&file, table)[0]);

        let last = test.again();
        let limit = RecentQuery { limit: 9 };
        let searches = last.ask::<GetSearchHistory>(limit).unwrap().texts;
        // Only the table that is damaged starts anew.
        assert_eq!(last.recent().len(), usize::from(table != "recent"));
        assert_eq!(searches.len(), usize::from(table != "search_history"));
        last.runtime.stop();
        assert_eq!(test.found(50), 50);
    });
}

#[test]
fn what_a_damaged_page_held_comes_from_the_backup_and_the_rest_is_newer() {
    let test = Test::filled("merged", 400);
    let later = test.again();
    // Known to the backup with an older note.
    later.note(r"D:\399", "newer");
    later.note_all((400..500).map(numbered));
    later.define(&["a", "b"]);
    later.assign(r"D:\499", "b");
    later.settle();
    later.runtime.stop();
    let file = test.database();
    let leaves = pages(&file, "items");
    // Two that are not neighbours, so that neither end reaches what is between them.
    spoil(&file, leaves[1]);
    spoil(&file, leaves[4]);

    let last = test.again();
    assert_eq!(last.noted(r"D:\399").as_deref(), Some("newer"));
    assert_eq!(last.tagged("a"), [r"D:\0"]);
    assert_eq!(last.tagged("b"), [r"D:\499"]);
    last.runtime.stop();
    assert_eq!(test.found(500), 499);
    let data = Connection::open(&file).unwrap();
    let problems = data
        .prepare("SELECT * FROM pragma_foreign_key_check")
        .unwrap()
        .exists([])
        .unwrap();
    assert!(!problems);
}

#[test]
fn what_the_user_clears_is_in_no_file_any_more() {
    let test = Test::new("traces");
    let opened: Vec<String> = (0..60)
        .map(|i| test.file(&format!("secret-{i}-{}.txt", "x".repeat(i))))
        .collect();
    let opened: Vec<&str> = opened.iter().map(String::as_str).collect();
    test.open(&opened);
    for i in 0..60 {
        let text = format!("wanted-{i}");
        test.ask::<RecordSearch>(SearchText { text }).unwrap();
    }
    test.note(r"D:\kept", "kept note");
    test.settle();
    back_up(&test.database());
    // As a repair leaves it.
    fs::copy(test.database(), test.beside("damaged-1")).unwrap();
    assert!(test.beside("backup").exists());
    assert!(!test.containing("wanted-59").is_empty());

    let paths = vec![opened[30].to_owned()];
    test.ask::<ForgetRecent>(PathsParams { paths }).unwrap();
    assert_eq!(test.containing("secret-30-"), Vec::<PathBuf>::new());
    assert!(!test.containing("secret-31-").is_empty());

    test.ask::<ClearRecent>(ClearRecentParams::default())
        .unwrap();
    assert_eq!(test.containing("secret-"), Vec::<PathBuf>::new());
    test.ask::<ClearSearchHistory>(Empty {}).unwrap();
    assert_eq!(test.containing("wanted-"), Vec::<PathBuf>::new());
    assert!(!test.containing("kept note").is_empty());
}

/// The files in the folder of the database, to start again from the same state.
struct Files(Vec<(PathBuf, Vec<u8>)>);

impl Files {
    fn of(test: &Test) -> Self {
        let files = test.files("library").into_iter();
        Self(
            files
                .filter(|file| file.extension().unwrap() != "lock")
                .map(|file| (file.clone(), fs::read(file).unwrap()))
                .collect(),
        )
    }

    fn put_back(&self, test: &Test) {
        for file in test.files("library") {
            fs::remove_file(file).unwrap();
        }
        for (file, bytes) in &self.0 {
            fs::write(file, bytes).unwrap();
        }
    }
}

/// Adds notes that are only in the write-ahead log, as after a crash.
fn add_to_the_log(test: &Test, from: usize, to: usize) {
    let file = test.database();
    let later = test.again();
    for i in from..to {
        later.note(&format!(r"D:\{i}"), &note(i));
    }
    later.settle();
    let log = file.with_extension("db-wal");
    let crashed = (fs::read(&file).unwrap(), fs::read(&log).unwrap());
    later.runtime.stop();
    fs::write(&file, crashed.0).unwrap();
    fs::write(&log, crashed.1).unwrap();
}

/// Runs `act` again and again and interrupts it one step later each time: once so that nothing
/// works any more, as in a crash, and once so that only this step fails. Returns how many
/// steps there were.
fn interrupt(act: impl Fn(), check: impl Fn(u32)) -> u32 {
    for steps in 0..100 {
        let mut reached = false;
        for forever in [true, false] {
            trouble::STEPS.set(Some((steps, forever)));
            act();
            reached = match trouble::STEPS.take() {
                Some((left, _)) => forever && left == 0,
                None => true,
            };
            check(steps);
        }
        if !reached {
            return steps;
        }
    }
    panic!("it never succeeds");
}

#[test]
fn a_repair_can_stop_anywhere_without_losing_anything() {
    let test = Test::filled("steps", 30);
    add_to_the_log(&test, 30, 40);
    let file = test.database();
    let bytes = {
        // What is in the log must stay there, so the pages are looked up in a copy.
        let copy = test.folder.join("copy.db");
        fs::copy(&file, &copy).unwrap();
        spoil(&copy, pages(&copy, "recent")[0]);
        fs::read(&copy).unwrap()
    };
    fs::write(&file, bytes).unwrap();
    let damaged = Files::of(&test);
    let act = || {
        damaged.put_back(&test);
        let _ = repair(&file);
    };
    let steps = interrupt(act, |step| {
        repair(&file).unwrap();
        assert_eq!(test.found(40), 40, "stopped at step {step}");
        assert_eq!(notes(&test.beside("backup")), 30);
        assert!(!test.beside("saved").exists());
        // The damaged file is still there, with its log or with what was in it.
        let kept = test.containing(&note(39)).into_iter();
        let kept = kept.filter(|file| text(file).contains("damaged-"));
        assert_eq!(kept.count(), 1, "stopped at step {step}");
    });
    assert!(steps >= 5, "{steps}");
}

#[test]
fn a_restore_can_stop_anywhere_without_losing_anything() {
    let test = Test::filled("restore-steps", 30);
    let file = test.database();
    fs::remove_file(&file).unwrap();
    fs::write(file.with_extension("db-wal"), "stray").unwrap();
    let missing = Files::of(&test);
    let act = || {
        missing.put_back(&test);
        let _ = open(&file);
    };
    let steps = interrupt(act, |step| {
        assert_eq!(test.found(30), 30, "stopped at step {step}");
        assert_eq!(notes(&test.beside("backup")), 30);
    });
    assert!(steps >= 4, "{steps}");
}

#[test]
fn a_backup_can_stop_anywhere_and_the_last_one_stays() {
    let test = Test::filled("backup-steps", 30);
    add_to_the_log(&test, 30, 40);
    let file = test.database();
    let before = Files::of(&test);
    let act = || {
        before.put_back(&test);
        age(&test.beside("backup"), DAY + DAY);
        back_up(&file);
    };
    let steps = interrupt(act, |step| {
        let backups = test.files("library.backup");
        let most = backups.iter().map(|file| notes(file)).max();
        assert!(most >= Some(30), "stopped at step {step}");
        // The next one succeeds.
        for backup in &backups {
            age(backup, DAY + DAY);
        }
        back_up(&file);
        assert_eq!(notes(&test.beside("backup")), 40);
        assert!(notes(&test.beside("backup-previous")) >= 30);
    });
    assert!(steps >= 5, "{steps}");
}

#[test]
fn the_log_of_a_damaged_database_is_not_applied_to_the_next_one() {
    let test = Test::filled("log", 30);
    add_to_the_log(&test, 30, 60);
    let file = test.database();
    let log = file.with_extension("db-wal");
    let kept = fs::read(&log).unwrap();
    fs::write(&file, vec![0x5A; 20_000]).unwrap();
    repair(&file).unwrap();
    // The log alone has all pages that matter.
    assert_eq!(test.found(60), 60);
    let logs = test.files("library.damaged-").into_iter();
    let logs: Vec<PathBuf> = logs.filter(|file| text(file).ends_with("-wal")).collect();
    assert_eq!(logs.len(), 1);
    assert!(fs::read(&logs[0]).unwrap() == kept);
    let data = Connection::open(&file).unwrap();
    let answer: String = data
        .query_row("PRAGMA integrity_check", [], |row| row.get(0))
        .unwrap();
    assert_eq!(answer, "ok");
}

#[test]
fn a_repair_without_room_says_so_and_changes_nothing() {
    let test = Test::filled("full", 300);
    let file = test.database();
    spoil(&file, pages(&file, "recent")[0]);
    let before = Files::of(&test);
    trouble::PAGES.set(Some(20));
    let error = repair(&file).unwrap_err();
    trouble::PAGES.set(None);
    assert_eq!(error.code, ErrorCode::DiskFull);
    // What SQLite reports when there is no room for the file that connections share.
    let shared = rusqlite::ffi::Error::new(rusqlite::ffi::SQLITE_IOERR_SHMSIZE);
    let failure = Failure::from(rusqlite::Error::SqliteFailure(shared, None));
    assert_eq!(failure.info(&file).code, ErrorCode::DiskFull);
    let after = Files::of(&test).0.into_iter();
    // Reading makes files that SQLite shares between connections.
    let after: Vec<_> = after
        .filter(|(file, _)| file.extension().unwrap() == "db")
        .collect();
    assert!(after == before.0);
    assert_eq!(test.found(300), 300);
}

#[test]
fn a_copy_that_another_program_keeps_is_not_passed_over() {
    let test = Test::filled("kept", 5);
    let previous = test.beside("backup-previous");
    fs::copy(test.beside("backup"), previous).unwrap();
    fs::remove_file(test.database()).unwrap();
    let keeping = Connection::open(test.beside("backup")).unwrap();
    keeping.execute_batch("BEGIN EXCLUSIVE").unwrap();
    let later = test.again();
    let error = later.ask::<GetTags>(Empty {}).unwrap_err();
    assert_eq!(error.code, ErrorCode::InUse);
    assert!(!test.database().exists());
    drop(keeping);
    assert_eq!(later.noted(r"D:\4"), Some(note(4)));
}

#[cfg(windows)]
#[test]
fn a_database_that_another_program_keeps_is_not_replaced() {
    use std::os::windows::fs::OpenOptionsExt;
    let test = Test::filled("alone", 5);
    let keeping = fs::OpenOptions::new()
        .read(true)
        .share_mode(0)
        .open(test.database())
        .unwrap();
    let before = test.files("library.d").len();
    let later = test.again();
    assert!(later.ask::<GetTags>(Empty {}).is_err());
    assert_eq!(test.files("library.d").len(), before);
    drop(keeping);
    assert_eq!(later.noted(r"D:\4"), Some(note(4)));
}

#[test]
fn a_damaged_database_does_not_replace_the_backup() {
    let test = Test::filled("sound", 30);
    let file = test.database();
    let backup = test.beside("backup");
    age(&backup, DAY + DAY);
    let before = fs::read(&backup).unwrap();
    // Everything else can still be read.
    for name in ["items_parent", "recent"] {
        spoil(&file, pages(&file, name)[0]);
        back_up(&file);
        assert!(fs::read(&backup).unwrap() == before);
        assert_eq!(test.files("library.backup").len(), 1);
    }
}

#[test]
fn a_backup_is_made_once_a_day_and_only_after_a_change() {
    let test = Test::filled("daily", 5);
    let file = test.database();
    let backup = test.beside("backup");
    let state = || (notes(&backup), test.files("library.backup").len());
    let add = |name: &str| {
        let data = Connection::open(&file).unwrap();
        let add = "INSERT INTO items (path, key, parent, note) VALUES (?1, ?1, '', 'x')";
        data.execute(add, [name]).unwrap();
    };
    add("1");
    back_up(&file);
    assert_eq!(state(), (5, 1));
    age(&backup, DAY - Duration::from_secs(60));
    back_up(&file);
    assert_eq!(state(), (5, 1));

    age(&backup, DAY + DAY);
    age(&file, DAY + DAY + DAY);
    back_up(&file);
    assert_eq!(state(), (5, 1));

    add("2");
    back_up(&file);
    assert_eq!(state(), (7, 2));
    // It would never be old if the clock was wrong.
    let ahead = fs::OpenOptions::new().write(true).open(&backup).unwrap();
    ahead.set_modified(SystemTime::now() + 9 * DAY).unwrap();
    add("3");
    back_up(&file);
    assert_eq!(state(), (8, 2));
}

#[test]
fn a_backup_with_more_in_it_goes_after_a_month() {
    let test = Test::filled("month", 50);
    let (file, previous) = (test.database(), test.beside("backup-previous"));
    let data = Connection::open(&file).unwrap();
    data.execute_batch("DELETE FROM items").unwrap();
    // However old it was, the month begins when it is no longer the last one.
    age(&test.beside("backup"), 90 * DAY);
    back_up(&file);
    let next = || {
        data.execute_batch("UPDATE tags SET name = name || '-'")
            .unwrap();
        age(&test.beside("backup"), DAY + DAY);
        back_up(&file);
        notes(&previous)
    };
    assert_eq!(next(), 50);
    age(&previous, 29 * DAY);
    assert_eq!(next(), 50);
    age(&previous, 30 * DAY);
    assert_eq!(next(), 0);
}

#[test]
fn the_database_is_opened_so_that_changes_last_and_removals_are_final() {
    let test = Test::new("pragmas");
    test.define(&["a"]);
    let data = lock(&test.library.data);
    let ask = |name: &str| -> String {
        let data = data.as_ref().unwrap();
        data.query_row(&format!("PRAGMA {name}"), [], |row| {
            row.get(0).map(|value: rusqlite::types::Value| match value {
                rusqlite::types::Value::Text(text) => text,
                rusqlite::types::Value::Integer(number) => number.to_string(),
                other => format!("{other:?}"),
            })
        })
        .unwrap()
    };
    assert_eq!(ask("journal_mode"), "wal");
    assert_eq!(ask("synchronous"), "2");
    assert_eq!(ask("secure_delete"), "1");
    assert_eq!(ask("foreign_keys"), "1");
}

#[test]
fn clearing_does_not_wait_for_another_process_and_is_finished_later() {
    let test = Test::new("reader");
    let path = test.file("secret.txt");
    test.open(&[&path]);
    let other = Connection::open(test.database()).unwrap();
    other.execute_batch("BEGIN").unwrap();
    let seen: i64 = other
        .query_row("SELECT count(*) FROM recent", [], |row| row.get(0))
        .unwrap();
    assert_eq!(seen, 1);
    let start = Instant::now();
    test.ask::<ClearRecent>(ClearRecentParams::default())
        .unwrap();
    assert!(start.elapsed() < Duration::from_secs(1));
    assert!(test.recent().is_empty());
    assert!(!test.containing("secret").is_empty());
    drop(other);
    test.look();
    assert_eq!(test.containing("secret"), Vec::<PathBuf>::new());
}

#[test]
fn what_expired_is_in_no_file_any_more() {
    let test = Test::new("expired");
    let path = test.file("secret.txt");
    test.open(&[&path]);
    let text = "wanted".into();
    test.ask::<RecordSearch>(SearchText { text }).unwrap();
    {
        let data = lock(&test.library.data);
        let old = "UPDATE recent SET opened_ms = 1; UPDATE search_history SET at_ms = 1";
        data.as_ref().unwrap().execute_batch(old).unwrap();
    }
    test.look();
    assert_eq!(test.containing("secret"), Vec::<PathBuf>::new());
    assert_eq!(test.containing("wanted"), Vec::<PathBuf>::new());
}

#[test]
fn an_unfinished_repair_keeps_no_traces_and_ends_with_the_next_backup() {
    let test = Test::filled("left", 5);
    let later = test.again();
    let path = later.file("secret.txt");
    later.open(&[&path]);
    // The log is written to the file when the last connection closes.
    later.runtime.stop();
    let (saved, part) = (
        test.beside("saved"),
        test.database().with_extension("saved.part"),
    );
    fs::copy(test.database(), &saved).unwrap();
    fs::copy(test.database(), &part).unwrap();
    assert_eq!(test.containing("secret").len(), 3);

    let last = test.again();
    last.ask::<ClearRecent>(ClearRecentParams::default())
        .unwrap();
    assert_eq!(last.containing("secret"), Vec::<PathBuf>::new());
    assert_eq!(notes(&saved), 5);
    last.note(r"D:\5", &note(5));
    last.settle();
    assert!(!saved.exists());
    assert_eq!(notes(&test.beside("backup")), 6);
}

#[test]
fn few_damaged_files_are_kept_and_not_for_long() {
    let test = Test::filled("retention", 1);
    let now = now_ms();
    let day = DAY.as_millis() as i64;
    let name = |days: i64| test.beside(&format!("damaged-{}", now - days * day));
    let kept = |days: &[i64]| {
        let found = test.files("library.damaged-");
        assert_eq!(found.len(), days.len());
        assert!(days.iter().all(|&days| found.contains(&name(days))));
    };
    let later = test.again();
    assert_eq!(later.noted(r"D:\0"), Some(note(0)));
    later.settle();
    for days in [1, 5, 10, 31] {
        fs::write(name(days), "damaged").unwrap();
        fs::write(name(days).with_extension("db-wal"), "log").unwrap();
    }
    later.look();
    assert_eq!(test.files("library.damaged-").len(), 4);
    for days in [1, 5] {
        fs::remove_file(name(days).with_extension("db-wal")).unwrap();
    }
    kept(&[1, 5]);
    fs::remove_file(name(1)).unwrap();
    fs::write(name(31), "damaged").unwrap();
    later.look();
    kept(&[5]);
    // Those of which nothing is missing go first.
    for days in [1, 2] {
        let name = format!("damaged-{}-saved", now - days * day);
        fs::write(test.beside(&name), "saved").unwrap();
    }
    later.look();
    assert_eq!(test.files("library.damaged-").len(), 2);
    assert!(name(5).exists());
}

#[test]
fn a_file_that_moves_before_the_restore_is_followed() {
    let test = Test::filled("moves", 5);
    fs::remove_file(test.database()).unwrap();
    let later = test.again();
    later.happens(&[], &[(r"D:\4", r"E:\4")], &[]);
    assert_eq!(later.noted(r"E:\4"), Some(note(4)));
}

#[test]
fn items_that_are_lost_take_only_their_own_tags_with_them() {
    let test = Test::filled("lost", 5);
    let later = test.again();
    later.define(&["a", "b"]);
    let paths: Vec<String> = (0..600).map(|i| format!(r"E:\{i}")).collect();
    let (add, remove) = (strings(&["b"]), vec![]);
    later
        .ask::<AssignItemTags>(AssignTags { paths, add, remove })
        .unwrap();
    later.settle();
    later.runtime.stop();
    let file = test.database();
    // The index has the paths too.
    for name in ["items", "items_key"] {
        let leaves = pages(&file, name);
        spoil(&file, leaves[leaves.len() / 2]);
    }
    repair(&file).unwrap();

    let last = test.again();
    let left = last.tagged("b").len();
    assert!(left > 300 && left < 600, "{left}");
    assert_eq!(last.tagged("a"), [r"D:\0"]);
    last.runtime.stop();
    let data = Connection::open(&file).unwrap();
    let mut check = data
        .prepare("SELECT * FROM pragma_foreign_key_check")
        .unwrap();
    assert!(!check.exists([]).unwrap());
}

#[test]
fn a_list_of_recent_items_with_gaps_is_given_up() {
    let test = Test::new("gaps");
    let paths: Vec<String> = (0..200).map(|i| test.file(&format!("{i}.txt"))).collect();
    test.ask::<RecordOpened>(PathsParams { paths }).unwrap();
    test.note(r"D:\1", "kept");
    test.settle();
    test.runtime.stop();
    let file = test.database();
    let leaves = pages(&file, "recent");
    assert!(leaves.len() > 2);
    spoil(&file, leaves[1]);
    repair(&file).unwrap();
    let later = test.again();
    assert!(later.recent().is_empty());
    assert_eq!(later.noted(r"D:\1").as_deref(), Some("kept"));
}

#[test]
fn clearing_removes_damaged_files_that_would_be_kept_otherwise() {
    let test = Test::filled("clear-damaged", 5);
    fs::write(test.database(), vec![0x5A; 20_000]).unwrap();
    let later = test.again();
    assert_eq!(later.noted(r"D:\4"), Some(note(4)));
    later.look();
    assert_eq!(test.files("library.damaged-").len(), 1);
    later
        .ask::<ClearRecent>(ClearRecentParams::default())
        .unwrap();
    assert!(test.files("library.damaged-").is_empty());
    assert_eq!(later.noted(r"D:\4"), Some(note(4)));
}

#[test]
fn the_previous_backup_serves_when_the_last_one_cannot_be_read() {
    let test = Test::filled("previous", 5);
    let garbage = vec![0x5A; 20_000];
    let (file, backup) = (test.database(), test.beside("backup"));
    let previous = test.beside("backup-previous");
    fs::rename(&backup, &previous).unwrap();
    fs::write(&backup, &garbage).unwrap();
    fs::write(&file, &garbage).unwrap();
    assert_eq!(test.found(5), 5);

    // Without any that can be read, everything stays as it is.
    fs::remove_file(&previous).unwrap();
    fs::write(&file, &garbage).unwrap();
    assert_eq!(repair(&file).unwrap_err().code, ErrorCode::Corrupt);
    assert!(fs::read(&file).unwrap() == garbage);
    assert!(fs::read(&backup).unwrap() == garbage);
}

#[test]
fn a_finished_repair_is_put_in_place_without_more_room() {
    let test = Test::filled("room", 300);
    let file = test.database();
    fs::rename(&file, test.beside("saved")).unwrap();
    trouble::PAGES.set(Some(20));
    let opened = open(&file).is_ok();
    trouble::PAGES.set(None);
    assert!(opened);
    assert_eq!(test.found(300), 300);
}

/// Overwrites the only place with this text.
fn change_text(file: &Path, from: &str, to: &[u8]) {
    let mut bytes = fs::read(file).unwrap();
    let mut found = bytes.windows(from.len());
    let at = found.position(|part| part == from.as_bytes()).unwrap();
    bytes[at..at + to.len()].copy_from_slice(to);
    fs::write(file, bytes).unwrap();
}

/// Without damage, also in the texts.
fn is_sound(file: &Path) -> bool {
    let check = || -> rusqlite::Result<bool> {
        let data = Connection::open(file)?;
        let answer: String = data.query_row("PRAGMA integrity_check", [], |row| row.get(0))?;
        let mut sound = answer == "ok";
        for table in [
            "tags",
            "deleted_tags",
            "tag_changes",
            "items",
            "item_tags",
            "favorites",
            "hidden",
            "recent",
            "saved_searches",
            "search_history",
        ] {
            let mut find = data.prepare(&format!("SELECT * FROM {table} NOT INDEXED"))?;
            let width = find.column_count();
            let mut rows = find.query([])?;
            while let Some(row) = rows.next()? {
                for i in 0..width {
                    if let rusqlite::types::ValueRef::Text(text) = row.get_ref(i)? {
                        let text = std::str::from_utf8(text);
                        sound &= text.is_ok_and(|text| !text.contains('\0'));
                    }
                }
            }
        }
        Ok(sound)
    };
    check().unwrap_or(false)
}

#[test]
fn a_repair_ends_when_the_numbers_of_rows_are_out_of_order() {
    let test = Test::filled("order", 300);
    let file = test.database();
    let page = pages(&file, "items")[1];
    let mut bytes = fs::read(&file).unwrap();
    bytes[(page - 1) * 4096 + 1792..][..512].fill(0);
    fs::write(&file, bytes).unwrap();
    let (send, done) = std::sync::mpsc::channel();
    std::thread::spawn(move || send.send(repair(&file).map_err(|error| error.code)));
    assert_eq!(done.recv_timeout(Duration::from_secs(10)), Ok(Ok(())));
    assert_eq!(test.found(300), 300);
}

#[test]
fn a_text_that_cannot_be_read_does_not_hide_the_others() {
    at_once(
        &[(true, 0xFF), (false, 0xFF), (false, 0)],
        |&(has_backup, bad)| {
            let test = Test::filled(&format!("byte-{has_backup}-{bad}"), 5);
            let file = test.database();
            for i in 0..5 {
                let later = test.again();
                later.assign(&format!(r"D:\{i}"), "a");
            }
            if !has_backup {
                fs::remove_file(test.beside("backup")).unwrap();
            }
            change_text(&file, "note 3 ", &[bad]);
            if bad == 0 {
                // Requests can read it, so only the next backup notices.
                assert!(!is_sound(&file));
            }

            let later = test.again();
            assert_eq!(later.tagged("a").len(), 5);
            let paths = (0..5).map(|i| format!(r"D:\{i}")).collect();
            let records = later.ask::<GetRecords>(PathsParams { paths }).unwrap();
            assert_eq!(records.items.len(), 5);
            later.settle();
            let part = note(3).replacen('n', "\u{FFFD}", 1);
            let expected = if has_backup { note(3) } else { part };
            assert_eq!(later.noted(r"D:\3"), Some(expected));
            assert_eq!(later.noted(r"D:\4"), Some(note(4)));
            assert!(is_sound(&file));
            // Clearing removes only those of which nothing is missing.
            let kept = test.files("library.damaged-");
            assert!(kept.len() == 1 && !text(&kept[0]).contains("-saved"));

            // It does not keep what comes later from being backed up.
            later.note(r"D:\new", "typed after the damage");
            later.settle();
            later.runtime.stop();
            age(&test.beside("backup"), DAY + DAY);
            back_up(&file);
            assert_eq!(notes(&test.beside("backup")), 6);
        },
    );
}

#[test]
fn damage_that_no_request_meets_is_repaired_before_the_next_backup() {
    let test = Test::filled("silent", 5);
    let file = test.database();
    change_text(&file, "note 3 ", &[0xFF]);
    age(&test.beside("backup"), DAY + DAY);
    let later = test.again();
    later.note(r"D:\5", &note(5));
    later.settle();
    assert!(is_sound(&file));
    assert_eq!(later.noted(r"D:\3"), Some(note(3)));
    assert_eq!(notes(&test.beside("backup")), 6);
}

#[test]
fn values_that_mean_nothing_are_replaced() {
    for has_backup in [true, false] {
        let test = Test::filled("values", 2);
        let file = test.database();
        let later = test.again();
        let query = json!({ "text": "wanted" });
        let (id, name) = ("1".into(), "saved".into());
        let searches = vec![SavedSearch { id, name, query }];
        later
            .ask::<SetSavedSearches>(SavedSearches { searches })
            .unwrap();
        later.runtime.stop();
        fs::remove_file(test.beside("backup")).unwrap();
        if has_backup {
            back_up(&file);
        }
        change_text(&file, "rose", b"rosy");
        change_text(&file, r#"{"text":"wanted"}"#, b"[");

        let last = test.again();
        let tags = last.ask::<GetTags>(Empty {}).unwrap().tags;
        assert_eq!(tags.len(), 1);
        let is_rose = tags[0].color == TagColor::Rose;
        assert!(is_rose == has_backup && (is_rose || tags[0].color == TagColor::Gray));
        assert_eq!(last.tagged("a"), [r"D:\0"]);
        let saved = last.ask::<GetSavedSearches>(Empty {}).unwrap().searches;
        assert_eq!(saved[0].name, "saved");
        let wanted = if has_backup {
            json!({ "text": "wanted" })
        } else {
            json!({})
        };
        assert_eq!(saved[0].query, wanted);
    }
}

#[test]
fn a_repair_brings_together_what_belongs_to_one_file() {
    let test = Test::filled("moved", 5);
    let file = test.database();
    // Its own number says that the background moved the first one; there is a new file in its
    // place. A new tag has the name of one whose own number cannot be read.
    let change = |file: &Path, sql: &str| {
        let data = Connection::open(file).unwrap();
        data.execute_batch(sql).unwrap();
    };
    let known = "UPDATE items SET volume = 1, file = x'00', created_ns = 1 WHERE id = 1";
    change(&test.beside("backup"), known);
    change(
        &file,
        r"UPDATE items SET path = 'E:\0', key = 'E:\0', parent = 'E:' WHERE id = 1;
          INSERT INTO items (path, key, parent, note) VALUES ('D:\0', 'D:\0', 'D:', 'other');
          UPDATE items SET volume = 1, file = x'01', created_ns = 1 WHERE note = 'other'",
    );
    change(&file, known);
    let damaged = Files::of(&test);
    for (named, is_there) in [(true, true), (true, false), (false, true)] {
        damaged.put_back(&test);
        if !is_there {
            change(&file, "DELETE FROM items WHERE id = 1");
        }
        if !named {
            // Without numbers of files, the numbers of rows tell the two apart.
            let forget = "UPDATE items SET volume = NULL, file = NULL, created_ns = NULL";
            change(&file, forget);
            change(&test.beside("backup"), forget);
        }
        for name in ["item_tags", "item_tags_item"] {
            spoil(&file, pages(&file, name)[0]);
        }
        repair(&file).unwrap();
        let later = test.again();
        assert_eq!(later.noted(r"D:\0").as_deref(), Some("other"));
        assert_eq!(later.noted(r"E:\0"), is_there.then(|| note(0)));
        let tagged: &[&str] = if named && is_there { &[r"E:\0"] } else { &[] };
        assert_eq!(later.tagged("a"), tagged);
    }
}

#[test]
fn a_number_that_two_rows_have_gives_no_tag_to_the_wrong_one() {
    let test = Test::filled("twice", 5);
    let file = test.database();
    let later = test.again();
    later.assign(r"D:\4", "a");
    later.runtime.stop();
    let mut bytes = fs::read(&file).unwrap();
    // The number, 18 bytes that describe the values, and the path.
    let mut rows = bytes.windows(23);
    let at = rows
        .position(|row| row[0] == 4 && row[19..] == *br"D:\3")
        .unwrap();
    bytes[at] = 5;
    fs::write(&file, bytes).unwrap();
    for has_backup in [true, false] {
        if !has_backup {
            fs::remove_file(test.beside("backup")).unwrap();
        }
        let damaged = Files::of(&test);
        repair(&file).unwrap();
        let later = test.again();
        assert_eq!(later.noted(r"D:\3"), Some(note(3)));
        assert_eq!(later.noted(r"D:\4"), Some(note(4)));
        assert_eq!(later.tagged("a"), [r"D:\0"]);
        later.runtime.stop();
        damaged.put_back(&test);
    }
}

#[test]
fn a_log_without_its_database_does_not_go_to_an_older_one() {
    let test = Test::filled("stray", 5);
    fs::write(test.beside("damaged-1000"), "earlier").unwrap();
    fs::remove_file(test.database()).unwrap();
    fs::write(test.database().with_extension("db-wal"), "stray").unwrap();
    open(&test.database()).ok().unwrap();
    let left = test.files("library.damaged-");
    let logs: Vec<_> = left
        .iter()
        .filter(|file| text(file).ends_with("-wal"))
        .collect();
    assert_eq!(logs.len(), 1);
    assert!(!text(logs[0]).contains("damaged-1000"));
}

#[test]
fn a_tag_whose_id_cannot_be_read_comes_from_the_backup() {
    let test = Test::filled("tag", 3);
    let file = test.database();
    let data = Connection::open(&file).unwrap();
    // Also its index has the damage.
    data.execute_batch(
        "PRAGMA foreign_keys = OFF;
         UPDATE tags SET id = CAST(x'61FF' AS TEXT)",
    )
    .unwrap();
    drop(data);
    let later = test.again();
    assert_eq!(later.tagged("a"), [r"D:\0"]);
    assert_eq!(later.ask::<GetTags>(Empty {}).unwrap().tags.len(), 1);
}

#[test]
fn numbers_that_no_row_can_have_are_replaced() {
    for number in [i64::MAX, -5, 0] {
        let test = Test::filled("highest", 3);
        let file = test.database();
        fs::remove_file(test.beside("backup")).unwrap();
        let data = Connection::open(&file).unwrap();
        let add = r"INSERT INTO items (id, path, key, parent, note)
            VALUES (?1, 'D:\3', 'D:\3', 'D:', ?2)";
        data.execute(add, params![number, note(3)]).unwrap();
        drop(data);
        change_text(&file, "note 2 ", &[0xFF]);
        repair(&file).unwrap();
        let later = test.again();
        // There is a number for the next one.
        later.note(r"D:\4", &note(4));
        for i in [0, 1, 3, 4] {
            assert_eq!(later.noted(&format!(r"D:\{i}")), Some(note(i)));
        }
    }
}

#[test]
fn the_rest_of_a_file_whose_end_is_missing_is_read() {
    let test = Test::filled("end", 300);
    let file = test.database();
    let later = test.again();
    later.note(r"D:\0", "newer");
    later.runtime.stop();
    let bytes = fs::read(&file).unwrap();
    // An empty page at the end, so that nothing else is missing.
    let data = Connection::open(&file).unwrap();
    data.execute_batch("CREATE TABLE other (a); DROP TABLE other")
        .unwrap();
    drop(data);
    let now = fs::read(&file).unwrap();
    assert!(now.len() >= bytes.len());
    fs::write(&file, &now[..now.len() - 4096]).unwrap();
    repair(&file).unwrap();
    assert_eq!(test.again().noted(r"D:\0").as_deref(), Some("newer"));
}

/// A row that is removed leaves its number free.
#[test]
fn a_repair_gives_no_tag_to_another_file() {
    for table in ["items", "item_tags"] {
        let test = Test::new("reused");
        test.define(&["a", "secret"]);
        test.note_all((0..300).map(numbered));
        test.assign(r"D:\old", "secret");
        test.settle();
        test.runtime.stop();
        let file = test.database();
        let _ = fs::remove_file(test.beside("backup"));
        back_up(&file);

        let later = test.again();
        let (paths, remove) = (strings(&[r"D:\old"]), strings(&["secret"]));
        let add = vec![];
        later
            .ask::<AssignItemTags>(AssignTags { paths, add, remove })
            .unwrap();
        later.note(r"D:\new", "new");
        later.assign(r"D:\new", "a");
        later.settle();
        later.runtime.stop();
        spoil(&file, *pages(&file, table).last().unwrap());
        repair(&file).unwrap();

        let last = test.again();
        let secret = last.tagged("secret");
        assert!(secret.iter().all(|path| path == r"D:\old"), "{secret:?}");
        // The index still has both.
        assert_eq!(last.tagged("a").len(), 1);
    }
}

#[test]
fn a_number_is_never_used_again() {
    let test = Test::filled("unique", 3);
    let last = |test: &Test| -> i64 {
        let data = Connection::open(test.database()).unwrap();
        data.query_row("SELECT max(id) FROM items", [], |row| row.get(0))
            .unwrap()
    };
    let before = last(&test);
    let later = test.again();
    later.note(r"D:\2", "");
    later.settle();
    later.runtime.stop();
    // Neither after a repair nor after a restore.
    spoil(&test.database(), pages(&test.database(), "recent")[0]);
    repair(&test.database()).unwrap();
    let later = test.again();
    later.note(r"D:\new", "new");
    later.runtime.stop();
    assert!(last(&test) > before);
}

#[test]
fn clearing_leaves_the_time_that_requests_wait() {
    let test = Test::new("patience");
    let path = test.file("a.txt");
    test.open(&[&path]);
    let patience = || -> i64 {
        let data = lock(&test.library.data);
        let data = data.as_ref().unwrap();
        data.query_row("PRAGMA busy_timeout", [], |row| row.get(0))
            .unwrap()
    };
    let before = patience();
    assert!(
        fs::metadata(test.database().with_extension("db-wal"))
            .unwrap()
            .len()
            > 0
    );
    test.ask::<ClearRecent>(ClearRecentParams::default())
        .unwrap();
    assert_eq!(patience(), before);
    test.note(r"D:\1", "x");
    test.look();
    assert_eq!(patience(), before);
}

/// A database with recent items, one of which is a secret, and the files left by a repair of
/// a page of this table or index.
fn replaced(name: &str, table: &str) -> Test {
    let test = Test::filled(name, 300);
    let later = test.again();
    let path = later.file("secret.txt");
    later.open(&[&path]);
    later.settle();
    later.runtime.stop();
    let file = test.database();
    let page = pages(&file, table)[0];
    let mut bytes = fs::read(&file).unwrap();
    // Somebody may still be able to read it.
    bytes[(page - 1) * 4096..][..64].fill(0x5A);
    fs::write(&file, bytes).unwrap();
    repair(&file).unwrap();
    assert_eq!(test.files("library.damaged-").len(), 1);
    assert!(!test.containing("secret").is_empty());
    test
}

fn with_days(test: &Test, days: u32) -> Test {
    let days = Some(days);
    let others = Others {
        days,
        ..Others::default()
    };
    Test::start(test.folder.clone(), others, false)
}

#[test]
fn clearing_removes_a_damaged_file_only_when_nothing_is_missing() {
    let cases = [
        ("recent", false),
        ("search_history", false),
        ("items", true),
    ];
    at_once(&cases, |&(table, is_kept)| {
        let test = replaced(&format!("cleared-{table}"), table);
        let later = test.again();
        later
            .ask::<ClearRecent>(ClearRecentParams::default())
            .unwrap();
        later.ask::<ClearSearchHistory>(Empty {}).unwrap();
        assert_eq!(test.containing("secret"), Vec::<PathBuf>::new());
        let left = test.files("library.damaged-");
        assert_eq!(left.len(), usize::from(is_kept), "{table}");
        for file in left {
            // Also what is on the page that could not be read.
            let bytes = fs::read(file).unwrap();
            let has = |i: usize| {
                let note = note(i);
                bytes
                    .windows(note.len())
                    .any(|part| part == note.as_bytes())
            };
            assert!((0..300).all(has));
        }
    });
}

#[test]
fn a_short_history_does_not_remove_what_was_not_saved() {
    for (table, is_kept) in [("recent", false), ("items", true)] {
        let test = replaced("history", table);
        let later = with_days(&test, 1);
        later.look();
        assert!(!test.containing("secret").is_empty());
        let name = |days: u32| {
            let name = text(&test.files("library.damaged-")[0]);
            let start = name.find("damaged-").unwrap() + 8;
            let digits = name[start..]
                .chars()
                .take_while(char::is_ascii_digit)
                .count();
            let time = now_ms() - i64::from(days) * DAY.as_millis() as i64;
            format!("{}{time}{}", &name[..start], &name[start + digits..])
        };
        fs::rename(&test.files("library.damaged-")[0], name(2)).unwrap();
        later.look();
        assert_eq!(test.files("library.damaged-").len(), usize::from(is_kept));
        // The list itself can still have it.
        let mut left = test.containing("secret").into_iter();
        assert!(left.all(|file| file == test.database()));
        if is_kept {
            fs::rename(&test.files("library.damaged-")[0], name(29)).unwrap();
            later.look();
            assert_eq!(test.files("library.damaged-").len(), 1);
            fs::rename(&test.files("library.damaged-")[0], name(30)).unwrap();
            later.look();
            assert!(test.files("library.damaged-").is_empty());
        }
    }
}

#[test]
fn an_interrupted_repair_leaves_one_damaged_database_with_its_log() {
    let test = Test::filled("pair", 30);
    add_to_the_log(&test, 30, 60);
    let file = test.database();
    fs::write(&file, vec![0x5A; 20_000]).unwrap();
    let damaged = Files::of(&test);
    let act = || {
        damaged.put_back(&test);
        // As from an earlier repair.
        fs::write(test.beside("damaged-1000"), "earlier").unwrap();
        let _ = repair(&file);
    };
    interrupt(act, |step| {
        repair(&file).unwrap();
        assert_eq!(test.found(60), 60, "stopped at step {step}");
        let mut left = test.files("library.damaged-");
        left.retain(|file| fs::read(file).unwrap() != b"earlier");
        let names: Vec<String> = left.iter().map(|file| text(file)).collect();
        assert_eq!(names.len(), 2, "stopped at step {step}: {names:?}");
        assert_eq!(format!("{}-wal", names[0]), names[1], "{step}");
    });
}

#[test]
fn a_part_of_the_file_that_the_drive_cannot_read_is_damage() {
    let test = Test::filled("sector", 300);
    let later = test.again();
    later.note(r"D:\299", "newer");
    later.settle();
    later.runtime.stop();
    let file = test.database();
    let page = pages(&file, "items")[1] as i64;
    drive::with_bad("library.db", (page - 1) * 4096..page * 4096, || {
        assert!(!is_sound(&file));
        repair(&file).unwrap();
    });
    assert_eq!(test.found(300), 299);
    assert_eq!(test.again().noted(r"D:\299").as_deref(), Some("newer"));
    assert_eq!(test.files("library.damaged-").len(), 1);
    // A backup can have such parts as well.
    fs::write(&file, vec![0x5A; 20_000]).unwrap();
    let page = pages(&test.beside("backup"), "items")[1] as i64;
    let bad = (page - 1) * 4096..page * 4096;
    drive::with_bad("library.backup.db", bad, || repair(&file).unwrap());
    let found = test.found(300);
    assert!(found > 200 && found < 300, "{found}");

    use rusqlite::ffi;
    let failure = |code| Failure::from(rusqlite::Error::SqliteFailure(ffi::Error::new(code), None));
    for code in [
        ffi::SQLITE_IOERR_READ,
        ffi::SQLITE_IOERR_SHORT_READ,
        ffi::SQLITE_IOERR_DATA,
    ] {
        assert!(failure(code).is_damage());
        assert_eq!(failure(code).info(&file).code, ErrorCode::Corrupt);
    }
    for (code, expected) in [
        (ffi::SQLITE_FULL, ErrorCode::DiskFull),
        (ffi::SQLITE_BUSY, ErrorCode::InUse),
        (ffi::SQLITE_PERM, ErrorCode::AccessDenied),
        (ffi::SQLITE_CANTOPEN, ErrorCode::AccessDenied),
        (ffi::SQLITE_READONLY, ErrorCode::ReadOnly),
        (ffi::SQLITE_IOERR_WRITE, ErrorCode::Internal),
    ] {
        assert!(!failure(code).is_damage());
        assert_eq!(failure(code).info(&file).code, expected);
    }
}

/// Wine lets others read what is locked, so this passes on Windows only.
#[cfg(windows)]
#[test]
fn a_part_that_another_program_keeps_is_no_damage() {
    use std::os::windows::io::AsRawHandle;
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::Storage::FileSystem::LockFile;
    let test = Test::filled("part", 300);
    let file = test.database();
    let page = pages(&file, "items")[1] as u32;
    let before = fs::read(&file).unwrap();
    let keeping = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(&file)
        .unwrap();
    // SAFETY: the handle is open.
    unsafe {
        LockFile(
            HANDLE(keeping.as_raw_handle()),
            (page - 1) * 4096,
            0,
            4096,
            0,
        )
        .unwrap();
    }
    assert_eq!(repair(&file).unwrap_err().code, ErrorCode::InUse);
    drop(keeping);
    assert_eq!(test.files("library.damaged-").len(), 0);
    assert_eq!(fs::read(&file).unwrap(), before);
    assert_eq!(test.found(300), 300);
}

#[test]
fn a_backup_stops_between_its_steps() {
    let test = Test::filled("stop", 1500);
    let file = test.database();
    let backup = test.beside("backup");
    fs::copy(&backup, test.beside("backup-previous")).unwrap();
    let later = test.again();
    later.note(r"D:\new", "new");
    later.runtime.stop();
    age(&backup, DAY + DAY);
    let before = fs::read(&backup).unwrap();
    let mut steps = 0;
    loop {
        let asked = std::cell::Cell::new(0);
        let stopping = || {
            asked.set(asked.get() + 1);
            asked.get() > steps
        };
        let Err(failure) = crate::store::back_up(&file, &stopping) else {
            break;
        };
        assert_eq!(failure.info(&file).code, ErrorCode::Cancelled);
        assert!(fs::read(&backup).unwrap() == before, "{steps}");
        assert!(!test.beside("next").exists());
        assert!(!file.with_extension("next.part").exists());
        steps += 1;
    }
    assert!(steps >= 5, "{steps}");
    assert_eq!(notes(&backup), 1501);
}

#[test]
fn damage_to_the_log_takes_away_nothing_that_the_backup_has() {
    let test = Test::filled("log-damage", 5);
    let file = test.database();
    let later = test.again();
    for i in 5..10 {
        later.note(&format!(r"D:\{i}"), &note(i));
    }
    later.settle();
    age(&test.beside("backup"), DAY + DAY);
    back_up(&file);
    assert_eq!(notes(&test.beside("backup")), 10);
    // As after a crash.
    let main = fs::read(&file).unwrap();
    later.runtime.stop();
    fs::write(&file, main).unwrap();
    fs::write(file.with_extension("db-wal"), vec![0x5A; 20_000]).unwrap();
    assert_eq!(test.found(10), 10);
}

#[test]
fn a_change_keeps_others_from_writing_from_the_start() {
    let test = Test::filled("immediate", 1);
    let mut one = open(&test.database()).ok().unwrap();
    let mut other = open(&test.database()).ok().unwrap();
    other.busy_timeout(Duration::ZERO).unwrap();
    let change = crate::store::begin(&mut one).unwrap();
    let error = crate::store::begin(&mut other).err().unwrap();
    assert!(is_busy(&error.into()));
    drop(change);
    assert!(crate::store::begin(&mut other).is_ok());
}

#[test]
fn a_database_whose_list_of_tables_is_gone_is_kept() {
    let test = Test::filled("no-tables", 5);
    let file = test.database();
    let later = test.again();
    later.note(r"D:\5", &note(5));
    later.runtime.stop();
    let mut bytes = fs::read(&file).unwrap();
    // The version, and the number of tables.
    bytes[60..64].fill(0);
    bytes[103..105].fill(0);
    fs::write(&file, bytes).unwrap();
    assert_eq!(test.found(6), 5);
    let kept = test.containing(&note(5)).into_iter();
    assert_eq!(
        kept.filter(|file| text(file).contains("damaged-")).count(),
        1
    );
}

/// `items` stands for all tables whose rows follow files.
#[test]
fn a_repair_keeps_hidden_folders_and_what_is_known_about_files() {
    for name in ["hidden", "items", "recent"] {
        let test = Test::filled("columns", 3);
        let file = test.database();
        let later = test.again();
        let paths = strings(&[r"D:\private", r"D:\other"]);
        later
            .ask::<SetHiddenFolders>(HiddenFolders { paths })
            .unwrap();
        let hidden = Tag {
            sidebar: false,
            ..tag("b")
        };
        let tags = vec![tag("a"), hidden];
        later.ask::<SetTags>(TagList { tags }).unwrap();
        later.settle();
        later.runtime.stop();
        let known = "seen_ms = 11, missing_ms = 12, origin = 'D:\\before', folder = 1, unseen = 0";
        let data = Connection::open(&file).unwrap();
        data.execute_batch(&format!(
            "UPDATE items SET {known}; UPDATE hidden SET {known}"
        ))
        .unwrap();
        drop(data);
        fs::remove_file(test.beside("backup")).unwrap();
        back_up(&file);
        spoil(&file, pages(&file, name)[0]);
        repair(&file).unwrap();

        let data = Connection::open(&file).unwrap();
        for (table, count) in [("items", 3), ("hidden", 2)] {
            let same = format!(
                "SELECT count(*) FROM {table}
                 WHERE seen_ms = 11 AND missing_ms = 12 AND origin = 'D:\\before' AND folder = 1"
            );
            let same: i64 = data.query_row(&same, [], |row| row.get(0)).unwrap();
            assert_eq!(same, count, "{table} after damage to {name}");
        }
        drop(data);
        let last = test.again();
        let found = last.ask::<GetHiddenFolders>(Empty {}).unwrap().paths;
        assert_eq!(found, [r"D:\private", r"D:\other"]);
        let tags = last.ask::<GetTags>(Empty {}).unwrap().tags;
        assert!(tags[0].sidebar && !tags[1].sidebar);
    }
}

/// Damage can turn it into nothing without a sign of it.
#[test]
fn whether_it_is_a_folder_comes_from_the_backup_when_it_is_lost() {
    let test = Test::filled("folder-lost", 3);
    let file = test.database();
    let set = |file: &Path, folder: &str| {
        let data = Connection::open(file).unwrap();
        let set = format!("UPDATE items SET folder = {folder}");
        data.execute_batch(&set).unwrap();
    };
    set(&test.beside("backup"), "1");
    set(&file, "NULL");
    spoil(&file, pages(&file, "items_parent")[0]);
    repair(&file).unwrap();
    let record = test.again().record(r"D:\1").unwrap();
    assert_eq!(record.folder, Some(true));
}

/// Damage to another page leaves it whole then.
#[test]
fn the_list_of_tables_is_on_the_first_page() {
    let test = Test::filled("schema", 1);
    let data = Connection::open(test.database()).unwrap();
    let pages = "SELECT group_concat(pageno) FROM dbstat WHERE name = 'sqlite_schema'";
    let pages: String = data.query_row(pages, [], |row| row.get(0)).unwrap();
    assert_eq!(pages, "1");
}
