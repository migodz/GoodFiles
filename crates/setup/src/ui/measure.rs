//! `--measure`: how long the window takes to appear and how even its pictures come, as proof for
//! docs/architecture/performance.md. The simulation begins and ends by itself.

use serde_json::{Value, json};
use std::path::PathBuf;
use std::sync::{Mutex, PoisonError};
use windows::Win32::Foundation::{FILETIME, HWND};
use windows::Win32::Graphics::Gdi::{GetDC, GetDeviceCaps, ReleaseDC, VREFRESH};
use windows::Win32::System::SystemInformation::GetSystemTimePreciseAsFileTime;
use windows::Win32::System::Threading::{GetCurrentProcess, GetProcessTimes};

/// An animation of a page is over by then.
const TURN: f64 = 400.0;

/// What the start of the window consists of, with the time when each step was over.
static STEPS: Mutex<Vec<(&str, f64)>> = Mutex::new(Vec::new());

/// `step` of the start is over, on any thread.
pub fn reached(step: &'static str) {
    let now = since_start();
    let mut steps = STEPS.lock().unwrap_or_else(PoisonError::into_inner);
    if steps.iter().all(|(known, _)| *known != step) {
        steps.push((step, now));
    }
}

pub struct Measure {
    file: PathBuf,
    /// Milliseconds since the start of the process.
    first_frame: f64,
    first_page: Option<f64>,
    /// End of the picture before, while something moves.
    last: Option<f64>,
    pictures: Vec<Picture>,
}

struct Picture {
    /// While one page follows another, not only the progress.
    turns: bool,
    drawing: f64,
    /// For Windows to show it.
    waiting: f64,
    /// Since the picture before.
    interval: Option<f64>,
}

impl Measure {
    pub fn new(file: PathBuf) -> Self {
        Self {
            file,
            first_frame: 0.0,
            first_page: None,
            last: None,
            pictures: Vec::new(),
        }
    }

    /// The window is on the screen, or its first page is.
    pub fn shown(&mut self, page: bool) {
        let now = since_start();
        if self.first_frame == 0.0 {
            self.first_frame = now;
        }
        if page && self.first_page.is_none() {
            self.first_page = Some(now);
        }
    }

    pub fn picture(&mut self, turned: f64, start: f64, drawn: f64, end: f64) {
        self.pictures.push(Picture {
            turns: start - turned < TURN,
            drawing: drawn - start,
            waiting: end - drawn,
            interval: self.last.map(|last| end - last),
        });
        self.last = Some(end);
    }

    /// Nothing moves any more, so the next picture may come at any time.
    pub fn pause(&mut self) {
        self.last = None;
    }

    pub fn write(&self, window: HWND, scale: f32) -> std::io::Result<()> {
        // SAFETY: plain calls; the context is given back.
        let refresh = unsafe {
            let screen = GetDC(Some(window));
            let refresh = GetDeviceCaps(Some(screen), VREFRESH);
            ReleaseDC(Some(window), screen);
            refresh
        };
        let steps = STEPS.lock().unwrap_or_else(PoisonError::into_inner);
        let steps: Vec<_> = steps
            .iter()
            .map(|(step, at)| json!({ "step": step, "ms": round(*at) }))
            .collect();
        let result = json!({
            "optimized": !cfg!(debug_assertions),
            "scale": scale,
            "refreshHz": refresh,
            "startToFirstFrameMs": round(self.first_frame),
            "startToFirstPageMs": self.first_page.map(round),
            "start": steps,
            "slow": self.pictures.iter().enumerate().filter(|(_, p)| p.interval.is_some_and(|i| i > 20.0)).map(|(n, p)| json!([n, p.turns, round(p.interval.unwrap_or_default()), round(p.drawing), round(p.waiting)])).collect::<Vec<_>>(),
            "turns": self.summary(|picture| picture.turns),
            "progress": self.summary(|picture| !picture.turns),
        });
        std::fs::write(&self.file, format!("{result:#}\n"))
    }

    fn summary(&self, concerned: impl Fn(&Picture) -> bool) -> Value {
        let of = |value: fn(&Picture) -> Option<f64>| {
            let pictures = self.pictures.iter().filter(|picture| concerned(picture));
            let mut values: Vec<_> = pictures.filter_map(value).collect();
            values.sort_by(f64::total_cmp);
            let at = |part: f64| {
                let index = (values.len().saturating_sub(1)) as f64 * part;
                values.get(index.ceil() as usize).copied().map(round)
            };
            json!({ "count": values.len(), "p50": at(0.5), "p95": at(0.95), "p99": at(0.99), "max": at(1.0) })
        };
        json!({
            "intervalMs": of(|picture| picture.interval),
            "drawingMs": of(|picture| Some(picture.drawing)),
            "waitingMs": of(|picture| Some(picture.waiting)),
        })
    }
}

fn round(milliseconds: f64) -> f64 {
    (milliseconds * 100.0).round() / 100.0
}

fn since_start() -> f64 {
    let number =
        |time: FILETIME| (u64::from(time.dwHighDateTime) << 32) | u64::from(time.dwLowDateTime);
    let (mut start, mut a, mut b, mut c) = Default::default();
    // SAFETY: the values live until the calls return.
    let now = unsafe {
        let _ = GetProcessTimes(GetCurrentProcess(), &mut start, &mut a, &mut b, &mut c);
        GetSystemTimePreciseAsFileTime()
    };
    // In units of 100 nanoseconds.
    number(now).saturating_sub(number(start)) as f64 / 10_000.0
}
