//! Commands as the interface sends them, with their errors and events.

use super::*;
use gf_runtime::{EventData, Runtime};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::Duration;

const LIMIT: Duration = Duration::from_secs(10);
const WINDOW: WindowId = WindowId(1);

fn folder(name: &str) -> PathBuf {
    let folder = std::env::temp_dir().join(format!("gf-commands-{name}-{}", std::process::id()));
    fs::create_dir_all(&folder).unwrap();
    folder
}

fn runtime(browse: Browse, sink: Arc<dyn Sink>) -> Runtime {
    Builder::new().module(browse).build(sink)
}

/// `params` is JSON.
fn send(runtime: &Runtime, method: &str, params: &str) -> Receiver<EventData> {
    let (send, answer) = channel();
    let message = format!(r#"{{"id":1,"method":"{method}","params":{params}}}"#);
    runtime.receive(WINDOW, message, move |text| {
        let _ = send.send(text.parse().unwrap());
    });
    answer
}

fn ask(runtime: &Runtime, method: &str, params: &str) -> EventData {
    send(runtime, method, params).recv_timeout(LIMIT).unwrap()
}

fn item(path: &std::path::Path) -> String {
    format!(r#"{{"kind":"path","path":{:?}}}"#, path_text(path))
}

fn measure(number: u32, path: &std::path::Path) -> String {
    format!(r#"{{"measure":{number},"items":[{}]}}"#, item(path))
}

fn quiet() -> Runtime {
    runtime(Browse::default(), Arc::new(Frames::default()))
}

#[test]
fn locations_are_listed_with_their_state() {
    let answer = ask(&quiet(), "browse.locations", "{}");
    let items = answer["result"]["items"].as_array().unwrap();
    let root = match cfg!(windows) {
        true => std::env::var("SystemDrive").unwrap() + "\\",
        false => "/".into(),
    };
    let root = items.iter().find(|item| item["path"] == root).unwrap();
    assert_eq!(root["kind"], "fixed");
    assert!(root["online"] == true || root["checking"] == true, "{root}");
}

#[test]
fn paths_are_completed_and_opened() {
    let folder = folder("paths");
    fs::create_dir_all(folder.join("Mixed Case")).unwrap();
    let runtime = quiet();
    let typed = path_text(folder.join("mixed"));
    let start = std::time::Instant::now();
    // A busy computer can need longer than one key waits.
    let paths = loop {
        let params = format!(r#"{{"path":{typed:?}}}"#);
        let mut answer = ask(&runtime, "browse.suggestPaths", &params);
        let paths = answer["result"]["paths"].take();
        if paths[0].is_string() || start.elapsed() > LIMIT {
            break paths;
        }
    };
    assert_eq!(paths[0], path_text(folder.join("Mixed Case")));
    assert_eq!(paths.as_array().unwrap().len(), 1);
    #[cfg(windows)]
    {
        let opened = runtime.context().for_window(WINDOW).call::<OpenListing>(
            gf_contracts::browse::OpenListingParams {
                path: path_text(folder.join("MIXED case")),
                view: view(""),
                elevated: false,
            },
        );
        let shown = resolve::real(&folder).join("Mixed Case");
        assert_eq!(opened.unwrap().path, path_text(shown));
    }
    fs::remove_dir_all(folder).unwrap();
}

#[test]
fn a_summary_and_a_measurement_say_what_a_folder_contains() {
    let folder = folder("contents");
    fs::write(folder.join("a.png"), "12345").unwrap();
    fs::create_dir(folder.join("b")).unwrap();
    let runtime = quiet();
    let params = format!(r#"{{"path":{:?}}}"#, path_text(&folder));
    let summary = &ask(&runtime, "browse.folderSummary", &params)["result"];
    assert_eq!(
        (&summary["items"], &summary["path"]),
        (&2.into(), &path_text(&folder).into())
    );
    assert_eq!(summary["samples"][0], path_text(folder.join("a.png")));

    let sums = &ask(&runtime, "browse.measure", &measure(7, &folder))["result"];
    for (key, value) in [
        ("measure", 7.0),
        ("files", 1.0),
        ("folders", 1.0),
        ("bytes", 5.0),
    ] {
        assert_eq!(sums[key].as_f64(), Some(value), "{key}");
    }
    fs::remove_dir_all(folder).unwrap();
}

#[test]
fn failures_are_answered_with_a_code_and_the_path() {
    let folder = folder("errors");
    let (file, missing) = (folder.join("file"), folder.join("missing"));
    fs::write(&file, "").unwrap();
    let runtime = quiet();
    let path = |path: &std::path::Path| format!(r#"{{"path":{:?}}}"#, path_text(path));
    let relative = std::path::Path::new("src");
    let summary = "browse.folderSummary";
    for (method, params, code, at) in [
        (summary, path(relative), "invalidName", Some(relative)),
        (summary, path(&missing), "notFound", Some(&*missing)),
        (summary, path(&file), "notAFolder", Some(&*file)),
        (
            "browse.measure",
            measure(1, relative),
            "invalidName",
            Some(relative),
        ),
        (
            "browse.measure",
            measure(2, &missing),
            "notFound",
            Some(&*missing),
        ),
        (
            "browse.measure",
            r#"{"measure":3,"items":[{"kind":"entry","listing":9,"entry":0}]}"#.into(),
            "notFound",
            None,
        ),
        (summary, "{}".into(), "invalidRequest", None),
        ("browse.locations", "3".into(), "invalidRequest", None),
        ("browse.suggestPaths", "{}".into(), "invalidRequest", None),
        (
            "browse.measure",
            r#"{"measure":1}"#.into(),
            "invalidRequest",
            None,
        ),
        (
            "browse.stopMeasure",
            r#"{"measure":-1}"#.into(),
            "invalidRequest",
            None,
        ),
    ] {
        let error = &ask(&runtime, method, &params)["error"];
        assert_eq!(error["code"], code, "{method} {params}");
        assert_eq!(
            error["path"].as_str(),
            at.map(path_text).as_deref(),
            "{method} {params}"
        );
    }
    fs::remove_dir_all(folder).unwrap();
}

/// Nobody may read this folder, not even an administrator.
#[cfg(windows)]
#[test]
fn a_folder_without_access_has_no_summary() {
    let folder = std::env::var("SystemDrive").unwrap() + "\\System Volume Information";
    let params = format!(r#"{{"path":{folder:?}}}"#);
    let error = &ask(&quiet(), "browse.folderSummary", &params)["error"];
    assert_eq!(
        (&error["code"], &error["path"]),
        (&"accessDenied".into(), &folder.into())
    );
}

/// Holds up a measurement at every progress until the test lets it go on.
struct Gate {
    arrived: Mutex<Sender<Option<WindowId>>>,
    go_on: Mutex<Receiver<()>>,
}

impl Sink for Gate {
    fn event(&self, to: Option<WindowId>, name: &'static str, data: EventData) {
        assert_eq!(
            (name, &data["measure"]),
            ("browse.measureProgress", &5.into())
        );
        let _ = lock(&self.arrived).send(to);
        let _ = lock(&self.go_on).recv();
    }
    fn frame(&self, _: WindowId, _: Vec<u8>) {}
    fn run(&self, _: WindowId, _: WindowTask) {}
}

/// Runs measurement 5 and calls `meanwhile` in the middle of it. Gives its answer.
fn interrupted(name: &str, meanwhile: impl Fn(&Runtime)) -> EventData {
    let folder = folder(name);
    for i in 0..100 {
        fs::create_dir(folder.join(i.to_string())).unwrap();
    }
    let (arrived, progress) = channel();
    let (go_on, wait) = channel();
    let gate = Gate {
        arrived: Mutex::new(arrived),
        go_on: Mutex::new(wait),
    };
    let browse = Browse {
        // At once and all the time.
        measurements: measure::Measurements::reporting(Duration::ZERO),
        ..Browse::default()
    };
    let runtime = runtime(browse, Arc::new(gate));
    // On a busy computer it can be over before anyone watches.
    let start = std::time::Instant::now();
    let (answer, to) = loop {
        let answer = send(&runtime, "browse.measure", &measure(5, &folder));
        let to = loop {
            match progress.recv_timeout(Duration::from_millis(5)) {
                Err(_) if answer.try_recv().is_err() => {}
                to => break to,
            }
        };
        match to {
            Ok(to) => break (answer, to),
            Err(_) => assert!(start.elapsed() < LIMIT, "no progress"),
        }
    };
    // Only the window that asked hears of it.
    assert_eq!(to, Some(WINDOW));
    meanwhile(&runtime);
    drop(go_on);
    let answer = answer.recv_timeout(LIMIT).unwrap();
    fs::remove_dir_all(folder).unwrap();
    answer
}

#[test]
fn a_measurement_reports_its_progress_and_ends_when_it_is_stopped() {
    let answer = interrupted("goes-on", |_| {});
    assert_eq!(answer["result"]["folders"], 100);
    let answer = interrupted("other", |runtime| {
        ask(runtime, "browse.stopMeasure", r#"{"measure":4}"#);
    });
    assert_eq!(answer["result"]["folders"], 100, "another one was stopped");
    let answer = interrupted("stopped", |runtime| {
        let stopped = ask(runtime, "browse.stopMeasure", r#"{"measure":5}"#);
        assert!(stopped["result"].is_object());
    });
    assert_eq!(answer["error"]["code"], "cancelled");
    let answer = interrupted("closed", |runtime| runtime.window_closed(WINDOW));
    assert_eq!(answer["error"]["code"], "cancelled");
}

#[test]
fn a_request_to_stop_ends_only_what_it_means() {
    let folder = folder("stop");
    let browse = Arc::new(Browse::default());
    let runtime = Builder::new()
        .module(Shared(browse.clone()))
        .build(Arc::new(Frames::default()));
    let run = |number| {
        let answer = ask(&runtime, "browse.measure", &measure(number, &folder));
        answer["error"]["code"].as_str().map(str::to_owned)
    };
    let stop = |number: u32| {
        let params = format!(r#"{{"measure":{number}}}"#);
        assert!(ask(&runtime, "browse.stopMeasure", &params)["result"].is_object());
    };
    let cancelled = Some("cancelled".to_owned());
    // The request to stop has overtaken the measurement.
    stop(1);
    assert_eq!(run(1), cancelled);
    assert_eq!(run(2), None);
    // Too late.
    stop(2);
    stop(1);
    assert_eq!(browse.measurements.waiting(), 0);
    // The page is loaded again and counts from the start.
    assert_eq!(run(1), None);
    stop(2);
    assert_eq!((run(2), run(3)), (cancelled.clone(), None));

    // Nothing is kept for a window that has closed.
    stop(9);
    assert_eq!(browse.measurements.waiting(), 1);
    runtime.window_closed(WINDOW);
    assert_eq!(run(5), cancelled);
    stop(6);
    assert_eq!(browse.measurements.waiting(), 0);
    fs::remove_dir_all(folder).unwrap();
}

#[test]
fn details_of_items_are_given() {
    let folder = folder("details");
    fs::write(folder.join("a.png"), "12345").unwrap();
    let runtime = quiet();
    let paths = ["a.png", "gone.png"].map(|name| path_text(folder.join(name)));
    let answer = ask(
        &runtime,
        "browse.itemDetails",
        &format!(r#"{{"paths":{paths:?}}}"#),
    );
    let items = &answer["result"]["items"];
    assert_eq!(
        [&items[0]["state"], &items[1]["state"]],
        ["present", "missing"]
    );
    assert_eq!(
        (&items[0]["kind"], &items[1]["kind"]),
        (&"image".into(), &"image".into())
    );
    assert_eq!(
        (items[0]["size"].as_f64(), items[1]["size"].is_null()),
        (Some(5.0), true)
    );
    let none = ask(&runtime, "browse.itemDetails", r#"{"paths":[]}"#);
    assert_eq!(none["result"]["items"].as_array().map(Vec::len), Some(0));
    for (params, code, path) in [
        (r#"{"paths":["src"]}"#, "invalidName", Some("src")),
        (r#"{"paths":"src"}"#, "invalidRequest", None),
    ] {
        let error = &ask(&runtime, "browse.itemDetails", params)["error"];
        assert_eq!(
            (error["code"].as_str(), error["path"].as_str()),
            (Some(code), path)
        );
    }
    fs::remove_dir_all(folder).unwrap();
}
