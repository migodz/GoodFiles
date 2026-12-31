//! Names and properties of everything below one folder, in columns: about 60 bytes for a file.
//! An entry knows the folder it is in, so moving or renaming a folder changes one entry.

use crate::disk::Found;
use crate::paths;
use gf_contracts::{FileKind, TimestampMs};
use gf_matcher::{Fingerprint, Name};
use rayon::prelude::*;
use std::io::{Error, ErrorKind, Read, Result, Write};
use std::path::MAIN_SEPARATOR;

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
    /// All names, one after another.
    names: String,
    starts: Vec<u32>,
    parents: Vec<Id>,
    fingerprints: Vec<Fingerprint>,
    facts: Vec<Facts>,
    /// Seconds since 1970. 0 when unknown.
    modified: Vec<u32>,
    children: Children,
    gone: usize,
    /// Something was removed or hidden, and what is below it does not know yet.
    unsettled: bool,
    /// Folders below the root whose names are missing here because the user excluded them.
    pub left_out: Vec<String>,
    /// What the user excluded, as written in the settings, if everything else is here.
    pub chosen: Option<Vec<String>>,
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

/// Finds entries by folder and name: a hash table of their numbers.
#[derive(Default)]
struct Children(Vec<Id>);

impl Children {
    fn home(&self, hash: u32) -> usize {
        ((u64::from(hash) * self.0.len() as u64) >> 32) as usize
    }

    fn next(&self, at: usize) -> usize {
        if at + 1 == self.0.len() { 0 } else { at + 1 }
    }

    fn insert(&mut self, hash: u32, id: Id) {
        let mut at = self.home(hash);
        while self.0[at] != NONE {
            at = self.next(at);
        }
        self.0[at] = id;
    }

