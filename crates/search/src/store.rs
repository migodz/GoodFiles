//! Names and properties of everything below one folder, in columns: about 60 bytes for a file.
//! An entry knows the folder it is in, so moving or renaming a folder changes one entry.
//!
//! What was saved is read in the file itself, see [`crate::map`]; the memory of the process only
//! has what differs from it. Saving everything to a new file makes that small again.

use crate::column::Column;
use crate::disk::Found;
use crate::map::{self, ALIGNMENT, Map, Parts, Plain, Text, View};
use crate::paths;
use gf_contracts::{FileKind, TimestampMs};
use gf_matcher::{Fingerprint, Name};
use rayon::prelude::*;
use std::io::{Error, ErrorKind, Read, Result, Write};
use std::path::{MAIN_SEPARATOR, Path};

/// Number of an entry. Stays the same until [`Store::compact`].
pub type Id = u32;

/// The folder that the store describes. It is no result itself.
pub const ROOT: Id = 0;

const NONE: Id = Id::MAX;

pub mod flags {
    pub const HIDDEN: u8 = 1;
    pub const SYSTEM: u8 = 2;
    /// A link or junction. What it leads to is not read again.
    pub const LINK: u8 = 4;
    /// Below a folder that belongs to Windows or to an application. Ranks last.
    pub const QUIET: u8 = 8;
    pub(super) const GONE: u8 = 16;
}

pub struct Store {
    root: String,
    names: Names,
    starts: Column<u32>,
    parents: Column<Id>,
    /// See [`Fingerprint`].
    fingerprints: Column<u64>,
    /// See [`Facts`].
    facts: Column<u64>,
    /// Seconds since 1970. 0 when unknown.
    modified: Column<u32>,
    children: Children,
    gone: usize,
    /// Something was removed or hidden, and what is below it does not know yet.
    unsettled: bool,
    /// Folders below the root whose names are missing here because the user excluded them.
    pub left_out: Vec<String>,
    /// What the user excluded, as written in the settings, if everything else is here.
    pub chosen: Option<Vec<String>>,
}

/// All names, one after another.
#[derive(Default)]
struct Names {
    base: Text,
    /// What comes after `base`.
    tail: String,
}

impl Names {
    /// Nothing for what is damaged.
    fn get(&self, start: usize, length: usize) -> &str {
        let base = self.base.text();
        let name = match start.checked_sub(base.len()) {
            Some(start) => self.tail.get(start..start + length),
            None => base.get(start..start + length),
        };
        name.unwrap_or("")
    }

    /// Where the name starts.
    fn push(&mut self, name: &str) -> u32 {
        if self.tail.capacity() - self.tail.len() < name.len() {
            let more = name.len().max(self.tail.len() / 8).max(4096);
            self.tail.reserve_exact(more);
        }
        let start = self.base.text().len() + self.tail.len();
        self.tail.push_str(name);
        start as u32
    }
}

/// Size (43 bits), length of the name (11), kind (4) and flags (6) of an entry.
#[derive(Clone, Copy, PartialEq)]
struct Facts(u64);

impl Facts {
    const LARGEST: u64 = (1 << 43) - 1;

    fn new(size: u64, length: usize, kind: FileKind, flags: u8) -> Self {
        let low = u64::from(flags) | (kind as u64) << 6 | (length as u64) << 10;
        Self(low | size.min(Self::LARGEST) << 21)
    }

    fn flags(self) -> u8 {
        (self.0 & 0x3F) as u8
    }

    fn with_flags(self, flags: u8) -> Self {
        Self(self.0 & !0x3F | u64::from(flags))
    }

    fn kind(self) -> u8 {
        (self.0 >> 6 & 0xF) as u8
    }

    fn length(self) -> usize {
        (self.0 >> 10 & 0x7FF) as usize
    }

    fn with_length(self, length: usize) -> Self {
        Self(self.0 & !(0x7FF << 10) | (length as u64) << 10)
    }

    fn size(self) -> u64 {
        self.0 >> 21
    }
}

