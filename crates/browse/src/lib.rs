//! Folder contents. Contract: `gf_contracts::browse`; rows travel as `gf_contracts::listing`
//! frames.
//!
//! `read` takes a folder from the disk, `folder` keeps it, `tags` adds what the library knows
//! about it, and `sort` decides which rows are shown and in what order, with the settings from
//! `matching` for the text typed to filter them. `watch` reports what changes on the disk,
//! `changes` collects that until `schedule` lets `open`, the listing itself, look at it.
//! `cache` stores folders that are not always there. This file connects all this with the
//! windows that show the folder.

mod cache;
mod changes;
mod folder;
mod group;
mod matching;
#[cfg(any(windows, test))]
mod notify;
mod open;
mod place;
mod read;
mod schedule;
mod sort;
mod tags;
mod watch;

use cache::Cache;
use gf_contracts::browse::{
    Breadcrumb, ClearCached, CloseListing, FolderCapabilities, GetLocations, ListingOpened,
    Location, LocationKind, Locations, OpenListing, RefreshListing, SetView, StopListing,
};
use gf_contracts::library::LibraryChanged;
use gf_contracts::ops::ItemsChanged;
use gf_contracts::settings::SettingsChanged;
use gf_contracts::{Empty, ErrorCode, ErrorInfo, ListingId, path_from_text, path_text};
use gf_runtime::{Builder, Listings, Module, Pool, Result, WindowId};
use open::{Open, Services};
use schedule::Schedule;
use std::collections::HashMap;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;
use watch::{Source, System};

pub struct Browse {
    last: AtomicU32,
    /// Never held while the disk is read.
    open: Mutex<HashMap<ListingId, Arc<Open>>>,
    services: Services,
}

/// See [`Services::check`].
const CHECK: Duration = Duration::from_secs(5);

