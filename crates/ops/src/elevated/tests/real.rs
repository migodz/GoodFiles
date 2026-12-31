//! The helper in a process of its own, only without administrator rights.

use super::super::pipe::{self, NAME};
use super::super::process::{self, Peer};
use super::super::trust::{self, Publisher, Signature, allows, signature};
use super::super::{helper, start};
use super::*;
use std::os::windows::io::OwnedHandle;
use std::os::windows::process::CommandExt;
use std::process::{Child, Command, Stdio};
use std::time::Instant;
use windows::Win32::Foundation::{
    ERROR_ACCESS_DENIED, ERROR_ACCESS_DISABLED_BY_POLICY, ERROR_CANCELLED, ERROR_FILE_NOT_FOUND,
    ERROR_PATH_NOT_FOUND, WAIT_OBJECT_0, WAIT_TIMEOUT,
};
use windows::Win32::System::Threading::{CREATE_NO_WINDOW, WaitForSingleObject};

const PIPE: &str = "GF_TEST_PIPE";
const EXPECTED: &str = "GF_TEST_EXPECTED";
/// The program of the helper that the application of the test starts, and what it does then.
const HELPER: &str = "GF_TEST_HELPER";
const TASK: &str = "GF_TEST_TASK";
const FOLDER: &str = "GF_TEST_FOLDER";
const SLEEP: &str = "GF_TEST_SLEEP";
const STUCK: &str = "GF_TEST_STUCK";

const LONG: Duration = Duration::from_secs(30);

fn role(program: &Path, name: &str) -> Command {
    let mut command = Command::new(program);
    command
        .args([&format!("elevated::tests::real::{name}"), "--exact"])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW.0);
    command
}

fn spawn_program(program: &Path, name: &str, expected: &Path) -> OwnedHandle {
    role(program, "as_helper")
        .env(PIPE, name)
        .env(EXPECTED, expected)
        .spawn()
        .unwrap()
        .into()
}

pub fn spawn(name: &str, expected: &Path) -> OwnedHandle {
    spawn_program(&std::env::current_exe().unwrap(), name, expected)
}

/// Runs until the test ends it.
fn sleeper() -> Sleeper {
    let own = std::env::current_exe().unwrap();
    Sleeper(role(&own, "as_sleeper").env(SLEEP, "1").spawn().unwrap())
}

struct Sleeper(Child);

