//! Who may do what with an item. Only reads; permissions are changed in the dialog of Windows.

use crate::asked::Asked;
use crate::items;
use crate::native::{Handle, verbatim};
use gf_contracts::shell::{GetPermissions, PermissionEntry, Permissions, Rights};
use gf_contracts::{ErrorCode, ErrorInfo, path_text};
use gf_runtime::{Builder, CancelToken, Result};
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{
    GENERIC_ALL, GENERIC_EXECUTE, GENERIC_READ, GENERIC_WRITE, HLOCAL, LocalFree, MAX_PATH,
};
use windows::Win32::Security::Authorization::{
    ConvertSidToStringSidW, GetNamedSecurityInfoW, SE_FILE_OBJECT,
};
use windows::Win32::Security::{
    ACCESS_ALLOWED_ACE, ACE_HEADER, ACL, CONTAINER_INHERIT_ACE, DACL_SECURITY_INFORMATION, GetAce,
    GetLengthSid, INHERIT_ONLY_ACE, INHERITED_ACE, LookupAccountSidW, OBJECT_INHERIT_ACE,
    OWNER_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR, PSID, SID_NAME_USE,
};
use windows::Win32::Storage::FileSystem::{
    FILE_ALL_ACCESS, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_NO_RECALL, FILE_GENERIC_EXECUTE,
    FILE_GENERIC_READ, FILE_GENERIC_WRITE, GetVolumeInformationW, GetVolumePathNameW, SYNCHRONIZE,
    WRITE_DAC,
};
use windows::core::PWSTR;

pub fn register(builder: &mut Builder, asked: &Asked) {
    let asked = asked.clone();
    builder.command::<GetPermissions>(move |context, params| {
        let path = context.path_of(&params.item)?;
        asked.answer::<GetPermissions>(context, None, move |stop| permissions(&path, stop))
    });
}

fn permissions(path: &Path, stop: &CancelToken) -> Result<Permissions> {
    let name = verbatim(path);
    let metadata =
        std::fs::metadata(path).map_err(|cause| ErrorInfo::from_io(&cause).at(path_text(path)))?;
    if !kept_on(path) {
        return Err(ErrorInfo::from(ErrorCode::Unsupported).at(path_text(path)));
    }
    let mut owner = PSID::default();
    let mut list = std::ptr::null_mut();
    let mut descriptor = Descriptor::default();
    // SAFETY: all targets live until the call returns. `owner` and `list` point into the
    // descriptor, which is freed at the end of this function.
    unsafe {
        GetNamedSecurityInfoW(
            &name,
            SE_FILE_OBJECT,
            OWNER_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION,
            Some(&mut owner),
            None,
            Some(&mut list),
            None,
            &mut descriptor.0,
        )
    }
    .ok()
    .map_err(|cause| items::error_at(&cause, path))?;
    // Asks only whether it would be allowed.
    let flags = FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_NO_RECALL;
    let can_change = Handle::open(&name, WRITE_DAC.0, flags).is_ok();
    // SAFETY: both point into the descriptor, which still lives.
    let (owner, list) = unsafe {
        let owner = (!owner.0.is_null()).then(|| Sid::copy(owner));
        (owner, aces(list))
    };
    let all = list.iter().map(|ace| &ace.account).chain(&owner);
    let names = names(all.cloned().collect(), account, PATIENCE, stop);
    stop.check()?;
    Ok(Permissions {
        owner: owner.map(|owner| name_of(&names, &owner)),
        entries: combine(&list, &names, metadata.is_dir()),
        can_change,
    })
}

/// How long names are waited for. Those of a domain come from its server, which may be out of
/// reach; the entries then show the identifiers.
const PATIENCE: Duration = Duration::from_secs(2);

type Names = HashMap<Sid, String>;

fn name_of(names: &Names, account: &Sid) -> String {
    names
        .get(account)
        .cloned()
        .unwrap_or_else(|| account.to_string())
}

