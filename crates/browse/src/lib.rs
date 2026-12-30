//! Folder contents. Contract: `gf_contracts::browse`; rows travel as `gf_contracts::listing`
//! frames.
//!
//! `read` takes a folder from the disk, `folder` keeps it, `tags` adds what the library knows
//! about it, and `sort` decides which rows are shown and in what order. This file connects
//! them with the windows that show the folder.

mod folder;
mod group;
mod read;
mod sort;
mod tags;

use folder::Folder;
use gf_contracts::browse::{
    Breadcrumb, CloseListing, FolderCapabilities, GetLocations, ListingGroups, ListingOpened,
    Location, LocationKind, Locations, OpenListing, PathParams, RefreshListing, SetView,
    StopListing, ViewSpec,
};
use gf_contracts::library::{GetFolderRecords, GetTags, LibraryChanged};
use gf_contracts::{Empty, ErrorCode, ErrorInfo, ListingId, listing, path_from_text, path_text};
use gf_runtime::{Builder, CancelToken, Context, Listings, Module, Pool, Result, WindowId, perf};
use std::collections::HashMap;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};
use tags::Tags;

/// The shortest time between two readings of tags that keep changing.
const PAUSE: Duration = Duration::from_millis(200);

#[derive(Default)]
pub struct Browse {
    last: AtomicU32,
    /// Never held while the disk is read.
    open: Mutex<HashMap<ListingId, Arc<Open>>>,
    /// For work that no request waits for.
    background: Pool,
}

struct Open {
    id: ListingId,
    window: WindowId,
    path: PathBuf,
    /// Held during a reading of the folder, so that an older one cannot replace a newer one.
    reading: Mutex<Option<Reading>>,
    /// Cancelled when the listing is closed; a reading ends then.
    closed: CancelToken,
    views: Views,
    asking: Mutex<Asking>,
    background: Pool,
    /// Held while frames are sent, so that they leave in the order of their revisions.
    shown: Mutex<Shown>,
}

/// The last reading of a folder.
struct Reading {
    began_ms: f64,
    result: Result<()>,
}

struct Shown {
    view: ViewSpec,
    revision: u32,
    folder: Folder,
    /// They stay when they are out of date, so that no view waits for the next ones.
    tags: Tags,
}

/// About the requests for another view, which run one after another.
#[derive(Default)]
struct Views {
    arrived: AtomicU32,
    begun: AtomicU32,
    /// Ends the sorting that runs, also when the listing is closed.
    sorting: Mutex<CancelToken>,
}

/// About the questions to the library. Locked for moments only, also while `shown` is.
#[derive(Default)]
struct Asking {
    /// Number of the last question.
    last: u32,
    /// The one whose answer is in use, 0 for none.
    used: u32,
    /// The first one whose answer is not out of date.
    current: u32,
    /// See [`Open::follow_tags`].
    following: bool,
}

