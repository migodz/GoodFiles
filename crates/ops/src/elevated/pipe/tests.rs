//! Who can use the pipe. Everything behind it runs with administrator rights.

use super::*;
use windows::Win32::Foundation::ERROR_ACCESS_DENIED;
use windows::Win32::Security::Authorization::{
    ConvertSecurityDescriptorToStringSecurityDescriptorW, GetSecurityInfo, SE_KERNEL_OBJECT,
};
use windows::Win32::Security::{
    DACL_SECURITY_INFORMATION, OBJECT_SECURITY_INFORMATION, OWNER_SECURITY_INFORMATION,
};
use windows::core::PWSTR;

fn name(purpose: &str) -> String {
    format!("{NAME}test-{purpose}-{}", std::process::id())
}

fn user() -> &'static str {
    crate::recycle::user().unwrap()
}

/// A pipe as any program could create it, for as many as want to use it.
fn open_to_all(name: &str) -> OwnedHandle {
    let name = wide(name);
    // SAFETY: The name lives until the call returns; the handle gets one owner.
    unsafe {
        let pipe = CreateNamedPipeW(
            PCWSTR(name.as_ptr()),
            FILE_FLAGS_AND_ATTRIBUTES(FILE_FLAG_OVERLAPPED.0 | BOTH_WAYS),
            PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT,
            255,
            1 << 10,
            1 << 10,
            0,
            None,
        );
        assert!(!pipe.is_invalid(), "{}", io::Error::last_os_error());
        OwnedHandle::from_raw_handle(pipe.0)
    }
}

fn from_the_network(name: &str) -> io::Result<File> {
    let name = name.replacen(r"\\.\", r"\\localhost\", 1);
    OpenOptions::new().access_mode(USE).open(name)
}

/// The text of a security descriptor, where well-known users have short names.
fn text(descriptor: PSECURITY_DESCRIPTOR, what: OBJECT_SECURITY_INFORMATION) -> String {
    let mut text = PWSTR::null();
    // SAFETY: The descriptor is valid; the text is read, then freed once.
    unsafe {
        ConvertSecurityDescriptorToStringSecurityDescriptorW(
            descriptor,
            SDDL_REVISION_1,
            what,
            &mut text,
            None,
        )
        .unwrap();
        let read = text.to_string().unwrap();
        LocalFree(Some(HLOCAL(text.0.cast())));
        read
    }
}

#[test]
fn nobody_reaches_it_from_the_network() {
    let name = name("remote");
    let listening = listen(&name, user(), 1).unwrap();
    let refused = from_the_network(&name).err();
    assert!(refused.is_some());
    // From here it works, so the name was right.
    drop(open(&name).unwrap());
    drop(listening);
    // Any other pipe can be reached this way, at least where the computer shares files.
    let other = name.replace("remote", "any");
    let _any = open_to_all(&other);
    let reached = from_the_network(&other);
    assert!(
        reached.is_ok() || std::env::var_os("CI").is_none(),
        "{reached:?}"
    );
}

/// Somebody who creates the pipe first could decide who else uses it. Wine does not know this
/// flag, so there the test fails.
#[test]
fn a_pipe_that_is_there_already_is_not_joined() {
    let name = name("first");
    let stranger = open_to_all(&name);
    let refused = listen(&name, user(), 1).err().unwrap();
    assert!(is(&refused, ERROR_ACCESS_DENIED.0), "{refused}");
    drop(stranger);
    let listening = listen(&name, user(), 2).unwrap();
    assert_eq!(listening.len(), 2);
    assert!(listen(&name, user(), 2).is_err());
}

#[test]
fn only_the_user_and_administrators_have_rights() {
    let listening = listen(&name("rights"), user(), 1).unwrap();
    let mut descriptor = PSECURITY_DESCRIPTOR::default();
    // SAFETY: The pipe is open; the descriptor is freed below.
    unsafe {
        GetSecurityInfo(
            handle(&listening[0].pipe.pipe),
            SE_KERNEL_OBJECT,
            DACL_SECURITY_INFORMATION,
            None,
            None,
            None,
            None,
            Some(&mut descriptor),
        )
        .ok()
        .unwrap();
    }
    // Windows writes "all rights" for a file; Wine leaves the general form.
    let rights = text(descriptor, DACL_SECURITY_INFORMATION).replace(";GA;", ";FA;");
    // How Windows writes this user.
    let mut own = PSECURITY_DESCRIPTOR::default();
    let owner = wide(&format!("O:{}", user()));
    // SAFETY: The text ends with a zero; both descriptors are freed once.
    let own = unsafe {
        ConvertStringSecurityDescriptorToSecurityDescriptorW(
            PCWSTR(owner.as_ptr()),
            SDDL_REVISION_1,
            &mut own,
            None,
        )
        .unwrap();
        let read = text(own, OWNER_SECURITY_INFORMATION);
        LocalFree(Some(HLOCAL(own.0)));
        LocalFree(Some(HLOCAL(descriptor.0)));
        read.trim_start_matches("O:").to_owned()
    };
    // Nothing is inherited, the user has all rights, and administrators cannot create further
    // instances of the pipe.
    let wanted = format!("D:P(A;;FA;;;{own})(A;;{USE:#x};;;BA)");
    assert_eq!(rights, wanted);
}
