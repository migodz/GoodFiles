//! Damages a database in many places, and checks what a repair makes of it.

use super::*;
use crate::store::Failure;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use std::sync::mpsc;

/// What is stored for a path: a note, a view and tags, and whether it is known to be a folder or
/// a file.
type Record = (Option<String>, Option<String>, BTreeSet<String>, bool);

#[derive(Clone, Debug, PartialEq)]
struct Content {
    records: BTreeMap<String, Record>,
    /// Favorites and hidden folders.
    places: BTreeSet<String>,
    lists: BTreeSet<(String, String)>,
}

fn content(file: &Path) -> std::result::Result<Content, Failure> {
    let data = Connection::open(file)?;
    let mut records = data.prepare(
        "SELECT key, note, view,
             (SELECT json_group_array(tag) FROM item_tags WHERE item = items.id), folder NOTNULL
         FROM items WHERE removed_ms IS NULL",
    )?;
    let records = records.query_map([], |row| {
        let tags: String = row.get(3)?;
        let tags = serde_json::from_str(&tags).unwrap();
        Ok((row.get(0)?, (row.get(1)?, row.get(2)?, tags, row.get(4)?)))
    })?;
    let mut places = data.prepare(
        "SELECT key FROM favorites WHERE removed_ms IS NULL
         UNION ALL SELECT 'hidden ' || key FROM hidden WHERE removed_ms IS NULL",
    )?;
    let places = places.query_map([], |row| row.get(0))?;
    let mut lists = data.prepare(
        "SELECT id, name || color FROM tags UNION ALL SELECT id, name || query FROM saved_searches
         UNION ALL SELECT 'view of ' || id, view FROM tags WHERE view NOTNULL
         UNION ALL SELECT id, 'deleted' FROM deleted_tags",
    )?;
    let lists = lists.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?;
    Ok(Content {
        records: records.collect::<rusqlite::Result<_>>()?,
        places: places.collect::<rusqlite::Result<_>>()?,
        lists: lists.collect::<rusqlite::Result<_>>()?,
    })
}

/// The same numbers for the same seed.
struct Random(u64);

impl Random {
    fn below(&mut self, end: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        ((self.0 >> 16) % end.max(1) as u64) as usize
    }

    fn one<T: Copy>(&mut self, of: &[T]) -> T {
        of[self.below(of.len())]
    }
}

/// A library that was changed in every way since its backup.
struct World {
    /// With everything in the database, and with what is new only in its log.
    stored: Vec<u8>,
    before: Vec<u8>,
    log: Vec<u8>,
    backup: Vec<u8>,
    old: Content,
    new: Content,
}

const SQL_ITEM: &str =
    "INSERT INTO items (path, key, parent, note, view, volume, file, created_ns, folder)
    VALUES ('D:\\work\\' || ?1, 'D:\\WORK\\' || ?1, 'D:\\WORK', ?2, ?3, ?4, ?5, ?4, ?4 % 2)";

