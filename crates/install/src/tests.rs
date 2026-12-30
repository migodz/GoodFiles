use crate::{Attempt, Installation, PROGRAM, State, Trial};
use std::fs;
use std::path::PathBuf;

/// An installation with these versions, removed at the end.
struct Folder(Installation);

impl Folder {
    fn new(test: &str, versions: &[&str]) -> Self {
        let root = std::env::temp_dir().join(format!("gf-install-{test}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let installation = Installation::at(root);
        for version in versions {
            fs::create_dir_all(installation.version(version)).unwrap();
            fs::write(installation.program(version), "program").unwrap();
        }
        fs::create_dir_all(installation.versions()).unwrap();
        Self(installation)
    }

    fn versions(&self) -> Vec<String> {
        let mut names: Vec<_> = fs::read_dir(self.0.versions())
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(self.0.root());
    }
}

fn updating(current: &str, next: &str) -> State {
    State {
        next: Some(next.into()),
        ..State::new(current.into())
    }
}

fn on_trial(current: &str, previous: &str, starts: u32) -> State {
    State {
        trial: Some(Trial {
            previous: previous.into(),
            starts,
        }),
        ..State::new(current.into())
    }
}

#[test]
fn an_update_is_tried_and_then_confirmed() {
    let mut state = updating("1.0.0", "1.1.0");
    assert_eq!(state.begin(|_| true), Attempt::Watched);
    assert_eq!(state, on_trial("1.1.0", "1.0.0", 1));
    state.confirm();
    assert_eq!(state, State::new("1.1.0".into()));
    assert_eq!(state.begin(|_| true), Attempt::Plain);
}

#[test]
fn a_version_that_fails_is_taken_back() {
    let mut state = on_trial("1.1.0", "1.0.0", 1);
    state.take_back();
    assert_eq!(state.current, "1.0.0");
    assert_eq!(state.failed.as_deref(), Some("1.1.0"));
    assert_eq!(state.trial, None);
    // Nothing is left to go back to.
    let before = state.clone();
    state.take_back();
    assert_eq!(state, before);
}

#[test]
fn a_version_is_taken_back_after_two_starts_without_an_answer() {
    let mut state = on_trial("1.1.0", "1.0.0", 1);
    assert_eq!(state.begin(|_| true), Attempt::Watched);
    assert_eq!(state.current, "1.1.0");
    assert_eq!(state.begin(|_| true), Attempt::Plain);
    assert_eq!(state.current, "1.0.0");
}

#[test]
fn closing_early_does_not_count_as_a_start() {
    let mut state = updating("1.0.0", "1.1.0");
    for _ in 0..5 {
        assert_eq!(state.begin(|_| true), Attempt::Watched);
        state.undecided();
    }
    assert_eq!(state.current, "1.1.0");
}

#[test]
fn an_incomplete_version_does_not_start() {
    let mut state = updating("1.0.0", "1.1.0");
    assert_eq!(state.begin(|_| false), Attempt::Plain);
    assert_eq!(state, State::new("1.0.0".into()));
}

#[test]
fn a_later_update_during_a_trial_keeps_the_version_that_works() {
    let mut state = on_trial("1.1.0", "1.0.0", 1);
    state.next = Some("1.2.0".into());
    assert_eq!(state.begin(|_| true), Attempt::Watched);
    assert_eq!(state, on_trial("1.2.0", "1.0.0", 1));
}

#[test]
fn the_state_is_stored() {
    let folder = Folder::new("stored", &["1.0.0"]);
    let state = on_trial("1.1.0", "1.0.0", 1);
    folder.0.change(|stored| *stored = state.clone()).unwrap();
    assert_eq!(folder.0.state().unwrap(), state);
}

#[test]
fn a_damaged_state_is_replaced_by_the_newest_version() {
    let folder = Folder::new("damaged", &["1.9.0", "1.10.0", "1.10.0-preview.2", "other"]);
    fs::create_dir(folder.0.version("2.0.0")).unwrap();
    let file = folder.0.root().join("state.json");
    for text in [
        "",
        "{",
        "{}",
        r#"{"current":"..\\..\\x"}"#,
        r#"{"current":"/x"}"#,
    ] {
        fs::write(&file, text).unwrap();
        assert_eq!(folder.0.state().unwrap().current, "1.10.0", "{text}");
    }
    fs::remove_file(&file).unwrap();
    assert_eq!(folder.0.state().unwrap().current, "1.10.0");
}

#[test]
fn an_installation_is_found_from_its_programs() {
    let folder = Folder::new("found", &["1.0.0"]);
    let of = |path: PathBuf| Installation::of(&path);
    assert_eq!(of(folder.0.program("1.0.0")), None, "not installed");
    folder.0.change(|_| ()).unwrap();
    fs::write(folder.0.root().join("state.json"), r#"{"current":"1.0.0"}"#).unwrap();
    assert_eq!(of(folder.0.program("1.0.0")), Some(folder.0.clone()));
    assert_eq!(of(folder.0.launcher()), Some(folder.0.clone()));
    assert_eq!(of(folder.0.root().join("other").join(PROGRAM)), None);
}

#[test]
fn only_the_current_version_confirms() {
    let folder = Folder::new("confirms", &["1.0.0", "1.1.0"]);
    let state = on_trial("1.1.0", "1.0.0", 1);
    folder.0.change(|stored| *stored = state.clone()).unwrap();
    folder.0.confirm(&folder.0.program("1.0.0")).unwrap();
    assert_eq!(folder.0.state().unwrap(), state);
    folder.0.confirm(&folder.0.program("1.1.0")).unwrap();
    assert_eq!(folder.0.state().unwrap(), State::new("1.1.0".into()));
}

#[test]
fn unused_versions_are_removed() {
    let versions = ["1.0.0", "1.1.0", "1.2.0", "1.3.0", "1.4.0.partial"];
    let folder = Folder::new("tidy", &versions);
    let mut state = on_trial("1.1.0", "1.0.0", 1);
    state.next = Some("1.2.0".into());
    folder.0.change(|stored| *stored = state).unwrap();
    folder.0.tidy().unwrap();
    assert_eq!(folder.versions(), versions[..3]);
}
