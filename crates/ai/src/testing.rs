//! A model that answers as told, and the modules that tasks ask, with files in a folder of the
//! test.

use crate::asking;
use crate::job::Job;
use crate::model::{Answer, Model, Part, Prompt};
use crate::schema;
use crate::searches::Searches;
use gf_access::Folders;
use gf_contracts::ai::{AiUpdate, ReadCategory};
use gf_contracts::browse::{GetLocations, Locations};
use gf_contracts::library::{
    Favorite, Favorites, GetFavorites, GetFrequent, GetTags, RecentItem, RecentItems, Tag,
    TagColor, TagList,
};
use gf_contracts::media::{
    CancelExtraction, ExtractText, ExtractedText, GetPicture, GetPreview, GetProperties, Paragraph,
    Picture, Preview, Properties, Property, PropertyValue, Sheet, TAKEN,
};
use gf_contracts::ops::{Start, StartOperation, TaskParams};
use gf_contracts::path::{path_from_text, path_text};
use gf_contracts::search::{
    CancelSearch, Excerpt, GetIndexStatus, IndexStatus, MatchMethod, QueryId, Search,
    SearchFilters, SearchHit, SearchParams, SearchResults, SearchScope,
};
use gf_contracts::{Empty, ErrorCode, FileKind, ItemRef, TaskId};
use gf_runtime::{
    Builder, CancelToken, Context, Module, Result, Runtime, Sink, WindowId, WindowTask,
};
use serde_json::Value;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub const CONTENTS: ReadCategory = ReadCategory::Contents;
pub const IMAGES: ReadCategory = ReadCategory::Images;
pub const NAMES: ReadCategory = ReadCategory::Names;

/// What reached the model.
#[derive(Debug, Clone)]
pub struct Asked {
    pub system: String,
    pub text: String,
    pub pictures: usize,
}

type Script = Box<dyn Fn(&Asked) -> Result<Value> + Send + Sync>;

pub struct FakeModel {
    script: Script,
    pub asked: Mutex<Vec<Asked>>,
    pub room: usize,
    pub parallel: usize,
    /// Answers only to a cancellation.
    pub hangs: bool,
}

/// An answer that did not fit.
pub const CUT: &str = "cut";

impl Model for FakeModel {
    fn name(&self) -> &str {
        "fake"
    }

    fn room(&self) -> usize {
        self.room
    }

    fn parallel(&self) -> usize {
        self.parallel
    }

    fn ask(
        &self,
        prompt: &Prompt,
        cancel: &CancelToken,
        written: &mut dyn FnMut(&str),
    ) -> Result<Answer> {
        let mut asked = Asked {
            system: prompt.system.clone(),
            text: String::new(),
            pictures: 0,
        };
        for part in &prompt.parts {
            match part {
                Part::Text(text) => asked.text.push_str(text),
                Part::Picture(_) => asked.pictures += 1,
            }
        }
        self.asked.lock().unwrap().push(asked.clone());
        if self.hangs {
            loop {
                cancel.check()?;
                std::thread::sleep(Duration::from_millis(5));
            }
        }
        let text = match (self.script)(&asked)? {
            Value::String(text) => text,
            answer => answer.to_string(),
        };
        if text == CUT {
            return Ok(Answer { text, cut: true });
        }
        if let Some(schema) = &prompt.schema {
            schema::read(&text, schema).map_err(|_| ErrorCode::Internal)?;
            written(&text);
        } else {
            for piece in text.split_inclusive(' ') {
                written(piece);
            }
        }
        Ok(Answer { text, cut: false })
    }
}

#[derive(Default)]
pub struct Files {
    texts: Mutex<HashMap<String, Vec<Paragraph>>>,
    sheets: Mutex<HashMap<String, Vec<Sheet>>>,
    tagged: Mutex<HashMap<String, Vec<String>>>,
    all: Mutex<Vec<String>>,
    pub searches: Mutex<Vec<SearchParams>>,
    pub cancelled: Mutex<Vec<QueryId>>,
    pub follows: Mutex<Follows>,
    /// Every request to a module takes a minute.
    pub slow: AtomicBool,
    /// Files whose text or picture was asked for.
    pub read: Mutex<Vec<String>>,
    pub excluded: Mutex<Vec<String>>,
    pub favorites: Mutex<Vec<String>>,
    pub frequent: Mutex<Vec<String>>,
    pub started: Mutex<Vec<StartOperation>>,
    /// Why `ops` does not start the next operation.
    pub refusal: Mutex<Option<ErrorCode>>,
}

