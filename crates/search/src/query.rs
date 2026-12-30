//! Finds the names that a query describes, best first.

use crate::clock;
use crate::collate::sort_key;
use crate::paths::absolute;
use crate::store::{Id, Ids, ROOT, Store, flags, same_name};
use crate::syntax::{self, Expression};
use gf_contracts::browse::ChineseCollation;
use gf_contracts::search::{MatchMethod, SearchFilters, SearchHit, SearchSort, TextRange};
use gf_contracts::{FileKind, TimestampMs};
use gf_matcher::{Fingerprint, Literal, Name, Options, Query, Rank, Reading};
use gf_runtime::CancelToken;
use rayon::prelude::*;
use std::cell::OnceCell;
use std::cmp::Ordering;
use std::ops::Range;
use std::path::MAIN_SEPARATOR;

/// With fewer results than this, also similar names are looked for.
pub const ENOUGH: u32 = 200;

/// A query in a form that is quickly compared with an entry.
pub struct Plan {
    tree: Node,
    /// Folders that a part of the query refers to.
    folders: Vec<Folders>,
    /// How many [`Node::Either`] there are.
    listed: usize,
    /// Items that a part of the query refers to, such as those with a tag.
    items: Vec<Vec<String>>,
    /// Whether what is added now rules items out.
    excluding: bool,
    /// Hidden items that are left out.
    hidden: Hidden,
    /// The folder in `folders` that is searched.
    within: Option<usize>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Hidden {
    All,
    /// Those that are also marked as part of the system.
    Protected,
    None,
}

enum Node {
    /// Those that are quickly checked come first.
    All(Vec<Node>),
    Any(Vec<Node>),
    Not(Box<Node>),
    /// The first one if the folders with this number in [`Plan::listed`] exist, or else the
    /// second one.
    Either(usize, Box<[Node; 2]>),
    Words(Box<Query>),
    Literal(Literal),
    /// One bit for each kind.
    Kinds(u16),
    Extension(String),
    Size(u64, u64),
    /// In seconds, the last one not included.
    Modified(i64, i64),
    /// Below the folders with this number.
    Below(usize),
    /// One of the items with this number.
    Among(usize),
}

enum Folders {
    Path(String),
    Named(Box<Query>),
    /// Named as written.
    Exact(Literal),
}

/// What a plan refers to in one store.
struct Bound {
    folders: Vec<Ids>,
    items: Vec<Ids>,
    /// Which part of each [`Node::Either`] counts. The same in all stores.
    chosen: Vec<usize>,
}

#[derive(Clone, Copy)]
pub struct Order {
    pub sort: SearchSort,
    pub descending: bool,
    pub collation: ChineseCollation,
}

/// Which names are looked for.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Pass {
    /// Those that match as typed.
    Strict,
    /// Those that only match with a mistake or with something left out.
    Similar,
}

#[derive(Clone)]
pub struct Hit {
    pub store: usize,
    pub id: Id,
    pub method: MatchMethod,
    /// Greater is better. Hits with the same one are sorted by name.
    key: u64,
    /// The key for the order by name. Takes a while, so it is made when it is needed.
    name: OnceCell<Vec<u8>>,
}

#[derive(Default)]
pub struct Found {
    pub total: u32,
    pub hits: Vec<Hit>,
}

/// How an entry matches: nothing when no text was compared.
type Matched = Option<(Rank, MatchMethod)>;

struct Entry<'a> {
    store: &'a Store,
    bound: &'a Bound,
    id: Id,
    /// Filled when it is first needed.
    name: &'a mut Name,
    filled: bool,
}

impl Entry<'_> {
    fn name(&mut self) -> &Name {
        if !self.filled {
            self.name.set(self.store.name(self.id));
            self.filled = true;
        }
        self.name
    }
}

fn extension(name: &str) -> Option<&str> {
    name.rsplit_once('.').map(|(_, extension)| extension)
}

impl Node {
    fn all(mut nodes: Vec<Node>) -> Self {
        nodes.sort_by_key(Node::cost);
        match nodes.len() {
            1 => nodes.remove(0),
            _ => Self::All(nodes),
        }
    }

    fn cost(&self) -> u8 {
        match self {
            Self::Kinds(_) | Self::Size(..) | Self::Modified(..) | Self::Among(_) => 0,
            Self::Extension(_) => 1,
            Self::Below(_) => 2,
            Self::Literal(_) => 3,
            Self::Not(node) => node.cost(),
            Self::Any(nodes) | Self::All(nodes) => {
                nodes.iter().map(Self::cost).max().unwrap_or_default()
            }
            Self::Either(_, nodes) => nodes[0].cost().max(nodes[1].cost()),
            Self::Words(_) => 4,
        }
    }

