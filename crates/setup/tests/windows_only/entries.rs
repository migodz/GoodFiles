//! What the application has written into Windows, as its module `shell` writes it, and the
//! uninstaller takes back when the application cannot.

use super::{Folder, stand_ins::Behaviour};
use gf_install::Installation;
use gf_setup::system::*;
use std::process::Command;

const CLASSES: &str = r"Software\Classes";
const NOTES: &str = r"Software\GoodFiles\DefaultFileManager";
const EXPLORER: &str = r"CLSID\{52205fd8-5dfb-447d-801a-d0b52f2e83e1}\shell\opennewwindow\command";
const ACTIVATOR: &str = r"CLSID\{7ed1c0f5-2b0d-4b43-9a5e-6d3f1c6b8e42}";
const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const APPROVED: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run";
const JUMP_LISTS: &str = r"Software\Microsoft\Windows\CurrentVersion\Search\JumplistData";

fn reg(args: &[&str]) -> String {
    let done = Command::new("reg").args(args).output().unwrap();
    assert!(done.status.success(), "{args:?}");
    String::from_utf8_lossy(&done.stdout).into_owned()
}

struct Keys(String);

impl Keys {
    fn new(folder: &Folder) -> Self {
        Self(format!(r"HKCU\{}\user", folder.key))
    }

    fn write(&self, key: &str, name: &str, kind: &str, data: &str) {
        let key = format!(r"{}\{key}", self.0);
        let mut args = vec!["add", &key, "/f", "/t", kind];
        match name {
            "" => args.push("/ve"),
            name => args.extend(["/v", name]),
        }
        if !data.is_empty() {
            args.extend(["/d", data]);
        }
        reg(&args);
    }

    fn all(&self) -> String {
        reg(&["query", &self.0, "/s"])
    }

    /// As the application does it: `before` is type and data of the earlier value, `made` the
    /// number of new keys.
    fn change(
        &self,
        number: usize,
        (key, name, data): (&str, &str, &str),
        (command_key, command): (&str, &str),
        before: Option<(&str, &str)>,
        made: usize,
    ) {
        let note = format!(r"{NOTES}\{number:03}");
        if let Some((kind, data)) = before {
            self.write(&note, "Before", kind, data);
        }
        for (name, data) in [
            ("Key", format!(r"{CLASSES}\{key}")),
            ("Value", name.to_owned()),
            ("Written", data.to_owned()),
            ("CommandKey", format!(r"{CLASSES}\{command_key}")),
            ("Command", command.to_owned()),
            ("Made", made.to_string()),
        ] {
            self.write(&note, name, "REG_SZ", &data);
        }
        self.write(&format!(r"{CLASSES}\{key}"), name, "REG_SZ", data);
    }

    fn everything(&self, installation: &Installation, notes: bool) {
        let program = format!("\"{}\"", installation.launcher().display());
        let background = format!("{program} --background");
        self.write(RUN, NAME, "REG_SZ", &background);
        self.write(APPROVED, NAME, "REG_BINARY", "020000000000000000000000");
        let identity = format!(r"{CLASSES}\AppUserModelId\{APP_ID}");
        self.write(&identity, "DisplayName", "REG_SZ", NAME);
        let server = format!(r"{CLASSES}\{ACTIVATOR}\LocalServer32");
        self.write(&server, "", "REG_SZ", &background);

        let folder = format!("{program} \"%1\"");
        let window = format!("{program} --new-window");
        let directory = (r"Directory\shell\open\command", folder.as_str());
        let drive = (r"Drive\shell\open\command", folder.as_str());
        let explorer = (EXPLORER, window.as_str());
        let shell = Some(("REG_EXPAND_SZ", "%x%"));
        let changes = [
            (directory, "", folder.as_str(), None, 2),
            (directory, "DelegateExecute", "", None, 0),
            (directory, r"\shell", "open", shell, 0),
            (drive, "", &folder, None, 4),
            (drive, "DelegateExecute", "", None, 0),
            (drive, r"\shell", "open", None, 0),
            (explorer, "", &window, None, 4),
            (explorer, "DelegateExecute", "", None, 0),
        ];
        for (number, (of, name, data, before, made)) in changes.into_iter().enumerate() {
            // The default verb is two keys above its command.
            let (key, name) = match name.strip_prefix('\\') {
                Some(_) => (of.0.trim_end_matches(r"\open\command"), ""),
                None => (of.0, name),
            };
            if notes {
                self.change(number, (key, name, data), of, before, made);
            } else {
                self.write(&format!(r"{CLASSES}\{key}"), name, "REG_SZ", data);
            }
        }
    }
}

