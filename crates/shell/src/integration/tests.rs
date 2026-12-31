//! Everything happens below a key of the test. No test changes what opens folders here, or
//! what starts with Windows.

use super::*;
use crate::registry::tests::Scratch;
use crate::registry::{Raw, UserKeys};
use crate::testing::Events;
use gf_contracts::Empty;
use windows::Win32::System::Registry::{REG_BINARY, REG_EXPAND_SZ};

const OPEN: &str = "Software\\Classes\\Directory\\shell\\open\\command";
const VERBS: &str = "Software\\Classes\\Directory\\shell";
const DRIVE: &str = "Software\\Classes\\Drive\\shell\\open\\command";
const WIN_E: &str = "Software\\Classes\\CLSID\\{52205fd8-5dfb-447d-801a-d0b52f2e83e1}\\shell\\opennewwindow\\command";
const COMMAND: &str = "\"D:\\程序 文件\\goodfiles.exe\" \"%1\"";

const ON: Integration = Integration {
    default_file_manager: true,
    start_with_windows: false,
};
const OFF: Integration = Integration {
    default_file_manager: false,
    start_with_windows: false,
};

fn at(keys: &UserKeys, program: &str) -> Integrated {
    Integrated::new(Places {
        data: "没有这个文件夹".into(),
        keys: keys.clone(),
        program: program.into(),
        real: false,
    })
}

fn new(keys: &UserKeys) -> Integrated {
    at(keys, "D:\\程序 文件\\goodfiles.exe")
}

/// Every person has these two keys.
fn classes(keys: &UserKeys) {
    keys.set_text("Software\\Classes", "", "x").unwrap();
    keys.delete_value("Software\\Classes", "").unwrap();
}

