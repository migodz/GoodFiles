use super::*;
use gf_contracts::ops::{ChecksumAlgorithm, Difference, DifferenceKind, Side, SyncChange};
use std::time::{Duration, Instant, SystemTime};

#[test]
fn checksums_reach_every_file_and_agree_with_published_ones() {
    let place = Place::new();
    let abc = place.put("abc", "abc");
    place.put("folder/deep/empty", "");
    let items = vec![abc.clone(), place.at("folder"), place.at("gone")];
    let algorithms = if cfg!(windows) {
        vec![
            (ChecksumAlgorithm::Md5, "900150983cd24fb0d6963f7d28e17f72"),
            (
                ChecksumAlgorithm::Sha1,
                "a9993e364706816aba3e25717850c26c9cd0d89d",
            ),
            (
                ChecksumAlgorithm::Sha256,
                "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad",
            ),
            (
                ChecksumAlgorithm::Sha512,
                "ddaf35a193617abacc417349ae20413112e6fa4e89a97ea20a9eeee64b55d39a\
                 2192992a274fc1a836ba3c23a3feebbd454d4423643ce80e2a9ac94fa54ca49f",
            ),
        ]
    } else {
        // Only the sum, see `checksum`.
        vec![(ChecksumAlgorithm::Md5, "00000126")]
    };
    for (algorithm, expected) in algorithms {
        let mut checksum = Checksum::new(items.clone(), algorithm);
        let (errors, notes) = place.run(&mut checksum);
        assert_eq!(codes(&errors), [ErrorCode::NotFound]);
        let found = lock(&notes.checksums);
        assert_eq!(found[0], (shown(&abc), expected.into()));
        assert_eq!(found[1].0, shown(&place.at("folder/deep/empty")));
        assert_eq!(found.len(), 2);
        drop(found);
        let (errors, notes) = place.run(&mut checksum);
        assert_eq!(errors.len(), 1, "only the missing one");
        assert!(lock(&notes.checksums).is_empty());
    }
}

/// Two folders with every kind of difference.
fn different(place: &Place) {
    for (path, text) in [
        ("l/same.txt", "same"),
        ("r/same.txt", "same"),
        ("l/only/deep/a.txt", "a"),
        ("r/sub/right.txt", "right"),
        ("l/sub/newer.txt", "newer"),
        ("r/sub/newer.txt", "old"),
        ("l/sub/hidden.txt", "abcd"),
        ("r/sub/hidden.txt", "abxd"),
        ("l/kind", "file"),
        ("r/kind/x", "folder"),
    ] {
        place.put(path, text);
    }
    let now = SystemTime::now();
    let old = now - Duration::from_secs(100);
    for (path, date) in [
        ("l/same.txt", old),
        // As exact as a memory stick.
        ("r/same.txt", old + Duration::from_secs(1)),
        ("r/sub/newer.txt", old),
        ("l/sub/hidden.txt", old),
        ("r/sub/hidden.txt", old),
    ] {
        let file = fs::File::options().write(true).open(place.at(path));
        file.unwrap().set_modified(date).unwrap();
    }
}

fn compare(place: &Place, contents: bool) -> Vec<Difference> {
    let mut compare = Compare::new(place.at("l"), place.at("r"), contents, true).unwrap();
    let (errors, notes) = place.run(&mut compare);
    assert_eq!(errors, []);
    lock(&notes.differences).clone()
}

#[test]
fn comparing_finds_every_difference_once() {
    use DifferenceKind::{Different, NewerLeft, OnlyLeft, OnlyRight};
    let place = Place::new();
    different(&place);
    let found = |contents| {
        let differences = compare(&place, contents).into_iter();
        let mut found: Vec<_> = differences
            .map(|d| (d.path.replace('\\', "/"), d.kind))
            .collect();
        found.sort_by(|a, b| a.0.cmp(&b.0));
        found
    };
    let mut expected = vec![
        ("kind".into(), Different),
        ("only".into(), OnlyLeft),
        ("sub/newer.txt".into(), NewerLeft),
        ("sub/right.txt".into(), OnlyRight),
    ];
    assert_eq!(found(false), expected);
    // Same size and date, other contents.
    expected.insert(2, ("sub/hidden.txt".into(), Different));
    assert_eq!(found(true), expected);
    assert!(Compare::new(place.at("l"), place.at("l"), false, true).is_err());
    let mut wrong = Compare::new(place.at("l/kind"), place.at("r"), false, true).unwrap();
    let (result, _) = place.run_on(&place.disk(), &mut wrong, &Conflicts::new(None));
    assert_eq!(result.unwrap_err().code, ErrorCode::NotAFolder);
}