/// Finds entries by folder and name: hash tables of their numbers. Entries stay in them when
/// they are removed or get another name, so what is found has to be compared.
#[derive(Default)]
struct Children {
    /// Never changed: the places of new entries are far from each other.
    base: View<Id>,
    /// Entries that are not in `base`, or were renamed since.
    more: Vec<Id>,
    /// Places of `more` that are taken.
    taken: usize,
}

/// The places of a hash table to look at, one after another.
fn places(length: usize, hash: u32) -> impl Iterator<Item = usize> {
    let home = ((u64::from(hash) * length as u64) >> 32) as usize;
    (home..length).chain(0..home)
}

/// Whether the entry was missing.
fn insert(table: &mut [Id], hash: u32, id: Id) -> bool {
    for at in places(table.len(), hash) {
        if table[at] == id {
            return false;
        }
        if table[at] == NONE {
            table[at] = id;
            return true;
        }
    }
    false
}

/// An empty table with room for this many entries.
fn table(room: usize) -> Vec<Id> {
    vec![NONE; room.max(64) * 5 / 4 + 1]
}

/// A set of entries.
#[derive(Default)]
pub struct Ids(Vec<u64>);

impl Ids {
    pub fn insert(&mut self, id: Id) {
        let word = id as usize / 64;
        if word >= self.0.len() {
            self.0.resize(word + word / 8 + 1, 0);
        }
        self.0[word] |= 1 << (id % 64);
    }

    pub fn is_empty(&self) -> bool {
        self.0.iter().all(|&word| word == 0)
    }

    pub fn contains(&self, id: Id) -> bool {
        self.0
            .get(id as usize / 64)
            .is_some_and(|word| word & 1 << (id % 64) != 0)
    }
}

impl FromIterator<Id> for Ids {
    fn from_iter<T: IntoIterator<Item = Id>>(ids: T) -> Self {
        let mut all = Self::default();
        ids.into_iter().for_each(|id| all.insert(id));
        all
    }
}

/// What was found again while folders were read.
#[derive(Default)]
pub struct Reading {
    /// Folders that were read to their end.
    pub read: Ids,
    pub seen: Ids,
}

pub struct Put {
    pub id: Id,
    pub new: bool,
}

/// Windows does not tell apart upper and lower case.
pub fn lower(c: char) -> char {
    match c {
        c if c.is_ascii() => c.to_ascii_lowercase(),
        c => c.to_lowercase().next().unwrap_or(c),
    }
}

pub fn same_name(one: &str, other: &str) -> bool {
    one == other || one.chars().map(lower).eq(other.chars().map(lower))
}

pub fn begins_with(name: &str, start: &str) -> bool {
    let mut letters = name.chars().map(lower);
    start.chars().map(lower).all(|c| letters.next() == Some(c))
}

fn hash(parent: Id, name: &str) -> u32 {
    const FACTOR: u64 = 0x9E37_79B9_7F4A_7C15;
    let start = u64::from(parent).wrapping_mul(FACTOR);
    let hash = name.chars().map(lower).fold(start, |hash, c| {
        (hash.rotate_left(5) ^ u64::from(c)).wrapping_mul(FACTOR)
    });
    (hash >> 32) as u32
}

fn kind_of(name: &str, folder: bool) -> FileKind {
    match name.rsplit_once('.') {
        _ if folder => FileKind::Folder,
        Some((_, extension)) => FileKind::of_extension(extension),
        None => FileKind::Other,
    }
}

/// The numbers of the kinds are part of the contract.
const KINDS: [FileKind; 16] = [
    FileKind::Folder,
    FileKind::Other,
    FileKind::Image,
    FileKind::Video,
    FileKind::Audio,
    FileKind::Document,
    FileKind::Spreadsheet,
    FileKind::Presentation,
    FileKind::Pdf,
    FileKind::Text,
    FileKind::Code,
    FileKind::Archive,
    FileKind::Font,
    FileKind::Design,
    FileKind::Application,
    FileKind::Shortcut,
];

fn seconds(modified_ms: Option<TimestampMs>) -> u32 {
    let seconds = modified_ms.unwrap_or(0).div_euclid(1000);
    seconds.clamp(0, i64::from(u32::MAX)) as u32
}

