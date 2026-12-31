#![allow(clippy::unwrap_used)]

use gf_install::{Bundle, LAUNCHER, PROGRAM};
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
        let files: [(&str, &[u8]); 6] = [
            (PROGRAM, &program),
            ("ui/index.html", b"<!doctype html>"),
            ("ui/assets/index-a.js", &b"let a = 1;".repeat(1000)),
            ("ui/assets-b.js", b"b"),
            ("empty.txt", b""),
            (LAUNCHER, b"MZ launcher"),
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

/// Enough of a program for the tool, with the key as the compiler would leave it.
fn program(key: &str) -> Vec<u8> {
    let mut program = vec![0; 1000];
    program[..2].copy_from_slice(b"MZ");
    program[0x3c] = 0x80;
    program[0x80..0x84].copy_from_slice(b"PE\0\0");
    program[0x98..0x9a].copy_from_slice(&[0x0b, 2]);
    program[0x98 + 108] = 16;
    program.extend(key.as_bytes());
    program
}

#[test]
fn an_installer_is_bundled_only_when_it_can_work() {
    let folder = Folder::new("bundle");
    let [private, public] = keys();
    let path = |name: &str| folder.0.join(name);
    let prepare = |name: &str, order: &[usize]| {
        let out = path(name);
        succeeds(pack(
            &folder.application(&format!("{name}-app"), order),
            &out,
        ));
        let manifest = out.join("GoodFiles-1.2.0-x64.json");
        let release = out.join("release.json");
        let args: [&dyn AsRef<_>; 5] = [&"sign", &"--manifest", &manifest, &"--out", &release];
        succeeds(run(Some(&private), &args));
        (release, out.join("GoodFiles-1.2.0-x64.pkg"))
    };
    let (setup, out) = (path("setup.exe"), path("GoodFiles-Setup.exe"));
    let bundle = |(release, package): &(PathBuf, PathBuf), key: &str| {
        let args: [&dyn AsRef<_>; 11] = [
            &"bundle",
            &"--setup",
            &setup,
            &"--release",
            release,
            &"--package",
            package,
            &"--key",
            &key,
            &"--out",
            &out,
        ];
        run(None, &args)
    };

    let complete = prepare("complete", &[0, 1, 5]);
    fs::write(&setup, program(&public)).unwrap();
    succeeds(bundle(&complete, &public));
    let mut opened = Bundle::open(&out).unwrap().unwrap();
    assert!(opened.release().unwrap() == fs::read(&complete.0).unwrap());
    assert!(opened.program().unwrap() == program(&public));

    fails(bundle(&complete, &keys()[1]));
    let without_launcher = prepare("without-launcher", &[0, 1]);
    assert!(fails(bundle(&without_launcher, &public)).contains(LAUNCHER));
    // The installer would refuse its own package.
    fs::write(&setup, program(&keys()[1])).unwrap();
    assert!(fails(bundle(&complete, &public)).contains("GOODFILES_PUBLIC_KEY"));

    // An installer that does not work is not left there, and an earlier one stays as it was.
    fs::write(&setup, program(&public)).unwrap();
    let earlier = fs::read(&out).unwrap();
    let mut damaged = fs::read(&complete.1).unwrap();
    let middle = damaged.len() / 2;
    damaged[middle] ^= 1;
    let package = path("damaged.pkg");
    fs::write(&package, damaged).unwrap();
    let left = fs::read_dir(&folder.0).unwrap().count();
    fails(bundle(&(complete.0.clone(), package), &public));
    assert!(fs::read(&out).unwrap() == earlier);
    assert_eq!(fs::read_dir(&folder.0).unwrap().count(), left);
    fails(bundle(&without_launcher, &public));
    assert_eq!(fs::read_dir(&folder.0).unwrap().count(), left);
}

/// With the package, the tool would read what it writes until the disk is full. This test leaves
/// that out for the same reason.
#[test]
fn an_installer_never_replaces_what_it_is_made_of() {
    let folder = Folder::new("inputs");
    let [private, public] = keys();
    let out = folder.0.join("out");
    succeeds(pack(&folder.application("app", &[0, 1, 5]), &out));
    let (manifest, release) = (out.join("GoodFiles-1.2.0-x64.json"), out.join("release"));
    let args: [&dyn AsRef<_>; 5] = [&"sign", &"--manifest", &manifest, &"--out", &release];
    succeeds(run(Some(&private), &args));
    let setup = out.join("setup.exe");
    fs::write(&setup, program(&public)).unwrap();
    for input in [&setup, &release] {
        let before = fs::read(input).unwrap();
        let same = out.join("..").join("out").join(input.file_name().unwrap());
        let package = out.join("GoodFiles-1.2.0-x64.pkg");
        let args: [&dyn AsRef<_>; 11] = [
            &"bundle",
            &"--setup",
            &setup,
            &"--release",
            &release,
            &"--package",
            &package,
            &"--key",
            &public,
            &"--out",
            &same,
        ];
        fails(run(None, &args));
        assert!(fs::read(input).unwrap() == before);
    }
}
