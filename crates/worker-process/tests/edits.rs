//! Edits from the commands to the separate process and back. Files are changed only in a
//! temporary folder.

use gf_contracts::media::{
    Adjustments, ApplyEdit, ApplyImageEdit, Convert, ConvertImages, EditChange, EditFrameParams,
    EditItem, EditProgress, EditResults, EditResultsQuery, EditTask, EditedImage, GetEditFrame,
    GetEditResults, GetHistogram, GetPreview, GetVisuals, Histogram, HistogramParams, ImageEdit,
    ImageFormat, Preview, PreviewParams, RestoreOriginal, RestoreOriginals, SaveMode, SuggestEdit,
    SuggestParams, UndoEdit, VisualsParams,
};
use gf_contracts::ops::{
    ItemsChanged, ListOperations, OperationKind, OperationList, OperationState, OperationStatus,
    OperationStep, OperationSummary, Origin, PathChange,
};
use gf_contracts::{ErrorCode, ErrorInfo, ItemRef, TaskId, path_text};
use gf_media::Media;
use gf_runtime::{
    Builder, Context, EventData, Module, Resource, Runtime, Sink, WindowId, WindowTask,
};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const WINDOW: WindowId = WindowId(1);
const PATIENCE: Duration = Duration::from_secs(60);

/// Collects the progress of tasks.
struct Window(Mutex<Sender<EditProgress>>);

impl Sink for Window {
    fn event(&self, to: Option<WindowId>, name: &'static str, data: EventData) {
        if name == "ops.itemsChanged" {
            return;
        }
        assert_eq!((to, name), (Some(WINDOW), "media.editProgress"));
        if let Ok(progress) = serde_json::from_value(data)
            && let Ok(send) = self.0.lock()
        {
            let _ = send.send(progress);
        }
    }

    fn frame(&self, _: WindowId, _: Vec<u8>) {}
    fn run(&self, _: WindowId, _: WindowTask) {}
}

/// Lets the tests call the functions for which there is no command yet.
struct Shared(Arc<Media>);

impl Module for Shared {
    fn name(&self) -> &'static str {
        self.0.name()
    }

    fn register(self: Arc<Self>, builder: &mut Builder) {
        self.0.clone().register(builder);
    }

    fn start(&self, context: &Context) {
        self.0.start(context);
    }

    fn stop(&self) {
        self.0.stop();
    }
}

/// In the place of `ops`: the kinds of its operations, of which the first has the number 1.
#[derive(Clone, Default)]
struct Operations(Arc<Mutex<Vec<OperationKind>>>);

impl Module for Operations {
    fn name(&self) -> &'static str {
        "ops"
    }

    fn register(self: Arc<Self>, builder: &mut Builder) {
        builder.command::<ListOperations>(move |_, _| {
            let kinds = self.0.lock().map_or_else(|_| vec![], |kinds| kinds.clone());
            let status = |(task, kind)| OperationStatus {
                task: TaskId(task),
                operation: OperationSummary {
                    kind,
                    origin: Origin::User,
                    source: None,
                    target: None,
                    sample: None,
                },
                step: OperationStep::Do,
                state: OperationState::Running,
                done_items: 0,
                total_items: 1,
                done_bytes: 0.0,
                total_bytes: 0.0,
                bytes_per_second: 0.0,
                remaining_ms: None,
                current: None,
                conflicts: vec![],
                failed_items: 0,
                failures: vec![],
                can_undo: false,
            };
            Ok(OperationList {
                items: (1..).zip(kinds).map(status).collect(),
            })
        });
    }
}

struct Scratch {
    folder: PathBuf,
    media: Arc<Media>,
    operations: Operations,
    runtime: Runtime,
    news: Receiver<EditProgress>,
}

fn sample(name: &str) -> std::io::Result<Vec<u8>> {
    let tests = Path::new(env!("CARGO_MANIFEST_DIR")).join("../media/tests");
    let own = tests.join("edits").join(name);
    std::fs::read(own).or_else(|_| std::fs::read(tests.join("pictures").join(name)))
}

fn number() -> u32 {
    static REQUESTS: AtomicU32 = AtomicU32::new(0);
    REQUESTS.fetch_add(1, Ordering::Relaxed)
}

fn item(path: &Path) -> ItemRef {
    ItemRef::Path {
        path: path_text(path),
    }
}