impl Store {
    /// `root` is a path as `path_text` writes it.
    pub fn new(root: &str) -> Self {
        let mut store = Self {
            root: root.to_owned(),
            names: Names::default(),
            starts: Column::default(),
            parents: Column::default(),
            fingerprints: Column::default(),
            facts: Column::default(),
            modified: Column::default(),
            children: Children::default(),
            gone: 0,
            unsettled: false,
            left_out: vec![],
            chosen: None,
        };
        store.push(ROOT, "", Facts::new(0, 0, FileKind::Folder, 0), 0);
        store
    }

    fn push(&mut self, parent: Id, name: &str, facts: Facts, modified: u32) -> Id {
        let id = self.parents.len() as Id;
        self.starts.push(0);
        self.parents.push(parent);
        self.fingerprints.push(0);
        self.facts.push(facts.0);
        self.modified.push(modified);
        self.set_name(id, name);
        id
    }

    fn set_name(&mut self, id: Id, name: &str) {
        let start = self.names.push(name);
        self.starts.set(id as usize, start);
        self.set_facts(id, self.facts(id).with_length(name.len()));
    }

    #[inline]
    fn facts(&self, id: Id) -> Facts {
        Facts(self.facts.get(id as usize))
    }

    fn set_facts(&mut self, id: Id, facts: Facts) {
        self.facts.set(id as usize, facts.0);
    }

    pub fn root(&self) -> &str {
        &self.root
    }

    /// Number of files and folders.
    pub fn len(&self) -> usize {
        self.parents.len() - self.gone - 1
    }

    /// All numbers that were given out, those of removed entries included.
    pub fn slots(&self) -> Id {
        self.parents.len() as Id
    }

    pub fn is_gone(&self, id: Id) -> bool {
        self.flags(id) & flags::GONE != 0
    }

    pub fn name(&self, id: Id) -> &str {
        let start = self.starts.get(id as usize) as usize;
        self.names.get(start, self.facts(id).length())
    }

    pub fn fingerprint(&self, id: Id) -> Fingerprint {
        Fingerprint(self.fingerprints.get(id as usize))
    }

    pub fn flags(&self, id: Id) -> u8 {
        self.facts(id).flags()
    }

    pub fn kind(&self, id: Id) -> FileKind {
        KINDS[usize::from(self.facts(id).kind())]
    }

    pub fn is_folder(&self, id: Id) -> bool {
        self.kind(id) == FileKind::Folder
    }

    /// Folders have none.
    pub fn size(&self, id: Id) -> Option<u64> {
        (!self.is_folder(id)).then(|| self.facts(id).size())
    }

    pub fn modified_seconds(&self, id: Id) -> Option<u32> {
        Some(self.modified.get(id as usize)).filter(|&seconds| seconds != 0)
    }

    pub fn parent(&self, id: Id) -> Id {
        self.parents.get(id as usize)
    }

    pub fn path(&self, id: Id) -> String {
        let mut names = vec![];
        let mut at = id;
        while at != ROOT {
            names.push(self.name(at));
            at = self.parent(at);
        }
        let mut path = self.root.clone();
        for name in names.iter().rev() {
            if !path.ends_with(MAIN_SEPARATOR) {
                path.push(MAIN_SEPARATOR);
            }
            path.push_str(name);
        }
        path
    }

    /// Whether an entry is in one of the folders, at any depth.
    pub fn is_below(&self, id: Id, folder: impl Fn(Id) -> bool) -> bool {
        let mut at = id;
        while at != ROOT {
            at = self.parent(at);
            if folder(at) {
                return true;
            }
        }
        false
    }

    pub fn find(&self, path: &str) -> Option<Id> {
        let names = paths::below(&self.root, path)?.split(MAIN_SEPARATOR);
        let mut names = names.filter(|name| !name.is_empty());
        names.try_fold(ROOT, |folder, name| self.child(folder, name))
    }

