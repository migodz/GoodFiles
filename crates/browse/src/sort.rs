//! Which rows are shown, and in what order.

use crate::folder::Folder;
use crate::group::Grouping;
use crate::tags::Tags;
use gf_contracts::FileKind;
use gf_contracts::browse::{ChineseCollation, GroupKey, ListingGroup, SortKey, ViewSpec};
use gf_matcher::{Name, Query};
use gf_runtime::CancelToken;
use rayon::prelude::*;
use std::collections::HashMap;

/// Whether tags play a part in the view.
pub fn needs_tags(view: &ViewSpec) -> bool {
    view.sort == SortKey::Tag || view.group == Some(GroupKey::Tag) || !view.tags.is_empty()
}

/// The rows to show.
pub struct Order {
    /// Numbers of the entries, top to bottom.
    pub rows: Vec<u32>,
    /// Empty without grouping.
    pub groups: Vec<ListingGroup>,
}

/// `query` stands for the text that filters the view. `None` when `cancel` was cancelled.
pub fn order(
    folder: &mut Folder,
    view: &ViewSpec,
    query: Option<&Query>,
    tags: &Tags,
    cancel: &CancelToken,
) -> Option<Order> {
    folder.sort_names(view.collation, cancel)?;
    if view.sort == SortKey::Kind {
        folder.sort_extensions();
    }
    if query.is_some() {
        folder.take_fingerprints();
    }
    let folder = &*folder;
    // By entry, because their names lie in memory in this order, and reading them in any other
    // takes twice as long.
    let select = |text: Text| -> Vec<bool> {
        let shown = Conditions::new(view, text, tags);
        let entries = folder.entries().into_par_iter().with_min_len(PARALLEL);
        let include = |name: &mut Name, entry| {
            // Another key can be pressed while this one is answered.
            !cancel.is_cancelled() && shown.include(folder, entry, name)
        };
        entries.map_init(Name::default, include).collect()
    };
    let mut included = select(query.map_or(Text::Any, Text::Typed));
    // Rows stay in the order of the view, where names that are only similar could come first and
    // nothing would tell them from the others. So they are for when there are no others.
    if let Some(query) = query
        && !included.contains(&true)
    {
        included = select(Text::Similar(query));
    }
    let mut rows: Vec<Row> = folder
        .names_sorted()
        .par_iter()
        .with_min_len(PARALLEL)
        .filter(|&&entry| included[entry as usize])
        .map(|&entry| row(folder, view, tags, entry))
        .collect();
    if view.sort == SortKey::Name && view.descending {
        rows.reverse();
    }
    let mut grouping = Grouping::new(view, tags);
    if let Some(grouping) = &mut grouping {
        for row in &mut rows {
            row.class += grouping.place(folder, row.entry) * 2;
        }
    }
    if cancel.is_cancelled() {
        return None;
    }
    // Rows that are equal here stay in the order of their names.
    let by_key = |a: &Row, b: &Row| (a.class, a.key).cmp(&(b.class, b.key));
    if rows.len() < PARALLEL {
        rows.sort_by(by_key);
    } else {
        rows.par_sort_by(by_key);
    }
    let mut groups = vec![];
    if let Some(grouping) = &mut grouping {
        let mut last = None;
        for (first_row, row) in (0..).zip(&rows) {
            if last.replace(row.class / 2) != Some(row.class / 2) {
                let label = grouping.label(folder, row.entry);
                groups.push(ListingGroup { first_row, label });
            }
        }
    }
    Some(Order {
        rows: rows
            .into_iter()
            .map(|row| folder.number(row.entry))
            .collect(),
        groups,
    })
}

/// Smaller folders are not worth waking other threads for.
pub const PARALLEL: usize = 4096;

struct Row {
    /// The group times two, and one more for files when they are kept apart from folders.
    class: u32,
    key: u64,
    entry: u32,
}

/// The sort key becomes a number.
fn row(folder: &Folder, view: &ViewSpec, tags: &Tags, entry: u32) -> Row {
    let i = entry as usize;
    // Unknown comes before everything else. Flipping the sign bit keeps the order.
    let time = |time: Option<i64>| (time.unwrap_or(i64::MIN) as u64) ^ (1 << 63);
    let key = match view.sort {
        SortKey::Name => 0,
        SortKey::Modified => time(folder.modified_ms(i)),
        SortKey::Created => time(folder.created_ms(i)),
        SortKey::Size => folder.size(i).map_or(0, |size| size + 1),
        SortKey::Kind => {
            u64::from(kind_place(folder.kind(i))) << 32 | u64::from(folder.extension_place(i))
        }
        // Items without a tag are last in both directions.
        SortKey::Tag => match tags.of(entry).first() {
            Some(&position) => u64::from(position) + 1,
            None if view.descending => 0,
            None => u64::MAX,
        },
    };
    let turned = view.descending && view.sort != SortKey::Name;
    Row {
        class: u32::from(view.folders_first && folder.kind(i) != FileKind::Folder),
        key: if turned { !key } else { key },
        entry,
    }
}