/// Without a program that could do it.
fn uninstall(folder: &Folder, installation: &Installation) {
    std::fs::remove_file(installation.program("1.1.0")).unwrap();
    std::fs::remove_file(installation.program("1.0.0")).unwrap();
    let removal = folder.uninstall(installation).unwrap();
    assert!(matches!(removal.integration, Integration::Missing));
    assert!(removal.is_complete, "{removal:?}");
}

/// Something of others in every key that is shared.
fn others(keys: &Keys) {
    keys.write(RUN, "Other", "REG_SZ", "other.exe");
    keys.write(APPROVED, "Other", "REG_BINARY", "03");
    keys.write(JUMP_LISTS, "Other", "REG_QWORD", "1");
    keys.write(
        &format!(r"{CLASSES}\Directory\shell\cmd"),
        "",
        "REG_SZ",
        "x",
    );
    keys.write(&format!(r"{CLASSES}\CLSID"), "Other", "REG_SZ", "x");
    keys.write(
        &format!(r"{CLASSES}\AppUserModelId"),
        "Other",
        "REG_SZ",
        "x",
    );
}

pub fn restored(folder: &Folder) {
    let keys = Keys::new(folder);
    others(&keys);
    let shell = format!(r"{CLASSES}\Directory\shell");
    keys.write(&shell, "", "REG_EXPAND_SZ", "%x%");
    let before = keys.all();
    let installation = folder.install("one", Behaviour::Closes);
    keys.everything(&installation, true);
    // Windows writes this one.
    keys.write(JUMP_LISTS, APP_ID, "REG_QWORD", "1");
    assert_ne!(keys.all(), before);
    uninstall(folder, &installation);
    assert_eq!(keys.all(), before);
}

pub fn without_notes(folder: &Folder) {
    let keys = Keys::new(folder);
    others(&keys);
    let before = keys.all();
    let installation = folder.install("one", Behaviour::Closes);
    keys.everything(&installation, false);
    uninstall(folder, &installation);
    assert_eq!(keys.all(), before);
}

pub fn of_others(folder: &Folder) {
    let keys = Keys::new(folder);
    let installation = folder.install("one", Behaviour::Closes);
    let other = folder.install("one-two", Behaviour::Closes);

    // Another copy has taken over, with notes and without.
    for notes in [true, false] {
        keys.everything(&other, notes);
        let before = keys.all();
        let installation = match notes {
            true => &installation,
            false => &folder.install("three", Behaviour::Closes),
        };
        uninstall(folder, installation);
        assert_eq!(keys.all(), before);
    }

    // Another program opens folders since then. It needs its command and the verb.
    keys.everything(&other, true);
    let command = format!(r"{CLASSES}\Directory\shell\open\command");
    keys.write(&command, "", "REG_SZ", "\"C:\\other.exe\" \"%1\"");
    uninstall(folder, &other);
    let left = keys.all();
    assert!(left.contains("other.exe"), "{left}");
    assert!(left.contains("open"), "{left}");
    for gone in [
        "goodfiles.exe",
        "Drive",
        "opennewwindow",
        "GoodFiles.GoodFiles",
    ] {
        assert!(!left.contains(gone), "{gone}: {left}");
    }
}