    /// `hash` gives the hash of an entry.
    fn remove(&mut self, id: Id, hash: impl Fn(Id) -> u32) {
        let mut hole = self.home(hash(id));
        while self.0[hole] != id {
            if self.0[hole] == NONE {
                return;
            }
            hole = self.next(hole);
        }
        // Moves up what would no longer be found behind the hole.
        let length = self.0.len();
        let distance = |from: usize, to: usize| (to + length - from) % length;
        let mut at = self.next(hole);
        while self.0[at] != NONE {
            let home = self.home(hash(self.0[at]));
            if distance(home, at) >= distance(hole, at) {
                self.0[hole] = self.0[at];
                hole = at;
            }
            at = self.next(at);
        }
        self.0[hole] = NONE;
    }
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

/// Keeps the memory close to what is used; doubling would waste up to half of it.
fn grow<T>(column: &mut Vec<T>, more: usize) {
    if column.capacity() - column.len() < more {
        column.reserve_exact(more.max(column.len() / 8).max(256));
    }
}

fn seconds(modified_ms: Option<TimestampMs>) -> u32 {
    let seconds = modified_ms.unwrap_or(0).div_euclid(1000);
    seconds.clamp(0, i64::from(u32::MAX)) as u32
}

impl Store {
    /// `root` is a path as `path_text` writes it.
    pub fn new(root: &str) -> Self {
        let mut store = Self {
            root: root.to_owned(),
            names: String::new(),
            starts: vec![],
            parents: vec![],
            fingerprints: vec![],
            facts: vec![],
            modified: vec![],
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
        grow(&mut self.starts, 1);
        grow(&mut self.parents, 1);
        grow(&mut self.fingerprints, 1);
        grow(&mut self.facts, 1);
        grow(&mut self.modified, 1);
        self.starts.push(0);
        self.parents.push(parent);
        self.fingerprints.push(Fingerprint::default());
        self.facts.push(facts);
        self.modified.push(modified);
        self.set_name(id, name);
        id
    }

    fn set_name(&mut self, id: Id, name: &str) {
        if self.names.capacity() - self.names.len() < name.len() {
            let more = name.len().max(self.names.len() / 8).max(4096);
            self.names.reserve_exact(more);
        }
        self.starts[id as usize] = self.names.len() as u32;
        self.facts[id as usize] = self.facts[id as usize].with_length(name.len());
        self.names.push_str(name);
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
        let start = self.starts[id as usize] as usize;
        let end = start + self.facts[id as usize].length();
        self.names.get(start..end).unwrap_or("")
    }

    pub fn fingerprint(&self, id: Id) -> Fingerprint {
        self.fingerprints[id as usize]
    }

    pub fn flags(&self, id: Id) -> u8 {
        self.facts[id as usize].flags()
    }

    pub fn kind(&self, id: Id) -> FileKind {
        KINDS[usize::from(self.facts[id as usize].kind())]
    }

    pub fn is_folder(&self, id: Id) -> bool {
        self.kind(id) == FileKind::Folder
    }

    /// Folders have none.
    pub fn size(&self, id: Id) -> Option<u64> {
        (!self.is_folder(id)).then(|| self.facts[id as usize].size())
    }

    pub fn modified_seconds(&self, id: Id) -> Option<u32> {
        Some(self.modified[id as usize]).filter(|&seconds| seconds != 0)
    }

    pub fn parent(&self, id: Id) -> Id {
        self.parents[id as usize]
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
        if self.children.0.is_empty() {
            return None;
        }
        let mut similar = None;
        let mut at = self.children.home(hash(parent, name));
        loop {
            let id = self.children.0[at];
            if id == NONE {
                return similar;
            }
            if self.parent(id) == parent {
                let found = self.name(id);
                if found == name {
                    return Some(id);
                }
                if similar.is_none() && same_name(found, name) {
                    similar = Some(id);
                }
            }
            at = self.children.next(at);
        }
    }

    fn enter(&mut self, id: Id) {
        let entries = self.parents.len() - self.gone;
        if (entries + 1) * 5 > self.children.0.len() * 4 {
            self.enter_all(entries + entries / 2);
        } else {
            let hash = hash(self.parent(id), self.name(id));
            self.children.insert(hash, id);
        }
    }

    /// Fills the table again, with room for this many entries.
    fn enter_all(&mut self, room: usize) {
        self.children = Children::default();
        let hashes: Vec<u32> = (1..self.slots())
            .into_par_iter()
            .with_min_len(4096)
            .map(|id| hash(self.parent(id), self.name(id)))
            .collect();
        self.children.0 = vec![NONE; room.max(64) * 5 / 4 + 1];
        for (id, hash) in (1..).zip(hashes) {
            if !self.is_gone(id) {
                self.children.insert(hash, id);
            }
        }
    }

    fn leave(&mut self, id: Id) {
        let mut children = std::mem::take(&mut self.children);
        children.remove(id, |id| hash(self.parent(id), self.name(id)));
        self.children = children;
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
            let length = self.facts[id as usize].length();
            let facts = Facts::new(size, length, self.kind(id), flags);
            self.unsettled |= found.folder && (self.flags(id) ^ flags) & flags::QUIET != 0;
            self.facts[id as usize] = facts;
            self.modified[id as usize] = modified;
            return Put { id, new: false };
        }
        let id = self.push(parent, name, Facts::new(size, 0, kind, flags), modified);
        self.fingerprints[id as usize] = found.fingerprint;
        self.enter(id);
        Put { id, new: true }
    }

    /// Removes an entry. What is below it follows with [`Store::settle`].
    pub fn remove(&mut self, id: Id) {
        if id == ROOT || self.is_gone(id) {
            return;
        }
        self.unsettled |= self.is_folder(id);
        self.leave(id);
        let facts = &mut self.facts[id as usize];
        *facts = facts.with_flags(facts.flags() | flags::GONE);
        self.gone += 1;
    }

