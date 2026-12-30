//! What Windows does for the local model. Elsewhere there is just enough to run the tests.

#[cfg(not(windows))]
pub use elsewhere::*;
#[cfg(windows)]
pub use of_windows::*;

#[cfg(windows)]
mod of_windows {
    use crate::local::catalog::Mirror;
    use std::fs::File;
    use std::io;
    use std::net::Ipv4Addr;
    use std::os::windows::ffi::OsStrExt;
    use std::os::windows::fs::OpenOptionsExt;
    use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
    use std::path::Path;
    use std::process::Child;
    use windows::Win32::Foundation::{ERROR_INSUFFICIENT_BUFFER, HANDLE};
    use windows::Win32::Globalization::GetUserDefaultGeoName;
    use windows::Win32::NetworkManagement::IpHelper::{
        GetExtendedTcpTable, MIB_TCPROW_OWNER_PID, TCP_TABLE_OWNER_PID_LISTENER,
    };
    use windows::Win32::Networking::WinSock::AF_INET;
    use windows::Win32::Security::Cryptography::{
        BCRYPT_HASH_HANDLE, BCRYPT_SHA256_ALG_HANDLE, BCRYPT_USE_SYSTEM_PREFERRED_RNG,
        BCryptCreateHash, BCryptDestroyHash, BCryptFinishHash, BCryptGenRandom, BCryptHashData,
    };
    use windows::Win32::Storage::FileSystem::{FILE_SHARE_READ, GetDiskFreeSpaceExW};
    use windows::Win32::System::Diagnostics::Debug::{
        GetErrorMode, SEM_FAILCRITICALERRORS, SEM_NOGPFAULTERRORBOX, SetErrorMode,
        THREAD_ERROR_MODE,
    };
    use windows::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
        JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
        SetInformationJobObject,
    };
    use windows::core::PCWSTR;

    /// Bytes that the user may still write to the disk of `folder`.
    pub fn free_space(folder: &Path) -> Option<u64> {
        let wide: Vec<u16> = folder.as_os_str().encode_wide().chain([0]).collect();
        let mut free = 0;
        // SAFETY: `wide` ends with zero, and both live through the call.
        unsafe { GetDiskFreeSpaceExW(PCWSTR(wide.as_ptr()), Some(&mut free), None, None) }.ok()?;
        Some(free)
    }

    /// Others can read and run the file, but not change, rename or delete it while it is open.
    pub fn open_unchanging(path: &Path) -> io::Result<File> {
        File::options()
            .read(true)
            .share_mode(FILE_SHARE_READ.0)
            .open(path)
    }

    /// For the start of a program. It inherits the error mode, so that Windows ends it when a
    /// library is blocked or missing, and does not show a dialog and wait.
    pub fn quietly<T>(start: impl FnOnce() -> T) -> T {
        // SAFETY: Plain values. Other threads see the mode for a moment, which only keeps them
        // from showing such dialogs as well.
        unsafe {
            let before = THREAD_ERROR_MODE(GetErrorMode());
            SetErrorMode(before | SEM_FAILCRITICALERRORS | SEM_NOGPFAULTERRORBOX);
            let result = start();
            SetErrorMode(before);
            result
        }
    }

    /// The mirror that is probably the faster one, by the region set in Windows.
    pub fn nearest() -> Mirror {
        let mut name = [0; 16];
        // SAFETY: The buffer carries its length.
        let length = unsafe { GetUserDefaultGeoName(&mut name) };
        let name = name.get(..usize::try_from(length).unwrap_or(0));
        let china = [u16::from(b'C'), u16::from(b'N'), 0];
        if name.is_some_and(|name| name == china) {
            Mirror::ModelScope
        } else {
            Mirror::HuggingFace
        }
    }

    /// Fit for a key.
    pub fn random() -> io::Result<[u8; 32]> {
        let mut bytes = [0; 32];
        // SAFETY: The buffer carries its length.
        unsafe { BCryptGenRandom(None, &mut bytes, BCRYPT_USE_SYSTEM_PREFERRED_RNG) }.ok()?;
        Ok(bytes)
    }

    pub struct Sha256(BCRYPT_HASH_HANDLE);

    // SAFETY: The handle may be used by any thread, by one at a time.
    unsafe impl Send for Sha256 {}

    impl Sha256 {
        pub fn new() -> io::Result<Self> {
            let mut hash = BCRYPT_HASH_HANDLE::default();
            // SAFETY: `hash` receives a handle that nothing else owns.
            unsafe { BCryptCreateHash(BCRYPT_SHA256_ALG_HANDLE, &mut hash, None, None, 0) }.ok()?;
            Ok(Self(hash))
        }

        pub fn add(&mut self, bytes: &[u8]) -> io::Result<()> {
            // SAFETY: The handle is open as long as `self`.
            unsafe { BCryptHashData(self.0, bytes, 0) }.ok()?;
            Ok(())
        }

        pub fn finish(self) -> io::Result<[u8; 32]> {
            let mut digest = [0; 32];
            // SAFETY: The handle is open; it is not used again.
            unsafe { BCryptFinishHash(self.0, &mut digest, 0) }.ok()?;
            Ok(digest)
        }
    }

    impl Drop for Sha256 {
        fn drop(&mut self) {
            // SAFETY: Closes the handle that `new` opened, once.
            let _ = unsafe { BCryptDestroyHash(self.0) };
        }
    }

    /// Whether this process, and no other, waits for connections on this port of 127.0.0.1.
    pub fn listens(process: u32, port: u16) -> bool {
        let mut table: Vec<u32> = Vec::new();
        // The table can grow between two calls.
        for _ in 0..5 {
            let mut size = size_of_val(table.as_slice()) as u32;
            // SAFETY: The table has `size` bytes and is aligned for its rows of `u32`.
            let result = unsafe {
                GetExtendedTcpTable(
                    Some(table.as_mut_ptr().cast()),
                    &mut size,
                    false,
                    u32::from(AF_INET.0),
                    TCP_TABLE_OWNER_PID_LISTENER,
                    0,
                )
            };
            if result == ERROR_INSUFFICIENT_BUFFER.0 {
                table = vec![0; (size as usize).div_ceil(4) + 64];
                continue;
            }
            if result != 0 {
                return false;
            }
            const ROW: usize = size_of::<MIB_TCPROW_OWNER_PID>() / 4;
            let Some((&count, rows)) = table.split_first() else {
                return false;
            };
            let home = u32::from_ne_bytes(Ipv4Addr::LOCALHOST.octets());
            let mut owners = (rows.as_chunks::<ROW>().0.iter().take(count as usize))
                // The port is in network order.
                .filter(|[_, address, at, ..]| *address == home && u16::from_be(*at as u16) == port)
                .map(|[.., owner]| *owner)
                .peekable();
            return owners.peek().is_some() && owners.all(|owner| owner == process);
        }
        false
    }

    /// Its processes end when it is dropped, and also when the application crashes, because
    /// Windows closes the handle then.
    pub struct Job {
        _handle: OwnedHandle,
    }

    impl Job {
        pub fn around(child: &Child) -> io::Result<Self> {
            let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
            limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            // SAFETY: The new handle has no other owner and is not inherited by processes. The
            // structure lives through the call and its size is given.
            unsafe {
                let job = CreateJobObjectW(None, None)?;
                let handle = OwnedHandle::from_raw_handle(job.0);
                SetInformationJobObject(
                    job,
                    JobObjectExtendedLimitInformation,
                    (&raw const limits).cast(),
                    size_of_val(&limits) as u32,
                )?;
                AssignProcessToJobObject(job, HANDLE(child.as_raw_handle()))?;
                Ok(Self { _handle: handle })
            }
        }
    }
}

