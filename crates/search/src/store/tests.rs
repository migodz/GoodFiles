use super::*;
use std::fs::File;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};

/// A file that is removed at the end. On Windows only after the store that uses it.
struct Temporary(PathBuf);

impl Temporary {
    fn new() -> Self {
        static LAST: AtomicU32 = AtomicU32::new(0);
        let number = LAST.fetch_add(1, Ordering::Relaxed);
        let name = format!("gf-store-{}-{number}", std::process::id());
        Self(std::env::temp_dir().join(name))
    }

    fn save(&self, store: &Store, compact: bool) -> Store {
        store
            .write(&mut File::create(&self.0).unwrap(), compact)
            .unwrap();
        Store::open(&self.0, true).unwrap()
    }
}

impl Drop for Temporary {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

fn found(name: &str, folder: bool, size: u64) -> Found {
    Found {
        name: name.to_owned(),
        fingerprint: Name::new(name).fingerprint(),
        folder,
        flags: 0,
        size,
        modified_ms: Some(size as i64 * 1000),
    }
}

/// Everything that can be asked, sorted by path.
fn contents(store: &Store) -> Vec<String> {
    let ids = (1..store.slots()).filter(|&id| !store.is_gone(id));
    let mut all: Vec<String> = ids
        .map(|id| {
            let path = store.path(id);
            assert_eq!(store.find(&path), Some(id), "{path}");
            assert_eq!(
                store.fingerprint(id),
                Name::new(store.name(id)).fingerprint()
            );
            let (kind, flags) = (store.kind(id), store.flags(id));
            let (size, modified) = (store.size(id), store.modified_seconds(id));
            format!("{path} {kind:?} {flags} {size:?} {modified:?}")
        })
        .collect();
    all.sort();
    assert_eq!(all.len(), store.len());
    all
}

struct Random(u64);

impl Random {
    fn below(&mut self, end: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 20) as usize % end
    }
}

/// One of the entries that are there.
fn some(store: &Store, random: &mut Random) -> Id {
    let id = random.below(store.slots() as usize) as Id;
    if store.is_gone(id) { ROOT } else { id }
}

#[test]
fn a_store_in_a_file_is_the_same_as_one_in_memory() {
    const NAMES: [&str; 8] = [
        "a.txt",
        "A.txt",
        "报告.docx",
        "node_modules",
        ".git",
        "图片",
        "x",
        "é",
    ];
    for seed in 1..=20 {
        let mut random = Random(seed * 0x9E37_79B9);
        let mut plain = Store::new("root");
        let mut file = Temporary::new();
        let mut mapped = file.save(&plain, false);
        for step in 0..1500 {
            let name = NAMES[random.below(NAMES.len())];
            // Different numbers after removed entries were left out, so paths are used.
            let id = some(&plain, &mut random);
            let there = mapped.find(&plain.path(id)).unwrap();
            match random.below(20) {
                0..10 => {
                    let parent = if plain.is_folder(id) { id } else { ROOT };
                    let other = mapped.find(&plain.path(parent)).unwrap();
                    let item = found(name, !name.contains('.'), random.below(3) as u64);
                    let new = plain.put(parent, &item).new;
                    assert_eq!(mapped.put(other, &item).new, new, "{seed} {step}");
                }
                10..12 => {
                    plain.remove(id);
                    mapped.remove(there);
                }
                12..18 => {
                    let parent = some(&plain, &mut random);
                    if plain.is_folder(parent) && plain.child(parent, name).is_none() {
                        let other = mapped.find(&plain.path(parent)).unwrap();
                        plain.rename(id, parent, name);
                        mapped.rename(there, other, name);
                    }
                }
                _ => {
                    plain.settle();
                    mapped.settle();
                    assert_eq!(contents(&plain), contents(&mapped), "{seed} {step}");
                    let next = Temporary::new();
                    let saved = next.save(&mapped, random.below(2) == 0);
                    drop(mapped.replace(saved));
                    file = next;
                    assert_eq!(mapped.bytes(), 0);
                    assert_eq!(contents(&plain), contents(&mapped), "{seed} {step}");
                }
            }
            plain.settle();
            mapped.settle();
        }
        drop(mapped);
        drop(file);
    }
}

#[test]
fn only_what_changes_takes_memory() {
    let mut store = Store::new("root");
    for number in 0..20_000 {
        store.put(ROOT, &found(&format!("{number}.txt"), false, number));
    }
    let file = Temporary::new();
    let mut store = file.save(&store, false);
    let again = |store: &mut Store| {
        for number in 0..20_000 {
            assert!(
                !store
                    .put(ROOT, &found(&format!("{number}.txt"), false, number))
                    .new
            );
        }
        store.settle();
    };
    again(&mut store);
    assert_eq!(store.bytes(), 0);
    store.put(ROOT, &found("7.txt", false, 1));
    store.put(ROOT, &found("new.txt", false, 1));
    assert!((1..40_000).contains(&store.bytes()), "{}", store.bytes());
}

/// For drives that may be gone at any time.
#[test]
fn a_file_can_be_copied_instead() {
    let mut store = Store::new("root");
    for number in 0..2000 {
        store.put(ROOT, &found(&format!("{number}.txt"), false, number));
    }
    let file = Temporary::new();
    let mapped = file.save(&store, false);
    let mut copy = Store::open(&file.0, false).unwrap();
    assert_eq!((copy.mapped(), copy.changed()), (0, 0));
    assert_eq!(copy.bytes(), mapped.mapped());
    drop(mapped);
    // Nothing is needed from the file any more.
    std::fs::remove_file(&file.0).unwrap();
    assert_eq!(contents(&copy), contents(&store));
    copy.put(ROOT, &found("new.txt", false, 1));
    assert!(copy.changed() > 0);
}

#[test]
fn a_damaged_file_is_not_opened() {
    let mut store = Store::new("root");
    for number in 0..40 {
        store.put(ROOT, &found(&format!("{number}.txt"), false, number));
    }
    let file = Temporary::new();
    let mut good = vec![];
    store.write(&mut good, false).unwrap();
    let open = |bytes: &[u8]| {
        std::fs::write(&file.0, bytes).unwrap();
        Store::open(&file.0, true)
    };
    assert!(open(&good).is_ok());
    for at in 0..good.len() {
        let mut bytes = good.clone();
        bytes[at] ^= 0x80;
        assert!(open(&bytes).is_err(), "{at}");
        assert!(open(&good[..at]).is_err(), "{at}");
    }
    assert!(open(&[&good[..], &[0; 8]].concat()).is_err());
}
