use crate::extension::CLASS;
use gf_contracts::shell::{
    DriveRemoval, GetMenu, InvokeMenu, InvokeVerb, MenuCommand, MenuParams, RemovalPhase,
    ShellMenu, ShellVerb, ShowMenu, ShowSystemMenu, SystemMenuClosed,
};
use gf_contracts::{ErrorCode, ItemRef};
use gf_runtime::{Builder, Context, EventData, Result, Runtime, Sink, WindowId, WindowTask};
use gf_shell::Menus;
use gf_worker::{Profile, Workers};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::System::Registry::{
    HKEY_CURRENT_USER, REG_SZ, RegDeleteTreeW, RegSetKeyValueW,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{VIRTUAL_KEY, VK_DOWN, VK_ESCAPE, VK_RETURN};
use windows::Win32::UI::WindowsAndMessaging::{
    FindWindowExW, IsWindowVisible, PostMessageW, WM_KEYDOWN,
};
use windows::core::{HSTRING, w};

const TYPE: &str = "gfmenutest";
const CLASSES: &str = "Software\\Classes";

type Test = (&'static str, fn(&Place));

/// Wine lacks some parts of the shell.
pub fn on_wine() -> bool {
    Path::new("C:\\windows\\system32\\winecfg.exe").exists()
}

pub fn all() {
    if !on_wine() && std::env::var_os("CI").is_none() {
        println!("skipped: these tests register an extension for the current user");
        return;
    }
    let _registered = Registered::new();
    let tests: [Test; 9] = [
        (
            "entries_of_an_extension_arrive",
            entries_of_an_extension_arrive,
        ),
        (
            "a_command_runs_where_its_file_is",
            a_command_runs_where_its_file_is,
        ),
        (
            "a_menu_survives_the_end_of_its_process",
            a_menu_survives_the_end_of_its_process,
        ),
        ("a_crash_costs_one_menu", a_crash_costs_one_menu),
        (
            "a_new_request_ends_one_that_hangs",
            a_new_request_ends_one_that_hangs,
        ),
        (
            "a_command_lasts_until_its_window_closes",
            a_command_lasts_until_its_window_closes,
        ),
        (
            "the_complete_menu_answers_with_the_choice",
            the_complete_menu_answers_with_the_choice,
        ),
        (
            "a_second_complete_menu_closes_the_first",
            a_second_complete_menu_closes_the_first,
        ),
        ("other_menus_have_answers_too", other_menus_have_answers_too),
    ];
    let wanted = std::env::args()
        .skip(1)
        .find(|argument| !argument.starts_with('-'));
    for (name, test) in tests {
        if wanted
            .as_ref()
            .is_none_or(|wanted| name.contains(wanted.as_str()))
        {
            let start = Instant::now();
            test(&Place::new());
            println!("test {name} ... ok ({} ms)", start.elapsed().as_millis());
        }
    }
}

struct Registered;

impl Registered {
    fn new() -> Self {
        let class = "GoodFiles.MenuTest";
        set(&format!("{CLASSES}\\.{TYPE}"), class);
        let handler = format!("{CLASSES}\\{class}\\shellex\\ContextMenuHandlers\\Test");
        set(&handler, &format!("{{{CLASS:?}}}"));
        // Windows looks for a library before it asks for the class.
        let id = format!("{CLASSES}\\CLSID\\{{{CLASS:?}}}");
        set(&id, "GoodFiles menu test");
        set(&format!("{id}\\InprocServer32"), "gf-menu-test.dll");
        Self
    }
}

impl Drop for Registered {
    fn drop(&mut self) {
        for key in [
            format!(".{TYPE}"),
            "GoodFiles.MenuTest".into(),
            format!("CLSID\\{{{CLASS:?}}}"),
        ] {
            let key = HSTRING::from(format!("{CLASSES}\\{key}"));
            // SAFETY: the text lives until the call returns.
            let _ = unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, &key) };
        }
    }
}

