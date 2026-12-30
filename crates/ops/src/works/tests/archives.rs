use super::*;
use gf_contracts::Secret;
use gf_contracts::ops::CompressionLevel;
use std::ffi::OsStr;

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
