use crate::{
    ARCHITECTURE, Attempt, Failure, Installation, PROGRAM, Release, State, Trial, version_of,
};
use std::fs;
use std::path::PathBuf;

mod bundle;
mod manifest;
mod package;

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
            if let Some(number) = version_of(version.trim_start_matches('~')) {
                let release = installation.version(version).join("release.json");
                fs::write(release, envelope(&number.to_string())).unwrap();
            }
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

/// What every version of the application has in its folder.
fn envelope(version: &str) -> Vec<u8> {
    let hash = "0".repeat(64);
    let manifest = format!(
        r#"{{"version":"{version}","architecture":"{ARCHITECTURE}","files":[
            {{"path":"{PROGRAM}","size":7,"sha256":"{hash}","offset":0,"packed":1}}]}}"#
    );
    Release::sign(&manifest, &[1; 32]).unwrap()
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
    state.take_back("it fails");
    assert_eq!(state.current, "1.0.0");
    let failed = Failure {
        version: "1.1.0".into(),
        reason: "it fails".into(),
    };
    assert_eq!(state.failed, Some(failed));
    assert_eq!(state.trial, None);
    // Nothing is left to go back to.
    let before = state.clone();
    state.take_back("again");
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
    folder.0.set(&state).unwrap();
    assert_eq!(folder.0.state().unwrap(), state);
}

#[test]
fn a_damaged_state_is_replaced_by_the_newest_version() {
    let versions = ["1.9.0", "1.10.0", "1.10.0-preview.2", "other"];
    let folder = Folder::new("damaged", &versions);
    fs::create_dir(folder.0.version("2.0.0")).unwrap();
    let file = folder.0.root().join("state.json");
    // It may never have been started, so the one before it stays to come back to.
    let newest = on_trial("1.10.0", "1.10.0-preview.2", 0);
    for text in [
        "",
        "{",
        "{}",
        r#"{"current":"..\\..\\x"}"#,
        r#"{"current":"../x"}"#,
        r#"{"current":"/x"}"#,
        r#"{"current":"2024"}"#,
        r#"{"current":"C:x"}"#,
        r#"{"current":"1.9.0","next":"../x"}"#,
        r#"{"current":"1.9.0","trial":{"previous":"../x","starts":2}}"#,
    ] {
        fs::write(&file, text).unwrap();
        assert_eq!(folder.0.state().unwrap(), newest, "{text}");
    }
    fs::remove_file(&file).unwrap();
    assert_eq!(folder.0.state().unwrap(), newest);
    folder.0.change(|_| ()).unwrap();
    assert_eq!(folder.0.stored().unwrap(), Some(newest));
}

#[test]
fn changes_wait_for_each_other() {
    const CHANGES: u32 = 200;
    let folder = Folder::new("changes", &["1.0.0", "1.1.0"]);
    folder.0.set(&on_trial("1.1.0", "1.0.0", 0)).unwrap();
    std::thread::scope(|scope| {
        for _ in 0..4 {
            scope.spawn(|| {
                for _ in 0..CHANGES / 4 {
                    let count = |state: &mut State| state.trial.as_mut().unwrap().starts += 1;
                    folder.0.change(count).unwrap();
                }
            });
        }
    });
    let state = folder.0.state().unwrap();
    assert_eq!(state, on_trial("1.1.0", "1.0.0", CHANGES));
}

/// Like a virus scanner, which lets nobody else use the file for a moment.
#[cfg(windows)]
#[test]
fn a_state_in_use_is_tried_again() {
    use std::os::windows::fs::OpenOptionsExt;
    let folder = Folder::new("scanned", &["1.0.0", "1.1.0"]);
    folder.0.set(&State::new("1.0.0".into())).unwrap();
    let scanned = |action: &dyn Fn()| {
        let file = folder.0.root().join("state.json");
        let file = fs::OpenOptions::new().read(true).share_mode(0).open(file);
        std::thread::scope(|scope| {
            scope.spawn(|| {
                std::thread::sleep(std::time::Duration::from_millis(200));
                drop(file.unwrap());
            });
            action();
        });
    };
    scanned(&|| assert_eq!(folder.0.state().unwrap().current, "1.0.0"));
    scanned(&|| folder.0.set(&State::new("1.1.0".into())).unwrap());
    assert_eq!(folder.0.state().unwrap().current, "1.1.0");
}