fn set(key: &str, text: &str) {
    let (key, text) = (HSTRING::from(key), HSTRING::from(text));
    // SAFETY: the texts live until the call returns, and the length includes the end mark.
    unsafe {
        let size = (text.len() as u32 + 1) * 2;
        RegSetKeyValueW(
            HKEY_CURRENT_USER,
            &key,
            None,
            REG_SZ.0,
            Some(text.as_ptr().cast()),
            size,
        )
    }
    .ok()
    .unwrap();
}

/// A folder and an application with menus and nothing else.
struct Place {
    folder: PathBuf,
    runtime: Runtime,
}

struct Window;

impl Sink for Window {
    fn event(&self, _: Option<WindowId>, _: &'static str, _: EventData) {}
    fn frame(&self, _: WindowId, _: Vec<u8>) {}
    fn run(&self, _: WindowId, task: WindowTask) {
        task(0);
    }
}

impl Place {
    fn new() -> Self {
        Self::idle_for(Duration::from_secs(30))
    }

    fn idle_for(idle: Duration) -> Self {
        let folder = std::env::temp_dir().join(format!("gf-menus-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let workers = Workers::new(Profile::Extensions, 2)
            .idle_for(idle)
            .program(std::env::current_exe().unwrap());
        let runtime = Builder::new()
            .module(Menus::with(workers))
            .build(Arc::new(Window));
        Self { folder, runtime }
    }

    fn file(&self, name: &str) -> PathBuf {
        let file = self.folder.join(format!("{name}.{TYPE}"));
        std::fs::write(&file, "x").unwrap();
        file
    }

    fn window(&self, number: u32) -> Context {
        self.runtime.context().for_window(WindowId(number))
    }

    fn menu(&self, files: &[PathBuf]) -> Result<ShellMenu> {
        self.window(1).call::<GetMenu>(MenuParams {
            items: files.iter().map(|file| item(file)).collect(),
            folder: Some(self.folder.to_string_lossy().into()),
        })
    }

    fn show(&self, file: &Path) -> Result<SystemMenuClosed> {
        self.window(1).call::<ShowMenu>(ShowSystemMenu {
            items: vec![item(file)],
            folder: None,
            x: 100.0,
            y: 100.0,
        })
    }

    fn run(&self, menu: &ShellMenu, label: &str) -> Result<()> {
        let verb = find(&menu.verbs, label).id;
        let menu = menu.menu;
        self.window(1)
            .call::<InvokeMenu>(InvokeVerb { menu, verb })
            .map(drop)
    }
}

impl Drop for Place {
    fn drop(&mut self) {
        self.runtime.stop();
        let _ = std::fs::remove_dir_all(&self.folder);
    }
}

fn item(path: &Path) -> ItemRef {
    let path = path.to_string_lossy().into_owned();
    ItemRef::Path { path }
}

fn find<'a>(verbs: &'a [ShellVerb], label: &str) -> &'a ShellVerb {
    let all = verbs
        .iter()
        .chain(verbs.iter().flat_map(|verb| &verb.children));
    let mut all = all.filter(|verb| verb.label == label);
    all.next()
        .unwrap_or_else(|| panic!("{label} is not in {verbs:#?}"))
}

fn entries_of_an_extension_arrive(place: &Place) {
    let menu = place.menu(&[place.file("菜单")]).unwrap();
    let verbs = &menu.verbs;
    let run = find(verbs, "运行测试...");
    assert!(run.enabled && run.children.is_empty());
    for label in ["运行测试...", "自绘的条目"] {
        let icon = find(verbs, label).icon.as_deref().unwrap();
        assert!(
            icon.starts_with("data:image/png;base64,"),
            "{label}: {icon}"
        );
    }
    let group = find(verbs, "测试 & 分组");
    let children: Vec<_> = group
        .children
        .iter()
        .map(|it| (&*it.label, it.enabled))
        .collect();
    assert_eq!(children, [("稍后加入", true), ("不可用", false)]);
    // The interface has this one, whoever adds it.
    assert!(!verbs.iter().any(|verb| verb.label == "复制路径"));
    let mut numbers: Vec<_> = verbs.iter().map(|verb| verb.id).collect();
    numbers.sort_unstable();
    numbers.dedup();
    assert_eq!(numbers.len(), verbs.len());
}

fn a_command_runs_where_its_file_is(place: &Place) {
    let file = place.file("运行");
    let menu = place.menu(std::slice::from_ref(&file)).unwrap();
    place.run(&menu, "稍后加入").unwrap();
    let mark = std::fs::read_to_string(file.with_extension("ran")).unwrap();
    assert_eq!(mark, format!("3 {}", place.folder.display()));
    let off = find(&menu.verbs, "不可用").id;
    let refused = place.window(1).call::<InvokeMenu>(InvokeVerb {
        menu: menu.menu,
        verb: off,
    });
    assert_eq!(refused.unwrap_err().code, ErrorCode::NotFound);

    // An error of the extension arrives.
    let menu = place.menu(&[place.file("refuse")]).unwrap();
    assert!(place.run(&menu, "运行测试...").is_err());
    // A menu that is not there any more does nothing.
    let next = place.menu(&[file]).unwrap();
    assert_ne!(next.menu, menu.menu);
    assert_eq!(
        place.run(&menu, "运行测试...").unwrap_err().code,
        ErrorCode::NotFound
    );
}

fn a_menu_survives_the_end_of_its_process(_: &Place) {
    let place = Place::idle_for(Duration::from_millis(200));
    let file = place.file("later");
    let menu = place.menu(std::slice::from_ref(&file)).unwrap();
    std::thread::sleep(Duration::from_millis(1000));
    place.run(&menu, "稍后加入").unwrap();
    assert!(file.with_extension("ran").exists());

    // The same when a drive goes, which extensions must not keep in use.
    std::fs::remove_file(file.with_extension("ran")).unwrap();
    let place = Place::new();
    let file = place.file("later");
    let menu = place.menu(std::slice::from_ref(&file)).unwrap();
    place.runtime.context().emit(DriveRemoval {
        path: "E:\\".into(),
        phase: RemovalPhase::Requested,
    });
    place.run(&menu, "稍后加入").unwrap();
    assert!(file.with_extension("ran").exists());
}

fn a_crash_costs_one_menu(place: &Place) {
    let good = place.file("good");
    place.menu(std::slice::from_ref(&good)).unwrap();
    let error = place.menu(&[place.file("crash")]).unwrap_err();
    assert_eq!(error.code, ErrorCode::Internal);
    let menu = place.menu(&[good]).unwrap();
    find(&menu.verbs, "运行测试...");
}

fn a_new_request_ends_one_that_hangs(place: &Place) {
    let (hang, good) = (place.file("hang"), place.file("good"));
    let start = Instant::now();
    std::thread::scope(|threads| {
        let waiting = threads.spawn(|| place.menu(&[hang]));
        std::thread::sleep(Duration::from_millis(1500));
        place.menu(&[good]).unwrap();
        let ended = waiting.join().unwrap().unwrap_err();
        assert_eq!(ended.code, ErrorCode::Cancelled);
    });
    assert!(start.elapsed() < Duration::from_secs(15));
}

fn a_command_lasts_until_its_window_closes(place: &Place) {
    let menu = place.menu(&[place.file("window")]).unwrap();
    let start = Instant::now();
    place.run(&menu, "运行测试...").unwrap();
    assert!(
        start.elapsed() >= Duration::from_millis(1400),
        "{:?}",
        start.elapsed()
    );
}

fn the_complete_menu_answers_with_the_choice(place: &Place) {
    let file = place.file("complete");
    let show = |file: &Path, keys: &[VIRTUAL_KEY]| {
        std::thread::scope(|threads| {
            let shown = threads.spawn(|| place.show(file));
            let menu = popup(|window| window.is_some()).unwrap();
            for key in keys {
                // SAFETY: a plain call. The message goes to the menu alone and not through the
                // keyboard.
                unsafe { PostMessageW(Some(menu.0), WM_KEYDOWN, WPARAM(key.0.into()), LPARAM(0)) }
                    .unwrap();
            }
            shown.join().unwrap()
        })
    };
    assert_eq!(show(&file, &[VK_ESCAPE]).unwrap().command, None);
    // The first entry of Windows is ours to carry out.
    let plain = place.folder.join("a.txt");
    std::fs::write(&plain, "x").unwrap();
    let chosen = show(&plain, &[VK_DOWN, VK_RETURN]).unwrap().command;
    assert_eq!(chosen, Some(MenuCommand::Open));
    // There, the menu consists of the extension.
    if on_wine() {
        assert_eq!(show(&file, &[VK_DOWN, VK_RETURN]).unwrap().command, None);
        let start = Instant::now();
        while !file.with_extension("ran").exists() {
            assert!(start.elapsed() < Duration::from_secs(10));
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}

fn a_second_complete_menu_closes_the_first(place: &Place) {
    let file = place.file("twice");
    std::thread::scope(|threads| {
        let first = threads.spawn(|| place.show(&file));
        let before = popup(|window| window.is_some());
        let second = threads.spawn(|| place.show(&file));
        let cancelled = first.join().unwrap().unwrap_err();
        assert_eq!(cancelled.code, ErrorCode::Cancelled);
        popup(|window| window.is_some() && window != before);
        // Closing the window of the application closes its menu.
        place.runtime.window_closed(WindowId(1));
        assert_eq!(
            second.join().unwrap().unwrap_err().code,
            ErrorCode::Cancelled
        );
        popup(|window| window.is_none());
    });
}

/// A menu on the screen.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Popup(HWND);
// SAFETY: only a number for other calls.
unsafe impl Send for Popup {}

/// Waits until the visible menu is as wanted.
fn popup(wanted: impl Fn(Option<Popup>) -> bool) -> Option<Popup> {
    let start = Instant::now();
    loop {
        let mut found = None;
        // SAFETY: plain calls.
        unsafe {
            let mut window = HWND::default();
            while let Ok(next) = FindWindowExW(None, Some(window), w!("#32768"), None) {
                if IsWindowVisible(next).as_bool() {
                    found = Some(Popup(next));
                }
                window = next;
            }
        }
        if wanted(found) {
            return found;
        }
        assert!(start.elapsed() < Duration::from_secs(15), "{found:?}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn other_menus_have_answers_too(place: &Place) {
    let file = place.file("a");
    // The folder itself.
    place.menu(&[]).unwrap();
    // Items of several folders.
    let inside = place.folder.join("内");
    std::fs::create_dir_all(&inside).unwrap();
    let ask = |items: Vec<ItemRef>, folder| {
        place
            .window(1)
            .call::<GetMenu>(MenuParams { items, folder })
    };
    ask(
        vec![item(&file), item(&inside), item(Path::new("C:\\windows"))],
        None,
    )
    .unwrap();
    ask(vec![item(Path::new("C:\\"))], None).unwrap();
    // A path that Windows does not take as text.
    let deep = inside.join("长".repeat(100)).join("长".repeat(100));
    let verbatim = PathBuf::from(format!("\\\\?\\{}", deep.display()));
    std::fs::create_dir_all(&verbatim).unwrap();
    let long = deep.join(format!("{}.{TYPE}", "很长".repeat(40)));
    std::fs::write(verbatim.join(long.file_name().unwrap()), "x").unwrap();
    let found = ask(vec![item(&long)], None);
    // Wine cannot look it up.
    assert!(found.is_ok() || on_wine(), "{found:?}");
    let gone = ask(vec![item(&place.folder.join("没有"))], None).unwrap_err();
    assert_eq!(gone.code, ErrorCode::NotFound);
    let nothing = ask(vec![], None).unwrap_err();
    assert_eq!(nothing.code, ErrorCode::InvalidRequest);
    // Many of them.
    let many: Vec<_> = (0..3000)
        .map(|number| place.file(&format!("{number}")))
        .collect();
    let start = Instant::now();
    place.menu(&many).unwrap();
    println!("3000 items: {} ms", start.elapsed().as_millis());
}
