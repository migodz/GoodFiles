use super::*;
use gf_contracts::browse::ChineseCollation;
use gf_contracts::library::{ItemRecord, Tag, TagColor, TagList, TaggedItems};
use gf_contracts::search::{
    EstimateParams, IndexLocation, IndexLocations, IndexPause, IndexState, IndexStatus,
    MatchMethod, RebuildParams, SearchFilters, SearchSort,
};
use gf_contracts::{Command, FileKind, ListingId};
use gf_runtime::{EventData, Runtime, Sink, WindowTask};
use std::collections::BTreeMap;
use std::fs;
use std::path::{MAIN_SEPARATOR, MAIN_SEPARATOR_STR};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

const WINDOW: WindowId = WindowId(1);

/// Keeps the events.
#[derive(Default)]
struct Events(Mutex<Vec<(Option<WindowId>, &'static str, EventData)>>);

impl Sink for Events {
    fn event(&self, to: Option<WindowId>, name: &'static str, data: EventData) {
        lock(&self.0).push((to, name, data));
    }
    fn frame(&self, _to: WindowId, _bytes: Vec<u8>) {}
    fn run(&self, _on: WindowId, _task: WindowTask) {}
}

/// One tag with one item.
struct Library(String);

impl Module for Library {
    fn name(&self) -> &'static str {
        "library"
    }

    fn register(self: Arc<Self>, builder: &mut Builder) {
        builder.command::<GetTags>(|_, _| {
            let tag = Tag {
                id: "7".into(),
                name: "重要".into(),
                color: TagColor::Rose,
                sidebar: true,
            };
            Ok(TagList { tags: vec![tag] })
        });
        builder.command::<FindTagged>(move |_, params| {
            let item = ItemRecord {
                path: self.0.clone(),
                ..Default::default()
            };
            let items = if params.tag == "7" {
                vec![item]
            } else {
                vec![]
            };
            Ok(TaggedItems { items, view: None })
        });
    }
}

/// What the user has set.
type Values = Arc<Mutex<BTreeMap<String, serde_json::Value>>>;

struct Settings(Values);

impl Module for Settings {
    fn name(&self) -> &'static str {
        "settings"
    }

    fn register(self: Arc<Self>, builder: &mut Builder) {
        builder.command::<GetSettings>(move |_, _| {
            let values = lock(&self.0).clone();
            Ok(SettingsMap {
                values: values.into_iter().collect(),
            })
        });
    }
}

struct Fixture {
    folder: PathBuf,
    settings: Values,
    runtime: Runtime,
    events: Arc<Events>,
    number: AtomicU32,
}