impl Drop for Sleeper {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

impl Sleeper {
    fn handle(&self) -> OwnedHandle {
        use std::os::windows::io::AsHandle;
        self.0.as_handle().try_clone_to_owned().unwrap()
    }
}

/// Does nothing unless another test started this program as the helper.
#[test]
fn as_helper() {
    if let Some(name) = std::env::var_os(PIPE) {
        let expected = std::env::var_os(EXPECTED).unwrap();
        helper::serve(name.to_str().unwrap(), Path::new(&expected)).unwrap();
    }
}

#[test]
fn as_sleeper() {
    if std::env::var_os(SLEEP).is_some() {
        std::thread::sleep(Duration::from_secs(120));
    }
}

/// Plays the application: starts the helper and works with it until it is killed.
#[test]
fn as_application() {
    let Some(helper) = std::env::var_os(HELPER) else {
        return;
    };
    let folder = PathBuf::from(std::env::var_os(FOLDER).unwrap());
    let own = process::own_program().unwrap();
    let mut id = 0;
    let started = start::start_program(Path::new(&helper), |name| {
        let started = spawn_program(Path::new(&helper), &name, &own);
        // SAFETY: The handle is open.
        id = unsafe { windows::Win32::System::Threading::GetProcessId(process::handle(&started)) };
        Ok(started)
    });
    let told = match &started {
        Ok(_) => format!("{id}"),
        Err(error) => format!("{:?}", error.code),
    };
    let task = std::env::var(TASK).unwrap();
    let tell = || {
        // Under the final name only when it is complete.
        fs::write(folder.join("telling"), &told).unwrap();
        fs::rename(folder.join("telling"), folder.join("told")).unwrap();
    };
    let Ok(elevated) = started else {
        return tell();
    };
    if task == "greet" {
        return tell();
    }
    let from = folder.join("from");
    let mut first = true;
    loop {
        elevated
            .copy(&from, &folder.join("to"), &mut |_| {
                if std::mem::take(&mut first) {
                    tell();
                }
                if task == "pause" {
                    std::thread::sleep(Duration::from_secs(120));
                }
                Ok(())
            })
            .unwrap();
        fs::remove_file(folder.join("to")).unwrap();
    }
}

/// Starts the program as the application, with the other one as its helper, and returns what it
/// tells.
fn application(program: &Path, helper: &Path, task: &str, folder: &Path) -> (Sleeper, String) {
    let _ = fs::remove_file(folder.join("told"));
    let child = role(program, "as_application")
        .env(HELPER, helper)
        .env(TASK, task)
        .env(FOLDER, folder)
        .spawn()
        .unwrap();
    let mut child = Sleeper(child);
    let until = Instant::now() + LONG * 2;
    loop {
        if let Ok(told) = fs::read_to_string(folder.join("told")) {
            return (child, told);
        }
        if let Some(end) = child.0.try_wait().unwrap() {
            assert!(folder.join("told").exists(), "it ended with {end}");
        }
        assert!(Instant::now() < until, "nothing was told");
        std::thread::sleep(Duration::from_millis(20));
    }
}

pub fn connected() -> Elevated {
    let own = process::own_program().unwrap();
    start::connect(|name| Ok(spawn(&name, &own)), LONG).unwrap()
}

fn ends(process: &OwnedHandle, time: Duration) -> bool {
    // SAFETY: The handle is open.
    let result = unsafe { WaitForSingleObject(process::handle(process), time.as_millis() as u32) };
    assert!(result == WAIT_OBJECT_0 || result == WAIT_TIMEOUT);
    result == WAIT_OBJECT_0
}

#[test]
fn the_helper_ends_with_the_operation() {
    let own = process::own_program().unwrap();
    let mut helper = None;
    let launch = |name: String| {
        let started = spawn(&name, &own);
        helper = Some(started.try_clone().unwrap());
        Ok(started)
    };
    let elevated = start::connect(launch, LONG).unwrap();
    let helper = helper.unwrap();
    assert!(!ends(&helper, Duration::from_millis(100)));
    drop(elevated);
    assert!(ends(&helper, LONG));
}

#[test]
fn the_helper_ends_when_the_application_is_killed() {
    std::thread::scope(|scope| {
        for task in ["copy", "pause"] {
            scope.spawn(move || {
                let place = Place::new();
                place.file("from", vec![3; 64 << 20]);
                let own = process::own_program().unwrap();
                let (application, told) = application(&own, &own, task, &place.0);
                let helper = Peer::open(told.parse().unwrap()).unwrap();
                assert!(helper.is_running(), "{task}");
                drop(application);
                let until = Instant::now() + LONG;
                while helper.is_running() {
                    assert!(Instant::now() < until, "{task}: it still runs");
                    std::thread::sleep(Duration::from_millis(20));
                }
                assert_eq!(fs::read(place.0.join("from")).unwrap().len(), 64 << 20);
            });
        }
    });
}

/// Plays a helper whose step does not come back.
#[test]
fn as_stuck_helper() {
    if let Ok(application) = std::env::var(STUCK) {
        helper::end_after(Peer::open(application.parse().unwrap()).unwrap());
        std::thread::sleep(Duration::from_secs(120));
    }
}

#[test]
fn a_helper_that_is_stuck_ends_soon_after_the_application() {
    let own = std::env::current_exe().unwrap();
    let application = sleeper();
    let id = application.0.id().to_string();
    let helper = role(&own, "as_stuck_helper").env(STUCK, id).spawn();
    let helper = Sleeper(helper.unwrap());
    assert!(!ends(&helper.handle(), Duration::from_secs(2)));
    drop(application);
    assert!(ends(&helper.handle(), Duration::from_secs(15)));
}

#[test]
fn the_helper_obeys_no_other_program() {
    let other = Path::new(r"C:\Windows\System32\cmd.exe");
    let refused = start::connect(|name| Ok(spawn(&name, other)), LONG);
    assert_eq!(refused.err().unwrap().code, ErrorCode::Unavailable);
    let own = process::own_program().unwrap();
    assert!(helper::serve(r"\\server\pipe\x", &own).is_err());
    assert!(helper::serve(&format!("{NAME}..\\x"), &own).is_err());
}

#[test]
fn the_application_talks_to_nobody_but_the_program_it_started() {
    let own = process::own_program().unwrap();
    // This one runs, but it is a stranger that offers itself.
    let started = sleeper();
    let mut stranger = None;
    let launch = |name: String| {
        stranger = Some(spawn(&name, &own));
        Ok(started.handle())
    };
    let refused = start::connect(launch, Duration::from_secs(5));
    assert_eq!(refused.err().unwrap().code, ErrorCode::Unavailable);
    assert!(ends(&stranger.unwrap(), LONG));

    // A stranger that comes first is sent away, and the right one is served after it.
    let connected = start::connect(
        |name| {
            pipe::open(&name).unwrap();
            Ok(spawn(&name, &own))
        },
        LONG,
    );
    let own = crate::paths::exact(&own).unwrap();
    assert!(connected.unwrap().facts(&own).is_ok());
}

#[test]
fn strangers_cannot_make_it_wait_for_ever() {
    let started = sleeper();
    let name = format!("{NAME}{:032x}", std::process::id());
    let user = crate::recycle::user().unwrap();
    let listening = pipe::listen(&name, user, 1).unwrap().remove(0);
    // A second pipe of this name must not be possible for anybody.
    assert!(pipe::listen(&name, user, 1).is_err());
    let over = AtomicUsize::new(0);
    std::thread::scope(|scope| {
        scope.spawn(|| {
            while over.load(Ordering::Relaxed) == 0 {
                let _ = fs::OpenOptions::new().read(true).write(true).open(&name);
            }
        });
        let begun = Instant::now();
        let result = listening.accept(&started.handle(), 1, begun + Duration::from_secs(1));
        over.store(1, Ordering::Relaxed);
        assert_eq!(result.err().unwrap().kind(), ErrorKind::TimedOut);
        assert!(begun.elapsed() < Duration::from_secs(20));
    });
}

#[test]
fn a_helper_that_is_missing_is_not_asked_about() {
    // Beside the test program there is no helper, so Windows does not ask.
    let found = process::own_program().unwrap();
    assert!(!found.with_file_name("goodfiles-elevated.exe").exists());
    let code = Elevated::start(None).err().unwrap().code;
    assert_eq!(code, ErrorCode::Unavailable);
}

#[test]
fn a_declined_question_is_told_from_a_failure() {
    let code = |error: windows::Win32::Foundation::WIN32_ERROR| {
        start::not_started(&error.to_hresult().into()).code
    };
    assert_eq!(code(ERROR_CANCELLED), ErrorCode::Cancelled);
    assert_eq!(code(ERROR_ACCESS_DENIED), ErrorCode::AccessDenied);
    assert_eq!(
        code(ERROR_ACCESS_DISABLED_BY_POLICY),
        ErrorCode::AccessDenied
    );
    assert_eq!(code(ERROR_FILE_NOT_FOUND), ErrorCode::Unavailable);
    assert_eq!(code(ERROR_PATH_NOT_FOUND), ErrorCode::Unavailable);
}

#[test]
fn a_declined_question_leaves_other_operations_alone() {
    let place = Place::new();
    let from = place.file("from", "a");
    let other = connected();
    let own = process::own_program().unwrap();
    let declined = start::start_program(&own, |_| Err(ErrorCode::Cancelled.into()));
    assert_eq!(declined.err().unwrap().code, ErrorCode::Cancelled);
    other.copy(&from, &place.0.join("to"), &mut go).unwrap();
    assert_eq!(fs::read(place.0.join("to")).unwrap(), b"a");
    // Nothing is left that would stop the next question.
    assert!(connected().facts(&from).is_ok());
}

/// The check of the other program relies on this: a program that gave its place to another one
/// after it began must not be taken for that one.
#[test]
fn a_program_that_was_renamed_is_known_by_its_new_name() {
    let place = Place::new();
    let program = place.0.join("goodfiles.exe");
    fs::copy(std::env::current_exe().unwrap(), &program).unwrap();
    let running = Sleeper(
        role(&program, "as_sleeper")
            .env(SLEEP, "1")
            .spawn()
            .unwrap(),
    );
    let peer = Peer::open(running.0.id()).unwrap();
    let name = |path: PathBuf| path.file_name().unwrap().to_owned();
    assert_eq!(name(peer.program().unwrap()), "goodfiles.exe");
    assert!(!peer.is_older().unwrap());
    fs::rename(&program, place.0.join("other.exe")).unwrap();
    assert_eq!(name(peer.program().unwrap()), "other.exe");
    // While it is checked, a program keeps its name.
    let _file = trust::hold(&place.0.join("other.exe")).unwrap();
    assert!(fs::rename(place.0.join("other.exe"), &program).is_err());
    let folder = place.0.with_extension("moved");
    assert!(fs::rename(&place.0, folder).is_err());
}

#[test]
fn a_signed_program_deals_with_its_publisher_only() {
    let publisher = |subject: u8, root: u8| {
        Signature::Valid(Publisher {
            subject: vec![subject],
            root: vec![root],
        })
    };
    let own = publisher(1, 1);
    assert!(allows(&own, &publisher(1, 1)));
    for other in [
        publisher(2, 1),
        // A namesake that another authority certified.
        publisher(1, 2),
        Signature::Missing,
        Signature::Invalid,
    ] {
        assert!(!allows(&own, &other), "{other:?}");
        assert!(allows(&Signature::Missing, &other), "{other:?}");
        assert!(!allows(&Signature::Invalid, &other), "{other:?}");
    }
    assert!(!allows(&Signature::Invalid, &own));
}

fn signature_of(path: &Path) -> Signature {
    signature(path, &fs::File::open(path).unwrap())
}

/// Wine knows no signatures, so these run where the real Windows is.
fn on_windows() -> bool {
    std::env::var_os("CI").is_some()
}

#[test]
fn signatures_of_programs_are_read() {
    let own = std::env::current_exe().unwrap();
    if !on_windows() {
        return;
    }
    assert_eq!(signature_of(&own), Signature::Missing);
    assert!(!trust::is_signed());
    let system = |name: &str| signature_of(&Path::new(r"C:\Windows\System32").join(name));
    let windows = system("ntdll.dll");
    assert!(
        matches!(&windows, Signature::Valid(p) if !p.subject.is_empty()),
        "{windows:?}"
    );
    assert_eq!(system("kernel32.dll"), windows);

    let place = Place::new();
    let mut bytes = fs::read(r"C:\Windows\System32\ntdll.dll").unwrap();
    let copy = place.file("copy.dll", &bytes);
    assert_eq!(signature_of(&copy), windows);
    let middle = bytes.len() / 2;
    bytes[middle] ^= 1;
    let changed = place.file("changed.dll", &bytes);
    assert_eq!(signature_of(&changed), Signature::Invalid);
}

/// Certificates of an authority that only the computer of the automatic checks trusts, and that
/// is thrown away after them.
const CERTIFY: &str = r#"
$ErrorActionPreference = 'Stop'
$store = 'Cert:\CurrentUser\My'
$code = @{ CertStoreLocation = $store; Type = 'CodeSigningCert' }
$root = New-SelfSignedCertificate -CertStoreLocation $store -Type Custom -Subject 'CN=GF Test Root' `
  -KeyUsage CertSign -TextExtension '2.5.29.19={critical}{text}ca=1'
Export-Certificate -Cert $root -FilePath root.cer | Out-Null
Import-Certificate -FilePath root.cer -CertStoreLocation Cert:\LocalMachine\Root | Out-Null
$first = New-SelfSignedCertificate @code -Subject 'CN=GF Test' -Signer $root
$renewed = New-SelfSignedCertificate @code -Subject 'CN=GF Test' -Signer $root
$other = New-SelfSignedCertificate @code -Subject 'CN=GF Other' -Signer $root
$self = New-SelfSignedCertificate @code -Subject 'CN=GF Test'
foreach ($pair in @(@('first.exe', $first), @('renewed.exe', $renewed), @('other.exe', $other),
    @('self.exe', $self))) {
  Copy-Item unsigned.exe $pair[0]
  $signed = Set-AuthenticodeSignature -FilePath $pair[0] -Certificate $pair[1] -HashAlgorithm SHA256
  "$($pair[0]): $($signed.Status), $($signed.StatusMessage)"
}
Get-ChildItem $store | Where-Object Subject -like 'CN=GF *' | Remove-Item
"#;

#[test]
fn a_signed_helper_works_for_its_own_application_only() {
    if !on_windows() {
        return;
    }
    let place = Place::new();
    fs::copy(
        std::env::current_exe().unwrap(),
        place.0.join("unsigned.exe"),
    )
    .unwrap();
    let script = place.file("certify.ps1", CERTIFY);
    // Plain paths, because PowerShell does not know the exact ones.
    let made = Command::new("powershell")
        .args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-File"])
        .arg(crate::paths::shown(&script))
        .current_dir(crate::paths::shown(&place.0))
        // That of another edition would offer modules that this one cannot use.
        .env_remove("PSModulePath")
        .output()
        .unwrap();
    assert!(
        made.status.success(),
        "{}",
        String::from_utf8_lossy(&made.stderr)
    );
    let at = |name: &str| place.0.join(name);
    let of = |name: &str| signature_of(&at(name));
    let first = of("first.exe");
    assert!(
        matches!(first, Signature::Valid(_)),
        "{first:?}\n{}",
        String::from_utf8_lossy(&made.stdout)
    );
    assert_eq!(of("first.exe"), of("renewed.exe"));
    assert!(matches!(of("other.exe"), Signature::Valid(_)));
    assert_ne!(of("first.exe"), of("other.exe"));
    assert_eq!(of("self.exe"), Signature::Invalid);

    for (application_, helper, works) in [
        ("first.exe", "first.exe", true),
        ("first.exe", "renewed.exe", true),
        ("unsigned.exe", "unsigned.exe", true),
        // A stranger with a copy of the real helper.
        ("unsigned.exe", "first.exe", false),
        ("other.exe", "first.exe", false),
        ("self.exe", "first.exe", false),
        // The real application beside another helper.
        ("first.exe", "unsigned.exe", false),
        ("first.exe", "other.exe", false),
    ] {
        let (_, told) = application(&at(application_), &at(helper), "greet", &place.0);
        let expected = if works {
            told.parse::<u32>().is_ok()
        } else {
            told == "Unavailable"
        };
        assert!(expected, "{application_} {helper}: {told}");
    }
}

#[test]
fn a_folder_is_read_with_the_kind_of_its_links() {
    let place = Place::new();
    let file = place.0.join("说明 😀.txt");
    fs::write(&file, "12345").unwrap();
    fs::create_dir(place.0.join("folder")).unwrap();
    let link = place.0.join("link");
    let made = Command::new("cmd")
        .args(["/c", "mklink", "/J"])
        .arg(crate::paths::shown(&link))
        .arg(crate::paths::shown(&place.0.join("folder")))
        .output()
        .unwrap();
    assert!(made.status.success(), "{made:?}");
    let elevated = connected();
    let mut found = elevated.read(&place.0).unwrap().entries;
    found.sort_by(|a, b| a.name.cmp(&b.name));
    let names: Vec<_> = found
        .iter()
        .map(|e| String::from_utf16(&e.name).unwrap())
        .collect();
    assert_eq!(names, ["folder", "link", "说明 😀.txt"]);
    assert_eq!(found[2].size, Some(5.0));
    let facts = local().facts(&file).unwrap();
    assert_eq!(found[2].modified_ms, facts.modified_ms());
    assert_eq!(found[2].created_ms, facts.created_ms());
    assert_eq!((found[0].size, found[0].reparse_tag), (None, 0));
    // `IO_REPARSE_TAG_MOUNT_POINT`.
    assert_eq!((found[1].size, found[1].reparse_tag), (None, 0xA000_0003));
    let missing = elevated.read(&place.0.join("missing")).err().unwrap();
    assert_eq!(missing.code, ErrorCode::NotFound);
    assert!(elevated.read(&file).is_err());
}
