//! Another program puts a link in the place of a folder while an operation works in it.

use super::*;

/// The folder in which work goes on, and one beside it that nobody chose, with the same
/// contents.
struct Pair {
    place: Place,
    kept: Vec<(PathBuf, fs::Metadata)>,
}

impl Pair {
    fn new() -> Self {
        let place = Place::new();
        let mut kept = vec![];
        for name in ["one.txt", "sub/two.txt", "sub/deep/three.txt"] {
            let work = place.put(&format!("a/{name}"), "text");
            let other = place.put(&format!("precious/{name}"), "text");
            // Neither the size nor the date tells them apart.
            let date = fs::metadata(&work).unwrap().modified().unwrap();
            let file = fs::File::options().write(true).open(&other).unwrap();
            file.set_modified(date).unwrap();
            drop(file);
            kept.push((other.clone(), fs::metadata(&other).unwrap()));
        }
        fs::create_dir(place.at("precious/sub/deep/empty")).unwrap();
        fs::create_dir(place.at("a/sub/deep/empty")).unwrap();
        Self { place, kept }
    }

    /// Replaces `a`, or a folder in it, by a link to what has the same path in `precious`.
    fn swap(&self, folder: &str) -> impl FnOnce() + Send + 'static {
        let from = self.place.at(&format!("a/{folder}"));
        let aside = self.place.at("aside");
        let other = self.place.at(&format!("precious/{folder}"));
        move || {
            if fs::rename(&from, aside).is_ok() {
                link_folder(&other, &from);
            }
        }
    }

    fn check(&self, note: &str) {
        for (path, before) in &self.kept {
            let now = fs::metadata(path).unwrap_or_else(|e| panic!("{note}: {path:?}: {e}"));
            assert_eq!(now.permissions(), before.permissions(), "{note}: {path:?}");
        }
        assert!(self.place.has("precious/sub/deep/empty"), "{note}");
    }
}

/// Lets a link appear before each step of the work in turn.
fn at_every_step(work: impl Fn(&Place) -> Box<dyn Work>) {
    if !can_link() {
        return;
    }
    for folder in ["", "sub", "sub/deep"] {
        for step in 1.. {
            let pair = Pair::new();
            let disk = Faulty::new(pair.place.disk(), 0, Fault::Call);
            disk.at_step(step, pair.swap(folder));
            let mut work = work(&pair.place);
            let (result, _) = pair
                .place
                .run_loosely(&disk, &mut *work, &Conflicts::new(None));
            let _ = result.unwrap();
            pair.check(&format!("{folder:?} before step {step}"));
            if !disk.happened() {
                assert!(step > 8, "{step}");
                break;
            }
        }
    }
}

#[test]
fn deleting_never_reaches_through_a_link_that_appears_meanwhile() {
    at_every_step(|place| Box::new(DeletePermanently::new(vec![place.at("a")]).unwrap()));
}

#[test]
fn attributes_never_change_through_a_link_that_appears_meanwhile() {
    at_every_step(|place| {
        let items = vec![place.at("a")];
        Box::new(SetAttributes::new(items, Some(true), None, true))
    });
}

#[test]
fn a_link_is_deleted_and_not_what_it_leads_to() {
    if !can_link() {
        return;
    }
    let place = Place::new();
    let kept = place.put("kept/file", "x");
    place.put("a/file", "x");
    link_folder(&place.at("kept"), &place.at("a/link"));
    link_folder(&place.at("kept"), &place.at("top"));
    let items = vec![place.at("a"), place.at("top")];
    let mut delete = DeletePermanently::new(items).unwrap();
    assert_eq!(place.run(&mut delete).0, []);
    assert!(!place.has("a") && !place.has("top") && kept.exists());
}