    fn has_words(&self) -> bool {
        match self {
            Self::All(nodes) | Self::Any(nodes) => nodes.iter().any(Self::has_words),
            Self::Either(_, nodes) => nodes.iter().any(Self::has_words),
            Self::Words(_) => true,
            _ => false,
        }
    }

    /// False rules a name out; true says nothing.
    fn may_match(&self, name: Fingerprint, pass: Pass) -> bool {
        match self {
            Self::All(nodes) => nodes.iter().all(|node| node.may_match(name, pass)),
            Self::Any(nodes) => nodes.iter().any(|node| node.may_match(name, pass)),
            Self::Either(_, nodes) => nodes.iter().any(|node| node.may_match(name, pass)),
            Self::Words(query) => {
                query.may_match(name) || pass == Pass::Similar && query.may_match_loosely(name)
            }
            Self::Literal(literal) => literal.may_match(name),
            _ => true,
        }
    }

    fn matches(&self, entry: &mut Entry, pass: Pass) -> Option<Matched> {
        let (store, id) = (entry.store, entry.id);
        let matches = match self {
            Self::All(nodes) => {
                let mut worst: Matched = None;
                for node in nodes {
                    let found = node.matches(entry, pass)?;
                    worst = match (worst, found) {
                        (Some(one), Some(other)) => Some(if one.0 < other.0 { one } else { other }),
                        (one, other) => one.or(other),
                    };
                }
                return Some(worst);
            }
            Self::Any(nodes) => {
                let found = nodes.iter().filter_map(|node| node.matches(entry, pass));
                return found.max_by_key(|found| found.map(|(rank, _)| rank));
            }
            Self::Either(number, nodes) => {
                return nodes[entry.bound.chosen[*number]].matches(entry, pass);
            }
            Self::Not(node) => node.matches(entry, Pass::Strict).is_none(),
            Self::Words(query) => {
                let name = entry.name();
                let found = query.find(name).or_else(|| match pass {
                    Pass::Strict => None,
                    Pass::Similar => query.find_loosely(name),
                });
                return found.map(|found| Some((found.rank, found.method)));
            }
            Self::Literal(literal) => {
                let found = literal.find(entry.name());
                return found.map(|found| Some((found.rank, found.method)));
            }
            Self::Kinds(kinds) => kinds & 1 << store.kind(id) as u16 != 0,
            Self::Extension(wanted) => {
                !store.is_folder(id)
                    && extension(store.name(id)).is_some_and(|found| same_name(found, wanted))
            }
            Self::Size(least, most) => store
                .size(id)
                .is_some_and(|size| (*least..=*most).contains(&size)),
            Self::Modified(from, to) => store
                .modified_seconds(id)
                .is_some_and(|seconds| (*from..*to).contains(&i64::from(seconds))),
            Self::Below(number) => {
                let folders = &entry.bound.folders[*number];
                store.is_below(id, |folder| folders.contains(folder))
            }
            Self::Among(number) => entry.bound.items[*number].contains(id),
        };
        matches.then_some(None)
    }

    fn readings(&self, name: &Name, readings: &mut Vec<Reading>) {
        match self {
            Self::All(nodes) | Self::Any(nodes) => {
                nodes.iter().for_each(|node| node.readings(name, readings));
            }
            Self::Either(_, nodes) => {
                nodes.iter().for_each(|node| node.readings(name, readings));
            }
            Self::Words(query) => readings.extend(query.readings(name)),
            _ => {}
        }
    }

    fn highlight(&self, name: &Name, ranges: &mut Vec<TextRange>) {
        match self {
            Self::All(nodes) | Self::Any(nodes) => {
                nodes.iter().for_each(|node| node.highlight(name, ranges));
            }
            Self::Either(_, nodes) => {
                nodes.iter().for_each(|node| node.highlight(name, ranges));
            }
            Self::Words(query) => ranges.extend(query.highlight(name)),
            Self::Literal(literal) => ranges.extend(literal.highlight(name)),
            _ => {}
        }
    }
}

fn seconds(time: Option<TimestampMs>, otherwise: i64) -> i64 {
    // Rounded up, so that `before` does not include what is later in the same second.
    time.map_or(otherwise, |ms| -(-ms).div_euclid(1000))
}

