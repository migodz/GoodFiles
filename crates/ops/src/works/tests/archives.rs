use super::*;
use gf_contracts::Secret;
use gf_contracts::ops::CompressionLevel;
use std::ffi::OsStr;
use std::io::Write as _;

pub fn zip(place: &Place, name: &str, password: Option<&str>) -> PathBuf {
    let items = vec![place.at("in/文件夹"), place.at("in/one.txt")];
    let password = password.map(|password| Secret(password.into()));
    let archive = place.at(name);
    let level = CompressionLevel::Normal;
    let mut work = Compress::new(items, archive.clone(), level, password).unwrap();
    let (errors, notes) = place.run(&mut work);
    assert_eq!(errors, []);
    let name = name.rsplit('/').next().unwrap();
    assert_eq!(*lock(&notes.seen), [format!("created {name}")]);
    archive
}

pub fn packed(place: &Place) {
    place.put("in/文件夹/deep/x.txt", "x");
    place.put("in/文件夹/y.txt", "y");
    place.put("in/one.txt", "one");
}

/// Paths of all entries, sorted.
pub fn listed(archive: &Path) -> Vec<String> {
    let control = Control::new(Arc::default());
    let found = crate::archive::list(archive, None, &control).unwrap();
    let paths = found.entries.into_iter().map(|entry| entry.path);
    let mut paths: Vec<String> = paths.collect();
    paths.sort();
    paths
}

pub fn tar(place: &Place, name: &str, files: &[(&str, &str)]) -> PathBuf {
    let path = place.at(name);
    let mut archive = ::tar::Builder::new(fs::File::create(&path).unwrap());
    for (name, text) in files {
        let mut header = ::tar::Header::new_gnu();
        header.set_size(text.len() as u64);
        header.set_mode(0o644);
        archive
            .append_data(&mut header, name, text.as_bytes())
            .unwrap();
    }
    archive.finish().unwrap();
    path
}

#[test]
fn an_archive_is_packed_and_unpacked_again() {
    let place = Place::new();
    packed(&place);
    let whole = [
        "one.txt",
        "文件夹",
        "文件夹/deep",
        "文件夹/deep/x.txt",
        "文件夹/y.txt",
    ];
    for name in ["a.zip", "b.7z", "c.tar.gz", "d.tar"] {
        // Inside the folder that is being packed.
        let archive = zip(&place, &format!("in/文件夹/{name}"), None);
        let to = place.at(&format!("to-{name}"));
        fs::create_dir(&to).unwrap();
        let mut work = Extract::new(vec![archive.clone()], &to, vec![], false, None);
        let (errors, _) = place.run(&mut work);
        assert_eq!(errors, []);
        assert_eq!(place.tree(&format!("to-{name}")), whole);
        assert!(!place.effects().is_empty());

        // Into a folder of its own, and only a part.
        let part = vec!["文件夹/deep".to_owned()];
        let mut work = Extract::new(vec![archive.clone()], &to, part, true, None);
        assert_eq!(place.run(&mut work).0, []);
        let own = name.split('.').next().unwrap();
        assert_eq!(
            place.text(&format!("to-{name}/{own}/文件夹/deep/x.txt")),
            "x"
        );
        assert!(!place.has(&format!("to-{name}/{own}/one.txt")));
        fs::remove_file(archive).unwrap();
    }
    place.no_temporary_files();
    let new = |name, password: Option<&str>| {
        let password = password.map(|p| Secret(p.into()));
        Compress::new(vec![], place.at(name), CompressionLevel::Fast, password)
    };
    for (name, password) in [("x.rar", None), ("x", None), ("x.tar", Some("p"))] {
        let error = new(name, password).err().unwrap();
        assert_eq!(error.code, ErrorCode::Unsupported);
    }
}

#[test]
fn a_missing_or_wrong_password_leaves_nothing_behind() {
    let place = Place::new();
    packed(&place);
    fs::create_dir(place.at("to")).unwrap();
    for name in ["a.zip", "b.7z"] {
        let archive = zip(&place, name, Some("秘密"));
        for (password, right) in [(None, false), (Some("falsch"), false), (Some("秘密"), true)] {
            let secret = password.map(|p: &str| Secret(p.into()));
            let archives = vec![archive.clone()];
            let mut work = Extract::new(archives, &place.at("to"), vec![], true, secret);
            let (errors, _) = place.run(&mut work);
            if right {
                assert_eq!(errors, []);
                continue;
            }
            assert_eq!(codes(&errors), [ErrorCode::PasswordRequired]);
            assert_eq!(errors[0].path, Some(shown(&archive)));
            assert!(!format!("{errors:?}").contains("falsch"));
            let own = name.split('.').next().unwrap();
            assert!(!place.has(&format!("to/{own}")));
        }
    }
    assert_eq!(place.text("to/b/文件夹/y.txt"), "y");
    place.no_temporary_files();
}

