//! The lists that are written belong to an identity of the test, which no window has.

use super::*;
use crate::testing::{Events, Folder, on_wine};
use gf_contracts::FileKind;
use gf_contracts::library::{Favorite, Favorites, RecentItem, RecentItems};
use gf_contracts::settings::GetSettings;
use gf_contracts::settings::SettingsMap;
use gf_runtime::Runtime;
use std::sync::atomic::{AtomicBool, Ordering};

fn recent(path: &str, folder: bool) -> RecentItem {
    let (path, opened_ms) = (path.into(), 1);
    RecentItem {
        path,
        folder,
        kind: FileKind::Folder,
        opened_ms,
    }
}

fn favorites(paths: Vec<String>) -> Favorites {
    let items = paths
        .into_iter()
        .map(|path| Favorite { path, folder: None });
    Favorites {
        items: items.collect(),
    }
}

fn recents(items: Vec<RecentItem>) -> RecentItems {
    let total = items.len() as u32;
    RecentItems { items, total }
}

/// A library with these folders. The language becomes Chinese when the flag is set.
fn runtime(events: &Events, chinese: &Arc<AtomicBool>) -> Runtime {
    let chinese = chinese.clone();
    events.alone(move |builder| {
        builder
            .command::<GetFavorites>(|_, _| Ok(favorites(vec!["D:\\".into(), "D:\\资料".into()])));
        builder.command::<GetRecent>(|_, query| {
            let mut items = vec![
                recent("d:\\资料", true),
                recent("D:\\a.txt", false),
                recent("\\\\server\\share\\b", true),
            ];
            items.retain(|item| query.folders.is_none_or(|folders| item.folder == folders));
            Ok(recents(items))
        });
        let chinese = chinese.clone();
        builder.command::<GetSettings>(move |_, _| {
            let language = if chinese.load(Ordering::Relaxed) {
                "zh-CN"
            } else {
                "en"
            };
            let values = [(LANGUAGE.to_owned(), language.into())].into();
            Ok(SettingsMap { values })
        });
    })
}

#[test]
fn the_menu_has_each_folder_once_and_no_files() {
    let runtime = runtime(&Events::default(), &Arc::default());
    let menu = Menu::read(runtime.context(), &mut Removed::default());
    assert_eq!(menu.favorites, ["D:\\", "D:\\资料"]);
    assert_eq!(menu.recent, ["\\\\server\\share\\b"]);
    assert!(!menu.chinese);
    // Without a library there is still a menu.
    let alone = Events::default().alone(|_| ());
    let empty = Menu::read(alone.context(), &mut Removed::default());
    assert!(empty.favorites.is_empty() && empty.recent.is_empty());
}

#[test]
fn the_menu_is_written_again_only_when_it_differs() {
    let chinese = Arc::new(AtomicBool::new(false));
    let runtime = runtime(&Events::default(), &chinese);
    let context = runtime.context().downgrade();
    let (sender, changes) = mpsc::channel();
    let (done, menus) = mpsc::channel();
    let short = Duration::from_millis(1);
    let thread = std::thread::spawn(move || {
        let mut removed = Removed::default();
        follow(&changes, &context, [short, short], &mut removed, |menu| {
            done.send(menu).unwrap();
            Vec::new()
        });
    });
    let limit = Duration::from_secs(10);
    assert!(!menus.recv_timeout(limit).unwrap().chinese);
    sender.send(Change::Soon).unwrap();
    assert!(menus.recv_timeout(Duration::from_millis(200)).is_err());
    chinese.store(true, Ordering::Relaxed);
    sender.send(Change::Soon).unwrap();
    assert!(menus.recv_timeout(limit).unwrap().chinese);
    drop(sender);
    thread.join().unwrap();
}

#[test]
fn paths_stay_one_argument() {
    for path in ["D:\\", "D:\\我的 资料", "\\\\server\\a b\\"] {
        assert_eq!(unquoted(&quoted(path)).as_deref(), Some(path));
    }
    assert_eq!(unquoted("--new-window"), None);
    assert_eq!(quoted("D:\\"), "\"D:\\\\\"");
    assert_eq!(quoted("D:\\我的 资料"), "\"D:\\我的 资料\"");
    assert_eq!(quoted("\\\\server\\a b\\"), "\"\\\\server\\a b\\\\\"");
}

/// Wine has links without a title and keeps no lists.
#[test]
fn links_carry_the_folder_and_its_name() {
    if on_wine() {
        return;
    }
    sta::run(|| {
        let program = Path::new("C:\\程序\\goodfiles.exe");
        let link = folder(program, "D:\\我的 资料", &quoted("D:\\我的 资料")).unwrap();
        // SAFETY: plain calls in the apartment of this thread.
        unsafe {
            let store: IPropertyStore = link.cast().unwrap();
            let title = store.GetValue(&PKEY_Title).unwrap();
            assert_eq!(title.to_string(), "我的 资料");
            let links = collection(&[link]).unwrap();
            assert_eq!(arguments(&links), ["\"D:\\我的 资料\""]);
        }
        Ok(())
    })
    .unwrap();
}