/// Asks once for every account, and for several at once: one that takes long does not keep the
/// others.
fn names(
    accounts: HashSet<Sid>,
    ask: fn(&Sid) -> Option<String>,
    patience: Duration,
    stop: &CancelToken,
) -> Names {
    const THREADS: usize = 8;
    const NOTICE: Duration = Duration::from_millis(50);
    let start = Instant::now();
    let (send, answers) = mpsc::channel();
    let threads = accounts.len().min(THREADS);
    let accounts = Arc::new(Mutex::new(accounts.into_iter()));
    for _ in 0..threads {
        let (accounts, send) = (accounts.clone(), send.clone());
        let next = move || accounts.lock().ok()?.next();
        std::thread::spawn(move || {
            while let Some(account) = next() {
                let name = ask(&account);
                if send.send((account, name)).is_err() {
                    return;
                }
            }
        });
    }
    drop(send);
    let mut names = Names::new();
    while !stop.is_cancelled() && start.elapsed() < patience {
        match answers.recv_timeout(NOTICE) {
            Ok((account, Some(name))) => {
                names.insert(account, name);
            }
            Ok((_, None)) | Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }
    }
    names
}

/// Whether the file system of an item keeps permissions. FAT and most cameras do not.
fn kept_on(path: &Path) -> bool {
    const FILE_PERSISTENT_ACLS: u32 = 8;
    let mut volume = [0; MAX_PATH as usize + 1];
    let mut flags = 0;
    // SAFETY: the texts and `flags` live until the calls return.
    let known = unsafe {
        GetVolumePathNameW(&verbatim(path), &mut volume).and_then(|()| {
            let volume = windows::core::PCWSTR(volume.as_ptr());
            GetVolumeInformationW(volume, None, None, None, Some(&mut flags), None)
        })
    };
    // A server that does not say may still have them.
    known.is_err() || flags & FILE_PERSISTENT_ACLS != 0
}

/// Allocated by Windows for the caller.
#[derive(Default)]
struct Descriptor(PSECURITY_DESCRIPTOR);

impl Drop for Descriptor {
    fn drop(&mut self) {
        // SAFETY: allocated with `LocalAlloc`, freed once.
        unsafe { LocalFree(Some(HLOCAL(self.0.0))) };
    }
}

/// Identifier of an account, on its own memory and aligned as Windows needs it.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct Sid(Vec<u32>);

impl Sid {
    /// The account "Everyone", S-1-1-0.
    fn everyone() -> Self {
        Self(vec![u32::from_ne_bytes([1, 1, 0, 0]), 0x0100_0000, 0])
    }

    /// # Safety
    /// `sid` must be a valid identifier.
    unsafe fn copy(sid: PSID) -> Self {
        // SAFETY: valid, as the caller promises. The entry of a list may lie anywhere.
        unsafe {
            let words = GetLengthSid(sid) as usize / 4;
            let start = sid.0.cast::<u32>();
            Self(
                (0..words)
                    .map(|word| start.add(word).read_unaligned())
                    .collect(),
            )
        }
    }

    fn pointer(&self) -> PSID {
        PSID(self.0.as_ptr().cast_mut().cast())
    }
}

impl std::fmt::Display for Sid {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mut text = PWSTR::null();
        // SAFETY: a valid identifier; the text is freed once after its last use.
        unsafe {
            if ConvertSidToStringSidW(self.pointer(), &mut text).is_err() {
                return Ok(());
            }
            let copy = text.to_string().unwrap_or_default();
            LocalFree(Some(HLOCAL(text.0.cast())));
            f.write_str(&copy)
        }
    }
}

/// One entry of a list, before its account has a name.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Ace {
    account: Sid,
    allow: bool,
    mask: u32,
    flags: u32,
}