impl World {
    fn new(folder: &Path, count: usize) -> Self {
        let file = folder.join("library.db");
        let data = open(&file).ok().unwrap();
        data.execute_batch("PRAGMA wal_autocheckpoint = 0; BEGIN")
            .unwrap();
        for i in 0..6 {
            let id = format!("tag-{i}-{}", "f3a9".repeat(4));
            let add = "INSERT INTO tags VALUES (?1, ?2, 'rose', ?3, 1, '{\"sort\":1}')";
            data.execute(add, params![id, format!("name {i}"), i])
                .unwrap();
            let add = "INSERT INTO saved_searches VALUES (?1, ?2, ?3, ?4)";
            let query = json!({ "text": format!("wanted {i}") }).to_string();
            data.execute(
                add,
                params![format!("s{i}"), format!("search {i}"), query, i],
            )
            .unwrap();
            let add = "INSERT INTO tag_changes (at_ms, content) VALUES (?1, '{}')";
            data.execute(add, [now_ms()]).unwrap();
            let add = "INSERT INTO deleted_tags VALUES (?1, ?2)";
            data.execute(add, params![format!("deleted {i}"), now_ms()])
                .unwrap();
        }
        let item = |i: usize| {
            let view = i
                .is_multiple_of(7)
                .then(|| json!({ "sort": i }).to_string());
            // Not every place has numbers of files.
            let known = (!i.is_multiple_of(3)).then_some(i as i64 + 1);
            let number = known.map(|known| known.to_be_bytes().to_vec());
            data.execute(SQL_ITEM, params![i as i64, note(i), view, known, number])
                .unwrap();
            let id = data.last_insert_rowid();
            for tag in (0..6_i64).filter(|tag| i as i64 % (tag + 2) == 0) {
                let add = "INSERT INTO item_tags SELECT id, ?1 FROM tags WHERE position = ?2";
                data.execute(add, [id, tag]).unwrap();
            }
        };
        (0..count).for_each(item);
        for table in ["favorites", "hidden"] {
            for i in 0..20 {
                let add = format!("INSERT INTO {table} (path, key, position) VALUES (?1, ?1, ?2)");
                data.execute(&add, params![format!("D:\\PLACE {i}"), i])
                    .unwrap();
            }
        }
        for i in 0..40 {
            let add = "INSERT INTO recent (path, key, folder, opened_ms, score)
                VALUES (?1, ?1, 0, ?2, 1)";
            let path = format!("D:\\OPENED\\{i}");
            data.execute(add, params![path, now_ms()]).unwrap();
        }
        data.execute_batch("COMMIT").unwrap();
        back_up(&file);
        let backup = file.with_extension("backup.db");
        let (old, before) = (content(&backup).ok().unwrap(), fs::read(&file).unwrap());

        data.execute_batch("BEGIN").unwrap();
        (count..count + count / 5).for_each(item);
        // Changed, removed, moved, and removed with another one in the same place.
        data.execute_batch(
            "UPDATE items SET note = 'changed ' || note WHERE id % 11 = 0;
             DELETE FROM items WHERE id % 11 = 1;
             UPDATE items SET path = path || ' moved', key = key || ' MOVED' WHERE id % 11 = 2;
             CREATE TEMP TABLE gone AS SELECT path, key, parent FROM items WHERE id % 11 = 3;
             DELETE FROM items WHERE id % 11 = 3;
             INSERT INTO items (path, key, parent, note)
                 SELECT path, key, parent, 'another ' || key FROM temp.gone;
             DELETE FROM item_tags WHERE item % 11 = 4;
             DROP TABLE temp.gone;
             DELETE FROM favorites WHERE id = 3;
             DELETE FROM hidden WHERE id = 4;
             COMMIT",
        )
        .unwrap();
        let log = fs::read(file.with_extension("db-wal")).unwrap();
        let new = content(&file).ok().unwrap();
        data.execute_batch("PRAGMA wal_checkpoint(TRUNCATE)")
            .unwrap();
        Self {
            stored: fs::read(&file).unwrap(),
            before,
            log,
            backup: fs::read(backup).unwrap(),
            old,
            new,
        }
    }

