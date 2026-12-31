//! No test shows a notification.

use super::*;
use crate::registry::tests::Scratch;
use crate::testing::{Events, TestDesktop};
use gf_contracts::settings::SettingsMap;
use windows::Win32::System::Com::{CoCreateInstance, CoGetClassObject};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DestroyWindow, GetDesktopWindow, HWND_MESSAGE, WINDOW_EX_STYLE, WINDOW_STYLE,
};
use windows::core::w;

fn places(scratch: &Scratch) -> Places {
    Places {
        data: "没有这个文件夹".into(),
        keys: scratch.user(),
        program: "D:\\程序\\goodfiles.exe".into(),
        real: false,
    }
}

fn click(process: u32, window: u32, id: &str) -> String {
    let (window, id) = (WindowId(window), id.to_owned());
    Click {
        process,
        window,
        id,
    }
    .to_text()
}

/// The object that Windows calls, reached through COM under a name of the test.
fn through_com(
    class: u128,
    events: &Events,
    desktop: &Arc<TestDesktop>,
    task: impl FnOnce(&INotificationActivationCallback) + Send + 'static,
) {
    let runtime = events.alone(|_| ());
    let clicked = Clicked {
        context: runtime.context().downgrade(),
        desktop: desktop.clone(),
    };
    let class = GUID::from_u128(class);
    let server = Server::new(class, clicked).unwrap();
    // SAFETY: plain calls.
    without_apartment(move || unsafe {
        let object = CoCreateInstance(&class, None, CLSCTX_LOCAL_SERVER)?;
        task(&object);
        Ok(())
    })
    .unwrap();
    drop(server);
    // SAFETY: as above.
    let gone = without_apartment(move || unsafe {
        CoGetClassObject::<IClassFactory>(&class, CLSCTX_LOCAL_SERVER, None).map(drop)
    });
    assert!(gone.is_err());
}

#[test]
fn a_click_shows_the_window_that_asked_and_tells_it() {
    let events = Events::default();
    let desktop = TestDesktop::with(Some(WindowId(3)));
    let own = std::process::id();
    through_com(0x5b0f_0001, &events, &desktop, move |object| {
        for text in [click(own, 3, "传输.<1>"), click(own + 1, 3, "b")] {
            let text = HSTRING::from(text);
            // SAFETY: the texts live until the call returns.
            unsafe { object.Activate(w!("GoodFiles"), &text, &[]) }.unwrap();
        }
        // SAFETY: as above. Such a click only shows a window.
        unsafe { object.Activate(w!("GoodFiles"), w!(""), &[]) }.unwrap();
    });
    // The second one is of a process that has ended.
    assert_eq!(desktop.shown(), [Some(WindowId(3)), None, None]);
    let sent = events.sent();
    let ids: Vec<_> = sent
        .iter()
        .map(|(to, name, data)| {
            assert_eq!(
                (*to, *name),
                (Some(WindowId(3)), "shell.notificationActivated")
            );
            data["id"].as_str().unwrap()
        })
        .collect();
    assert_eq!(ids, ["传输.<1>", "b"]);
}

#[test]
fn nobody_is_told_when_no_window_can_be_shown() {
    let events = Events::default();
    let desktop = TestDesktop::with(None);
    through_com(0x5b0f_0002, &events, &desktop, |object| {
        let text = HSTRING::from(click(1, 1, "a"));
        // SAFETY: the texts live until the call returns.
        unsafe { object.Activate(w!("GoodFiles"), &text, &[]) }.unwrap();
    });
    assert_eq!(desktop.shown(), [None]);
    assert!(events.sent().is_empty());
}

#[test]
fn nothing_is_announced_when_it_is_turned_off() {
    let settings = |value: Option<bool>| {
        move |builder: &mut Builder| {
            builder.command::<GetSettings>(move |_, _| {
                let values = value.map(|value| (WANTED.to_owned(), value.into()));
                let values = values.into_iter().collect();
                Ok(SettingsMap { values })
            });
        }
    };
    for (value, wanted) in [(None, true), (Some(true), true), (Some(false), false)] {
        let runtime = Events::default().alone(settings(value));
        assert_eq!(is_wanted(runtime.context()), wanted);
    }
    let without = Events::default().alone(|_| ());
    assert!(is_wanted(without.context()));

    // Not even the identity is written.
    let scratch = Scratch::new("quiet");
    let notifier = Arc::new(Notifier::new(places(&scratch), TestDesktop::with(None)));
    let runtime = Events::default().alone(move |builder| {
        settings(Some(false))(builder);
        notifier.register(builder);
    });
    let [id, title, body] = ["a", "b", "c"].map(String::from);
    let notification = Notification { id, title, body };
    runtime.context().call::<Notify>(notification).unwrap();
    assert!(!scratch.user().exists(&identity()));
}