/// Place of a kind among the others: as in the type filter of the design, where some kinds
/// share an entry. Kinds that it does not name come before `Other`, which is last.
pub fn kind_place(kind: FileKind) -> u32 {
    match kind {
        FileKind::Folder => 0,
        FileKind::Document => 1,
        FileKind::Pdf => 2,
        FileKind::Spreadsheet => 3,
        FileKind::Presentation => 4,
        FileKind::Text => 5,
        FileKind::Image => 6,
        FileKind::Design => 7,
        FileKind::Audio => 8,
        FileKind::Video => 9,
        FileKind::Archive => 10,
        FileKind::Code => 11,
        FileKind::Font => 12,
        FileKind::Application => 13,
        FileKind::Shortcut => 14,
        FileKind::Other => 15,
    }
}

/// What an item must meet to be shown.
struct Conditions<'a> {
    view: &'a ViewSpec,
    text: Text<'a>,
    /// Positions of the tags of which an item needs one.
    wanted: Vec<u32>,
    tags: &'a Tags,
}

impl<'a> Conditions<'a> {
    fn new(view: &'a ViewSpec, text: Text<'a>, tags: &'a Tags) -> Self {
        Self {
            view,
            text,
            wanted: (0..)
                .zip(&tags.list)
                .filter(|(_, tag)| view.tags.contains(tag))
                .map(|(position, _)| position)
                .collect(),
            tags,
        }
    }

    /// `name` is only memory to work with.
    fn include(&self, folder: &Folder, entry: usize, name: &mut Name) -> bool {
        let view = self.view;
        let modified = folder.modified_ms(entry);
        folder.exists(entry)
            && (view.show_hidden || !folder.is_hidden(entry))
            && (view.show_protected || !folder.is_protected(entry))
            && (view.kinds.is_empty() || view.kinds.contains(&folder.kind(entry)))
            && view
                .modified_after_ms
                .is_none_or(|after| modified.is_some_and(|time| time >= after))
            && view
                .modified_before_ms
                .is_none_or(|before| modified.is_some_and(|time| time < before))
            && (view.tags.is_empty() || self.has_tag(entry as u32))
            && self.text.matches(folder, entry, name)
    }

    fn has_tag(&self, entry: u32) -> bool {
        let mut has = self.tags.of(entry).iter();
        has.any(|tag| self.wanted.contains(tag))
    }
}

/// What names must have in common with the text typed to filter the folder.
#[derive(Clone, Copy)]
enum Text<'a> {
    Any,
    /// The text itself, or its sound.
    Typed(&'a Query),
    /// About the same, for example with a typing error.
    Similar(&'a Query),
}

impl Text<'_> {
    fn matches(self, folder: &Folder, entry: usize, name: &mut Name) -> bool {
        let query = match self {
            Self::Any => return true,
            Self::Typed(query) | Self::Similar(query) => query,
        };
        let similar = matches!(self, Self::Similar(_));
        let fingerprint = folder.fingerprint(entry);
        let may_match = if similar {
            query.may_match_loosely(fingerprint)
        } else {
            query.may_match(fingerprint)
        };
        if !may_match {
            return false;
        }
        name.set_wide(folder.units(entry));
        let found = if similar {
            query.find_loosely(name)
        } else {
            query.find(name)
        };
        found.is_some()
    }
}

/// Unit by unit like Windows, so that names keep their lengths, and without memory of its own,
/// because it runs for every name of a folder.
pub fn lower_case(unit: u16) -> u16 {
    if unit < 0x80 {
        return u16::from((unit as u8).to_ascii_lowercase());
    }
    // From here to the full-width letters nothing has a case.
    if (0x2E80..0xA640).contains(&unit) {
        return unit;
    }
    let mut lower = char::from_u32(u32::from(unit))
        .into_iter()
        .flat_map(char::to_lowercase);
    match (lower.next(), lower.next()) {
        (Some(one), None) => u16::try_from(u32::from(one)).unwrap_or(unit),
        _ => unit,
    }
}

/// For every entry the place of its extension in the alphabet, in any letter case.
pub fn by_extension(folder: &Folder) -> Vec<u32> {
    let mut numbers: HashMap<&[u16], u32> = HashMap::new();
    let mut places: Vec<u32> = (folder.entries())
        .map(|entry| {
            let next = numbers.len() as u32;
            *numbers.entry(folder.extension(entry)).or_insert(next)
        })
        .collect();
    let mut all: Vec<(Vec<u16>, u32)> = numbers
        .into_iter()
        .map(|(units, number)| (units.iter().map(|&u| lower_case(u)).collect(), number))
        .collect();
    all.sort_unstable();
    let mut place_of = vec![0; all.len()];
    for same in (0..).zip(all.chunk_by(|a, b| a.0 == b.0)) {
        for (_, number) in same.1 {
            place_of[*number as usize] = same.0;
        }
    }
    for place in &mut places {
        *place = place_of[*place as usize];
    }
    places
}

/// The items that exist, in the order of File Explorer: numbers inside names count as numbers,
/// and Chinese follows `collation`. `None` when `cancel` was cancelled.
pub fn by_name(
    folder: &Folder,
    collation: ChineseCollation,
    cancel: &CancelToken,
) -> Option<Vec<u32>> {
    let entries: Vec<u32> = (folder.entries())
        .filter(|&entry| folder.exists(entry))
        .map(|entry| entry as u32)
        .collect();
    let (order, _) = sorted(folder, &entries, collation, cancel)?;
    Some(order.into_iter().map(|i| entries[i as usize]).collect())
}