impl Fixture {
    fn new(files: &[&str]) -> Self {
        static LAST: AtomicU32 = AtomicU32::new(0);
        let number = LAST.fetch_add(1, Ordering::Relaxed);
        let name = format!("gf-search-module-{}-{number}", std::process::id());
        let folder = std::env::temp_dir().join(name);
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(folder.join("files")).unwrap();
        let folder = fs::canonicalize(folder).unwrap();
        let folder = PathBuf::from(folder.to_str().unwrap().trim_start_matches(r"\\?\"));
        let events = Arc::new(Events::default());
        for file in files {
            write(&folder.join("files").join(file), 1);
        }
        let settings = Values::default();
        let runtime = Self::open(&folder, &settings, &events);
        Self {
            folder,
            settings,
            runtime,
            events,
            number: AtomicU32::new(0),
        }
    }

    fn open(folder: &std::path::Path, settings: &Values, events: &Arc<Events>) -> Runtime {
        let times = Times {
            gather: Duration::from_millis(20),
            check: Duration::from_millis(100),
            start: Duration::ZERO,
            ..Times::default()
        };
        let files = folder.join("files");
        let tagged = files.join("项目").join("预算.xlsx");
        Builder::new()
            .module(Search::new(folder.join("data"), times, Vec::new))
            .module(Settings(settings.clone()))
            .module(Library(tagged.to_str().unwrap().to_owned()))
            .build(events.clone())
    }

    fn call<C: Command>(&self, params: C::Params) -> Result<C::Result> {
        self.runtime.context().for_window(WINDOW).call::<C>(params)
    }

    fn path(&self, name: &str) -> String {
        let path = self.folder.join("files");
        match name {
            "" => path_text(path),
            name => path_text(path.join(name)),
        }
    }

    fn index(&self, paths: &[&str], excluded: &[&str]) {
        let all =
            |names: &[&str]| -> Vec<String> { names.iter().map(|name| self.path(name)).collect() };
        let location = |path| IndexLocation {
            path,
            enabled: true,
        };
        self.call::<SetIndexLocations>(IndexLocations {
            locations: all(paths).into_iter().map(location).collect(),
            excluded: all(excluded),
        })
        .unwrap();
        self.wait("index", |status| {
            let mut locations = status.locations.iter();
            locations.all(|location| location.state == IndexState::Ready)
        });
    }

    fn wait(&self, what: &str, done: impl Fn(&IndexStatus) -> bool) -> IndexStatus {
        let began = Instant::now();
        loop {
            let status = self.call::<GetIndexStatus>(Empty {}).unwrap();
            if done(&status) {
                return status;
            }
            assert!(
                began.elapsed() < Duration::from_secs(10),
                "{what}: {status:?}"
            );
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn params(&self, text: &str) -> SearchParams {
        SearchParams {
            id: QueryId {
                session: 1,
                number: self.number.fetch_add(1, Ordering::Relaxed) + 1,
            },
            text: text.to_owned(),
            scope: SearchScope::Names,
            filters: SearchFilters {
                show_hidden: true,
                ..SearchFilters::default()
            },
            sort: SearchSort::Relevance,
            descending: false,
            collation: ChineseCollation::Pinyin,
            offset: 0,
            limit: 200,
        }
    }

    /// The last results of a query.
    fn search(&self, params: SearchParams) -> SearchResults {
        let id = params.id;
        let results = self.call::<SearchCommand>(params).unwrap();
        if !results.more {
            return results;
        }
        let began = Instant::now();
        loop {
            let events = lock(&self.events.0);
            let results = events.iter().filter_map(|(to, name, data)| {
                assert!(*name != "search.resultsChanged" || *to == Some(WINDOW));
                serde_json::from_value::<SearchResults>(data.clone()).ok()
            });
            if let Some(last) = results
                .filter(|found| found.id == id)
                .find(|found| !found.more)
            {
                return last;
            }
            drop(events);
            assert!(began.elapsed() < Duration::from_secs(10));
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn names(&self, text: &str) -> Vec<String> {
        names(&self.search(self.params(text)))
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        self.runtime.stop();
        let _ = fs::remove_dir_all(&self.folder);
    }
}

fn write(path: &std::path::Path, bytes: usize) {
    let path: PathBuf = path
        .to_str()
        .unwrap()
        .split('/')
        .collect::<Vec<_>>()
        .join(MAIN_SEPARATOR_STR)
        .into();
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, vec![b'x'; bytes]).unwrap();
}

fn names(results: &SearchResults) -> Vec<String> {
    assert_eq!(results.total as usize, results.hits.len());
    results.hits.iter().map(|hit| hit.name.clone()).collect()
}

const FILES: [&str; 9] = [
    "项目/报告.docx",
    "项目/年度报告终稿.docx",
    "项目/预算.xlsx",
    "项目/草稿/报告草稿.docx",
    "图片/封面 01.png",
    "图片/封面 02.jpg",
    "AppData/报告.log",
    "report final.pdf",
    "音乐/重庆.mp3",
];

#[test]
fn names_are_found_in_every_way_and_the_best_come_first() {
    let fixture = Fixture::new(&FILES);
    fixture.index(&[""], &[]);
    let baogao = [
        "报告.docx",
        "报告草稿.docx",
        "年度报告终稿.docx",
        "报告.log",
    ];
    for text in ["报告", "baogao", "bg", "baog", "報告"] {
        assert_eq!(fixture.names(text), baogao, "{text}");
    }
    assert_eq!(fixture.names("chongqing"), ["重庆.mp3"]);
    // Mistakes, after everything else.
    assert_eq!(fixture.names("reprot"), ["report final.pdf"]);
    assert_eq!(fixture.names("nothing like this"), [""; 0]);
    assert_eq!(fixture.names(""), [""; 0]);

    let results = fixture.search(fixture.params("bg"));
    let hit = &results.hits[0];
    assert_eq!(
        hit.path,
        fixture.path(&format!("项目{MAIN_SEPARATOR}报告.docx"))
    );
    assert_eq!((hit.kind, hit.size), (FileKind::Document, Some(1.0)));
    assert_eq!(hit.method, MatchMethod::PinyinInitials);
    assert_eq!((hit.highlights[0].start, hit.highlights[0].end), (0, 2));
    assert!(!results.incomplete && results.error.is_none() && results.reading.is_none());
}

#[test]
fn conditions_narrow_a_search() {
    let fixture = Fixture::new(&FILES);
    write(&fixture.folder.join("files").join("图片/大图.png"), 3000);
    fixture.index(&[""], &[]);
    for (text, expected) in [
        (
            "报告 ext:docx NOT 草稿",
            &["报告.docx", "年度报告终稿.docx"][..],
        ),
        ("\"报告终稿\"", &["年度报告终稿.docx"]),
        ("\"bg\"", &[]),
        ("封面*.png", &["封面 01.png"]),
        ("kind:picture size:>2KB", &["大图.png"]),
        ("ext:mp3 OR ext:xlsx", &["重庆.mp3", "预算.xlsx"]),
        ("报告 in:草稿", &["报告草稿.docx"]),
        ("tag:重要", &["预算.xlsx"]),
        ("tag:重", &["预算.xlsx"]),
        ("tag:重,无", &["预算.xlsx"]),
        ("tag:要", &[]),
        ("tag:无", &[]),
        ("report date:today", &["report final.pdf"]),
        ("report date:<2020", &[]),
        ("kind:folder 图片", &["图片"]),
    ] {
        let mut found = fixture.names(text);
        let mut expected = expected.to_vec();
        found.sort();
        expected.sort_unstable();
        assert_eq!(found, expected, "{text}");
    }
    let filtered = |change: &dyn Fn(&mut SearchFilters)| {
        let mut params = fixture.params("");
        change(&mut params.filters);
        params.sort = SearchSort::Name;
        names(&fixture.search(params))
    };
    let today = clock::start(clock::today());
    assert_eq!(filtered(&|f| f.kinds = vec![FileKind::Audio]), ["重庆.mp3"]);
    assert_eq!(
        filtered(&|f| f.extensions = vec![".PDF".into()]),
        ["report final.pdf"]
    );
    assert_eq!(filtered(&|f| f.tags = vec!["7".into()]), ["预算.xlsx"]);
    assert_eq!(filtered(&|f| f.min_bytes = Some(2999.5)), ["大图.png"]);
    assert_eq!(filtered(&|f| f.max_bytes = Some(0.0)), [""; 0]);
    assert_eq!(filtered(&|f| f.modified_before_ms = Some(today)), [""; 0]);
    let after = |f: &mut SearchFilters| {
        f.modified_after_ms = Some(today);
        f.within = Some(fixture.path("音乐"));
    };
    assert_eq!(filtered(&after), ["重庆.mp3"]);
}

#[test]
fn results_are_sorted_and_come_in_parts() {
    let files: Vec<String> = (0..300).map(|number| format!("{number:03}.txt")).collect();
    let files: Vec<&str> = files.iter().map(String::as_str).collect();
    let fixture = Fixture::new(&files);
    write(&fixture.folder.join("files").join("large.txt"), 50);
    fixture.index(&[""], &[]);
    let part = |sort, descending, offset, limit| {
        let mut params = fixture.params("txt");
        (params.sort, params.descending) = (sort, descending);
        (params.offset, params.limit) = (offset, limit);
        let results = fixture.search(params);
        assert_eq!(results.total, 301);
        let hits = results.hits.into_iter();
        hits.map(|hit| hit.name).collect::<Vec<_>>()
    };
    assert_eq!(part(SearchSort::Name, false, 0, 2), ["000.txt", "001.txt"]);
    assert_eq!(part(SearchSort::Name, true, 1, 2), ["299.txt", "298.txt"]);
    assert_eq!(part(SearchSort::Size, true, 0, 2), ["large.txt", "000.txt"]);
    assert_eq!(
        part(SearchSort::Size, false, 299, 9),
        ["299.txt", "large.txt"]
    );
    assert_eq!(part(SearchSort::Name, false, 400, 9), [""; 0]);
    // Not more than the contract says, and no hit twice.
    let mut all = part(SearchSort::Relevance, false, 0, 1000);
    assert_eq!(all.len(), 200);
    all.extend(part(SearchSort::Relevance, false, 200, 200));
    all.sort();
    all.dedup();
    assert_eq!(all.len(), 301);
}

#[test]
fn a_folder_outside_the_index_is_read_while_it_is_searched() {
    let fixture = Fixture::new(&FILES);
    fixture.index(&["音乐"], &["图片"]);
    assert_eq!(fixture.names("报告"), [""; 0]);
    let within = |text: &str, folder: &str| {
        let mut params = fixture.params(text);
        params.filters.within = Some(fixture.path(folder));
        fixture.search(params)
    };
    let project = ["报告.docx", "报告草稿.docx", "年度报告终稿.docx"];
    assert_eq!(names(&within("bg", "项目")), project);
    assert_eq!(names(&within("bapgao", "项目")).len(), 3);
    // Named in the text.
    let folder = fixture.path("项目");
    assert_eq!(fixture.names(&format!("bg in:\"{folder}\"")), project);
    // What the user excluded stays out, also as a part of another folder.
    assert_eq!(names(&within("fengmian", "图片")), [""; 0]);
    assert_eq!(names(&within("fengmian", "")), [""; 0]);
    assert_eq!(names(&within("chongqing", "")), ["重庆.mp3"]);
    let missing = within("报告", "没有");
    assert_eq!(missing.error.unwrap().code, ErrorCode::NotFound);
}

#[test]
fn a_later_query_replaces_an_earlier_one() {
    let fixture = Fixture::new(&FILES);
    fixture.index(&[""], &[]);
    let (first, second) = (fixture.params("bg"), fixture.params("bg"));
    let id = second.id;
    assert_eq!(fixture.search(second).total, 4);
    let code = |params| fixture.call::<SearchCommand>(params).unwrap_err().code;
    assert_eq!(code(first), ErrorCode::Cancelled);
    // Another place, and another window, have their own numbers.
    let mut other = fixture.params("bg");
    other.id = QueryId {
        session: 2,
        number: 1,
    };
    assert_eq!(fixture.search(other).total, 4);

    // Cancelled before it arrives.
    let later = fixture.params("bg");
    fixture.call::<CancelSearch>(later.id).unwrap();
    assert_eq!(code(later), ErrorCode::Cancelled);
    // An old number ends nothing.
    fixture.call::<CancelSearch>(id).unwrap();
    assert_eq!(fixture.search(fixture.params("bg")).total, 4);
    let mut contents = fixture.params("bg");
    contents.scope = SearchScope::Contents;
    assert_eq!(code(contents), ErrorCode::Unavailable);
}

#[test]
fn the_user_chooses_what_is_indexed_and_it_is_remembered() {
    let mut fixture = Fixture::new(&FILES);
    // One below another, one twice, and one with a separator at the end.
    let project = format!("项目{MAIN_SEPARATOR}");
    fixture.index(
        &[
            "项目",
            &project,
            "项目/草稿".replace('/', MAIN_SEPARATOR_STR).as_str(),
            "图片",
        ],
        &[],
    );
    assert_eq!(fixture.names("报告").len(), 3);
    let status = fixture.call::<GetIndexStatus>(Empty {}).unwrap();
    let locations = status.locations.iter();
    let items = locations.map(|location| (location.items, location.part_of.is_some()));
    let items: Vec<_> = items.collect();
    assert_eq!(items, [(5, false), (0, true), (2, false)]);
    assert!(status.disk_bytes > 0.0 && status.locations.iter().all(|l| l.enabled));

    fixture
        .call::<PauseIndexing>(IndexPause { paused: true })
        .unwrap();
    fixture.runtime.stop();
    fixture.runtime = Fixture::open(&fixture.folder, &fixture.settings, &fixture.events);
    let status = fixture.wait("restart", |status| {
        let mut locations = status.locations.iter();
        locations.clone().count() == 3 && locations.all(|l| l.state == IndexState::Ready)
    });
    assert!(status.paused);
    // Nothing is read, but what is known is found.
    assert_eq!(fixture.names("报告").len(), 3);
    write(&fixture.folder.join("files").join("项目/报告 2.docx"), 1);
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!(fixture.names("报告").len(), 3);
    fixture
        .call::<RebuildIndex>(RebuildParams { paths: vec![] })
        .unwrap();
    let status = fixture.wait("rebuild", |status| status.locations[0].items == 6);
    assert!(!status.paused);

    // At once, also while folders are read again.
    fixture.index(
        &["项目"],
        &["项目/草稿".replace('/', MAIN_SEPARATOR_STR).as_str()],
    );
    assert!(!fixture.names("报告").contains(&"报告草稿.docx".to_owned()));
    assert_eq!(fixture.names("封面"), [""; 0]);
    let files = fs::read_dir(fixture.folder.join("data").join("index")).unwrap();
    let files = files.map(|file| file.unwrap().path());
    let names = files.filter(|file| file.extension().is_some_and(|name| name == "names"));
    assert_eq!(names.count(), 1);
}

#[test]
fn short_lists_are_matched() {
    let fixture = Fixture::new(&[]);
    let candidates = ["新建文件夹", "New window", "重命名", "New folder"];
    let find = |text: &str| {
        let params = MatchTexts {
            text: text.into(),
            candidates: candidates.map(String::from).to_vec(),
        };
        let found = fixture.call::<MatchTextList>(params).unwrap();
        assert!(
            found
                .matches
                .iter()
                .all(|found| !found.highlights.is_empty())
        );
        let matches = found.matches.iter();
        matches
            .map(|found| candidates[found.candidate as usize])
            .collect::<Vec<_>>()
    };
    assert_eq!(find("wjj"), ["新建文件夹"]);
    assert_eq!(find("chongmm"), ["重命名"]);
    assert_eq!(find("new fodler"), ["New folder"]);
    assert_eq!(find("new"), ["New window", "New folder"]);
    assert_eq!(find(""), [""; 0]);
}

/// The time of a file is kept in seconds.
#[test]
fn hits_have_the_time_of_the_file() {
    let fixture = Fixture::new(&["a.txt"]);
    fixture.index(&[""], &[]);
    let hit = fixture.search(fixture.params("a.txt")).hits.remove(0);
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
    let apart = now.as_millis() as i64 - hit.modified_ms.unwrap();
    assert!((0..60_000).contains(&apart), "{apart}");
}

fn slashes(path: &str) -> String {
    path.replace('/', MAIN_SEPARATOR_STR)
}

#[test]
fn filters_leave_items_out() {
    let fixture = Fixture::new(&[
        "工作/报告.txt",
        "工作/草稿/报告.txt",
        "归档/报告.txt",
        "项目/预算.xlsx",
        ".git/报告.txt",
        "归档/.隐藏/报告.txt",
        "归档/.隐藏/深/报告.txt",
    ]);
    // On Windows a dot does not hide anything.
    #[cfg(windows)]
    for name in [".git", "归档/.隐藏"] {
        let path = fixture.path(&slashes(name));
        let hidden = std::process::Command::new("attrib")
            .args(["+h", &path])
            .status();
        assert!(hidden.unwrap().success());
    }
    fixture.index(&[""], &[]);
    let found = |text: &str, change: &dyn Fn(&mut SearchFilters)| {
        let mut params = fixture.params(text);
        params.filters.show_hidden = false;
        change(&mut params.filters);
        let hits = fixture.search(params).hits.into_iter();
        let start = fixture.path("").len() + 1;
        let mut paths: Vec<String> = hits.map(|hit| hit.path[start..].to_owned()).collect();
        paths.sort();
        paths
    };
    let mut all = ["工作/报告.txt", "工作/草稿/报告.txt", "归档/报告.txt"].map(slashes);
    all.sort();
    assert_eq!(found("报告", &|_| {}), all);
    // With the folder itself, or only that.
    let outside = |f: &mut SearchFilters| f.outside = vec![fixture.path("工作")];
    assert_eq!(found("报告", &outside), [slashes("归档/报告.txt")]);
    assert_eq!(found("工作", &outside), [""; 0]);
    let without = |f: &mut SearchFilters| f.without = vec![fixture.path("工作")];
    assert_eq!(found("报告", &without), all);
    assert_eq!(found("工作", &without), [""; 0]);
    let untagged = |f: &mut SearchFilters| f.without_tags = vec!["7".into()];
    assert_eq!(found("预算", &|_| {}).len(), 1);
    assert_eq!(found("预算", &untagged), [""; 0]);
    let hidden = |f: &mut SearchFilters| f.show_hidden = true;
    assert_eq!(found("报告", &hidden).len(), 6);
    // Who searches a hidden folder wants to see what is in it.
    for (folder, expected) in [("归档/.隐藏", 2), ("归档/.隐藏/深", 1), (".git", 1)] {
        let within = |f: &mut SearchFilters| f.within = Some(fixture.path(&slashes(folder)));
        assert_eq!(found("报告", &within).len(), expected, "{folder}");
    }
}

#[test]
fn what_is_found_is_sorted_by_kind_and_size() {
    let fixture = Fixture::new(&["a.zip", "a.png", "a.txt", "b.png", "a1/x"]);
    write(&fixture.folder.join("files").join("a.zip"), 10);
    fixture.index(&[""], &[]);
    let sorted = |sort, descending| {
        let mut params = fixture.params("name:a OR name:b");
        (params.sort, params.descending) = (sort, descending);
        names(&fixture.search(params))
    };
    let kinds = ["a1", "a.png", "b.png", "a.txt", "a.zip"];
    assert_eq!(sorted(SearchSort::Kind, false), kinds);
    // A folder has no size and is last in both directions.
    assert_eq!(sorted(SearchSort::Size, true)[0], "a.zip");
    assert_eq!(sorted(SearchSort::Size, true)[4], "a1");
    assert_eq!(sorted(SearchSort::Size, false)[4], "a1");
}

#[test]
fn conditions_that_are_not_understood_are_reported() {
    let fixture = Fixture::new(&FILES);
    fixture.index(&[""], &[]);
    let results = fixture.search(fixture.params("报告 日期:待定 kind:pictur"));
    assert_eq!(results.total, 4);
    assert_eq!(results.ignored, ["日期:待定", "kind:pictur"]);
    // Found as typed by one part and with a mistake by the other: still one item.
    assert_eq!(fixture.names("reprot OR ext:pdf"), ["report final.pdf"]);
    // The folders may be typed as part of the name.
    assert_eq!(fixture.names(r"项目\报").len(), 3);
    #[cfg(windows)]
    assert_eq!(
        fixture
            .names(&format!("{}报", fixture.path(r"项目\")))
            .len(),
        3
    );
}

#[test]
fn readings_explain_a_match() {
    let fixture = Fixture::new(&[]);
    let readings = |text: &str, name: &str| {
        let (text, name) = (text.to_owned(), name.to_owned());
        let found = fixture.call::<GetReadings>(ReadingParams { text, name });
        let characters = found.unwrap().characters.into_iter();
        let shown = characters.map(|one| {
            let typed = one.highlights.iter().map(|range| range.end - range.start);
            format!("{}{}{}", one.character, one.pinyin, typed.sum::<u32>())
        });
        shown.collect::<Vec<_>>().join(" ")
    };
    let name = "项目计划.docx";
    assert_eq!(readings("xmjih", name), "项xiàng1 目mù1 计jì2 划huà1");
    assert_eq!(readings("chongq ext:mp3", "重庆.mp3"), "重chóng5 庆qìng1");
    assert_eq!(readings("项目", name), "");
    assert_eq!(readings("NOT chongq", "重庆.mp3"), "");
}

#[test]
fn only_absolute_paths_are_locations() {
    let fixture = Fixture::new(&FILES);
    fixture.index(&["项目"], &[]);
    let set = |path: &str, excluded: &str| {
        let location = IndexLocation {
            path: path.to_owned(),
            enabled: true,
        };
        fixture.call::<SetIndexLocations>(IndexLocations {
            locations: vec![location],
            excluded: vec![excluded.to_owned()],
        })
    };
    let good = fixture.path("图片");
    for folders in [0, 1, 2] {
        let mut params = fixture.params("报告");
        let filters = &mut params.filters;
        match folders {
            0 => filters.within = Some("项目".into()),
            1 => filters.outside = vec!["项目".into()],
            _ => filters.without = vec!["项目".into()],
        }
        let error = fixture.call::<SearchCommand>(params).unwrap_err();
        assert_eq!(error.code, ErrorCode::InvalidRequest);
    }
    for (path, excluded) in [("", &*good), ("abc", &good), (&good, ""), (&good, "../a")] {
        let error = set(path, excluded).unwrap_err();
        assert_eq!(error.code, ErrorCode::InvalidRequest, "{path} {excluded}");
    }
    assert_eq!(fixture.names("报告").len(), 3);
    let pause = |paused| {
        fixture
            .call::<PauseIndexing>(IndexPause { paused })
            .unwrap()
    };
    pause(true);
    let unknown = RebuildParams {
        paths: vec![good.clone()],
    };
    let error = fixture.call::<RebuildIndex>(unknown).unwrap_err();
    assert_eq!(error.code, ErrorCode::NotFound);
    assert!(fixture.call::<GetIndexStatus>(Empty {}).unwrap().paused);
    // It can be on a drive that is not connected.
    set(&fixture.path("没有"), &good).unwrap();
    pause(false);
    fixture.wait("offline", |status| {
        status.locations[0].state == IndexState::Offline
    });
}

#[test]
fn a_location_can_be_part_of_another_one_and_excluded() {
    let fixture = Fixture::new(&FILES);
    let set = |locations: &[(&str, bool)], excluded: &[&str]| {
        let location = |&(name, enabled): &(&str, bool)| IndexLocation {
            path: fixture.path(&slashes(name)),
            enabled,
        };
        fixture
            .call::<SetIndexLocations>(IndexLocations {
                locations: locations.iter().map(location).collect(),
                excluded: excluded.iter().map(|name| fixture.path(name)).collect(),
            })
            .unwrap();
        let status = fixture.wait("index", |status| {
            let mut locations = status.locations.iter();
            locations.all(|location| {
                let indexed = location.enabled || location.part_of.is_some();
                let excluded = excluded.iter().map(|name| fixture.path(name));
                let mut excluded = excluded.filter(|path| paths::covers(path, &location.path));
                !indexed || excluded.next().is_some() || location.state == IndexState::Ready
            })
        });
        status.locations
    };
    let locations = set(&[("项目", false), ("", true)], &[]);
    assert_eq!(locations[0].part_of, Some(fixture.path("")));
    assert!(!locations[0].enabled);
    assert_eq!(fixture.names("报告").len(), 4);
    set(&[("项目", true), ("", false)], &[]);
    assert_eq!(fixture.names("报告").len(), 3);
    assert_eq!(set(&[("项目", false), ("", false)], &[]).len(), 2);
    assert_eq!(fixture.names("报告"), [""; 0]);
    // The location itself, and what contains it.
    set(&[("项目", true)], &["项目"]);
    assert_eq!(fixture.names("报告"), [""; 0]);
    set(&[("项目/草稿", true), ("图片", true)], &["项目"]);
    assert_eq!(fixture.names("报告"), [""; 0]);
    assert_eq!(fixture.names("封面").len(), 2);
}

#[test]
fn excluded_folders_stay_out_however_they_are_named() {
    let fixture = Fixture::new(&FILES);
    fixture.index(&["音乐"], &[&slashes("项目/草稿")]);
    let within = |path: String| {
        let mut params = fixture.params("报告");
        params.filters.within = Some(path);
        fixture.search(params).total
    };
    let files = fixture.path("");
    for name in [
        "项目//草稿",
        "项目/./草稿/",
        "项目/草稿/../草稿",
        "/图片/../项目/草稿",
    ] {
        assert_eq!(within(format!("{files}/{name}")), 0, "{name}");
    }
    // A session that has read a folder forgets it when parts of it are excluded.
    let project = fixture.path("项目");
    assert_eq!(within(project.clone()), 2);
    fixture.index(&["音乐"], &[]);
    assert_eq!(within(project.clone()), 3);
    fixture.index(&["音乐"], &["项目"]);
    assert_eq!(within(project), 0);
}

#[cfg(unix)]
#[test]
fn links_do_not_lead_to_excluded_folders() {
    let fixture = Fixture::new(&FILES);
    for (to, name) in [("项目/草稿", "link"), ("项目", "all")] {
        std::os::unix::fs::symlink(fixture.path(to), fixture.path(name)).unwrap();
    }
    fixture.index(&["音乐"], &["项目/草稿"]);
    let within = |folder: &str| {
        let mut params = fixture.params("报告");
        params.filters.within = Some(fixture.path(folder));
        fixture.search(params).total
    };
    assert_eq!((within("link"), within("all")), (0, 2));
    // The location or the excluded folder is named through a link itself.
    fixture.index(&["all"], &["项目/草稿"]);
    assert_eq!(fixture.names("报告").len(), 2);
    fixture.index(&[""], &["all/草稿"]);
    assert_eq!(fixture.names("报告").len(), 3);
    assert_eq!((within("项目"), within("项目/草稿")), (2, 0));
    fixture.index(&["音乐"], &["all/草稿"]);
    assert_eq!((within("项目"), within("项目/草稿")), (2, 0));
    fixture.index(&["all"], &["项目"]);
    assert_eq!(fixture.names("报告"), [""; 0]);
}

#[test]
fn commands_wait_until_the_settings_are_read() {
    let mut fixture = Fixture::new(&FILES);
    fixture.index(&["音乐"], &["项目"]);
    for _ in 0..10 {
        fixture.runtime.stop();
        fixture.runtime = Fixture::open(&fixture.folder, &fixture.settings, &fixture.events);
        let mut params = fixture.params("报告");
        params.filters.within = Some(fixture.path("项目"));
        assert_eq!(fixture.search(params).total, 0);
        let pause = IndexPause { paused: false };
        fixture.call::<PauseIndexing>(pause).unwrap();
        let status = fixture.call::<GetIndexStatus>(Empty {}).unwrap();
        assert_eq!(status.locations.len(), 1);
        assert_eq!(status.excluded, [fixture.path("项目")]);
    }
    // When the last settings are damaged, those before count.
    fixture.index(&["音乐"], &["项目", "图片"]);
    fixture.runtime.stop();
    let index = fixture.folder.join("data").join("index");
    fs::write(index.join("locations.json"), "{").unwrap();
    fixture.runtime = Fixture::open(&fixture.folder, &fixture.settings, &fixture.events);
    let status = fixture.call::<GetIndexStatus>(Empty {}).unwrap();
    assert_eq!(status.excluded, [fixture.path("项目")]);
}

#[test]
fn the_folder_of_the_application_is_not_indexed() {
    let fixture = Fixture::new(&["a.txt"]);
    write(&fixture.folder.join("data").join("a.txt"), 1);
    fixture.index(&[&slashes("../")], &[]);
    assert_eq!(fixture.names("a.txt"), ["a.txt"]);
}

#[test]
fn estimates_are_minutes() {
    let fixture = Fixture::new(&FILES);
    let paths = vec![fixture.path(""), fixture.path("没有"), "abc".into()];
    let found = fixture.call::<EstimateIndexing>(EstimateParams { paths });
    assert_eq!(found.unwrap().minutes, [Some(1), None, None]);
    fixture.runtime.window_closed(WINDOW);
    let paths = vec![fixture.path("")];
    let error = fixture.call::<EstimateIndexing>(EstimateParams { paths });
    assert_eq!(error.unwrap_err().code, ErrorCode::Cancelled);
}

#[test]
fn settings_count_from_the_next_search_on() {
    let fixture = Fixture::new(&FILES);
    fixture.index(&[""], &[]);
    assert_eq!(fixture.names("bg").len(), 4);
    let pinyin = |on: bool| {
        lock(&fixture.settings).insert("settings.matchPinyin".into(), on.into());
        let context = fixture.runtime.context();
        context.emit(SettingsChanged {
            values: BTreeMap::new(),
            reset: vec![],
        });
        let began = Instant::now();
        while fixture.names("bg").is_empty() == on {
            assert!(began.elapsed() < Duration::from_secs(10));
            std::thread::sleep(Duration::from_millis(5));
        }
    };
    pinyin(false);
    pinyin(true);
}

/// Windows allows names that are no text, and longer paths than most programs.
#[test]
fn unusual_names_are_found() {
    let fixture = Fixture::new(&[]);
    let long = vec!["深".repeat(60); 5].join(MAIN_SEPARATOR_STR);
    let long = disk::exact(&fixture.path(&long));
    fs::create_dir_all(&long).unwrap();
    fs::write(long.join("报告.txt"), "x").unwrap();
    // Taken away by programs that do not ask for exactly this name.
    let odd = disk::exact(&fixture.path("odd. "));
    fs::write(&odd, "x").unwrap();
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStringExt;
        let name = std::ffi::OsString::from_wide(&[0x62A5, 0xD83D, 0x2E, 0x74]);
        fs::write(disk::exact(&fixture.path("")).join(name), "x").unwrap();
    }
    fixture.index(&[""], &[]);
    let hits = fixture.search(fixture.params("报告")).hits;
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].path.matches('深').count(), 300);
    assert!(fs::read(disk::exact(&hits[0].path)).is_ok());
    assert_eq!(fixture.names("odd"), ["odd. "]);
    #[cfg(windows)]
    {
        let hits = fixture.search(fixture.params("报 ext:t")).hits;
        assert_eq!(hits[0].name, "报<D83D>.t");
        assert!(fs::read(disk::exact(&hits[0].path)).is_ok());
    }
    fs::remove_file(odd).unwrap();
    fs::remove_dir_all(disk::exact(&fixture.path(&"深".repeat(60)))).unwrap();
}

/// Takes permissions away, so on Windows only where nothing can be lost.
#[test]
fn a_folder_without_permission_is_counted() {
    let fixture = Fixture::new(&FILES);
    let locked = fixture.path("项目");
    #[cfg(windows)]
    let lock = |on: bool| {
        let change = if on { "/deny" } else { "/remove:d" };
        let who = if on { "*S-1-1-0:(RD)" } else { "*S-1-1-0" };
        let mut icacls = std::process::Command::new("icacls");
        let done = icacls.args([&*locked, change, who]).output().unwrap();
        assert!(done.status.success());
    };
    #[cfg(unix)]
    let lock = |on: bool| {
        use std::os::unix::fs::PermissionsExt;
        let mode = if on { 0o000 } else { 0o755 };
        fs::set_permissions(&locked, fs::Permissions::from_mode(mode)).unwrap();
    };
    if cfg!(windows) && std::env::var_os("CI").is_none() {
        return;
    }
    lock(true);
    // Root may read everything.
    if fs::read_dir(&locked).is_ok() {
        return lock(false);
    }
    fixture.index(&["图片"], &[]);
    let within = |folder: &str| {
        let mut params = fixture.params("报告");
        params.filters.within = Some(fixture.path(folder));
        fixture.search(params)
    };
    let (all, only) = (within(""), within("项目"));
    lock(false);
    assert_eq!((all.total, all.skipped), (1, 1));
    assert!(all.error.is_none());
    assert_eq!(only.error.unwrap().code, ErrorCode::AccessDenied);
}

/// `count` names, each a little different.
fn many(count: u32) -> Source {
    let mut store = Store::new(&slashes("/many"));
    for number in 0..count {
        let name = format!("项目报告 {number}.docx");
        let found = disk::Found {
            fingerprint: Name::new(&name).fingerprint(),
            name,
            folder: false,
            flags: 0,
            size: 1,
            modified_ms: None,
        };
        store.put(store::ROOT, &found);
    }
    Source::of(store)
}

impl Fixture {
    /// A module of its own, whose parts can be tried one by one.
    fn module(&self) -> Search {
        Search::new(self.folder.join("other"), Times::default(), Vec::new)
    }

    fn work(&self, search: &Search, mut params: SearchParams, source: &Source) -> Work {
        let context = self.runtime.context().for_window(WINDOW);
        let (plan, ignored) = search.inner.plan(&context, &mut params).unwrap();
        Work {
            inner: search.inner.clone(),
            cancel: CancelToken::new(),
            began_ms: perf::now_ms(),
            target: Target::Index {
                locations: vec![source.clone()],
                incomplete: false,
            },
            params,
            plan,
            ignored,
        }
    }
}

#[test]
fn searches_and_changes_do_not_wait_for_each_other() {
    let fixture = Fixture::new(&[]);
    let search = fixture.module();
    let source = many(100_000);
    let ended = std::sync::atomic::AtomicBool::new(false);
    let (send, done) = std::sync::mpsc::channel();
    std::thread::scope(|scope| {
        scope.spawn(|| {
            while !ended.load(Ordering::Relaxed) {
                source.store.write().unwrap().settle();
                std::thread::yield_now();
            }
        });
        for _ in 0..4 {
            let send = send.clone();
            let (fixture, search, source) = (&fixture, &search, &source);
            scope.spawn(move || {
                for text in ["bg", "e", "xmbg 9"].iter().cycle().take(60) {
                    let work = fixture.work(search, fixture.params(text), source);
                    work.results(Pass::Similar).unwrap();
                }
                send.send(()).unwrap();
            });
        }
        for _ in 0..4 {
            if done.recv_timeout(Duration::from_secs(60)).is_err() {
                // Threads that wait for ever cannot be joined.
                eprintln!("the searches do not end");
                std::process::exit(1);
            }
        }
        ended.store(true, Ordering::Relaxed);
    });
}

#[test]
fn a_query_that_is_over_sends_nothing() {
    let fixture = Fixture::new(&[]);
    let search = fixture.module();
    let source = many(100);
    let sent = || {
        let events = lock(&fixture.events.0);
        let names = events.iter().map(|(_, name, _)| *name);
        names
            .filter(|name| *name == "search.resultsChanged")
            .count()
    };
    let context = fixture.runtime.context().for_window(WINDOW);
    let answered = Answer::default();
    lock(&answered.state).answered = true;
    let work = fixture.work(&search, fixture.params("bg"), &source);
    work.follow(&context, &answered);
    assert_eq!(sent(), 1);
    work.cancel.cancel();
    work.follow(&context, &answered);
    assert_eq!(sent(), 1);
    let error = work.results(Pass::Strict).unwrap_err();
    assert_eq!(error.code, ErrorCode::Cancelled);

    // A new query, a cancelled one, and the end of the window.
    let begin = |number| {
        let id = QueryId { session: 5, number };
        search.inner.begin(WINDOW, id)
    };
    let first = begin(1).unwrap();
    let second = begin(2).unwrap();
    assert!(first.is_cancelled() && !second.is_cancelled());
    assert!(begin(1).is_err() && !second.is_cancelled());
    search.inner.close(WindowId(2));
    assert!(!second.is_cancelled());
    search.inner.close(WINDOW);
    assert!(second.is_cancelled());
}

/// Similar names come after those that match as typed, and so move none of them.
#[test]
fn similar_names_are_added_at_the_end() {
    let files = [
        "总结.docx",
        "年度总结.docx",
        "宗介.txt",
        "中介合同.docx",
        "中界.txt",
    ];
    let fixture = Fixture::new(&files);
    let search = fixture.module();
    let mut store = Store::new(&fixture.path(""));
    for name in files {
        let mut name_of = Name::default();
        let found = disk::read_item(&fixture.path(name), name, &mut name_of).unwrap();
        store.put(store::ROOT, &found);
    }
    let source = Source::of(store);
    for sort in [SearchSort::Relevance, SearchSort::Name, SearchSort::Size] {
        let mut params = fixture.params("zongjie");
        params.sort = sort;
        let work = fixture.work(&search, params, &source);
        let strict = names(&work.results(Pass::Strict).unwrap());
        let all = names(&work.results(Pass::Similar).unwrap());
        assert_eq!((strict.len(), all.len()), (3, 5), "{all:?}");
        assert_eq!(all[..3], strict);
    }
}

/// Numbers of entries stand for these.
struct Entries(Vec<PathBuf>);

impl gf_runtime::Listings for Entries {
    fn path_of(&self, _listing: ListingId, entry: u32) -> Option<PathBuf> {
        self.0.get(entry as usize).cloned()
    }
}

#[test]
fn matches_in_a_listing_are_highlighted() {
    let entries = ["项目计划.docx", "a.txt", "重庆.mp3"];
    let folder = std::env::temp_dir().join("gf-search-nothing");
    let mut builder = Builder::new().module(Search::new(folder, Times::default(), Vec::new));
    builder.listings(Arc::new(Entries(entries.map(PathBuf::from).into())));
    let runtime = builder.build(Arc::new(Events::default()));
    let found = runtime
        .context()
        .call::<HighlightListing>(ListingHighlights {
            text: "xmjih".into(),
            listing: ListingId(1),
            // The last one is gone.
            entries: vec![2, 0, 1, 9],
        });
    let ranges = found.unwrap().ranges.into_iter();
    let ranges: Vec<Vec<_>> = ranges
        .map(|ranges| {
            ranges
                .iter()
                .map(|range| (range.start, range.end))
                .collect()
        })
        .collect();
    assert_eq!(ranges, [vec![], vec![(0, 4)], vec![], vec![]]);
}

#[test]
fn windows_hear_about_the_index() {
    let fixture = Fixture::new(&FILES);
    let began = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
    fixture.index(&[""], &[]);
    let status = fixture.wait("reading", |status| status.locations[0].updated_ms.is_some());
    let location = &status.locations[0];
    assert!(location.updated_ms.unwrap() >= began.as_millis() as i64);
    assert_eq!(location.progress, None);
    // Changes are reported on Windows only.
    assert_eq!(location.check_minutes, (!cfg!(windows)).then_some(1));
    let events = lock(&fixture.events.0);
    let sent = events
        .iter()
        .filter(|(_, name, _)| *name == "search.indexStatusChanged");
    let sent: Vec<IndexStatus> = sent
        .map(|(to, _, data)| {
            assert_eq!(*to, None);
            serde_json::from_value(data.clone()).unwrap()
        })
        .collect();
    let states = sent.iter().flat_map(|status| &status.locations);
    let states: Vec<_> = states
        .map(|location| (location.state, location.items))
        .collect();
    assert_eq!(states.last(), Some(&(IndexState::Ready, location.items)));
    let reading = sent.iter().flat_map(|status| &status.locations);
    let mut reading = reading.filter(|location| location.state == IndexState::Building);
    assert!(reading.all(|location| (0.0..=1.0).contains(&location.progress.unwrap())));
}

#[test]
fn protected_items_are_shown_only_when_asked_for() {
    let mut store = Store::new(&slashes("/drive"));
    let mut put = |parent, name: &str, flags, modified: i64| {
        let found = disk::Found {
            name: name.into(),
            fingerprint: Name::new(name).fingerprint(),
            folder: name.ends_with("folder"),
            flags,
            size: 1,
            modified_ms: Some(modified * 1000),
        };
        store.put(parent, &found).id
    };
    use store::flags::{HIDDEN, SYSTEM};
    put(store::ROOT, "a plain", 0, 20);
    put(store::ROOT, "a hidden", HIDDEN, 40);
    put(store::ROOT, "a system", SYSTEM, 10);
    let folder = put(store::ROOT, "protected folder", HIDDEN | SYSTEM, 50);
    put(folder, "a below", 0, 30);
    let source = Source::of(store);
    let fixture = Fixture::new(&[]);
    let search = fixture.module();
    let found = |show_hidden, show_protected, descending| {
        let mut params = fixture.params("name:a -folder");
        params.filters.show_hidden = show_hidden;
        params.filters.show_protected = show_protected;
        (params.sort, params.descending) = (SearchSort::Modified, descending);
        let work = fixture.work(&search, params, &source);
        names(&work.results(Pass::Strict).unwrap())
    };
    assert_eq!(found(false, false, false), ["a system", "a plain"]);
    assert_eq!(found(false, true, false), ["a system", "a plain"]);
    let hidden = ["a system", "a plain", "a hidden"];
    assert_eq!(found(true, false, false), hidden);
    let all = ["a hidden", "a below", "a plain", "a system"];
    assert_eq!(found(true, true, true), all);
}

#[test]
fn a_window_that_closes_ends_its_queries() {
    let folder = std::env::temp_dir().join("gf-search-nothing");
    let search = Search::new(folder, Times::default(), Vec::new);
    let inner = search.inner.clone();
    let runtime = Builder::new()
        .module(search)
        .build(Arc::new(Events::default()));
    let id = QueryId {
        session: 1,
        number: 1,
    };
    let query = inner.begin(WINDOW, id).unwrap();
    runtime.window_closed(WindowId(2));
    assert!(!query.is_cancelled());
    runtime.window_closed(WINDOW);
    assert!(query.is_cancelled());
    // One that was on its way.
    let fixture = Fixture::new(&FILES);
    fixture.runtime.window_closed(WINDOW);
    let error = fixture.call::<SearchCommand>(fixture.params("报告"));
    assert_eq!(error.unwrap_err().code, ErrorCode::Cancelled);
}

#[test]
fn nothing_found_is_not_final_before_the_locations_are_known() {
    let fixture = Fixture::new(&[]);
    let search = fixture.module();
    search.inner.index.read_settings();
    let params = fixture.params("a");
    let target = search.inner.target(WINDOW, &params).unwrap();
    assert!(matches!(
        target,
        Target::Index {
            incomplete: true,
            ..
        }
    ));
    search.inner.index.start(fixture.runtime.context());
    let target = search.inner.target(WINDOW, &params).unwrap();
    assert!(matches!(
        target,
        Target::Index {
            incomplete: false,
            ..
        }
    ));
}
