use super::archives::{listed, packed, tar, zip};
use super::steps::{Case, cancel, crash, try_again};
use super::*;
use gf_contracts::ops::CompressionLevel;

const CASES: [Case; 4] = [
    Case {
        prepare: |place| {
            packed(place);
            zip(place, "a.zip", None);
            place.put("to/one.txt", "existing");
        },
        work: |place| {
            let archives = vec![place.at("a.zip")];
            Box::new(Extract::new(archives, &place.at("to"), vec![], false, None))
        },
        always: |place, step| {
            // Complete or not there, and what was replaced is kept.
            for (path, text) in [("文件夹/deep/x.txt", "x"), ("文件夹/y.txt", "y")] {
                let path = format!("to/{path}");
                assert!(!place.has(&path) || place.text(&path) == text, "{step}");
            }
            let kept = place.is_kept("to/one.txt");
            let there = place.has("to/one.txt") && place.text("to/one.txt") == "existing";
            assert!(kept || there, "{step}");
            assert!(!there || !kept, "{step}");
        },
        done: |place| {
            assert_eq!(place.text("to/one.txt"), "one");
            assert_eq!(place.text("to/文件夹/deep/x.txt"), "x");
        },
    },
    Case {
        prepare: |place| {
            packed(place);
            place.put("a.zip", "existing");
        },
        work: |place| {
            let items = vec![place.at("in")];
            let level = CompressionLevel::Fast;
            Box::new(Compress::new(items, place.at("a.zip"), level, None).unwrap())
        },
        always: |place, step| {
            // Neither asks nor replaces.
            assert_eq!(place.text("a.zip"), "existing", "{step}");
            if place.has("a (2).zip") {
                assert_eq!(listed(&place.at("a (2).zip")), IN, "{step}");
            }
        },
        done: |place| assert_eq!(listed(&place.at("a (2).zip")), IN),
    },
    // Several entries with one path.
    Case {
        prepare: |place| {
            tar(
                place,
                "a.tar",
                &[("x.txt", "1"), ("x.txt", "2"), ("x.txt", "3")],
            );
            fs::create_dir(place.at("to")).unwrap();
        },
        work: |place| {
            let archives = vec![place.at("a.tar")];
            Box::new(Extract::new(archives, &place.at("to"), vec![], false, None))
        },
        always: |place, step| {
            for (name, text) in TRIPLE {
                let path = format!("to/{name}");
                assert!(
                    !place.has(&path) || place.text(&path) == text,
                    "{step}: {name}"
                );
            }
        },
        done: |place| {
            for (name, text) in TRIPLE {
                assert_eq!(place.text(&format!("to/{name}")), text);
            }
            assert_eq!(place.tree("to").len(), 3);
        },
    },
    Case {
        prepare: |place| {
            packed(place);
            zip(place, "a.zip", None);
            place.put("to/a/one.txt", "existing");
        },
        work: |place| {
            let archives = vec![place.at("a.zip")];
            Box::new(Extract::new(archives, &place.at("to"), vec![], true, None))
        },
        always: |place, step| {
            assert_eq!(place.text("to/a/one.txt"), "existing", "{step}");
            assert_eq!(place.tree("to/a").len(), 1, "{step}");
            for (path, text) in [("one.txt", "one"), ("文件夹/deep/x.txt", "x")] {
                let whole = !place.has("to/a (2)");
                assert!(whole || place.text(&format!("to/a (2)/{path}")) == text);
            }
        },
        done: |place| assert_eq!(place.text("to/a (2)/one.txt"), "one"),
    },
];

const TRIPLE: [(&str, &str); 3] = [("x.txt", "1"), ("x (2).txt", "2"), ("x (3).txt", "3")];

/// What [`packed`] puts into the folder `in`.
const IN: [&str; 6] = [
    "in",
    "in/one.txt",
    "in/文件夹",
    "in/文件夹/deep",
    "in/文件夹/deep/x.txt",
    "in/文件夹/y.txt",
];

#[test]
fn a_crash_at_any_step_leaves_everything_complete_and_recorded() {
    crash(&CASES);
}

#[test]
fn another_attempt_completes_the_work_after_an_error_at_any_step() {
    try_again(&CASES);
}

#[test]
fn cancelling_ends_every_operation_and_removes_unfinished_work() {
    let place = Place::new();
    packed(&place);
    zip(&place, "a.zip", None);
    fs::create_dir(place.at("to")).unwrap();
    let all = || vec![place.at("in")];
    let works: Vec<Box<dyn Work>> = vec![
        Box::new(Extract::new(
            vec![place.at("a.zip")],
            &place.at("to"),
            vec![],
            true,
            None,
        )),
        Box::new(Compress::new(all(), place.at("b.zip"), CompressionLevel::Fast, None).unwrap()),
    ];
    cancel(&place, works);
}