/// When the results of a search arrive.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum Follows {
    /// With the answer.
    #[default]
    Nothing,
    /// Soon after an answer without results.
    Later,
    /// Even before that answer.
    Overtaking,
    Never,
}

impl Files {
    fn delay(&self) {
        if self.slow.load(Ordering::Relaxed) {
            std::thread::sleep(Duration::from_secs(60));
        }
    }

    fn text(&self, path: &str) -> Option<String> {
        let texts = self.texts.lock().unwrap();
        let paragraphs = texts.get(path)?.iter().map(|p| &*p.text);
        Some(paragraphs.collect::<Vec<_>>().join("\n"))
    }

    fn search(&self, params: SearchParams) -> SearchResults {
        self.searches.lock().unwrap().push(params.clone());
        self.delay();
        let filters = &params.filters;
        let shown = |filters: &SearchFilters| SearchFilters {
            show_hidden: false,
            show_protected: false,
            ..filters.clone()
        };
        // As the contract says; whether hidden items are shown does not count.
        let nothing = format!("{:?}", SearchFilters::default());
        let asks = !params.text.trim().is_empty() || format!("{:?}", shown(filters)) != nothing;
        let mut hits = vec![];
        for path in self.all.lock().unwrap().iter() {
            let on_disk = path_from_text(path);
            let extension = on_disk.extension().unwrap_or_default().to_string_lossy();
            let kind = FileKind::of_extension(&extension);
            let name = on_disk.file_name().unwrap().to_string_lossy();
            let excerpt = (params.scope == SearchScope::Contents)
                .then(|| self.text(path))
                .flatten()
                .filter(|text| text.contains(&params.text));
            let found = match params.scope {
                SearchScope::Names => name.contains(&params.text),
                SearchScope::Contents => excerpt.is_some(),
            };
            let has = |tag: &String| {
                let tagged = self.tagged.lock().unwrap();
                tagged.get(tag).is_some_and(|paths| paths.contains(path))
            };
            let fits = (filters.kinds.is_empty() || filters.kinds.contains(&kind))
                && !filters.without_tags.iter().any(has)
                && filters.within.as_ref().is_none_or(|w| path.starts_with(w));
            if asks && found && fits {
                hits.push(SearchHit {
                    path: path.clone(),
                    name: name.into_owned(),
                    kind,
                    size: Some(1.0),
                    modified_ms: Some(0),
                    method: MatchMethod::Substring,
                    highlights: vec![],
                    excerpt: excerpt.map(|text| Excerpt {
                        text,
                        highlights: vec![],
                        page: Some(2),
                    }),
                });
            }
        }
        SearchResults {
            id: params.id,
            total: hits.len() as u32,
            hits,
            elapsed_ms: 0.0,
            more: false,
            incomplete: false,
            reading: None,
            skipped: 0,
            error: None,
            ignored: vec![],
        }
    }
}

/// All modules that a task asks.
pub struct Others(pub Arc<Files>);

impl Module for Others {
    fn name(&self) -> &'static str {
        "others"
    }

    fn register(self: Arc<Self>, builder: &mut Builder) {
        let path = |item: &ItemRef| match item {
            ItemRef::Path { path } => path.clone(),
            ItemRef::Entry { .. } => unreachable!(),
        };
        self.0.clone().find(builder);
        let files = self.0.clone();
        builder.command::<ExtractText>(move |_, params| {
            let path = path(&params.item);
            files.read.lock().unwrap().push(path.clone());
            files.delay();
            let paragraphs = files.texts.lock().unwrap().get(&path).cloned();
            Ok(ExtractedText {
                paragraphs: paragraphs.ok_or(ErrorCode::Unsupported)?,
                truncated: false,
            })
        });
        builder.command::<CancelExtraction>(|_, _| Ok(Empty {}));
        let files = self.0.clone();
        builder.command::<GetPicture>(move |_, params| {
            files.read.lock().unwrap().push(path(&params.item));
            Ok(Picture {
                mime: "image/png".into(),
                data: "AAAA".into(),
            })
        });
        let files = self.0.clone();
        builder.command::<GetPreview>(move |_, params| {
            let sheets = files.sheets.lock().unwrap();
            let sheets = sheets.get(&path(&params.item)).cloned();
            Ok(sheets.map_or(Preview::None, |sheets| Preview::Sheet { sheets }))
        });
        builder.command::<GetProperties>(|_, _| {
            Ok(Properties {
                items: vec![Property {
                    key: TAKEN.into(),
                    // 2026-10-18, noon
                    value: PropertyValue::Time(1_792_324_800_000),
                }],
            })
        });
        let files = self.0.clone();
        builder.command::<Start>(move |_, operation| {
            if let Some(refusal) = files.refusal.lock().unwrap().take() {
                return Err(refusal.into());
            }
            let mut started = files.started.lock().unwrap();
            started.push(operation);
            let task = TaskId(started.len() as u32);
            Ok(TaskParams { task })
        });
    }
}