impl Asking {
    /// No answer until now counts any more. Returns the number of the next question.
    fn forget(&mut self) -> u32 {
        self.current = self.last + 1;
        self.current
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

impl Browse {
    fn get(&self, id: ListingId) -> Result<Arc<Open>> {
        let open = lock(&self.open).get(&id).cloned();
        open.ok_or_else(|| ErrorCode::NotFound.into())
    }

    /// Ends the listings that `ends` selects, and the readings that run for them.
    fn close(&self, ends: impl Fn(&Open) -> bool) {
        lock(&self.open).retain(|_, open| {
            let ends = ends(open);
            if ends {
                open.close();
            }
            !ends
        });
    }
}

impl Open {
    /// Ends the work that runs for the listing.
    fn close(&self) {
        self.closed.cancel();
        lock(&self.views.sorting).cancel();
    }

    /// Shows the folder as it is now. A reading that began after the request arrived answers
    /// it as well, so of many refreshes one runs and one more follows for all that wait.
    fn refresh(&self, context: &Context) -> Result<()> {
        let mut last = lock(&self.reading);
        if let Some(last) = &*last
            && last.began_ms > context.arrived_ms()
        {
            return last.result.clone();
        }
        let began_ms = perf::now_ms();
        let result = self.read(context);
        *last = Some(Reading {
            began_ms,
            result: result.clone(),
        });
        result
    }

    /// Reads the folder and sends all its rows.
    fn read(&self, context: &Context) -> Result<()> {
        let found = {
            let _span = perf::span("browse:read");
            read::folder(&self.path, &self.closed).map_err(|e| {
                let mut error = ErrorInfo::from_io(&e).at(path_text(&self.path));
                // File systems report this in different ways.
                if self.path.is_file() {
                    error.code = ErrorCode::NotAFolder;
                }
                error
            })?
        };
        self.closed.check()?;
        let mut shown = self.with_tags(context, None, true);
        if shown.folder.numbers().is_empty() {
            shown.folder = found;
        } else {
            shown.folder.update(&found);
        }
        shown.tags.forget_entries();
        shown.revision += 1;
        context.send_frame(listing::encode_entries(
            self.id,
            shown.revision,
            0,
            true,
            &shown.folder.rows(shown.folder.numbers()),
        ));
        // When a view overtakes this, it shows the new rows.
        let _ = self.send_order(context, &mut shown);
        self.closed.check()
    }

    /// A request for another view has arrived. It makes what the ones before it do useless.
    fn expect_view(&self) {
        self.views.arrived.fetch_add(1, Ordering::Relaxed);
        lock(&self.views.sorting).cancel();
    }

    /// Fails with `cancelled` when the next request has already arrived.
    fn set_view(self: &Arc<Self>, context: &Context, view: ViewSpec) -> Result<()> {
        self.views.begun.fetch_add(1, Ordering::Relaxed);
        if self.is_overtaken() {
            return Err(ErrorCode::Cancelled.into());
        }
        let mut shown = self.with_tags(context, Some(&view), false);
        shown.view = view;
        shown.revision += 1;
        let sent = self.send_order(context, &mut shown);
        drop(shown);
        self.follow_tags(context);
        sent
    }

    fn is_overtaken(&self) -> bool {
        // Other modules do not announce their requests, so more can have begun.
        self.views.arrived.load(Ordering::Relaxed) > self.views.begun.load(Ordering::Relaxed)
    }

    /// Tags were changed.
    fn tags_changed(self: &Arc<Self>, context: &Context) {
        lock(&self.asking).forget();
        self.follow_tags(context);
    }

    /// Reads the tags again if they are out of date. However often they change, one thread does
    /// this for a listing, and most of the time it rests.
    fn follow_tags(self: &Arc<Self>, context: &Context) {
        {
            let mut asking = lock(&self.asking);
            if asking.used >= asking.current || asking.following {
                return;
            }
            asking.following = true;
        }
        let (open, context) = (Arc::downgrade(self), context.downgrade());
        self.background.run(move || {
            // Neither the listing nor the application waits for the end of a pause.
            let update = || open.upgrade()?.update_tags(&context.upgrade()?);
            while let Some(pause) = update() {
                std::thread::sleep(pause);
            }
        });
    }

    /// Shows the rows with their present tags, and returns how long to rest then. Nothing when
    /// the tags are up to date or the view does not need them.
    fn update_tags(&self, context: &Context) -> Option<Duration> {
        let began = Instant::now();
        {
            let shown = lock(&self.shown);
            let mut asking = lock(&self.asking);
            if asking.used >= asking.current
                || !sort::needs_tags(&shown.view)
                || self.closed.is_cancelled()
            {
                asking.following = false;
                return None;
            }
        }
        let mut shown = self.with_tags(context, None, true);
        if sort::needs_tags(&shown.view) {
            shown.revision += 1;
            // When a view overtakes this, it shows the new tags.
            let _ = self.send_order(context, &mut shown);
        }
        Some((began.elapsed() * 2).max(PAUSE))
    }

    /// Locks what is shown. When this view needs tags, or without one the view that is shown,
    /// they are there then: with `current` as they are from now on, otherwise as they were last
    /// known. The library is asked once at most, however often the tags change meanwhile.
    fn with_tags(
        &self,
        context: &Context,
        view: Option<&ViewSpec>,
        current: bool,
    ) -> MutexGuard<'_, Shown> {
        let mut shown = lock(&self.shown);
        let wanted = if current {
            lock(&self.asking).forget()
        } else {
            1
        };
        // Whether the view needs them is known for certain only now: others can change it while
        // the library is asked.
        while sort::needs_tags(view.unwrap_or(&shown.view)) {
            let number = {
                let mut asking = lock(&self.asking);
                if asking.used >= wanted {
                    break;
                }
                asking.last += 1;
                asking.last
            };
            drop(shown);
            let tags = self.ask_for_tags(context);
            shown = lock(&self.shown);
            // An answer that was overtaken does not replace a newer one.
            if number > lock(&self.asking).used {
                lock(&self.asking).used = number;
                let old = std::mem::replace(&mut shown.tags, tags);
                // This takes a while when there are many, and nobody has to wait for it.
                self.background.run(move || drop(old));
            }
        }
        shown
    }

    /// Without an answer the items have no tags.
    fn ask_for_tags(&self, context: &Context) -> Tags {
        let _span = perf::span("browse:tags");
        let params = PathParams {
            path: path_text(&self.path),
        };
        let list = context.call::<GetTags>(Empty {});
        let records = context.call::<GetFolderRecords>(params);
        let list = list.map(|list| list.tags).unwrap_or_default();
        let records = records.map(|records| records.items).unwrap_or_default();
        let items = records.into_iter().map(|record| {
            let path = path_from_text(&record.path);
            let name = path.file_name().map(folder::units);
            (name.unwrap_or_default(), record.tags)
        });
        Tags::new(list.into_iter().map(|tag| tag.id).collect(), items)
    }

    /// Fails when the listing is closed, or when a request for another view has arrived, which
    /// sends an order itself.
    fn send_order(&self, context: &Context, shown: &mut Shown) -> Result<()> {
        let cancel = CancelToken::new();
        *lock(&self.views.sorting) = cancel.clone();
        // The token that was cancelled may have been the one before.
        self.closed.check()?;
        if self.is_overtaken() {
            return Err(ErrorCode::Cancelled.into());
        }
        let Shown {
            view, folder, tags, ..
        } = shown;
        if sort::needs_tags(view) {
            let _span = perf::span("browse:tags");
            tags.look_up(folder);
        }
        let order = {
            let _span = perf::span("browse:sort");
            sort::order(folder, view, tags, &cancel)
        };
        let order = order.ok_or(ErrorCode::Cancelled)?;
        if shown.view.group.is_some() {
            context.emit_to_window(ListingGroups {
                listing: self.id,
                revision: shown.revision,
                groups: order.groups,
            });
        }
        context.send_frame(listing::encode_order(
            self.id,
            shown.revision,
            shown.folder.len() as u32,
            true,
            &order.rows,
        ));
        Ok(())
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
        let open = self.get(listing).ok()?;
        let shown = lock(&open.shown);
        Some(open.path.join(shown.folder.name(entry)?))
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
            let open = Arc::new(Open {
                id,
                window: context.window(),
                path: path.clone(),
                reading: Mutex::default(),
                closed: CancelToken::new(),
                views: Views::default(),
                asking: Mutex::default(),
                background: this.background.clone(),
                shown: Mutex::new(Shown {
                    view: params.view,
                    revision: 0,
                    folder: Folder::default(),
                    tags: Tags::default(),
                }),
            });
            // Known from the start, so that closing the window meanwhile also ends this one.
            lock(&this.open).insert(id, open.clone());
            // Asked only now: a window that closes from here on finds the listing.
            let shown = if context.window_closed() {
                Err(ErrorCode::Cancelled.into())
            } else {
                open.refresh(context)
            };
            shown.inspect_err(|_| {
                lock(&this.open).remove(&id);
            })?;
            Ok(ListingOpened {
                listing: id,
                path: path_text(&path),
                breadcrumbs: breadcrumbs(&path),
                capabilities: FolderCapabilities {
                    can_write: std::fs::metadata(&path).is_ok_and(|m| !m.permissions().readonly()),
                    has_recycle_bin: true,
                    is_network: path.as_os_str().as_encoded_bytes().starts_with(b"\\\\"),
                    is_virtual: false,
                },
                cached_at_ms: None,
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
        // Apart from the views: sorting does not wait for a slow drive.
        builder.ordered::<RefreshListing>(
            "browse.refresh",
            |params| params.listing.0,
            move |context, params| {
                this.get(params.listing)?.refresh(context)?;
                Ok(Empty {})
            },
        );

        builder.command::<StopListing>(|_, _| Ok(Empty {}));

        let this = self.clone();
        builder.command::<CloseListing>(move |_, params| {
            this.close(|open| open.id == params.listing);
            Ok(Empty {})
        });

        let this = self.clone();
        builder.on::<LibraryChanged>(move |context, changed| {
            let everywhere = changed.tags || changed.more;
            let items: Vec<PathBuf> = changed.paths.iter().map(|p| path_from_text(p)).collect();
            for open in lock(&this.open).values() {
                if everywhere || items.iter().any(|item| is_in(item, &open.path)) {
                    open.tags_changed(&context.for_window(open.window));
                }
            }
        });

        builder.command::<GetLocations>(|_, _| Ok(locations()));
    }

    fn window_closed(&self, window: WindowId) {
        self.close(|open| open.window == window);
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