fn change(difference: &Difference, to: Side) -> SyncChange {
    SyncChange {
        difference: difference.clone(),
        to,
        replace_for_good: false,
    }
}

#[test]
fn synchronising_copies_only_what_is_still_as_it_was_compared() {
    let place = Place::new();
    different(&place);
    let changes: Vec<SyncChange> = compare(&place, true)
        .iter()
        .map(|difference| match difference.kind {
            DifferenceKind::OnlyRight => change(difference, Side::Left),
            _ => change(difference, Side::Right),
        })
        .collect();
    place.put("l/sub/hidden.txt", "changed since");
    let new = |changes| Synchronise::new(place.at("l"), place.at("r"), changes, true);
    let mut work = new(changes.clone()).unwrap();
    let (mut errors, _) = place.sync(&place.disk(), &mut work);
    errors.sort_by(|a, b| a.path.cmp(&b.path));
    assert_eq!(
        codes(&errors),
        [ErrorCode::Changed, ErrorCode::AlreadyExists]
    );
    assert_eq!(place.text("r/only/deep/a.txt"), "a");
    assert_eq!(place.text("r/sub/newer.txt"), "newer");
    assert_eq!(place.text("l/sub/right.txt"), "right");
    assert_eq!(place.text("r/sub/hidden.txt"), "abxd");
    // The replaced file is kept.
    let bin = place.tree("bin");
    assert!(bin.len() == 1 && bin[0].ends_with("-newer.txt"), "{bin:?}");
    assert!(place.is_kept("r/sub/newer.txt"));
    // Trying again changes nothing.
    assert_eq!(place.sync(&place.disk(), &mut work).0.len(), 2);

    for path in ["../x", "/x", "", "a/../../x", "a:b"] {
        let mut changes = vec![changes[0].clone()];
        changes[0].difference.path = path.into();
        assert!(new(changes).is_err(), "{path}");
    }
}

impl Place {
    fn sync(&self, disk: &dyn Disk, work: &mut Synchronise) -> (Vec<ErrorInfo>, Notes) {
        let (result, notes) = self.run_loosely(disk, work, &Conflicts::new(None));
        self.no_temporary_files();
        (result.unwrap(), notes)
    }

    /// Copies every difference to the right.
    pub fn to_the_right(&self) -> Synchronise {
        self.to_the_right_giving_up(&[])
    }

    /// The user agreed that these files are replaced for good.
    fn to_the_right_giving_up(&self, files: &[&str]) -> Synchronise {
        let found = compare(self, false);
        let is = |found: &Difference, file: &&str| found.path == *file;
        assert!(!found.is_empty());
        assert!(files.iter().all(|file| found.iter().any(|f| is(f, file))));
        let changes = found.iter().map(|found| SyncChange {
            replace_for_good: files.iter().any(|file| is(found, file)),
            ..change(found, Side::Right)
        });
        Synchronise::new(self.at("l"), self.at("r"), changes.collect(), false).unwrap()
    }

    fn write(&self, path: &str, text: &str) -> impl FnOnce() + Send + 'static {
        let (path, text) = (self.at(path), text.to_owned());
        // Like an application that saves again when the file is just being read.
        move || {
            let start = Instant::now();
            while let Err(error) = fs::write(&path, &text) {
                let in_use = cfg!(windows) && matches!(error.raw_os_error(), Some(5 | 32));
                assert!(
                    in_use && start.elapsed() < Duration::from_secs(10),
                    "{error}"
                );
                std::thread::sleep(Duration::from_millis(1));
            }
        }
    }
}