impl Plan {
    /// `tagged` gives the paths of the items that have a tag of this name. The tags of the
    /// filters are left to [`Plan::only`] and [`Plan::except`].
    pub fn new(
        expression: &Expression,
        filters: &SearchFilters,
        options: &Options,
        tagged: &dyn Fn(&str) -> Vec<String>,
    ) -> Self {
        let mut plan = Self {
            tree: Node::All(vec![]),
            folders: vec![],
            listed: 0,
            items: vec![],
            excluding: false,
            hidden: match (filters.show_hidden, filters.show_protected) {
                (false, _) => Hidden::All,
                (true, false) => Hidden::Protected,
                (true, true) => Hidden::None,
            },
            within: None,
        };
        let mut nodes = vec![];
        if !filters.kinds.is_empty() {
            nodes.push(kinds(&filters.kinds));
        }
        let extensions = filters.extensions.iter();
        let extensions = extensions.filter_map(|text| syntax::extension(text));
        nodes.extend(plan.node(&Expression::Any(extensions.collect()), options, tagged));
        let (from, to) = (filters.modified_after_ms, filters.modified_before_ms);
        if from.is_some() || to.is_some() {
            nodes.push(Node::Modified(seconds(from, 0), seconds(to, i64::MAX)));
        }
        let (least, most) = (filters.min_bytes, filters.max_bytes);
        if least.is_some() || most.is_some() {
            let most = most.map_or(u64::MAX, |most| most as u64);
            nodes.push(Node::Size(least.unwrap_or(0.0).ceil() as u64, most));
        }
        if let Some(folder) = &filters.within {
            plan.within = Some(plan.folders.len());
            nodes.push(plan.below(Folders::Path(folder.clone())));
        }
        for folder in &filters.outside {
            nodes.push(Node::Not(Box::new(plan.among(vec![folder.clone()]))));
            nodes.push(Node::Not(Box::new(
                plan.below(Folders::Path(folder.clone())),
            )));
        }
        if !filters.without.is_empty() {
            let items = plan.among(filters.without.clone());
            nodes.push(Node::Not(Box::new(items)));
        }
        nodes.extend(plan.node(expression, options, tagged));
        plan.tree = Node::all(nodes);
        plan
    }

    /// Whether nothing was asked for.
    pub fn is_empty(&self) -> bool {
        matches!(&self.tree, Node::All(nodes) if nodes.is_empty())
    }

    /// Only the items with these paths.
    pub fn only(mut self, paths: Vec<String>) -> Self {
        let items = self.among(paths);
        self.tree = Node::all(vec![items, self.tree]);
        self
    }

    /// Without the items with these paths.
    pub fn except(mut self, paths: Vec<String>) -> Self {
        let items = Node::Not(Box::new(self.among(paths)));
        self.tree = Node::all(vec![items, self.tree]);
        self
    }

    fn among(&mut self, paths: Vec<String>) -> Node {
        self.items.push(paths);
        Node::Among(self.items.len() - 1)
    }

    fn below(&mut self, folders: Folders) -> Node {
        self.folders.push(folders);
        Node::Below(self.folders.len() - 1)
    }

    /// Nothing when a part describes nothing yet.
    fn node(
        &mut self,
        expression: &Expression,
        options: &Options,
        tagged: &dyn Fn(&str) -> Vec<String>,
    ) -> Option<Node> {
        Some(match expression {
            Expression::All(parts) => {
                let parts = parts.iter();
                Node::all(
                    parts
                        .filter_map(|part| self.node(part, options, tagged))
                        .collect(),
                )
            }
            Expression::Any(parts) => {
                let parts = parts.iter();
                let nodes: Vec<Node> = parts
                    .filter_map(|part| self.node(part, options, tagged))
                    .collect();
                (!nodes.is_empty()).then_some(Node::Any(nodes))?
            }
            Expression::Not(part) => {
                let before = std::mem::replace(&mut self.excluding, true);
                let node = self.node(part, options, tagged);
                self.excluding = before;
                Node::Not(Box::new(node?))
            }
            Expression::Words(text) => {
                let query = Query::with(text, options);
                (!query.is_empty()).then(|| Node::Words(Box::new(query)))?
            }
            Expression::Exact(text) => {
                let literal = Literal::phrase(text);
                (!literal.is_empty()).then_some(Node::Literal(literal))?
            }
            Expression::Pattern(text) => Node::Literal(Literal::pattern(text)),
            Expression::Extension(text) => Node::Extension(text.clone()),
            Expression::Kinds(list) => kinds(list),
            Expression::Size(least, most) => Node::Size(*least, *most),
            Expression::Modified(from, to) => Node::Modified(
                seconds(from.map(clock::start), 0),
                seconds(to.map(clock::start), i64::MAX),
            ),
            Expression::In(text) => self.below(match absolute(text) {
                Some(path) => Folders::Path(path),
                // As with words, only what is surely meant is left out.
                None if self.excluding => Folders::Exact(Literal::phrase(text)),
                None => Folders::Named(Box::new(Query::with(text, options))),
            }),
            Expression::Tag(name) => self.among(tagged(name)),
            Expression::Listed(whole, parts) => {
                if let Expression::Tag(name) = &**whole {
                    let items = tagged(name);
                    return match items.is_empty() {
                        true => self.node(parts, options, tagged),
                        false => Some(self.among(items)),
                    };
                }
                let whole = self.node(whole, options, tagged)?;
                let parts = self.node(parts, options, tagged)?;
                self.listed += 1;
                Node::Either(self.listed - 1, Box::new([whole, parts]))
            }
        })
    }

