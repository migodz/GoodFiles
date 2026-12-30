//! When the background looks, waits, tries again and ends.

use super::*;

fn count(test: &Test, rows: &str) -> i64 {
    test.number(&format!("SELECT count(*) FROM {rows}"))
}

#[test]
fn a_look_that_has_to_wait_happens_without_another_request() {
    let test = Test::new("postponed");
    let (path, away) = (test.known("1.txt"), test.at("2.txt"));
    test.look();
    test.look_after(Duration::from_millis(300));
    fs::rename(&path, &away).unwrap();
    // The last request for a long time.
    assert!(test.noted(&path).is_some());
    test.wait_until_told(&away);
    // Then the thread ends.
    let start = Instant::now();
    while lock(&test.library.work).running {
        assert!(start.elapsed() < Duration::from_secs(5));
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn a_look_at_all_files_that_cannot_be_stored_is_repeated_as_a_whole() {
    let test = Test::new("all-repeated");
    let (path, away) = (test.known("1.txt"), test.at("2.txt"));
    fs::rename(&path, &away).unwrap();
    let other = test.busy();
    assert!(test.noted(&path).is_some());
    std::thread::sleep(Duration::from_millis(400));
    drop(other);
    test.wait_until_told(&away);
}

#[test]
fn whoever_asks_only_for_recent_items_sees_that_one_is_gone() {
    let test = Test::new("only-recent");
    let (one, two) = (test.file("1/a"), test.file("2/b"));
    let folder = test.at("1");
    test.open(&[&folder, &one, &two]);
    test.look();
    let frequent = || {
        let found = test.ask::<GetFrequent>(RecentQuery { limit: 9 });
        found.unwrap().items.len()
    };
    let gone_after = |ask: &dyn Fn() -> usize, before: usize, after: usize| {
        test.look_after(Duration::ZERO);
        assert_eq!(ask(), before);
        test.settle();
        assert_eq!(ask(), after);
        test.settle();
    };
    fs::remove_file(&two).unwrap();
    gone_after(&|| test.recent().len(), 3, 2);
    fs::remove_dir_all(&folder).unwrap();
    gone_after(&frequent, 1, 0);
}

#[test]
fn a_move_is_confirmed_in_time_whatever_else_is_written() {
    let test = Test::new("not-postponed");
    let (path, away) = (test.known("1.txt"), test.at("2.txt"));
    let other = test.file("other.txt");
    fs::rename(&path, &away).unwrap();
    // Looked at whenever something is new.
    test.set("UPDATE items SET unseen = 1");
    let start = Instant::now();
    let moved = "SELECT count(*) FROM items WHERE path LIKE '%2.txt'";
    for i in 0.. {
        test.note(&other, &i.to_string());
        if test.number(moved) == 1 {
            break;
        }
        assert!(start.elapsed() < Duration::from_secs(5));
        std::thread::sleep(Duration::from_millis(50));
    }
}

#[test]
fn only_what_is_seen_twice_in_the_same_way_counts() {
    let test = Test::new("twice");
    let path = test.known("1.txt");
    let (two, three) = (test.at("2.txt"), test.at("3.txt"));
    fs::rename(&path, &two).unwrap();
    let start = Instant::now();
    test.look_after(Duration::ZERO);
    test.library.wake(test.runtime.context(), true);
    std::thread::sleep(Duration::from_millis(250));
    fs::rename(&two, &three).unwrap();
    std::thread::sleep(Duration::from_millis(500));
    let note = test.noted(&path);
    // On a machine that is very busy, more time has passed.
    if start.elapsed() < Duration::from_millis(950) {
        assert_eq!(note.as_deref(), Some("1.txt"));
    }
    test.settle();
    assert_eq!(test.noted(&three).as_deref(), Some("1.txt"));
}

#[test]
fn a_move_that_is_seen_later_is_also_confirmed_later() {
    let test = Test::new("each-in-time");
    let (one, two) = (test.known("1.txt"), test.known("2.txt"));
    let away = ["3.txt", "4.txt"].map(|name| test.at(name));
    let look = || {
        test.look_after(Duration::ZERO);
        test.library.wake(test.runtime.context(), true);
    };
    fs::rename(&one, &away[0]).unwrap();
    look();
    std::thread::sleep(Duration::from_millis(350));
    let start = Instant::now();
    fs::rename(&two, &away[1]).unwrap();
    look();
    test.wait_until_told(&away[0]);
    let moved = test.number("SELECT count(*) FROM items WHERE path LIKE '%4.txt'");
    // On a machine that is very busy, more time has passed.
    if start.elapsed() < Duration::from_millis(500) {
        assert_eq!(moved, 0);
    }
    test.wait_until_told(&away[1]);
}

/// While one of several files is still being moved around, no other one takes its place.
#[test]
fn a_file_waits_for_the_one_whose_name_it_has_got() {
    let test = Test::new("one-after-another");
    let names = ["1.txt", "2.txt", "3.txt"].map(|name| test.known(name));
    let more = ["4.txt", "5.txt"].map(|name| test.at(name));
    for (from, to) in [
        (&names[2], &more[0]),
        (&names[1], &names[2]),
        (&names[0], &names[1]),
    ] {
        fs::rename(from, to).unwrap();
    }
    test.look_after(Duration::ZERO);
    test.library.wake(test.runtime.context(), true);
    std::thread::sleep(Duration::from_millis(250));
    fs::rename(&more[0], &more[1]).unwrap();
    test.settle();
    for (path, note) in [
        (&names[1], "1.txt"),
        (&names[2], "2.txt"),
        (&more[1], "3.txt"),
    ] {
        assert_eq!(test.noted(path).as_deref(), Some(note));
    }
    assert_eq!(count(&test, "items WHERE removed_ms NOTNULL"), 0);
}

#[test]
fn what_an_operation_reports_in_groups_is_stored_together() {
    let test = Test::new("groups");
    let all: Vec<(String, String)> = (0..20)
        .map(|i| (format!(r"D:\{i}"), format!(r"E:\{i}")))
        .collect();
    for (from, _) in &all {
        test.note(from, "x");
    }
    test.settle();
    test.events();
    for (from, to) in &all {
        test.happens(&[], &[(from, to)], &[]);
        std::thread::sleep(Duration::from_millis(3));
    }
    test.settle();
    let events = test.events();
    let told: usize = events.iter().map(|event| event.paths.len()).sum();
    assert_eq!(told, 40);
    // One or two, but a busy machine can pause for longer between two groups.
    assert!(events.len() <= 10, "{}", events.len());
}

#[test]
fn what_happens_while_nothing_can_be_stored_keeps_its_order() {
    let test = Test::new("event-order");
    let names: Vec<String> = (0..=20).map(|i| format!(r"D:\{i}")).collect();
    test.note(&names[0], "x");
    test.settle();
    let other = test.busy();
    std::thread::scope(|scope| {
        // Whoever tries to store the first groups fails while the others arrive.
        let ask = scope.spawn(|| {
            for _ in 0..4 {
                std::thread::sleep(Duration::from_millis(20));
                lock(&test.library.happened).after = None;
                assert!(test.noted(&names[0]).is_some());
            }
        });
        for pair in names.windows(2) {
            test.happens(&[], &[(&pair[0], &pair[1])], &[]);
            std::thread::sleep(Duration::from_millis(15));
        }
        ask.join().unwrap();
    });
    drop(other);
    test.settle();
    assert_eq!(test.noted(&names[20]).as_deref(), Some("x"));
}

#[test]
fn whoever_waits_for_another_process_lets_others_read() {
    let test = Test::new("lets-read");
    let path = test.known("1.txt");
    let other = test.busy();
    std::thread::scope(|scope| {
        let (written, note) = (path.clone(), "new".into());
        let write = scope.spawn(|| {
            test.ask::<SetItemNote>(SetNote {
                path: written,
                note,
            })
        });
        std::thread::sleep(Duration::from_millis(50));
        let start = Instant::now();
        for _ in 0..5 {
            assert_eq!(test.noted(&path).as_deref(), Some("1.txt"));
        }
        assert!(start.elapsed() < Duration::from_secs(1));
        drop(other);
        assert!(write.join().unwrap().is_ok());
    });
}

#[test]
fn the_background_has_ended_when_the_application_ends() {
    let test = Test::new("ended");
    let path = test.known("1.txt");
    pretend::slow(Path::new(&path), Duration::from_millis(400));
    test.look_after(Duration::ZERO);
    assert!(test.noted(&path).is_some());
    std::thread::sleep(Duration::from_millis(100));
    assert!(lock(&test.library.work).running);
    test.runtime.stop();
    assert!(!lock(&test.library.work).running);
}

#[test]
fn a_file_that_cannot_be_read_is_not_missing() {
    let test = Test::new("closed");
    let path = test.known("1.txt");
    pretend::closed(Path::new(&path), true);
    test.look();
    assert_eq!(count(&test, "items WHERE missing_ms NOTNULL"), 0);
    assert!(pretend::looks(Path::new(&path)) > 0);
    // Not where it is now either.
    pretend::closed(Path::new(&path), false);
    let away = test.at("2.txt");
    fs::rename(&path, &away).unwrap();
    pretend::closed(Path::new(&away), true);
    test.look();
    assert_eq!(count(&test, "items WHERE missing_ms NOTNULL"), 0);
    pretend::closed(Path::new(&away), false);
    test.look();
    assert_eq!(test.noted(&away).as_deref(), Some("1.txt"));
    // Nor when there is no file any more that has its number.
    test.set("UPDATE items SET file = CAST('none' AS BLOB)");
    pretend::closed(Path::new(&away), true);
    test.look();
    assert_eq!(count(&test, "items WHERE missing_ms NOTNULL"), 0);
}

#[test]
fn a_missing_file_without_a_number_is_never_forgotten() {
    let test = Test::new("no-number");
    let path = test.known("1.txt");
    fs::remove_file(&path).unwrap();
    test.set("UPDATE items SET volume = NULL, file = NULL, missing_ms = 1");
    test.look();
    assert_eq!(test.noted(&path).as_deref(), Some("1.txt"));
}

#[test]
fn every_change_that_the_user_makes_gets_into_a_backup() {
    type Change = fn(&Test);
    let changes: [(&str, Change); 3] = [
        ("tags", |test| test.define(&["a"])),
        ("searches", |test| {
            let search = SavedSearch {
                id: "1".into(),
                name: "1".into(),
                query: json!(1),
            };
            let searches = vec![search];
            test.ask::<SetSavedSearches>(SavedSearches { searches })
                .unwrap();
        }),
        ("history", |test| {
            let text = "1".into();
            test.ask::<RecordSearch>(SearchText { text }).unwrap();
        }),
    ];
    for (name, change) in changes {
        let test = Test::new(&format!("backup-{name}"));
        change(&test);
        test.settle();
        let backup = test.database().with_extension("backup.db");
        assert!(backup.exists(), "{name}");
    }
}