    /// The entry with exactly this name, or else one that differs in upper and lower case.
    pub fn child(&self, parent: Id, name: &str) -> Option<Id> {
        let hash = hash(parent, name);
        let mut similar = None;
        for table in [&self.children.more[..], self.children.base.slice()] {
            for at in places(table.len(), hash) {
                let id = table[at];
                if id == NONE {
                    break;
                }
                if self.parent(id) != parent || self.is_gone(id) {
                    continue;
                }
                let found = self.name(id);
                if found == name {
                    return Some(id);
                }
                if similar.is_none() && same_name(found, name) {
                    similar = Some(id);
                }
            }
        }
        similar
    }

    fn hash(&self, id: Id) -> u32 {
        hash(self.parent(id), self.name(id))
    }

    fn enter(&mut self, id: Id) {
        let children = &self.children;
        if (children.taken + 1) * 5 > children.more.len() * 4 {
            let known = std::mem::take(&mut self.children.more);
            // Removed ones have to be told apart from the others only here.
            let known = known
                .into_iter()
                .filter(|&id| id != NONE && !self.is_gone(id));
            let known: Vec<Id> = known.collect();
            let hashes = known.par_iter().with_min_len(4096);
            let hashes: Vec<u32> = hashes.map(|&id| self.hash(id)).collect();
            self.children.more = table(known.len() + known.len() / 2);
            self.children.taken = 0;
            for (id, hash) in known.into_iter().zip(hashes) {
                self.children.taken += usize::from(insert(&mut self.children.more, hash, id));
            }
        }
        let hash = self.hash(id);
        self.children.taken += usize::from(insert(&mut self.children.more, hash, id));
    }

    /// Whether an item itself makes what is in it unlikely to be looked for.
    fn is_quiet(&self, parent: Id, name: &str, folder: bool, own: u8) -> bool {
        const EVERYWHERE: [&str; 3] = ["AppData", "node_modules", "__pycache__"];
        const ON_DRIVES: [&str; 6] = [
            "Windows",
            "Windows.old",
            "Program Files",
            "Program Files (x86)",
            "ProgramData",
            "Recovery",
        ];
        let is = |names: &[&str]| names.iter().any(|quiet| same_name(name, quiet));
        let on_drive = parent == ROOT && self.root.len() == 3;
        own & (flags::HIDDEN | flags::SYSTEM) != 0
            || folder && (name.starts_with('.') || is(&EVERYWHERE) || on_drive && is(&ON_DRIVES))
    }

    /// Adds an item to a folder, or brings a known one up to date.
    pub fn put(&mut self, parent: Id, found: &Found) -> Put {
        let name = &*found.name;
        let known = self.child(parent, name).filter(|&id| self.name(id) == name);
        if let Some(id) = known
            && self.is_folder(id) != found.folder
        {
            self.remove(id);
            return self.put(parent, found);
        }
        let quiet = self.flags(parent) & flags::QUIET != 0
            || self.is_quiet(parent, name, found.folder, found.flags);
        let flags = found.flags | if quiet { flags::QUIET } else { 0 };
        let size = if found.folder { 0 } else { found.size };
        let kind = kind_of(name, found.folder);
        let modified = seconds(found.modified_ms);
        if let Some(id) = known {
            let length = self.facts(id).length();
            let facts = Facts::new(size, length, kind, flags);
            self.unsettled |= found.folder && (self.flags(id) ^ flags) & flags::QUIET != 0;
            self.set_facts(id, facts);
            self.modified.set(id as usize, modified);
            // In case it was saved by a version that found out another one.
            self.fingerprints.set(id as usize, found.fingerprint.0);
            return Put { id, new: false };
        }
        let id = self.push(parent, name, Facts::new(size, 0, kind, flags), modified);
        self.fingerprints.set(id as usize, found.fingerprint.0);
        self.enter(id);
        Put { id, new: true }
    }

    /// Removes an entry. What is below it follows with [`Store::settle`].
    pub fn remove(&mut self, id: Id) {
        if id == ROOT || self.is_gone(id) {
            return;
        }
        self.unsettled |= self.is_folder(id);
        self.set_facts(id, self.facts(id).with_flags(self.flags(id) | flags::GONE));
        self.gone += 1;
    }

