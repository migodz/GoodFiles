//! Hands results that follow later to the task that waits for them.

use crate::job::{CHECK_EVERY, Job};
use gf_contracts::Empty;
use gf_contracts::search::{CancelSearch, QueryId, Search, SearchParams, SearchResults};
use gf_runtime::{Builder, Result};
use std::collections::HashMap;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

/// Everyone who waits, by the session of the search.
#[derive(Default)]
pub struct Searches(Mutex<HashMap<u32, Sender<SearchResults>>>);

impl Searches {
    pub fn listen(self: &Arc<Self>, builder: &mut Builder) {
        let this = self.clone();
        builder.on(move |_, results: SearchResults| {
            if let Some(waiting) = this.waiting().get(&results.id.session) {
                let _ = waiting.send(results);
            }
        });
    }

    fn waiting(&self) -> MutexGuard<'_, HashMap<u32, Sender<SearchResults>>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn session(&self) -> Session<'_> {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        // Other modules count from 1,000.
        let id = (1 << 30) | NEXT.fetch_add(1, Ordering::Relaxed);
        let (send, results) = mpsc::channel();
        self.waiting().insert(id, send);
        Session {
            searches: self,
            id,
            number: 0,
            results,
        }
    }
}

/// Queries that one task makes one after the other.
pub struct Session<'a> {
    searches: &'a Searches,
    id: u32,
    number: u32,
    results: Receiver<SearchResults>,
}

impl Drop for Session<'_> {
    fn drop(&mut self) {
        self.searches.waiting().remove(&self.id);
    }
}

impl Session<'_> {
    /// Waits for the last results, or takes what there is when they are enough or `patience`
    /// has ended. The identifier in `params` does not matter.
    pub fn ask(
        &mut self,
        job: &Job,
        mut params: SearchParams,
        patience: Duration,
    ) -> Result<SearchResults> {
        let end = Instant::now() + patience;
        self.number += 1;
        let id = QueryId {
            session: self.id,
            number: self.number,
        };
        params.id = id;
        let enough = params.limit as usize;
        let stop = || {
            let _: Result<Empty> = job.ctx.call::<CancelSearch>(id);
        };
        let mut latest = job.wait(move |ctx| ctx.call::<Search>(params), stop)?;
        loop {
            // Also what came before the answer, which is out of date then.
            for results in self.results.try_iter().filter(|results| results.id == id) {
                latest = results;
            }
            let left = end.saturating_duration_since(Instant::now());
            if !latest.more {
                return Ok(latest);
            }
            if latest.hits.len() >= enough || left.is_zero() {
                stop();
                return Ok(latest);
            }
            if let Ok(results) = self.results.recv_timeout(left.min(CHECK_EVERY))
                && results.id == id
            {
                latest = results;
            }
            job.cancel.check().inspect_err(|_| stop())?;
        }
    }
}
