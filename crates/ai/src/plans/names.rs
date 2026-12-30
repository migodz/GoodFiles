//! Composes names from rules. Reads and changes nothing.

use crate::asking;
use crate::clock::Date;
use gf_contracts::ai::{DateFormat, NameRule, Renumbered};
use gf_contracts::{ErrorCode, FileKind, TimestampMs};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// NTFS counts UTF-16 units.
const LONGEST: usize = 255;
/// Of a part or folder name that a model wrote, in characters.
const LONGEST_LABEL: usize = 60;
const MOST_RULES: usize = 20;

/// What the rules can use of a file.
#[derive(Debug, Clone, Default)]
pub struct Source {
    pub folder: PathBuf,
    /// Written as [`gf_contracts::path`] says.
    pub name: String,
    pub taken_ms: Option<TimestampMs>,
    pub modified_ms: Option<TimestampMs>,
    pub label: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Wish<'a> {
    Rules,
    /// Named by the user.
    Own(&'a str),
    /// The current name stays, and other items must not get it.
    Keep,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Named {
    pub name: String,
    pub renumbered: Option<Renumbered>,
    pub problem: Option<ErrorCode>,
}

/// The names in some folders. Windows takes names for the same that differ only in case.
#[derive(Debug, Clone, Default)]
pub struct Existing(HashMap<PathBuf, HashMap<String, String>>);

impl Existing {
    pub fn insert(&mut self, folder: PathBuf, names: impl IntoIterator<Item = String>) {
        let names = names.into_iter().map(|name| (key(&name), name));
        self.0.insert(folder, names.collect());
    }

    pub fn add(&mut self, folder: &Path, name: &str) {
        let names = self.0.entry(folder.to_owned()).or_default();
        names.insert(key(name), name.to_owned());
    }

    pub fn remove(&mut self, folder: &PathBuf, name: &str) {
        if let Some(names) = self.0.get_mut(folder) {
            names.remove(&key(name));
        }
    }

    pub fn get(&self, folder: &PathBuf, name: &str) -> Option<&str> {
        let names = self.0.get(folder)?;
        names.get(&key(name)).map(String::as_str)
    }
}

pub fn are_valid(rules: &[NameRule]) -> bool {
    let numbers = rules
        .iter()
        .filter(|rule| matches!(rule, NameRule::Number { .. }));
    let each = rules.iter().all(|rule| match rule {
        NameRule::Number { digits } => (1..=6).contains(digits),
        NameRule::Text { text } => text.encode_utf16().count() <= LONGEST,
        _ => true,
    });
    each && rules.len() <= MOST_RULES && numbers.count() <= 1
}

/// Names for all sources, in their order. All renames take effect together, so the names that
/// the sources have now are free for others, except those that stay. `existing` holds all names
/// in the folders of the sources.
pub fn compose(
    sources: &[Source],
    wishes: &[Wish],
    rules: &[NameRule],
    mut existing: Existing,
    day_of: impl Fn(TimestampMs) -> Option<Date>,
) -> Vec<Named> {
    let drafts: Vec<Draft> = sources
        .iter()
        .zip(wishes)
        .map(|(source, wish)| match wish {
            Wish::Rules => Draft::new(source, rules, &day_of),
            Wish::Own(name) if *name != source.name => Draft::Own(name),
            Wish::Own(_) | Wish::Keep => Draft::Keep,
        })
        .collect();
    for (source, draft) in sources.iter().zip(&drafts) {
        if !matches!(draft, Draft::Keep) {
            existing.remove(&source.folder, &source.name);
        }
    }
    let mut names = Names {
        sources,
        drafts: &drafts,
        existing,
        named: vec![None; sources.len()],
        holders: HashMap::new(),
        counts: HashMap::new(),
    };
    for turn in 0..3 {
        let its = (0..sources.len()).filter(|index| drafts[*index].turn() == turn);
        let mut stay: Vec<usize> = its.filter(|index| names.name(*index)).collect();
        while let Some(index) = stay.pop() {
            stay.extend(names.stays(index));
        }
    }
    names.named.into_iter().flatten().collect()
}

/// The names that were given so far.
struct Names<'a> {
    sources: &'a [Source],
    drafts: &'a [Draft<'a>],
    /// Of all items that keep their name.
    existing: Existing,
    named: Vec<Option<Named>>,
    /// Who was the first to get a name.
    holders: HashMap<(&'a Path, String), usize>,
    /// The last number of a group.
    counts: HashMap<String, u32>,
}

impl Names<'_> {
    /// Names one item. Returns whether that is a problem, so that the item keeps its name.
    fn name(&mut self, index: usize) -> bool {
        let source = &self.sources[index];
        let named = match &self.drafts[index] {
            Draft::Keep => {
                self.existing.add(&source.folder, &source.name);
                Named::plain(source.name.clone())
            }
            Draft::Own(name) => self.fixed((*name).to_owned(), source),
            Draft::Rules { parts, extension } => match group(parts) {
                Some(group) => self.next(group, parts, extension, source),
                None => self.fixed(join(parts, 0, extension), source),
            },
        };
        let holder = (&*source.folder, key(&named.name));
        self.holders.entry(holder).or_insert(index);
        let problem = named.problem.is_some();
        self.named[index] = Some(named);
        problem
    }

