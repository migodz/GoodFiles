//! The window as a person or a screen reader uses it. Needs a desktop, which Windows and Wine
//! have in continuous integration too.

#![allow(
    clippy::undocumented_unsafe_blocks,
    reason = "plain calls on windows of the test"
)]

use super::super::simulate::{NAMES, Simulation};
use super::super::work::{Start, Step};
use super::*;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, PoisonError};
use windows::Win32::UI::Controls::{BST_CHECKED, BST_UNCHECKED};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyboardState, IsWindowEnabled, SetKeyboardState, VIRTUAL_KEY, VK_SPACE,
};

/// Windows of several tests would take the focus from each other.
static ALONE: Mutex<()> = Mutex::new(());

fn arguments(name: &str, language: &str) -> Arguments {
    let line = [
        "--simulate",
        name,
        "--language",
        language,
        "--theme",
        "light",
    ];
    Arguments::parse(line.map(Into::into)).unwrap()
}

/// Runs `test` with a visible window.
fn with(work: Arc<dyn Work>, name: &str, language: &str, test: impl FnOnce(&Window)) {
    opened(work, name, language, |window| {
        complete(window);
        window.state.borrow_mut().rest();
        test(window);
    });
}

/// Waits for the first page and its folder, which come in any order.
fn complete(window: &Window) {
    let (start, mut moved) = (Instant::now(), false);
    while !window.is_complete() {
        assert!(start.elapsed() < Duration::from_secs(20));
        window.turn(&mut moved);
    }
}

/// Runs `test` as soon as the window is visible, perhaps without its first page.
fn opened(work: Arc<dyn Work>, name: &str, language: &str, test: impl FnOnce(&Window)) {
    let _alone = ALONE.lock().unwrap_or_else(PoisonError::into_inner);
    unsafe { OleInitialize(None).unwrap() };
    let window = Window::open(work, &arguments(name, language), false).unwrap();
    window.show();
    window.state.borrow_mut().still = false;
    test(&window);
    let _ = unsafe { DestroyWindow(window.handle) };
    WINDOW.with(|cell| cell.take());
}

fn simulated(name: &str) -> Arc<Simulation> {
    let mut simulation = Simulation::named(name).unwrap();
    simulation.pace = Duration::from_millis(1);
    Arc::new(simulation)
}

fn until(window: &Window, arrived: impl Fn(&Screen) -> bool) {
    let (start, mut moved) = (Instant::now(), false);
    while !arrived(&window.state.borrow().model.screen) {
        assert!(start.elapsed() < Duration::from_secs(20));
        assert!(window.turn(&mut moved));
    }
}

/// Handles what is there without waiting for more.
fn settle(window: &Window) {
    let mut message = MSG::default();
    while unsafe { PeekMessageW(&mut message, None, 0, 0, PM_REMOVE) }.as_bool() {
        if message.message == WM_QUIT {
            // For the loop of the window.
            unsafe { PostQuitMessage(0) };
            return;
        }
        window.handle(&message);
    }
}

fn press(window: &Window, key: VIRTUAL_KEY) {
    for (message, flags) in [(WM_KEYDOWN, 1), (WM_KEYUP, 0xC000_0001_u32 as isize)] {
        window.handle(&MSG {
            hwnd: window.focus.get(),
            message,
            wParam: WPARAM(key.0.into()),
            lParam: LPARAM(flags),
            ..Default::default()
        });
    }
    settle(window);
}

fn hold_shift(down: bool) {
    let mut keys = [0; 256];
    unsafe {
        GetKeyboardState(&mut keys).unwrap();
        keys[usize::from(VK_SHIFT.0)] = if down { 0x80 } else { 0 };
        SetKeyboardState(&keys).unwrap();
    }
}