    /// Gives an entry another name or folder; what is below it stays. Nothing else may have the
    /// name, and the folder may not be below the entry.
    pub fn rename(&mut self, id: Id, parent: Id, name: &str) {
        if id == ROOT || self.is_gone(id) || id == parent || self.is_below(parent, |at| at == id) {
            return;
        }
        self.parents.set(id as usize, parent);
        self.set_name(id, name);
        let fingerprint = Name::new(name).fingerprint();
        self.fingerprints.set(id as usize, fingerprint.0);
        let facts = self.facts(id);
        let kind = kind_of(name, self.is_folder(id));
        self.set_facts(
            id,
            Facts::new(facts.size(), name.len(), kind, facts.flags()),
        );
        self.unsettled = true;
        self.enter(id);
    }

    /// Removes what is in the folders that were read and was not seen there.
    pub fn remove_unseen(&mut self, reading: &Reading) {
        for id in 1..self.slots() {
            if reading.read.contains(self.parent(id)) && !reading.seen.contains(id) {
                self.remove(id);
            }
        }
    }

    /// Removes what is below removed folders, and finds out again what is quiet.
    pub fn settle(&mut self) {
        if !std::mem::take(&mut self.unsettled) {
            return;
        }
        let mut settled = Ids::default();
        settled.insert(ROOT);
        let mut trail = vec![];
        for id in 1..self.slots() {
            let mut at = id;
            while !settled.contains(at) {
                trail.push(at);
                at = self.parent(at);
            }
            // From the top down.
            while let Some(at) = trail.pop() {
                settled.insert(at);
                let above = self.flags(self.parent(at));
                let own = self.flags(at);
                let folder = self.is_folder(at);
                // The names of files say nothing, and there are many.
                let name = if folder { self.name(at) } else { "" };
                let quiet =
                    above & flags::QUIET != 0 || self.is_quiet(self.parent(at), name, folder, own);
                let mut now = own & !flags::QUIET | if quiet { flags::QUIET } else { 0 };
                if above & !own & flags::GONE != 0 {
                    now |= flags::GONE;
                    self.gone += 1;
                }
                self.set_facts(at, self.facts(at).with_flags(now));
            }
        }
    }

    /// Whether removed entries take up so much that [`Store::compact`] is worth it.
    pub fn is_sparse(&self) -> bool {
        self.gone > 10_000 && self.gone * 4 > self.parents.len()
    }

    /// Gives the memory of removed entries back. All entries get new numbers.
    pub fn compact(&mut self) {
        self.settle();
        let plan = Plan::new(self, true);
        let length = plan.length();
        let copy = Map::memory(length, |mut bytes| plan.write(&mut bytes));
        if let Ok(store) = copy.and_then(Self::from_map) {
            *self = store;
        }
    }

    /// Gives back the memory that was kept for more entries.
    pub fn shrink(&mut self) {
        self.names.tail.shrink_to_fit();
        self.starts.shrink();
        self.parents.shrink();
        self.fingerprints.shrink();
        self.facts.shrink();
        self.modified.shrink();
    }

    /// Memory of the process in use. What is read in a file is not part of it.
    pub fn bytes(&self) -> usize {
        self.names.base.view().bytes()
            + self.names.tail.capacity()
            + self.starts.bytes()
            + self.parents.bytes()
            + self.fingerprints.bytes()
            + self.facts.bytes()
            + self.modified.bytes()
            + self.children.base.bytes()
            + 4 * self.children.more.capacity()
    }

    /// The part of [`Store::bytes`] that saving gives back.
    pub fn changed(&self) -> usize {
        self.bytes() - self.copied()
    }

    /// Size of what was saved last, in the file or copied from it.
    pub fn saved(&self) -> usize {
        self.mapped() + self.copied()
    }

    fn copied(&self) -> usize {
        let base = [
            self.names.base.view().bytes(),
            self.starts.base(),
            self.parents.base(),
            self.fingerprints.base(),
            self.facts.base(),
            self.modified.base(),
            self.children.base.bytes(),
        ];
        base.iter().sum()
    }