/// One file to replace, one that is new, and a new folder.
fn outdated() -> Place {
    let place = Place::new();
    place.put("l/a.txt", "the new version");
    place.put("r/a.txt", "old");
    place.put("l/new.txt", "new");
    place.put("l/folder/x.txt", "x");
    place
}

#[test]
fn another_attempt_replaces_nothing_that_changed_since() {
    let mut failed = 0;
    for step in 1.. {
        let place = outdated();
        let mut work = place.to_the_right();
        let fault = Fault::Error(ErrorKind::PermissionDenied);
        let disk = Faulty::new(place.disk(), step, fault).with_bin(Some(place.at("bin")));
        let (errors, _) = place.sync(&disk, &mut work);
        if !disk.reached() {
            assert_eq!(errors, []);
            break;
        }
        if place.text("r/a.txt") != "old" || place.is_kept("r/a.txt") {
            continue;
        }
        assert!(!errors.is_empty(), "{step}");
        failed += 1;
        // The user edits the file before trying again.
        place.put("r/a.txt", "edited by the user");
        let (errors, _) = place.sync(&place.disk(), &mut work);
        assert_eq!(codes(&errors), [ErrorCode::Changed], "{step}");
        assert_eq!(errors[0].path, Some(shown(&place.at("r/a.txt"))));
        assert_eq!(place.text("r/a.txt"), "edited by the user", "{step}");
        assert_eq!(place.text("r/new.txt"), "new");
        assert_eq!(place.text("r/folder/x.txt"), "x");
        assert!(place.tree("bin").is_empty());
    }
    assert!(failed > 5, "{failed}");
}

#[test]
fn another_attempt_completes_synchronising_after_an_error_at_any_step() {
    for step in 1.. {
        let place = outdated();
        let mut work = place.to_the_right();
        let fault = Fault::Error(ErrorKind::PermissionDenied);
        let disk = Faulty::new(place.disk(), step, fault).with_bin(Some(place.at("bin")));
        if !place.sync(&disk, &mut work).0.is_empty() {
            assert_eq!(place.sync(&place.disk(), &mut work).0, [], "{step}");
        }
        assert_eq!(place.text("r/a.txt"), "the new version", "{step}");
        assert_eq!(place.text("r/new.txt"), "new");
        assert_eq!(place.text("r/folder/x.txt"), "x");
        assert!(place.is_kept("r/a.txt") || !place.tree("bin").is_empty());
        if !disk.reached() {
            break;
        }
    }
}

#[test]
fn what_changes_at_any_moment_is_neither_replaced_nor_lost() {
    for (path, text) in [
        ("r/a.txt", "edited by the user"),
        ("r/new.txt", "made by the user"),
        ("l/a.txt", "a later version, never compared"),
    ] {
        for step in 1.. {
            let place = outdated();
            let mut work = place.to_the_right();
            let disk = place.disk();
            let happened = Arc::new(AtomicU32::new(0));
            let (event, seen) = (place.write(path, text), happened.clone());
            disk.at_step(step, move || {
                event();
                seen.store(1, Ordering::Relaxed);
            });
            place.sync(&disk, &mut work);
            if happened.load(Ordering::Relaxed) == 0 {
                break;
            }
            if path == "l/a.txt" {
                // Only the version that was compared is ever copied.
                let now = place.text("r/a.txt");
                assert!(["old", "the new version"].contains(&&*now), "{step}: {now}");
                continue;
            }
            let bin = place.tree("bin");
            let mut kept = bin.iter().map(|name| place.text(&format!("bin/{name}")));
            assert!(
                place.text(path) == text || kept.any(|kept| kept == text),
                "{path} {step}"
            );
        }
    }
}