#[test]
fn the_keyboard_reaches_and_presses_everything() {
    with(Arc::new(Hasty::new("install")), "install", "en", |window| {
        let screen = || window.state.borrow().model.screen.clone();
        assert_eq!(window.focused(), Some(Action::Begin));
        assert!(!window.state.borrow().keyboard);
        let ring = [
            Action::License,
            Action::ChangeFolder,
            Action::DesktopShortcut,
            Action::Begin,
        ];
        for next in ring {
            press(window, VK_TAB);
            assert_eq!(window.focused(), Some(next));
        }
        assert!(window.state.borrow().keyboard);
        hold_shift(true);
        press(window, VK_TAB);
        hold_shift(false);
        assert_eq!(window.focused(), Some(Action::DesktopShortcut));

        let state = |control| unsafe { SendMessageW(control, BM_GETCHECK, None, None) }.0;
        let box_ = window.control(Action::DesktopShortcut).unwrap();
        assert_eq!(state(box_), BST_CHECKED.0 as isize);
        press(window, VK_SPACE);
        assert!(!window.state.borrow().model.desktop_shortcut);
        assert_eq!(state(box_), BST_UNCHECKED.0 as isize);

        // Enter begins from here too, and Escape cancels.
        press(window, VK_RETURN);
        assert!(matches!(screen(), Screen::Working { .. }));
        assert_eq!(window.focused(), Some(Action::Cancel));
        press(window, VK_ESCAPE);
        let mut moved = false;
        while window.turn(&mut moved) {}
        assert_eq!(window.exit_code(), Problem::Canceled.exit_code());
    });
}

#[test]
fn a_letter_with_alt_begins_and_enter_opens_at_the_end() {
    with(simulated("install"), "install", "en", |window| {
        window.handle(&MSG {
            hwnd: window.focus.get(),
            message: WM_SYSKEYDOWN,
            wParam: WPARAM(b'I'.into()),
            lParam: LPARAM(1 << 29),
            ..Default::default()
        });
        until(window, |screen| *screen == Screen::Done);
        assert_eq!(window.focused(), Some(Action::Open));
        press(window, VK_RETURN);
        let mut moved = false;
        while window.turn(&mut moved) {}
        assert_eq!(window.exit_code(), 0);
    });
}

#[test]
fn uninstalling_needs_its_own_button_and_cannot_be_closed() {
    let work = Arc::new(Hasty::new("uninstall"));
    with(work.clone(), "uninstall", "en", |window| {
        assert_eq!(window.focused(), Some(Action::Close));
        let data = window.control(Action::DeleteData).unwrap();
        window.set_focus(data);
        press(window, VK_RETURN);
        assert_eq!(window.state.borrow().model.screen, Screen::Ready);
        window.act(Action::Begin);
        window.close();
        settle(window);
        assert!(window.state.borrow().model.is_busy());
        work.1.store(true, Ordering::Relaxed);
        until(window, |screen| *screen == Screen::Done);
        assert_eq!(window.focused(), Some(Action::Close));
    });
}

#[test]
fn the_controls_tell_what_the_picture_shows() {
    for language in ["zh-CN", "en"] {
        with(simulated("install"), "install", language, |window| {
            for name in NAMES {
                let model = super::super::render::model(name, language).unwrap();
                window.change(|shown| *shown = model);
                let state = window.state.borrow();
                let places = state.layout.controls(&state.view);
                for part in PARTS {
                    let Part::Control(action) = part else {
                        continue;
                    };
                    let control = window.control(action).unwrap();
                    let shown = places.iter().any(|(at, _)| *at == action);
                    let visible = unsafe { IsWindowVisible(control) }.as_bool();
                    assert_eq!(visible, shown, "{name} {action:?}");
                    let button = state.view.buttons.iter().find(|one| one.action == action);
                    if let Some(button) = button {
                        let enabled = unsafe { IsWindowEnabled(control) }.as_bool();
                        assert_eq!(enabled, button.enabled, "{name} {action:?}");
                    }
                    let mut text = [0; 200];
                    let length = unsafe { GetWindowTextW(control, &mut text) };
                    assert!(length > 0 || !shown, "{name} {action:?}");
                }
                let title = unsafe { GetDlgItem(Some(window.handle), 1) }.unwrap();
                let mut text = [0; 200];
                let length = unsafe { GetWindowTextW(title, &mut text) } as usize;
                assert_eq!(String::from_utf16_lossy(&text[..length]), state.view.title);
            }
        });
    }
}