/// Two files, of which only the second one is encrypted.
fn partly_encrypted(place: &Place, name: &str) -> PathBuf {
    let path = place.at(name);
    let mut archive = ::zip::ZipWriter::new(fs::File::create(&path).unwrap());
    let open = ::zip::write::SimpleFileOptions::default();
    let encrypted = open.with_aes_encryption(::zip::AesMode::Aes256, "geheim");
    for (name, options) in [("one.txt", open), ("two.txt", encrypted)] {
        archive.start_file(name, options).unwrap();
        archive.write_all(name.as_bytes()).unwrap();
    }
    archive.finish().unwrap();
    path
}

/// One error for the archive, no question about names, and the other archives are unpacked.
#[test]
fn an_archive_with_a_wrong_password_is_left_out_as_a_whole() {
    let place = Place::new();
    packed(&place);
    let locked = partly_encrypted(&place, "locked.zip");
    let open = zip(&place, "open.7z", None);
    place.put("to/two.txt", "mine");
    for password in [None, Some("falsch")] {
        fs::write(place.at("to/one.txt"), "mine").unwrap();
        let secret = password.map(|p: &str| Secret(p.into()));
        let archives = vec![locked.clone()];
        let mut work = Extract::new(archives, &place.at("to"), vec![], false, secret.clone());
        quietly(&place, &mut work, &[ErrorCode::PasswordRequired]);
        assert_eq!(place.tree("to"), ["one.txt", "two.txt"]);
        assert_eq!(place.text("to/one.txt"), "mine");

        fs::remove_file(place.at("to/one.txt")).unwrap();
        let archives = vec![locked.clone(), open.clone()];
        let mut work = Extract::new(archives, &place.at("to"), vec![], false, secret);
        let (errors, _) = place.run(&mut work);
        assert_eq!(codes(&errors), [ErrorCode::PasswordRequired]);
        assert_eq!(errors[0].path, Some(shown(&locked)));
        assert!(!format!("{errors:?}").contains("falsch"));
        assert_eq!(place.text("to/one.txt"), "one");
        assert_eq!(place.text("to/two.txt"), "mine");
        assert_eq!(place.text("to/文件夹/y.txt"), "y");
        place.no_temporary_files();
        fs::remove_dir_all(place.at("to/文件夹")).unwrap();
    }
}

/// No password helps there, so nobody is asked for one. `b.txt` and `d.txt` are encrypted.
#[test]
fn an_encrypted_rar_is_not_supported_with_and_without_a_password() {
    let place = Place::new();
    let data = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/archive/testdata");
    let archive = place.at("a.rar");
    fs::copy(data.join("rar5_encrypted.rar"), &archive).unwrap();
    for password in [None, Some(Secret("geheim".into()))] {
        for own_folder in [true, false] {
            fs::create_dir(place.at("to")).unwrap();
            let extract = |entries: &[&str], expected: &[ErrorCode]| {
                let entries = entries.iter().map(|entry| (*entry).to_owned()).collect();
                let archives = vec![archive.clone()];
                let to = place.at("to");
                let password = password.clone();
                let mut work = Extract::new(archives, &to, entries, own_folder, password);
                quietly(&place, &mut work, expected);
                place.tree("to")
            };
            let unsupported = ErrorCode::Unsupported;
            assert!(extract(&["b.txt"], &[unsupported]).is_empty());
            let found = extract(&[], &[unsupported; 2]);
            let files = found.iter().filter(|path| path.ends_with(".txt"));
            assert_eq!(files.count(), 2, "{found:?}");
            fs::remove_dir_all(place.at("to")).unwrap();
        }
    }
}

#[test]
fn names_of_archives_become_names_of_folders() {
    for (name, folder) in [
        ("a.zip", "a"),
        ("a.b.zip", "a.b"),
        ("a.TAR.gz", "a"),
        ("a.part01.rar", "a"),
        ("a.party.rar", "a.party"),
        ("a .zip", "a"),
        (".zip", "archive"),
        ("nul.zip", "archive"),
        ("a", "a"),
    ] {
        assert_eq!(
            crate::works::archives::own_folder(OsStr::new(name)),
            folder,
            "{name}"
        );
    }
}