    /// Whether similar names can be looked for.
    pub fn has_words(&self) -> bool {
        self.tree.has_words()
    }

    fn bind(&self, store: &Store, cancel: &CancelToken) -> Bound {
        fn named(
            store: &Store,
            cancel: &CancelToken,
            may_match: impl Fn(Fingerprint) -> bool + Sync,
            matches: impl Fn(&Name) -> bool + Sync,
        ) -> Ids {
            // The entry of the location itself has no name.
            let root = store.root().trim_end_matches(MAIN_SEPARATOR);
            let root = root.rsplit(MAIN_SEPARATOR).next().unwrap_or(root);
            let is_named = !root.is_empty() && !root.ends_with(':');
            let root = (is_named && matches(&Name::new(root))).then_some(ROOT);
            let found: Vec<Id> = (1..store.slots())
                .into_par_iter()
                .with_min_len(4096)
                .filter(|&id| store.is_folder(id) && !store.is_gone(id))
                .filter(|&id| may_match(store.fingerprint(id)) && !cancel.is_cancelled())
                .map_init(Name::default, |name, id| {
                    name.set(store.name(id));
                    matches(name).then_some(id)
                })
                .flatten()
                .collect();
            root.into_iter().chain(found).collect()
        }
        let folders = self.folders.iter().map(|folders| match folders {
            Folders::Path(path) => store.find(path).into_iter().collect(),
            Folders::Named(query) => {
                let matches = |name: &Name| query.find(name).is_some();
                named(store, cancel, |name| query.may_match(name), matches)
            }
            Folders::Exact(literal) => {
                let matches = |name: &Name| literal.find(name).is_some();
                named(store, cancel, |name| literal.may_match(name), matches)
            }
        });
        let items = self.items.iter();
        Bound {
            folders: folders.collect(),
            items: items
                .map(|paths| paths.iter().filter_map(|path| store.find(path)).collect())
                .collect(),
            chosen: vec![],
        }
    }

    /// Decides which part of each [`Node::Either`] counts, and whether there is what a node
    /// refers to.
    fn choose(&self, node: &Node, bound: &[Bound], chosen: &mut [usize]) -> bool {
        // Each node is looked at, whatever the others say.
        match node {
            Node::All(nodes) => {
                let nodes = nodes.iter().map(|node| self.choose(node, bound, chosen));
                nodes.fold(true, |all, one| all & one)
            }
            Node::Any(nodes) => {
                let nodes = nodes.iter().map(|node| self.choose(node, bound, chosen));
                nodes.fold(false, |any, one| any | one)
            }
            Node::Either(number, nodes) => {
                let [whole, parts] = &**nodes;
                let whole = self.choose(whole, bound, chosen);
                let parts = self.choose(parts, bound, chosen);
                chosen[*number] = usize::from(!whole);
                whole | parts
            }
            Node::Not(node) => self.choose(node, bound, chosen),
            Node::Below(number) => bound.iter().any(|bound| !bound.folders[*number].is_empty()),
            // The items of a tag count also where nothing is indexed.
            Node::Among(number) => !self.items[*number].is_empty(),
            _ => true,
        }
    }

    /// Looks through the stores. `None` when it was cancelled.
    pub fn run(
        &self,
        stores: &[&Store],
        pass: Pass,
        order: Order,
        range: Range<usize>,
        cancel: &CancelToken,
    ) -> Option<Found> {
        const PIECE: u32 = 1 << 14;
        let bound = stores.iter().map(|store| self.bind(store, cancel));
        let mut bound: Vec<Bound> = bound.collect();
        let mut chosen = vec![0; self.listed];
        self.choose(&self.tree, &bound, &mut chosen);
        for bound in &mut bound {
            bound.chosen.clone_from(&chosen);
        }
        let now = recent_days();
        let pieces: Vec<(usize, u32)> = stores
            .iter()
            .enumerate()
            .flat_map(|(number, store)| {
                let starts = (ROOT + 1..store.slots()).step_by(PIECE as usize);
                starts.map(move |start| (number, start))
            })
            .collect();
        let compare = |one: &Hit, other: &Hit| self.compare(stores, order, one, other);
        let mut found = pieces
            .into_par_iter()
            .map_init(Name::default, |name, (number, start)| {
                let store = stores[number];
                let mut found = Best::new(range.end);
                for id in start..(start + PIECE).min(store.slots()) {
                    if id % 1024 == 0 && cancel.is_cancelled() {
                        return None;
                    }
                    if !self.tree.may_match(store.fingerprint(id), pass) || store.is_gone(id) {
                        continue;
                    }
                    let mut entry = Entry {
                        store,
                        bound: &bound[number],
                        id,
                        name,
                        filled: false,
                    };
                    let Some(matched) = self.tree.matches(&mut entry, pass) else {
                        continue;
                    };
                    // Those that match as typed were found before.
                    let known = pass == Pass::Similar
                        && self.tree.matches(&mut entry, Pass::Strict).is_some();
                    if !known && self.is_shown(store, &bound[number], id) {
                        found.add(hit(store, number, id, matched, order, now), &compare);
                    }
                }
                Some(found)
            })
            .try_reduce(
                || Best::new(range.end),
                |one, other| Some(one.join(other, &compare)),
            )?;
        if cancel.is_cancelled() {
            return None;
        }
        found.hits.sort_unstable_by(&compare);
        found.hits.truncate(range.end);
        found.hits.drain(..range.start.min(found.hits.len()));
        Some(Found {
            total: found.total,
            hits: found.hits,
        })
    }