/// The same when `order` is right but for the entries in `changed`, which can be missing or in
/// a wrong place.
pub fn into_order(
    folder: &Folder,
    mut order: Vec<u32>,
    mut changed: Vec<u32>,
    collation: ChineseCollation,
    cancel: &CancelToken,
) -> Option<Vec<u32>> {
    /// Finding the place of one name takes the keys of about as many others.
    const SEARCH: usize = 20;
    changed.sort_unstable();
    changed.dedup();
    let mut elsewhere = vec![false; folder.entries().len()];
    for &entry in &changed {
        elsewhere[entry as usize] = true;
    }
    changed.retain(|&entry| folder.exists(entry as usize));
    if changed.len() * SEARCH > folder.len() {
        return by_name(folder, collation, cancel);
    }
    order.retain(|&entry| !elsewhere[entry as usize]);
    let (new, keys) = sorted(folder, &changed, collation, cancel)?;
    let search = |writer: &mut (KeyWriter, Vec<u8>), &i: &u32| {
        let name = folder.units(changed[i as usize] as usize);
        order.partition_point(|&entry| {
            let (writer, key) = writer;
            let other = folder.units(entry as usize);
            key.clear();
            writer.write(other, key);
            (&key[..], other) < (keys.key(i as usize), name)
        })
    };
    let places: Vec<usize> = new
        .par_iter()
        .with_min_len(PARALLEL / BLOCK * SEARCH)
        .map_init(|| (KeyWriter::new(collation), vec![]), search)
        .collect();
    let mut merged = Vec::with_capacity(order.len() + new.len());
    let mut done = 0;
    for (i, place) in new.into_iter().zip(places) {
        merged.extend_from_slice(&order[done..place]);
        merged.push(changed[i as usize]);
        done = place;
    }
    merged.extend_from_slice(&order[done..]);
    Some(merged)
}

/// Positions in `entries` in the order of the names, and the keys that belong to `entries`.
fn sorted(
    folder: &Folder,
    entries: &[u32],
    collation: ChineseCollation,
    cancel: &CancelToken,
) -> Option<(Vec<u32>, SortKeys)> {
    // Comparing two names takes Windows about 100 times as long as comparing two keys.
    let keys = SortKeys::new(folder, entries, collation, cancel)?;
    let mut order: Vec<(u64, u32)> = (0..entries.len())
        .map(|i| (keys.start(i), i as u32))
        .collect();
    let compare = |a: &(u64, u32), b: &(u64, u32)| {
        let name = |i: u32| folder.units(entries[i as usize] as usize);
        a.0.cmp(&b.0)
            .then_with(|| keys.key(a.1 as usize).cmp(keys.key(b.1 as usize)))
            // Names that Windows sorts as equal still need a fixed order.
            .then_with(|| name(a.1).cmp(name(b.1)))
    };
    if cancel.is_cancelled() {
        return None;
    }
    if order.len() < PARALLEL {
        order.sort_unstable_by(compare);
    } else {
        order.par_sort_unstable_by(compare);
    }
    Some((order.into_iter().map(|(_, i)| i).collect(), keys))
}

/// Sort keys of some entries. Comparing the bytes of two keys gives the order of the names.
struct SortKeys(Vec<Block>);

impl SortKeys {
    fn new(
        folder: &Folder,
        entries: &[u32],
        collation: ChineseCollation,
        cancel: &CancelToken,
    ) -> Option<Self> {
        let block = |entries: &[u32]| {
            (!cancel.is_cancelled()).then(|| Block::new(folder, entries, collation))
        };
        let blocks: Option<Vec<Block>> = if entries.len() < PARALLEL {
            entries.chunks(BLOCK).map(block).collect()
        } else {
            entries.par_chunks(BLOCK).map(block).collect()
        };
        blocks.map(Self)
    }

    fn key(&self, i: usize) -> &[u8] {
        self.0[i / BLOCK].key(i % BLOCK)
    }

    /// Decides most comparisons without looking up the keys.
    fn start(&self, i: usize) -> u64 {
        let mut start = [0; 8];
        for (to, from) in start.iter_mut().zip(self.key(i)) {
            *to = *from;
        }
        u64::from_be_bytes(start)
    }
}

const BLOCK: usize = 2048;

struct Block {
    bytes: Vec<u8>,
    ends: Vec<u32>,
}

impl Block {
    fn new(folder: &Folder, entries: &[u32], collation: ChineseCollation) -> Self {
        let mut block = Self {
            bytes: Vec::with_capacity(entries.len() * 64),
            ends: Vec::with_capacity(entries.len()),
        };
        let mut writer = KeyWriter::new(collation);
        for &entry in entries {
            writer.write(folder.units(entry as usize), &mut block.bytes);
            block.ends.push(block.bytes.len() as u32);
        }
        block
    }

    fn key(&self, i: usize) -> &[u8] {
        let start = if i == 0 { 0 } else { self.ends[i - 1] };
        &self.bytes[start as usize..self.ends[i] as usize]
    }
}

#[cfg(windows)]
pub struct KeyWriter {
    locale: windows::core::PCWSTR,
    buffer: Vec<u16>,
}

#[cfg(windows)]
impl KeyWriter {
    pub fn new(collation: ChineseCollation) -> Self {
        Self {
            locale: match collation {
                ChineseCollation::Pinyin => windows::core::w!("zh-CN"),
                ChineseCollation::Stroke => windows::core::w!("zh-CN_stroke"),
            },
            buffer: vec![0; 4096],
        }
    }

