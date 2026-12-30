//! What happened in a folder since it was last looked at.

use std::collections::HashSet;
use std::time::Instant;

/// Reports from Windows, merged until there is time for them. Only names are kept: what has
/// become of the items is read from the disk later, so any number of reports about one file
/// costs one look, and nothing that was missed or came in a strange order stays wrong.
#[derive(Default)]
pub struct Changes {
    /// Names to look at. Never more than [`NAMES`].
    pub names: HashSet<Vec<u16>>,
    pub renames: Renames,
    /// The whole folder has to be read.
    pub all: bool,
    /// Reports have ended, because the folder is gone or its drive is.
    pub lost: bool,
    /// The drive is about to be ejected: the folder is not touched until then.
    pub not_before: Option<Instant>,
}

/// With more names than this, reading the whole folder is faster than looking at each.
pub const NAMES: usize = 256;
/// Units of text in [`Renames`]; 8 MB, enough for 50,000 long names.
const RENAMES: usize = 4 << 20;

impl Changes {
    /// Something happened to the item with this name.
    pub fn touch(&mut self, name: &[u16]) {
        if self.all || self.names.contains(name) {
            return;
        }
        if self.names.len() == NAMES {
            self.read_all();
        } else {
            self.names.insert(name.to_vec());
        }
    }

    pub fn rename(&mut self, from: &[u16], to: &[u16]) {
        self.renames.push(from, to);
        self.touch(from);
        self.touch(to);
    }

    /// All at the same moment, so that a new name can be one that another item had until then.
    pub fn rename_at_once(&mut self, renames: &[(Vec<u16>, Vec<u16>)]) {
        if let [(from, to)] = renames {
            return self.rename(from, to);
        }
        // Meanwhile they have names that no item can have.
        let between = |i: usize| [0, (i >> 16) as u16, i as u16];
        for (i, (from, to)) in renames.iter().enumerate() {
            self.renames.push(from, &between(i));
            self.touch(from);
            self.touch(to);
        }
        for (i, (_, to)) in renames.iter().enumerate() {
            self.renames.push(&between(i), to);
        }
    }

    pub fn read_all(&mut self) {
        self.all = true;
        self.names = HashSet::new();
    }
}

/// In the order in which they happened, in one buffer.
#[derive(Default)]
pub struct Renames {
    text: Vec<u16>,
    lengths: Vec<(u16, u16)>,
    /// There were too many. Without the first ones the others mean nothing.
    dropped: bool,
}

impl Renames {
    fn push(&mut self, from: &[u16], to: &[u16]) {
        if self.dropped {
            return;
        }
        if self.text.len() + from.len() + to.len() > RENAMES {
            *self = Self {
                dropped: true,
                ..Self::default()
            };
            return;
        }
        self.text.extend_from_slice(from);
        self.text.extend_from_slice(to);
        self.lengths.push((from.len() as u16, to.len() as u16));
    }

    pub fn is_empty(&self) -> bool {
        self.lengths.is_empty()
    }

    /// Old and new names.
    pub fn iter(&self) -> impl Iterator<Item = (&[u16], &[u16])> {
        let mut rest = &self.text[..];
        self.lengths.iter().map(move |&(from, to)| {
            let (old, more) = rest.split_at(from.into());
            let (new, more) = more.split_at(to.into());
            rest = more;
            (old, new)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn units(text: &str) -> Vec<u16> {
        text.encode_utf16().collect()
    }

    #[test]
    fn any_number_of_reports_takes_a_limited_amount_of_memory() {
        let mut changes = Changes::default();
        for i in 0..200_000 {
            changes.rename(&units(&format!("a rather long name {i}")), &units("b"));
        }
        assert!(changes.all && changes.names.capacity() == 0);
        assert!(changes.renames.text.capacity() * 2 <= 16 << 20);
        for i in 0..200_000 {
            changes.rename(&units(&format!("a rather long name {i}")), &units("b"));
        }
        assert!(changes.renames.is_empty() && changes.renames.text.capacity() == 0);
    }
}
