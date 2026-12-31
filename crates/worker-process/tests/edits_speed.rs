//! Measures how long saving a photo takes, and one step of a slider. Not part of the checks:
//!
//! `cargo test --release -p gf-worker-process --test edits_speed -- --ignored --nocapture`
//!
//! Uses an enlarged sample, or a copy of the JPEG that `GF_PHOTO` names.

use gf_contracts::media::{
    Adjustments, ApplyEdit, ApplyImageEdit, EditChange, EditItem, EditProgress, EditTask,
    GetHistogram, GetVisuals, HistogramParams, ImageEdit, SaveMode, SuggestEdit, SuggestParams,
    UndoEdit, VisualsParams,
};
use gf_contracts::{ItemRef, path_text};
use gf_media::Media;
use gf_runtime::{Builder, EventData, Runtime, Sink, WindowId, WindowTask};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const PATIENCE: Duration = Duration::from_secs(120);

struct Window(Mutex<Sender<EditProgress>>);

impl Sink for Window {
    fn event(&self, _: Option<WindowId>, _: &'static str, data: EventData) {
        if let (Ok(progress), Ok(send)) = (serde_json::from_value(data), self.0.lock()) {
            let _ = send.send(progress);
        }
    }

    fn frame(&self, _: WindowId, _: Vec<u8>) {}
    fn run(&self, _: WindowId, _: WindowTask) {}
}

fn item(path: &Path) -> ItemRef {
    ItemRef::Path {
        path: path_text(path),
    }
}

fn finished(news: &Receiver<EditProgress>) {
    while let Ok(progress) = news.recv_timeout(PATIENCE) {
        if progress.finished {
            assert_eq!(progress.failed, 0);
            return;
        }
    }
}

fn apply(
    runtime: &Runtime,
    paths: &[PathBuf],
    edit: ImageEdit,
    mode: SaveMode,
) -> Option<EditTask> {
    let one = |path: &PathBuf| EditItem {
        item: item(path),
        version: None,
    };
    let params = ApplyImageEdit {
        items: paths.iter().map(one).collect(),
        change: EditChange::Replace { edit },
        mode,
    };
    runtime.context().call::<ApplyEdit>(params).ok()
}

fn light(exposure: f32) -> ImageEdit {
    ImageEdit {
        adjust: Adjustments {
            exposure,
            contrast: 0.2,
            vibrance: 0.3,
            ..Adjustments::default()
        },
        ..ImageEdit::default()
    }
}

fn everything(exposure: f32) -> ImageEdit {
    let mut edit = light(exposure);
    edit.straighten = 2.0;
    edit.adjust.highlights = -0.4;
    edit.adjust.shadows = 0.4;
    edit.adjust.sharpen = 0.5;
    edit.adjust.denoise = 0.3;
    edit
}

fn measure(what: &str, runs: usize, mut work: impl FnMut(usize)) {
    let mut times: Vec<_> = (0..runs)
        .map(|run| {
            let start = Instant::now();
            work(run);
            start.elapsed().as_secs_f64() * 1e3
        })
        .collect();
    let first = times[0];
    times.sort_by(f64::total_cmp);
    let (median, last) = (times[runs / 2], times[runs - 1]);
    println!("{what}: first {first:.1} ms, median {median:.1} ms, longest {last:.1} ms");
}

#[test]
#[ignore = "measures"]
fn editing_is_quick() {
    let folder = std::env::temp_dir().join(format!("gf-edit-speed-{}", std::process::id()));
    std::fs::create_dir_all(folder.join("files")).unwrap();
    let worker = env!("CARGO_BIN_EXE_goodfiles-worker").into();
    let media = Media::with_worker_and_data(worker, folder.join("data"));
    let (send, news) = channel();
    let window = Arc::new(Window(Mutex::new(send)));
    let runtime = Builder::new().module(media).build(window);
    let context = runtime.context();

    let path = folder.join("files").join("photo.jpg");
    if let Some(photo) = std::env::var_os("GF_PHOTO") {
        std::fs::copy(photo, &path).unwrap();
    } else {
        let sample = "/../media/tests/pictures/large.jpg";
        let sample = format!("{}{sample}", env!("CARGO_MANIFEST_DIR"));
        let small = folder.join("files").join("small.jpg");
        std::fs::copy(sample, &small).unwrap();
        let larger = ImageEdit {
            output_width: Some(4240),
            ..ImageEdit::default()
        };
        apply(&runtime, &[small], larger, SaveMode::Copy { format: None });
        finished(&news);
        std::fs::rename(folder.join("files").join("small (2).jpg"), &path).unwrap();
    }
    let found = context.call::<GetVisuals>(VisualsParams {
        items: vec![item(&path)],
        request: 0,
    });
    let found = found.unwrap().items.remove(0);
    let megabytes = std::fs::metadata(&path).unwrap().len() as f64 / 1e6;
    println!("{} x {}, {megabytes:.1} MB", found.width, found.height);
    let url = found.url.unwrap();

    let show = |edit: ImageEdit| {
        let edit = serde_json::to_string(&edit).unwrap().replace('"', "%22");
        let (send, answer) = channel();
        let address = format!("{url}?w=1600&edit={edit}");
        runtime.load(WindowId(1), &address, None, move |resource| {
            let _ = send.send((resource.status, resource.body.len()));
        });
        assert_eq!(answer.recv_timeout(PATIENCE).unwrap().0, 200);
    };
    let exposure = |run: usize| run as f32 / 100.0 - 0.3;
    measure("slider, light and color", 40, |run| {
        show(light(exposure(run)))
    });
    measure("slider, everything", 40, |run| {
        show(everything(exposure(run)))
    });
    measure("histogram", 20, |run| {
        let params = HistogramParams {
            item: item(&path),
            edit: Some(light(exposure(run))),
            request: 1,
        };
        context.call::<GetHistogram>(params).unwrap();
    });
    measure("suggestion", 5, |_| {
        let params = SuggestParams {
            item: item(&path),
            edit: ImageEdit::default(),
            request: 1,
        };
        context.call::<SuggestEdit>(params).unwrap();
    });
    let paths = [path.clone()];
    let mut last = None;
    measure("saved, light and color", 7, |run| {
        last = apply(&runtime, &paths, light(exposure(run)), SaveMode::Replace);
        finished(&news);
    });
    measure("saved, everything", 5, |run| {
        last = apply(
            &runtime,
            &paths,
            everything(exposure(run)),
            SaveMode::Replace,
        );
        finished(&news);
    });
    let turned = |run: usize| ImageEdit {
        quarter_turns: 1 + (run % 2) as u8,
        ..ImageEdit::default()
    };
    measure("turned", 6, |run| {
        last = apply(&runtime, &paths, turned(run), SaveMode::Replace);
        finished(&news);
    });
    measure("undone and repeated", 6, |_| {
        last = context.call::<UndoEdit>(last.unwrap()).ok();
        finished(&news);
    });
    runtime.stop();
    drop(runtime);
    std::fs::remove_dir_all(&folder).unwrap();
}