    pub fn write(&mut self, name: &[u16], out: &mut Vec<u8>) {
        use windows::Win32::Foundation::LPARAM;
        use windows::Win32::Globalization::{LCMAP_SORTKEY, LCMapStringEx, SORT_DIGITSASNUMBERS};
        if name.is_empty() {
            return;
        }
        loop {
            // SAFETY: Windows writes at most as many bytes as the buffer has units, and reads
            // the name only as far as its length says.
            let length = unsafe {
                LCMapStringEx(
                    self.locale,
                    LCMAP_SORTKEY | SORT_DIGITSASNUMBERS.0,
                    name,
                    Some(&mut self.buffer),
                    None,
                    None,
                    LPARAM(0),
                )
            } as usize;
            if length > 0 {
                let units = self.buffer[..length.div_ceil(2)].iter();
                let start = out.len();
                out.extend(units.flat_map(|unit| unit.to_le_bytes()));
                out.truncate(start + length);
                return;
            }
            // A name has at most 255 units, which take far less than this.
            if self.buffer.len() >= 1 << 16 {
                out.extend(name.iter().flat_map(|unit| unit.to_be_bytes()));
                return;
            }
            self.buffer.resize(self.buffer.len() * 4, 0);
        }
    }
}

/// Only for development and tests: numbers count as numbers, everything else follows Unicode,
/// from its end when Chinese goes by strokes, so that the two orders differ.
#[cfg(not(windows))]
pub struct KeyWriter(ChineseCollation);

#[cfg(not(windows))]
impl KeyWriter {
    pub fn new(collation: ChineseCollation) -> Self {
        Self(collation)
    }