fn compress(place: &Place, items: &[&str], archive: &str) -> Compress {
    let items = items.iter().map(|item| place.at(item)).collect();
    Compress::new(items, place.at(archive), CompressionLevel::Fast, None).unwrap()
}

/// Carries out work that must neither ask nor report anything but these errors.
fn quietly(place: &Place, work: &mut dyn Work, expected: &[ErrorCode]) -> Vec<String> {
    let conflicts = Conflicts::new(None);
    let (result, notes) = place.run_loosely(&place.disk(), work, &conflicts);
    let errors = result.unwrap();
    assert_eq!(codes(&errors), expected, "{errors:?}");
    place.no_temporary_files();
    lock(&notes.seen).clone()
}

#[test]
fn a_new_archive_gets_the_next_free_name() {
    let place = Place::new();
    packed(&place);
    for (name, others) in [
        ("a.zip", ["a (2).zip", "a (3).zip"]),
        ("b.tar.gz", ["b (2).tar.gz", "b (3).tar.gz"]),
    ] {
        place.put(name, "existing");
        for other in others {
            let mut work = compress(&place, &["in"], name);
            let seen = quietly(&place, &mut work, &[]);
            assert_eq!(seen, [format!("created {other}")]);
            assert!(listed(&place.at(other)).contains(&"in/one.txt".to_owned()));
        }
        assert_eq!(place.text(name), "existing");
    }
    assert!(place.tree("bin").is_empty());
}