/// Windows would draw one around the bar, over the picture.
#[test]
fn no_control_has_a_frame_of_its_own() {
    with(Arc::new(Hasty::new("install")), "install", "en", |window| {
        window.act(Action::Begin);
        for control in &*window.controls.borrow() {
            let (mut whole, mut inside) = (RECT::default(), RECT::default());
            unsafe {
                GetWindowRect(control.handle, &mut whole).unwrap();
                GetClientRect(control.handle, &mut inside).unwrap();
            }
            let size = (whole.right - whole.left, whole.bottom - whole.top);
            assert_eq!((inside.right, inside.bottom), size, "{:?}", control.part);
        }
    });
}

#[test]
fn nothing_is_drawn_while_nothing_moves() {
    with(simulated("install"), "install", "en", |window| {
        let run = |time| {
            let start = Instant::now();
            while start.elapsed() < Duration::from_millis(time) {
                settle(window);
                if window.moves() {
                    window.frame();
                }
                std::thread::sleep(Duration::from_millis(5));
            }
        };
        run(400);
        let drawn = window.state.borrow().drawn;
        run(400);
        assert_eq!(window.state.borrow().drawn, drawn);

        // Without animations a page is there at once.
        window.state.borrow_mut().still = true;
        window.change(Model::begin);
        let state = window.state.borrow();
        assert!(!state.moves(window.now()));
        assert_eq!(state.moment(window.now(), None).entered, 1.0);
        assert!(state.leaving(window.now()).is_none());
    });
}

/// Draws until nothing moves, and gives every moment to `check`.
fn finish_moving(window: &Window, check: impl Fn(&State, f64)) {
    let (start, mut moved) = (Instant::now(), false);
    while window.moves() {
        assert!(start.elapsed() < Duration::from_secs(20));
        window.turn(&mut moved);
        check(&window.state.borrow(), window.now());
    }
}

#[test]
fn one_page_fades_into_the_next() {
    with(simulated("install"), "install", "en", |window| {
        let top = window.state.borrow().layout.folder.y;
        window.act(Action::Begin);
        // How visible the page before and the new one are.
        let pages = |state: &State, now| {
            let before = state.leaving(now).map_or(0.0, |(_, moment)| moment.entered);
            (before, state.moment(now, None).entered)
        };
        let state = window.state.borrow();
        assert_eq!(pages(&state, state.turned), (1.0, 0.0));
        assert_eq!(pages(&state, state.turned + 260.0), (0.0, 1.0));
        // Their titles are in the same place, where two at once cannot be read. Without any the
        // window would flicker.
        const STEPS: u32 = 10;
        let mut empty = 0;
        for step in 0..260 * STEPS {
            let time = f64::from(step) / f64::from(STEPS);
            let (before, after) = pages(&state, state.turned + time);
            let both = before > 0.2 && after > 0.2;
            assert!(!both, "{time} ms: {before} {after}");
            empty += u32::from(before < 0.3 && after < 0.3);
        }
        assert!(empty <= 35 * STEPS, "{} ms", empty / STEPS);
        drop(state);
        until(window, |screen| *screen == Screen::Done);
        finish_moving(window, |_, _| {});
        // The folder and the title keep their place from beginning to end.
        let state = window.state.borrow();
        assert!((state.layout.folder.y - top).abs() < 40.0);
        assert_eq!(state.top.end(), state.layout.folder.y);
    });
}

#[test]
fn the_bar_is_full_before_the_work_is_done() {
    with(simulated("install"), "install", "en", |window| {
        window.act(Action::Begin);
        let mut last = 0.0;
        let (start, mut moved) = (Instant::now(), false);
        while window.state.borrow().model.is_busy() {
            assert!(start.elapsed() < Duration::from_secs(20));
            last = window.state.borrow().progress.at(window.now());
            window.turn(&mut moved);
        }
        assert!(last > 0.9, "{last}");
        assert_eq!(window.state.borrow().model.screen, Screen::Done);
    });
}

#[test]
fn the_window_does_not_wait_for_a_slow_disk() {
    let mut simulation = Simulation::named("install").unwrap();
    simulation.delay = Duration::from_millis(600);
    opened(Arc::new(simulation), "install", "en", |window| {
        assert!(window.now() < 600.0, "{}", window.now());
        let state = window.state.borrow();
        assert_eq!(state.model.screen, Screen::Loading);
        assert_eq!(state.drawn, 1);
        drop(state);
        until(window, |screen| *screen == Screen::Ready);
        assert_eq!(window.focused(), Some(Action::Begin));
        complete(window);
        finish_moving(window, |_, _| {});
        assert_eq!(window.state.borrow().folder.end(), 1.0);
    });
}