    fn is_held(&self, source: &Source, name: &str) -> bool {
        self.holders.contains_key(&(&*source.folder, key(name)))
    }

    fn fixed(&self, name: String, source: &Source) -> Named {
        let taken =
            self.existing.get(&source.folder, &name).is_some() || self.is_held(source, &name);
        let taken = taken.then_some(ErrorCode::AlreadyExists);
        Named {
            problem: check(&name).err().or(taken),
            ..Named::plain(name)
        }
    }

    fn next(&mut self, group: String, parts: &[Piece], extension: &str, source: &Source) -> Named {
        let mut count = self.counts.get(&group).copied().unwrap_or(0);
        let mut first_taken = None;
        let name = loop {
            // Ends, because there are fewer names than numbers.
            count = count.saturating_add(1);
            let name = join(parts, count, extension);
            if let Some(taken) = self.existing.get(&source.folder, &name) {
                first_taken.get_or_insert_with(|| taken.to_owned());
            } else if !self.is_held(source, &name) || count == u32::MAX {
                break name;
            }
        };
        self.counts.insert(group, count);
        Named {
            problem: check(&name).err().filter(|_| name != source.name),
            renumbered: first_taken.map(|existing| Renumbered {
                existing,
                number: count,
            }),
            name,
        }
    }

    /// An item keeps its name because of a problem. Returns whoever was to get that name and now
    /// has a problem too.
    fn stays(&mut self, index: usize) -> Option<usize> {
        let source = &self.sources[index];
        self.existing.add(&source.folder, &source.name);
        let holder = (&*source.folder, key(&source.name));
        let other = *self.holders.get(&holder)?;
        let named = self.named[other].as_mut()?;
        if other == index || named.problem.is_some() {
            return None;
        }
        named.problem = Some(ErrorCode::AlreadyExists);
        Some(other)
    }
}

/// Names with the same group are counted together. `None` without a number.
fn group(parts: &[Piece]) -> Option<String> {
    let texts: Vec<&str> = parts.iter().filter_map(Piece::text).collect();
    (texts.len() < parts.len()).then(|| key(&texts.join("_")))
}

impl Named {
    fn plain(name: String) -> Self {
        Self {
            name,
            renumbered: None,
            problem: None,
        }
    }
}

enum Draft<'a> {
    Rules {
        parts: Vec<Piece>,
        extension: String,
    },
    Own(&'a str),
    Keep,
}

enum Piece {
    Text(String),
    Number(u8),
}

impl Piece {
    fn text(&self) -> Option<&str> {
        match self {
            Self::Text(text) => Some(text),
            Self::Number(_) => None,
        }
    }
}

