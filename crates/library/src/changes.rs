use gf_contracts::library::LibraryChanged;
use gf_runtime::Context;

/// More paths are not sent one by one.
const LIMIT: usize = 200;

/// What a request has changed, sent as one event when it is stored.
#[derive(Default)]
pub struct Changes {
    pub tags: bool,
    pub favorites: bool,
    pub recent: bool,
    pub searches: bool,
    paths: Vec<String>,
    more: bool,
}

impl Changes {
    pub fn all() -> Self {
        Self {
            tags: true,
            favorites: true,
            recent: true,
            searches: true,
            paths: vec![],
            more: true,
        }
    }

    /// The recent items and the searches, in the way in which they are shown.
    pub fn lists() -> Self {
        Self {
            recent: true,
            searches: true,
            ..Self::default()
        }
    }

    /// Takes over what a part of the request has changed.
    pub fn add(&mut self, other: Self) {
        self.tags |= other.tags;
        self.favorites |= other.favorites;
        self.recent |= other.recent;
        self.searches |= other.searches;
        self.more |= other.more;
        other.paths.into_iter().for_each(|path| self.path(path));
    }

    /// The record of this item has changed.
    pub fn path(&mut self, path: String) {
        // Called for every file of a large operation.
        let is_full = self.paths.len() >= LIMIT;
        if (is_full && self.more) || self.paths.contains(&path) {
            return;
        }
        if !is_full {
            self.paths.push(path);
        } else {
            self.more = true;
        }
    }

    /// A row of `table` has moved, disappeared or come back.
    pub fn follow(&mut self, table: &str, from: String, to: Option<String>) {
        if table == "items" {
            self.path(from);
            to.into_iter().for_each(|to| self.path(to));
        } else {
            self.list(table);
        }
    }

    /// A list that is kept in `table` has changed.
    pub fn list(&mut self, table: &str) {
        match table {
            "favorites" => self.favorites = true,
            _ => self.recent = true,
        }
    }

    /// Never called while the database is held: whoever listens may ask for what changed.
    pub fn send(self, context: &Context) {
        let any = self.tags || self.favorites || self.recent || self.searches || self.more;
        if any || !self.paths.is_empty() {
            context.emit(LibraryChanged {
                tags: self.tags,
                favorites: self.favorites,
                recent: self.recent,
                searches: self.searches,
                paths: self.paths,
                more: self.more,
            });
        }
    }
}
