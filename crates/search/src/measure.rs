//! Times searches in an index that is made up, and the reading of real folders, for the
//! programs in `examples`.

use crate::crawl::{Excluded, join};
use crate::disk::Found;
use crate::location::{Location, Setup, Times};
use crate::paths::absolute;
use crate::query::{ENOUGH, Order, Pass, Plan};
use crate::store::{Id, ROOT, Store};
use crate::{clock, syntax};
use gf_contracts::browse::ChineseCollation;
use gf_contracts::search::{SearchFilters, SearchSort};
use gf_matcher::{Name, Options};
use gf_runtime::CancelToken;
use std::time::{Duration, Instant};

const CHINESE: &str = "秋季 画册 项目 计划书 印刷 预算 版式 设计 封面 拍摄 脚本 采访 录音 剪辑 图片 清单 \
    素材 合同 报价 归档 样片 参考 资料 会议 纪要 财务 报表 年度 总结 客户 需求 说明 测试 发布 重庆 银行 \
    音乐 视频 课程 作业 论文 初稿 终稿 修改 备份 照片 旅行 发票 简历 申请 系统 架构 方案 数据 分析 市场";
const ENGLISH: &str = "report config index main test utils module package library server client \
    component service model view controller helper readme license change log image photo video \
    document invoice budget annual summary meeting notes draft final backup archive lazy crazy";
const EXTENSIONS: [&str; 10] = [
    ".docx", ".pdf", ".xlsx", ".png", ".jpg", ".js", ".txt", ".json", ".dll", "",
];

pub(crate) const TEXTS: [&str; 21] = [
    "e",
    "z",
    "zy",
    "re",
    "huace",
    "hcbs",
    "xiangmuj",
    "report",
    "画册",
    "项目 2026",
    "xm js",
    "chongqingyinhang",
    "e i n",
    "报告 ext:pdf",
    "*.jpg",
    "nothing",
    "xiagnmu",
    "reprot",
    "chongqignyinhnag",
    "xiang_mu-ji_hua",
    "size:>200MB",
];

/// Always the same numbers.
pub(crate) struct Random(pub(crate) u64);

impl Random {
    pub(crate) fn below(&mut self, end: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 20) as usize % end
    }
}

/// Of ten names, six are English, three Chinese, and one is a long Chinese title.
fn name(random: &mut Random, chinese: &[&str], english: &[&str]) -> String {
    let (words, between, count) = match random.below(10) {
        0 => (chinese, "", 5 + random.below(7)),
        1..4 => (chinese, ["", "_"][random.below(2)], 2 + random.below(3)),
        _ => (
            english,
            ["_", "-", ""][random.below(3)],
            2 + random.below(3),
        ),
    };
    let words: Vec<&str> = (0..count)
        .map(|_| words[random.below(words.len())])
        .collect();
    format!("{}{}", words.join(between), random.below(3000))
}

fn store(names: usize) -> Store {
    store_with(names, |_| {})
}

/// `each` is called after each name.
pub(crate) fn store_with(names: usize, mut each: impl FnMut(&mut Store)) -> Store {
    let chinese: Vec<&str> = CHINESE.split_whitespace().collect();
    let english: Vec<&str> = ENGLISH.split_whitespace().collect();
    let mut random = Random(0x9E37_79B9_7F4A_7C15);
    let mut store = Store::new("D:\\");
    let mut folders: Vec<Id> = vec![ROOT];
    let mut scratch = Name::default();
    let now = clock::start(clock::today());
    while store.len() < names {
        let mut name = name(&mut random, &chinese, &english);
        // As on a real drive, about eight files for each folder.
        let folder = random.below(8) == 0;
        if !folder {
            name += EXTENSIONS[random.below(10)];
        }
        scratch.set(&name);
        let parent = folders[random.below(folders.len())];
        let found = Found {
            fingerprint: scratch.fingerprint(),
            name,
            folder,
            flags: 0,
            size: random.below(1 << 28) as u64,
            modified_ms: Some(now - random.below(1 << 37) as i64),
        };
        let put = store.put(parent, &found);
        if put.new && folder {
            folders.push(put.id);
        }
        each(&mut store);
    }
    store.shrink();
    store
}

pub(crate) fn milliseconds(began: Instant) -> f64 {
    began.elapsed().as_secs_f64() * 1e3
}

/// Median and the 95th percentile.
fn percentiles(mut times: Vec<f64>) -> (f64, f64) {
    times.sort_by(f64::total_cmp);
    (times[times.len() / 2], times[times.len() * 19 / 20])
}