#[test]
fn an_installation_is_found_from_its_programs() {
    let folder = Folder::new("found", &["1.0.0"]);
    let of = |path: PathBuf| Installation::of(&path);
    assert_eq!(of(folder.0.program("1.0.0")), Some(folder.0.clone()));
    assert_eq!(of(folder.0.launcher()), Some(folder.0.clone()));
    assert_eq!(of(folder.0.root().join("release").join(PROGRAM)), None);
    assert_eq!(of(folder.0.versions().join("release").join(PROGRAM)), None);
}

#[test]
fn only_the_current_version_confirms() {
    let folder = Folder::new("confirms", &["1.0.0", "1.1.0"]);
    let state = on_trial("1.1.0", "1.0.0", 1);
    folder.0.set(&state).unwrap();
    let (old, new) = (folder.0.program("1.0.0"), folder.0.program("1.1.0"));
    assert!(!folder.0.is_on_trial(&old));
    assert!(folder.0.is_on_trial(&new));
    assert!(!folder.0.confirm(&old).unwrap());
    assert_eq!(folder.0.state().unwrap(), state);
    // Nothing but the state knows which one works; without it, the newer one is on trial.
    assert_eq!(folder.0.other(&[]).unwrap(), on_trial("1.1.0", "1.0.0", 0));
    // Neither does a version that cannot store its answer: it is taken back.
    let blocked = folder.0.root().join("state.new");
    fs::create_dir(&blocked).unwrap();
    folder.0.confirm(&new).unwrap_err();
    assert_eq!(folder.0.other(&[]).unwrap(), on_trial("1.1.0", "1.0.0", 0));
    fs::remove_dir(&blocked).unwrap();
    assert!(folder.0.confirm(&new).unwrap());
    assert_eq!(folder.0.other(&[]).unwrap(), State::new("1.1.0".into()));
    assert!(!folder.0.is_on_trial(&new));
    assert_eq!(folder.0.state().unwrap(), State::new("1.1.0".into()));
}

#[test]
fn unused_versions_are_removed() {
    let versions = ["1.0.0", "1.1.0", "1.2.0", "other"];
    let folder = Folder::new("tidy", &[&versions[..], &["1.3.0", "~1.4.0"]].concat());
    let mut state = on_trial("1.1.0", "1.0.0", 1);
    state.next = Some("1.2.0".into());
    folder.0.set(&state).unwrap();
    folder.0.tidy().unwrap();
    assert_eq!(folder.versions(), versions);
}

/// Other programs keep their versions in such folders as well, and users their backups.
#[test]
fn versions_of_others_stay() {
    let folder = Folder::new("others", &["1.0.0", "1.1.0"]);
    let file = |name: &str| folder.0.version(name).join("mine.txt");
    for name in ["3.11.4", "~3.12.0", "1.1.0-backup"] {
        fs::create_dir(folder.0.version(name)).unwrap();
        fs::write(file(name), "mine").unwrap();
    }
    // One that looks more like ours, and a copy of ours under another name.
    fs::write(folder.0.program("3.11.4"), "").unwrap();
    fs::write(folder.0.version("3.11.4").join("release.json"), "{}").unwrap();
    let copied = folder.0.version("1.1.0-backup").join("release.json");
    fs::write(copied, envelope("1.1.0")).unwrap();
    folder.0.set(&State::new("1.0.0".into())).unwrap();
    folder.0.tidy().unwrap();
    let left = ["1.0.0", "1.1.0-backup", "3.11.4", "~3.12.0"];
    assert_eq!(folder.versions(), left);
    for name in &left[1..] {
        assert_eq!(fs::read(file(name)).unwrap(), b"mine");
    }
}

#[cfg(unix)]
#[test]
fn a_link_is_not_followed() {
    let folder = Folder::new("link", &["1.0.0"]);
    let outside = Folder::new("outside", &["1.0.0"]);
    folder.0.set(&State::new("1.0.0".into())).unwrap();
    let link = folder.0.version("0.9.0");
    std::os::unix::fs::symlink(outside.0.version("1.0.0"), link).unwrap();
    folder.0.tidy().unwrap();
    assert!(outside.0.has("1.0.0"));
}
