//! What Windows has to be asked for a drive to go: the device it is on, its medium, or the
//! image file behind it.
//!
//! All of these refuse while files are open; nothing is taken out by force.

use crate::blockers;
use crate::drives::{self, Device, Drive, Kind};
use crate::eject::{Ejectable, Refusal};
use crate::items;
use crate::native::{self, Handle};
use gf_contracts::ops::BlockingApp;
use gf_contracts::{ErrorCode, ErrorInfo};
use gf_runtime::Result;
use std::path::{Path, PathBuf};
use std::time::Duration;
use windows::Win32::Devices::DeviceAndDriverInstallation::{
    CM_DEVCAP_REMOVABLE, CM_GET_DEVICE_INTERFACE_LIST_PRESENT, CM_Get_DevNode_PropertyW,
    CM_Get_Device_Interface_List_SizeW, CM_Get_Device_Interface_ListW,
    CM_Get_Device_Interface_PropertyW, CM_Get_Parent, CM_LOCATE_DEVNODE_NORMAL, CM_Locate_DevNodeW,
    CM_Request_Device_EjectW, CONFIGRET, CR_ACCESS_DENIED, CR_REMOVE_VETOED, CR_SUCCESS,
    PNP_VETO_TYPE, PNP_VetoIllegalDeviceRequest, PNP_VetoInsufficientRights,
    PNP_VetoNonDisableable, PNP_VetoTypeUnknown,
};
use windows::Win32::Devices::Properties::{
    DEVPKEY_Device_Capabilities, DEVPKEY_Device_InstanceId, DEVPROPTYPE,
};
use windows::Win32::Foundation::{
    ERROR_ACCESS_DENIED, ERROR_NOT_READY, ERROR_SUCCESS, GENERIC_READ, GENERIC_WRITE, HANDLE,
};
use windows::Win32::Storage::FileSystem::{
    BusTypeSd, FILE_FLAGS_AND_ATTRIBUTES, FindFirstVolumeW, FindNextVolumeW, FindVolumeClose,
};
use windows::Win32::Storage::Vhd::{
    DETACH_VIRTUAL_DISK_FLAG_NONE, DetachVirtualDisk, OPEN_VIRTUAL_DISK_FLAG_NONE, OpenVirtualDisk,
    VIRTUAL_DISK_ACCESS_DETACH, VIRTUAL_DISK_ACCESS_READ, VIRTUAL_STORAGE_TYPE,
};
use windows::Win32::System::IO::DeviceIoControl;
use windows::Win32::System::Ioctl::{
    FSCTL_DISMOUNT_VOLUME, FSCTL_LOCK_VOLUME, GUID_DEVINTERFACE_DISK, IOCTL_STORAGE_EJECT_MEDIA,
    IOCTL_STORAGE_MEDIA_REMOVAL,
};
use windows::core::{HSTRING, PCWSTR};

type Asked = std::result::Result<(), Refusal>;

/// What goes, with all its drives.
pub struct Target {
    letters: Vec<char>,
    way: Way,
}

#[derive(Debug, PartialEq, Eq)]
enum Way {
    /// The device with this number in the tree of Windows.
    Device(u32),
    /// The disc or the card in a drive that stays.
    Medium,
    /// An image file, and the device that Windows shows for it when it is a disk.
    Image(PathBuf, Option<u32>),
}

impl Target {
    /// A drive, or an image file that is mounted.
    pub fn of(path: &Path) -> Result<Self> {
        let Some(drive) = Drive::of(path) else {
            return Self::of_image(path);
        };
        let letters = vec![drive.letter];
        let number = || Device::of_drive(drive.letter)?.number();
        match drive.kind {
            Kind::Disc => Ok(Self {
                letters,
                way: Way::Medium,
            }),
            Kind::Image => {
                let number = number().ok_or(ErrorCode::Unsupported)?;
                let disk = disks().into_iter().find(|disk| disk.number == number);
                Ok(Self {
                    letters: drives::on_disk(number).collect(),
                    way: Way::Device(disk.ok_or(ErrorCode::Unsupported)?.node),
                })
            }
            Kind::Removable => {
                let number = number().ok_or(ErrorCode::Unsupported)?;
                let itself = drives::bus(drive.letter) == Some(BusTypeSd);
                let disks: Vec<_> = disks().into_iter().map(|disk| disk.owned(itself)).collect();
                let (numbers, way) = way(number, &disks);
                let letters = numbers.into_iter().flat_map(drives::on_disk).collect();
                let target = Self { letters, way };
                target
                    .allowed(kind)
                    .then_some(target)
                    .ok_or_else(|| ErrorCode::Unsupported.into())
            }
            Kind::Missing => Err(ErrorCode::NotFound.into()),
            Kind::Fixed | Kind::System | Kind::Network | Kind::Other => {
                Err(ErrorCode::Unsupported.into())
            }
        }
    }