    pub fn write(&mut self, name: &[u16], out: &mut Vec<u8>) {
        let text = String::from_utf16_lossy(name).to_lowercase();
        let turned = self.0 == ChineseCollation::Stroke;
        let mut rest = text.as_str();
        while let Some(first) = rest.chars().next() {
            let digits = rest.len() - rest.trim_start_matches(|c: char| c.is_ascii_digit()).len();
            if digits == 0 {
                let (character, after) = rest.split_at(first.len_utf8());
                let turned = turned && !first.is_ascii();
                out.extend(
                    character
                        .bytes()
                        .map(|b| if turned { !b | 0x80 } else { b }),
                );
                rest = after;
                continue;
            }
            let (number, after) = rest.split_at(digits);
            let number = number.trim_start_matches('0');
            // A longer number is a larger one.
            out.extend([b'0', number.len() as u8]);
            out.extend_from_slice(number.as_bytes());
            rest = after;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::folder::NO_FILE;
    use crate::read::row;
    use gf_contracts::listing::attributes;

    fn view(sort: SortKey) -> ViewSpec {
        ViewSpec {
            sort,
            descending: false,
            folders_first: true,
            group: None,
            show_hidden: false,
            show_protected: false,
            collation: ChineseCollation::Pinyin,
            filter: String::new(),
            kinds: vec![],
            tags: vec![],
            modified_after_ms: None,
            modified_before_ms: None,
        }
    }

    type Item = (&'static str, Option<u64>, Option<i64>, u32);

    fn folder(items: &[Item]) -> Folder {
        let mut folder = Folder::default();
        for &(name, size, modified_ms, attributes) in items {
            let units: Vec<u16> = name.encode_utf16().collect();
            let mut row = row(&units, size.is_none());
            row.size = size;
            row.modified_ms = modified_ms;
            row.attributes = attributes;
            folder.push(&row, NO_FILE);
        }
        folder
    }

    fn order_of(folder: &mut Folder, view: &ViewSpec, tags: &Tags) -> Order {
        let query = Query::new(&view.filter);
        let query = Some(&query).filter(|query| !query.is_empty());
        order(folder, view, query, tags, &CancelToken::new()).unwrap()
    }

    fn shown(folder: &mut Folder, view: &ViewSpec, tags: &Tags) -> Vec<String> {
        let names = order_of(folder, view, tags).rows.into_iter();
        let names = names.map(|entry| folder.name(entry).unwrap());
        names.map(|name| name.into_string().unwrap()).collect()
    }

    /// Two tags, `later` and `todo`, and the items that have some.
    fn tags(folder: &Folder, items: &[(&str, &[&str])]) -> Tags {
        let text = |text: &&str| (*text).to_owned();
        let items = items.iter().map(|(name, tags)| {
            let name = name.encode_utf16().collect();
            (name, tags.iter().map(text).collect())
        });
        let mut tags = Tags::new(vec!["later".into(), "todo".into()], items);
        tags.look_up(folder);
        tags
    }

    const ITEMS: [Item; 6] = [
        ("b10.txt", Some(3), Some(20), 0),
        ("样片", None, Some(30), 0),
        ("b9.jpg", Some(5), None, 0),
        ("a.TXT", Some(3), Some(-10), 0),
        ("归档", None, Some(10), 0),
        ("c.jpg", Some(1), Some(40), 0),
    ];

    #[test]
    fn every_key_sorts_in_both_directions_and_equal_rows_follow_their_names() {
        let mut all = folder(&ITEMS);
        let mut check = |sort, descending, expected: [&str; 4]| {
            let view = ViewSpec {
                descending,
                ..view(sort)
            };
            let names = shown(&mut all, &view, &Tags::default());
            assert_eq!(names[2..], expected, "{sort:?} {descending}");
        };
        check(
            SortKey::Name,
            false,
            ["a.TXT", "b9.jpg", "b10.txt", "c.jpg"],
        );
        check(SortKey::Name, true, ["c.jpg", "b10.txt", "b9.jpg", "a.TXT"]);
        check(
            SortKey::Size,
            false,
            ["c.jpg", "a.TXT", "b10.txt", "b9.jpg"],
        );
        check(SortKey::Size, true, ["b9.jpg", "a.TXT", "b10.txt", "c.jpg"]);
        check(
            SortKey::Modified,
            false,
            ["b9.jpg", "a.TXT", "b10.txt", "c.jpg"],
        );
        check(
            SortKey::Modified,
            true,
            ["c.jpg", "b10.txt", "a.TXT", "b9.jpg"],
        );
        check(
            SortKey::Kind,
            false,
            ["a.TXT", "b10.txt", "b9.jpg", "c.jpg"],
        );
        check(SortKey::Kind, true, ["b9.jpg", "c.jpg", "a.TXT", "b10.txt"]);
        // Nothing is known about it here.
        check(
            SortKey::Created,
            true,
            ["a.TXT", "b9.jpg", "b10.txt", "c.jpg"],
        );

        let mixed = ViewSpec {
            folders_first: false,
            descending: true,
            ..view(SortKey::Modified)
        };
        let names = shown(&mut all, &mixed, &Tags::default());
        assert_eq!(names[..2], ["c.jpg", "样片"]);
    }

    #[test]
    fn items_are_sorted_by_the_time_of_their_creation() {
        let mut all = Folder::default();
        for (name, created) in [
            ("a", Some(20)),
            ("b", None),
            ("c", Some(-5)),
            ("d", Some(3)),
        ] {
            let units: Vec<u16> = name.encode_utf16().collect();
            let mut row = row(&units, false);
            row.created_ms = created;
            all.push(&row, NO_FILE);
        }
        let mut view = view(SortKey::Created);
        assert_eq!(shown(&mut all, &view, &Tags::default()).concat(), "bcda");
        view.descending = true;
        assert_eq!(shown(&mut all, &view, &Tags::default()).concat(), "adcb");
    }

    #[test]
    fn kinds_are_in_the_order_of_the_design_and_inside_them_extensions() {
        let mut sorted = vec![
            "z",
            "a.docx",
            "a.pdf",
            "a.xlsx",
            "a.pptx",
            "d.log",
            "b.txt",
            "c.TXT",
            "a.png",
            "a.psd",
            "a.mp3",
            "a.mp4",
            "a.zip",
            "a.rs",
            "a.ttf",
            "a.exe",
            "a.lnk",
            "a",
            "z.unknown",
        ];
        let items = sorted.iter().rev();
        let size = |name: &str| (name != "z").then_some(0);
        let items: Vec<Item> = items.map(|&name| (name, size(name), None, 0)).collect();
        let mut all = folder(&items);
        let mut view = view(SortKey::Kind);
        view.folders_first = false;
        assert_eq!(shown(&mut all, &view, &Tags::default()), sorted);
        // What was sorted before is up to date after a change.
        let units: Vec<u16> = "a.gif".encode_utf16().collect();
        all.push(&row(&units, false), NO_FILE);
        sorted.insert(8, "a.gif");
        assert_eq!(shown(&mut all, &view, &Tags::default()), sorted);
    }

    #[test]
    fn names_follow_the_way_chinese_is_sorted_when_that_changes() {
        // One stroke and two; in pinyin and in Unicode the other way round.
        let mut all = folder(&["一", "丁"].map(|name| (name, Some(0), None, 0)));
        let mut names = |collation| {
            let view = ViewSpec {
                collation,
                ..view(SortKey::Name)
            };
            shown(&mut all, &view, &Tags::default()).concat()
        };
        let pinyin = names(ChineseCollation::Pinyin);
        let stroke = names(ChineseCollation::Stroke);
        assert_ne!(pinyin, stroke);
        assert_eq!(names(ChineseCollation::Pinyin), pinyin);
        if cfg!(windows) {
            assert_eq!(stroke, "一丁");
        }
    }

    #[test]
    fn names_that_sort_as_equal_have_a_fixed_order() {
        let names = ["a01", "a1", "a001"];
        let mut first = None;
        for shift in 0..3 {
            let mut names = names.map(|name| (name, Some(0), None, 0));
            names.rotate_left(shift);
            let mut all = folder(&names);
            let shown = shown(&mut all, &view(SortKey::Name), &Tags::default());
            assert_eq!(first.get_or_insert_with(|| shown.clone()), &shown);
        }
    }

    #[test]
    fn sorting_ends_when_the_listing_is_closed() {
        let mut all = folder(&ITEMS);
        let cancel = CancelToken::new();
        cancel.cancel();
        let name = view(SortKey::Name);
        assert!(order(&mut all, &name, None, &Tags::default(), &cancel).is_none());
        // Nothing unfinished is taken for the order.
        assert_eq!(order_of(&mut all, &name, &Tags::default()).rows.len(), 6);
    }

    #[test]
    fn hidden_and_protected_items_are_shown_on_request() {
        let protected = attributes::HIDDEN | attributes::SYSTEM;
        let mut all = folder(&[
            ("a", Some(0), None, 0),
            ("b", Some(0), None, attributes::HIDDEN),
            ("c", Some(0), None, protected),
            ("d", Some(0), None, attributes::SYSTEM),
        ]);
        for (show_hidden, show_protected, expected) in [
            (false, false, "ad"),
            (true, false, "abd"),
            (false, true, "ad"),
            (true, true, "abcd"),
        ] {
            let view = ViewSpec {
                show_hidden,
                show_protected,
                ..view(SortKey::Name)
            };
            assert_eq!(shown(&mut all, &view, &Tags::default()).concat(), expected);
        }
    }

    #[test]
    fn rows_are_grouped_and_sorted_inside_their_groups() {
        use gf_contracts::browse::{GroupLabel, SizeRange};
        const MB: u64 = 1024 * 1024;
        let mut all = folder(&[
            ("c.txt", Some(2 * MB), None, 0),
            ("归档", None, None, 0),
            ("a.jpg", Some(3 * MB), None, 0),
            ("b.txt", Some(0), None, 0),
        ]);
        let tags = tags(&all, &[("b.txt", &["todo"])]);
        type Expected<'a> = &'a [(u32, GroupLabel)];
        let mut check = |sort, descending, group, names: [&str; 4], groups: Expected<'_>| {
            let view = ViewSpec {
                descending,
                group: Some(group),
                ..view(sort)
            };
            assert_eq!(shown(&mut all, &view, &tags), names, "{view:?}");
            let found: Vec<_> = order_of(&mut all, &view, &tags)
                .groups
                .into_iter()
                .map(|group| (group.first_row, group.label))
                .collect();
            assert_eq!(found, groups);
        };
        let (size, kind) = (GroupLabel::Size, GroupLabel::Kind);
        check(
            SortKey::Name,
            false,
            GroupKey::Size,
            ["b.txt", "a.jpg", "c.txt", "归档"],
            &[
                (0, size(SizeRange::Small)),
                (1, size(SizeRange::Medium)),
                (3, size(SizeRange::Unknown)),
            ],
        );
        // Sorted by what groups them, the largest first; the unknown stays last.
        check(
            SortKey::Size,
            true,
            GroupKey::Size,
            ["a.jpg", "c.txt", "b.txt", "归档"],
            &[
                (0, size(SizeRange::Medium)),
                (2, size(SizeRange::Small)),
                (3, size(SizeRange::Unknown)),
            ],
        );
        check(
            SortKey::Name,
            true,
            GroupKey::Kind,
            ["归档", "c.txt", "b.txt", "a.jpg"],
            &[
                (0, kind(FileKind::Folder)),
                (1, kind(FileKind::Text)),
                (3, kind(FileKind::Image)),
            ],
        );
        check(
            SortKey::Kind,
            true,
            GroupKey::Kind,
            ["a.jpg", "b.txt", "c.txt", "归档"],
            &[
                (0, kind(FileKind::Image)),
                (1, kind(FileKind::Text)),
                (3, kind(FileKind::Folder)),
            ],
        );
        check(
            SortKey::Name,
            false,
            GroupKey::Tag,
            ["b.txt", "归档", "a.jpg", "c.txt"],
            &[
                (0, GroupLabel::Tag(Some("todo".into()))),
                (1, GroupLabel::Tag(None)),
            ],
        );
        let letter = |letter: &str| GroupLabel::Initial(letter.into());
        if cfg!(not(windows)) {
            check(
                SortKey::Name,
                true,
                GroupKey::Initial,
                ["c.txt", "b.txt", "a.jpg", "归档"],
                &[
                    (0, letter("C")),
                    (1, letter("B")),
                    (2, letter("A")),
                    (3, letter("#")),
                ],
            );
        }
        let ungrouped = order_of(&mut all, &view(SortKey::Name), &tags);
        assert!(ungrouped.groups.is_empty());
    }

    #[test]
    fn names_without_a_first_letter_are_last_in_both_directions() {
        use gf_contracts::browse::GroupLabel;
        let mut all = folder(&["1", "b", "_", "a"].map(|name| (name, Some(0), None, 0)));
        for (descending, letters) in [(false, ["A", "B", "#"]), (true, ["B", "A", "#"])] {
            let view = ViewSpec {
                descending,
                group: Some(GroupKey::Initial),
                ..view(SortKey::Name)
            };
            let groups = order_of(&mut all, &view, &Tags::default()).groups;
            let expected = letters.map(|letter| GroupLabel::Initial(letter.into()));
            assert!(groups.iter().map(|group| &group.label).eq(&expected));
            let first: Vec<u32> = groups.iter().map(|group| group.first_row).collect();
            assert_eq!(first, [0, 1, 2]);
        }
    }

    #[test]
    fn groups_of_dates_begin_with_the_newest_unless_the_oldest_files_do() {
        use gf_contracts::browse::{DateRange, GroupLabel};
        let mut all = folder(&[
            ("old", Some(0), Some(0), 0),
            ("unknown", Some(0), None, 0),
            ("later", Some(0), Some(i64::MAX), 0),
            ("older", Some(0), Some(-1), 0),
        ]);
        let newest = [DateRange::Future, DateRange::Earlier, DateRange::Unknown];
        let oldest = [DateRange::Earlier, DateRange::Future, DateRange::Unknown];
        let cases = [
            (SortKey::Name, false, "later old older unknown", newest),
            (SortKey::Modified, true, "later old older unknown", newest),
            (SortKey::Modified, false, "older old later unknown", oldest),
        ];
        for (sort, descending, names, ranges) in cases {
            let view = ViewSpec {
                descending,
                group: Some(GroupKey::Modified),
                ..view(sort)
            };
            let tags = Tags::default();
            assert_eq!(shown(&mut all, &view, &tags).join(" "), names);
            let groups = order_of(&mut all, &view, &tags).groups.into_iter();
            assert!(groups.map(|g| g.label).eq(ranges.map(GroupLabel::Modified)));
        }
    }

    #[test]
    fn a_row_meets_every_condition() {
        let mut all = folder(&ITEMS);
        let tags = tags(
            &all,
            &[
                ("b10.txt", &["todo", "later"]),
                ("a.txt", &["todo"]),
                ("c.jpg", &["deleted"]),
            ],
        );
        let mut check = |view: ViewSpec, expected: &[&str]| {
            assert_eq!(shown(&mut all, &view, &tags), expected, "{view:?}");
        };
        let name = || view(SortKey::Name);
        let mut text = name();
        text.filter = "TXT".into();
        check(text.clone(), &["a.TXT", "b10.txt"]);
        text.modified_after_ms = Some(20);
        check(text.clone(), &["b10.txt"]);
        text.modified_before_ms = Some(20);
        check(text, &[]);

        let mut image = name();
        image.kinds = vec![FileKind::Image, FileKind::Folder];
        check(image.clone(), &["归档", "样片", "b9.jpg", "c.jpg"]);
        image.modified_before_ms = Some(100);
        check(image, &["归档", "样片", "c.jpg"]);

        let mut tagged = view(SortKey::Tag);
        check(
            tagged.clone(),
            &["归档", "样片", "b10.txt", "a.TXT", "b9.jpg", "c.jpg"],
        );
        tagged.descending = true;
        check(
            tagged.clone(),
            &["归档", "样片", "a.TXT", "b10.txt", "b9.jpg", "c.jpg"],
        );
        tagged.tags = vec!["later".into()];
        check(tagged.clone(), &["b10.txt"]);
        // A tag that no longer exists is on nothing.
        tagged.tags = vec!["deleted".into()];
        check(tagged, &[]);
    }

    #[test]
    fn the_filter_ignores_letter_case_and_finds_any_part() {
        let found = |filter: &str, name: &'static str| {
            let query = Query::new(filter);
            let text = match query.is_empty() {
                true => Text::Any,
                false => Text::Typed(&query),
            };
            let mut all = folder(&[(name, Some(0), None, 0)]);
            all.take_fingerprints();
            text.matches(&all, 0, &mut Name::default())
        };
        for (filter, name) in [
            ("", ""),
            ("终稿", "画册终稿.PDF"),
            (".pdf", "画册终稿.PDF"),
            ("ÀB", "xàb"),
            ("Ａ", "ａ"),
            ("aab", "aaab"),
            ("😀", "a😀"),
        ] {
            assert!(found(filter, name), "{filter} {name}");
        }
        for (filter, name) in [("a", ""), ("abc", "ab"), ("b.txt", "b-txt")] {
            assert!(!found(filter, name), "{filter} {name}");
        }
    }

    #[test]
    fn chinese_names_are_found_by_their_sound() {
        let names = [
            "b 画册版式.pdf",
            "a 重庆.mp3",
            "huace.txt",
            "项目计划",
            "c 滑冰",
        ];
        let mut all = folder(&names.map(|name| (name, Some(0), None, 0)));
        let mut check = |filter: &str, expected: &[&str]| {
            let view = ViewSpec {
                filter: filter.into(),
                descending: true,
                ..view(SortKey::Name)
            };
            assert_eq!(
                shown(&mut all, &view, &Tags::default()),
                expected,
                "{filter}"
            );
        };
        // Whole syllables, their first letters, a mixture, and a part of the last one. Better
        // matches are not first: rows stay in the order of the view.
        check("huace", &["huace.txt", "b 画册版式.pdf"]);
        check("hc", &["b 画册版式.pdf"]);
        check("huacebs", &["b 画册版式.pdf"]);
        check("xiangmujih", &["项目计划"]);
        check("XMJH", &["项目计划"]);
        // Every reading of a character counts.
        check("chongqing", &["a 重庆.mp3"]);
        check("zhongqing", &["a 重庆.mp3"]);
        // Words in any order.
        check("pdf 画册", &["b 画册版式.pdf"]);
    }

    #[test]
    fn nothing_but_spaces_is_no_filter() {
        let mut all = folder(&ITEMS);
        let mut view = view(SortKey::Name);
        view.filter = " \u{3000}".into();
        assert_eq!(shown(&mut all, &view, &Tags::default()).len(), ITEMS.len());
    }

    #[test]
    fn similar_names_are_found_when_there_are_no_others() {
        let hidden = attributes::HIDDEN;
        let mut all = folder(&[
            ("中国.txt", Some(0), None, 0),
            ("zongguo.jpg", Some(0), None, 0),
            ("report.txt", Some(0), None, 0),
            ("reprot.txt", Some(0), None, hidden),
        ]);
        let mut check = |filter: &str, kinds: &[FileKind], show_hidden, expected: &[&str]| {
            let view = ViewSpec {
                filter: filter.into(),
                kinds: kinds.to_vec(),
                show_hidden,
                ..view(SortKey::Name)
            };
            assert_eq!(
                shown(&mut all, &view, &Tags::default()),
                expected,
                "{filter}"
            );
        };
        // People do not tell `z` and `zh` apart, and letters change places.
        check("zongguo", &[], false, &["zongguo.jpg"]);
        check("zonggo", &[], false, &["zongguo.jpg"]);
        check("reprot", &[], false, &["report.txt"]);
        // Only what the view shows counts.
        check("zongguo", &[FileKind::Text], false, &["中国.txt"]);
        check("reprot", &[], true, &["reprot.txt"]);
        check("nothing like that", &[], true, &[]);
    }

    #[test]
    fn a_large_folder_is_sorted_like_a_small_one() {
        let mut folder = Folder::default();
        for i in 0..20_000_u32 {
            let number = i.wrapping_mul(7919) % 20_000;
            let name: Vec<u16> = format!("照片 {number}.jpg").encode_utf16().collect();
            let mut row = row(&name, false);
            row.size = Some(u64::from(number % 7));
            folder.push(&row, NO_FILE);
        }
        let names = shown(&mut folder, &view(SortKey::Name), &Tags::default());
        assert!((0..20_000).map(|i| format!("照片 {i}.jpg")).eq(names));
        let sizes = shown(&mut folder, &view(SortKey::Size), &Tags::default());
        assert_eq!(sizes[..3], ["照片 0.jpg", "照片 7.jpg", "照片 14.jpg"]);
    }

    #[cfg(windows)]
    fn sorted(names: &[&str], collation: ChineseCollation) -> Vec<String> {
        let mut folder = Folder::default();
        for name in names {
            let units: Vec<u16> = name.encode_utf16().collect();
            folder.push(&row(&units, false), NO_FILE);
        }
        let order = by_name(&folder, collation, &CancelToken::new()).unwrap();
        let names = order.into_iter().map(|entry| folder.name(entry).unwrap());
        names.map(|name| name.into_string().unwrap()).collect()
    }

    /// Neighbours that `is_order` says are the wrong way round.
    #[cfg(windows)]
    fn wrong(names: &[String], is_order: impl Fn(&str, &str) -> bool) -> Vec<&[String]> {
        let pairs = names.windows(2);
        pairs.filter(|pair| !is_order(&pair[0], &pair[1])).collect()
    }

    /// The same order as Windows gives to pairs of names.
    #[cfg(windows)]
    #[test]
    fn keys_give_the_order_of_windows() {
        use windows::Win32::Globalization::{CompareStringEx, SORT_DIGITSASNUMBERS};
        use windows::core::w;
        let chinese = [
            "重庆",
            "安排",
            "北京",
            "一",
            "丁",
            "三",
            "长城",
            "银行",
            "行业",
            "调整",
            "项目 10",
            "项目 9",
            "项目 09",
            "项目2",
            "Ａ",
            "a",
            "B",
            "图片(2)",
            "图片(10)",
            "图片 - 副本",
            "ß",
            "é",
            "カ",
            "か",
            "😀",
        ];
        for (collation, locale) in [
            (ChineseCollation::Pinyin, w!("zh-CN")),
            (ChineseCollation::Stroke, w!("zh-CN_stroke")),
        ] {
            let is_order = |a: &str, b: &str| {
                let [a, b] = [a, b].map(|name| name.encode_utf16().collect::<Vec<u16>>());
                // SAFETY: both texts live until the call returns.
                let result = unsafe {
                    CompareStringEx(locale, SORT_DIGITSASNUMBERS, &a, &b, None, None, None)
                };
                result.0 == 1 || result.0 == 2
            };
            for names in [&chinese[..], &LATIN] {
                let names = sorted(names, collation);
                assert!(wrong(&names, is_order).is_empty(), "{names:?}");
            }
        }
        let place = |names: &[String], name: &str| names.iter().position(|n| n == name).unwrap();
        let pinyin = sorted(&chinese, ChineseCollation::Pinyin);
        let stroke = sorted(&chinese, ChineseCollation::Stroke);
        assert!(place(&pinyin, "安排") < place(&pinyin, "北京"));
        assert!(place(&pinyin, "北京") < place(&pinyin, "一"));
        assert!(place(&stroke, "一") < place(&stroke, "丁"));
        assert!(place(&stroke, "丁") < place(&stroke, "三"));
        assert!(place(&stroke, "三") < place(&stroke, "安排"));
    }

    /// Without Chinese characters: File Explorer sorts in the language of the user, which is
    /// another one elsewhere.
    #[cfg(windows)]
    const LATIN: [&str; 31] = [
        "a1.txt",
        "a10.txt",
        "a2.txt",
        "A3.txt",
        "a 1",
        "a-1",
        "a_1",
        "a.b",
        "a'b",
        "ab",
        "a-b",
        "co-op",
        "coop",
        "Z",
        "z1",
        "001",
        "1",
        "01",
        "10",
        "2",
        "#1",
        "!x",
        "(1)",
        "[1]",
        "~temp",
        "2026-12-30",
        "2026-2-3",
        "v1.10.0",
        "v1.9.0",
        "é1",
        "e2",
    ];

    #[cfg(windows)]
    #[test]
    fn names_are_in_the_order_of_file_explorer() {
        use windows::Win32::UI::Shell::StrCmpLogicalW;
        use windows::core::{HSTRING, PCWSTR};
        let names = sorted(&LATIN, ChineseCollation::Pinyin);
        let wrong = wrong(&names, |a, b| {
            let [a, b] = [a, b].map(HSTRING::from);
            // SAFETY: both texts end with zero and live until the call returns.
            let result = unsafe { StrCmpLogicalW(PCWSTR(a.as_ptr()), PCWSTR(b.as_ptr())) };
            result <= 0
        });
        assert!(wrong.is_empty(), "{wrong:?} in {names:?}");
    }
}
