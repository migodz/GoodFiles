//! No test presses a key: the window gets the message that Windows would send.

use super::*;
use crate::testing::{Events, Folder, TestDesktop};
use gf_contracts::shell::GlobalShortcut;
use gf_runtime::{Runtime, WindowId};

/// Unusual enough that nothing else on the computer has them.
const ONE: &str = "Ctrl+Alt+Shift+F22";
const OTHER: &str = "Ctrl+Alt+Shift+F23";
/// For the last test alone, because tests run side by side.
const RESTORED: &str = "Ctrl+Alt+Shift+F21";
const TAKEN: &str = "Ctrl+Alt+Shift+F20";
const UNSTORED: &str = "Ctrl+Alt+Shift+F19";

fn hotkey(folder: &Folder, desktop: &Arc<TestDesktop>) -> Arc<Hotkey> {
    let file = folder.path().join("data").join("shortcut.txt");
    Arc::new(Hotkey::new(file, desktop.clone()))
}

fn runtime(events: &Events, hotkey: &Arc<Hotkey>) -> Runtime {
    let own = hotkey.clone();
    events.alone(move |builder| own.register(builder))
}

fn set(runtime: &Runtime, shortcut: Option<&str>) -> Option<ErrorCode> {
    let shortcut = shortcut.map(str::to_owned);
    let params = GlobalShortcut { shortcut };
    let result = runtime.context().call::<SetGlobalShortcut>(params);
    result.err().map(|error| error.code)
}

fn get(runtime: &Runtime) -> (Option<String>, bool) {
    let state = runtime.context().call::<GetGlobalShortcut>(Empty {});
    let state = state.unwrap();
    (state.shortcut, state.active)
}

fn press(hotkey: &Hotkey) {
    let state = hotkey.lock();
    let (window, number) = (state.window.as_ref().unwrap(), state.active.unwrap());
    window.send(WM_HOTKEY, number, 0);
}

/// Registers a shortcut as another application would.
struct Other(Window);

impl Other {
    /// `None` while something else has the shortcut.
    fn new(shortcut: &str) -> Option<Self> {
        let chord = Chord::parse(shortcut).unwrap();
        let window = Window::open(Pressed {
            context: Events::default().alone(|_| ()).context().downgrade(),
            desktop: Arc::new(crate::desktop::NoDesktop),
        })
        .unwrap();
        (window.send(WM_REGISTER, 9, chord.packed()) == 0).then_some(Self(window))
    }

    fn end(self) {
        self.0.send(WM_UNREGISTER, 9, 0);
    }
}

#[test]
fn pressing_the_shortcut_shows_a_window_and_tells_it() {
    let (folder, events) = (Folder::new("hotkey"), Events::default());
    let desktop = TestDesktop::with(Some(WindowId(7)));
    let hotkey = hotkey(&folder, &desktop);
    let runtime = runtime(&events, &hotkey);
    assert_eq!(set(&runtime, Some("shift+ctrl+alt+f22")), None);
    assert_eq!(get(&runtime), (Some(ONE.into()), true));
    press(&hotkey);
    assert_eq!(desktop.shown(), [None]);
    let sent = events.sent();
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0].0, Some(WindowId(7)));
    assert_eq!(sent[0].1, "shell.globalShortcutPressed");
    // The next one replaces it, so it is free again.
    assert_eq!(set(&runtime, Some(OTHER)), None);
    Other::new(ONE).unwrap().end();
    assert!(Other::new(OTHER).is_none());
    assert_eq!(get(&runtime), (Some(OTHER.into()), true));
    assert_eq!(set(&runtime, None), None);
    assert_eq!(get(&runtime), (None, false));
    Other::new(OTHER).unwrap().end();
}

#[test]
fn a_shortcut_of_another_application_leaves_the_previous_one() {
    let (folder, events) = (Folder::new("hotkey"), Events::default());
    let desktop = TestDesktop::with(Some(WindowId(1)));
    let hotkey = hotkey(&folder, &desktop);
    let runtime = runtime(&events, &hotkey);
    assert_eq!(set(&runtime, Some("Ctrl+Alt+Shift+F18")), None);
    let other = Other::new(TAKEN).unwrap();
    let taken = Some(ErrorCode::AlreadyExists);
    assert_eq!(set(&runtime, Some(TAKEN)), taken);
    let invalid = Some(ErrorCode::InvalidRequest);
    assert_eq!(set(&runtime, Some("Win+E")), invalid);
    assert_eq!(get(&runtime), (Some("Ctrl+Alt+Shift+F18".into()), true));
    press(&hotkey);
    assert_eq!(events.sent().len(), 1);
    other.end();
    assert_eq!(set(&runtime, Some(TAKEN)), None);
}

#[test]
fn the_shortcut_returns_at_the_next_start() {
    let (folder, events) = (Folder::new("hotkey"), Events::default());
    let desktop = TestDesktop::with(None);
    let first = hotkey(&folder, &desktop);
    assert_eq!(set(&runtime(&events, &first), Some(RESTORED)), None);
    first.stop();
    // Another application was faster.
    let other = loop {
        // The window that was closed goes on its own thread.
        if let Some(other) = Other::new(RESTORED) {
            break other;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    };
    let second = hotkey(&folder, &desktop);
    let runtime = runtime(&events, &second);
    assert_eq!(get(&runtime), (Some(RESTORED.into()), false));
    other.end();
    assert_eq!(get(&runtime), (Some(RESTORED.into()), true));
    // Without a window that could be shown, nobody is told.
    press(&second);
    assert!(events.sent().is_empty());
}

#[test]
fn turned_off_differs_from_never_chosen() {
    let folder = Folder::new("hotkey");
    let hotkey = hotkey(&folder, &TestDesktop::with(None));
    let read = || {
        let mut state = State::default();
        hotkey.read(&mut state);
        state.chord.map(|chord| chord.to_string())
    };
    assert_eq!(read().as_deref(), Some(DEFAULT));
    hotkey.write(None).unwrap();
    assert_eq!(read(), None);
    hotkey.write(Chord::parse("Alt+Space")).unwrap();
    assert_eq!(read().as_deref(), Some("Alt+Space"));
    std::fs::write(&hotkey.file, "Win+E").unwrap();
    assert_eq!(read().as_deref(), Some(DEFAULT));
}

#[test]
fn a_shortcut_that_cannot_be_stored_is_not_taken() {
    let (folder, events) = (Folder::new("hotkey"), Events::default());
    let in_the_way = folder.file("data", b"");
    let hotkey = hotkey(&folder, &TestDesktop::with(None));
    // Nothing is registered before, so that no test takes the default.
    hotkey.lock().known = true;
    let runtime = runtime(&events, &hotkey);
    assert!(set(&runtime, Some(UNSTORED)).is_some());
    assert_eq!(get(&runtime), (None, false));
    Other::new(UNSTORED).unwrap().end();
    std::fs::remove_file(in_the_way).unwrap();
}