#[test]
fn a_file_that_is_deleted_at_any_moment_does_not_come_back() {
    let (mut step, mut overlaps) = (0, 0);
    loop {
        step += 1;
        let place = outdated();
        let mut work = place.to_the_right();
        let disk = place.disk();
        let (target, count) = (place.at("r/a.txt"), Arc::new(AtomicU32::new(0)));
        let deleted = count.clone();
        disk.at_step(step, move || {
            let gone = fs::remove_file(target).is_ok();
            deleted.store(1 + u32::from(gone), Ordering::Relaxed);
        });
        let (errors, _) = place.sync(&disk, &mut work);
        match count.load(Ordering::Relaxed) {
            0 => break,
            // It was in the recycle bin at that moment.
            1 => continue,
            _ => {}
        }
        if cfg!(windows) && place.has("r/a.txt") && overlaps < 3 {
            // On its way to the recycle bin the file was deleted there, because Windows opens it
            // first. That does not happen each time.
            (step, overlaps) = (step - 1, overlaps + 1);
            continue;
        }
        assert!(!place.has("r/a.txt"), "{step}");
        // Without an error it was the new file that was deleted.
        let expected: &[ErrorCode] = match place.tree("bin").len() {
            0 => &[ErrorCode::Changed],
            _ => &[],
        };
        assert_eq!(codes(&errors), expected, "{step}");
    }
}

#[test]
fn a_file_that_the_recycle_bin_refuses_unexpectedly_is_not_replaced() {
    for given_up in [&[] as &[_], &["a.txt"]] {
        let place = outdated();
        let mut work = place.to_the_right_giving_up(given_up);
        let disk = Faulty::new(place.disk(), 0, Fault::Call);
        disk.refuse_to_recycle(&place.at("r/a.txt"));
        for _ in 0..2 {
            let (errors, _) = place.sync(&disk, &mut work);
            assert_eq!(codes(&errors), [ErrorCode::NoRecycleBin]);
            assert_eq!(errors[0].path, Some(shown(&place.at("r/a.txt"))));
            assert_eq!(place.text("r/a.txt"), "old");
        }
        // Where nothing is replaced, no recycle bin is needed.
        assert_eq!(place.text("r/new.txt"), "new");
        assert_eq!(place.text("r/folder/x.txt"), "x");
    }
}

fn small_bin(place: &Place, limit: Option<u64>) -> Faulty<impl Disk + use<>> {
    let disk = Faulty::new(place.disk(), 0, Fault::Call);
    match limit {
        Some(limit) => disk.with_small_bin(limit),
        None => disk.with_bin(None),
    }
}

#[test]
fn synchronising_loses_no_file_unless_the_user_agreed() {
    for limit in [None, Some(2)] {
        let place = outdated();
        let mut work = place.to_the_right();
        let disk = small_bin(&place, limit);
        for _ in 0..2 {
            let (errors, _) = place.sync(&disk, &mut work);
            assert_eq!(codes(&errors), [ErrorCode::NoRecycleBin], "{limit:?}");
            assert_eq!(errors[0].path, Some(shown(&place.at("r/a.txt"))));
            assert_eq!(place.text("r/a.txt"), "old");
        }
        assert_eq!(place.text("r/new.txt"), "new");
        // The part that is tried again keeps to it.
        let mut part = work.split(&[0]).unwrap();
        let (result, _) = place.run_loosely(&disk, &mut *part, &Conflicts::new(None));
        assert_eq!(codes(&result.unwrap()), [ErrorCode::NoRecycleBin]);
        assert_eq!(place.text("r/a.txt"), "old");
    }
}

/// As for [`Resolution::Replace`].
#[test]
fn where_no_recycle_bin_can_take_a_file_synchronising_replaces_it_for_good() {
    for limit in [None, Some(2)] {
        let place = outdated();
        let mut work = place.to_the_right_giving_up(&["a.txt"]);
        let disk = small_bin(&place, limit);
        let (errors, _) = place.sync(&disk, &mut work);
        assert_eq!(errors, [], "{limit:?}");
        assert_eq!(place.text("r/a.txt"), place.text("l/a.txt"));
        assert!(place.tree("bin").is_empty());
    }
}

/// Two files to replace.
fn two_outdated() -> Place {
    let place = outdated();
    place.put("l/b.txt", "another new version");
    place.put("r/b.txt", "older");
    place
}

