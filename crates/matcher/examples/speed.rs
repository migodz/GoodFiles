//! Times a search through a million names on one thread:
//! `cargo run --release -p gf-matcher --example speed`

use gf_matcher::{Fingerprint, Name, Query};
use std::hint::black_box;
use std::time::Instant;

const NAMES: usize = 1_000_000;
const ROUNDS: usize = 20;

const CHINESE: &str = "秋季 画册 项目 计划书 印刷 预算 版式 设计 封面 拍摄 脚本 采访 录音 剪辑 图片 清单 \
    素材 合同 报价 归档 样片 参考 资料 会议 纪要 财务 报表 年度 总结 客户 需求 说明 测试 发布 重庆 银行 \
    音乐 视频 课程 作业 论文 初稿 终稿 修改 备份 照片 旅行 发票 简历 申请 系统 架构 方案 数据 分析 市场";
const ENGLISH: &str = "report config index main test utils module package library server client \
    component service model view controller helper readme license change log image photo video \
    document invoice budget annual summary meeting notes draft final backup archive lazy crazy";
const EXTENSIONS: [&str; 10] = [
    ".docx", ".pdf", ".xlsx", ".png", ".jpg", ".js", ".txt", ".json", ".dll", "",
];

fn names() -> Vec<String> {
    let chinese: Vec<&str> = CHINESE.split_whitespace().collect();
    let english: Vec<&str> = ENGLISH.split_whitespace().collect();
    let mut state = 0x9E37_79B9_7F4A_7C15_u64;
    let mut random = move |below: usize| {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        (state >> 20) as usize % below
    };
    (0..NAMES)
        .map(|_| {
            let (words, between) = match random(10) {
                0..4 => (&chinese, ["", "_"][random(2)]),
                _ => (&english, ["_", "-", ""][random(3)]),
            };
            let mut name = words[random(words.len())].to_owned();
            for _ in 0..1 + random(3) {
                name = name + between + words[random(words.len())];
            }
            format!("{name}{}{}", random(3000), EXTENSIONS[random(10)])
        })
        .collect()
}

fn main() {
    let began = Instant::now();
    let query = Query::new("项目");
    println!("first query, with the tables: {:.2?}", began.elapsed());
    drop(query);
    let names = names();
    let mut name = Name::default();
    let began = Instant::now();
    let index: Vec<Fingerprint> = names
        .iter()
        .map(|text| {
            name.set(text);
            name.fingerprint()
        })
        .collect();
    println!("{NAMES} fingerprints: {:.0?}", began.elapsed());
    println!(
        "query              results  candidates  p50 ms  p95 ms  loosely: results  candidates  ms"
    );
    for text in [
        "z",
        "zy",
        "huace",
        "hcbs",
        "xiangmuj",
        "report",
        "config",
        "e",
        "re",
        "画册",
        "项目 2026",
        "xm js",
        "chongqingyinhang",
        "e i n",
        "nothing",
        // Only found loosely.
        "xiagnmu",
        "reprot",
        "confgi_2024",
        "xmbg",
        "项木",
        "chongqignyinhnag",
        "zonjie",
    ] {
        let mut times = vec![];
        let mut counts = (0, 0);
        for _ in 0..ROUNDS {
            let began = Instant::now();
            let query = Query::new(text);
            counts = (0, 0);
            for (text, print) in names.iter().zip(&index) {
                if query.may_match(*print) {
                    counts.1 += 1;
                    name.set(text);
                    counts.0 += usize::from(black_box(query.find(&name)).is_some());
                }
            }
            times.push(began.elapsed().as_secs_f64() * 1e3);
        }
        times.sort_by(f64::total_cmp);
        print!(
            "{text:<18} {:>7}  {:>10}  {:>6.1}  {:>6.1}",
            counts.0,
            counts.1,
            times[ROUNDS / 2],
            times[ROUNDS * 19 / 20]
        );
        // Enough for a page: nothing is looked for loosely.
        if counts.0 >= 200 {
            println!();
            continue;
        }
        let began = Instant::now();
        let query = Query::new(text);
        let mut loose = (0, 0);
        for (text, print) in names.iter().zip(&index) {
            if query.may_match_loosely(*print) {
                loose.1 += 1;
                name.set(text);
                loose.0 += usize::from(black_box(query.find_loosely(&name)).is_some());
            }
        }
        let time = began.elapsed().as_secs_f64() * 1e3;
        println!("           {:>7}  {:>10}  {time:>4.0}", loose.0, loose.1);
    }
}
