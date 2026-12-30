use super::archives::{packed, zip};
use super::steps::{Case, cancel, crash, try_again};
use super::*;
use gf_contracts::ops::CompressionLevel;

const CASES: [Case; 2] = [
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
            let bin = place.tree("bin");
            let kept = bin.iter().any(|name| name.ends_with("one.txt"));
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
            let kept = place.tree("bin").iter().any(|name| name.ends_with("a.zip"));
            let there = place.has("a.zip");
            assert!(kept || there, "{step}");
            if kept && there {
                let control = Control::new(Arc::default());
                crate::archive::list(&place.at("a.zip"), None, &control).unwrap();
            }
        },
        done: |place| {
            let archive = fs::read(place.at("a.zip")).unwrap();
            assert_eq!(&archive[..2], b"PK");
        },
    },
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