    /// Gives an entry another name or folder; what is below it stays. Nothing else may have the
    /// name, and the folder may not be below the entry.
    pub fn rename(&mut self, id: Id, parent: Id, name: &str) {
        if id == ROOT || self.is_gone(id) || id == parent || self.is_below(parent, |at| at == id) {
            return;
        }
        self.leave(id);
        self.parents[id as usize] = parent;
        self.set_name(id, name);
        self.fingerprints[id as usize] = Name::new(name).fingerprint();
        let facts = self.facts[id as usize];
        let folder = self.is_folder(id);
        self.facts[id as usize] = Facts::new(
            facts.size(),
            name.len(),
            kind_of(name, folder),
            facts.flags(),
        );
        self.unsettled = true;
        let hash = hash(self.parent(id), self.name(id));
        self.children.insert(hash, id);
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
        let mut removed = vec![];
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
                let quiet = above & flags::QUIET != 0
                    || self.is_quiet(self.parent(at), self.name(at), self.is_folder(at), own);
                let mut now = own & !flags::QUIET | if quiet { flags::QUIET } else { 0 };
                if above & !own & flags::GONE != 0 {
                    now |= flags::GONE;
                    removed.push(at);
                }
                let facts = &mut self.facts[at as usize];
                *facts = facts.with_flags(now);
            }
        }
        self.gone += removed.len();
        // They are still in the table. Filling it again soon takes less time than removing each.
        if removed.len() * 100 > self.parents.len() {
            self.enter_all(self.parents.len() - self.gone);
        } else {
            removed.into_iter().for_each(|id| self.leave(id));
        }
    }

    /// Whether removed entries take up so much that [`Store::compact`] is worth it.
    pub fn is_sparse(&self) -> bool {
        self.gone > 10_000 && self.gone * 4 > self.parents.len()
    }

    /// Gives the memory of removed entries back. All entries get new numbers.
    pub fn compact(&mut self) {
        self.settle();
        let mut numbers = vec![];
        let mut names = String::with_capacity(self.names.len());
        let mut to = 0;
        for id in 0..self.parents.len() {
            if self.is_gone(id as Id) {
                numbers.push(NONE);
                continue;
            }
            numbers.push(to as Id);
            let start = names.len() as u32;
            names.push_str(self.name(id as Id));
            self.starts[to] = start;
            self.parents[to] = self.parents[id];
            self.fingerprints[to] = self.fingerprints[id];
            self.facts[to] = self.facts[id];
            self.modified[to] = self.modified[id];
            to += 1;
        }
        self.names = names;
        self.starts.truncate(to);
        self.parents.truncate(to);
        self.fingerprints.truncate(to);
        self.facts.truncate(to);
        self.modified.truncate(to);
        for parent in &mut self.parents {
            *parent = numbers[*parent as usize];
        }
        self.gone = 0;
        self.enter_all(to);
        self.shrink();
    }

    /// Gives back the memory that was kept for more entries.
    pub fn shrink(&mut self) {
        self.names.shrink_to_fit();
        self.starts.shrink_to_fit();
        self.parents.shrink_to_fit();
        self.fingerprints.shrink_to_fit();
        self.facts.shrink_to_fit();
        self.modified.shrink_to_fit();
    }

    /// Memory in use.
    pub fn bytes(&self) -> usize {
        self.names.capacity()
            + 4 * self.starts.capacity()
            + 4 * self.parents.capacity()
            + 8 * self.fingerprints.capacity()
            + 8 * self.facts.capacity()
            + 4 * self.modified.capacity()
            + 4 * self.children.0.capacity()
    }

    /// Fingerprints and the table are left out: computing them takes less time than reading.
    pub fn write(&self, to: &mut impl Write) -> Result<()> {
        let mut file = Checked {
            file: to,
            sum: FORMAT,
        };
        let left_out = self.left_out.join("\0");
        let chosen = self.chosen.as_ref();
        let chosen = chosen.map_or(String::new(), |chosen| {
            CHOSEN.to_owned() + &chosen.join("\0")
        });
        let numbers = [
            FORMAT,
            self.root.len() as u64,
            self.names.len() as u64,
            self.parents.len() as u64,
            left_out.len() as u64,
            chosen.len() as u64,
        ];
        file.write(&numbers, |number| number.to_le_bytes())?;
        file.write_bytes(self.root.as_bytes())?;
        file.write_bytes(self.names.as_bytes())?;
        file.write_bytes(left_out.as_bytes())?;
        file.write_bytes(chosen.as_bytes())?;
        file.write(&self.starts, |start| start.to_le_bytes())?;
        file.write(&self.parents, |parent| parent.to_le_bytes())?;
        file.write(&self.facts, |facts| facts.0.to_le_bytes())?;
        file.write(&self.modified, |modified| modified.to_le_bytes())?;
        let sum = file.sum;
        file.write(&[sum], |sum| sum.to_le_bytes())
    }

    /// Fails when the file is damaged, or was written by a version with another format.
    /// `length` is that of the file: a damaged number must not ask for more memory than that.
    pub fn read(from: &mut impl Read, length: u64) -> Result<Self> {
        let mut file = Checked {
            file: from,
            sum: FORMAT,
        };
        let numbers = file.read(6, u64::from_le_bytes)?;
        let damaged = || Error::from(ErrorKind::InvalidData);
        let count = |at: usize| usize::try_from(numbers[at]).map_err(|_| damaged());
        let (root, names, entries) = (count(1)?, count(2)?, count(3)?);
        let (left_out, chosen) = (count(4)?, count(5)?);
        // Four columns of 20 bytes for each entry, and the numbers around everything.
        let expected = [root, names, left_out, chosen, 56]
            .into_iter()
            .fold(entries.saturating_mul(20), usize::saturating_add);
        if numbers[0] != FORMAT || entries == 0 || expected as u64 != length {
            return Err(damaged());
        }
        let text = |bytes| String::from_utf8(bytes).map_err(|_| damaged());
        let root = text(file.read(root, u8::from_le_bytes)?)?;
        let names = text(file.read(names, u8::from_le_bytes)?)?;
        let left_out = text(file.read(left_out, u8::from_le_bytes)?)?;
        let chosen = text(file.read(chosen, u8::from_le_bytes)?)?;
        let list = |text: String| text.split_terminator('\0').map(str::to_owned).collect();
        let starts = file.read(entries, u32::from_le_bytes)?;
        let parents = file.read(entries, u32::from_le_bytes)?;
        let facts = file.read(entries, |bytes| Facts(u64::from_le_bytes(bytes)))?;
        let modified = file.read(entries, u32::from_le_bytes)?;
        let sum = file.sum;
        if file.read(1, u64::from_le_bytes)? != [sum] {
            return Err(damaged());
        }
        let mut store = Self {
            root,
            names,
            starts,
            parents,
            fingerprints: vec![],
            gone: 0,
            facts,
            modified,
            children: Children::default(),
            unsettled: false,
            left_out: list(left_out),
            chosen: chosen.strip_prefix(CHOSEN).map(|text| list(text.into())),
        };
        store.gone = (0..store.slots()).filter(|&id| store.is_gone(id)).count();
        store.fingerprints = (0..store.slots())
            .into_par_iter()
            .with_min_len(4096)
            .map_init(Name::default, |name, id| {
                name.set(store.name(id));
                name.fingerprint()
            })
            .collect();
        store.enter_all(store.parents.len() - store.gone);
        Ok(store)
    }
}

