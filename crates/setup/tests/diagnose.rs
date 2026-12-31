//! Temporary.
#![cfg(windows)]
#![allow(
    clippy::all,
    clippy::undocumented_unsafe_blocks,
    clippy::unwrap_used,
    clippy::panic,
    unused
)]
use std::ffi::c_void;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::w;

#[link(name = "ntdll", kind = "raw-dylib")]
unsafe extern "system" {
    fn NtSetSystemInformation(class: u32, data: *mut c_void, length: u32) -> i32;
    fn RtlAdjustPrivilege(which: u32, enable: u8, thread: u8, was: *mut u8) -> i32;
    fn NtQueryTimerResolution(a: *mut u32, b: *mut u32, c: *mut u32) -> i32;
}
#[link(name = "winmm", kind = "raw-dylib")]
unsafe extern "system" {
    fn timeBeginPeriod(period: u32) -> u32;
    fn timeEndPeriod(period: u32) -> u32;
}

macro_rules! say { ($($all:tt)*) => { let _ = writeln!(std::io::stderr(), $($all)*); } }

fn purge() {
    unsafe {
        let mut was = 0;
        let a = RtlAdjustPrivilege(13, 1, 0, &mut was);
        let b = RtlAdjustPrivilege(5, 1, 0, &mut was);
        let codes: Vec<i32> = [2u32, 3, 4]
            .iter()
            .map(|command| {
                let mut command = *command;
                NtSetSystemInformation(80, (&raw mut command).cast(), 4)
            })
            .collect();
        say!("DIAG purge {a:x} {b:x} {codes:x?}");
    }
    std::thread::sleep(Duration::from_secs(3));
}

fn sum(name: &str, mut values: Vec<f64>) {
    values.sort_by(f64::total_cmp);
    let at = |part: f64| values[((values.len() - 1) as f64 * part).ceil() as usize];
    say!(
        "DIAG {name}: n {} p10 {:.2} p50 {:.2} p75 {:.2} p90 {:.2} p95 {:.2} max {:.2}",
        values.len(),
        at(0.1),
        at(0.5),
        at(0.75),
        at(0.9),
        at(0.95),
        at(1.0)
    );
}

unsafe extern "system" fn procedure(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    unsafe { DefWindowProcW(h, m, w, l) }
}

fn timing() -> DWM_TIMING_INFO {
    let mut info = DWM_TIMING_INFO {
        cbSize: size_of::<DWM_TIMING_INFO>() as u32,
        ..Default::default()
    };
    unsafe {
        if let Err(e) = DwmGetCompositionTimingInfo(HWND::default(), &mut info) {
            say!("DIAG timing {e}");
        }
    }
    info
}

fn frames(name: &str, window: Option<HWND>, busy: f64, flush: bool) {
    let before = timing();
    let begin = Instant::now();
    let mut last = Instant::now();
    let (mut intervals, mut waits) = (Vec::new(), Vec::new());
    for index in 0..150u32 {
        unsafe {
            let mut message = MSG::default();
            while PeekMessageW(&mut message, None, 0, 0, PM_REMOVE).as_bool() {
                DispatchMessageW(&message);
            }
            if let Some(window) = window {
                let dc = GetDC(Some(window));
                let brush = CreateSolidBrush(COLORREF(index * 0x010101 & 0xffffff));
                FillRect(
                    dc,
                    &RECT {
                        left: 0,
                        top: 0,
                        right: 520,
                        bottom: 500,
                    },
                    brush,
                );
                let _ = DeleteObject(brush.into());
                ReleaseDC(Some(window), dc);
                if flush {
                    let _ = GdiFlush();
                }
            }
            let since = Instant::now();
            while since.elapsed().as_secs_f64() * 1000.0 < busy {}
            let since = Instant::now();
            let _ = DwmFlush();
            waits.push(since.elapsed().as_secs_f64() * 1000.0);
        }
        intervals.push(last.elapsed().as_secs_f64() * 1000.0);
        last = Instant::now();
    }
    let total = begin.elapsed().as_secs_f64() * 1000.0;
    let after = timing();
    say!(
        "DIAG {name}: total {total:.0} ms, refreshes {}, dwm frames {}, period {}",
        { after.cRefresh } - { before.cRefresh },
        { after.cFrame } - { before.cFrame },
        { after.qpcRefreshPeriod }
    );
    sum(&format!("{name} interval"), intervals);
    sum(&format!("{name} wait"), waits);
}

#[test]
fn diagnose() {
    let target = std::env::temp_dir().join("diag-target");
    let status = Command::new(env!("CARGO"))
        .args([
            "build",
            "--release",
            "--features",
            "simulate",
            "-p",
            "gf-setup",
            "--bins",
            "--locked",
            "--target-dir",
        ])
        .arg(&target)
        .status()
        .unwrap();
    assert!(status.success());
    let program = target.join("release/goodfiles-setup.exe");
    let folder = std::env::temp_dir().join("diag");
    std::fs::create_dir_all(&folder).unwrap();
    for (round, cold) in [
        (0, true),
        (1, false),
        (2, false),
        (3, true),
        (4, false),
        (5, true),
        (6, false),
        (7, true),
    ] {
        let copy = folder.join(format!("setup-{round}.exe"));
        std::fs::copy(&program, &copy).unwrap();
        if cold {
            purge();
        }
        let file = folder.join(format!("{round}.json"));
        let started = Instant::now();
        let mut child = Command::new(&copy)
            .args(["--simulate", "install", "--measure"])
            .arg(&file)
            .spawn()
            .unwrap();
        let spawned = started.elapsed().as_millis();
        let status = child.wait().unwrap();
        let text = std::fs::read_to_string(&file).unwrap_or_default();
        let text: String = text.split_whitespace().collect();
        say!("DIAG run {round} cold {cold} spawn {spawned} {status}: {text}");
    }
    unsafe {
        let (mut a, mut b, mut c) = (0, 0, 0);
        NtQueryTimerResolution(&mut a, &mut b, &mut c);
        say!("DIAG timer {a} {b} {c}");
        frames("nothing", None, 0.0, false);
        let class = w!("diag");
        RegisterClassExW(&WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(procedure),
            lpszClassName: class,
            ..Default::default()
        });
        let window = CreateWindowExW(
            WS_EX_TOPMOST,
            class,
            None,
            WS_OVERLAPPEDWINDOW | WS_VISIBLE,
            100,
            50,
            540,
            540,
            None,
            None,
            None,
            None,
        )
        .unwrap();
        frames("still window", None, 0.0, false);
        frames("fill", Some(window), 0.0, false);
        frames("fill+flush", Some(window), 0.0, true);
        frames("fill+4ms", Some(window), 4.0, false);
        frames("fill+8ms", Some(window), 8.0, false);
        frames("4ms only", None, 4.0, false);
        timeBeginPeriod(1);
        NtQueryTimerResolution(&mut a, &mut b, &mut c);
        say!("DIAG timer {a} {b} {c}");
        frames("nothing, 1 ms", None, 0.0, false);
        frames("fill, 1 ms", Some(window), 0.0, false);
        frames("fill+4ms, 1 ms", Some(window), 4.0, false);
        timeEndPeriod(1);
        let _ = DestroyWindow(window);
    }
}