impl Scratch {
    fn new(name: &str) -> Self {
        let name = format!("gf-edits-{}-{name}", std::process::id());
        let folder = std::env::temp_dir().join(name);
        let _ = std::fs::create_dir_all(folder.join("files"));
        let worker = env!("CARGO_BIN_EXE_goodfiles-worker").into();
        let media = Media::with_worker_and_data(worker, folder.join("data"));
        let media = Arc::new(media);
        let operations = Operations::default();
        let (send, news) = channel();
        let window = Arc::new(Window(Mutex::new(send)));
        let modules = Builder::new().module(Shared(media.clone()));
        Self {
            folder,
            media,
            runtime: modules.module(operations.clone()).build(window),
            operations,
            news,
        }
    }

    fn write(&self, name: &str, contents: &[u8]) -> std::io::Result<PathBuf> {
        let path = self.folder.join("files").join(name);
        std::fs::write(&path, contents)?;
        Ok(path)
    }

    fn url(&self, path: &Path) -> String {
        let params = VisualsParams {
            items: vec![item(path)],
            request: number(),
        };
        let context = self.runtime.context();
        let found = context.call::<GetVisuals>(params).map(|all| all.items);
        let first = found.unwrap_or_default().into_iter().next();
        first.and_then(|one| one.url).unwrap_or_default()
    }

    fn begin(&self, address: &str) -> Receiver<Resource> {
        let (send, answer) = channel();
        self.runtime.load(WINDOW, address, None, move |resource| {
            let _ = send.send(resource);
        });
        answer
    }

    fn load(&self, address: &str) -> Resource {
        let answer = self.begin(address).recv_timeout(PATIENCE);
        answer.unwrap_or_else(|_| Resource::status(0))
    }

    fn apply(
        &self,
        paths: &[&Path],
        change: EditChange,
        mode: SaveMode,
    ) -> Result<EditTask, ErrorInfo> {
        let one = |path: &&Path| EditItem {
            item: item(path),
            version: None,
        };
        let params = ApplyImageEdit {
            items: paths.iter().map(one).collect(),
            change,
            mode,
        };
        let context = self.runtime.context().for_window(WINDOW);
        context.call::<ApplyEdit>(params)
    }

    /// Waits for the end of a task and says how many files it could not save.
    fn failed(&self, task: EditTask) -> u32 {
        loop {
            match self.news.recv_timeout(PATIENCE) {
                Ok(news) if news.finished && news.task == task.task => return news.failed,
                Ok(_) => {}
                Err(_) => return u32::MAX,
            }
        }
    }

    fn results(&self, task: EditTask) -> Result<EditResults, ErrorInfo> {
        self.runtime
            .context()
            .call::<GetEditResults>(EditResultsQuery {
                task: task.task,
                failed: false,
                offset: 0,
            })
    }

    fn histogram(&self, path: &Path, edit: Option<ImageEdit>) -> Result<Histogram, ErrorInfo> {
        self.runtime
            .context()
            .call::<GetHistogram>(HistogramParams {
                item: item(path),
                edit,
                request: number(),
            })
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        self.runtime.stop();
        let _ = std::fs::remove_dir_all(&self.folder);
    }
}

fn turn() -> EditChange {
    EditChange::Turn {
        quarter_turns: 1,
        flip_horizontal: false,
        flip_vertical: false,
    }
}

fn gray() -> ImageEdit {
    ImageEdit {
        adjust: Adjustments {
            saturation: -1.0,
            ..Adjustments::default()
        },
        ..ImageEdit::default()
    }
}

fn address(url: &str, width: u32, edit: &ImageEdit) -> String {
    let edit = serde_json::to_string(edit).unwrap_or_default();
    let encoded = |byte| format!("%{byte:02X}");
    let edit: String = edit.bytes().map(encoded).collect();
    format!("{url}?w={width}&edit={edit}")
}

/// Width, height and the first pixel of a bitmap.
fn bitmap(answer: &Resource) -> (i32, i32, [u8; 4]) {
    let body = &answer.body;
    let four = |at: usize| body[at..].first_chunk::<4>().copied().unwrap_or_default();
    let number = |at| i32::from_le_bytes(four(at));
    (number(18), number(22), four(number(10) as usize))
}

