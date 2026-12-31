//! Results that are kept in memory, because a gallery asks for them again and again.

use crate::pictures::Version;
use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};

/// By file, as long as its contents stay the same. The oldest are forgotten first.
pub struct Kept<T> {
    table: Mutex<Table<T>>,
    most: usize,
}

struct Table<T> {
    all: HashMap<PathBuf, (Version, T)>,
    order: VecDeque<PathBuf>,
}

impl<T: Clone> Kept<T> {
    pub fn with_room(most: usize) -> Self {
        let table = Table {
            all: HashMap::new(),
            order: VecDeque::new(),
        };
        Self {
            table: Mutex::new(table),
            most,
        }
    }

    fn lock(&self) -> MutexGuard<'_, Table<T>> {
        self.table.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn get(&self, path: &Path, version: Version) -> Option<T> {
        let table = self.lock();
        let (known, value) = table.all.get(path)?;
        (*known == version).then(|| value.clone())
    }

    pub fn keep(&self, path: &Path, version: Version, value: T) {
        let mut table = self.lock();
        if table.all.insert(path.into(), (version, value)).is_some() {
            return;
        }
        table.order.push_back(path.into());
        if table.order.len() > self.most
            && let Some(oldest) = table.order.pop_front()
        {
            table.all.remove(&oldest);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_same_version_of_a_file_is_known() {
        let kept = Kept::with_room(2);
        let version = |size| Version { size, modified: 0 };
        let path = |name: &str| PathBuf::from(name);
        kept.keep(&path("a"), version(1), 'a');
        assert_eq!(kept.get(&path("a"), version(1)), Some('a'));
        assert_eq!(kept.get(&path("a"), version(2)), None);
        kept.keep(&path("a"), version(2), 'b');
        assert_eq!(kept.get(&path("a"), version(2)), Some('b'));
        kept.keep(&path("b"), version(1), 'c');
        kept.keep(&path("c"), version(1), 'd');
        assert_eq!(kept.get(&path("a"), version(2)), None);
        assert_eq!(kept.lock().all.len(), 2);
    }
}
