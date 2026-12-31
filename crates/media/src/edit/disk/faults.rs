//! Places at which tests let saving fail or stop. In the application they do nothing.

#[cfg(test)]
use std::cell::RefCell;
use std::io;

/// In the order in which a picture that is edited for the first time is saved.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    KeepOriginal,
    FlushOriginal,
    /// The original is noted.
    Record,
    Write,
    Flush,
    /// Whether the file is still the one that was read.
    Check,
    Exchange,
    /// The exchange is noted.
    Finish,
    /// Only for copies.
    Place,
}

#[cfg(not(test))]
#[inline]
pub fn reach(_: Step) -> io::Result<()> {
    Ok(())
}

#[cfg(test)]
type Fault = Box<dyn FnMut() -> io::Result<()>>;

#[cfg(test)]
thread_local! {
    static PLAN: RefCell<Option<(Step, Fault)>> = const { RefCell::new(None) };
}

#[cfg(test)]
pub fn reach(step: Step) -> io::Result<()> {
    // Another process that a test has started ends here, as if the power failed.
    if std::env::var("GF_TEST_STOP_AT").is_ok_and(|name| name == format!("{step:?}")) {
        if cfg!(windows) {
            // Without a report about the crash, which would take seconds and keep files open.
            std::process::exit(3);
        }
        std::process::abort();
    }
    let fault = PLAN.take();
    let Some((at, mut fault)) = fault else {
        return Ok(());
    };
    let result = if at == step { fault() } else { Ok(()) };
    PLAN.set(Some((at, fault)));
    result
}

/// On this thread, until `work` returns.
#[cfg(test)]
pub fn run_at<T>(
    step: Step,
    fault: impl FnMut() -> io::Result<()> + 'static,
    work: impl FnOnce() -> T,
) -> T {
    PLAN.set(Some((step, Box::new(fault))));
    let result = work();
    PLAN.set(None);
    result
}

#[cfg(test)]
pub fn fail_at<T>(step: Step, kind: io::ErrorKind, work: impl FnOnce() -> T) -> T {
    run_at(step, move || Err(kind.into()), work)
}