    fn of_image(path: &Path) -> Result<Self> {
        std::fs::metadata(path).map_err(|cause| ErrorInfo::from_io(&cause))?;
        let place = drives::physical_path(path).ok_or(ErrorCode::Unsupported)?;
        let number = Device::open(&place).and_then(|disk| disk.number());
        let number = number.ok_or(ErrorCode::Unsupported)?;
        let disk = disks().into_iter().find(|disk| disk.number == number);
        Ok(Self {
            letters: drives::on_disk(number).collect(),
            way: Way::Image(path.to_owned(), disk.map(|disk| disk.node)),
        })
    }

    pub fn letters(&self) -> &[char] {
        &self.letters
    }

    /// Windows may have been started from a disk like this.
    fn allowed(&self, kind: impl Fn(char) -> Option<Kind>) -> bool {
        let mut kinds = self.letters.iter().map(|&letter| kind(letter));
        kinds.all(|kind| kind.is_some_and(|kind| kind != Kind::System))
    }
}

fn kind(letter: char) -> Option<Kind> {
    Drive::of(Path::new(&native::root(letter))).map(|drive| drive.kind)
}

impl Ejectable for Target {
    fn eject(&self) -> Asked {
        match &self.way {
            Way::Device(node) => request(*node),
            Way::Medium => {
                let volumes = Volumes::of(&self.letters);
                eject_medium(&volumes.0, &Volume::open)
            }
            Way::Image(image, disk) => {
                // Windows knows best whether something on a disk is open.
                let asked = disk.map(request);
                if asked == Some(Err(Refusal::InUse)) {
                    return Err(Refusal::InUse);
                }
                if drives::physical_path(image).is_none() {
                    return Ok(());
                }
                let _volumes = lock_all(&Volumes::of(&self.letters).0, &Volume::open)?;
                detach(image)
            }
        }
    }

    fn blockers(&self) -> Vec<BlockingApp> {
        let patience = match self.way {
            Way::Device(_) => blockers::LOGGED,
            // Refused by the volume, which writes nothing down.
            Way::Medium | Way::Image(..) => Duration::ZERO,
        };
        blockers::of(&self.letters, patience)
    }
}

/// A disk in the tree of devices.
#[derive(Debug, Clone, Copy)]
struct Disk {
    number: (u32, u32),
    node: u32,
    /// A slot for cards, or a stick, which looks the same.
    removable_medium: bool,
}

/// With the device that is unplugged with it.
#[derive(Debug, Clone, Copy)]
struct Owned {
    disk: Disk,
    owner: Option<u32>,
}

impl Disk {
    /// The first device above the disk that can be unplugged. Behind it come hubs and docks,
    /// which carry other devices. `itself` is for cards in a slot of the computer.
    fn owned(self, itself: bool) -> Owned {
        // From a disk to the USB device with several functions that it belongs to.
        const LEVELS: usize = 3;
        let above = std::iter::successors(parent(self.node), |&node| parent(node)).take(LEVELS);
        let own = std::iter::once(self.node);
        let mut nodes: Box<dyn Iterator<Item = u32>> = if itself {
            Box::new(own)
        } else {
            Box::new(above.chain(own))
        };
        Owned {
            disk: self,
            owner: nodes.find(|&node| removable(node)),
        }
    }
}