#[test]
fn an_edit_is_shown_before_it_is_saved() {
    let scratch = Scratch::new("shown");
    let path = scratch.write("a.jpg", &sample("photo.jpg").unwrap());
    let path = path.unwrap();
    let url = scratch.url(&path);
    let plain = scratch.load(&address(&url, 1000, &ImageEdit::default()));
    assert_eq!(plain.status, 200);
    let header = |name| {
        let mut headers = plain.headers.iter();
        headers.find_map(|(key, value)| (*key == name).then_some(value.as_str()))
    };
    assert_eq!(header("Content-Type"), Some("image/bmp"));
    assert_eq!(header("Cache-Control"), Some("no-store"));
    assert_eq!(header("Access-Control-Allow-Origin"), Some("*"));
    let (width, height, color) = bitmap(&plain);
    // As the camera was held.
    assert_eq!((width, height.abs()), (400, 600));
    let without_color = scratch.load(&address(&url, 1000, &gray()));
    let [r, g, b, _] = bitmap(&without_color).2;
    assert!(r.abs_diff(g) < 2 && g.abs_diff(b) < 2);
    assert!(color[0].abs_diff(color[1]) > 10 || color[1].abs_diff(color[2]) > 10);
    let small = scratch.load(&address(&url, 200, &ImageEdit::default()));
    assert!(bitmap(&small).0 >= 200);

    for (wrong, status) in [
        (format!("{url}?w=100&edit=nonsense"), 400),
        (format!("{url}?w=100&edit=%7B%22straighten%22:90%7D"), 400),
        (format!("{url}?w=0"), 400),
        (format!("{url}0?w=100&edit=%7B%7D"), 404),
    ] {
        assert_eq!(scratch.load(&wrong).status, status, "{wrong}");
    }

    // After saving, an edit still begins with the original.
    let change = EditChange::Replace { edit: gray() };
    let task = scratch.apply(&[&path], change, SaveMode::Replace);
    assert_eq!(scratch.failed(task.unwrap()), 0);
    let gone = scratch.load(&address(&url, 1000, &ImageEdit::default()));
    assert_eq!(gone.status, 404);
    let url = scratch.url(&path);
    let original = scratch.load(&address(&url, 1000, &ImageEdit::default()));
    assert_eq!(original.body, plain.body);
}

#[test]
fn counting_and_suggesting_use_the_edit() {
    let scratch = Scratch::new("counted");
    let path = scratch.write("a.jpg", &sample("photo.jpg").unwrap());
    let path = path.unwrap();
    let before = scratch.histogram(&path, None).unwrap();
    assert_eq!(before.luminance.len(), 256);
    assert_ne!(before.red, before.blue);
    let edited = scratch.histogram(&path, Some(gray())).unwrap();
    assert_eq!(edited.red, edited.blue);

    let change = EditChange::Replace { edit: gray() };
    let task = scratch.apply(&[&path], change, SaveMode::Replace);
    assert_eq!(scratch.failed(task.unwrap()), 0);
    // The file as it is, and the original without an edit.
    let now = scratch.histogram(&path, None).unwrap();
    let close = |a: &[f32], b: &[f32]| a.iter().zip(b).all(|(a, b)| (a - b).abs() < 0.25);
    assert!(close(&now.red, &now.blue));
    let original = scratch.histogram(&path, Some(ImageEdit::default()));
    assert_eq!(original.unwrap().red, before.red);

    let context = scratch.runtime.context();
    let suggest = |quarter_turns| {
        context.call::<SuggestEdit>(SuggestParams {
            item: item(&path),
            edit: ImageEdit {
                quarter_turns,
                ..ImageEdit::default()
            },
            request: number(),
        })
    };
    assert!(!suggest(0).unwrap().crops.is_empty());
    assert_eq!(suggest(4).unwrap_err().code, ErrorCode::InvalidRequest);
    let missing = scratch.histogram(&scratch.folder.join("missing.jpg"), None);
    assert_eq!(missing.unwrap_err().code, ErrorCode::NotFound);

    let frame = |width, straighten| {
        context.call::<GetEditFrame>(EditFrameParams {
            width,
            height: 400,
            edit: ImageEdit {
                quarter_turns: 1,
                straighten,
                ..ImageEdit::default()
            },
        })
    };
    let upright = frame(600, 0.0).unwrap();
    assert_eq!((upright.width, upright.height), (400, 600));
    assert!(frame(600, 10.0).unwrap().width < 400);
    for wrong in [frame(0, 0.0), frame(600, 50.0)] {
        assert_eq!(wrong.unwrap_err().code, ErrorCode::InvalidRequest);
    }
}

