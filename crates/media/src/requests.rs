//! Requests of the interface that `media.cancelPreview` can give up.

use gf_contracts::media::CancelPreview;
use gf_contracts::{Empty, ErrorCode};
use gf_runtime::{Builder, CancelToken, Context, Result, WindowId};
use std::collections::HashMap;
use std::collections::hash_map::Entry;
use std::sync::{Arc, Mutex, MutexGuard};

type Key = (WindowId, u32);

#[derive(Default)]
pub struct Requests(Mutex<HashMap<Key, CancelToken>>);

impl Requests {
    pub fn register(requests: &Arc<Self>, builder: &mut Builder) {
        let this = requests.clone();
        builder.command::<CancelPreview>(move |context, params| {
            if let Some(cancel) = this.lock().get(&(context.window(), params.request)) {
                cancel.cancel();
            }
            Ok(Empty {})
        });
    }

    /// Runs `work`, which ends when its token is cancelled.
    pub fn run<T>(
        &self,
        context: &Context,
        request: u32,
        work: impl FnOnce(&CancelToken) -> Result<T>,
    ) -> Result<T> {
        let key = (context.window(), request);
        let cancel = CancelToken::new();
        match self.lock().entry(key) {
            Entry::Occupied(_) => return Err(ErrorCode::InvalidRequest.into()),
            Entry::Vacant(place) => place.insert(cancel.clone()),
        };
        let result = work(&cancel);
        self.lock().remove(&key);
        result
    }

    fn lock(&self) -> MutexGuard<'_, HashMap<Key, CancelToken>> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }
}