/// # Safety
/// `list` must be null or a valid list.
unsafe fn aces(list: *const ACL) -> Vec<Ace> {
    const ALLOWED: u8 = 0;
    const DENIED: u8 = 1;
    /// The same with a condition behind the account.
    const ALLOWED_IF: u8 = 9;
    const DENIED_IF: u8 = 10;
    // SAFETY: valid, as the caller promises.
    let Some(head) = (unsafe { list.as_ref() }) else {
        // No list at all protects nothing.
        return vec![Ace {
            account: Sid::everyone(),
            allow: true,
            mask: FILE_ALL_ACCESS.0,
            flags: (OBJECT_INHERIT_ACE | CONTAINER_INHERIT_ACE).0,
        }];
    };
    let mut found = Vec::new();
    for index in 0..u32::from(head.AceCount) {
        let mut entry = std::ptr::null_mut();
        // SAFETY: the list is valid; Windows checks the number. The kinds below begin like
        // `ACCESS_ALLOWED_ACE`, whose identifier lies at `SidStart`.
        unsafe {
            if GetAce(list, index, &mut entry).is_err() {
                continue;
            }
            let header = &*entry.cast::<ACE_HEADER>();
            let allow = match header.AceType {
                ALLOWED | ALLOWED_IF => true,
                DENIED | DENIED_IF => false,
                _ => continue,
            };
            let entry = entry.cast::<ACCESS_ALLOWED_ACE>();
            found.push(Ace {
                account: Sid::copy(PSID((&raw mut (*entry).SidStart).cast())),
                allow,
                mask: (*entry).Mask,
                flags: u32::from(header.AceFlags),
            });
        }
    }
    found
}

/// Windows often writes what is one line in its dialog as two entries: one for the folder and
/// one for the contents.
fn combine(list: &[Ace], names: &Names, folder: bool) -> Vec<PermissionEntry> {
    let mut entries: Vec<PermissionEntry> = Vec::new();
    for ace in list {
        let entry = PermissionEntry {
            name: name_of(names, &ace.account),
            allow: ace.allow,
            rights: rights(ace.mask, ace.flags, folder),
            inherited: ace.flags & INHERITED_ACE.0 != 0,
            here: ace.flags & INHERIT_ONLY_ACE.0 == 0,
            contents: folder && ace.flags & (OBJECT_INHERIT_ACE | CONTAINER_INHERIT_ACE).0 != 0,
        };
        // An entry for contents that a file cannot have says nothing about it.
        if !entry.here && !entry.contents {
            continue;
        }
        let same = entries.iter_mut().find(|known| {
            let key = |entry: &PermissionEntry| (entry.allow, entry.rights, entry.inherited);
            known.name == entry.name && key(known) == key(&entry)
        });
        match same {
            Some(known) => {
                known.here |= entry.here;
                known.contents |= entry.contents;
            }
            None => entries.push(entry),
        }
    }
    entries
}

fn rights(mask: u32, flags: u32, folder: bool) -> Rights {
    /// Delete the item, but not everything in it.
    const DELETE: u32 = 0x0001_0000;
    let read = FILE_GENERIC_READ.0;
    let write = FILE_GENERIC_WRITE.0;
    let execute = read | FILE_GENERIC_EXECUTE.0;
    let mut mask = mask;
    for (generic, meaning) in [
        (GENERIC_ALL.0, FILE_ALL_ACCESS.0),
        (GENERIC_READ.0, read),
        (GENERIC_WRITE.0, write),
        (GENERIC_EXECUTE.0, FILE_GENERIC_EXECUTE.0),
    ] {
        if mask & generic != 0 {
            mask = mask & !generic | meaning;
        }
    }
    // Every handle needs these two, so entries often leave them out: waiting, and reading the
    // permissions.
    let plain = |mask: u32| mask & !SYNCHRONIZE.0;
    let only_folders = flags & CONTAINER_INHERIT_ACE.0 != 0 && flags & OBJECT_INHERIT_ACE.0 == 0;
    match plain(mask) {
        all if all == plain(FILE_ALL_ACCESS.0) => Rights::FullControl,
        some if some == plain(execute | write | DELETE) => Rights::Modify,
        some if some == plain(execute) && folder && only_folders => Rights::ListFolderContents,
        some if some == plain(execute) => Rights::ReadAndExecute,
        some if some == plain(read) => Rights::Read,
        // The dialog writes it without reading the permissions.
        some if some | READ_CONTROL == plain(write) => Rights::Write,
        _ => Rights::Special,
    }
}