#[test]
fn another_attempt_replaces_only_the_archive_that_the_first_one_wrote() {
    type Change = (&'static str, fn(&Place), &'static [&'static str]);
    let changes: [Change; 4] = [
        ("nothing", |_| {}, &["in/a.zip"]),
        (
            "edited",
            |place| {
                place.put("in/a.zip", "something else");
            },
            &["in/a.zip", "in/a (2).zip"],
        ),
        (
            "moved away, and another one is there",
            |place| {
                fs::rename(place.at("in/a.zip"), place.at("in/mine.zip")).unwrap();
                place.put("in/a.zip", "something else");
            },
            &["in/mine.zip", "in/a.zip", "in/a (2).zip"],
        ),
        (
            "deleted",
            |place| fs::remove_file(place.at("in/a.zip")).unwrap(),
            &["in/a.zip"],
        ),
    ];
    for (what, change, archives) in changes {
        let place = Place::new();
        packed(&place);
        // Inside a folder that it contains.
        let mut work = compress(&place, &["in", "late.txt"], "in/a.zip");
        quietly(&place, &mut work, &[ErrorCode::NotFound]);
        assert!(!listed(&place.at("in/a.zip")).contains(&"late.txt".to_owned()));
        change(&place);
        let before = fs::read(place.at(archives[0])).ok();
        place.put("late.txt", "late");
        quietly(&place, &mut work, &[]);
        let (new, others) = archives.split_last().unwrap();
        let found = listed(&place.at(new));
        assert!(found.contains(&"late.txt".to_owned()), "{what}");
        // The new archive is never in itself, nor the incomplete one that it replaces.
        assert!(!found.contains(&format!("in/{}", &new[3..])), "{what}");
        let zips = place
            .tree("in")
            .into_iter()
            .filter(|name| name.ends_with(".zip"));
        assert_eq!(zips.count(), archives.len(), "{what}");
        for other in others {
            // Items of the user, which belong into the archive.
            assert!(found.contains(&other.to_string()), "{what}: {found:?}");
        }
        if !others.is_empty() {
            assert_eq!(fs::read(place.at(archives[0])).ok(), before, "{what}");
        }
        let replaced = usize::from(what == "nothing");
        assert_eq!(place.tree("bin").len(), replaced, "{what}");
    }
}

#[test]
fn an_archive_does_not_contain_itself_through_a_link() {
    if !can_link() {
        return;
    }
    let place = Place::new();
    packed(&place);
    fs::create_dir(place.at("real")).unwrap();
    fs::rename(place.at("in"), place.at("real/in")).unwrap();
    link_folder(&place.at("real"), &place.at("link"));
    let mut work = compress(&place, &["link/in", "late.txt"], "real/in/a.zip");
    quietly(&place, &mut work, &[ErrorCode::NotFound]);
    place.put("late.txt", "late");
    quietly(&place, &mut work, &[]);
    let found = listed(&place.at("real/in/a.zip"));
    let foreign = |path: &&String| path.contains("~gf-") || path.contains(".zip");
    assert_eq!(found.iter().find(foreign), None);
    assert_eq!(found.len(), 7);
}

#[test]
fn an_archive_that_changes_while_it_is_packed_again_is_kept() {
    let mut recycled = 0;
    for step in 1.. {
        let place = Place::new();
        packed(&place);
        let mut work = compress(&place, &["in", "late.txt"], "a.zip");
        quietly(&place, &mut work, &[ErrorCode::NotFound]);
        place.put("late.txt", "late");
        let disk = place.disk();
        let happened = Arc::new(AtomicU32::new(0));
        let (archive, seen) = (place.at("a.zip"), happened.clone());
        disk.at_step(step, move || {
            fs::write(archive, "edited by the user").unwrap();
            seen.store(1, Ordering::Relaxed);
        });
        let conflicts = Conflicts::new(None);
        let (result, _) = place.run_loosely(&disk, &mut work, &conflicts);
        assert_eq!(result.unwrap(), [], "{step}");
        if happened.load(Ordering::Relaxed) == 0 {
            break;
        }
        for name in place.tree("bin") {
            let kept = fs::read(place.at(&format!("bin/{name}"))).unwrap();
            recycled += usize::from(kept == b"edited by the user");
        }
    }
    // Nobody can look between the last look and the change itself.
    assert!(recycled <= 1, "{recycled}");
}

#[test]
fn a_folder_for_the_contents_gets_the_next_free_name_and_is_never_empty() {
    let place = Place::new();
    packed(&place);
    let archive = zip(&place, "a.zip", None);
    place.put("to/a/one.txt", "existing");
    let to = place.at("to");
    for rest in [None, Some(Resolution::Replace), Some(Resolution::Skip)] {
        let mut work = Extract::new(vec![archive.clone()], &to, vec![], true, None);
        let conflicts = Conflicts::new(rest);
        let (result, _) = place.run_loosely(&place.disk(), &mut work, &conflicts);
        assert_eq!(result.unwrap(), []);
    }
    assert_eq!(place.text("to/a/one.txt"), "existing");
    for number in 2..5 {
        assert_eq!(place.text(&format!("to/a ({number})/one.txt")), "one");
    }
    // Nothing in it can be unpacked.
    let archive = tar(&place, "b.tar", &[("folder/a:b?", ""), ("con/..x", "")]);
    let entries = vec!["missing".to_owned()];
    for (entries, own) in [(entries.clone(), true), (entries, false)] {
        let mut work = Extract::new(vec![archive.clone()], &to, entries, own, None);
        quietly(&place, &mut work, &[ErrorCode::NotFound]);
    }
    assert!(!place.has("to/b"));
}

#[test]
fn what_an_archive_lacks_is_told_once_in_every_attempt() {
    let place = Place::new();
    let archive = tar(
        &place,
        "a.tar",
        &[("x", "x"), ("x/y", "a file as a folder")],
    );
    fs::create_dir(place.at("to")).unwrap();
    let chosen = || vec!["x".to_owned(), "missing".to_owned()];
    let lacking = [ErrorCode::AlreadyExists, ErrorCode::NotFound];
    let mut told = 0;
    for step in 1.. {
        let _ = fs::remove_dir_all(place.at("to/a"));
        let fault = Fault::Error(ErrorKind::PermissionDenied);
        let disk = Faulty::new(place.disk(), step, fault);
        let to = place.at("to");
        let mut work = Extract::new(vec![archive.clone()], &to, chosen(), true, None);
        let run = |disk: &dyn Disk, work: &mut Extract| {
            let conflicts = Conflicts::new(None);
            place.run_loosely(disk, work, &conflicts).0.unwrap()
        };
        let first = run(&disk, &mut work);
        if !disk.reached() {
            assert_eq!(codes(&first), lacking);
            break;
        }
        if place.has("to/a") {
            continue;
        }
        told += usize::from(first.len() == 3);
        let second = run(&place.disk(), &mut work);
        assert_eq!(codes(&second), lacking, "{step}");
        assert_eq!(place.text("to/a/x"), "x");
    }
    assert!(told > 0, "the folder as a whole was never what failed");
}

#[test]
fn another_attempt_needs_the_same_archive() {
    let place = Place::new();
    let archive = tar(&place, "a.tar", &[("x.txt", "1"), ("x.txt", "2")]);
    fs::create_dir_all(place.at("to")).unwrap();
    for step in 1.. {
        let _ = fs::remove_dir_all(place.at("to"));
        fs::create_dir(place.at("to")).unwrap();
        tar(&place, "a.tar", &[("x.txt", "1"), ("x.txt", "2")]);
        let fault = Fault::Error(ErrorKind::PermissionDenied);
        let disk = Faulty::new(place.disk(), step, fault);
        let mut work = Extract::new(vec![archive.clone()], &place.at("to"), vec![], false, None);
        let _ = place.run_loosely(&disk, &mut work, &Conflicts::new(None));
        assert!(disk.reached(), "no attempt ended with one of the files");
        if place.tree("to") == ["x (2).txt"] {
            tar(
                &place,
                "a.tar",
                &[("y.txt", "other"), ("x.txt", "than before")],
            );
            quietly(&place, &mut work, &[ErrorCode::Changed]);
            assert_eq!(place.tree("to"), ["x (2).txt"]);
            return;
        }
    }
}

/// Undoes what was done last.
fn undo(place: &Place) {
    let next = place.journal().undoable().unwrap().unwrap();
    let (step, mut work) = crate::testing::reversal(next, false);
    let running = place.journal().begin(&summary(), step).unwrap();
    let errors = work.run(&Tools {
        disk: &place.disk(),
        control: &Control::new(Arc::default()),
        recorder: &running,
        watch: &Notes::default(),
        conflicts: &Conflicts::new(None),
    });
    assert_eq!(errors, Ok(vec![]));
    running.finish(End::Done, 0).unwrap();
}

#[test]
fn unpacking_into_a_folder_that_exists_can_be_undone() {
    let place = Place::new();
    packed(&place);
    let archive = zip(&place, "a.zip", None);
    place.put("to/文件夹/deep/mine.txt", "mine");
    let before = place.tree("to");
    let mut work = Extract::new(vec![archive], &place.at("to"), vec![], false, None);
    let conflicts = Conflicts::new(Some(Resolution::Merge));
    let (result, notes) = place.run_on(&place.disk(), &mut work, &conflicts);
    assert_eq!(result.unwrap(), []);
    assert_eq!(place.text("to/文件夹/deep/x.txt"), "x");
    assert_eq!(place.text("to/文件夹/deep/mine.txt"), "mine");
    let seen = lock(&notes.seen);
    assert!(
        !seen.iter().any(|note| note.starts_with("removed")),
        "{seen:?}"
    );
    undo(&place);
    assert_eq!(place.tree("to"), before);
}

/// Halts are ended by the test: when the drive is full there, the work waits.
#[test]
fn a_full_drive_makes_archives_wait_and_go_on_or_end() {
    use std::sync::atomic::AtomicUsize;
    for (end, done) in [
        (Control::resume as fn(&Control), true),
        (Control::cancel, false),
    ] {
        for pack in [true, false] {
            let place = Place::new();
            packed(&place);
            zip(&place, "a.zip", None);
            fs::create_dir(place.at("to")).unwrap();
            let steps = Arc::new(AtomicUsize::new(0));
            for step in 1.. {
                let mut work: Box<dyn Work> = if pack {
                    Box::new(compress(&place, &["in"], "to/b.zip"))
                } else {
                    let to = place.at("to");
                    let archives = vec![place.at("a.zip")];
                    Box::new(Extract::new(archives, &to, vec![], true, None))
                };
                let disk = Faulty::new(place.disk(), step, Fault::Error(ErrorKind::StorageFull));
                let control = Control::new(Arc::default());
                let running = place.journal().begin(&summary(), Step::Do).unwrap();
                let conflicts = Conflicts::new(None);
                let result = std::thread::scope(|scope| {
                    let working = scope.spawn(|| {
                        work.run(&Tools {
                            disk: &disk,
                            control: &control,
                            recorder: &running,
                            watch: &Notes::default(),
                            conflicts: &conflicts,
                        })
                    });
                    while !working.is_finished() {
                        if control.is_paused() {
                            steps.fetch_add(1, Ordering::Relaxed);
                            end(&control);
                        }
                        std::thread::sleep(Duration::from_millis(1));
                    }
                    working.join().unwrap()
                });
                running.finish(End::Done, 0).unwrap();
                place.no_temporary_files();
                if !disk.reached() {
                    break;
                }
                if let Err(error) = result {
                    assert_eq!((error.code, done), (ErrorCode::Cancelled, false));
                    assert!(place.tree("to").is_empty());
                }
                fs::remove_dir_all(place.at("to")).unwrap();
                fs::create_dir(place.at("to")).unwrap();
            }
            assert!(steps.load(Ordering::Relaxed) >= 2, "{pack} {done}");
        }
    }
}