/// The disks that go together with one of them, and how.
fn way(number: (u32, u32), disks: &[Owned]) -> (Vec<(u32, u32)>, Way) {
    let mine = disks.iter().find(|disk| disk.disk.number == number);
    let Some(owner) = mine.and_then(|disk| disk.owner) else {
        return (vec![number], Way::Medium);
    };
    let together = disks.iter().filter(|disk| disk.owner == Some(owner));
    let together: Vec<_> = together.map(|disk| disk.disk).collect();
    let slots = together.iter().filter(|disk| disk.removable_medium).count();
    if slots > 1 {
        // A reader for cards. Without it the other slots would be gone as well.
        return (vec![number], Way::Medium);
    }
    let numbers = together.iter().map(|disk| disk.number).collect();
    (numbers, Way::Device(owner))
}

fn disks() -> Vec<Disk> {
    interfaces()
        .iter()
        .filter_map(|interface| {
            let device = Device::open(interface)?;
            Some(Disk {
                number: device.number()?,
                node: node(interface)?,
                removable_medium: device.about()?.RemovableMedia,
            })
        })
        .collect()
}

/// Names under which the disks can be opened.
fn interfaces() -> Vec<String> {
    let (kind, present) = (
        &GUID_DEVINTERFACE_DISK,
        CM_GET_DEVICE_INTERFACE_LIST_PRESENT,
    );
    let mut length = 0;
    // SAFETY: `length` and the buffer live until the calls return.
    let list = unsafe {
        let sized = CM_Get_Device_Interface_List_SizeW(&mut length, kind, PCWSTR::null(), present);
        if sized != CR_SUCCESS {
            return Vec::new();
        }
        let mut list = vec![0; length as usize];
        let found = CM_Get_Device_Interface_ListW(kind, PCWSTR::null(), &mut list, present);
        if found != CR_SUCCESS {
            return Vec::new();
        }
        list
    };
    let names = list.split(|&unit| unit == 0);
    names
        .filter(|name| !name.is_empty())
        .map(String::from_utf16_lossy)
        .collect()
}

fn node(interface: &str) -> Option<u32> {
    let mut name = [0_u16; 512];
    let mut size = size_of_val(&name) as u32;
    let mut kind = DEVPROPTYPE::default();
    let mut node = 0;
    // SAFETY: everything that is passed lives until the calls return, and `size` is that of the
    // buffer.
    unsafe {
        let found = CM_Get_Device_Interface_PropertyW(
            &HSTRING::from(interface),
            &DEVPKEY_Device_InstanceId,
            &mut kind,
            Some(name.as_mut_ptr().cast()),
            &mut size,
            0,
        );
        if found != CR_SUCCESS {
            return None;
        }
        let located =
            CM_Locate_DevNodeW(&mut node, PCWSTR(name.as_ptr()), CM_LOCATE_DEVNODE_NORMAL);
        (located == CR_SUCCESS).then_some(node)
    }
}

fn parent(node: u32) -> Option<u32> {
    let mut parent = 0;
    // SAFETY: `parent` lives until the call returns.
    let found = unsafe { CM_Get_Parent(&mut parent, node, 0) };
    (found == CR_SUCCESS).then_some(parent)
}

fn removable(node: u32) -> bool {
    let mut capabilities = 0_u32;
    let mut size = size_of::<u32>() as u32;
    let mut kind = DEVPROPTYPE::default();
    // SAFETY: as in `node`.
    let found = unsafe {
        CM_Get_DevNode_PropertyW(
            node,
            &DEVPKEY_Device_Capabilities,
            &mut kind,
            Some((&raw mut capabilities).cast()),
            &mut size,
            0,
        )
    };
    found == CR_SUCCESS && capabilities & CM_DEVCAP_REMOVABLE.0 != 0
}

/// Windows asks everybody who uses the device, and takes it out when nobody objects.
fn request(node: u32) -> Asked {
    let mut veto = PNP_VETO_TYPE::default();
    let mut name = [0; 260];
    // SAFETY: `veto` and the buffer live until the call returns. With them Windows shows no
    // message of its own.
    let result = unsafe { CM_Request_Device_EjectW(node, Some(&mut veto), Some(&mut name), 0) };
    answer(result, veto)
}

