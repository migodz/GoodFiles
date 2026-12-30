//! What a transfer says about the places of the items, so that notes and tags can follow them.

use super::*;
use std::collections::BTreeMap;

#[derive(Debug, PartialEq)]
enum Told {
    Created(PathBuf),
    Moved(PathBuf, PathBuf),
    Removed(PathBuf),
}

#[derive(Default)]
struct Follower(Mutex<Vec<Told>>);

impl Watch for Follower {
    fn total(&self, _: i64, _: i64) {}
    fn current(&self, _: &Path) {}
    fn phase(&self, _: Phase) {}
    fn conflicts(&self) {}
    fn created(&self, path: &Path) {
        lock(&self.0).push(Told::Created(path.to_owned()));
    }
    fn moved(&self, from: &Path, to: &Path) {
        lock(&self.0).push(Told::Moved(from.to_owned(), to.to_owned()));
    }
    fn removed(&self, path: &Path) {
        lock(&self.0).push(Told::Removed(path.to_owned()));
    }
    fn replaced(&self, path: &Path) {
        self.removed(path);
    }
}

impl Follower {
    /// Where the items are now that were at these places.
    fn follow(&self, items: Vec<PathBuf>) -> BTreeMap<PathBuf, Option<PathBuf>> {
        let find = |item: PathBuf| {
            // Joining an empty path adds a separator, which paths ignore.
            let mut now = Some(item.clone());
            for told in lock(&self.0).iter() {
                let at = now.clone().unwrap_or_default();
                match told {
                    Told::Moved(from, to) => {
                        if let Ok(below) = at.strip_prefix(from) {
                            now = Some(to.join(below));
                        }
                    }
                    Told::Removed(path) if at.starts_with(path) => now = None,
                    _ => {}
                }
            }
            (item, now)
        };
        items.into_iter().map(find).collect()
    }

    fn was_created(&self, path: &Path) -> bool {
        let told = lock(&self.0);
        let mut told = told.iter();
        told.any(|told| matches!(told, Told::Created(created) if created == path))
    }
}

fn run(
    way: Way,
    disk: &dyn Disk,
    control: &Control,
    entries: Vec<Entry>,
    folders: Vec<Opened>,
    told: &Follower,
) -> Outcome {
    let notes = Notes::default();
    Transfer {
        disk,
        control,
        recorder: &Records {
            notes: &notes,
            lost: &|| false,
        },
        watch: told,
        conflicts: &Conflicts::new(None),
        mode: way.mode,
        verify: false,
        workers: 1,
        names: None,
        deleted: None,
        exact: None,
    }
    .run(entries, folders)
}

/// Every file is where it was told to be, and what was copied only in part is listed.
fn check(place: &Place, way: Way, before: &[(PathBuf, String)], told: &Follower, what: &str) {
    let now: BTreeMap<String, Vec<PathBuf>> = {
        let mut now = BTreeMap::<String, Vec<PathBuf>>::new();
        for (path, text) in place.files("a").into_iter().chain(place.files("b")) {
            now.entry(text).or_default().push(path);
        }
        now
    };
    let places = told.follow(before.iter().map(|(path, _)| path.clone()).collect());
    for (path, text) in before {
        let at = places[path].clone();
        let at = at
            .unwrap_or_else(|| panic!("{what}: {} is lost: {:#?}", path.display(), lock(&told.0)));
        assert!(now[text].contains(&at), "{what}: {}", at.display());
    }
    let copied = place.files("b");
    if way.mode == Mode::Copy && copied.len() < before.len() {
        for (path, _) in copied {
            assert!(told.was_created(&path), "{what}: {}", path.display());
        }
    }
    if way.mode == Mode::Move && !place.has("a/f") && place.has("b/f") {
        assert!(
            !places
                .values()
                .flatten()
                .any(|at| at.starts_with(place.at("a")))
        );
    }
}

#[test]
fn a_folder_that_arrives_in_part_is_told_item_by_item() {
    for way in [COPY, MOVE] {
        for cancels in [true, false] {
            for step in 1.. {
                let place = Place::new();
                for name in ["1", "2", "sub/3", "sub/deep/4", "sub/deep/5", "z/6"] {
                    place.put(&format!("a/f/{name}"), name);
                }
                fs::create_dir(place.at("b")).unwrap();
                let before = place.files("a");
                let what = format!("{:?}, {cancels}, step {step}", way.mode);
                let control = Arc::new(Control::new(Arc::default()));
                let told = Follower::default();
                let fault = Fault::Error(ErrorKind::PermissionDenied);
                let at = if cancels { 0 } else { step };
                let disk = place.failing(at, fault).with_drives(&place.0);
                if cancels {
                    let cancel = control.clone();
                    disk.at_step(step, move || cancel.cancel());
                }
                let entries = vec![place.entry("a/f", "b/f")];
                let mut outcome = run(way, &disk, &control, entries, vec![], &told);
                check(&place, way, &before, &told, &what);
                if if cancels {
                    !disk.happened()
                } else {
                    !disk.reached()
                } {
                    break;
                }
                if !cancels && !outcome.failures.is_empty() {
                    let left = std::mem::take(&mut outcome.failures).into_iter();
                    let left = left.map(|failure| failure.entry).collect();
                    let disk = place.drives();
                    let again = run(way, &disk, &control, left, outcome.folders, &told);
                    assert_eq!(codes(&again), [], "{what}");
                    check(&place, way, &before, &told, &format!("{what}, again"));
                }
            }
        }
    }
}

#[test]
fn what_is_replaced_is_told_before_what_replaces_it() {
    for (way, folder) in [(COPY, false), (COPY, true), (MOVE, false), (MOVE, true)] {
        let place = Place::new();
        let inside = if folder { "/1" } else { "" };
        place.put(&format!("a/x{inside}"), "new");
        place.put(&format!("b/x{inside}"), "old and longer");
        let disk = place.drives();
        let entry = Entry {
            decision: Some(Decision {
                about: Some(disk.facts(&place.at("b/x")).unwrap()),
                ..Resolution::Replace.into()
            }),
            ..place.entry("a/x", "b/x")
        };
        let told = Follower::default();
        let control = Control::new(Arc::default());
        let outcome = run(way, &disk, &control, vec![entry], vec![], &told);
        assert_eq!(codes(&outcome), []);
        let arrived = match way.mode {
            Mode::Move => Told::Moved(place.at("a/x"), place.at("b/x")),
            _ => Told::Created(place.at("b/x")),
        };
        let told = lock(&told.0);
        assert_eq!(*told, [Told::Removed(place.at("b/x")), arrived], "{folder}");
    }
}
