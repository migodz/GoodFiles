//! Folder contents. Contract: `gf_contracts::browse`; rows travel as `gf_contracts::listing`
//! frames.
//!
//! This is the shortest version that shows a folder. The browse module's work plan in
//! docs/architecture/modules.md lists what replaces it.

mod details;
mod folder;
mod item;
mod locations;
mod measure;
mod reach;
mod resolve;
mod suggest;
mod summary;
#[cfg(windows)]
mod win;

use folder::Folder;
use gf_contracts::browse::{
    CloseListing, FolderCapabilities, GetFolderSummary, GetItemDetails, GetLocations,
    ListingOpened, Measure, OpenListing, RefreshListing, SetView, StopListing, StopMeasure,
    SuggestPaths, ViewSpec,
};
use gf_contracts::{Empty, ErrorCode, ErrorInfo, ListingId, listing, path_text};
use gf_runtime::{Builder, CancelToken, Context, Listings, Module, Result, WindowId, perf};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

#[derive(Default)]
pub struct Browse {
    last: AtomicU32,
    /// Never held while the disk is read.
    open: Mutex<HashMap<ListingId, Arc<Open>>>,
    places: locations::Places,
    suggestions: suggest::Suggestions,
    summaries: summary::Summaries,
    details: details::Details,
    measurements: measure::Measurements,
}

struct Open {
    id: ListingId,
    window: WindowId,
    path: PathBuf,
    /// Held during a reading of the folder, so that an older one cannot replace a newer one.
    reading: Mutex<Option<Reading>>,
    /// Cancelled when the listing is closed; a reading ends then.
    closed: CancelToken,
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
                open.closed.cancel();
            }
            !ends
        });
    }
}

impl Open {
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
            Folder::read(&resolve::on_disk(&self.path), &self.closed).map_err(|e| {
                let mut error = ErrorInfo::from_io(&e).at(path_text(&self.path));
                // File systems report this in different ways.
                if self.path.is_file() {
                    error.code = ErrorCode::NotAFolder;
                }
                error
            })?
        };
        self.closed.check()?;
        let mut shown = lock(&self.shown);
        shown.folder.update(found);
        shown.revision += 1;
        context.send_frame(listing::encode_entries(
            self.id,
            shown.revision,
            0,
            true,
            &shown.folder.rows(),
        ));
        self.send_order(context, &shown);
        Ok(())
    }

    fn set_view(&self, context: &Context, view: ViewSpec) {
        let mut shown = lock(&self.shown);
        shown.view = view;
        shown.revision += 1;
        self.send_order(context, &shown);
    }

    fn send_order(&self, context: &Context, shown: &Shown) {
        let order = {
            let _span = perf::span("browse:sort");
            shown.folder.order(&shown.view)
        };
        context.send_frame(listing::encode_order(
            self.id,
            shown.revision,
            shown.folder.len() as u32,
            true,
            &order,
        ));
    }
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
            let path = resolve::resolve(&params.path)?;
            let id = ListingId(this.last.fetch_add(1, Ordering::Relaxed) + 1);
            let open = Arc::new(Open {
                id,
                window: context.window(),
                path: path.clone(),
                reading: Mutex::default(),
                closed: CancelToken::new(),
                shown: Mutex::new(Shown {
                    view: params.view,
                    revision: 0,
                    folder: Folder::default(),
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
            shown.inspect_err(|error| {
                lock(&this.open).remove(&id);
                if matches!(error.code, ErrorCode::Offline | ErrorCode::NotFound) {
                    this.places.connection_changed(context, &path_text(&path));
                }
            })?;
            let shown = resolve::real(&path);
            Ok(ListingOpened {
                listing: id,
                path: path_text(&shown),
                breadcrumbs: resolve::breadcrumbs(&shown),
                capabilities: FolderCapabilities {
                    can_write: std::fs::metadata(resolve::on_disk(&path))
                        .is_ok_and(|m| !m.permissions().readonly()),
                    has_recycle_bin: true,
                    is_network: path.as_os_str().as_encoded_bytes().starts_with(b"\\\\"),
                    is_virtual: false,
                },
                cached_at_ms: None,
            })
        });

        let this = self.clone();
        builder.ordered::<SetView>(
            "browse.view",
            |params| params.listing.0,
            move |context, params| {
                this.get(params.listing)?.set_view(context, params.view);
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
        builder.command::<GetLocations>(move |context, _| Ok(this.places.get(context)));

        let this = self.clone();
        builder.command::<GetFolderSummary>(move |context, params| {
            this.summaries.get(context, &params.path)
        });

        let this = self.clone();
        builder.command::<GetItemDetails>(move |context, params| {
            this.details.get(context, params.paths)
        });

        let this = self.clone();
        builder.command::<SuggestPaths>(move |_, params| Ok(this.suggestions.get(&params.path)));

        let this = self.clone();
        builder.command::<Measure>(move |context, params| this.measurements.run(context, &params));

        builder.command::<StopMeasure>(move |context, params| {
            self.measurements.stop(context, params.measure);
            Ok(Empty {})
        });
    }

    fn window_closed(&self, window: WindowId) {
        self.close(|open| open.window == window);
        self.measurements.window_closed(window);
    }
}

#[cfg(test)]
mod tests;