impl Files {
    /// Commands of `search`, `library` and `browse`.
    fn find(self: Arc<Self>, builder: &mut Builder) {
        let files = self.clone();
        builder.command::<Search>(move |ctx, params| {
            let all = files.search(params);
            let first = SearchResults {
                hits: vec![],
                more: true,
                ..all.clone()
            };
            match *files.follows.lock().unwrap() {
                Follows::Nothing => return Ok(all),
                Follows::Overtaking => ctx.emit_to_window(all),
                Follows::Never => {}
                Follows::Later => {
                    let ctx = ctx.clone();
                    std::thread::spawn(move || {
                        std::thread::sleep(Duration::from_millis(20));
                        // Of an earlier query, which no longer counts.
                        let mut late = all.clone();
                        late.id.number += 1;
                        late.hits.clear();
                        ctx.emit_to_window(late);
                        ctx.emit_to_window(all);
                    });
                }
            }
            Ok(first)
        });
        let files = self.clone();
        builder.command::<CancelSearch>(move |_, id| {
            files.cancelled.lock().unwrap().push(id);
            Ok(Empty {})
        });
        let files = self.clone();
        builder.command::<GetIndexStatus>(move |_, _| {
            Ok(IndexStatus {
                locations: vec![],
                excluded: files.excluded.lock().unwrap().clone(),
                pending_contents: 0,
                paused: false,
                disk_bytes: 0.0,
            })
        });
        builder.command::<GetTags>(|_, _| {
            let tag = |id: &str, name: &str| Tag {
                id: id.into(),
                name: name.into(),
                color: TagColor::Blue,
                sidebar: true,
            };
            let tags = vec![tag("t1", "已归档"), tag("t2", "Important")];
            Ok(TagList { tags })
        });
        let files = self.clone();
        builder.command::<GetFavorites>(move |_, _| {
            let paths = files.favorites.lock().unwrap().clone();
            let items = paths.into_iter().map(|path| Favorite {
                path,
                folder: Some(true),
            });
            let items = items.collect();
            Ok(Favorites { items })
        });
        builder.command::<GetFrequent>(move |_, _| {
            let frequent = self.frequent.lock().unwrap();
            let items = frequent.iter().map(|path| RecentItem {
                path: path.clone(),
                folder: true,
                kind: FileKind::Folder,
                opened_ms: 0,
            });
            let items: Vec<_> = items.collect();
            let total = items.len() as u32;
            Ok(RecentItems { items, total })
        });
        builder.command::<GetLocations>(|_, _| Ok(Locations { items: vec![] }));
    }
}

struct Listener(Arc<Searches>);

impl Module for Listener {
    fn name(&self) -> &'static str {
        "ai"
    }

    fn register(self: Arc<Self>, builder: &mut Builder) {
        self.0.listen(builder);
    }
}

struct Nowhere;

impl Sink for Nowhere {
    fn event(&self, _: Option<WindowId>, _: &'static str, _: Value) {}
    fn frame(&self, _: WindowId, _: Vec<u8>) {}
    fn run(&self, _: WindowId, _: WindowTask) {}
}

pub struct World {
    pub folder: PathBuf,
    pub files: Arc<Files>,
    pub model: FakeModel,
    pub cancel: CancelToken,
    pub language: &'static str,
    searches: Arc<Searches>,
    runtime: Runtime,
}

impl Drop for World {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.folder);
    }
}

/// A new folder, without the links behind which temporary folders can be.
pub fn scratch() -> PathBuf {
    let folder = std::env::temp_dir().join(format!("gf-ai-{}", asking::random()));
    std::fs::create_dir_all(&folder).unwrap();
    gf_access::real(&folder).unwrap()
}

impl World {
    pub fn new<V: Into<Value>>(script: impl Fn(&Asked) -> V + Send + Sync + 'static) -> Self {
        Self::failing(move |asked| Ok(script(asked).into()))
    }

