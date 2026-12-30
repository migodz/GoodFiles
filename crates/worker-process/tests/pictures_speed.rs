//! Measures what the application itself adds to showing pictures. Not part of the checks:
//!
//! `cargo test --release -p gf-worker-process --test pictures_speed -- --ignored --nocapture`

use gf_contracts::media::{GetVisuals, VisualInfo, VisualsParams};
use gf_contracts::{ItemRef, path_text};
use gf_media::Media;
use gf_runtime::{Builder, EventData, Runtime, Sink, WindowId, WindowTask};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::channel;
use std::time::{Duration, Instant};

const PICTURES: usize = 5000;
/// As the interface asks for them.
const AT_ONCE: usize = 200;

struct NoWindows;

impl Sink for NoWindows {
    fn event(&self, _: Option<WindowId>, _: &'static str, _: EventData) {}
    fn frame(&self, _: WindowId, _: Vec<u8>) {}
    fn run(&self, _: WindowId, _: WindowTask) {}
}

fn runtime(folder: &Path) -> Runtime {
    let worker = env!("CARGO_BIN_EXE_goodfiles-worker").into();
    let media = Media::with_worker_and_data(worker, folder.join("data"));
    Builder::new().module(media).build(Arc::new(NoWindows))
}

fn milliseconds(time: Duration) -> f64 {
    time.as_secs_f64() * 1e3
}

/// The time for each part and for all of them.
fn visuals(runtime: &Runtime, paths: &[PathBuf], what: &str) -> Vec<VisualInfo> {
    let mut all = Vec::new();
    let mut times = Vec::new();
    for paths in paths.chunks(AT_ONCE) {
        let item = |path| ItemRef::Path {
            path: path_text(path),
        };
        let params = VisualsParams {
            items: paths.iter().map(item).collect(),
            request: 0,
        };
        let start = Instant::now();
        let found = runtime.context().call::<GetVisuals>(params);
        all.extend(found.into_iter().flat_map(|found| found.items));
        times.push(milliseconds(start.elapsed()));
    }
    let (first, sum) = (times[0], times.iter().sum::<f64>());
    times.sort_by(f64::total_cmp);
    let median = times[times.len() / 2];
    println!("{what}: first 200 {first:.1} ms, median {median:.1} ms, all {sum:.0} ms");
    all
}

fn pictures(runtime: &Runtime, visuals: &[VisualInfo], what: &str) {
    let mut times = Vec::new();
    let start = Instant::now();
    for one in visuals {
        let address = format!("{}?w=300", one.url.as_deref().unwrap_or_default());
        let (send, answer) = channel();
        let start = Instant::now();
        runtime.load(WindowId(1), &address, None, move |resource| {
            let _ = send.send(resource);
        });
        let status = answer.recv().map_or(0, |resource| resource.status);
        times.push(milliseconds(start.elapsed()));
        assert_eq!(status, 200);
    }
    let all = milliseconds(start.elapsed());
    times.sort_by(f64::total_cmp);
    let at = |part: usize| times[times.len() * part / 100];
    println!(
        "{what}: median {:.3} ms, P95 {:.3} ms, one after another {all:.0} ms",
        at(50),
        at(95),
    );
}

#[test]
#[ignore = "measures"]
fn pictures_are_answered_quickly() {
    let folder = std::env::temp_dir().join(format!("gf-speed-{}", std::process::id()));
    std::fs::create_dir_all(folder.join("files")).unwrap();
    let sample = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../media/tests/pictures/large.jpg"
    );
    let sample = std::fs::read(sample).unwrap();
    let paths: Vec<_> = (0..PICTURES)
        .map(|n| folder.join("files").join(format!("IMG_{n:05}.jpg")))
        .collect();
    for path in &paths {
        std::fs::write(path, &sample).unwrap();
    }

    let first = runtime(&folder);
    visuals(&first, &paths, "new folder");
    let known = visuals(&first, &paths, "same folder again");
    pictures(&first, &known, "decoded, without the decoding itself");
    first.stop();
    drop(first);

    let second = runtime(&folder);
    let known = visuals(&second, &paths, "after a restart");
    pictures(&second, &known, "from the cache");
    drop(second);
    std::fs::remove_dir_all(&folder).unwrap();
}
