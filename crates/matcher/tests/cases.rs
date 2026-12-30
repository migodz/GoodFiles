//! Cases written from the rules, apart from the implementation. See the files for the format.

use gf_contracts::search::{MatchMethod, TextRange};
use gf_matcher::{Name, Options, Query, Rank};

/// Lines of a file, without comments, split into fields.
fn cases(text: &'static str) -> impl Iterator<Item = Vec<&'static str>> {
    text.lines()
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .map(|line| line.split('\t').collect())
}

fn marked(query: &Query, name: &str) -> String {
    let units: Vec<u16> = name.encode_utf16().collect();
    let text = |part: &[u16]| String::from_utf16_lossy(part);
    let mut out = String::new();
    let mut at = 0;
    for range in query.highlight(&Name::new(name)) {
        let (start, end) = (range.start as usize, range.end as usize);
        out += &format!("{}[{}]", text(&units[at..start]), text(&units[start..end]));
        at = end;
    }
    out + &text(&units[at..])
}

#[test]
fn names_match_as_people_type_them() {
    let mut failures = vec![];
    let mut count = 0;
    for case in cases(include_str!("cases/matches.txt")) {
        let [text, name, method, highlight] = case[..] else {
            panic!("four fields: {case:?}");
        };
        count += 1;
        let query = Query::new(text);
        let prepared = Name::new(name);
        let strict = query.find(&prepared);
        let found = strict.or_else(|| query.find_loosely(&prepared));
        let is = found.map_or("none".into(), |found| {
            serde_json::to_value(found.method)
                .unwrap()
                .as_str()
                .unwrap()
                .to_owned()
        });
        if is != method {
            failures.push(format!("{text} | {name}: {is}, not {method}"));
        } else if found.is_some() {
            let print = prepared.fingerprint();
            let may_match = match strict {
                Some(_) => query.may_match(print),
                None => query.may_match_loosely(print),
            };
            assert!(may_match, "{text} | {name}");
            let is = marked(&query, name);
            assert!(is.contains('['), "{text} | {name}");
            if highlight != "-" && is != highlight {
                failures.push(format!("{text}: {is}, not {highlight}"));
            }
        }
    }
    assert!(count >= 500, "{count} cases");
    assert!(
        failures.is_empty(),
        "{} of {count} failed:\n{}",
        failures.len(),
        failures.join("\n")
    );
}

#[test]
fn better_matches_come_first() {
    let mut failures = vec![];
    for case in cases(include_str!("cases/order.txt")) {
        let query = Query::new(case[0]);
        let ranks: Vec<Option<(Rank, MatchMethod)>> = case[1..]
            .iter()
            .map(|name| {
                let name = Name::new(name);
                let found = query.find(&name).or_else(|| query.find_loosely(&name));
                found.map(|found| (found.rank, found.method))
            })
            .collect();
        let sorted = ranks.is_sorted_by(|a, b| a.map(|a| a.0) > b.map(|b| b.0));
        if !sorted || ranks.contains(&None) {
            failures.push(format!("{case:?}: {ranks:?}"));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// Every way to type a name, tried one by one: (rest of the query, hanzi typed whole, hanzi
/// typed by initial, hanzi typed as they are). Slow, and written without looking at bits.
mod reference {
    use gf_contracts::search::MatchMethod::{self, PinyinFull, PinyinInitials, PinyinMixed};

    const READINGS: [(char, &[&str]); 6] = [
        ('安', &["an"]),
        ('西', &["xi"]),
        ('先', &["xian"]),
        ('重', &["zhong", "chong"]),
        ('中', &["zhong"]),
        ('行', &["xing", "hang", "heng"]),
    ];

    /// Which kinds are possible from here on.
    fn from(name: &[char], query: &str, typed: [bool; 3], kinds: &mut Vec<MatchMethod>) {
        let Some((&c, after)) = name.split_first() else {
            return;
        };
        let Some((_, readings)) = READINGS.iter().find(|r| r.0 == c) else {
            if c == '_' {
                from(after, query, typed, kinds);
            } else if let Some(rest) = query.strip_prefix(c) {
                on(after, rest, typed, kinds);
            }
            return;
        };
        let with = |i: usize| std::array::from_fn(|k| typed[k] || k == i);
        if let Some(rest) = query.strip_prefix(c) {
            on(after, rest, with(2), kinds);
        }
        for reading in *readings {
            let initial = if reading.starts_with("zh") || reading.starts_with("ch") {
                2
            } else {
                1
            };
            for len in 1..=reading.len() {
                let Some(rest) = query.strip_prefix(&reading[..len]) else {
                    break;
                };
                if len <= initial {
                    on(after, rest, with(1), kinds);
                }
                if len == reading.len() || rest.is_empty() && (len > initial || typed[0]) {
                    on(after, rest, with(0), kinds);
                }
            }
        }
    }

    fn on(name: &[char], rest: &str, typed: [bool; 3], kinds: &mut Vec<MatchMethod>) {
        if !rest.is_empty() {
            return from(name, rest, typed, kinds);
        }
        kinds.extend(match typed {
            [true, false, false] => Some(PinyinFull),
            [false, true, false] => Some(PinyinInitials),
            [false, false, _] => None,
            _ => Some(PinyinMixed),
        });
    }

    /// Possible kinds, by whether the match starts where the name does.
    pub fn kinds(name: &str, query: &str) -> (Vec<MatchMethod>, Vec<MatchMethod>) {
        let name: Vec<char> = name.chars().collect();
        let word = |i: usize| name[i] >= '\u{80}' || i == 0 || !name[i - 1].is_ascii_alphabetic();
        let first = name.iter().position(|c| *c != '_').unwrap_or(0);
        let (mut start, mut inside) = (vec![], vec![]);
        for i in (0..name.len()).filter(|&i| word(i) && name[i] != '_') {
            let kinds = if i == first { &mut start } else { &mut inside };
            from(&name[i..], query, [false; 3], kinds);
        }
        (start, inside)
    }

    /// Whether the query is made of the first letters of the words before any hanzi.
    pub fn is_initials(name: &str, query: &str) -> bool {
        let words = name.split(|c: char| c >= '\u{80}').next().unwrap_or("");
        let words = words.split('_').filter(|word| !word.is_empty());
        let initials: String = words.filter_map(|word| word.chars().next()).collect();
        query.len() > 1 && initials.starts_with(query)
    }
}

#[test]
fn random_names_agree_with_trying_every_way() {
    let mut state = 0x9E37_79B9_7F4A_7C15_u64;
    let mut random = |below: usize| {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        (state >> 20) as usize % below
    };
    let parts = ["安", "西", "先", "重", "中", "行", "x", "an", "z", "_", "g"];
    let typed = [
        "an", "xi", "xian", "zhong", "chong", "zh", "ch", "x", "a", "z", "h", "xing", "hang",
        "han", "zho", "n", "g", "中", "先", "x", "z",
    ];
    let mut kinds = std::collections::BTreeMap::new();
    let mut worst = Query::new("x").find(&Name::new("x")).unwrap().rank;
    let mut best_loose = None;
    for round in 0..20_000 {
        let name: String = (0..1 + random(5))
            .map(|_| parts[random(parts.len())])
            .collect();
        let text: String = (0..1 + random(3))
            .map(|_| typed[random(typed.len())])
            .collect();
        let query = Query::new(&text);
        let prepared = Name::new(&name);
        let found = query.find(&prepared);
        let (start, inside) = reference::kinds(&name, &text);
        if name.contains(&text) || name.replace('_', "").contains(&text) {
            // Text, also without the symbols, has its own places among the kinds of pinyin; the
            // cases check them.
            continue;
        }
        let mut possible = if start.is_empty() { inside } else { start };
        if reference::is_initials(&name, &text) {
            possible.push(MatchMethod::WordInitials);
        }
        let method = found.map(|found| found.method);
        // Which one is best also depends on whether it covers the whole name.
        assert!(
            method.map_or(possible.is_empty(), |method| possible.contains(&method)),
            "{text} | {name}: {method:?}, not {possible:?}"
        );
        *kinds.entry(method.map(|method| method as u8)).or_insert(0) += 1;
        let print = prepared.fingerprint();
        if let Some(found) = found {
            assert!(!found.rank.is_loose(), "{text} | {name}");
            worst = worst.min(found.rank);
            assert!(query.may_match(print), "{text} | {name}");
            assert!(!query.highlight(&prepared).is_empty(), "{text} | {name}");
        } else if round % 8 == 0
            && let Some(found) = query.find_loosely(&prepared)
        {
            assert!(found.rank.is_loose(), "{text} | {name}");
            best_loose = Some(found.rank).max(best_loose);
            assert!(query.may_match_loosely(print), "{text} | {name}");
        }
    }
    assert!(best_loose.is_some_and(|loose| loose < worst));
    kinds.remove(&Some(MatchMethod::WordInitials as u8));
    assert!(
        kinds.len() == 4 && kinds.values().all(|&n| n > 100),
        "{kinds:?}"
    );
}

#[test]
fn first_letters_of_words_are_found_from_the_start_only() {
    let queries = ["xg", "gx", "xx", "zgx"].map(|text| (text, Query::new(text)));
    let mut count = 0;
    for name in 0..6_u32.pow(5) {
        let name: String = (0..5)
            .map(|at| ["x", "g", "z", "_", "", "安"][(name / 6_u32.pow(at) % 6) as usize])
            .collect();
        let prepared = Name::new(&name);
        for (text, query) in &queries {
            let found = query.find(&prepared).map(|found| found.method);
            if name.contains(text) {
                // At the start of a word the text itself is the better match.
                continue;
            }
            let expected = reference::is_initials(&name, text);
            let is = found == Some(MatchMethod::WordInitials);
            assert_eq!(is, expected, "{text} | {name}");
            count += usize::from(is);
        }
    }
    assert!(count > 100, "{count}");
}

#[test]
fn any_text_can_be_matched_and_highlighted() {
    let mut state = 0x2545_F491_4F6C_DD1D_u64;
    let mut random = |below: usize| {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        (state >> 20) as usize % below
    };
    let units: Vec<u16> = "aB1 ._-()'ü项目重…が\u{301}\u{3099}\u{A0}😀"
        .encode_utf16()
        .collect();
    let mut found = 0;
    for _ in 0..5_000 {
        let longest = if random(16) == 0 { 300 } else { 8 };
        // Halves of the last character become unpaired surrogates.
        let mut text = |longest| -> Vec<u16> {
            let length = random(longest);
            (0..length).map(|_| units[random(units.len())]).collect()
        };
        let (typed, wide) = (text(longest / 2), text(longest));
        let query = Query::new(&String::from_utf16_lossy(&typed));
        let mut name = Name::default();
        name.set_wide(&wide);
        let ranges = query.highlight(&name);
        let print = name.fingerprint();
        let matches = match (query.find(&name), query.find_loosely(&name)) {
            (Some(strict), loose) => {
                assert!(query.may_match(print), "{typed:?} | {wide:?}");
                let above = loose.is_none_or(|loose| loose.rank < strict.rank);
                assert!(above, "{typed:?} | {wide:?}");
                true
            }
            (None, Some(_)) => {
                assert!(query.may_match_loosely(print), "{typed:?} | {wide:?}");
                true
            }
            (None, None) => false,
        };
        assert_eq!(!ranges.is_empty(), matches, "{typed:?} | {wide:?}");
        assert!(ranges.iter().all(|range| range.start < range.end));
        assert!(ranges.is_sorted_by(|a, b| a.end < b.start));
        assert!(
            ranges
                .last()
                .is_none_or(|last| last.end as usize <= wide.len())
        );
        found += usize::from(!ranges.is_empty());
    }
    assert!(found > 100, "{found}");
}

fn found(query: &Query, name: &str) -> Option<MatchMethod> {
    let name = Name::new(name);
    let found = query.find(&name).or_else(|| query.find_loosely(&name));
    found.map(|found| found.method)
}

#[test]
fn pinyin_can_be_turned_off() {
    let options = Options {
        pinyin: false,
        ..Options::default()
    };
    for (text, name, method) in [
        ("xiangmu", "项目.docx", None),
        ("xm", "项目.docx", None),
        ("xiagnmu", "项目.docx", None),
        ("向目", "项目.docx", None),
        ("项目", "项目.docx", Some(MatchMethod::Exact)),
        ("report", "Report 2.docx", Some(MatchMethod::Prefix)),
        ("reprot", "report.docx", Some(MatchMethod::Fuzzy)),
        ("项报", "项目报告.docx", Some(MatchMethod::Fuzzy)),
    ] {
        let query = Query::with(text, &options);
        assert_eq!(found(&query, name), method, "{text} | {name}");
    }
}

#[test]
fn only_the_usual_reading_can_be_accepted() {
    let options = Options {
        all_readings: false,
        ..Options::default()
    };
    for (text, name, usual) in [
        ("zhongyao", "重要.docx", true),
        ("chongqing", "重庆.docx", false),
        ("yinyue", "音乐.docx", false),
        ("yinle", "音乐.docx", true),
        ("xiangmu", "项目.docx", true),
        // The typing error does not bring the reading back.
        ("yinyeu", "音乐.docx", false),
        ("虫生", "重生.docx", false),
        ("重生", "虫生.docx", false),
        ("zhenmi", "縝密.docx", true),
        ("jiyu", "鯽魚.jpg", true),
        ("zhuzuo", "著作.docx", true),
        ("qianlong", "乾隆.docx", true),
        ("liaowang", "瞭望.docx", true),
        ("panghuang", "彷徨.docx", true),
    ] {
        let query = Query::with(text, &options);
        assert_eq!(found(&query, name).is_some(), usual, "{text} | {name}");
        assert!(found(&Query::new(text), name).is_some(), "{text} | {name}");
    }
}

#[test]
fn similar_sounds_follow_the_options() {
    let with = |sounds: &[&str]| Options {
        sounds: sounds.iter().map(|&sound| sound.into()).collect(),
        ..Options::default()
    };
    for (text, name, sounds) in [
        ("zongjie", "钟杰.docx", "z/zh"),
        ("cangcheng", "长城.docx", "c/ch"),
        ("sanghai", "上海.docx", "s/sh"),
        ("chenji", "成绩.docx", "en/eng"),
        ("yinyi", "英译.docx", "in/ing"),
        ("liunai", "牛奶.docx", "n/l"),
        ("fanggan", "饭感.docx", "an/ang"),
    ] {
        let query = Query::with(text, &with(&[sounds]));
        assert_eq!(
            found(&query, name),
            Some(MatchMethod::SimilarSound),
            "{text} | {name}"
        );
        assert!(query.may_match_loosely(Name::new(name).fingerprint()));
        // Alone, so that no other kind of match hides a mistake.
        let short = Query::with("zi si", &with(&["z/zh", "s/sh"]));
        assert!(short.may_match_loosely(Name::new("只是.txt").fingerprint()));
        // Without it, another kind of error at best.
        let query = Query::with(text, &with(&[]));
        let strict = query.find(&Name::new(name));
        assert!(strict.is_none(), "{text} | {name}");
    }
    let none = Query::with("cangcheng", &with(&["en/eng"]));
    assert_eq!(found(&none, "上城.docx"), None);
}

#[test]
fn long_and_unusual_text_is_treated_as_one_piece() {
    // More words than anybody types are only looked for in their order.
    let many: Vec<String> = (0..17).map(|i| format!("w{i}")).collect();
    let (text, name) = (many.join(" "), many.join("_"));
    let backwards: Vec<&str> = many.iter().rev().map(String::as_str).collect();
    let query = Query::new(&text);
    assert!(query.find(&Name::new(&name)).is_some());
    assert!(query.find(&Name::new(&backwards.join(" "))).is_none());
    // Symbols at the start may be left out like all others.
    assert!(Query::new("(2").find(&Name::new("(-2) a.txt")).is_some());
    assert!(Query::new("NǙER").find(&Name::new("女儿.jpg")).is_some());
    assert!(Query::new("ΟΔΟΣ").find(&Name::new("οδος.txt")).is_some());
}

/// Both forms of a character count as one, also before a name is looked at.
#[test]
fn all_forms_of_a_character_are_found() {
    for all_readings in [true, false] {
        let options = Options {
            all_readings,
            ..Options::default()
        };
        for pair in include_str!("../data/simplified.txt").lines() {
            let mut forms = pair.chars();
            let (other, usual) = (forms.next().unwrap(), forms.next().unwrap());
            let name = Name::new(&format!("{other}石.jpg"));
            let query = Query::with(&format!("{usual}石"), &options);
            assert!(query.find(&name).is_some(), "{pair}");
            assert!(query.may_match(name.fingerprint()), "{pair}");
            // `时` sounds like `石`.
            let query = Query::with(&format!("{usual}时"), &options);
            let found = query.find_loosely(&name).map(|found| found.method);
            assert_eq!(found, Some(MatchMethod::SimilarSound), "{pair}");
            assert!(query.may_match_loosely(name.fingerprint()), "{pair}");
        }
    }
}

/// The name's characters with their readings: `项[x]iàng 目[]mù`.
fn explained(query: &Query, name: &str) -> String {
    let units: Vec<u16> = name.encode_utf16().collect();
    let readings = query.readings(&Name::new(name)).into_iter().map(|reading| {
        let character = &units[reading.range.start as usize..reading.range.end as usize];
        let pinyin: Vec<u16> = reading.pinyin.encode_utf16().collect();
        assert!(reading.typed.len() <= 1, "{reading:?}");
        let typed = reading.typed.first().map_or(0, |typed| {
            assert!(typed.start == 0 && typed.end > 0, "{reading:?}");
            typed.end as usize
        });
        let text = String::from_utf16_lossy;
        let (typed, rest) = pinyin.split_at(typed);
        format!("{}[{}]{}", text(character), text(typed), text(rest))
    });
    match readings.collect::<Vec<_>>() {
        none if none.is_empty() => "-".into(),
        readings => readings.join(" "),
    }
}

#[test]
fn matches_by_sound_are_explained() {
    let mut failures = vec![];
    let mut count = 0;
    for case in cases(include_str!("cases/readings.txt")) {
        let [text, name, readings] = case[..] else {
            panic!("three fields: {case:?}");
        };
        count += 1;
        let is = explained(&Query::new(text), name);
        if is != readings {
            failures.push(format!("{text} | {name}: {is}, not {readings}"));
        }
    }
    assert!(count >= 120, "{count} cases");
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn explanations_follow_the_options() {
    let with = |pinyin, all_readings, sounds: &[&str]| Options {
        pinyin,
        all_readings,
        sounds: sounds.iter().map(|&sound| sound.into()).collect(),
    };
    for (options, text, name, readings) in [
        (with(false, true, &["z/zh"]), "xm", "项目.docx", "-"),
        (with(false, true, &["z/zh"]), "向目", "项目.docx", "-"),
        (with(true, false, &[]), "chongqing", "重庆.docx", "-"),
        (
            with(true, false, &[]),
            "zhongqing",
            "重庆.docx",
            "重[zhòng] 庆[qìng]",
        ),
        // Only the usual reading of `绿` counts, and `u` means its `ü`.
        (with(true, false, &[]), "luse", "绿色.png", "绿[lǜ] 色[sè]"),
        (with(true, true, &[]), "zongjie", "钟杰.docx", "-"),
        (
            with(true, true, &["n/l"]),
            "liunai",
            "牛奶.docx",
            "牛[niú] 奶[nǎi]",
        ),
        (
            with(true, true, &["n/l"]),
            "lnai",
            "牛奶.docx",
            "牛[n]iú 奶[nǎi]",
        ),
        (
            with(true, true, &["an/ang"]),
            "fanggan",
            "饭感.docx",
            "饭[fàn] 感[gǎn]",
        ),
        // `z` stands for `zh` only where the two sound the same.
        (
            with(true, true, &["s/sh"]),
            "zsanghai",
            "中上海.jpg",
            "中[z]hōng 上[shàng] 海[hǎi]",
        ),
        // The syllable is not complete.
        (
            with(true, true, &["z/zh"]),
            "mingzon",
            "明中.txt",
            "明[míng] 中[zhōn]g",
        ),
    ] {
        let is = explained(&Query::with(text, &options), name);
        assert_eq!(is, readings, "{text} | {name}");
    }
}

#[test]
fn explanations_agree_with_the_highlight() {
    let mut state = 0xA076_1D64_78BD_642F_u64;
    let mut random = |below: usize| {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        (state >> 20) as usize % below
    };
    // Pieces of names with ways to type them, also wrong ones.
    let parts: [(&str, &[&str]); 21] = [
        ("项", &["xiang", "x", "向", "xian", "项"]),
        ("目", &["mu", "m", "木"]),
        ("重", &["zhong", "chong", "z", "c", "zh", "虫", "zon"]),
        ("庆", &["qing", "q", "qin"]),
        ("绿", &["lv", "lu", "lyu", "nü", "l"]),
        ("總", &["zong", "z", "zhong", "zh", "总"]),
        ("结", &["jie", "j", "节"]),
        ("行", &["xing", "hang", "x", "h", "han"]),
        ("女", &["nü", "nv", "nu", "n", "lv"]),
        ("〇", &["ling", "l", "lin", "零"]),
        ("𬭎", &["hong", "h", "红"]),
        ("嗯", &["ng", "en", "n"]),
        ("诶", &["ei", "e"]),
        ("x", &["x"]),
        ("an", &["an", "a", "ang"]),
        ("_", &["_", " ", ""]),
        (" ", &[" ", "'", ""]),
        (".", &[".", ""]),
        ("2", &["2"]),
        ("😀", &["", "😀"]),
        ("e\u{301}", &["e"]),
    ];
    // The letters of a reading as they were typed.
    let plain = |c: char| {
        let toned = [
            "aāáǎà",
            "eēéěèêếề",
            "iīíǐì",
            "oōóǒò",
            "uūúǔù",
            "üǖǘǚǜ",
            "nńňǹ",
        ];
        let base = toned.iter().find(|all| all.contains(c));
        base.and_then(|all| all.chars().next()).unwrap_or(c)
    };
    let options = [
        Options::default(),
        Options {
            all_readings: false,
            ..Options::default()
        },
        Options {
            sounds: ["n/l", "hu/f", "an/ang", "z/zh"].map(String::from).to_vec(),
            ..Options::default()
        },
        Options {
            pinyin: false,
            ..Options::default()
        },
    ];
    let mut counts = [0; 4];
    let mut compared = 0;
    for _ in 0..5_000 {
        let pieces: Vec<_> = (0..1 + random(5))
            .map(|_| parts[random(parts.len())])
            .collect();
        let name: String = pieces.iter().map(|piece| piece.0).collect();
        let start = random(pieces.len());
        let text: String = pieces[start..]
            .iter()
            .take(1 + random(4))
            .map(|(_, ways)| ways[random(ways.len())])
            .collect();
        let which = random(options.len());
        let query = Query::with(&text, &options[which]);
        let prepared = Name::new(&name);
        let readings = query.readings(&prepared);
        let marked = query.highlight(&prepared);
        let case = format!("{text} | {name}: {readings:?}, {marked:?}");
        let units: Vec<u16> = name.encode_utf16().collect();
        assert!(
            readings.is_sorted_by(|a, b| a.range.end <= b.range.start),
            "{case}"
        );
        for reading in &readings {
            let range = reading.range;
            let covers = |mark: &TextRange| mark.start <= range.start && range.end <= mark.end;
            assert!(marked.iter().any(covers), "{case}");
            assert!(range.start < range.end, "{case}");
            let character = &units[range.start as usize..range.end as usize];
            assert!(String::from_utf16(character).is_ok(), "{case}");
            let length = reading.pinyin.encode_utf16().count() as u32;
            assert!(length > 0, "{case}");
            for typed in &reading.typed {
                assert!(typed.start < typed.end && typed.end <= length, "{case}");
            }
        }
        // Every marked character was typed by its sound, unless it was typed as it is.
        let method = query.find(&prepared).map(|found| found.method);
        let method = method.or_else(|| query.find_loosely(&prepared).map(|found| found.method));
        match method {
            Some(
                MatchMethod::PinyinFull
                | MatchMethod::PinyinInitials
                | MatchMethod::PinyinMixed
                | MatchMethod::SimilarSound,
            ) if text.chars().all(|c| c < '\u{3000}') => {
                let chinese = |range: &TextRange| {
                    let units = &units[range.start as usize..range.end as usize];
                    let text = String::from_utf16_lossy(units);
                    text.chars()
                        .filter(|&c| c >= '\u{3000}' && c != '😀')
                        .count()
                };
                let marked: usize = marked.iter().map(chinese).sum();
                assert_eq!(readings.len(), marked, "{case}");
                let latin = name
                    .chars()
                    .any(|c| c.is_ascii_alphanumeric() || c == '\u{301}');
                if !latin
                    && method != Some(MatchMethod::SimilarSound)
                    && text.chars().all(char::is_alphabetic)
                {
                    // Together, the letters are what was typed.
                    let letters = readings.iter().flat_map(|reading| {
                        let typed = reading.typed.first().map_or(0, |typed| typed.end);
                        reading.pinyin.chars().take(typed as usize).map(plain)
                    });
                    let same = |(a, b): (char, char)| a == b || a == 'ü' && b == 'v';
                    let count = letters.clone().count();
                    let typed = text.replace("lyu", "lü");
                    assert_eq!(count, typed.chars().count(), "{case}");
                    assert!(letters.zip(typed.chars()).all(same), "{case}");
                    compared += 1;
                }
            }
            Some(MatchMethod::PinyinMixed) => assert!(!readings.is_empty(), "{case}"),
            Some(MatchMethod::Exact | MatchMethod::Prefix) | None => {
                assert!(readings.is_empty(), "{case}");
            }
            _ => {}
        }
        counts[which] += usize::from(!readings.is_empty());
    }
    let [all, usual, sounds, off] = counts;
    assert!(all.min(usual).min(sounds) > 200 && off == 0, "{counts:?}");
    assert!(compared > 200, "{compared}");
}
