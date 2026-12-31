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

/// The times at which the desktop really changed.
fn presents(
    stop: std::sync::Arc<std::sync::atomic::AtomicBool>,
) -> windows::core::Result<Vec<i64>> {
    use windows::Win32::Graphics::Direct3D::*;
    use windows::Win32::Graphics::Direct3D11::*;
    use windows::Win32::Graphics::Dxgi::*;
    use windows::core::Interface;
    unsafe {
        let factory: IDXGIFactory1 = CreateDXGIFactory1()?;
        let mut found = None;
        for a in 0..8 {
            let Ok(adapter) = factory.EnumAdapters1(a) else {
                break;
            };
            say!(
                "DIAG adapter {a} {}",
                String::from_utf16_lossy(&adapter.GetDesc1()?.Description).trim_end_matches('\0')
            );
            if let Ok(output) = adapter.EnumOutputs(0) {
                found = Some((adapter, output));
                break;
            }
        }
        let (adapter, output) = found.ok_or(windows::core::Error::from(DXGI_ERROR_NOT_FOUND))?;
        let mut device = None;
        D3D11CreateDevice(
            &adapter,
            D3D_DRIVER_TYPE_UNKNOWN,
            HMODULE::default(),
            D3D11_CREATE_DEVICE_BGRA_SUPPORT,
            None,
            D3D11_SDK_VERSION,
            Some(&mut device),
            None,
            None,
        )?;
        let device = device.unwrap();
        let output: IDXGIOutput1 = output.cast()?;
        let duplicate = output.DuplicateOutput(&device)?;
        let mut times = Vec::new();
        while !stop.load(std::sync::atomic::Ordering::Relaxed) {
            let mut info = DXGI_OUTDUPL_FRAME_INFO::default();
            let mut resource = None;
            if duplicate
                .AcquireNextFrame(50, &mut info, &mut resource)
                .is_ok()
            {
                if info.LastPresentTime != 0 {
                    times.push(info.LastPresentTime);
                    if info.AccumulatedFrames > 1 {
                        for _ in 1..info.AccumulatedFrames {
                            times.push(info.LastPresentTime);
                        }
                    }
                }
                let _ = duplicate.ReleaseFrame();
            }
        }
        Ok(times)
    }
}

fn until_next() -> Duration {
    let info = timing();
    let now = Instant::now();
    let mut count = 0;
    unsafe {
        let _ = windows::Win32::System::Performance::QueryPerformanceCounter(&mut count);
    }
    let period = { info.qpcRefreshPeriod } as i64;
    let left = period - (count - { info.qpcVBlank } as i64).rem_euclid(period);
    let _ = now;
    Duration::from_nanos(left as u64 * 100)
}

fn compare(window: HWND, busy: f64, timer: bool) {
    let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let thread = {
        let stop = stop.clone();
        std::thread::spawn(move || presents(stop))
    };
    std::thread::sleep(Duration::from_millis(800));
    let mut intervals = Vec::new();
    let mut last = Instant::now();
    let begin = Instant::now();
    for index in 0..200u32 {
        unsafe {
            let since = Instant::now();
            while since.elapsed().as_secs_f64() * 1000.0 < busy {}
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
            let _ = GdiFlush();
            if timer {
                std::thread::sleep(until_next());
            } else {
                let _ = DwmFlush();
            }
        }
        intervals.push(last.elapsed().as_secs_f64() * 1000.0);
        last = Instant::now();
    }
    let total = begin.elapsed().as_millis();
    stop.store(true, std::sync::atomic::Ordering::Relaxed);
    let name = format!("busy {busy} timer {timer} ({total} ms)");
    sum(&format!("{name} loop"), intervals);
    match thread.join().unwrap() {
        Ok(times) if times.len() > 1 => sum(
            &format!("{name} SCREEN"),
            times
                .windows(2)
                .map(|p| (p[1] - p[0]) as f64 / 10_000.0)
                .collect(),
        ),
        other => {
            say!("DIAG {name} screen: {other:?}");
        }
    }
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
        let text = text
            .split("\"slow\"")
            .map(|part| part.split_once("],\"start").map_or(part, |(_, rest)| rest))
            .collect::<String>();
        say!("DIAG run {round} cold {cold} spawn {spawned} {status}: {text}");
    }
    unsafe {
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
        let info = timing();
        say!(
            "DIAG timing vblank {} period {} rate {}/{}",
            { info.qpcVBlank },
            { info.qpcRefreshPeriod },
            { info.rateRefresh.uiNumerator },
            { info.rateRefresh.uiDenominator }
        );
        for _ in 0..2 {
            for busy in [2.0, 5.0, 8.0] {
                for timer in [false, true] {
                    compare(window, busy, timer);
                }
            }
        }
        let _ = DestroyWindow(window);
    }
}