    /// Bytes that are read in a file.
    pub fn mapped(&self) -> usize {
        self.names.base.view().mapped()
            + self.starts.mapped()
            + self.parents.mapped()
            + self.fingerprints.mapped()
            + self.facts.mapped()
            + self.modified.mapped()
            + self.children.base.mapped()
    }

    /// The memory of the file.
    #[cfg(target_os = "linux")]
    pub fn place(&self) -> (*const u8, usize) {
        self.names.base.view().place()
    }

    /// Writes everything as [`Store::open`] reads it. With `compact`, removed entries are left
    /// out and all others get new numbers; call [`Store::settle`] before.
    pub fn write(&self, to: &mut impl Write, compact: bool) -> Result<()> {
        Plan::new(self, compact).write(to)
    }

    /// Uses a file that [`Store::write`] has filled. Fails when it is damaged, or was written by
    /// a version with another format. A file is only read where it is when `map` says so, or
    /// else copied.
    pub fn open(path: &Path, map: bool) -> Result<Self> {
        let mut file = map::open(path)?;
        let length = file.metadata()?.len();
        if !map {
            return Self::read(&mut file, length);
        }
        // Not through the map: here, a drive that cannot be read leads to an error.
        check(&mut file, length, |_, _| ())?;
        let length = usize::try_from(length).map_err(|_| damaged())?;
        Self::from_map(Map::file(file, length, path)?)
    }

    /// The same with a copy in memory. `length` is that of the file.
    pub fn read(from: &mut impl Read, length: u64) -> Result<Self> {
        let length = usize::try_from(length).map_err(|_| damaged())?;
        Self::from_map(Map::memory(length, |bytes| {
            check(from, length as u64, |at, piece| {
                bytes[at..at + piece.len()].copy_from_slice(piece);
            })
        })?)
    }

    /// The contents have been checked.
    fn from_map(map: Map) -> Result<Self> {
        let mut parts = map.parts();
        let numbers = parts.next::<u64>(NUMBERS)?;
        let numbers = numbers.slice();
        if numbers[0] != FORMAT {
            return Err(damaged());
        }
        let count = |at: usize| usize::try_from(numbers[at]).map_err(|_| damaged());
        let mut string = |at: usize| {
            let bytes = parts.next::<u8>(count(at)?)?;
            let text = str::from_utf8(bytes.slice()).map_err(|_| damaged())?;
            Ok::<_, Error>(text.to_owned())
        };
        let (root, left_out, chosen) = (string(1)?, string(2)?, string(3)?);
        let list = |text: &str| text.split_terminator('\0').map(str::to_owned).collect();
        let base = Text::new(parts.next(count(4)?)?)?;
        let (entries, gone, places) = (count(5)?, count(6)?, count(7)?);
        if entries == 0 || gone >= entries {
            return Err(damaged());
        }
        fn column<T: Plain>(parts: &mut Parts, entries: usize) -> Result<Column<T>> {
            Ok(Column::new(parts.next(entries)?))
        }
        let store = Self {
            root,
            names: Names {
                base,
                tail: String::new(),
            },
            starts: column(&mut parts, entries)?,
            parents: column(&mut parts, entries)?,
            fingerprints: column(&mut parts, entries)?,
            facts: column(&mut parts, entries)?,
            modified: column(&mut parts, entries)?,
            children: Children {
                base: parts.next(places)?,
                more: vec![],
                taken: 0,
            },
            gone,
            unsettled: false,
            left_out: list(&left_out),
            chosen: chosen.strip_prefix(CHOSEN).map(list),
        };
        // The sum, and nothing else.
        parts.next::<u64>(1)?;
        if !parts.is_empty() {
            return Err(damaged());
        }
        Ok(store)
    }

    /// Continues with a file that was written from this store without `compact`, or with it if
    /// nobody uses the numbers. Returns what is no longer needed: giving its memory back takes a
    /// moment.
    pub fn replace(&mut self, mut saved: Self) -> Self {
        saved.unsettled = self.unsettled;
        std::mem::replace(self, saved)
    }
}