    /// Whether the user wants to see an item, given what is hidden.
    fn is_shown(&self, store: &Store, bound: &Bound, id: Id) -> bool {
        // Whatever is hidden or in a hidden folder is quiet as well.
        if self.hidden == Hidden::None || store.flags(id) & flags::QUIET == 0 {
            return true;
        }
        let unwanted = match self.hidden {
            Hidden::Protected => flags::HIDDEN | flags::SYSTEM,
            _ => flags::HIDDEN,
        };
        let mut at = id;
        while at != ROOT
            && !self
                .within
                .is_some_and(|top| bound.folders[top].contains(at))
        {
            if store.flags(at) & unwanted == unwanted {
                return false;
            }
            at = store.parent(at);
        }
        true
    }

    /// Best first.
    fn compare(&self, stores: &[&Store], order: Order, one: &Hit, other: &Hit) -> Ordering {
        fn name<'a>(hit: &'a Hit, stores: &[&Store], order: Order) -> &'a [u8] {
            hit.name
                .get_or_init(|| sort_key(stores[hit.store].name(hit.id), order.collation))
        }
        let by_key = other.key.cmp(&one.key);
        let by_name = || name(one, stores, order).cmp(name(other, stores, order));
        match order.sort {
            SearchSort::Name if order.descending => by_name().reverse(),
            _ => by_key.then_with(by_name),
        }
        // The order must not depend on which thread was faster.
        .then_with(|| (one.store, one.id).cmp(&(other.store, other.id)))
    }

    /// How the Chinese characters of a name were typed.
    pub fn readings(&self, name: &str) -> impl Iterator<Item = Reading> {
        let mut readings = vec![];
        self.tree.readings(&Name::new(name), &mut readings);
        // Two words can explain the same character.
        readings.sort_by_key(|reading| reading.range.start);
        readings.dedup_by_key(|reading| reading.range.start);
        readings.into_iter()
    }

    pub fn describe(&self, store: &Store, hit: &Hit) -> SearchHit {
        let text = store.name(hit.id);
        let name = Name::new(text);
        let mut ranges = vec![];
        self.tree.highlight(&name, &mut ranges);
        SearchHit {
            path: store.path(hit.id),
            name: text.to_owned(),
            kind: store.kind(hit.id),
            size: store.size(hit.id).map(|size| size as f64),
            modified_ms: store
                .modified_seconds(hit.id)
                .map(|seconds| i64::from(seconds) * 1000),
            method: hit.method,
            highlights: join(ranges),
            excerpt: None,
        }
    }
}

fn kinds(list: &[FileKind]) -> Node {
    Node::Kinds(list.iter().fold(0, |all, kind| all | 1 << *kind as u16))
}

/// Sorted and without overlaps.
fn join(mut ranges: Vec<TextRange>) -> Vec<TextRange> {
    ranges.sort_unstable_by_key(|range| range.start);
    let mut joined: Vec<TextRange> = vec![];
    for range in ranges {
        match joined.last_mut() {
            Some(last) if range.start <= last.end => last.end = last.end.max(range.end),
            _ => joined.push(range),
        }
    }
    joined
}

/// The best hits so far. Now and then drops those that will not be needed.
struct Best {
    total: u32,
    hits: Vec<Hit>,
    wanted: usize,
}

impl Best {
    fn new(wanted: usize) -> Self {
        Self {
            total: 0,
            hits: vec![],
            wanted,
        }
    }