fn answer(result: CONFIGRET, veto: PNP_VETO_TYPE) -> Asked {
    let never = [PNP_VetoIllegalDeviceRequest, PNP_VetoNonDisableable];
    if result == CR_SUCCESS && veto == PNP_VetoTypeUnknown {
        Ok(())
    } else if result == CR_ACCESS_DENIED || veto == PNP_VetoInsufficientRights {
        Err(ErrorCode::AccessDenied.into())
    } else if never.contains(&veto) {
        Err(ErrorCode::Unsupported.into())
    } else if result == CR_SUCCESS || result == CR_REMOVE_VETOED {
        Err(Refusal::InUse)
    } else {
        Err(ErrorCode::Unavailable.into())
    }
}

/// Part of a disk, a card or a disc, opened by this application alone.
trait Lockable: Sized {
    /// Works only while no file on it is open. Everything written is on the medium then. The
    /// lock ends with the value.
    fn lock(&self) -> Asked;
    /// Windows forgets what it knows about the volume. It reads it again at the next use.
    fn dismount(&self) -> Asked;
    /// The whole medium, with all volumes on it.
    fn eject(&self) -> Asked;
}

/// Locks all volumes before the first one changes. When one of them is in use, the others are
/// given back as they were.
fn lock_all<V: Lockable>(
    names: &[String],
    open: &dyn Fn(&str) -> std::result::Result<V, Refusal>,
) -> std::result::Result<Vec<V>, Refusal> {
    let mut volumes = Vec::new();
    for name in names {
        let volume = open(name)?;
        volume.lock()?;
        volumes.push(volume);
    }
    volumes.iter().try_for_each(Lockable::dismount)?;
    Ok(volumes)
}

fn eject_medium<V: Lockable>(
    names: &[String],
    open: &dyn Fn(&str) -> std::result::Result<V, Refusal>,
) -> Asked {
    let volumes = lock_all(names, open)?;
    let medium = volumes.first().ok_or(ErrorCode::NotFound)?;
    medium.eject()
}

/// Names under which volumes can be opened.
struct Volumes(Vec<String>);

impl Volumes {
    /// Of the drives, and of everything else on the same disks: a volume may have no letter,
    /// and files on it can be open all the same.
    fn of(letters: &[char]) -> Self {
        let number = |&letter: &char| Device::of_drive(letter)?.number();
        let disks: Vec<_> = letters.iter().filter_map(number).collect();
        let mut names: Vec<_> = volumes()
            .into_iter()
            .filter(|name| {
                let number = Device::open(name).and_then(|volume| volume.number());
                number.is_some_and(|number| disks.contains(&number))
            })
            .collect();
        if names.is_empty() {
            // Nothing says on which disk they are.
            names = letters
                .iter()
                .map(|letter| format!("\\\\.\\{letter}:"))
                .collect();
        }
        Self(names)
    }
}

/// All volumes, such as `\\?\Volume{…}`.
fn volumes() -> Vec<String> {
    let mut names = Vec::new();
    let mut name = [0; 64];
    // SAFETY: the buffer lives until the calls return; the handle is closed once.
    unsafe {
        let Ok(search) = FindFirstVolumeW(&mut name) else {
            return names;
        };
        loop {
            // With the backslash it would be the folder at the top.
            names.push(items::text(&name).trim_end_matches('\\').to_owned());
            if FindNextVolumeW(search, &mut name).is_err() {
                break;
            }
        }
        let _ = FindVolumeClose(search);
    }
    names
}

struct Volume(Handle);

impl Volume {
    fn open(name: &str) -> std::result::Result<Self, Refusal> {
        let name = HSTRING::from(name);
        let open = |access| Handle::open(&name, access, FILE_FLAGS_AND_ATTRIBUTES(0));
        // Discs can only be read.
        let volume = open(GENERIC_READ.0 | GENERIC_WRITE.0).or_else(|_| open(GENERIC_READ.0));
        volume.map(Self).map_err(|cause| failed(&cause))
    }

    fn control(&self, code: u32, input: &[u8]) -> windows::core::Result<()> {
        let pointer = (!input.is_empty()).then_some(input.as_ptr().cast());
        // SAFETY: the input lives until the call returns, and its size is passed.
        unsafe {
            DeviceIoControl(
                self.0.0,
                code,
                pointer,
                input.len() as u32,
                None,
                0,
                Some(&mut 0),
                None,
            )
        }
    }
}