const READ_CONTROL: u32 = 0x0002_0000;

/// `Domain\Name`. This may ask a server.
fn account(sid: &Sid) -> Option<String> {
    let (mut name, mut domain) = ([0; 256], [0; 256]);
    let (mut name_size, mut domain_size) = (256, 256);
    let mut kind = SID_NAME_USE::default();
    // SAFETY: the buffers have the sizes that are given and live until the call returns, as does
    // the identifier.
    unsafe {
        LookupAccountSidW(
            None,
            sid.pointer(),
            Some(PWSTR(name.as_mut_ptr())),
            &mut name_size,
            Some(PWSTR(domain.as_mut_ptr())),
            &mut domain_size,
            &mut kind,
        )
    }
    .ok()?;
    let (name, domain) = (items::text(&name), items::text(&domain));
    Some(match (name.is_empty(), domain.is_empty()) {
        (_, true) => name,
        (true, false) => domain,
        (false, false) => format!("{domain}\\{name}"),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::Folder;
    use std::path::PathBuf;
    use windows::Win32::Security::Authorization::{
        ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
    };
    use windows::Win32::Security::GetSecurityDescriptorDacl;
    use windows::core::{BOOL, HSTRING};

    /// Entries of a list in the text form of Windows, such as `D:(A;;FA;;;BA)`.
    fn read(text: &str, folder: bool) -> Vec<PermissionEntry> {
        let mut descriptor = Descriptor::default();
        let (mut list, mut present, mut default) = (std::ptr::null_mut(), BOOL(0), BOOL(0));
        // SAFETY: all targets live until the calls return; the list is part of the descriptor.
        unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                &HSTRING::from(text),
                SDDL_REVISION_1,
                &mut descriptor.0,
                None,
            )
            .unwrap();
            GetSecurityDescriptorDacl(descriptor.0, &mut present, &mut list, &mut default).unwrap();
            named(&aces(list), folder)
        }
    }

    fn named(list: &[Ace], folder: bool) -> Vec<PermissionEntry> {
        let accounts = list.iter().map(|ace| ace.account.clone()).collect();
        let names = names(accounts, account, PATIENCE, &CancelToken::new());
        combine(list, &names, folder)
    }

    fn levels(text: &str) -> Vec<Rights> {
        read(text, true).iter().map(|entry| entry.rights).collect()
    }

    #[test]
    fn entries_have_the_levels_of_the_dialog() {
        let cases = [
            ("FA", Rights::FullControl),
            ("GA", Rights::FullControl),
            ("0x1301bf", Rights::Modify),
            ("0x1200a9", Rights::ReadAndExecute),
            ("FR", Rights::Read),
            ("GR", Rights::Read),
            ("FW", Rights::Write),
            ("0x100116", Rights::Write),
            ("0x12019f", Rights::Special),
            ("DC", Rights::Special),
        ];
        for (mask, expected) in cases {
            assert_eq!(levels(&format!("D:(A;;{mask};;;BA)")), [expected], "{mask}");
        }
        assert_eq!(
            levels("D:(A;CI;0x1200a9;;;BA)"),
            [Rights::ListFolderContents]
        );
        assert_eq!(levels("D:(A;OICI;0x1200a9;;;BA)"), [Rights::ReadAndExecute]);
    }

    #[test]
    fn two_entries_for_one_line_of_the_dialog_become_one() {
        let found = read("D:(D;;FW;;;WD)(A;ID;FA;;;BA)(A;OICIIOID;GA;;;BA)", true);
        assert_eq!(found.len(), 2);
        assert!(!found[0].allow && found[0].here && !found[0].contents && !found[0].inherited);
        assert!(found[1].allow && found[1].here && found[1].contents && found[1].inherited);
        // For a file, the part for contents means nothing.
        let found = read("D:(A;OICIIO;GA;;;BA)", false);
        assert_eq!(found, []);
    }

    #[test]
    fn an_account_without_a_name_keeps_its_identifier() {
        let sid = "S-1-5-21-1-2-3-4711";
        let found = read(&format!("D:(A;;FA;;;{sid})"), false);
        assert_eq!(found[0].name, sid);
    }

    #[test]
    fn no_list_gives_everybody_everything_and_an_empty_one_nothing() {
        // SAFETY: null stands for no list.
        let open = named(&unsafe { aces(std::ptr::null()) }, true);
        assert_eq!(open.len(), 1);
        assert_eq!(open[0].rights, Rights::FullControl);
        assert!(!open[0].name.is_empty());
        assert_eq!(Sid::everyone().to_string(), "S-1-1-0");
        assert_eq!(read("D:", true), []);
    }

    #[test]
    fn an_own_file_can_be_changed_and_a_missing_one_is_named() {
        let folder = Folder::new("permissions");
        let permissions = |path: &Path| permissions(path, &CancelToken::new());
        let found = permissions(&folder.file("说明.txt", b"")).unwrap();
        assert!(found.can_change);
        assert!(found.owner.is_some_and(|name| !name.is_empty()));
        assert!(!found.entries.is_empty());
        assert!(permissions(&folder.long_file()).is_ok());
        let gone: PathBuf = folder.path().join("没有");
        let error = permissions(&gone).unwrap_err();
        assert_eq!(error.code, ErrorCode::NotFound);
        assert_eq!(error.path, Some(path_text(&gone)));
    }

    fn numbered(numbers: impl Iterator<Item = u32>) -> HashSet<Sid> {
        let sid = |number| Sid(vec![u32::from_ne_bytes([1, 1, 0, 0]), 0x0500_0000, number]);
        numbers.map(sid).collect()
    }

    #[test]
    fn a_name_that_does_not_come_keeps_nobody_waiting() {
        // Every third account belongs to a server that does not answer.
        let ask = |account: &Sid| {
            if account.0[2].is_multiple_of(3) {
                std::thread::sleep(Duration::from_secs(3));
            }
            Some(account.0[2].to_string())
        };
        let start = Instant::now();
        let patience = Duration::from_millis(300);
        let found = names(numbered(1..=12), ask, patience, &CancelToken::new());
        assert!(start.elapsed() < patience + Duration::from_millis(200));
        assert_eq!(found.len(), 8);
        let missing = numbered(3..=3).into_iter().next().unwrap();
        assert_eq!(name_of(&found, &missing), "S-1-5-3");
        // Nobody waits any more.
        let stop = CancelToken::new();
        stop.cancel();
        let start = Instant::now();
        names(numbered(3..=3), ask, Duration::from_secs(3), &stop);
        assert!(start.elapsed() < Duration::from_millis(200));
    }

    #[test]
    fn an_account_is_asked_for_once() {
        static ASKED: Mutex<Vec<u32>> = Mutex::new(Vec::new());
        let ask = |account: &Sid| {
            ASKED.lock().unwrap().push(account.0[2]);
            Some(String::from("Ann"))
        };
        let account = numbered(7..=7).into_iter().next().unwrap();
        let ace = |allow| Ace {
            account: account.clone(),
            allow,
            mask: FILE_ALL_ACCESS.0,
            flags: 0,
        };
        let list = [ace(false), ace(true), ace(true)];
        let accounts = list.iter().map(|ace| ace.account.clone()).collect();
        let names = names(accounts, ask, PATIENCE, &CancelToken::new());
        assert_eq!(*ASKED.lock().unwrap(), [7]);
        let entries = combine(&list, &names, false);
        assert_eq!(entries.len(), 2);
        assert!(entries.iter().all(|entry| entry.name == "Ann"));
    }
}
