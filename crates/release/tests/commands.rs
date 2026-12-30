#![allow(clippy::unwrap_used)]

use gf_install::PROGRAM;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

/// Removed at the end.
struct Folder(PathBuf);

impl Folder {
    fn new(test: &str) -> Self {
        let folder = std::env::temp_dir().join(format!("gf-release-{test}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(&folder).unwrap();
        Self(folder)
    }

    /// An application whose files are created in this order.
    fn application(&self, name: &str, order: &[usize]) -> PathBuf {
        let program = [b"MZ".to_vec(), b"\xe8\x10\x20\x00\x00call".repeat(5000)].concat();
        let files: [(&str, &[u8]); 5] = [
            (PROGRAM, &program),
            ("ui/index.html", b"<!doctype html>"),
            ("ui/assets/index-a.js", &b"let a = 1;".repeat(1000)),
            ("ui/assets-b.js", b"b"),
            ("empty.txt", b""),
        ];
        let folder = self.0.join(name);
        for (path, content) in order.iter().map(|index| files[*index]) {
            let path = folder.join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, content).unwrap();
        }
        folder
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn run(key: Option<&str>, args: &[&dyn AsRef<std::ffi::OsStr>]) -> Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_goodfiles-release"));
    command.env_remove("GOODFILES_SIGNING_KEY");
    if let Some(key) = key {
        command.env("GOODFILES_SIGNING_KEY", key);
    }
    command.args(args.iter().map(|arg| arg.as_ref()));
    command.output().unwrap()
}

fn text(output: &Output) -> String {
    let text = [&output.stdout[..], &output.stderr].concat();
    String::from_utf8(text).unwrap()
}

fn succeeds(output: Output) -> String {
    assert!(output.status.success(), "{}", text(&output));
    text(&output)
}

fn fails(output: Output) -> String {
    assert!(!output.status.success(), "{}", text(&output));
    text(&output)
}

fn keys() -> [String; 2] {
    let text = succeeds(run(None, &[&"keygen"]));
    ["private key:", "public key:"].map(|name| {
        let line = text.lines().find_map(|line| line.strip_prefix(name));
        line.unwrap().trim().to_owned()
    })
}

fn pack(application: &Path, out: &Path) -> Output {
    let args: [&dyn AsRef<_>; 7] = [
        &"pack",
        &"--version",
        &"1.2.0",
        &"--folder",
        &application,
        &"--out",
        &out,
    ];
    run(None, &args)
}

#[test]
fn a_version_is_packed_signed_and_verified() {
    let folder = Folder::new("signed");
    let out = folder.0.join("out");
    succeeds(pack(&folder.application("app", &[0, 1, 2, 3, 4]), &out));
    let package = out.join("GoodFiles-1.2.0-x64.pkg");
    let manifest = out.join("GoodFiles-1.2.0-x64.json");
    let release = out.join("release.json");
    let [private, public] = keys();
    let sign = |key| {
        let args: [&dyn AsRef<_>; 5] = [&"sign", &"--manifest", &manifest, &"--out", &release];
        run(key, &args)
    };
    let verify = |key: &str| {
        let args: [&dyn AsRef<_>; 7] = [
            &"verify",
            &"--release",
            &release,
            &"--package",
            &package,
            &"--key",
            &key,
        ];
        run(None, &args)
    };

    fails(sign(None));
    assert!(!release.exists());
    // Secrets of a build server often end with a line break.
    let printed = succeeds(sign(Some(&format!("{private}\n"))));
    assert!(printed.contains(&public));
    assert!(!printed.contains(&private));
    assert!(succeeds(verify(&public)).starts_with("1.2.0: 5 files"));
    fails(verify(&keys()[1]));

    let mut content = fs::read(&package).unwrap();
    let middle = content.len() / 2;
    content[middle] ^= 1;
    fs::write(&package, &content).unwrap();
    fails(verify(&public));
    content[middle] ^= 1;
    content.push(0);
    fs::write(&package, &content).unwrap();
    fails(verify(&public));
}

#[test]
fn the_same_files_give_the_same_package() {
    let folder = Folder::new("same");
    let mut results = Vec::new();
    for (name, order) in [("a", [0, 1, 2, 3, 4]), ("b", [4, 3, 1, 2, 0])] {
        let out = folder.0.join(format!("out-{name}"));
        succeeds(pack(&folder.application(name, &order), &out));
        results.push(
            ["pkg", "json"]
                .map(|kind| fs::read(out.join(format!("GoodFiles-1.2.0-x64.{kind}"))).unwrap()),
        );
    }
    assert!(results[0] == results[1]);
}

#[test]
fn a_private_key_is_never_printed() {
    let folder = Folder::new("secret");
    let [private, _] = keys();
    let broken = format!("{private}0");
    let missing = folder.0.join("missing");
    let sign: [&dyn AsRef<_>; 5] = [&"sign", &"--manifest", &missing, &"--out", &missing];
    let key = format!("--key={private}");
    for output in [
        run(Some(&private), &sign),
        run(Some(&broken), &sign),
        run(None, &[&"sign", &"--key", &private]),
        run(None, &[&"sign", &key]),
        run(None, &[&"sign", &private]),
        run(
            None,
            &[
                &"pack",
                &"--version",
                &private,
                &"--folder",
                &private,
                &"--out",
                &private,
            ],
        ),
        run(
            None,
            &[
                &"pack",
                &"--version",
                &"1.2.0",
                &"--folder",
                &private,
                &"--out",
                &missing,
            ],
        ),
        run(
            None,
            &[
                &"verify",
                &"--release",
                &private,
                &"--package",
                &missing,
                &"--key",
                &private,
            ],
        ),
        run(
            Some(&private),
            &[&"sign", &"--manifest", &private, &"--out", &missing],
        ),
        run(
            Some(&private),
            &[
                &"sign",
                &"--manifest",
                &missing.join(&private[1..]),
                &"--out",
                &missing,
            ],
        ),
    ] {
        assert!(!fails(output).contains(&private[1..]));
    }

    // Also when everything works.
    let out = folder.0.join("out");
    succeeds(pack(&folder.application("app", &[0]), &out));
    let manifest = out.join("GoodFiles-1.2.0-x64.json");
    let release = out.join(&private);
    let args: [&dyn AsRef<_>; 5] = [&"sign", &"--manifest", &manifest, &"--out", &release];
    assert!(!succeeds(run(Some(&private), &args)).contains(&private));
    assert!(release.exists());
}

#[test]
fn a_folder_without_the_program_is_not_packed() {
    let folder = Folder::new("program");
    let out = folder.0.join("out");
    fails(pack(&folder.application("app", &[1, 2]), &out));
    assert!(!out.exists());
}

#[test]
fn a_package_never_contains_an_earlier_one() {
    let folder = Folder::new("inside");
    let application = folder.application("app", &[0, 1]);
    for out in [
        application.clone(),
        application.join("ui"),
        application.join("new/out"),
        folder.0.join("app/../app/out"),
    ] {
        assert!(fails(pack(&application, &out)).contains("--out"));
    }
    assert!(!application.join("new").exists());
    succeeds(pack(&application, &folder.0.join("app-out")));
}