type Values = Vec<(&'static str, Option<Raw>)>;

/// Every key below with its values as far as this crate writes any.
fn all(keys: &UserKeys, from: &str) -> Vec<(String, Values)> {
    let Some(key) = keys.open(from) else {
        return Vec::new();
    };
    let values = ["", DELEGATE, NAME, "Icon"];
    let own = values.map(|value| (value, keys.raw(from, value))).to_vec();
    let mut found = vec![(from.to_owned(), own)];
    for name in key.names() {
        found.extend(all(keys, &format!("{from}\\{name}")));
    }
    found
}

#[test]
fn folders_open_here_until_it_is_turned_off() {
    let scratch = Scratch::new("manager");
    let keys = scratch.user();
    let own = new(&keys);
    classes(&keys);
    let before = all(&keys, "Software");
    assert!(!own.get().default_file_manager);
    own.set(ON).unwrap();
    assert!(own.get().default_file_manager);
    for key in [OPEN, DRIVE] {
        assert_eq!(keys.text(key, "").as_deref(), Some(COMMAND));
        assert_eq!(keys.text(key, DELEGATE).as_deref(), Some(""));
    }
    assert_eq!(keys.text(VERBS, "").as_deref(), Some("open"));
    let window = "\"D:\\程序 文件\\goodfiles.exe\" --new-window";
    assert_eq!(keys.text(WIN_E, "").as_deref(), Some(window));
    // Places without a path stay with File Explorer.
    assert!(!keys.exists("Software\\Classes\\Folder"));
    let during = all(&keys, "Software");
    own.set(ON).unwrap();
    assert_eq!(all(&keys, "Software"), during);
    own.set(OFF).unwrap();
    assert!(!own.get().default_file_manager);
    own.undo().unwrap();
    assert_eq!(all(&keys, "Software"), before);
}

#[test]
fn what_was_there_before_comes_back_to_the_byte() {
    let scratch = Scratch::new("before");
    let keys = scratch.user();
    let text = |text: &str| text.encode_utf16().flat_map(u16::to_le_bytes).collect();
    let command = Raw {
        kind: REG_EXPAND_SZ,
        bytes: text("%ProgramFiles%\\other.exe \"%1\""),
    };
    let odd = Raw {
        kind: REG_BINARY,
        bytes: vec![1, 2, 3],
    };
    keys.set(OPEN, "", &command).unwrap();
    keys.set(OPEN, DELEGATE, &odd).unwrap();
    keys.set_text(VERBS, "", "other").unwrap();
    keys.set_text(&format!("{VERBS}\\other"), "Icon", "x")
        .unwrap();
    // A key without anything in it also stays.
    keys.set_text(DRIVE, "", "x").unwrap();
    keys.delete_value(DRIVE, "").unwrap();
    let before = all(&keys, "Software\\Classes");
    let own = new(&keys);
    own.set(ON).unwrap();
    assert!(own.get().default_file_manager);
    own.set(OFF).unwrap();
    assert_eq!(all(&keys, "Software\\Classes"), before);
    assert!(!keys.exists("Software\\GoodFiles\\DefaultFileManager"));
}

#[test]
fn changes_of_other_applications_stay() {
    let scratch = Scratch::new("others");
    let keys = scratch.user();
    let own = new(&keys);
    keys.set_text(VERBS, "", "none").unwrap();
    own.set(ON).unwrap();
    // One has replaced the command, and needs the verb. The other has a verb of its own.
    keys.set_text(OPEN, "", "other.exe \"%1\"").unwrap();
    let verbs = "Software\\Classes\\Drive\\shell";
    keys.set_text(verbs, "", "third").unwrap();
    keys.set_text(&format!("{verbs}\\third\\command"), "", "third.exe")
        .unwrap();
    assert!(!own.get().default_file_manager);
    own.set(OFF).unwrap();
    assert_eq!(keys.text(OPEN, "").as_deref(), Some("other.exe \"%1\""));
    assert_eq!(keys.text(VERBS, "").as_deref(), Some("open"));
    assert_eq!(keys.text(verbs, "").as_deref(), Some("third"));
    assert!(keys.exists(&format!("{verbs}\\third\\command")));
    assert!(!keys.exists(&format!("{verbs}\\open")));
    assert!(!keys.exists(WIN_E));
    // Turned on again, they are the earlier state.
    own.set(ON).unwrap();
    assert!(own.get().default_file_manager);
    own.set(OFF).unwrap();
    assert_eq!(keys.text(OPEN, "").as_deref(), Some("other.exe \"%1\""));
    assert_eq!(keys.text(verbs, "").as_deref(), Some("third"));
}

/// Windows asks the object behind `DelegateExecute` first, so an application may set only that.
#[test]
fn an_application_with_an_object_or_a_long_command_keeps_the_verb() {
    let object = "{11111111-2222-3333-4444-555555555555}";
    let long = format!("\"D:\\{}\\other.exe\" \"%1\"", "很长的名称".repeat(200));
    let cases: [(&str, &str, Option<&str>); 3] = [
        ("object", DELEGATE, Some("")),
        ("object-beside", DELEGATE, None),
        ("long", "", None),
    ];
    for (name, value, gone) in cases {
        let scratch = Scratch::new(name);
        let keys = scratch.user();
        let own = new(&keys);
        own.set(ON).unwrap();
        let text = if value.is_empty() { &long } else { object };
        keys.set_text(OPEN, value, text).unwrap();
        if let Some(gone) = gone {
            keys.delete_value(OPEN, gone).unwrap();
        }
        assert!(!own.get().default_file_manager, "{name}");
        own.set(OFF).unwrap();
        assert_eq!(keys.text(VERBS, "").as_deref(), Some("open"), "{name}");
        assert_eq!(keys.raw(OPEN, value), Some(Raw::text(text)), "{name}");
        // The drives are still ours.
        assert!(!keys.exists(DRIVE), "{name}");
    }
}

/// The process ended while it was being turned off.
#[test]
fn turning_it_off_can_be_finished_later() {
    let scratch = Scratch::new("again");
    let keys = scratch.user();
    keys.set_text(OPEN, "", "other.exe").unwrap();
    keys.set_text(OPEN, DELEGATE, "{earlier}").unwrap();
    keys.set_text(VERBS, "", "other").unwrap();
    let before = all(&keys, "Software\\Classes");
    let own = new(&keys);
    own.set(ON).unwrap();
    // The first steps: the verb and the object are back, the command is not.
    keys.set_text(VERBS, "", "other").unwrap();
    keys.set_text(OPEN, DELEGATE, "{earlier}").unwrap();
    own.set(OFF).unwrap();
    assert_eq!(all(&keys, "Software\\Classes"), before);
}

#[test]
fn a_copy_that_was_moved_does_not_count_as_the_earlier_state() {
    let scratch = Scratch::new("moved");
    let keys = scratch.user();
    keys.set_text(VERBS, "", "none").unwrap();
    let before = all(&keys, "Software\\Classes");
    at(&keys, "C:\\旧\\goodfiles.exe").set(ON).unwrap();
    let own = new(&keys);
    assert!(!own.get().default_file_manager);
    own.set(ON).unwrap();
    assert!(own.get().default_file_manager);
    own.set(OFF).unwrap();
    assert_eq!(all(&keys, "Software\\Classes"), before);
}

#[test]
fn it_can_be_turned_off_when_the_notes_are_lost() {
    let scratch = Scratch::new("lost");
    let keys = scratch.user();
    classes(&keys);
    let before = all(&keys, "Software");
    let own = new(&keys);
    own.set(ON).unwrap();
    keys.delete_all("Software\\GoodFiles").unwrap();
    assert!(own.get().default_file_manager);
    own.set(OFF).unwrap();
    assert_eq!(all(&keys, "Software\\Classes"), before[1..]);
}

/// The process can end at any moment. `Made` is what a note ends with.
#[test]
fn a_note_without_its_change_does_no_harm() {
    let scratch = Scratch::new("ended");
    let keys = scratch.user();
    keys.set_text(OPEN, "", "other.exe").unwrap();
    keys.set_text(VERBS, "", "open").unwrap();
    let before = all(&keys, "Software\\Classes");
    let own = new(&keys);
    own.set(ON).unwrap();
    // Neither the last change nor the end of its note was written.
    let notes = "Software\\GoodFiles\\DefaultFileManager";
    let last = keys.open(notes).unwrap().names().max().unwrap();
    keys.delete_value(&format!("{notes}\\{last}"), "Made")
        .unwrap();
    keys.delete_value(WIN_E, DELEGATE).unwrap();
    own.set(OFF).unwrap();
    assert_eq!(all(&keys, "Software\\Classes"), before);
}

#[test]
fn starting_with_windows_follows_the_registry() {
    let scratch = Scratch::new("start");
    let keys = scratch.user();
    let own = new(&keys);
    let on = Integration {
        start_with_windows: true,
        ..OFF
    };
    own.set(on).unwrap();
    let command = "\"D:\\程序 文件\\goodfiles.exe\" --background";
    assert_eq!(keys.text(RUN, NAME).as_deref(), Some(command));
    assert!(own.get().start_with_windows);
    let task_manager = |first: u8| Raw {
        kind: REG_BINARY,
        bytes: [&[first][..], &[0; 11]].concat(),
    };
    keys.set(APPROVED, NAME, &task_manager(3)).unwrap();
    assert!(!own.get().start_with_windows);
    keys.set(APPROVED, NAME, &task_manager(2)).unwrap();
    assert!(own.get().start_with_windows);
    keys.set(APPROVED, NAME, &task_manager(3)).unwrap();
    own.set(on).unwrap();
    assert!(own.get().start_with_windows);
    keys.set_text(RUN, "Other", "other.exe").unwrap();
    let moved = at(&keys, "C:\\新\\goodfiles.exe");
    assert!(!moved.get().start_with_windows);
    moved.set(OFF).unwrap();
    assert!(!own.get().start_with_windows);
    assert_eq!(keys.text(RUN, NAME), None);
    assert_eq!(keys.text(RUN, "Other").as_deref(), Some("other.exe"));
}

#[test]
fn the_interface_gets_the_state_after_the_change() {
    let runtime = Events::default().runtime(|_| ());
    let context = runtime.context();
    let state = context.call::<GetIntegration>(Empty {}).unwrap();
    assert!(!state.default_file_manager && !state.start_with_windows);
    let all = Integration {
        default_file_manager: true,
        start_with_windows: true,
    };
    let state = context.call::<SetIntegration>(all).unwrap();
    assert!(state.default_file_manager && state.start_with_windows);
    let state = context.call::<SetIntegration>(OFF).unwrap();
    assert!(!state.default_file_manager && !state.start_with_windows);
}
