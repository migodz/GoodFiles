//! Tags of the items in a folder, as the library knows them.

use crate::folder::Folder;
use crate::sort::{PARALLEL, lower_case};
use rayon::prelude::*;
use std::collections::{HashMap, HashSet};

#[derive(Default)]
pub struct Tags {
    /// Tag identifiers in the order of the tag list.
    pub list: Vec<String>,
    /// The tags that items have together: their positions in the list, the first one first. Few
    /// differ, so every item only has the place of its own here.
    sets: Vec<Vec<u32>>,
    /// By name in lower case, because Windows does not tell letter cases apart.
    names: HashMap<Vec<u16>, u32>,
    /// Of the names, so that most items are passed over without looking up theirs.
    lengths: HashSet<usize>,
    /// The same for the entries of the folder, once they were looked up.
    entries: Option<Vec<u32>>,
}

/// Stands for an item without tags.
const NONE: u32 = u32::MAX;

impl Tags {
    /// `items` are names with the identifiers of their tags.
    pub fn new(list: Vec<String>, items: impl Iterator<Item = (Vec<u16>, Vec<String>)>) -> Self {
        let positions: HashMap<&str, u32> = (0..)
            .zip(&list)
            .map(|(position, tag)| (tag.as_str(), position))
            .collect();
        let mut sets: HashMap<Vec<u32>, u32> = HashMap::new();
        let names: HashMap<Vec<u16>, u32> = items
            .filter_map(|(mut name, tags)| {
                let known = |tag: &String| positions.get(tag.as_str()).copied();
                let mut tags: Vec<u32> = tags.iter().filter_map(known).collect();
                tags.sort_unstable();
                name.iter_mut().for_each(|unit| *unit = lower_case(*unit));
                let next = sets.len() as u32;
                (!tags.is_empty()).then(|| (name, *sets.entry(tags).or_insert(next)))
            })
            .collect();
        let mut sets: Vec<(Vec<u32>, u32)> = sets.into_iter().collect();
        sets.sort_unstable_by_key(|(_, place)| *place);
        Self {
            lengths: names.keys().map(Vec::len).collect(),
            names,
            sets: sets.into_iter().map(|(tags, _)| tags).collect(),
            entries: None,
            list,
        }
    }

    /// Finds the tags of all entries, unless they are known.
    pub fn look_up(&mut self, folder: &Folder) {
        if self.entries.is_none() {
            let entries = folder.entries().into_par_iter().with_min_len(PARALLEL);
            let find = |lower: &mut Vec<u16>, entry| self.find(folder.units(entry), lower);
            self.entries = Some(entries.map_init(Vec::new, find).collect());
        }
    }

    /// These entries are new, or have other names than before.
    pub fn look_up_again(&mut self, folder: &Folder, changed: &[u32]) {
        if let Some(mut entries) = self.entries.take() {
            entries.resize(folder.entries().end, NONE);
            let mut lower = vec![];
            for &entry in changed {
                entries[entry as usize] = self.find(folder.units(entry as usize), &mut lower);
            }
            self.entries = Some(entries);
        }
    }

    /// `lower` is only memory to work with.
    fn find(&self, name: &[u16], lower: &mut Vec<u16>) -> u32 {
        if !self.lengths.contains(&name.len()) {
            return NONE;
        }
        lower.clear();
        lower.extend(name.iter().map(|&unit| lower_case(unit)));
        self.names.get(&lower[..]).copied().unwrap_or(NONE)
    }

    /// The entries are other items than before.
    pub fn forget_entries(&mut self) {
        self.entries = None;
    }

    /// Positions in the list of the tags that an entry has, the first one first.
    pub fn of(&self, entry: u32) -> &[u32] {
        let set = self.entries.as_ref().and_then(|e| e.get(entry as usize));
        let tags = set.and_then(|&set| self.sets.get(set as usize));
        tags.map_or(&[], |tags| tags)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::folder::NO_FILE;
    use crate::read::row;

    fn units(text: &str) -> Vec<u16> {
        text.encode_utf16().collect()
    }

    #[test]
    fn names_are_the_same_in_any_letter_case() {
        let list = vec!["later".to_owned(), "todo".to_owned()];
        // The first letter has two characters in lower case; the last name is not text.
        let names = ["İstanbul.TXT", "ΑΣ", "ÉTÉ", "a"].map(units);
        let odd = vec![0x61, 0xD83D];
        let todo = || vec!["todo".to_owned(), "gone".to_owned()];
        let items = names.iter().cloned().chain([odd.clone()]);
        let mut tags = Tags::new(list, items.map(|name| (name, todo())));
        let mut folder = Folder::default();
        for name in ["İstanbul.txt", "ασ", "été", "b", "A"].map(units) {
            folder.push(&row(&name, false), NO_FILE);
        }
        folder.push(&row(&odd, false), NO_FILE);
        tags.look_up(&folder);
        let found = [0, 1, 2, 3, 4, 5].map(|entry| tags.of(entry).to_vec());
        let one = || vec![1];
        assert_eq!(found, [one(), one(), one(), vec![], one(), one()]);
    }
}