    fn add(&mut self, hit: Hit, compare: &impl Fn(&Hit, &Hit) -> Ordering) {
        self.total += 1;
        self.hits.push(hit);
        if self.hits.len() >= 2 * self.wanted + 256 {
            self.cut(compare);
        }
    }

    fn cut(&mut self, compare: &impl Fn(&Hit, &Hit) -> Ordering) {
        if self.hits.len() > self.wanted {
            self.hits.select_nth_unstable_by(self.wanted, compare);
            self.hits.truncate(self.wanted);
        }
    }

    fn join(mut self, other: Self, compare: &impl Fn(&Hit, &Hit) -> Ordering) -> Self {
        self.total += other.total;
        self.hits.extend(other.hits);
        self.cut(compare);
        self
    }
}

fn recent_days() -> i64 {
    clock::start(clock::today()) / 1000
}

/// 7 for today, 0 for what was not changed for years.
fn recency(modified: Option<u32>, today: i64) -> u64 {
    const DAYS: [i64; 7] = [0, 2, 7, 30, 90, 365, 1095];
    let Some(modified) = modified else {
        return 0;
    };
    let ago = today - i64::from(modified);
    DAYS.iter().filter(|&&days| ago <= days * 86_400).count() as u64
}

fn hit(store: &Store, number: usize, id: Id, matched: Matched, order: Order, today: i64) -> Hit {
    let modified = store.modified_seconds(id);
    // Items without the property are last in both directions.
    let property = |value: Option<u64>| match value {
        Some(value) if order.descending => 1 << 63 | value,
        Some(value) => 1 << 63 | (i64::MAX as u64 - value),
        None => 0,
    };
    let key = match order.sort {
        SearchSort::Relevance => {
            let loud = u64::from(store.flags(id) & flags::QUIET == 0);
            let modified_key = u64::from(modified.unwrap_or(0));
            match matched {
                Some((rank, _)) => {
                    let value = u64::from(rank.value());
                    // A shorter name and a recent change are worth about the same.
                    let rest = (value & 0x7F) + recency(modified, today) * 16;
                    u64::from(rank.is_strong()) << 60
                        | loud << 59
                        | value >> 7 << 48
                        | rest << 40
                        | modified_key
                }
                None => modified_key,
            }
        }
        SearchSort::Name => 0,
        SearchSort::Kind => property(Some(store.kind(id) as u64)),
        SearchSort::Modified => property(modified.map(u64::from)),
        SearchSort::Size => property(store.size(id)),
    };
    Hit {
        store: number,
        id,
        method: matched.map_or(MatchMethod::Exact, |(_, method)| method),
        key,
        name: OnceCell::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::disk;
    use crate::syntax::parse;
    use std::path::MAIN_SEPARATOR_STR;

    const ROOT_PATH: &str = if cfg!(windows) { r"D:\files" } else { "/files" };

    /// With folders before what is in them, and `/` between the names. A name with an
    /// extension is a file.
    fn store(paths: &[&str]) -> Store {
        store_of(ROOT_PATH, paths)
    }

    fn store_of(root: &str, paths: &[&str]) -> Store {
        let mut store = Store::new(root);
        for path in paths {
            let mut parent = ROOT;
            for name in path.split('/') {
                let found = disk::Found {
                    name: name.to_owned(),
                    fingerprint: Name::new(name).fingerprint(),
                    folder: !name.contains('.'),
                    flags: 0,
                    size: 1,
                    modified_ms: Some(0),
                };
                parent = store.put(parent, &found).id;
            }
        }
        store
    }

    fn full(path: &str) -> String {
        format!("{ROOT_PATH}/{path}").replace('/', MAIN_SEPARATOR_STR)
    }

    /// The names that are found in both passes, sorted.
    fn found(stores: &[&Store], text: &str, filters: &SearchFilters) -> Vec<String> {
        let tagged = |name: &str| match name {
            "重要" => vec![full("项目/a.txt")],
            "待审核" => vec![full("图片/b.png")],
            "重要,待审核" => vec![full("c.txt")],
            _ => vec![],
        };
        let expression = parse(text, clock::today()).expression;
        let plan = Plan::new(&expression, filters, &Options::default(), &tagged);
        let order = Order {
            sort: SearchSort::Name,
            descending: false,
            collation: ChineseCollation::Pinyin,
        };
        let mut names = vec![];
        for pass in [Pass::Strict, Pass::Similar] {
            if pass == Pass::Strict || plan.has_words() {
                let found = plan.run(stores, pass, order, 0..200, &CancelToken::new());
                let hits = found.unwrap().hits.into_iter();
                names.extend(hits.map(|hit| stores[hit.store].name(hit.id).to_owned()));
            }
        }
        names.sort();
        names
    }

    #[test]
    fn a_folder_is_left_out_only_when_it_is_named_as_written() {
        let store = store(&["草稿/a.txt", "操稿/b.txt", "其他/c.txt"]);
        let search = |text| found(&[&store], text, &SearchFilters::default());
        assert_eq!(search("txt 位置:caogao"), ["a.txt", "b.txt"]);
        assert_eq!(search("txt -位置:草稿"), ["b.txt", "c.txt"]);
        assert_eq!(search("txt -(位置:草稿 OR 位置:其他)"), ["b.txt"]);
        assert_eq!(search("txt -位置:caogao"), ["a.txt", "b.txt", "c.txt"]);
        // Only in the part that is left out.
        assert_eq!(search("-位置:草稿 位置:caogao"), ["b.txt"]);
    }

    #[test]
    fn several_folders_and_tags_can_follow_a_full_width_colon() {
        let store = store(&[
            "北京/a.txt",
            "上海/b.txt",
            "草稿/d.txt",
            "项目/a.txt",
            "标签：甲、乙.txt",
            "标签：待审核、旧版.txt",
            "位置：天津、重庆.txt",
            "位置：天津、重庆 2.txt",
        ]);
        let search = |text: &str| found(&[&store], text, &SearchFilters::default());
        for colon in [":", "："] {
            let search = |text: &str| search(&text.replace(':', colon));
            assert_eq!(search("位置:北京、上海"), ["a.txt", "b.txt"]);
            assert_eq!(search("位置:北京，上海"), ["a.txt", "b.txt"]);
            assert_eq!(search("位置:北京|旧版"), ["a.txt"]);
            assert_eq!(search("位置:草稿、旧版"), ["d.txt"]);
            let rest = search("txt -位置:草稿、旧版");
            assert!(!rest.contains(&"d.txt".into()) && rest.contains(&"a.txt".into()));
            assert_eq!(search("标签:重要、紧急"), ["a.txt"]);
        }
        // The folder can also be in another store, and the items of a tag nowhere.
        let other = store_of(&full("其他"), &["深圳/s.txt"]);
        let both = |text| found(&[&store, &other], text, &SearchFilters::default());
        assert_eq!(both("位置：深圳、旧版"), ["s.txt"]);
        assert_eq!(search("标签：待审核、旧版"), Vec::<String>::new());
        // Names, because there is no such tag or folder.
        assert_eq!(search("标签：甲、乙"), ["标签：甲、乙.txt"]);
        let names = ["位置：天津、重庆 2.txt", "位置：天津、重庆.txt"];
        assert_eq!(search("位置：天津、重庆"), names);
    }

    #[test]
    fn the_name_of_the_location_counts_too() {
        let store = store_of(&full("工作/项目"), &["a.txt", "图片/b.txt"]);
        let search = |text| found(&[&store], text, &SearchFilters::default());
        assert_eq!(search("txt 位置:项目"), ["a.txt", "b.txt"]);
        assert_eq!(search("txt 位置:xiangmu"), ["a.txt", "b.txt"]);
        assert_eq!(search("txt 位置:图片"), ["b.txt"]);
        assert_eq!(search("txt 位置:工作"), Vec::<String>::new());
        assert_eq!(search("txt -位置:项目"), Vec::<String>::new());
    }

    #[test]
    fn names_with_a_full_width_colon_are_found_when_there_is_no_such_tag_or_folder() {
        let names = [
            "位置：北京.docx",
            "标签：重点.txt",
            "标签：重要.txt",
            "日期：（待定）.md",
        ];
        let first = store(&names);
        let search = |stores: &[&Store], text: &str| found(stores, text, &SearchFilters::default());
        for name in [names[0], names[1], names[3]] {
            assert_eq!(search(&[&first], name), [name]);
        }
        // With a folder or tag of that name, it is a condition only.
        let folders = store(&["北京/a.txt", "位置：北京.docx"]);
        assert_eq!(search(&[&folders], "位置：北京"), ["a.txt"]);
        assert_eq!(search(&[&folders], "txt -位置：北京"), Vec::<String>::new());
        let second = store(&["项目/a.txt"]);
        assert_eq!(search(&[&first, &second], "标签：重要"), ["a.txt"]);
    }

    #[test]
    fn a_slash_is_a_sign_that_names_replace() {
        let store = store(&[
            "TCP-IP协议.pdf",
            "TCP_IP.txt",
            "TCP IP.md",
            "TCPIP.doc",
            "A-B测试.docx",
            "AC-DC.mp3",
            "AC／DC.flac",
            "其他.txt",
        ]);
        let found = |text: &str| found(&[&store], text, &SearchFilters::default());
        let tcp = ["TCP IP.md", "TCP-IP协议.pdf", "TCPIP.doc", "TCP_IP.txt"];
        assert_eq!(found("TCP/IP"), tcp);
        assert_eq!(found("tcp/ip 协议"), ["TCP-IP协议.pdf"]);
        assert_eq!(found("TCP/IP*"), tcp);
        assert_eq!(found("A/B测试"), ["A-B测试.docx"]);
        assert_eq!(found("AC/DC"), ["AC-DC.mp3", "AC／DC.flac"]);
        // Whoever leaves something out means the same names.
        let others = ["A-B测试.docx", "AC-DC.mp3", "AC／DC.flac", "其他.txt"];
        assert_eq!(found("*.* -TCP/IP"), others);
        // In quotes only as written, which on Windows is the sign of full width.
        assert_eq!(found("\"AC/DC\""), ["AC／DC.flac"]);
        assert_eq!(found("\"TCP/IP\""), [""; 0]);
        // Not a folder and a name in it, and nothing else stands for the sign.
        assert_eq!(found("其他/TCP"), [""; 0]);
    }

    #[test]
    fn question_marks_of_full_width_are_part_of_a_name() {
        let store = store(&["为什么要学习？.docx", "学习方法.docx", "学习？吗.txt"]);
        let found = |text: &str| found(&[&store], text, &SearchFilters::default());
        assert_eq!(found("学习？"), ["为什么要学习？.docx", "学习？吗.txt"]);
        // Also next to a real wildcard.
        assert_eq!(found("学习？*"), ["学习？吗.txt"]);
        assert_eq!(found("*学习？*.docx"), ["为什么要学习？.docx"]);
        assert_eq!(found("学习?*.docx"), ["学习方法.docx"]);
        assert_eq!(found("*.docx -学习？"), ["学习方法.docx"]);
    }

    #[test]
    fn several_tags_and_folders_can_be_given() {
        let one = store(&["项目/a.txt", "图片/b.png", "c.txt", "Smith, John/d.txt"]);
        let other = store(&["John/e.txt", "项目/f.txt"]);
        let found = |text: &str| found(&[&one, &other], text, &SearchFilters::default());
        for (text, expected) in [
            ("标签:重要", &["a.txt"][..]),
            ("标签:重要、待审核", &["a.txt", "b.png"]),
            ("标签:重要，待审核", &["a.txt", "b.png"]),
            ("标签:#重要;#待审核", &["a.txt", "b.png"]),
            ("标签:(重要 OR 待审核)", &["a.txt", "b.png"]),
            ("标签:\"重要\",待审核", &["a.txt", "b.png"]),
            ("标签:重要,\"待审核\"", &["a.txt", "b.png"]),
            // While the second one is typed.
            ("标签:重要,", &["a.txt"]),
            ("标签:重要,没有", &["a.txt"]),
            // There is a tag with this name.
            ("标签:重要,待审核", &["c.txt"]),
            ("标签:\"重要、待审核\"", &[]),
            ("位置:项目,图片", &["a.txt", "b.png", "f.txt"]),
            ("位置:项目、图片 a", &["a.txt"]),
            // The folder with this name, in whichever place it is.
            ("位置:\"Smith, John\"", &["d.txt"]),
            ("位置:mith,", &["d.txt"]),
            ("位置:\"项目,图片\"", &[]),
            ("*.* -位置:项目,图片", &["c.txt", "d.txt", "e.txt"]),
        ] {
            assert_eq!(found(text), expected, "{text}");
        }
        let one = store(&["a,b/1.txt", "a/2.txt"]);
        let other = store(&["b/3.txt"]);
        let found = |text| super::tests::found(&[&one, &other], text, &SearchFilters::default());
        assert_eq!(found("in:a,b"), ["1.txt"]);
        let list = format!("in:{},{}", full("a"), full("b"));
        assert_eq!(found(&list), ["2.txt", "3.txt"]);
        assert_eq!(found(&format!("in:{}", full("a,b"))), ["1.txt"]);
    }

    #[test]
    fn extensions_of_the_filters_are_written_like_those_in_the_text() {
        let store = store(&["a.docx", "b.tar.gz", "c.gz", "d.txt"]);
        for (extension, expected) in [
            ("docx", &["a.docx"][..]),
            (".docx", &["a.docx"]),
            ("*.DOCX", &["a.docx"]),
            ("tar.gz", &["b.tar.gz"]),
            (".tar.gz", &["b.tar.gz"]),
            ("gz", &["b.tar.gz", "c.gz"]),
        ] {
            let filters = SearchFilters {
                extensions: vec![extension.to_owned()],
                ..SearchFilters::default()
            };
            assert_eq!(found(&[&store], "", &filters), expected, "{extension}");
            let text = format!("ext:{extension}");
            let none = SearchFilters::default();
            assert_eq!(found(&[&store], &text, &none), expected, "{text}");
        }
    }
}