impl<'a> Draft<'a> {
    fn new(
        source: &Source,
        rules: &[NameRule],
        day_of: impl Fn(TimestampMs) -> Option<Date>,
    ) -> Self {
        let (stem, extension) = split(&source.name);
        let date = |ms: Option<TimestampMs>, format: &DateFormat| {
            let date = day_of(ms?)?;
            let Date { year, month, day } = date;
            Some(match format {
                DateFormat::Dashes => date.to_string(),
                DateFormat::Compact => format!("{year:04}{month:02}{day:02}"),
                DateFormat::Month => format!("{year:04}-{month:02}"),
                DateFormat::Year => format!("{year:04}"),
            })
        };
        let mut parts: Vec<Piece> = rules
            .iter()
            .filter_map(|rule| {
                let text = match rule {
                    NameRule::Number { digits } => return Some(Piece::Number(*digits)),
                    NameRule::Taken { format } => date(source.taken_ms, format)?,
                    NameRule::Modified { format } => date(source.modified_ms, format)?,
                    NameRule::Content => source.label.clone()?,
                    NameRule::Original => without_broken(stem),
                    NameRule::Text { text } => text.clone(),
                };
                let text = text.trim().trim_end_matches(['.', ' ']);
                (!text.is_empty()).then(|| Piece::Text(text.to_owned()))
            })
            .collect();
        if parts.is_empty() {
            return Self::Keep;
        }
        if extension.is_empty() {
            // Nothing that the rules put together may look like an extension.
            for (index, part) in parts.iter_mut().enumerate() {
                if let Piece::Text(text) = part {
                    let start = usize::from(index == 0 && text.starts_with('.'));
                    text.replace_range(start.., &text[start..].replace('.', "_"));
                }
            }
        }
        shorten(&mut parts, extension.encode_utf16().count());
        if group(&parts).is_none() && join(&parts, 0, extension) == source.name {
            return Self::Keep;
        }
        Self::Rules {
            parts,
            extension: extension.to_owned(),
        }
    }

    /// What stays gets its name first, then what the user wrote, then what the rules make.
    fn turn(&self) -> u8 {
        match self {
            Self::Keep => 0,
            Self::Own(_) => 1,
            Self::Rules { .. } => 2,
        }
    }
}

/// Takes from the longest part until the name fits, with room for the longest number.
fn shorten(parts: &mut [Piece], extension: usize) {
    let length = |part: &Piece| match part {
        Piece::Text(text) => text.encode_utf16().count(),
        Piece::Number(_) => 10,
    };
    loop {
        // One more for the character that keeps a device name away.
        let all = parts.iter().map(|part| length(part) + 1).sum::<usize>() + extension;
        let longest = parts
            .iter_mut()
            .filter(|part| part.text().is_some_and(|text| text.chars().count() > 1))
            .max_by_key(|part| length(part));
        let Some(Piece::Text(text)) = longest.filter(|_| all > LONGEST) else {
            return;
        };
        text.pop();
        text.truncate(text.trim_end_matches(['.', ' ']).len());
    }
}

fn join(parts: &[Piece], number: u32, extension: &str) -> String {
    let parts: Vec<String> = parts
        .iter()
        .map(|part| match part {
            Piece::Text(text) => text.clone(),
            Piece::Number(digits) => format!("{number:0width$}", width = usize::from(*digits)),
        })
        .collect();
    let name = parts.join("_") + extension;
    if is_device(&name) {
        format!("_{name}")
    } else {
        name
    }
}

/// The name without its extension, and the extension with its dot.
pub fn split(name: &str) -> (&str, &str) {
    match name.rfind('.') {
        Some(dot) if dot > 0 => name.split_at(dot),
        _ => (name, ""),
    }
}

/// Without the units that are no characters and stand in a name as `<D83D>`.
fn without_broken(name: &str) -> String {
    let mut rest = name;
    let mut text = String::new();
    while let Some(start) = rest.find('<') {
        text.push_str(&rest[..start]);
        rest = rest[start..]
            .find('>')
            .map_or("", |end| &rest[start + end + 1..]);
    }
    text + rest
}

/// Windows ignores the letter case. The few letters for which it follows other rules than
/// Unicode are left to `ops`, which refuses a name that is taken.
pub fn key(name: &str) -> String {
    name.chars()
        .map(|c| {
            let mut upper = c.to_uppercase();
            match (upper.next(), upper.next()) {
                (Some(upper), None) => upper,
                _ => c,
            }
        })
        .collect()
}