    /// With a model that can fail.
    pub fn failing(script: impl Fn(&Asked) -> Result<Value> + Send + Sync + 'static) -> Self {
        let files = Arc::new(Files::default());
        let searches = Arc::new(Searches::default());
        let builder = Builder::new()
            .module(Others(files.clone()))
            .module(Listener(searches.clone()));
        Self {
            folder: scratch(),
            files,
            searches,
            model: FakeModel {
                script: Box::new(script),
                asked: Mutex::default(),
                room: 100_000,
                parallel: 1,
                hangs: false,
            },
            cancel: CancelToken::new(),
            language: "zh-CN",
            runtime: builder.build(Arc::new(Nowhere)),
        }
    }

    pub fn ctx(&self) -> &Context {
        self.runtime.context()
    }

    pub fn exclude(&self, name: &str) {
        let path = self.path(name);
        self.files.excluded.lock().unwrap().push(path);
    }

    /// A file without readable text.
    pub fn file(&self, name: &str) -> ItemRef {
        let path = self.folder.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, "x").unwrap();
        let path = path_text(&path);
        self.files.all.lock().unwrap().push(path.clone());
        ItemRef::Path { path }
    }

    pub fn document(&self, name: &str, paragraphs: &[(&str, Option<u32>)]) -> ItemRef {
        let item = self.file(name);
        let paragraph = |&(text, page): &(&str, _)| Paragraph {
            text: text.to_owned(),
            page,
        };
        let paragraphs = paragraphs.iter().map(paragraph).collect();
        let mut texts = self.files.texts.lock().unwrap();
        texts.insert(self.path(name), paragraphs);
        item
    }

    pub fn workbook(&self, name: &str, rows: &[&[&str]]) -> ItemRef {
        let item = self.file(name);
        let sheet = Sheet {
            name: "Sheet1".into(),
            rows: rows
                .iter()
                .map(|row| row.iter().map(|cell| (*cell).to_owned()).collect())
                .collect(),
            truncated: true,
        };
        let mut sheets = self.files.sheets.lock().unwrap();
        sheets.insert(self.path(name), vec![sheet]);
        item
    }

    pub fn tag(&self, name: &str, tag: &str) {
        let mut tagged = self.files.tagged.lock().unwrap();
        tagged.entry(tag.into()).or_default().push(self.path(name));
    }

    pub fn path(&self, name: &str) -> String {
        path_text(self.folder.join(name))
    }

    /// The result, and everything that was reported.
    pub fn run<T>(
        &self,
        allowed: &[ReadCategory],
        task: impl FnOnce(&Job) -> Result<T>,
    ) -> (Result<T>, Vec<AiUpdate>) {
        let reports = Mutex::new(vec![]);
        let report = |update| reports.lock().unwrap().push(update);
        let job = Job {
            ctx: self.ctx(),
            report: &report,
            model: &self.model,
            task: &self.cancel,
            cancel: &self.cancel,
            allowed: allowed.to_vec(),
            language: self.language.into(),
            closed: Folders::closed(self.ctx()).unwrap(),
            blind: Arc::default(),
            searches: &self.searches,
        };
        let result = task(&job);
        (result, reports.into_inner().unwrap())
    }

    /// Everything that the model saw.
    pub fn seen(&self) -> String {
        let asked = self.model.asked.lock().unwrap();
        let all = asked.iter().map(|asked| format!("{asked:?}"));
        all.collect()
    }

    /// Cancels the task while it waits, and checks that it ends soon and says why.
    pub fn assert_cancels(&self, task: impl FnOnce(&Job) -> Result<bool>) {
        let (result, late) = std::thread::scope(|scope| {
            let cancelled = scope.spawn(|| {
                std::thread::sleep(Duration::from_millis(150));
                self.cancel.cancel();
                Instant::now()
            });
            let (result, _) = self.run(&[NAMES, CONTENTS, IMAGES], task);
            let ended = Instant::now();
            (result, ended.duration_since(cancelled.join().unwrap()))
        });
        assert_eq!(result.unwrap_err().code, ErrorCode::Cancelled);
        assert!(late < Duration::from_millis(200), "{late:?}");
    }
}

/// The data of a prompt in JSON, by its label.
pub fn data(asked: &Asked, label: &str) -> Value {
    let (_, from) = asked.text.split_once(&format!("<{label} ")).unwrap();
    let (_, from) = from.split_once('\n').unwrap();
    let (data, _) = from.split_once(&format!("\n</{label} ")).unwrap();
    serde_json::from_str(data).unwrap()
}