/// How a store is written.
struct Plan<'a> {
    store: &'a Store,
    /// Whether removed entries are left out.
    compact: bool,
    left_out: String,
    chosen: String,
    /// [`FORMAT`], the bytes of the root, `left_out`, `chosen` and all names, the number of
    /// entries, how many of them are removed, and the places in the table.
    numbers: [u64; NUMBERS],
}

const NUMBERS: usize = 8;

impl<'a> Plan<'a> {
    fn new(store: &'a Store, compact: bool) -> Self {
        let left_out = store.left_out.join("\0");
        let chosen = store.chosen.as_ref();
        let chosen = chosen.map_or(String::new(), |chosen| {
            CHOSEN.to_owned() + &chosen.join("\0")
        });
        let mut plan = Self {
            store,
            compact,
            left_out,
            chosen,
            numbers: [0; NUMBERS],
        };
        let names: usize = plan.ids().map(|id| store.facts(id).length()).sum();
        let gone = if compact { 0 } else { store.gone };
        let entries = plan.ids().count();
        plan.numbers = [
            FORMAT,
            store.root.len() as u64,
            plan.left_out.len() as u64,
            plan.chosen.len() as u64,
            names as u64,
            entries as u64,
            gone as u64,
            table_length(entries - gone) as u64,
        ];
        plan
    }

    fn ids(&self) -> impl Iterator<Item = Id> + use<'a> {
        let (store, compact) = (self.store, self.compact);
        (ROOT..store.slots()).filter(move |&id| !compact || !store.is_gone(id))
    }

    /// Bytes of the file.
    fn length(&self) -> usize {
        let [_, root, left_out, chosen, names, entries, _, places] = self.numbers;
        let parts = [
            8 * NUMBERS as u64,
            root,
            left_out,
            chosen,
            names,
            4 * entries,
            4 * entries,
            8 * entries,
            8 * entries,
            4 * entries,
            4 * places,
        ];
        let align = |length: u64| length.next_multiple_of(ALIGNMENT as u64);
        parts.into_iter().map(align).sum::<u64>() as usize + 8
    }

    fn write(&self, to: &mut impl Write) -> Result<()> {
        let store = self.store;
        let mut file = Writer {
            to,
            piece: Vec::with_capacity(PIECE),
            sum: Sum::new(),
        };
        file.column(self.numbers)?;
        for text in [&store.root, &self.left_out, &self.chosen] {
            file.add(text.as_bytes())?;
            file.align()?;
        }
        for id in self.ids() {
            // Exactly as long as counted, also when something is wrong with it.
            let name = store.name(id);
            file.add(name.as_bytes())?;
            for _ in name.len()..store.facts(id).length() {
                file.add(b"?")?;
            }
        }
        file.align()?;
        let mut start = 0;
        file.column(self.ids().map(|id| {
            let length = store.facts(id).length() as u32;
            start += length;
            start - length
        }))?;
        let mut numbers = vec![];
        if self.compact {
            numbers = vec![NONE; store.slots() as usize];
            for (number, id) in (0..).zip(self.ids()) {
                numbers[id as usize] = number;
            }
        }
        let number = |id: Id| numbers.get(id as usize).copied().unwrap_or(id);
        file.column(self.ids().map(|id| number(store.parent(id))))?;
        file.column(self.ids().map(|id| store.fingerprint(id).0))?;
        file.column(self.ids().map(|id| store.facts(id).0))?;
        file.column(self.ids().map(|id| store.modified.get(id as usize)))?;
        let hashes: Vec<u32> = (ROOT..store.slots())
            .into_par_iter()
            .with_min_len(4096)
            .map(|id| hash(number(store.parent(id)), store.name(id)))
            .collect();
        let mut table = vec![NONE; self.numbers[7] as usize];
        for id in (1..store.slots()).filter(|&id| !store.is_gone(id)) {
            insert(&mut table, hashes[id as usize], number(id));
        }
        file.column(table)?;
        file.end()
    }
}

/// Places for this many entries in a file, which stay as they are.
fn table_length(entries: usize) -> usize {
    entries + entries / 2 + 1
}

/// Comes before the list, which may be empty.
const CHOSEN: &str = ":";