    /// Repairs a database that was damaged in one place, and says what is wrong then. `kept`
    /// counts what is newer than the backup and still there, and all of it.
    fn try_one(
        &self,
        folder: &Path,
        seed: u64,
        kept: &(AtomicUsize, AtomicUsize),
    ) -> std::result::Result<(), String> {
        let mut random = Random(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
        random.below(1);
        let kind = random.below(4);
        let (mut main, mut log) = match kind {
            0 | 1 => (self.stored.clone(), vec![]),
            _ => (self.before.clone(), self.log.clone()),
        };
        let done = damage(if kind == 3 { &mut log } else { &mut main }, &mut random);
        let _ = fs::remove_dir_all(folder);
        fs::create_dir_all(folder).unwrap();
        let file = folder.join("library.db");
        fs::write(&file, &main).unwrap();
        fs::write(file.with_extension("db-wal"), &log).unwrap();
        fs::write(file.with_extension("backup.db"), &self.backup).unwrap();

        let is_noticed = !is_sound(&file);
        let (send, wait) = mpsc::channel();
        let there = file.clone();
        std::thread::spawn(move || {
            let result = repair(&there).and_then(|()| {
                open(&there)
                    .map_err(|failure| failure.info(&there))
                    .map(drop)
            });
            send.send(result)
        });
        let result = wait.recv_timeout(Duration::from_secs(20));
        let wrong = match result {
            Err(_) => vec!["it does not end".into()],
            // The number of a later version is no damage.
            Ok(Err(error)) if error.code == ErrorCode::Unsupported => vec![],
            Ok(Err(error)) => vec![format!("{:?}", error.code)],
            Ok(Ok(())) => {
                let mut wrong = vec![];
                if !is_sound(&file) {
                    wrong.push("it is still damaged".into());
                }
                match content(&file) {
                    Ok(content) => {
                        let new = self.new.records.iter();
                        let new = new.filter(|(key, _)| !self.old.records.contains_key(*key));
                        let is_there = |(key, record): &(&String, &Record)| {
                            content.records.get(*key) == Some(*record)
                        };
                        // What follows damage in the log is lost.
                        if kind != 3 {
                            kept.0
                                .fetch_add(new.clone().filter(is_there).count(), Relaxed);
                            kept.1.fetch_add(new.count(), Relaxed);
                        }
                        // Some values can become others without a sign of it.
                        if is_noticed {
                            wrong.extend(self.compare(&content));
                        }
                    }
                    Err(failure) => wrong.push(format!("{:?}", failure.info(&file).code)),
                }
                wrong
            }
        };
        if wrong.is_empty() {
            return Ok(());
        }
        Err(format!("seed {seed}, kind {kind}, {done}: {wrong:#?}"))
    }

    fn compare(&self, found: &Content) -> Vec<String> {
        let mut wrong = vec![];
        let (old, new) = (&self.old, &self.new);
        for (key, record) in &old.records {
            if new.records.get(key) == Some(record) {
                match found.records.get(key) {
                    None => wrong.push(format!("lost {key}")),
                    Some((note, view, tags, folder)) => {
                        if !is_like(note, &record.0) || !is_like(view, &record.1) {
                            wrong.push(format!("{key} has {note:?}, {view:?}"));
                        }
                        if !tags.is_superset(&record.2) {
                            wrong.push(format!("{key} lost tags, has {tags:?}"));
                        }
                        if record.3 && !folder {
                            wrong.push(format!("{key} is a file or a folder"));
                        }
                    }
                }
            }
        }
        let empty = Record::default();
        for (key, (note, _, tags, _)) in &found.records {
            let known = [&old.records, &new.records].map(|all| all.get(key).unwrap_or(&empty));
            if known.iter().all(|known| *known == &empty) {
                // A path that was damaged.
                continue;
            }
            // What is left of a new one.
            let is_part = note.as_ref().is_some_and(|note| note.contains('\u{FFFD}'));
            if note.is_some() && !is_part && !known.iter().any(|known| is_like(note, &known.0)) {
                wrong.push(format!("{key} has the note {note:?}"));
            }
            if !tags
                .iter()
                .all(|tag| known.iter().any(|known| known.2.contains(tag)))
            {
                wrong.push(format!("{key} has the tags {tags:?}"));
            }
        }
        for key in old.places.intersection(&new.places) {
            if !found.places.contains(key) {
                wrong.push(format!("lost the place {key}"));
            }
        }
        for (id, text) in old.lists.intersection(&new.lists) {
            let mut same = found.lists.iter().filter(|(found, _)| found == id);
            if !same.any(|(_, found)| is_like(&Some(found.clone()), &Some(text.clone()))) {
                wrong.push(format!("lost {id}, {text}"));
            }
        }
        wrong
    }
}

/// When bytes of a text become others, or it ends too early, nobody can notice it.
fn is_like(found: &Option<String>, stored: &Option<String>) -> bool {
    let (Some(found), Some(stored)) = (found, stored) else {
        return found == stored;
    };
    let same = found.bytes().zip(stored.bytes()).filter(|(a, b)| a == b);
    !found.contains('\u{FFFD}') && same.count() * 10 >= found.len() * 8
}

fn damage(bytes: &mut Vec<u8>, random: &mut Random) -> String {
    let len = random.one(&[1_usize, 2, 7, 64, 512, 512, 4096, 9000]);
    let at = random.below(bytes.len());
    // Drives lose whole sectors.
    let at = if len.is_multiple_of(512) && random.below(3) > 0 {
        at / len * len
    } else {
        at
    };
    let end = (at + len).min(bytes.len());
    match random.below(5) {
        0 | 1 => {
            bytes[at..end].fill(0);
            format!("{len} zeros at {at}")
        }
        2 | 3 => {
            bytes[at..end].fill_with(|| random.below(256) as u8);
            format!("{len} bytes at {at}")
        }
        _ if random.below(3) > 0 => {
            // A page that was written to the wrong place.
            let pages = bytes.len() / 4096;
            let (from, to) = (random.below(pages), (at / 4096).min(pages - 1));
            let page = bytes[from * 4096..(from + 1) * 4096].to_vec();
            bytes[to * 4096..(to + 1) * 4096].copy_from_slice(&page);
            format!("page {} in place of {}", from + 1, to + 1)
        }
        _ => {
            bytes.truncate(at);
            format!("cut at {at}")
        }
    }
}

/// `GF_DAMAGE=<first>..<end>` tries others.
#[test]
fn a_repair_of_any_damage_ends_and_loses_nothing_that_the_backup_has() {
    let test = Test::new("damage");
    let asked = std::env::var("GF_DAMAGE").ok();
    let range = asked.as_deref().and_then(|asked| asked.split_once(".."));
    let range = range.map(|(first, end)| (first.parse().unwrap(), end.parse().unwrap()));
    // These have shown mistakes that are rare.
    let rare = [104_877, 120_545, 217_880, 238_936];
    let (first, end) = range.unwrap_or((0, 300));
    let folder = test.folder.join("world");
    fs::create_dir_all(&folder).unwrap();
    let world = World::new(&folder, 150);
    let kept = (AtomicUsize::new(0), AtomicUsize::new(0));
    let wrong = Mutex::new(vec![]);
    at_once(&Vec::from_iter((first..end).chain(rare)), |&seed| {
        let folder = test.folder.join(format!("seed-{seed}"));
        let result = world.try_one(&folder, seed, &kept);
        lock(&wrong).extend(result.err());
        // Each has its own, because a repair that does not end would keep the files.
        let _ = fs::remove_dir_all(&folder);
    });
    let wrong = lock(&wrong);
    assert!(wrong.is_empty(), "{}: {}", wrong.len(), wrong.join("\n"));
    // Taking just the backup would lose this.
    let (kept, all) = (kept.0.into_inner(), kept.1.into_inner());
    assert!(kept * 10 > all * 8, "{kept} of {all}");
}

/// Two copies in which the same numbers stand for different files.
#[test]
fn copies_with_other_numbers_do_not_mix_the_tags_of_files() {
    let test = Test::new("numbers");
    at_once(&Vec::from_iter(1..40), |&seed| {
        let mut random = Random(seed);
        let folder = test.folder.join(seed.to_string());
        fs::create_dir_all(&folder).unwrap();
        let file = folder.join("library.db");
        for file in [&file, &file.with_extension("backup.db")] {
            let mut numbers: Vec<i64> = (1..=90).collect();
            for i in 0..90 {
                numbers.swap(i, random.below(90));
            }
            let data = open(file).ok().unwrap();
            data.execute_batch("BEGIN").unwrap();
            // Every file has a tag of its own. Some are only in one of the copies.
            let gone = random.below(60);
            for (i, number) in numbers.iter().enumerate() {
                let tag = format!("tag of {i}");
                let add = "INSERT INTO tags VALUES (?1, ?1, 'rose', 0, 1, '{}')";
                data.execute(add, [&tag]).unwrap();
                if (gone..gone + 20).contains(&i) {
                    continue;
                }
                let add = "INSERT INTO items (id, path, key, parent, note)
                    VALUES (?1, ?2, ?2, 'D:', ?3)";
                data.execute(add, params![number, format!("D:\\{i}"), note(i)])
                    .unwrap();
                let add = "INSERT INTO item_tags (tag, item) VALUES (?1, ?2)";
                data.execute(add, params![tag, number]).unwrap();
            }
            data.execute_batch("COMMIT").unwrap();
        }
        let table = ["items", "item_tags", "items_key", "item_tags_item"][seed as usize % 4];
        spoil(&file, random.one(&pages(&file, table)));
        repair(&file).unwrap();
        let found = content(&file).ok().unwrap();
        for (key, (stored, _, tags, _)) in &found.records {
            let i: usize = key[3..].parse().unwrap();
            assert!(
                stored.is_none() || *stored == Some(note(i)),
                "{seed}: {key}"
            );
            let own = [format!("tag of {i}")].into();
            assert!(tags.is_subset(&own), "{seed}: {key} has {tags:?}");
        }
        let tagged = found.records.values().filter(|record| !record.2.is_empty());
        assert!(tagged.count() >= 70, "{seed}");
    });
}

#[test]
fn a_damaged_header_is_repaired() {
    at_once(&Vec::from_iter(0..8), |&first| {
        let test = Test::filled(&format!("header-{first}"), 20);
        let file = test.database();
        let before = Files::of(&test);
        for at in (first..100).step_by(8) {
            for value in [0, 0xFF] {
                before.put_back(&test);
                let mut damaged = fs::read(&file).unwrap();
                damaged[at] = value;
                fs::write(&file, damaged).unwrap();
                let library = test.again();
                if value == 0xFF && [18, 63].contains(&at) {
                    // The numbers of a later version of SQLite, which only lets it be read, and
                    // of a later one of GoodFiles.
                    let read = library.ask::<GetTags>(Empty {}).map_err(|error| error.code);
                    assert_eq!(read.is_ok(), at == 18);
                    assert_eq!(fs::read(&file).unwrap()[at], value);
                    continue;
                }
                assert_eq!(library.noted(r"D:\19"), Some(note(19)), "{value} at {at}");
                library.note(r"D:\new", "new");
                library.runtime.stop();
                assert_eq!(notes(&file), 21, "{value} at {at}");
            }
        }
    });
}