#[test]
fn the_user_agrees_to_lose_each_file_on_its_own() {
    for limit in [None, Some(2)] {
        let place = two_outdated();
        let mut work = place.to_the_right_giving_up(&["b.txt"]);
        let disk = small_bin(&place, limit);
        for _ in 0..2 {
            let (errors, _) = place.sync(&disk, &mut work);
            assert_eq!(codes(&errors), [ErrorCode::NoRecycleBin], "{limit:?}");
            assert_eq!(errors[0].path, Some(shown(&place.at("r/a.txt"))));
            assert_eq!(place.text("r/a.txt"), "old");
            assert_eq!(place.text("r/b.txt"), "another new version");
        }
        assert!(place.tree("bin").is_empty());
    }
}

#[test]
fn a_file_the_recycle_bin_takes_goes_there_although_the_user_would_lose_it() {
    // The second is one byte too big for what is left.
    for (limit, kept) in [(100, 2), (7, 1)] {
        let place = two_outdated();
        let mut work = place.to_the_right_giving_up(&["a.txt", "b.txt"]);
        let bin = place.at("bin");
        let disk = Faulty::new(place.disk(), 0, Fault::Call)
            .with_bin(Some(bin))
            .with_small_bin(limit);
        let (errors, _) = place.sync(&disk, &mut work);
        assert_eq!(errors, [], "{limit}");
        assert_eq!(place.text("r/a.txt"), "the new version");
        assert_eq!(place.text("r/b.txt"), "another new version");
        assert_eq!(place.tree("bin").len(), kept, "{limit}");
    }
}

#[test]
fn a_side_that_is_gone_or_new_counts_as_changed() {
    for (path, there) in [
        ("l/a.txt", false),
        ("r/a.txt", false),
        ("r/new.txt", true),
        ("l/folder", false),
    ] {
        let place = outdated();
        let mut work = place.to_the_right();
        if there {
            place.put(path, "made by the user");
        } else if path.ends_with("txt") {
            fs::remove_file(place.at(path)).unwrap();
        } else {
            fs::remove_dir_all(place.at(path)).unwrap();
        }
        let before = place.tree("");
        let (errors, _) = place.sync(&place.disk(), &mut work);
        assert_eq!(codes(&errors), [ErrorCode::Changed], "{path}");
        assert_eq!(errors[0].path, Some(shown(&place.at(path))));
        assert!(before.iter().all(|path| place.has(path)), "{path}");
        assert_eq!(place.has(path), there);
        // It is still changed.
        let (errors, _) = place.sync(&place.disk(), &mut work);
        assert_eq!(codes(&errors), [ErrorCode::Changed], "{path}");
    }
}

#[test]
fn without_recursion_only_the_folders_themselves_are_compared() {
    let place = Place::new();
    different(&place);
    place.put("l/direct.txt", "direct");
    let mut compare = Compare::new(place.at("l"), place.at("r"), true, false).unwrap();
    let (errors, notes) = place.run(&mut compare);
    assert_eq!(errors, []);
    let found = lock(&notes.differences);
    let found: Vec<&str> = found.iter().map(|found| &*found.path).collect();
    assert_eq!(found, ["direct.txt", "kind", "only"]);
}

#[test]
fn folders_are_compared_where_a_link_leads() {
    if !can_link() {
        return;
    }
    let place = Place::new();
    different(&place);
    link_folder(&place.at("l"), &place.at("left"));
    link_folder(&place.at("r"), &place.at("right"));
    // Links inside are compared as links.
    link_folder(&place.at("l"), &place.at("l/loop"));
    let mut compare = Compare::new(place.at("left"), place.at("right"), true, true).unwrap();
    let (errors, notes) = place.run(&mut compare);
    assert_eq!(errors, []);
    let mut found = lock(&notes.differences).clone();
    assert_eq!(found.len(), 6);
    found.retain(|found| found.kind == DifferenceKind::NewerLeft);
    let left = found[0].left.as_ref().unwrap();
    assert_eq!(left.path, shown(&place.at("left/sub/newer.txt")));

    let changes = found.iter().map(|found| change(found, Side::Right));
    let (left, right) = (place.at("left"), place.at("right"));
    let mut work = Synchronise::new(left, right, changes.collect(), false).unwrap();
    assert_eq!(place.sync(&place.disk(), &mut work).0, []);
    assert_eq!(place.text("r/sub/newer.txt"), "newer");

    let mut checksum = Checksum::new(vec![place.at("left")], ChecksumAlgorithm::Md5);
    for _ in 0..2 {
        let (errors, notes) = place.run(&mut checksum);
        assert_eq!(codes(&errors), [ErrorCode::Unsupported]);
        assert_eq!(errors[0].path, Some(shown(&place.at("left"))));
        assert!(lock(&notes.checksums).is_empty());
    }
}