fn failed(cause: &windows::core::Error) -> Refusal {
    Refusal::Failed(items::error(cause))
}

/// Without a disc there is nothing to lock, and the tray can still be opened.
fn unless_empty(result: windows::core::Result<()>) -> windows::core::Result<()> {
    result.or_else(|cause| {
        if cause.code() == ERROR_NOT_READY.to_hresult() {
            Ok(())
        } else {
            Err(cause)
        }
    })
}

impl Lockable for Volume {
    fn lock(&self) -> Asked {
        unless_empty(self.control(FSCTL_LOCK_VOLUME, &[])).map_err(|cause| {
            if cause.code() == ERROR_ACCESS_DENIED.to_hresult() {
                Refusal::InUse
            } else {
                failed(&cause)
            }
        })
    }

    fn dismount(&self) -> Asked {
        unless_empty(self.control(FSCTL_DISMOUNT_VOLUME, &[])).map_err(|cause| failed(&cause))
    }

    fn eject(&self) -> Asked {
        // 0 unlocks the tray. Not every drive knows this.
        let _ = self.control(IOCTL_STORAGE_MEDIA_REMOVAL, &[0]);
        self.control(IOCTL_STORAGE_EJECT_MEDIA, &[])
            .map_err(|cause| failed(&cause))
    }
}