impl Default for Browse {
    fn default() -> Self {
        let cache = gf_runtime::data_folder().join("folders");
        Self::new(Arc::new(System), CHECK, Some(cache))
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

impl Browse {
    /// Stores nothing about any folder. For measuring.
    pub fn without_cache() -> Self {
        Self::new(Arc::new(System), CHECK, None)
    }

    fn new(source: Arc<dyn Source>, check: Duration, cache: Option<PathBuf>) -> Self {
        Self {
            last: AtomicU32::default(),
            open: Mutex::default(),
            services: Services {
                source,
                check,
                schedule: Schedule::default(),
                cache: cache.map(|folder| Arc::new(Cache::new(folder))),
                matching: Arc::default(),
                background: Pool::new(),
            },
        }
    }

    fn get(&self, id: ListingId) -> Result<Arc<Open>> {
        let open = lock(&self.open).get(&id).cloned();
        open.ok_or_else(|| ErrorCode::NotFound.into())
    }

    /// Ends the listings that `ends` selects, and the readings that run for them.
    fn close(&self, ends: impl Fn(ListingId, &Open) -> bool) {
        let mut ended = vec![];
        lock(&self.open).retain(|&id, open| {
            let ends = ends(id, open);
            if ends {
                ended.push(open.clone());
            }
            !ends
        });
        for open in ended {
            open.close();
        }
    }
}

/// Whether the item is directly in the folder. Windows does not tell letter cases apart.
fn is_in(item: &Path, folder: &Path) -> bool {
    // One by one: a share is the same folder with and without a backslash at its end.
    let names = |path: &Path| -> Vec<Vec<u16>> {
        let parts = path.components();
        let parts = parts.filter(|part| !matches!(part, Component::RootDir));
        let lower = |part: Component| folder::units(part.as_os_str()).into_iter();
        parts
            .map(|part| lower(part).map(sort::lower_case).collect())
            .collect()
    };
    item.parent()
        .is_some_and(|parent| names(parent) == names(folder))
}

impl Listings for Browse {
    fn path_of(&self, listing: ListingId, entry: u32) -> Option<PathBuf> {
        self.get(listing).ok()?.path_of(entry)
    }
}

impl Module for Browse {
    fn name(&self) -> &'static str {
        "browse"
    }

    fn register(self: Arc<Self>, builder: &mut Builder) {
        builder.listings(self.clone());

        let this = self.clone();
        builder.command::<OpenListing>(move |context, params| {
            if params.elevated {
                return Err(ErrorCode::Unavailable.into());
            }
            let path = std::path::absolute(&params.path)
                .map_err(|e| ErrorInfo::from_io(&e).at(&params.path))?;
            let id = ListingId(this.last.fetch_add(1, Ordering::Relaxed) + 1);
            let open = Arc::new(Open::new(
                id,
                context.window(),
                path.clone(),
                params.view,
                this.services.clone(),
            ));
            let (weak, later) = (Arc::downgrade(&open), context.downgrade());
            this.services.schedule.add(id, move || {
                let (open, context) = (weak.upgrade()?, later.upgrade()?);
                open.follow(&context)
            });
            // Known from the start, so that closing the window meanwhile also ends this one.
            lock(&this.open).insert(id, open.clone());
            // Asked only now: a window that closes from here on finds the listing.
            let shown = if context.window_closed() {
                Err(ErrorCode::Cancelled.into())
            } else {
                open.start(context)
            };
            let cached_at_ms = shown.inspect_err(|_| {
                this.close(|other, _| other == id);
            })?;
            Ok(ListingOpened {
                listing: id,
                path: path_text(&path),
                breadcrumbs: breadcrumbs(&path),
                capabilities: FolderCapabilities {
                    can_write: cached_at_ms.is_none()
                        && std::fs::metadata(&path).is_ok_and(|m| !m.permissions().readonly()),
                    has_recycle_bin: true,
                    is_network: open.is_network(),
                    is_virtual: false,
                },
                cached_at_ms,
            })
        });

        let this = self.clone();
        let browse = self.clone();
        builder.ordered::<SetView>(
            "browse.view",
            // Runs when the request arrives. Those before it may not have had their turn yet.
            move |params| {
                if let Ok(open) = browse.get(params.listing) {
                    open.expect_view();
                }
                params.listing.0
            },
            move |context, params| {
                this.get(params.listing)?.set_view(context, params.view)?;
                Ok(Empty {})
            },
        );

        let this = self.clone();
        let browse = self.clone();
        // Apart from the views: sorting does not wait for a slow drive.
        builder.ordered::<RefreshListing>(
            "browse.refresh",
            move |params| {
                if let Ok(open) = browse.get(params.listing) {
                    open.refreshes.arrive();
                }
                params.listing.0
            },
            move |context, params| {
                this.get(params.listing)?.refresh(context)?;
                Ok(Empty {})
            },
        );

        let this = self.clone();
        builder.command::<StopListing>(move |context, params| {
            this.get(params.listing)?.stop(context);
            Ok(Empty {})
        });

        let this = self.clone();
        builder.command::<CloseListing>(move |_, params| {
            this.close(|id, _| id == params.listing);
            Ok(Empty {})
        });

        let this = self.clone();
        builder.on::<LibraryChanged>(move |context, changed| {
            let everywhere = changed.tags || changed.more;
            let items: Vec<PathBuf> = changed.paths.iter().map(|p| path_from_text(p)).collect();
            for open in lock(&this.open).values() {
                if everywhere || items.iter().any(|item| open.contains(item)) {
                    open.tags_changed(&context.for_window(open.window));
                }
            }
        });

        let this = self.clone();
        builder.on::<SettingsChanged>(move |context, changed| {
            if this.services.matching.changed(&changed) {
                for open in lock(&this.open).values() {
                    open.match_again(&context.for_window(open.window));
                }
            }
        });

        let this = self.clone();
        builder.on::<ItemsChanged>(move |_, changed| {
            let path = |text: String| Some(path_from_text(&text));
            let restored = changed.restored.into_iter().map(|c| c.to);
            let created = changed.created.into_iter().chain(restored);
            let created = created.map(|to| (None, path(to)));
            let removed = changed.removed.into_iter().map(|from| (path(from), None));
            let moved = changed
                .moved
                .into_iter()
                .map(|c| (path(c.from), path(c.to)));
            let moves: Vec<_> = moved.chain(created).chain(removed).collect();
            for open in lock(&this.open).values() {
                open.operated(&moves);
            }
        });

        let this = self.clone();
        builder.command::<ClearCached>(move |_, _| {
            if let Some(cache) = &this.services.cache {
                cache.clear().map_err(|e| ErrorInfo::from_io(&e))?;
            }
            Ok(Empty {})
        });

        builder.command::<GetLocations>(|_, _| Ok(locations()));
    }

    fn window_closed(&self, window: WindowId) {
        self.close(|_, open| open.window == window);
    }
}

fn breadcrumbs(path: &Path) -> Vec<Breadcrumb> {
    let mut crumbs: Vec<Breadcrumb> = vec![];
    let mut so_far = PathBuf::new();
    for part in path.components() {
        so_far.push(part);
        let label = part.as_os_str().to_string_lossy().into_owned();
        match (part, crumbs.last_mut()) {
            // `D:` and the root that follows it are one step.
            (Component::RootDir, Some(drive)) => drive.path = path_text(&so_far),
            _ => crumbs.push(Breadcrumb {
                label,
                path: path_text(&so_far),
            }),
        }
    }
    crumbs
}

fn locations() -> Locations {
    let drives = ('A'..='Z').map(|letter| format!("{letter}:\\"));
    Locations {
        items: drives
            .filter(|path| cfg!(windows) && Path::new(path).exists())
            .map(|path| Location {
                kind: LocationKind::Fixed,
                known: None,
                checking: false,
                label: path.trim_end_matches('\\').to_owned(),
                path,
                online: true,
                total_bytes: None,
                free_bytes: None,
            })
            .collect(),
    }
}

#[cfg(test)]
mod tests;