/// Not on Wine, as above.
#[test]
fn windows_accepts_the_menu() {
    if on_wine() {
        return;
    }
    let id = format!("GoodFiles.Test.{}", std::process::id());
    sta::run(move || {
        let program = std::env::current_exe().unwrap();
        for chinese in [true, false] {
            let menu = Menu {
                chinese,
                favorites: vec!["D:\\".into(), "D:\\资料".into()],
                recent: vec!["\\\\server\\share\\b".into()],
            };
            assert!(write(&id, &program, &menu).unwrap().is_empty());
        }
        write(&id, &program, &Menu::default()).unwrap();
        // SAFETY: plain calls.
        unsafe {
            let list: ICustomDestinationList =
                CoCreateInstance(&DestinationList, None, CLSCTX_INPROC_SERVER).unwrap();
            list.DeleteList(&HSTRING::from(&id)).unwrap();
        }
        Ok(())
    })
    .unwrap();
}

/// The clock of the library counts from this.
const REMOVED_AT: TimestampMs = 100;

/// A library with these recent folders, which stops to give them out when `kept` is false.
fn library(
    recent: Arc<Mutex<Vec<RecentItem>>>,
    paths: Arc<Mutex<Vec<String>>>,
    kept: Arc<AtomicBool>,
) -> impl Fn(&mut Builder) + Send + Sync + 'static {
    move |builder| {
        let paths = paths.clone();
        builder.command::<GetFavorites>(move |_, _| {
            let paths = paths.lock().unwrap().clone();
            Ok(favorites(paths))
        });
        let (recent, on) = (recent.clone(), kept.clone());
        builder.command::<GetRecent>(move |_, _| {
            let items = recent.lock().unwrap().clone();
            let items = items.into_iter().filter(|_| on.load(Ordering::Relaxed));
            Ok(recents(items.collect()))
        });
        let on = kept.clone();
        builder.command::<GetSettings>(move |_, _| {
            let on = on.load(Ordering::Relaxed);
            let values = [(RECENTS.to_owned(), on.into())].into();
            Ok(SettingsMap { values })
        });
    }
}

#[test]
fn what_was_removed_comes_back_only_when_it_is_used_again() {
    let folder = Folder::new("jump-list");
    let file = folder.path().join("data").join(REMOVED);
    let opened = |path: &str, opened_ms| RecentItem {
        opened_ms,
        ..recent(path, true)
    };
    let recents = Arc::new(Mutex::new(vec![opened("D:\\a", 1), opened("D:\\b", 2)]));
    let favorites = Arc::new(Mutex::new(vec!["D:\\f".to_owned(), "D:\\g".to_owned()]));
    let kept = Arc::new(AtomicBool::new(true));
    let runtime =
        Events::default().alone(library(recents.clone(), favorites.clone(), kept.clone()));
    // Each time from the file, as after a new start.
    let menu = || Menu::read(runtime.context(), &mut Removed::read(file.clone()));

    let before = menu();
    assert_eq!((before.recent.len(), before.favorites.len()), (2, 2));
    let gone = vec!["d:\\A".to_owned(), "D:\\g".to_owned()];
    Removed::read(file.clone()).add(gone, &before.favorites, REMOVED_AT);
    assert_eq!(
        (menu().recent, menu().favorites),
        (vec!["D:\\b".to_owned()], vec!["D:\\f".to_owned()])
    );

    // Turned off and on again, nothing has been used.
    kept.store(false, Ordering::Relaxed);
    assert!(menu().recent.is_empty());
    kept.store(true, Ordering::Relaxed);
    assert_eq!(menu().recent, ["D:\\b"]);

    recents.lock().unwrap()[0].opened_ms = REMOVED_AT + 1;
    assert_eq!(menu().recent, ["D:\\a", "D:\\b"]);
    favorites.lock().unwrap().pop();
    assert_eq!(menu().favorites, ["D:\\f"]);
    favorites.lock().unwrap().push("D:\\g".into());
    assert_eq!(menu().favorites, ["D:\\f", "D:\\g"]);

    // When the person clears the records, no name of a folder stays behind.
    Removed::read(file.clone()).add(vec!["D:\\b".into()], &[], REMOVED_AT);
    recents.lock().unwrap().clear();
    menu();
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "");
}

#[test]
fn turning_recent_folders_off_is_shown_at_once() {
    let folder = Folder::new("jump-list-off");
    let recents = Arc::new(Mutex::new(vec![recent("D:\\a", true)]));
    let kept = Arc::new(AtomicBool::new(true));
    let list = Arc::new(JumpList::new(folder.path()));
    let fill = library(recents, Arc::default(), kept.clone());
    let own = list.clone();
    let runtime = Events::default().alone(move |builder| {
        fill(builder);
        own.register(builder);
    });
    let context = runtime.context().downgrade();
    let (sender, changes) = mpsc::channel();
    *list.sender() = Some(sender);
    let (done, menus) = mpsc::channel();
    let thread = std::thread::spawn(move || {
        // Nothing but a request for now ends the quiet time.
        let waits = [Duration::from_millis(1), Duration::from_secs(600)];
        follow(&changes, &context, waits, &mut Removed::default(), |menu| {
            done.send(menu).unwrap();
            Vec::new()
        });
    });
    let limit = Duration::from_secs(10);
    assert_eq!(menus.recv_timeout(limit).unwrap().recent, ["D:\\a"]);
    kept.store(false, Ordering::Relaxed);
    // Others may have come just before.
    list.changed(Change::Soon);
    runtime.context().emit(SettingsChanged {
        values: [(RECENTS.to_owned(), false.into())].into(),
        reset: Vec::new(),
    });
    assert!(menus.recv_timeout(limit).unwrap().recent.is_empty());
    list.stop();
    thread.join().unwrap();
}