#[test]
fn texts_cannot_change_the_notification() {
    let click = Click {
        process: 1,
        window: WindowId(2),
        id: "a\"b&'\n".into(),
    };
    assert_eq!(
        xml(&click, "<b>完成</b>\u{0}\u{1b}", "\"R&D\" 已复制"),
        "<toast launch=\"1.2.a&quot;b&amp;&apos;&#10;\"><visual><binding template=\"ToastGeneric\">\
         <text>&lt;b&gt;完成&lt;/b&gt;</text><text>&quot;R&amp;D&quot; 已复制</text>\
         </binding></visual></toast>"
    );
    assert!(!xml(&click, "a", "").contains("<text></text>"));
    // Signs are cut, never the text for one of them.
    assert_eq!(escaped(&"&".repeat(1000), MOST), "&amp;".repeat(MOST));
}

#[test]
fn what_was_clicked_survives_as_text() {
    for id in ["a", "", "3.4.5", "传输 1"] {
        let click = Click {
            process: 77,
            window: WindowId(5),
            id: id.into(),
        };
        assert_eq!(Click::parse(&click.to_text()), Some(click));
    }
    for text in ["", "1", "1.2", "a.2.b", "1.-2.b"] {
        assert_eq!(Click::parse(text), None, "{text}");
    }
}

#[test]
fn the_same_id_has_the_same_short_tag() {
    let long = "很长的名称".repeat(50);
    assert_eq!(tag(&long), tag(&long));
    assert_ne!(tag(&long), tag("b"));
    assert_eq!(tag(&long).len(), 16);
}

#[test]
fn the_application_introduces_itself_and_can_take_it_back() {
    let scratch = Scratch::new("notify");
    let places = places(&scratch);
    introduce(&places).unwrap();
    introduce(&places).unwrap();
    let id = "Software\\Classes\\AppUserModelId\\GoodFiles.GoodFiles";
    let class = "{7ED1C0F5-2B0D-4B43-9A5E-6D3F1C6B8E42}";
    let text = |key: &str, value: &str| places.keys.text(key, value);
    assert_eq!(text(id, "DisplayName").as_deref(), Some("GoodFiles"));
    assert_eq!(text(id, "CustomActivator").as_deref(), Some(class));
    let server = format!("Software\\Classes\\CLSID\\{class}\\LocalServer32");
    let command = "\"D:\\程序\\goodfiles.exe\" --background";
    assert_eq!(text(&server, "").as_deref(), Some(command));
    remove(&places).unwrap();
    remove(&places).unwrap();
    assert!(!places.keys.exists(id));
    assert!(
        !places
            .keys
            .exists(&format!("Software\\Classes\\CLSID\\{class}"))
    );
}

#[test]
fn only_windows_of_this_process_count_as_ours() {
    // SAFETY: a window of a class of Windows, closed at the end.
    unsafe {
        let (none, style) = (WINDOW_EX_STYLE(0), WINDOW_STYLE(0));
        let parent = Some(HWND_MESSAGE);
        let own = CreateWindowExW(
            none,
            w!("STATIC"),
            None,
            style,
            0,
            0,
            0,
            0,
            parent,
            None,
            None,
            None,
        );
        let own = own.unwrap();
        assert!(belongs_here(own));
        assert!(!belongs_here(GetDesktopWindow()));
        assert!(!belongs_here(HWND::default()));
        DestroyWindow(own).unwrap();
    }
}

#[test]
fn notifications_that_are_turned_off_are_no_error() {
    assert!(turned_off(WPN_E_NOTIFICATION_DISABLED));
    assert!(turned_off(ERROR_SERVICE_DISABLED.to_hresult()));
    assert!(!turned_off(E_POINTER));
}
