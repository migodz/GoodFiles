use super::*;
use std::path::{Path, PathBuf};

fn verb(id: u32, label: &str, children: Vec<ShellVerb>) -> ShellVerb {
    ShellVerb {
        id,
        label: label.into(),
        icon: None,
        enabled: true,
        children,
    }
}

#[test]
fn an_entry_is_found_again_by_its_labels() {
    let before = [
        verb(1, "打开", vec![]),
        verb(
            100,
            "工具",
            vec![verb(2, "打开", vec![]), verb(3, "比较", vec![])],
        ),
    ];
    let way = trail(&before, 2).unwrap();
    assert_eq!(way, ["工具", "打开"]);
    // A group is no command, and neither is a number that nobody has.
    assert_eq!(trail(&before, 100), None);
    assert_eq!(trail(&before, 9), None);

    let after = [
        verb(
            100,
            "工具",
            vec![verb(4, "比较", vec![]), verb(5, "打开", vec![])],
        ),
        verb(6, "打开", vec![]),
    ];
    assert_eq!(follow(&after, &way), Some(5));
    assert_eq!(follow(&after[1..], &way), None);
    // Two applications can use the same label.
    let twice = [
        verb(1, "比较", vec![]),
        verb(100, "工具", vec![verb(2, "比较", vec![])]),
        verb(3, "比较", vec![]),
    ];
    assert_eq!(follow(&twice, &["比较".into()]), None);
    assert_eq!(follow(&twice, &["工具".into(), "比较".into()]), Some(2));
    // Another application has taken the label for a group.
    assert_eq!(follow(&after, &["工具".into()]), None);
    let mut off = verb(5, "打开", vec![]);
    off.enabled = false;
    assert_eq!(trail(std::slice::from_ref(&off), 5), None);
    assert_eq!(follow(&[off], &["打开".into()]), None);
}

#[test]
fn a_subject_names_each_folder_once() {
    use std::os::windows::ffi::OsStringExt;
    let odd = std::ffi::OsString::from_wide(&[0xD800, 0x61]);
    let paths = [
        PathBuf::from("D:\\工作\\a.txt"),
        Path::new("D:\\工作").join(odd),
        PathBuf::from("E:\\"),
        PathBuf::from("D:\\b.txt"),
    ];
    let subject = Subject::new(&paths, None).unwrap();
    let text = serde_json::to_string(&subject).unwrap();
    assert_eq!(text.matches("工作").count(), 1);
    let back: Subject = serde_json::from_str(&text).unwrap();
    assert_eq!(back.paths().unwrap(), paths);
    assert_eq!(back.place(), None);
    let one = Subject::new(&paths[..2], None).unwrap();
    assert_eq!(one.place(), Some("D:\\工作".into()));
    assert!(Subject::new(&[], None).is_err());
}

/// Only there, "delete" is the command of Windows.
#[test]
fn entries_of_a_group_are_not_at_the_top() {
    use windows::Win32::UI::WindowsAndMessaging::{
        AppendMenuW, CreatePopupMenu, DestroyMenu, MF_POPUP, MF_STRING,
    };
    use windows::core::w;
    // SAFETY: plain calls with menus that this test has made. The group goes with its menu.
    unsafe {
        let (menu, group) = (CreatePopupMenu().unwrap(), CreatePopupMenu().unwrap());
        AppendMenuW(menu, MF_STRING, 7, w!("a")).unwrap();
        AppendMenuW(group, MF_STRING, 8, w!("b")).unwrap();
        AppendMenuW(menu, MF_POPUP, group.0 as usize, w!("c")).unwrap();
        assert!(open::is_at_the_top(menu, 7));
        assert!(!open::is_at_the_top(menu, 8));
        DestroyMenu(menu).unwrap();
    }
}