/// Comes before the list, which may be empty.
const CHOSEN: &str = ":";

/// Raise the last digits when the columns change.
const FORMAT: u64 = 0x4746_4E41_4D45_0004;

/// Reads and writes in pieces and sums them up, so that a damaged file is noticed.
struct Checked<'a, F> {
    file: &'a mut F,
    sum: u64,
}

const PIECE: usize = 1 << 16;

impl<F> Checked<'_, F> {
    fn add(&mut self, piece: &[u8]) {
        let (words, rest) = piece.as_chunks();
        let mut last = [0; 8];
        last[..rest.len()].copy_from_slice(rest);
        for word in words.iter().chain([&last]) {
            let mixed = (self.sum ^ u64::from_le_bytes(*word)).wrapping_mul(0x9E37_79B9_7F4A_7C15);
            self.sum = mixed ^ mixed >> 32;
        }
    }
}

impl<F: Write> Checked<'_, F> {
    fn write_bytes(&mut self, bytes: &[u8]) -> Result<()> {
        for piece in bytes.chunks(PIECE) {
            self.add(piece);
            self.file.write_all(piece)?;
        }
        Ok(())
    }

    fn write<T, const N: usize>(&mut self, column: &[T], bytes: fn(&T) -> [u8; N]) -> Result<()> {
        let mut piece = Vec::with_capacity(PIECE);
        for values in column.chunks(PIECE / N) {
            piece.clear();
            piece.extend(values.iter().flat_map(bytes));
            self.write_bytes(&piece)?;
        }
        Ok(())
    }
}

impl<F: Read> Checked<'_, F> {
    fn read<T, const N: usize>(&mut self, count: usize, value: fn([u8; N]) -> T) -> Result<Vec<T>> {
        let mut column = Vec::with_capacity(count);
        let mut piece = vec![0; PIECE];
        while column.len() < count {
            let values = (count - column.len()).min(PIECE / N);
            let piece = &mut piece[..values * N];
            self.file.read_exact(piece)?;
            self.add(piece);
            column.extend(piece.as_chunks().0.iter().map(|&bytes| value(bytes)));
        }
        Ok(column)
    }
}