#[test]
fn a_slow_start_shows_the_window_before_its_page() {
    let _alone = ALONE.lock().unwrap_or_else(PoisonError::into_inner);
    unsafe { OleInitialize(None).unwrap() };
    let window = Window::open(simulated("install"), &arguments("install", "en"), true).unwrap();
    let place = || {
        let mut place = RECT::default();
        unsafe { GetWindowRect(window.handle, &mut place) }.unwrap();
        place
    };
    let before = place();
    assert!(unsafe { IsWindowVisible(window.handle) }.as_bool());
    assert!(before.right > before.left);
    assert_eq!(window.state.borrow().drawn, 0);
    window.show();
    complete(&window);
    assert_eq!(place(), before);
    assert!(window.state.borrow().drawn > 0);
    assert_eq!(window.focused(), Some(Action::Begin));
    let _ = unsafe { DestroyWindow(window.handle) };
    WINDOW.with(|cell| cell.take());
}

#[test]
fn the_next_picture_is_never_further_than_one_period() {
    assert_eq!(left_of(1_000, 1_000, 160), Some(160));
    assert_eq!(left_of(1_050, 1_000, 160), Some(110));
    assert_eq!(left_of(1_050 + 160 * 9, 1_000, 160), Some(110));
    // Windows also names a moment that is still to come.
    assert_eq!(left_of(1_000, 1_030, 160), Some(30));
    assert_eq!(left_of(1_000, 1_000, 0), None);
}

fn shown_tip(window: &Window) -> Option<Hint> {
    window.state.borrow().tip.as_ref().map(|(hint, ..)| *hint)
}

/// Waits as long as a person who rests the pointer. Windows tells at any time that the real
/// pointer is elsewhere, which is not part of these tests.
fn rest_at(window: &Window, hint: Hint) {
    let (start, mut moved) = (Instant::now(), false);
    while shown_tip(window).is_none() {
        assert!(start.elapsed() < Duration::from_secs(5));
        window.point_at(Some(hint));
        window.turn(&mut moved);
    }
}

#[test]
fn a_path_that_is_cut_off_explains_itself() {
    let name = "install-long-path";
    with(simulated(name), name, "en", |window| {
        let point = {
            let state = window.state.borrow();
            let (path, text) = state.layout.shortened.as_ref().unwrap();
            assert!(text.ends_with("GoodFiles"), "{text}");
            let (x, y) = ((path.x + 5.0) * state.scale, (path.y + 5.0) * state.scale);
            LPARAM((y as isize) << 16 | x as isize)
        };
        // With the keyboard at once, and not any more at the next button.
        press(window, VK_TAB);
        assert_eq!(shown_tip(window), None);
        press(window, VK_TAB);
        assert_eq!(window.focused(), Some(Action::ChangeFolder));
        assert_eq!(shown_tip(window), Some(Hint::Path));
        press(window, VK_TAB);
        assert_eq!(shown_tip(window), None);
        // With the pointer after a moment.
        let point_at = |point| unsafe {
            SendMessageW(window.handle, WM_MOUSEMOVE, None, Some(point));
        };
        point_at(point);
        assert_eq!(shown_tip(window), None);
        assert_eq!(window.hint_at(point), Some(Hint::Path));
        rest_at(window, Hint::Path);
        assert_eq!(shown_tip(window), Some(Hint::Path));
        point_at(LPARAM(0));
        assert_eq!(shown_tip(window), None);
    });
    with(simulated("update"), "update", "en", |window| {
        assert!(window.state.borrow().layout.shortened.is_none());
    });
}

#[test]
fn a_window_that_cannot_be_closed_tells_why() {
    let work = Arc::new(Hasty::new("uninstall"));
    with(work.clone(), "uninstall", "en", |window| {
        window.act(Action::Begin);
        rest_at(window, Hint::Close);
        assert_eq!(shown_tip(window), Some(Hint::Close));
        work.1.store(true, Ordering::Relaxed);
        until(window, |screen| *screen == Screen::Done);
        assert_eq!(shown_tip(window), None);
    });
}