#[test]
fn pictures_are_saved_restored_and_converted() {
    let scratch = Scratch::new("saved");
    let photo = sample("photo.jpg").unwrap();
    let path = scratch.write("a.jpg", &photo).unwrap();
    let text = scratch.write("b.jpg", b"text").unwrap();
    let read = |path: &Path| std::fs::read(path).unwrap();
    let task = scratch.apply(&[&path, &text], turn(), SaveMode::Replace);
    let task = task.unwrap();
    assert_eq!(scratch.failed(task), 1);
    let results = scratch.results(task).unwrap();
    assert_eq!(results.items[0].paths, [path_text(&path)]);
    assert!(results.items[0].error.is_none());
    let error = results.items[1].error.clone().unwrap();
    assert_eq!(error.path, Some(path_text(&text)));
    assert_eq!(read(&text), b"text");
    let turned = read(&path);
    assert_ne!(turned, photo);

    let context = scratch.runtime.context().for_window(WINDOW);
    let undone = context.call::<UndoEdit>(task).unwrap();
    assert_eq!(scratch.failed(undone), 0);
    assert_eq!(read(&path), photo);
    let repeated = context.call::<UndoEdit>(undone).unwrap();
    assert_eq!(scratch.failed(repeated), 0);
    assert_eq!(read(&path), turned);

    let convert = |quality| {
        context.call::<Convert>(ConvertImages {
            items: vec![item(&path)],
            format: ImageFormat::Png,
            quality,
            keep_metadata: false,
        })
    };
    let refused = convert(0);
    assert_eq!(refused.unwrap_err().code, ErrorCode::InvalidRequest);
    let converted = convert(80).unwrap();
    assert_eq!(scratch.failed(converted), 0);
    let png = path.with_extension("png");
    let written = scratch.results(converted).unwrap().items.remove(0).paths;
    assert_eq!(written, [path_text(&png)]);
    assert!(read(&png).starts_with(b"\x89PNG"));
    let undone = context.call::<UndoEdit>(converted);
    assert_eq!(undone.unwrap_err().code, ErrorCode::NotFound);

    let restored = context.call::<RestoreOriginal>(RestoreOriginals {
        items: vec![item(&path)],
        as_copy: false,
    });
    assert_eq!(scratch.failed(restored.unwrap()), 0);
    assert_eq!(read(&path), photo);
}

#[test]
fn an_original_follows_what_the_application_does_to_the_file() {
    let scratch = Scratch::new("followed");
    let photo = sample("photo.jpg").unwrap();
    let path = scratch.write("a.jpg", &photo).unwrap();
    let task = scratch.apply(&[&path], turn(), SaveMode::Replace);
    assert_eq!(scratch.failed(task.unwrap()), 0);
    std::fs::write(&path, sample("turned.jpg").unwrap()).unwrap();
    let to = path.with_file_name("b.jpg");
    std::fs::rename(&path, &to).unwrap();
    let context = scratch.runtime.context().for_window(WINDOW);
    context.emit(ItemsChanged {
        task: TaskId(1),
        started_ms: 0,
        destination: None,
        created: vec![],
        moved: vec![PathChange {
            from: path_text(&path),
            to: path_text(&to),
        }],
        restored: vec![],
        removed: vec![],
    });
    let restored = context.call::<RestoreOriginal>(RestoreOriginals {
        items: vec![item(&to)],
        as_copy: true,
    });
    let restored = restored.unwrap();
    assert_eq!(scratch.failed(restored), 0);
    let copy = scratch.results(restored).unwrap().items.remove(0).paths;
    assert_eq!(std::fs::read(&copy[0]).unwrap(), photo);
}

