//! Cases written from the rules, apart from the implementation. See the files for the format.

use gf_contracts::search::MatchMethod;
use gf_matcher::{Name, Query, Rank};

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
        let found = query.find(&prepared);
        let is = found.map_or("none".into(), |found| {
            serde_json::to_value(found.method)
                .unwrap()
                .as_str()
                .unwrap()
                .to_owned()
        });
        // Names that are only similar are not part of `Query::find`.
        let method = if method == "fuzzy" { "none" } else { method };
        if is != method {
            failures.push(format!("{text} | {name}: {is}, not {method}"));
        } else if found.is_some() {
            assert!(query.may_match(prepared.fingerprint()), "{text} | {name}");
            let is = marked(&query, name);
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

/// Names that only match tolerantly come last in a line; `Query::find` does not find them.
#[test]
fn better_matches_come_first() {
    let mut failures = vec![];
    for case in cases(include_str!("cases/order.txt")) {
        let query = Query::new(case[0]);
        let ranks: Vec<Option<(Rank, MatchMethod)>> = case[1..]
            .iter()
            .map(|name| query.find(&Name::new(name)).map(|m| (m.rank, m.method)))
            .collect();
        let found = ranks.iter().map_while(|rank| *rank);
        let rest = ranks.len() - found.clone().count();
        if !found.is_sorted_by(|a, b| a.0 > b.0)
            || ranks.iter().flatten().count() + rest != ranks.len()
        {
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
    for _ in 0..20_000 {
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
        let possible = if start.is_empty() { inside } else { start };
        let method = found.map(|found| found.method);
        // Which one is best also depends on whether it covers the whole name.
        assert!(
            method.map_or(possible.is_empty(), |method| possible.contains(&method)),
            "{text} | {name}: {method:?}, not {possible:?}"
        );
        *kinds.entry(method.map(|method| method as u8)).or_insert(0) += 1;
        if found.is_some() {
            assert!(query.may_match(prepared.fingerprint()), "{text} | {name}");
            assert!(!query.highlight(&prepared).is_empty(), "{text} | {name}");
        }
    }
    assert!(
        kinds.len() == 4 && kinds.values().all(|&n| n > 100),
        "{kinds:?}"
    );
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
        let longest = [8, 8, 8, 300][random(4)];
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
        assert_eq!(
            ranges.is_empty(),
            query.find(&name).is_none(),
            "{typed:?} | {wide:?}"
        );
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
