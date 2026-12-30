use super::*;
use gf_contracts::ops::{ChecksumAlgorithm, Difference, DifferenceKind};
#[cfg(not(windows))]
use gf_contracts::ops::{Side, SyncChange};
use std::time::SystemTime;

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
    let mut compare = Compare::new(place.at("l"), place.at("r"), contents).unwrap();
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
    assert!(Compare::new(place.at("l"), place.at("l"), false).is_err());
    let mut wrong = Compare::new(place.at("l/kind"), place.at("r"), false).unwrap();
    let (result, _) = place.run_on(&place.disk(), &mut wrong, &Conflicts::new(None));
    assert_eq!(result.unwrap_err().code, ErrorCode::NotAFolder);
}

#[cfg(not(windows))]
fn change(difference: &Difference, to: Side) -> SyncChange {
    SyncChange {
        difference: difference.clone(),
        to,
    }
}

// Replaced files go to the recycle bin, which only the real Windows has.
#[cfg(not(windows))]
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
    let (mut errors, _) = place.run(&mut work);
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
    assert_eq!(place.tree("bin"), ["0-newer.txt"]);
    // Trying again changes nothing.
    assert_eq!(place.run(&mut work).0.len(), 2);

    for path in ["../x", "/x", "", "a/../../x", "a:b"] {
        let mut changes = vec![changes[0].clone()];
        changes[0].difference.path = path.into();
        assert!(new(changes).is_err(), "{path}");
    }
}