/// What the interface gets, in the order in which it gets it.
#[derive(Default)]
struct Order(Mutex<Vec<(&'static str, u64)>>);

impl Order {
    fn note(&self, kind: &'static str, task: &serde_json::Value) {
        if let (Ok(mut all), Some(task)) = (self.0.lock(), task.as_u64()) {
            all.push((kind, task));
        }
    }
}

impl Sink for Order {
    fn event(&self, _: Option<WindowId>, _: &'static str, data: EventData) {
        if let Ok(progress) = serde_json::to_value(data) {
            self.note("progress", &progress["task"]);
        }
    }

    fn frame(&self, _: WindowId, _: Vec<u8>) {}
    fn run(&self, _: WindowId, _: WindowTask) {}
}

#[test]
fn the_number_of_a_task_arrives_before_its_progress() {
    let folder = std::env::temp_dir().join(format!("gf-edits-{}-order", std::process::id()));
    let worker = env!("CARGO_BIN_EXE_goodfiles-worker").into();
    let media = Media::with_worker_and_data(worker, folder.clone());
    let order = Arc::new(Order::default());
    let runtime = Builder::new().module(media).build(order.clone());
    // Nothing to do, so each of them is finished at once.
    for id in 0..20 {
        let message = serde_json::json!({
            "id": id,
            "method": "media.restoreOriginal",
            "params": { "items": [], "asCopy": false },
        });
        let order = order.clone();
        runtime.receive(WINDOW, message.to_string(), move |answer| {
            // The answer is on its way for a while.
            std::thread::sleep(Duration::from_millis(5));
            let answer: serde_json::Value = serde_json::from_str(&answer).unwrap();
            order.note("answer", &answer["result"]["task"]);
        });
    }
    let end = std::time::Instant::now() + PATIENCE;
    let all = loop {
        let all = order.0.lock().unwrap().clone();
        if all.len() == 40 || std::time::Instant::now() > end {
            break all;
        }
        std::thread::sleep(Duration::from_millis(10));
    };
    runtime.stop();
    let _ = std::fs::remove_dir_all(&folder);
    for task in 1..=20 {
        let at = |kind| all.iter().position(|one| *one == (kind, task)).unwrap();
        assert!(at("answer") < at("progress"), "{all:?}");
    }
}

/// What `media.preview` says about a picture.
struct Seen {
    version: String,
    url: String,
    size: (u32, u32),
    edited: Option<EditedImage>,
    replaceable: bool,
}

impl Seen {
    fn edit(&self) -> Option<&ImageEdit> {
        self.edited.as_ref()?.edit.as_ref()
    }
}

impl Scratch {
    fn preview(&self, path: &Path) -> Result<Seen, ErrorInfo> {
        let params = PreviewParams {
            item: item(path),
            request: number(),
        };
        let shown = self.runtime.context().call::<GetPreview>(params)?;
        let Preview::Image {
            url,
            width,
            height,
            edited,
            replaceable,
            ..
        } = shown.preview
        else {
            return Err(ErrorCode::Unsupported.into());
        };
        Ok(Seen {
            version: shown.version,
            url,
            size: (width, height),
            edited,
            replaceable,
        })
    }

    /// Saves an edit of what the user has seen. Returns why that has failed.
    fn save(&self, path: &Path, seen: &Seen, edit: &ImageEdit) -> Result<EditTask, ErrorCode> {
        let params = ApplyImageEdit {
            items: vec![EditItem {
                item: item(path),
                version: Some(seen.version.clone()),
            }],
            change: EditChange::Replace { edit: edit.clone() },
            mode: SaveMode::Replace,
        };
        let context = self.runtime.context().for_window(WINDOW);
        self.ended(context.call::<ApplyEdit>(params))
    }

    fn restore(&self, path: &Path, as_copy: bool) -> Result<EditTask, ErrorCode> {
        let params = RestoreOriginals {
            items: vec![item(path)],
            as_copy,
        };
        let context = self.runtime.context().for_window(WINDOW);
        self.ended(context.call::<RestoreOriginal>(params))
    }

    fn undo(&self, task: EditTask) -> Result<EditTask, ErrorCode> {
        let context = self.runtime.context().for_window(WINDOW);
        self.ended(context.call::<UndoEdit>(task))
    }

    /// Waits for a task with one file.
    fn ended(&self, task: Result<EditTask, ErrorInfo>) -> Result<EditTask, ErrorCode> {
        let task = task.map_err(|error| error.code)?;
        if self.failed(task) == 0 {
            return Ok(task);
        }
        let results = self.results(task).map_err(|error| error.code)?;
        let first = results.items.into_iter().next().and_then(|one| one.error);
        Err(first.map_or(ErrorCode::Internal, |error| error.code))
    }

    /// Tells what `ops` has done as this kind of operation.
    fn removed(&self, path: &Path, kind: OperationKind) {
        let kinds = self.operations.0.lock().map_or(0, |mut kinds| {
            kinds.push(kind);
            kinds.len()
        });
        self.runtime.context().emit(ItemsChanged {
            task: TaskId(kinds as u32),
            started_ms: 0,
            destination: None,
            created: vec![],
            moved: vec![],
            restored: vec![],
            removed: vec![path_text(path)],
        });
    }

    fn originals(&self) -> u64 {
        self.media.originals().map_or(u64::MAX, |usage| usage.count)
    }
}

fn turned(quarter_turns: u8) -> ImageEdit {
    ImageEdit {
        quarter_turns,
        ..ImageEdit::default()
    }
}

#[test]
fn a_picture_is_previewed_edited_saved_undone_and_restored() {
    let scratch = Scratch::new("whole-way");
    let photo = sample("photo.jpg").unwrap();
    let path = scratch.write("a.jpg", &photo).unwrap();
    let read = || std::fs::read(&path).unwrap();
    let plain = ImageEdit::default();

    let first = scratch.preview(&path).unwrap();
    assert_eq!(first.size, (400, 600));
    assert!(first.edited.is_none() && first.replaceable);
    assert_eq!(scratch.load(&first.url).body, photo);
    let unchanged = scratch.load(&address(&first.url, 1000, &plain));
    let shown = scratch.load(&address(&first.url, 1000, &turned(1)));
    let (width, height, _) = bitmap(&shown);
    assert_eq!((width, height.abs()), (600, 400));
    let counted = [None, Some(gray())].map(|edit| scratch.histogram(&path, edit).unwrap());
    assert_ne!(counted[0].red, counted[1].red);
    assert_eq!(counted[1].red, counted[1].blue);
    let context = scratch.runtime.context().for_window(WINDOW);
    let frame = context.call::<GetEditFrame>(EditFrameParams {
        width: 400,
        height: 600,
        edit: turned(1),
    });
    let frame = frame.unwrap();
    assert_eq!((frame.width, frame.height), (600, 400));

    let saved = scratch.save(&path, &first, &turned(1)).unwrap();
    let once = read();
    // What was seen before no longer counts, neither to be shown nor to be saved.
    let gone = scratch.load(&address(&first.url, 1000, &turned(1)));
    assert_eq!(gone.status, 404);
    let late = scratch.save(&path, &first, &gray());
    assert_eq!(late.err(), Some(ErrorCode::Changed));
    assert_eq!(read(), once);

    // The next edit continues from the original with what was done to it.
    let second = scratch.preview(&path).unwrap();
    assert_ne!(second.version, first.version);
    assert_eq!(second.size, (600, 400));
    assert_eq!(second.edit(), Some(&turned(1)));
    let original = second.edited.as_ref().unwrap();
    assert_eq!((original.width, original.height), (400, 600));
    assert_eq!(scratch.load(&second.url).body, once);
    let begun = scratch.load(&address(&second.url, 1000, &plain));
    assert_eq!(begun.body, unchanged.body);
    let again = scratch.load(&address(&second.url, 1000, &turned(1)));
    assert_eq!(again.body, shown.body);
    let saved_again = scratch.save(&path, &second, &gray()).unwrap();
    let third = scratch.preview(&path).unwrap();
    assert_eq!((third.size, third.edit()), ((400, 600), Some(&gray())));

    // Undoing one after the other.
    scratch.undo(saved_again).unwrap();
    assert_eq!(read(), once);
    let undone = scratch.preview(&path).unwrap();
    assert_eq!(undone.edit(), Some(&turned(1)));
    let undone = scratch.undo(saved).unwrap();
    assert_eq!(read(), photo);
    assert!(scratch.preview(&path).unwrap().edited.is_none());
    scratch.undo(undone).unwrap();
    assert_eq!(read(), once);

    // Restoring, which can be undone as well.
    let restored = scratch.restore(&path, false).unwrap();
    assert_eq!(read(), photo);
    assert!(scratch.preview(&path).unwrap().edited.is_none());
    scratch.undo(restored).unwrap();
    assert_eq!(read(), once);
    let copied = scratch.restore(&path, true).unwrap();
    let copy = scratch.results(copied).unwrap().items.remove(0).paths;
    assert_eq!(copy, [path_text(path.with_file_name("a (2).jpg"))]);
    assert_eq!(std::fs::read(&copy[0]).unwrap(), photo);
    assert_eq!(read(), once);

    // Another program changes it: only a copy of the original can be had.
    std::fs::write(&path, sample("turned.jpg").unwrap()).unwrap();
    let changed = scratch.preview(&path).unwrap();
    assert!(changed.edited.is_some() && changed.edit().is_none());
    let restored = scratch.restore(&path, false);
    assert_eq!(restored.err(), Some(ErrorCode::Changed));
}

#[test]
fn clearing_the_originals_ends_the_edits_that_began_from_them() {
    let scratch = Scratch::new("cleared");
    let photo = sample("photo.jpg").unwrap();
    let (path, other) = ("a.jpg", "b.jpg");
    let path = scratch.write(path, &photo).unwrap();
    let other = scratch.write(other, &photo).unwrap();
    let seen = scratch.preview(&path).unwrap();
    let saved = scratch.save(&path, &seen, &turned(1)).unwrap();
    let once = std::fs::read(&path).unwrap();
    // One is edited again when the originals are cleared, and one for the first time.
    let begun = scratch.preview(&path).unwrap();
    let first = scratch.preview(&other).unwrap();
    let turned_twice = address(&begun.url, 1000, &turned(2));
    assert_eq!(scratch.load(&turned_twice).status, 200);
    let bytes = photo.len() as u64;
    let usage = scratch.media.originals().unwrap();
    assert_eq!((usage.count, usage.bytes), (1, bytes));
    assert_eq!(scratch.media.clear_originals().unwrap(), usage);
    assert_eq!(scratch.originals(), 0);

    // The same edit must not be made of the picture that has it already.
    assert_eq!(scratch.load(&turned_twice).status, 404);
    let late = scratch.save(&path, &begun, &turned(2));
    assert_eq!(late.err(), Some(ErrorCode::Changed));
    assert_eq!(scratch.undo(saved).err(), Some(ErrorCode::NotFound));
    assert_eq!(std::fs::read(&path).unwrap(), once);
    // The picture itself is still shown.
    assert_eq!(scratch.load(&begun.url).body, once);

    let again = scratch.preview(&path).unwrap();
    assert!(again.edited.is_none());
    assert_ne!((&again.version, &again.url), (&begun.version, &begun.url));
    let plain = scratch.load(&address(&again.url, 1000, &ImageEdit::default()));
    assert_eq!(bitmap(&plain).0, 600);
    assert_eq!(scratch.load(&turned_twice).status, 404);
    scratch.save(&path, &again, &turned(1)).unwrap();
    scratch.restore(&path, false).unwrap();
    assert_eq!(std::fs::read(&path).unwrap(), once);
    // An edit that did not begin from an original goes on.
    scratch.save(&other, &first, &gray()).unwrap();
}

#[test]
fn an_original_goes_with_a_picture_that_is_deleted_for_good() {
    let scratch = Scratch::new("purged");
    let photo = sample("photo.jpg").unwrap();
    for (name, kind, left) in [
        ("recycled.jpg", OperationKind::Recycle, 1),
        ("deleted.jpg", OperationKind::DeletePermanently, 1),
    ] {
        // Another original for each.
        let contents = [&photo[..], name.as_bytes()].concat();
        let path = scratch.write(name, &contents).unwrap();
        let seen = scratch.preview(&path).unwrap();
        scratch.save(&path, &seen, &gray()).unwrap();
        std::fs::remove_file(&path).unwrap();
        let before = scratch.originals();
        scratch.removed(&path, kind);
        // It happens on a thread of its own.
        let end = Instant::now() + Duration::from_secs(10);
        while scratch.originals() == before && before > left && Instant::now() < end {
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(scratch.originals(), left, "{name}");
    }
}

#[test]
fn a_file_of_photoshop_is_edited_as_a_copy() {
    let scratch = Scratch::new("layers");
    let contents = sample("layers.psd").unwrap();
    let path = scratch.write("a.psd", &contents).unwrap();
    let seen = scratch.preview(&path).unwrap();
    assert!(!seen.replaceable);
    let shown = scratch.load(&address(&seen.url, 1000, &turned(1)));
    let (width, height, _) = bitmap(&shown);
    let size = (height.unsigned_abs(), width.unsigned_abs());
    assert_eq!(size, seen.size);
    let refused = scratch.save(&path, &seen, &turned(1));
    assert_eq!(refused.err(), Some(ErrorCode::Unsupported));
    assert_eq!(std::fs::read(&path).unwrap(), contents);
    let change = EditChange::Replace { edit: turned(1) };
    let task = scratch.apply(&[&path], change, SaveMode::Copy { format: None });
    let task = scratch.ended(task).unwrap();
    let copy = scratch.results(task).unwrap().items.remove(0).paths;
    assert_eq!(copy, [path_text(path.with_extension("jpg"))]);
    let (width, height) = scratch.preview(Path::new(&copy[0])).unwrap().size;
    assert_eq!((height, width), seen.size);
}

/// Contents that hold up the separate process or end it, which only its stand-in knows.
#[cfg(not(windows))]
mod trouble {
    use super::*;
    use gf_contracts::media::{CancelEdit, CancelPreview, PreviewRequest};

    fn with_end(end: &str) -> Vec<u8> {
        [&sample("photo.jpg").unwrap_or_default()[..], end.as_bytes()].concat()
    }

    #[test]
    fn a_picture_that_ends_the_process_stays_as_it_is() {
        let scratch = Scratch::new("crash");
        let contents = with_end("gf-test:crash");
        let bad = scratch.write("bad.jpg", &contents).unwrap();
        let good = sample("photo.jpg").unwrap();
        let good = scratch.write("good.jpg", &good).unwrap();
        let task = scratch.apply(&[&bad, &good], turn(), SaveMode::Replace);
        let task = task.unwrap();
        assert_eq!(scratch.failed(task), 1);
        let results = scratch.results(task).unwrap();
        let error = results.items[0].error.clone().unwrap();
        assert_eq!(error.code, ErrorCode::Corrupt);
        assert_eq!(std::fs::read(&bad).unwrap(), contents);
        let files = std::fs::read_dir(scratch.folder.join("files")).unwrap();
        assert_eq!(files.count(), 2);
    }

    #[test]
    fn cancelling_needs_no_patience() {
        let scratch = Scratch::new("cancelled");
        let contents = with_end("gf-test:slow");
        let slow = scratch.write("slow.jpg", &contents).unwrap();
        let context = scratch.runtime.context().for_window(WINDOW);
        let task = scratch.apply(&[&slow], turn(), SaveMode::Replace).unwrap();
        std::thread::sleep(Duration::from_millis(300));
        let begun = Instant::now();
        context.call::<CancelEdit>(task).unwrap();
        assert_eq!(scratch.failed(task), 1);
        assert!(begun.elapsed() < Duration::from_millis(200));
        assert_eq!(std::fs::read(&slow).unwrap(), contents);

        // A request for the histogram, too.
        let request = number();
        let answered = std::thread::scope(|scope| {
            let ask = scope.spawn(|| {
                let asked = context.call::<GetHistogram>(HistogramParams {
                    item: item(&slow),
                    edit: None,
                    request,
                });
                (asked.map(drop), Instant::now())
            });
            std::thread::sleep(Duration::from_millis(300));
            let begun = Instant::now();
            context
                .call::<CancelPreview>(PreviewRequest { request })
                .unwrap();
            let (result, ended) = ask.join().unwrap();
            assert_eq!(result.unwrap_err().code, ErrorCode::Cancelled);
            ended - begun
        });
        assert!(answered < Duration::from_millis(200), "{answered:?}");
    }

    #[test]
    fn only_the_latest_state_of_a_slider_is_made() {
        let scratch = Scratch::new("slider");
        let contents = with_end("gf-test:slow");
        let slow = scratch.write("slow.jpg", &contents).unwrap();
        let url = scratch.url(&slow);
        let exposed = |exposure| {
            let edit = ImageEdit {
                adjust: Adjustments {
                    exposure,
                    ..Adjustments::default()
                },
                ..ImageEdit::default()
            };
            address(&url, 1000, &edit)
        };
        let first = scratch.begin(&exposed(0.1));
        std::thread::sleep(Duration::from_millis(300));
        // They come while the first one is decoded.
        let small = scratch.begin(&address(&url, 100, &gray()));
        let mut waiting = vec![];
        for step in 2..6 {
            waiting.push(scratch.begin(&exposed(step as f32 / 10.0)));
            std::thread::sleep(Duration::from_millis(20));
        }
        let status = |answer: &Receiver<Resource>| {
            let answer = answer.recv_timeout(PATIENCE);
            answer.map_or(0, |answer| answer.status)
        };
        let last = waiting.pop().unwrap();
        for replaced in &waiting {
            assert_eq!(status(replaced), 404);
        }
        // What has begun is finished, and thumbnails replace nothing.
        assert_eq!([&first, &small, &last].map(status), [200; 3]);
    }
}
