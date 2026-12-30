//! Processes that keep the documents on which the user works.
//!
//! Each has room for a few documents, so that the next part of one does not need the whole file
//! again. Requests for a document therefore go to the process that has it.

use gf_runtime::CancelToken;
use gf_worker::{Answer, Call, Failure, Profile, Workers};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};
use std::time::Duration;

/// One for the document that is shown, one for a search in it, and one for the next document.
const DESKS: usize = 3;
/// As many as the process keeps, see `library`.
const PAPERS: usize = 4;
/// Time to read a page before asking for the next one.
const IDLE: Duration = Duration::from_secs(120);

/// A search in a long document must not hold up its pages.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Purpose {
    Show,
    Search,
}

pub struct Desks {
    /// Each has a single process, which starts with the first call and again after a crash.
    workers: Vec<Workers>,
    desks: Mutex<Vec<Desk>>,
}

#[derive(Default)]
struct Desk {
    /// The one used last comes last.
    papers: Vec<(PathBuf, Purpose)>,
    /// Calls that run or wait.
    calls: usize,
    /// Number of the call that came last.
    used: u64,
}

impl Desks {
    pub fn new(program: Option<PathBuf>) -> Self {
        let worker = || {
            let worker = Workers::new(Profile::Files, 1).idle_for(IDLE);
            match &program {
                Some(program) => worker.program(program.clone()),
                None => worker,
            }
        };
        Self {
            workers: (0..DESKS).map(|_| worker()).collect(),
            desks: Mutex::new((0..DESKS).map(|_| Desk::default()).collect()),
        }
    }

    pub fn call<C: Call>(
        &self,
        path: &Path,
        purpose: Purpose,
        params: &C::Params,
        cancel: &CancelToken,
    ) -> Result<Answer<C::Result>, Failure> {
        let chosen = choose(&mut self.lock(), path, purpose);
        let result = match self.workers.get(chosen) {
            Some(worker) => worker.call::<C>(params, cancel),
            None => Err(Failure::Crashed),
        };
        if let Some(desk) = self.lock().get_mut(chosen) {
            desk.calls -= 1;
            if !matches!(result, Ok(_) | Err(Failure::Refused(_))) {
                // The process is gone, and the documents with it.
                desk.papers.clear();
            }
        }
        result
    }

    fn lock(&self) -> MutexGuard<'_, Vec<Desk>> {
        self.desks.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// The desk with the document, otherwise the one with the least to do that was not used for
/// the longest time. Notes the call there.
fn choose(desks: &mut [Desk], path: &Path, purpose: Purpose) -> usize {
    let has = |desk: &Desk| {
        let mut papers = desk.papers.iter();
        papers.any(|(known, of)| known == path && *of == purpose)
    };
    let next = desks.iter().map(|desk| desk.used).max().unwrap_or(0) + 1;
    let known = desks.iter().position(has);
    let free = || {
        let desks = desks.iter().enumerate();
        desks.min_by_key(|(_, desk)| (desk.calls, desk.used))
    };
    let chosen = known
        .or_else(|| free().map(|(index, _)| index))
        .unwrap_or(0);
    if let Some(desk) = desks.get_mut(chosen) {
        desk.papers
            .retain(|(known, of)| known != path || *of != purpose);
        desk.papers.push((path.to_owned(), purpose));
        if desk.papers.len() > PAPERS {
            desk.papers.remove(0);
        }
        desk.calls += 1;
        desk.used = next;
    }
    chosen
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_document_stays_on_its_desk() {
        let mut desks: Vec<Desk> = (0..DESKS).map(|_| Desk::default()).collect();
        let mut ask = |name: &str, purpose| {
            let chosen = choose(&mut desks, Path::new(name), purpose);
            desks[chosen].calls -= 1;
            chosen
        };
        let first = ask("a.pdf", Purpose::Show);
        let search = ask("a.pdf", Purpose::Search);
        assert_ne!(first, search);
        for _ in 0..5 {
            assert_eq!(ask("a.pdf", Purpose::Show), first);
            assert_eq!(ask("a.pdf", Purpose::Search), search);
        }
        let others: Vec<_> = (0..6).map(|n| ask(&n.to_string(), Purpose::Show)).collect();
        assert_eq!(ask("5", Purpose::Show), others[5]);
        assert_eq!(ask("4", Purpose::Show), others[4]);
    }

    #[test]
    fn a_busy_desk_is_left_alone() {
        let mut desks: Vec<Desk> = (0..DESKS).map(|_| Desk::default()).collect();
        let chosen: Vec<_> = (0..DESKS)
            .map(|n| choose(&mut desks, Path::new(&n.to_string()), Purpose::Show))
            .collect();
        assert_eq!(chosen, [0, 1, 2]);
        desks[1].calls = 0;
        assert_eq!(choose(&mut desks, Path::new("new"), Purpose::Show), 1);
        // Its document is worth waiting for.
        assert_eq!(choose(&mut desks, Path::new("0"), Purpose::Show), 0);
    }
}