/// Raise the last digits when the columns change, or anything that decides what is in them: how
/// names are hashed, letters in lower case, and fingerprints with all readings. On computers that
/// order bytes in another way, the file does not fit either.
const FORMAT: u64 = 0x4746_4E41_4D45_0005;

const PIECE: usize = 1 << 16;

fn damaged() -> Error {
    ErrorKind::InvalidData.into()
}

/// Sums up a file, so that damage is noticed. Four at a time: a processor can do that at once.
struct Sum([u64; 4]);

impl Sum {
    fn new() -> Self {
        Self([FORMAT, 1, 2, 3])
    }

    fn mix(sum: u64, word: u64) -> u64 {
        let mixed = (sum ^ word).wrapping_mul(0x9E37_79B9_7F4A_7C15);
        mixed ^ mixed >> 32
    }

    /// Only the last piece may be shorter than [`PIECE`].
    fn add(&mut self, piece: &[u8]) {
        let mut add = |four: &[[u8; 8]; 4]| {
            for (sum, word) in self.0.iter_mut().zip(four) {
                *sum = Self::mix(*sum, u64::from_le_bytes(*word));
            }
        };
        let (words, rest) = piece.as_chunks::<8>();
        let (fours, words) = words.as_chunks::<4>();
        fours.iter().for_each(&mut add);
        let mut last = [[0; 8]; 4];
        last[..words.len()].copy_from_slice(words);
        if !rest.is_empty() {
            last[words.len()][..rest.len()].copy_from_slice(rest);
        }
        add(&last);
    }

    fn end(&self) -> u64 {
        self.0.into_iter().fold(0, Self::mix)
    }
}

/// Reads a file to its end and gives it to `each` in pieces, with their places. Fails when the
/// sum at the end is another one.
fn check(from: &mut impl Read, length: u64, mut each: impl FnMut(usize, &[u8])) -> Result<()> {
    let length = usize::try_from(length).map_err(|_| damaged())?;
    let end = length.checked_sub(8).ok_or_else(damaged)?;
    let mut sum = Sum::new();
    let mut piece = vec![0; PIECE.min(end)];
    for at in (0..end).step_by(PIECE) {
        let piece = &mut piece[..PIECE.min(end - at)];
        from.read_exact(piece)?;
        sum.add(piece);
        each(at, piece);
    }
    let mut last = [0; 8];
    from.read_exact(&mut last)?;
    each(end, &last);
    if last != sum.end().to_ne_bytes() {
        return Err(damaged());
    }
    Ok(())
}

struct Writer<'a, F> {
    to: &'a mut F,
    piece: Vec<u8>,
    sum: Sum,
}

impl<F: Write> Writer<'_, F> {
    fn add(&mut self, mut bytes: &[u8]) -> Result<()> {
        while !bytes.is_empty() {
            let (now, later) = bytes.split_at(bytes.len().min(PIECE - self.piece.len()));
            self.piece.extend_from_slice(now);
            bytes = later;
            if self.piece.len() == PIECE {
                self.flush()?;
            }
        }
        Ok(())
    }

    fn flush(&mut self) -> Result<()> {
        if !self.piece.is_empty() {
            self.sum.add(&self.piece);
            self.to.write_all(&self.piece)?;
            self.piece.clear();
        }
        Ok(())
    }

    /// A piece ends at a multiple of [`ALIGNMENT`] as well.
    fn align(&mut self) -> Result<()> {
        let missing = self.piece.len().next_multiple_of(ALIGNMENT) - self.piece.len();
        self.add(&[0; ALIGNMENT][..missing])
    }

    fn column<T: Plain>(&mut self, values: impl IntoIterator<Item = T>) -> Result<()> {
        for value in values {
            self.piece.extend_from_slice(value.bytes().as_ref());
            // Values are never cut: their size divides that of a piece.
            if self.piece.len() == PIECE {
                self.flush()?;
            }
        }
        self.align()
    }

    fn end(mut self) -> Result<()> {
        self.flush()?;
        self.to.write_all(&self.sum.end().to_ne_bytes())
    }
}

#[cfg(test)]
mod tests;
