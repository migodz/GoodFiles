//! A model that answers as told, and the modules that tasks ask, with files in a folder of the
//! test.

use crate::job::Job;
use crate::model::{Answer, Model, Part, Prompt};
use crate::schema;
use gf_access::Closed;
use gf_contracts::ai::{AiUpdate, ReadCategory};
use gf_contracts::library::{FindTagged, GetTags, ItemRecord, ItemRecords, Tag, TagColor, TagList};
use gf_contracts::media::{
    CancelExtraction, ExtractText, ExtractedText, GetPicture, GetPreview, Paragraph, Picture,
    Preview, Sheet,
};
use gf_contracts::path::{path_from_text, path_text};
use gf_contracts::search::{
    CancelSearch, Excerpt, MatchMethod, QueryId, Search, SearchHit, SearchParams, SearchResults,
    SearchScope,
};
use gf_contracts::{Empty, ErrorCode, FileKind, ItemRef};
use gf_runtime::{Builder, CancelToken, Module, Result, Runtime, Sink, WindowId, WindowTask};
use serde_json::Value;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering};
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

type Script = Box<dyn Fn(&Asked) -> Value + Send + Sync>;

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
        let text = match (self.script)(&asked) {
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
    /// So many answers say that more follow.
    pub unfinished: AtomicUsize,
    /// Every request to a module takes a minute.
    pub slow: AtomicBool,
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
            let fits = (filters.kinds.is_empty() || filters.kinds.contains(&kind))
                && filters.within.as_ref().is_none_or(|w| path.starts_with(w));
            if found && fits {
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
        let more = self.unfinished.load(Ordering::Relaxed) > 0;
        if more {
            self.unfinished.fetch_sub(1, Ordering::Relaxed);
        }
        SearchResults {
            id: params.id,
            total: hits.len() as u32,
            hits: if more { vec![] } else { hits },
            elapsed_ms: 0.0,
            more,
            incomplete: false,
            reading: None,
            skipped: 0,
            error: None,
        }
    }
}

struct Fake(&'static str, Arc<Files>);

impl Module for Fake {
    fn name(&self) -> &'static str {
        self.0
    }

    fn register(self: Arc<Self>, builder: &mut Builder) {
        let files = self.1.clone();
        let path = |item: &ItemRef| match item {
            ItemRef::Path { path } => path.clone(),
            ItemRef::Entry { .. } => unreachable!(),
        };
        match self.0 {
            "search" => {
                let same = files.clone();
                builder.command::<Search>(move |_, params| Ok(files.search(params)));
                builder.command::<CancelSearch>(move |_, id| {
                    same.cancelled.lock().unwrap().push(id);
                    Ok(Empty {})
                });
            }
            "library" => {
                let same = files.clone();
                builder.command::<GetTags>(|_, _| {
                    let tag = |id: &str, name: &str| Tag {
                        id: id.into(),
                        name: name.into(),
                        color: TagColor::Blue,
                    };
                    let tags = vec![tag("t1", "已归档"), tag("t2", "Important")];
                    Ok(TagList { tags })
                });
                builder.command::<FindTagged>(move |_, params| {
                    let tagged = same.tagged.lock().unwrap();
                    let paths = tagged.get(&params.tag).cloned().unwrap_or_default();
                    let record = |path| ItemRecord {
                        path,
                        tags: vec![params.tag.clone()],
                        note: None,
                        view: None,
                    };
                    let items = paths.into_iter().map(record).collect();
                    Ok(ItemRecords { items })
                });
            }
            _ => {
                let (texts, sheets) = (files.clone(), files);
                builder.command::<ExtractText>(move |_, params| {
                    texts.delay();
                    let texts = texts.texts.lock().unwrap();
                    let paragraphs = texts.get(&path(&params.item)).cloned();
                    Ok(ExtractedText {
                        paragraphs: paragraphs.ok_or(ErrorCode::Unsupported)?,
                        truncated: false,
                    })
                });
                builder.command::<CancelExtraction>(|_, _| Ok(Empty {}));
                builder.command::<GetPicture>(|_, _| {
                    Ok(Picture {
                        mime: "image/png".into(),
                        data: "AAAA".into(),
                    })
                });
                builder.command::<GetPreview>(move |_, params| {
                    let sheets = sheets.sheets.lock().unwrap();
                    let sheets = sheets.get(&path(&params.item)).cloned();
                    Ok(sheets.map_or(Preview::None, |sheets| Preview::Sheet { sheets }))
                });
            }
        }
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
    pub closed: Vec<PathBuf>,
    runtime: Runtime,
}

impl Drop for World {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.folder);
    }
}

impl World {
    pub fn new<V: Into<Value>>(script: impl Fn(&Asked) -> V + Send + Sync + 'static) -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let number = NEXT.fetch_add(1, Ordering::Relaxed);
        let name = format!("gf-ai-{}-task-{number}", std::process::id());
        let folder = std::env::temp_dir().join(name);
        std::fs::create_dir_all(&folder).unwrap();
        let files = Arc::new(Files::default());
        let mut builder = Builder::new();
        for name in ["search", "library", "media"] {
            builder = builder.module(Fake(name, files.clone()));
        }
        Self {
            folder: gf_access::real(&folder).unwrap(),
            files,
            model: FakeModel {
                script: Box::new(move |asked| script(asked).into()),
                asked: Mutex::default(),
                room: 100_000,
                parallel: 1,
                hangs: false,
            },
            cancel: CancelToken::new(),
            language: "zh-CN",
            closed: vec![],
            runtime: builder.build(Arc::new(Nowhere)),
        }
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
            ctx: self.runtime.context(),
            report: &report,
            model: &self.model,
            cancel: &self.cancel,
            allowed: allowed.to_vec(),
            language: self.language.into(),
            closed: Closed::new(self.closed.clone()),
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
