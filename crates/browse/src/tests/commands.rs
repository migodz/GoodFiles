//! Commands as the interface sends them, with their errors and events.

use super::*;
use gf_runtime::{EventData, Runtime};
use std::sync::mpsc::{Receiver, channel};
use std::time::Duration;

const LIMIT: Duration = Duration::from_secs(10);
const WINDOW: WindowId = WindowId(1);

fn folder(name: &str) -> PathBuf {
    let folder = std::env::temp_dir().join(format!("gf-commands-{name}-{}", std::process::id()));
    fs::create_dir_all(&folder).unwrap();
    folder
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

fn quiet() -> Runtime {
    Builder::new()
        .module(Browse::default())
        .build(Arc::new(Frames::default()))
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