#[cfg(not(windows))]
mod elsewhere {
    use crate::local::catalog::Mirror;
    use std::fs::File;
    use std::io::{self, Read};
    use std::path::Path;

    pub fn free_space(_folder: &Path) -> Option<u64> {
        None
    }

    pub fn open_unchanging(path: &Path) -> io::Result<File> {
        File::open(path)
    }

    pub fn quietly<T>(start: impl FnOnce() -> T) -> T {
        start()
    }

    pub fn listens(_process: u32, _port: u16) -> bool {
        true
    }

    pub fn nearest() -> Mirror {
        Mirror::HuggingFace
    }

    pub fn random() -> io::Result<[u8; 32]> {
        let mut bytes = [0; 32];
        File::open("/dev/urandom")?.read_exact(&mut bytes)?;
        Ok(bytes)
    }

    /// As in FIPS 180-4.
    pub struct Sha256 {
        state: [u32; 8],
        rest: Vec<u8>,
        length: u64,
    }

    impl Sha256 {
        pub fn new() -> io::Result<Self> {
            Ok(Self {
                state: START,
                rest: Vec::new(),
                length: 0,
            })
        }

        pub fn add(&mut self, bytes: &[u8]) -> io::Result<()> {
            self.length += bytes.len() as u64;
            self.rest.extend_from_slice(bytes);
            let (blocks, rest) = self.rest.as_chunks::<64>();
            blocks.iter().for_each(|block| mix(&mut self.state, block));
            self.rest = rest.to_vec();
            Ok(())
        }