/// Prints the times of `rounds` searches for each of many texts, or for `only` one.
pub fn searches(names: usize, rounds: usize, only: Option<&str>) {
    let began = Instant::now();
    let store = store(names);
    println!("{names} names entered: {:.0} ms", milliseconds(began));
    println!("memory: {:.1} MB", store.bytes() as f64 / 1e6);
    let mut file = vec![];
    let began = Instant::now();
    if store.write(&mut file, false).is_err() {
        return;
    }
    let written = milliseconds(began);
    let began = Instant::now();
    let read = Store::read(&mut &file[..], file.len() as u64).is_ok();
    let time = milliseconds(began);
    println!(
        "file: {:.1} MB, written in {written:.0} ms, read in {time:.0} ms ({read})",
        file.len() as f64 / 1e6
    );
    println!("text                results  p50 ms  p95 ms | similar  p50 ms  p95 ms");
    if let Some(text) = only {
        return search(&store, text, SearchSort::Relevance, rounds);
    }
    let texts = TEXTS.map(|text| (text, SearchSort::Relevance));
    // Many names, of which only the first are shown, in the order of Windows.
    let sorts = [SearchSort::Name, SearchSort::Modified, SearchSort::Size];
    let sorted = sorts.map(|sort| ("e", sort));
    for (text, sort) in texts.into_iter().chain(sorted).chain([("re", sorts[0])]) {
        search(&store, text, sort, rounds);
    }
}

/// The number of results of one search.
pub(crate) fn once(store: &Store, text: &str, sort: SearchSort, pass: Pass) -> u32 {
    let expression = syntax::parse(text, clock::today()).expression;
    let filters = SearchFilters::default();
    let plan = Plan::new(&expression, &filters, &Options::default(), &|_| vec![]);
    let order = Order {
        sort,
        descending: false,
        collation: ChineseCollation::Pinyin,
    };
    let found = plan.run(&[store], pass, order, 0..200, &CancelToken::new());
    let found = found.unwrap_or_default();
    for hit in &found.hits {
        std::hint::black_box(plan.describe(store, hit));
    }
    found.total
}

fn search(store: &Store, text: &str, sort: SearchSort, rounds: usize) {
    let mut results = [0, 0];
    let mut times = [vec![], vec![]];
    for _ in 0..rounds {
        for (number, pass) in [Pass::Strict, Pass::Similar].into_iter().enumerate() {
            if number == 1 && results[0] >= ENOUGH {
                continue;
            }
            let began = Instant::now();
            results[number] = once(store, text, sort, pass);
            times[number].push(milliseconds(began));
        }
    }
    let [strict, similar] = times;
    let (middle, high) = percentiles(strict);
    let text = match sort {
        SearchSort::Relevance => text.to_owned(),
        sort => format!("{text} by {sort:?}"),
    };
    print!("{text:<18} {:>8}  {middle:>6.1}  {high:>6.1}", results[0]);
    if similar.is_empty() {
        println!();
    } else {
        let (middle, high) = percentiles(similar);
        println!(" | {:>7}  {middle:>6.1}  {high:>6.1}", results[1]);
    }
}

/// Reads a real folder, such as a whole drive, and prints how long that takes, then follows a
/// few changes. Writes only below `scratch`: the names it has read, and small files that it removes in the end.
pub fn folder(path: &str, scratch: &std::path::Path) -> std::io::Result<()> {
    let folder = scratch.join("gf-search-measure");
    std::fs::create_dir_all(&folder)?;
    let file = folder.join("folder.names");
    let start = || {
        Location::start(Setup {
            path: absolute(path).unwrap_or_default(),
            file: file.clone(),
            excluded: Excluded::default(),
            paused: false,
            times: Times::default(),
            delay: Duration::ZERO,
            quiet_for: Box::new(|| Duration::MAX),
            changed: Box::new(|| {}),
        })
    };
    let wait = |done: &dyn Fn() -> bool| {
        let began = Instant::now();
        while !done() && began.elapsed() < Duration::from_secs(600) {
            std::thread::sleep(Duration::from_millis(1));
        }
        milliseconds(began)
    };
    let store = |location: &Location| {
        let store = location.store.read().unwrap_or_else(|e| e.into_inner());
        (store.len(), store.bytes() as f64 / 1e6)
    };

    let location = start()?;
    let time = wait(&|| location.state().updated_ms.is_some());
    let (items, bytes) = store(&location);
    println!("{path}: {items} files and folders read in {time:.0} ms, {bytes:.1} MB of memory");
    println!("changes are reported: {}", location.state().check.is_none());
    let known = gf_contracts::path_text(&folder);
    if location.state().check.is_none() && known.starts_with(&location.path) {
        for number in 1..=5 {
            let name = format!("probe-{number}.txt");
            std::fs::write(folder.join(&name), "x")?;
            let path = join(&known, &name);
            let time = wait(&|| {
                let store = location.store.read().unwrap_or_else(|e| e.into_inner());
                store.find(&path).is_some()
            });
            println!("a new file is found after {time:.0} ms");
        }
    }
    let began = Instant::now();
    drop(location);
    println!("ended in {:.0} ms", milliseconds(began));
    let location = start()?;
    let time = wait(&|| location.state().items > 0);
    println!("known again {time:.0} ms after the start");
    let time = wait(&|| location.state().updated_ms.is_some());
    println!("read again in the background in {time:.0} ms");
    drop(location);
    std::fs::remove_dir_all(folder)
}