/// The same rules as in `ops`, so that the interface can show the problem at once.
pub fn check(name: &str) -> Result<(), ErrorCode> {
    let invalid = |c: char| c < ' ' || r#"<>:"/\|?*"#.contains(c);
    if name.is_empty() || name.contains(invalid) || name.ends_with([' ', '.']) || is_device(name) {
        return Err(ErrorCode::InvalidName);
    }
    if name.encode_utf16().count() > LONGEST {
        return Err(ErrorCode::PathTooLong);
    }
    Ok(())
}

fn is_device(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or(name).trim_end_matches(' ');
    let stem = stem.to_ascii_uppercase();
    if ["CON", "PRN", "AUX", "NUL", "CONIN$", "CONOUT$"].contains(&stem.as_str()) {
        return true;
    }
    let number = stem.strip_prefix("COM").or(stem.strip_prefix("LPT"));
    number.is_some_and(|number| {
        let mut digits = number.chars();
        digits.next().is_some_and(|c| "123456789¹²³".contains(c)) && digits.next().is_none()
    })
}

/// What a model wrote as part of a name, or as the name of a folder, in a form that Windows
/// accepts and that looks like what it is. `None` when nothing is left.
pub fn clean(text: &str) -> Option<String> {
    let mut clean = String::new();
    for c in asking::visible(text).take(LONGEST_LABEL) {
        let c = if r#"<>:"/\|?*"#.contains(c) { ' ' } else { c };
        if c.is_whitespace() {
            if !clean.ends_with(' ') {
                clean.push(' ');
            }
        } else {
            clean.push(c);
        }
    }
    // At the start, `.` and `~` mark files that applications hide or delete.
    let clean = clean
        .trim_start_matches([' ', '.', '~', '$'])
        .trim_end_matches([' ', '.']);
    match clean {
        "" => None,
        name if is_device(name) => Some(format!("_{name}")),
        name => Some(name.to_owned()),
    }
}

/// As [`clean`], without the extension that a model wrote although it should not. `invoice.pdf`
/// would make another kind of file look like a document.
pub fn label(text: &str) -> Option<String> {
    let mut label = clean(text)?;
    loop {
        let (stem, extension) = split(&label);
        let kind = FileKind::of_extension(extension.trim_start_matches('.'));
        if kind == FileKind::Other {
            return Some(label);
        }
        label = clean(stem)?;
    }
}

