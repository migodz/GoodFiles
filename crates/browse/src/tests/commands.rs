//! Commands as the interface sends them, with their errors and events.

use super::*;
use gf_runtime::{EventData, Runtime};
use std::sync::mpsc::{Receiver, channel};
use std::time::Duration;

const LIMIT: Duration = Duration::from_secs(10);
const WINDOW: WindowId = WindowId(1);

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