/// Needs administrator rights for disks, not for discs.
fn detach(image: &Path) -> Asked {
    let any = VIRTUAL_STORAGE_TYPE::default();
    let name = HSTRING::from(image.as_os_str());
    let mut result = ERROR_ACCESS_DENIED;
    // ISO images can only be opened for reading, which includes the right to detach them.
    for access in [VIRTUAL_DISK_ACCESS_DETACH, VIRTUAL_DISK_ACCESS_READ] {
        let mut disk = HANDLE::default();
        // SAFETY: everything that is passed lives until the calls return.
        result = unsafe {
            OpenVirtualDisk(
                &any,
                &name,
                access,
                OPEN_VIRTUAL_DISK_FLAG_NONE,
                None,
                &mut disk,
            )
        };
        if result == ERROR_SUCCESS {
            let disk = Handle(disk);
            // SAFETY: as above.
            result = unsafe { DetachVirtualDisk(disk.0, DETACH_VIRTUAL_DISK_FLAG_NONE, 0) };
        }
        if result == ERROR_SUCCESS {
            return Ok(());
        }
    }
    Err(Refusal::Failed(items::error(&result.to_hresult().into())))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use windows::Win32::Devices::DeviceAndDriverInstallation::{
        CR_NO_SUCH_DEVNODE, PNP_VetoOutstandingOpen,
    };

    fn disk(number: u32, owner: Option<u32>, removable_medium: bool) -> Owned {
        let disk = Disk {
            number: (7, number),
            node: 100 + number,
            removable_medium,
        };
        Owned { disk, owner }
    }

    #[test]
    fn a_device_goes_with_all_its_disks() {
        let disks = [
            disk(0, None, false),
            disk(1, Some(10), true),
            disk(2, Some(20), false),
            disk(3, Some(20), false),
        ];
        assert_eq!(way((7, 1), &disks), (vec![(7, 1)], Way::Device(10)));
        let both = vec![(7, 2), (7, 3)];
        assert_eq!(way((7, 3), &disks), (both, Way::Device(20)));
    }

    #[test]
    fn a_reader_stays_when_a_card_goes() {
        let disks = [disk(1, Some(10), true), disk(2, Some(10), true)];
        assert_eq!(way((7, 2), &disks), (vec![(7, 2)], Way::Medium));
        // Windows shows no device to unplug.
        assert_eq!(way((7, 0), &[disk(0, None, true)]).1, Way::Medium);
    }

    #[test]
    fn answers_of_windows_are_told_apart() {
        for (result, veto, expected) in [
            (CR_SUCCESS, PNP_VetoTypeUnknown, Ok(())),
            (
                CR_REMOVE_VETOED,
                PNP_VetoOutstandingOpen,
                Err(Refusal::InUse),
            ),
            (CR_SUCCESS, PNP_VetoOutstandingOpen, Err(Refusal::InUse)),
            (
                CR_REMOVE_VETOED,
                PNP_VetoInsufficientRights,
                Err(ErrorCode::AccessDenied.into()),
            ),
            (
                CR_REMOVE_VETOED,
                PNP_VetoIllegalDeviceRequest,
                Err(ErrorCode::Unsupported.into()),
            ),
            (
                CR_NO_SUCH_DEVNODE,
                PNP_VetoTypeUnknown,
                Err(ErrorCode::Unavailable.into()),
            ),
        ] {
            assert_eq!(answer(result, veto), expected);
        }
    }

    #[test]
    fn a_disk_with_windows_on_it_stays() {
        let target = |letters: &[char]| Target {
            letters: letters.to_vec(),
            way: Way::Medium,
        };
        let kind = |letter| match letter {
            'C' => Some(Kind::System),
            'E' | 'F' => Some(Kind::Removable),
            _ => None,
        };
        assert!(target(&['E', 'F']).allowed(kind));
        assert!(!target(&['E', 'C']).allowed(kind));
        assert!(!target(&['E', 'X']).allowed(kind));
        let system = std::env::var("SystemDrive").unwrap();
        let letter = system.chars().next().unwrap();
        assert!(!target(&[letter]).allowed(super::kind));
    }

    /// Volumes that exist only here. What `refuses` names fails.
    struct Pretended<'a> {
        name: String,
        refuses: &'a str,
        log: &'a RefCell<Vec<String>>,
    }

    impl Pretended<'_> {
        fn ask(&self, what: &str) -> Asked {
            let asked = format!("{what} {}", self.name);
            let refused = asked == self.refuses;
            self.log.borrow_mut().push(asked);
            if refused { Err(Refusal::InUse) } else { Ok(()) }
        }
    }

    impl Lockable for Pretended<'_> {
        fn lock(&self) -> Asked {
            self.ask("lock")
        }
        fn dismount(&self) -> Asked {
            self.ask("dismount")
        }
        fn eject(&self) -> Asked {
            self.ask("eject")
        }
    }

    impl Drop for Pretended<'_> {
        fn drop(&mut self) {
            self.log.borrow_mut().push(format!("unlock {}", self.name));
        }
    }

    #[test]
    fn a_medium_goes_once_and_only_when_all_of_it_is_free() {
        let run = |refuses| {
            let log = RefCell::default();
            let open = |name: &str| {
                Ok(Pretended {
                    name: name.into(),
                    refuses,
                    log: &log,
                })
            };
            let asked = eject_medium(&["E".to_owned(), "F".to_owned()], &open);
            (asked, log.take())
        };
        let unlocked = ["unlock E", "unlock F"];
        let all = ["lock E", "lock F", "dismount E", "dismount F", "eject E"];
        let (asked, log) = run("");
        assert_eq!(asked, Ok(()));
        assert_eq!(log, [&all[..], &unlocked].concat());
        // Something is open on the second one: nothing has happened to the first.
        let (asked, mut log) = run("lock F");
        assert_eq!(asked, Err(Refusal::InUse));
        log.sort_unstable();
        assert_eq!(log, ["lock E", "lock F", "unlock E", "unlock F"]);
        let (asked, log) = run("dismount F");
        assert_eq!(asked, Err(Refusal::InUse));
        assert_eq!(log, [&all[..4], &unlocked].concat());
        let nothing = eject_medium::<Pretended>(&[], &|_| unreachable!());
        assert_eq!(nothing, Err(ErrorCode::NotFound.into()));
    }

    /// Only looks; nothing is asked to go.
    #[test]
    fn the_drive_with_windows_is_never_a_target() {
        let system = std::env::var("SystemDrive").unwrap();
        let target = Target::of(Path::new(&system)).map(|target| target.way);
        assert_eq!(target.unwrap_err().code, ErrorCode::Unsupported);
        for disk in disks() {
            assert_ne!(disk.node, 0);
        }
    }
}