/// A sentence that a model wrote, on one line.
pub fn sentence(text: &str) -> Option<String> {
    Some(asking::line(text, 400)).filter(|text| !text.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    const OCTOBER: i64 = 1_792_281_600_000; // 2026-10-18 00:00 UTC

    fn source(name: &str) -> Source {
        Source {
            folder: "/f".into(),
            name: name.into(),
            ..Source::default()
        }
    }

    fn photo(name: &str, label: &str) -> Source {
        Source {
            taken_ms: Some(OCTOBER),
            label: Some(label.into()),
            ..source(name)
        }
    }

    fn existing(names: &[&str]) -> Existing {
        let mut existing = Existing::default();
        existing.insert("/f".into(), names.iter().map(|name| (*name).to_owned()));
        existing
    }

    fn rules() -> Vec<NameRule> {
        let format = DateFormat::Dashes;
        vec![
            NameRule::Taken { format },
            NameRule::Content,
            NameRule::Number { digits: 2 },
        ]
    }

    fn names(named: &[Named]) -> Vec<&str> {
        named.iter().map(|named| &*named.name).collect()
    }

    #[test]
    fn parts_are_joined_and_the_same_ones_counted() {
        let sources = [
            photo("a.JPG", "建筑"),
            photo("b.jpg", "人像"),
            photo("c.png", "建筑"),
            // No date.
            Source {
                label: Some("建筑".into()),
                ..source("d.jpg")
            },
            source("e"),
        ];
        let named = compose(
            &sources,
            &[Wish::Rules; 5],
            &rules(),
            Existing::default(),
            Date::of,
        );
        assert_eq!(
            names(&named),
            [
                "2026-10-18_建筑_01.JPG",
                "2026-10-18_人像_01.jpg",
                "2026-10-18_建筑_02.png",
                "建筑_01.jpg",
                "01"
            ]
        );
        assert!(named.iter().all(|named| named.problem.is_none()));
    }

    #[test]
    fn dates_have_the_day_of_the_user() {
        let day = |ms| Date::of(ms + 9 * 3_600_000);
        let late = Source {
            modified_ms: Some(OCTOBER - 1),
            ..source("a.txt")
        };
        for (format, expected) in [
            (DateFormat::Dashes, "2026-10-18.txt"),
            (DateFormat::Compact, "20261018.txt"),
            (DateFormat::Month, "2026-10.txt"),
            (DateFormat::Year, "2026.txt"),
        ] {
            let rules = [NameRule::Modified { format }];
            let none = Existing::default();
            let named = compose(
                std::slice::from_ref(&late),
                &[Wish::Rules],
                &rules,
                none,
                day,
            );
            assert_eq!(named[0].name, expected);
        }
    }

    #[test]
    fn numbers_go_on_after_names_that_others_have() {
        let sources = [
            photo("a.jpg", "x"),
            photo("b.jpg", "x"),
            photo("c.jpg", "x"),
        ];
        let others = existing(&["a.jpg", "b.jpg", "c.jpg", "2026-10-18_X_02.JPG"]);
        let named = compose(&sources, &[Wish::Rules; 3], &rules(), others, Date::of);
        assert_eq!(
            names(&named),
            [
                "2026-10-18_x_01.jpg",
                "2026-10-18_x_03.jpg",
                "2026-10-18_x_04.jpg"
            ]
        );
        let renumbered = Renumbered {
            existing: "2026-10-18_X_02.JPG".into(),
            number: 3,
        };
        assert_eq!(named[1].renumbered, Some(renumbered));
        assert_eq!(named[2].renumbered, None);
    }

    #[test]
    fn a_name_that_an_item_of_the_plan_gives_up_is_free() {
        let sources = [source("1.txt"), source("2.txt"), source("3.txt")];
        let rules = [NameRule::Number { digits: 1 }];
        let all = ["1.txt", "2.txt", "3.txt"];
        let wishes = [Wish::Keep, Wish::Rules, Wish::Rules];
        let named = compose(&sources, &wishes, &rules, existing(&all), Date::of);
        assert_eq!(names(&named), ["1.txt", "2.txt", "3.txt"]);
        let wishes = [Wish::Own("3.txt"), Wish::Rules, Wish::Rules];
        let named = compose(&sources, &wishes, &rules, existing(&all), Date::of);
        assert_eq!(names(&named), ["3.txt", "1.txt", "2.txt"]);
        assert!(named.iter().all(|named| named.problem.is_none()));
    }

    #[test]
    fn problems_are_told() {
        let sources = [source("a.txt"), source("b.txt"), source("c.txt")];
        let all = existing(&["a.txt", "b.txt", "c.txt", "other.txt"]);
        let own = |names: [&'static str; 3]| names.map(Wish::Own);
        let problems = |wishes: &[Wish], rules: &[NameRule]| {
            let named = compose(&sources, wishes, rules, all.clone(), Date::of);
            named.into_iter().map(|n| n.problem).collect::<Vec<_>>()
        };
        assert_eq!(
            problems(&own(["OTHER.txt", "same", "SAME"]), &[]),
            [
                Some(ErrorCode::AlreadyExists),
                None,
                Some(ErrorCode::AlreadyExists)
            ]
        );
        let long: &'static str = "x".repeat(256).leak();
        assert_eq!(
            problems(&own(["", "a/b", long]), &[]),
            [
                Some(ErrorCode::InvalidName),
                Some(ErrorCode::InvalidName),
                Some(ErrorCode::PathTooLong)
            ]
        );
        let text = |text: &str| NameRule::Text { text: text.into() };
        assert_eq!(
            problems(&[Wish::Rules; 3], &[text("same")]),
            [
                None,
                Some(ErrorCode::AlreadyExists),
                Some(ErrorCode::AlreadyExists)
            ]
        );
        assert_eq!(
            problems(&[Wish::Rules; 3], &[text("a:b"), NameRule::Original]),
            [Some(ErrorCode::InvalidName); 3]
        );
        // Nothing to make a name of.
        let named = compose(
            &sources,
            &[Wish::Rules; 3],
            &[NameRule::Content, text(" . ")],
            all,
            Date::of,
        );
        assert_eq!(names(&named), ["a.txt", "b.txt", "c.txt"]);
    }

    #[test]
    fn rules_are_checked() {
        let number = |digits| NameRule::Number { digits };
        assert!(are_valid(&[NameRule::Content, number(6)]));
        for wrong in [vec![number(0)], vec![number(7)], vec![number(1), number(2)]] {
            assert!(!are_valid(&wrong));
        }
    }

    #[test]
    fn what_a_model_writes_becomes_a_harmless_part() {
        for (text, expected) in [
            ("建筑", Some("建筑")),
            (" a\n\tb ", Some("a b")),
            (r"..\..\Windows/System32", Some("Windows System32")),
            ("photo\u{202E}gpj.exe", Some("photogpj.exe")),
            ("NUL", Some("_NUL")),
            ("com1.txt", Some("_com1.txt")),
            ("~gf-1", Some("gf-1")),
            ("...", None),
            ("\u{200B}", None),
        ] {
            assert_eq!(clean(text).as_deref(), expected, "{text:?}");
        }
        assert_eq!(clean(&"长".repeat(500)).unwrap().chars().count(), 60);
    }

    #[test]
    fn names_with_broken_characters_lose_only_those() {
        let rules = [NameRule::Original, NameRule::Text { text: "x".into() }];
        let named = compose(
            &[source("a<D83D>b.txt")],
            &[Wish::Rules],
            &rules,
            Existing::default(),
            Date::of,
        );
        assert_eq!(named[0].name, "ab_x.txt");
        assert_eq!(named[0].problem, None);
    }

    #[test]
    fn rules_neither_add_nor_hide_an_extension() {
        let rules = [NameRule::Content, NameRule::Original];
        for (name, label, expected) in [
            ("invoice", "report.exe", "report_exe_invoice"),
            (".profile", "a.b", "a_b__profile"),
            ("a.pdf", "x.v2", "x.v2_a.pdf"),
        ] {
            let sources = [photo(name, label)];
            let named = compose(
                &sources,
                &[Wish::Rules],
                &rules,
                Existing::default(),
                Date::of,
            );
            assert_eq!(names(&named), [expected]);
            assert_eq!(split(expected).1, split(name).1);
        }
        let rules = [NameRule::Original, NameRule::Number { digits: 1 }];
        let sources = [source(".profile"), source("a")];
        let wishes = [Wish::Rules, Wish::Own("a.txt")];
        let named = compose(&sources, &wishes, &rules, Existing::default(), Date::of);
        assert_eq!(names(&named), [".profile_1", "a.txt"]);
    }

    #[test]
    fn a_name_that_stays_belongs_to_nobody_else() {
        const TAKEN: Option<ErrorCode> = Some(ErrorCode::AlreadyExists);
        const INVALID: Option<ErrorCode> = Some(ErrorCode::InvalidName);
        let named = |names: &[&str], wishes: &[Wish], rules: &[NameRule]| {
            let sources: Vec<_> = names.iter().map(|name| source(name)).collect();
            let named = compose(&sources, wishes, rules, existing(names), Date::of);
            named
                .into_iter()
                .map(|named| (named.name, named.problem))
                .collect::<Vec<_>>()
        };
        let own = |wishes: &[&'static str]| wishes.iter().map(|w| Wish::Own(w)).collect::<Vec<_>>();
        let problems = |names: &[&str], wishes: &[&'static str]| {
            let named = named(names, &own(wishes), &[]);
            named.into_iter().map(|(_, p)| p).collect::<Vec<_>>()
        };
        let all = ["a.txt", "b.txt", "c.txt"];
        // The second one is not renamed.
        assert_eq!(
            problems(&all, &["b.txt", "b.txt", "x"]),
            [TAKEN, None, None]
        );
        assert_eq!(
            problems(&all, &["b.txt", "a:b", "x"]),
            [TAKEN, INVALID, None]
        );
        let long: &'static str = "x".repeat(256).leak();
        let too_long = Some(ErrorCode::PathTooLong);
        assert_eq!(
            problems(&all, &["b.txt", long, "x"]),
            [TAKEN, too_long, None]
        );
        // The third one stays, so the second one does, and then the first one does.
        assert_eq!(
            problems(&all, &["b.txt", "c.txt", ""]),
            [TAKEN, TAKEN, INVALID]
        );
        // A name that Windows does not accept is no problem when it stays.
        assert_eq!(problems(&["a.", "b"], &["a.", "a."]), [None, INVALID]);

        let digit = [NameRule::Number { digits: 1 }];
        let wishes = [Wish::Rules, Wish::Own("?")];
        let numbered = named(&["a.txt", "1.txt"], &wishes, &digit);
        assert_eq!(numbered, [("2.txt".into(), None), ("?".into(), INVALID)]);
        let numbered = named(&["1.t?t", "a.t?t"], &[Wish::Rules; 2], &digit);
        assert_eq!(
            numbered,
            [("1.t?t".into(), None), ("2.t?t".into(), INVALID)]
        );
    }

    /// Small numbers that look random and are the same in every run.
    struct Dice(u64);

    impl Dice {
        fn roll(&mut self, sides: usize) -> usize {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            (self.0 % sides as u64) as usize
        }

        fn pick<T: Clone>(&mut self, of: &[T]) -> T {
            of[self.roll(of.len())].clone()
        }
    }

    #[test]
    fn no_two_items_ever_get_the_same_name() {
        let long = "很长的名称".repeat(60);
        let labels = [
            "a",
            "A",
            "NUL",
            "1",
            "a_1",
            "../x",
            "\u{202E}b",
            &long,
            " ",
            "b.",
        ];
        let endings = ["", ".txt", ".TXT", ".jpg", ".b?d"];
        let mut dice = Dice(0x1234_5678_9ABC_DEF1);
        for round in 0..3_000 {
            let mut all: Vec<String> = vec![];
            for _ in 0..12 {
                let stem =
                    dice.pick(&["a", "a_1", "a_01", "A_2", "1", "2", "_NUL", "b", "02", "c"]);
                let name = format!("{stem}{}", dice.pick(&endings));
                if !all.iter().any(|other| key(other) == key(&name)) {
                    all.push(name);
                }
            }
            let sources: Vec<Source> = all[..all.len() / 2 + 1]
                .iter()
                .map(|name| Source {
                    label: clean(dice.pick(&labels)),
                    taken_ms: dice.pick(&[None, Some(OCTOBER), Some(i64::MAX)]),
                    ..source(name)
                })
                .collect();
            let long = "x".repeat(300);
            let mut own = vec!["mine.txt", "MINE.txt", "a_1.txt", "bad?", "", &long];
            own.extend(all.iter().map(String::as_str));
            let few = dice.roll(5) + 2;
            let wishes: Vec<Wish> = sources
                .iter()
                .map(|_| match dice.roll(few) {
                    0 => Wish::Keep,
                    1 => Wish::Own(dice.pick(&own)),
                    _ => Wish::Rules,
                })
                .collect();
            let format = DateFormat::Year;
            let mut rules = vec![
                NameRule::Content,
                NameRule::Original,
                NameRule::Taken { format },
                NameRule::Text { text: "a".into() },
            ];
            rules.retain(|_| dice.roll(2) == 0);
            let numbered = dice.roll(3) > 0;
            if numbered {
                let digits = dice.roll(6) as u8 + 1;
                rules.insert(dice.roll(rules.len() + 1), NameRule::Number { digits });
            }
            let all: Vec<&str> = all.iter().map(String::as_str).collect();
            let named = compose(&sources, &wishes, &rules, existing(&all), Date::of);
            assert_eq!(named.len(), sources.len());

            let mut seen: HashSet<String> = all[sources.len()..].iter().map(|n| key(n)).collect();
            for ((source, named), wish) in sources.iter().zip(&named).zip(&wishes) {
                let valid = check(&named.name).is_ok();
                if named.problem.is_some() {
                    let ruled = numbered && *wish == Wish::Rules;
                    assert!(!ruled || !valid, "{round}: {named:?}");
                    // It is not renamed.
                    let stays = seen.insert(key(&source.name));
                    assert!(stays, "{round}: {source:?} {named:?} {all:?}");
                    continue;
                }
                assert!(valid || named.name == source.name, "{round}: {named:?}");
                assert!(seen.insert(key(&named.name)), "{round}: {named:?} {all:?}");
                if *wish == Wish::Rules {
                    assert_eq!(split(&named.name).1, split(&source.name).1);
                }
            }
        }
    }
}