        pub fn finish(mut self) -> io::Result<[u8; 32]> {
            let bits = self.length * 8;
            let zeros = (119 - self.rest.len() % 64) % 64;
            self.add(&[0x80])?;
            self.add(&vec![0; zeros])?;
            self.add(&bits.to_be_bytes())?;
            let mut digest = [0; 32];
            for (to, word) in digest.as_chunks_mut::<4>().0.iter_mut().zip(self.state) {
                to.copy_from_slice(&word.to_be_bytes());
            }
            Ok(digest)
        }
    }

    fn mix(state: &mut [u32; 8], block: &[u8; 64]) {
        let mut words = [0_u32; 64];
        for (word, bytes) in words.iter_mut().zip(block.as_chunks::<4>().0) {
            *word = u32::from_be_bytes(*bytes);
        }
        for i in 16..64 {
            let (a, b) = (words[i - 15], words[i - 2]);
            words[i] = words[i - 16]
                .wrapping_add(a.rotate_right(7) ^ a.rotate_right(18) ^ (a >> 3))
                .wrapping_add(words[i - 7])
                .wrapping_add(b.rotate_right(17) ^ b.rotate_right(19) ^ (b >> 10));
        }
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut h] = *state;
        for (word, constant) in words.iter().zip(ROUNDS) {
            let first = h
                .wrapping_add(e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25))
                .wrapping_add((e & f) ^ (!e & g))
                .wrapping_add(constant)
                .wrapping_add(*word);
            let second = (a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22))
                .wrapping_add((a & b) ^ (a & c) ^ (b & c));
            (h, g, f, e) = (g, f, e, d.wrapping_add(first));
            (d, c, b, a) = (c, b, a, first.wrapping_add(second));
        }
        for (old, new) in state.iter_mut().zip([a, b, c, d, e, f, g, h]) {
            *old = old.wrapping_add(new);
        }
    }

    const START: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];
    const ROUNDS: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
        0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
        0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
        0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
        0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
        0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
        0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
        0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
        0xc67178f2,
    ];
}

#[cfg(test)]
mod tests {
    use super::Sha256;

    #[cfg(windows)]
    #[test]
    fn knows_who_listens_on_a_port() {
        let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        let own = std::process::id();
        assert!(super::listens(own, port));
        assert!(!super::listens(own + 1, port));
        drop(listener);
        assert!(!super::listens(own, port));
    }

    fn digest(parts: &[&[u8]]) -> String {
        let mut hash = Sha256::new().unwrap();
        parts.iter().for_each(|part| hash.add(part).unwrap());
        hash.finish()
            .unwrap()
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect()
    }

    /// Examples that NIST published.
    #[test]
    fn hashes_as_the_standard_says() {
        assert_eq!(
            digest(&[]),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(
            digest(&[b"a", b"bc"]),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(
            digest(&[b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq"]),
            "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1"
        );
        assert_eq!(
            digest(&[[b'a'; 1000].as_slice(); 1000]),
            "cdc76e5c9914fb9281a1c7e284d73e67f1809a48a497200e046d39ccc7112cd0"
        );
    }
}
