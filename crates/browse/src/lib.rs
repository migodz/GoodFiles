//! Folder contents. Contract: `gf_contracts::browse`; rows travel as `gf_contracts::listing`
//! frames.
//!
//! This is the shortest version that shows a folder. The browse module's work plan in
//! docs/architecture/modules.md lists what replaces it.

mod folder;

use folder::Folder;
use gf_contracts::browse::{
    Breadcrumb, CloseListing, FolderCapabilities, GetLocations, ListingOpened, Location,
    LocationKind, Locations, OpenListing, RefreshListing, SetView, StopListing, ViewSpec,
};
use gf_contracts::{Empty, ErrorCode, ErrorInfo, ListingId, listing};
use gf_runtime::{Builder, Context, Listings, Module, Result, WindowId, perf};
use std::collections::HashMap;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

#[derive(Default)]
pub struct Browse {
    last: AtomicU32,
    open: Mutex<HashMap<ListingId, Open>>,
}

struct Open {
    window: WindowId,
    path: PathBuf,
    view: ViewSpec,
    revision: u32,
    folder: Arc<Folder>,
}

impl Browse {
    fn lock(&self) -> MutexGuard<'_, HashMap<ListingId, Open>> {
        self.open.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Reads the folder again and sends all its rows.
    fn load(&self, context: &Context, id: ListingId, path: &Path, view: ViewSpec) -> Result<()> {
        let folder = {
            let _span = perf::span("browse:read");
            Arc::new(Folder::read(path).map_err(|e| ErrorInfo::from_io(&e).at(path_text(path)))?)
        };
        let revision = {
            let mut open = self.lock();
            let entry = open.entry(id).or_insert_with(|| Open {
                window: context.window(),
                path: path.to_owned(),
                view: view.clone(),
                revision: 0,
                folder: folder.clone(),
            });
            entry.revision += 1;
            entry.folder = folder.clone();
            entry.revision
        };
        let rows = folder.rows();
        context.send_frame(listing::encode_entries(id, revision, 0, true, &rows));
        self.send_order(context, id, revision, &folder, &view);
        Ok(())
    }

    fn send_order(
        &self,
        context: &Context,
        id: ListingId,
        revision: u32,
        folder: &Folder,
        view: &ViewSpec,
    ) {
        let order = {
            let _span = perf::span("browse:sort");
            folder.order(view)
        };
        context.send_frame(listing::encode_order(
            id,
            revision,
            folder.len() as u32,
            true,
            &order,
        ));
    }
}

impl Listings for Browse {
    fn path_of(&self, listing: ListingId, entry: u32) -> Option<PathBuf> {
        let open = self.lock();
        let open = open.get(&listing)?;
        Some(open.path.join(open.folder.name(entry)?))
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
            let path = std::path::absolute(&params.path)
                .map_err(|e| ErrorInfo::from_io(&e).at(&params.path))?;
            let id = ListingId(this.last.fetch_add(1, Ordering::Relaxed) + 1);
            this.load(context, id, &path, params.view)?;
            Ok(ListingOpened {
                listing: id,
                path: path_text(&path),
                breadcrumbs: breadcrumbs(&path),
                capabilities: FolderCapabilities {
                    can_write: std::fs::metadata(&path).is_ok_and(|m| !m.permissions().readonly()),
                    has_recycle_bin: true,
                    is_network: path.as_os_str().as_encoded_bytes().starts_with(b"\\\\"),
                },
                cached_at_ms: None,
            })
        });

        let this = self.clone();
        builder.command::<SetView>(move |context, params| {
            let (revision, folder) = {
                let mut open = this.lock();
                let open = open.get_mut(&params.listing).ok_or(ErrorCode::NotFound)?;
                open.revision += 1;
                open.view = params.view.clone();
                (open.revision, open.folder.clone())
            };
            this.send_order(context, params.listing, revision, &folder, &params.view);
            Ok(Empty {})
        });

        let this = self.clone();
        builder.command::<RefreshListing>(move |context, params| {
            let (path, view) = {
                let open = this.lock();
                let open = open.get(&params.listing).ok_or(ErrorCode::NotFound)?;
                (open.path.clone(), open.view.clone())
            };
            this.load(context, params.listing, &path, view)?;
            Ok(Empty {})
        });

        builder.command::<StopListing>(|_, _| Ok(Empty {}));

        let this = self.clone();
        builder.command::<CloseListing>(move |_, params| {
            this.lock().remove(&params.listing);
            Ok(Empty {})
        });

        builder.command::<GetLocations>(|_, _| Ok(locations()));
    }

    fn window_closed(&self, window: WindowId) {
        self.lock().retain(|_, open| open.window != window);
    }
}

fn path_text(path: &Path) -> String {
    path.to_string_lossy().into_owned()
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