#[test]
fn names_are_paired_exactly_first_and_nothing_is_left_out() {
    let place = Place::new();
    let facts = place.disk().facts(&place.put("x", "x")).unwrap();
    let items = |names: &[&str]| names.iter().map(|name| (name.into(), facts)).collect();
    let left = items(&["README", "readme", "B", "ı", "only", "ReadMe"]);
    let right = items(&["Readme", "readme", "b", "i", "c"]);
    let name = |item: Option<(std::ffi::OsString, Facts)>| {
        item.map_or("-".into(), |(name, _)| name.into_string().unwrap())
    };
    let pairs = crate::works::compare::pairs(left, right).into_iter();
    let mut pairs: Vec<_> = pairs.map(|(a, b)| (name(a), name(b))).collect();
    pairs.sort();
    let mut expected = vec![
        ("-", "c"),
        ("B", "b"),
        ("README", "Readme"),
        ("ReadMe", "-"),
        ("only", "-"),
        ("readme", "readme"),
    ];
    // Windows keeps these two apart.
    if cfg!(windows) {
        expected.extend([("-", "i"), ("ı", "-")]);
    } else {
        expected.push(("ı", "i"));
    }
    expected.sort_unstable();
    let pairs: Vec<_> = pairs.iter().map(|(a, b)| (&**a, &**b)).collect();
    assert_eq!(pairs, expected);
}

/// Folders can tell names apart that differ only in the letter case, on Windows too.
#[test]
fn names_that_differ_only_in_case_are_all_found() {
    let place = Place::new();
    for (path, text) in [
        ("l/README", "one"),
        ("l/readme", "same"),
        ("r/readme", "same"),
        // Similar and not the same: Unicode has one capital letter for both.
        ("l/ı.txt", "dotless"),
        ("r/i.txt", "dot"),
        ("l/Sub/File.TXT", "the new version"),
        ("r/sub/file.txt", "old"),
    ] {
        place.put(path, text);
    }
    if place.tree("l").len() < 5 {
        // This disk has only one file of the two.
        return;
    }
    let found = compare(&place, true);
    let kinds: Vec<_> = found
        .iter()
        .map(|found| (&*found.path, found.kind))
        .collect();
    assert!(
        kinds.contains(&("README", DifferenceKind::OnlyLeft)),
        "{kinds:?}"
    );
    assert!(!kinds.iter().any(|(path, _)| *path == "readme"));
    let of = |side: &Option<gf_contracts::ops::FileFacts>| side.as_ref().unwrap().path.clone();
    let file = found.iter().find(|f| f.path.ends_with("File.TXT")).unwrap();
    assert_eq!(of(&file.left), shown(&place.at("l/Sub/File.TXT")));
    assert_eq!(of(&file.right), shown(&place.at("r/sub/file.txt")));

    let changes = found.iter().map(|found| change(found, Side::Right));
    let (left, right) = (place.at("l"), place.at("r"));
    let mut work = Synchronise::new(left, right, changes.collect(), false).unwrap();
    assert_eq!(place.sync(&place.disk(), &mut work).0, []);
    assert_eq!(place.text("r/README"), "one");
    assert_eq!(place.text("r/readme"), "same");
    assert_eq!(place.text("r/sub/file.txt"), "the new version");
    assert!(!place.has("r/Sub"));
}
