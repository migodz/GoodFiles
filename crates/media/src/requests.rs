//! Requests of the interface that `media.cancelPreview` can give up.

use gf_contracts::media::CancelPreview;
use gf_contracts::{Empty, ErrorCode};
use gf_runtime::{Builder, CancelToken, Context, Result, WindowId};
use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex, MutexGuard};

/// Numbers that are remembered for each window. Requests and what gives them up overtake each
/// other only by a few.
const REMEMBERED: usize = 1000;

#[derive(Default)]
pub struct Requests(Mutex<HashMap<WindowId, Page>>);

/// The requests of the page in a window.
#[derive(Default)]
struct Page {
    /// With what tells it from an earlier one that had the same number.
    running: HashMap<u32, (u64, CancelToken)>,
    begun: u64,
    /// Those that were answered lately. Giving them up means nothing.
    ended: VecDeque<u32>,
    /// Given up before they began, and when.
    early: VecDeque<(u32, f64)>,
    /// The highest number, and when it arrived.
    highest: Option<(u32, f64)>,
}

impl Page {
    /// Notes a request that arrived at this time.
    fn see(&mut self, request: u32, arrived: f64) {
        match self.highest {
            // Within a page a later request has a higher number, so this is a new page. Nobody
            // waits for the old one.
            Some((highest, before)) if request <= highest && arrived > before => {
                self.stop();
                self.ended.clear();
                self.early.retain(|(_, given_up)| *given_up > before);
                self.highest = Some((request, arrived));
            }
            Some((highest, _)) if request <= highest => {}
            _ => self.highest = Some((request, arrived)),
        }
    }

    fn stop(&mut self) {
        for (_, (_, cancel)) in self.running.drain() {
            cancel.cancel();
        }
    }

    fn begin(&mut self, request: u32, arrived: f64) -> Result<(u64, CancelToken)> {
        self.see(request, arrived);
        if self.running.contains_key(&request) {
            return Err(ErrorCode::InvalidRequest.into());
        }
        if let Some(at) = self.early.iter().position(|(early, _)| *early == request) {
            self.early.remove(at);
            remember(&mut self.ended, request);
            return Err(ErrorCode::Cancelled.into());
        }
        self.ended.retain(|ended| *ended != request);
        self.begun += 1;
        let begun = (self.begun, CancelToken::new());
        self.running.insert(request, begun.clone());
        Ok(begun)
    }

    fn end(&mut self, request: u32, number: u64) {
        // Otherwise it belongs to a page that is gone.
        if self
            .running
            .get(&request)
            .is_some_and(|(known, _)| *known == number)
        {
            self.running.remove(&request);
            remember(&mut self.ended, request);
        }
    }

    fn give_up(&mut self, request: u32, now: f64) {
        if let Some((_, cancel)) = self.running.get(&request) {
            cancel.cancel();
        } else if !self.ended.contains(&request) {
            remember(&mut self.early, (request, now));
        }
    }
}

fn remember<T>(all: &mut VecDeque<T>, one: T) {
    if all.len() >= REMEMBERED {
        all.pop_front();
    }
    all.push_back(one);
}

impl Requests {
    pub fn register(requests: &Arc<Self>, builder: &mut Builder) {
        let this = requests.clone();
        builder.command::<CancelPreview>(move |context, params| {
            let mut pages = this.lock();
            let page = pages.entry(context.window()).or_default();
            page.give_up(params.request, context.arrived_ms());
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
        let window = context.window();
        let (number, cancel) = {
            let mut pages = self.lock();
            let page = pages.entry(window).or_default();
            page.begin(request, context.arrived_ms())?
        };
        let result = work(&cancel);
        let mut pages = self.lock();
        if context.window_closed() {
            pages.remove(&window);
        } else if let Some(page) = pages.get_mut(&window) {
            page.end(request, number);
        }
        result
    }

    pub fn window_closed(&self, window: WindowId) {
        if let Some(mut page) = self.lock().remove(&window) {
            page.stop();
        }
    }

    fn lock(&self) -> MutexGuard<'_, HashMap<WindowId, Page>> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn code<T>(result: Result<T>) -> Option<ErrorCode> {
        result.err().map(|error| error.code)
    }

    #[test]
    fn a_request_can_be_given_up_before_it_begins() {
        let mut page = Page::default();
        let (number, _) = page.begin(1, 1.0).unwrap();
        page.end(1, number);
        page.give_up(3, 4.0);
        // Overtaken by a later one, and not concerned.
        assert_eq!(code(page.begin(4, 5.0)), None);
        assert_eq!(code(page.begin(2, 2.0)), None);
        assert_eq!(code(page.begin(3, 3.0)), Some(ErrorCode::Cancelled));
        assert!(page.early.is_empty());
        // One that was answered already.
        page.give_up(1, 6.0);
        page.give_up(3, 6.0);
        assert!(page.early.is_empty());
        for request in 10..5000 {
            page.give_up(request, 7.0);
        }
        assert_eq!(page.early.len(), REMEMBERED);
    }

    #[test]
    fn a_page_that_is_loaded_anew_counts_from_the_beginning() {
        let mut page = Page::default();
        let (old, first) = page.begin(1, 1.0).unwrap();
        page.begin(9, 2.0).unwrap();
        // Never arrived.
        page.give_up(2, 2.0);
        // Of the new page, whose first requests come in the wrong order.
        page.give_up(3, 5.0);
        let (new, second) = page.begin(1, 4.0).unwrap();
        assert!(first.is_cancelled() && !second.is_cancelled());
        page.end(1, old);
        assert_eq!(code(page.begin(1, 4.0)), Some(ErrorCode::InvalidRequest));
        assert_eq!(code(page.begin(3, 4.5)), Some(ErrorCode::Cancelled));
        assert_eq!(code(page.begin(2, 4.3)), None);
        page.end(1, new);
        assert_eq!(page.running.len(), 1);
    }
}
