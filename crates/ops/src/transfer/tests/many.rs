//! Many conflicts at the same time.

use super::*;

const LIMIT: Option<u64> = Some(u64::MAX);

/// Conflicts of files of which it is not known whether they are the same.
fn open(place: &Place, conflicts: &Conflicts, count: usize) {
    place.put("a/x", "same size");
    place.put("b/x", "size same");
    let disk = place.disk();
    let facts = |path| disk.facts(&place.at(path)).unwrap();
    let (incoming, existing) = (facts("a/x"), facts("b/x"));
    for number in 0..count {
        let entry = place.entry("a/x", "b/x");
        let known = entry.source.clone();
        let both = place.at(&format!("b/x ({number})"));
        let item = Item::new(entry, incoming, true);
        let asked = conflicts.ask(item, (existing, LIMIT), known, both);
        assert!(asked.is_ok());
    }
}

/// Comparing goes on while the user thinks, and with it the list of operations is shown.
#[test]
fn the_time_for_finding_the_next_files_to_compare_does_not_grow_with_the_number() {
    const COUNT: usize = 60_000;
    let place = Place::new();
    let conflicts = Conflicts::new(None);
    open(&place, &conflicts, COUNT);
    let start = Instant::now();
    let mut last = 0;
    for _ in 0..COUNT {
        let (id, _, _) = conflicts.uncompared().unwrap();
        assert!(id > last, "in the order in which they are shown");
        last = id;
        conflicts.set_identical(id, false);
    }
    // Looking through all of them each time would take minutes.
    let elapsed = start.elapsed();
    assert!(elapsed < Duration::from_secs(5), "{elapsed:?}");
    assert!(conflicts.uncompared().is_none());
}

#[test]
fn what_changes_among_many_conflicts_is_compared_again() {
    let place = Place::new();
    let conflicts = Conflicts::new(None);
    open(&place, &conflicts, 5);
    let compare_all = || {
        let mut compared = vec![];
        while let Some((id, _, _)) = conflicts.uncompared() {
            compared.push(id);
            conflicts.set_identical(id, true);
        }
        compared
    };
    assert_eq!(compare_all(), [1, 2, 3, 4, 5]);
    // The first ones are gone, and others come.
    let skip = [1, 2].map(|conflict| ConflictDecision {
        conflict,
        resolution: Resolution::Skip,
    });
    conflicts.decide(&skip, None).unwrap();
    assert!(compare_all().is_empty());
    conflicts.take_decided();
    // Files of the same size as before.
    place.put_old("b/x", "other one", 60);
    let disk = place.disk();
    let free = |_: &Path, _| unreachable!();
    assert!(conflicts.renew(&disk, free).changed);
    assert_eq!(compare_all(), [6, 7, 8]);
    // One that was compared belongs to a number that is no longer there.
    conflicts.set_identical(3, false);
    assert!(conflicts.open(9).iter().all(|c| c.identical == Some(true)));
    // While the first one is compared, it changes.
    place.put_old("b/x", "third one", 30);
    conflicts.renew(&disk, free);
    let (first, _, _) = conflicts.uncompared().unwrap();
    place.put_old("b/x", "forth one", 20);
    conflicts.renew(&disk, free);
    conflicts.set_identical(first, false);
    assert_eq!(compare_all().len(), 3);
    fs::remove_file(place.at("b/x")).unwrap();
    conflicts.renew(&disk, free);
    assert_eq!(conflicts.count(), 0);
    assert!(conflicts.uncompared().is_none());
}

/// A task that ended stays in the list for a while.
#[test]
fn what_was_brought_is_forgotten_on_request() {
    let conflicts = Conflicts::new(None);
    for number in 0..1000 {
        conflicts.brought(Path::new(&format!("/b/{number}")));
    }
    assert!(conflicts.has_brought(Path::new("/b/7/x")));
    assert_eq!(conflicts.remembers(), 1000);
    conflicts.forget();
    assert_eq!(conflicts.remembers(), 0);
    assert!(!conflicts.has_brought(Path::new("/b/7/x")));
}
