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

/// In a very large index, one change must not be a reason to write all of it again.
#[test]
fn a_change_of_each_kind_takes_little_in_proportion_to_the_file() {
    let mut store = Store::new("root");
    for number in 0..100_000 {
        store.put(ROOT, &found(&format!("{number}.txt"), false, number));
    }
    let file = Temporary::new();
    let mut store = file.save(&store, false);
    let id = store.find(&format!("root{MAIN_SEPARATOR}7.txt")).unwrap();
    store.rename(id, ROOT, "x.txt");
    store.put(ROOT, &found("x.txt", false, 1));
    store.put(ROOT, &found("new.txt", false, 1));
    let (changed, saved) = (store.changed(), store.saved());
    assert!(changed * 32 < saved, "{changed} {saved}");
}

#[test]
fn what_is_unsettled_stays_so_in_another_file() {
    let mut store = Store::new("root");
    let folder = store.put(ROOT, &found("a", true, 0)).id;
    store.put(folder, &found("b.txt", false, 1));
    store.remove(folder);
    let file = Temporary::new();
    let saved = file.save(&store, false);
    drop(store.replace(saved));
    store.settle();
    assert_eq!(store.len(), 0);
}

/// Saved files have the results. When this fails because they are other ones now, raise
/// [`FORMAT`] and change the numbers here.
#[test]
fn what_is_saved_was_found_out_in_the_same_way() {
    let mut sum = Sum::new();
    let mut add = |value: u64| sum.add(&value.to_le_bytes());
    for c in (0..=0x3_FFFF).filter_map(char::from_u32) {
        add(lower(c).into());
        add(Name::new(c.encode_utf8(&mut [0; 4])).fingerprint().0);
    }
    for name in ["报告 Final.docx", "IMG_0001.JPG", "É", "重庆 长安"] {
        add(hash(7, name).into());
        add(Name::new(name).fingerprint().0);
    }
    assert_eq!(
        (FORMAT, sum.end()),
        (0x4746_4E41_4D45_0005, 0xAC14_51EC_FFEB_5659)
    );
}

#[test]
fn reading_again_corrects_what_another_version_found_out() {
    let mut store = Store::new("root");
    let item = found("报告.txt", false, 1);
    let id = store.put(ROOT, &item).id;
    store.fingerprints.set(id as usize, 0);
    store.set_facts(id, Facts::new(1, item.name.len(), FileKind::Other, 0));
    store.put(ROOT, &item);
    assert_eq!(store.fingerprint(id), item.fingerprint);
    assert_eq!(store.kind(id), FileKind::Text);
}

/// Everything else relies on this being found out when the file is opened.
#[test]
fn names_that_are_no_text_are_not_opened() {
    let mut store = Store::new("root");
    store.put(ROOT, &found("报告.txt", false, 1));
    let mut good = vec![];
    store.write(&mut good, false).unwrap();
    let at = good.windows(3).position(|part| part == "报".as_bytes());
    let end = good.len() - 8;
    // The sum is right each time.
    let open = |change: u8| {
        let mut bytes = good.clone();
        bytes[at.unwrap()] ^= change;
        let mut sum = Sum::new();
        bytes[..end].chunks(PIECE).for_each(|piece| sum.add(piece));
        bytes[end..].copy_from_slice(&sum.end().to_ne_bytes());
        Store::read(&mut &*bytes, bytes.len() as u64)
    };
    assert!(open(0).is_ok());
    assert!(open(0x80).is_err());
}

#[test]
fn a_folder_with_another_name_can_become_quiet() {
    let mut store = Store::new("root");
    let folder = store.put(ROOT, &found("code", true, 0)).id;
    let file = store.put(folder, &found("a.txt", false, 1)).id;
    for (name, quiet) in [("node_modules", true), ("code", false)] {
        store.rename(folder, ROOT, name);
        store.settle();
        for id in [folder, file] {
            assert_eq!(store.flags(id) & flags::QUIET != 0, quiet, "{name}");
        }
    }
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