#[test]
fn a_double_click_presses_one_button_and_other_clicks_all_count() {
    with(simulated("uninstall"), "uninstall", "en", |window| {
        let place = |x| POINT { x, y: 300 };
        assert!(!window.is_second_click(place(300)));
        // The same page: a second click counts.
        assert!(!window.is_second_click(place(300)));
        window.act(Action::Begin);
        assert!(window.is_second_click(place(300)));
        assert!(!window.is_second_click(place(400)));
        assert!(!window.is_second_click(place(400)));
    });
}

#[test]
fn a_measurement_runs_by_itself() {
    let file = std::env::temp_dir().join(format!("gf-measure-{}.json", std::process::id()));
    let mut line = arguments("install", "en");
    line.test.measure = Some(file.clone());
    let _alone = ALONE.lock().unwrap_or_else(PoisonError::into_inner);
    unsafe { OleInitialize(None).unwrap() };
    let window = Window::open(simulated("install"), &line, false).unwrap();
    window.show();
    window.run();
    WINDOW.with(|cell| cell.take());
    let written = std::fs::read_to_string(&file).unwrap();
    std::fs::remove_file(&file).unwrap();
    let written: serde_json::Value = serde_json::from_str(&written).unwrap();
    assert!(written["startToFirstFrameMs"].as_f64().unwrap() > 0.0);
    assert!(written["startToFirstPageMs"].as_f64().unwrap() > 0.0);
    let steps = written["start"].as_array().unwrap();
    for step in ["window", "fonts", "direct2d", "controls", "picture"] {
        let found = steps.iter().find(|one| one["step"] == step);
        assert!(found.unwrap()["ms"].as_f64().unwrap() > 0.0, "{step}");
    }
    assert!(written["turns"]["intervalMs"]["count"].as_u64().unwrap() > 0);
}

/// Reports without a pause, as when copying many small files, until the test ends or cancels it.
/// So the work takes as long as the test needs, however slow the computer is.
struct Hasty(Simulation, AtomicBool);

impl Hasty {
    fn new(name: &str) -> Self {
        Self(Simulation::named(name).unwrap(), AtomicBool::new(false))
    }

    fn report(&self, step: Step, progress: &Progress) -> std::result::Result<(), Problem> {
        while !self.1.load(Ordering::Relaxed) {
            if progress.canceled() {
                return Err(Problem::Canceled);
            }
            progress.report(step, Some(0.5));
        }
        Ok(())
    }
}

impl Work for Hasty {
    fn uninstalls(&self) -> bool {
        self.0.uninstalls()
    }

    fn start(&self) -> std::result::Result<Start, Problem> {
        self.0.start()
    }

    fn folder_in(&self, chosen: &std::path::Path) -> std::path::PathBuf {
        chosen.to_owned()
    }

    fn install(&self, _: &Choice, progress: &Progress) -> std::result::Result<(), Problem> {
        self.report(Step::Files, progress)
    }

    fn uninstall(&self, _: bool, progress: &Progress) -> std::result::Result<(), Problem> {
        self.report(Step::Remove, progress)
    }

    fn open(&self) -> std::io::Result<()> {
        Ok(())
    }
}

#[test]
fn many_reports_do_not_stop_the_picture() {
    let work = Arc::new(Hasty::new("install"));
    with(work.clone(), "install", "en", |window| {
        window.act(Action::Begin);
        let start = Instant::now();
        let mut moved = false;
        while window.state.borrow().moves(window.now()) {
            assert!(start.elapsed() < Duration::from_secs(5));
            window.turn(&mut moved);
        }
        let state = window.state.borrow();
        assert!(state.drawn > 3);
        assert_eq!(state.progress.at(window.now()), 0.5);
        work.1.store(true, Ordering::Relaxed);
    });
}

#[test]
fn the_window_fits_on_small_screens() {
    assert_eq!(fitting(1.5, 1920, 1032), 1.5);
    // 1366 x 768 at 200%, less the taskbar.
    let (width, height) = pixels(fitting(2.0, 1366, 672));
    assert!(width <= 1366 && height <= 672);
    assert!(height > 600);
}
