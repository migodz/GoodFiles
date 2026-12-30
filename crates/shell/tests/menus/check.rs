use crate::extension::CLASS;
use gf_contracts::shell::{GetMenu, MenuParams, ShellMenu, ShellVerb};
use gf_contracts::{ErrorCode, ItemRef};
use gf_runtime::{Builder, Context, EventData, Result, Runtime, Sink, WindowId, WindowTask};
use gf_shell::Menus;
use gf_worker::{Profile, Workers};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};
use windows::Win32::System::Registry::{
    HKEY_CURRENT_USER, REG_SZ, RegDeleteTreeW, RegSetKeyValueW,
};
use windows::core::HSTRING;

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
    let tests: [Test; 4] = [
        (
            "entries_of_an_extension_arrive",
            entries_of_an_extension_arrive,
        ),
        ("a_crash_costs_one_menu", a_crash_costs_one_menu),
        (
            "a_new_request_ends_one_that_hangs",
            a_new_request_ends_one_that_hangs,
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
        let folder = std::env::temp_dir().join(format!("gf-menus-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let workers =
            Workers::new(Profile::Extensions, 2).program(std::env::current_exe().unwrap());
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
