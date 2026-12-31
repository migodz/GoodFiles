//! What a version consists of, signed by the publisher.

use crate::installation::{CONFIRMED, is_name};
use crate::{PROGRAM, PackageError, hex};
use ed25519_dalek::{Signature, Signer, SigningKey, VerifyingKey};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::fmt;
use std::str::FromStr;

/// The signed manifest in the folder of a version.
pub(crate) const RELEASE: &str = "release.json";

/// Signed in front of the text, so that a signature made for anything else is never one for a
/// release, and the other way round.
const PURPOSE: &[u8] = b"GoodFiles release manifest 1\n";

/// For all files together. The application is far smaller; more than this is a mistake or an
/// attempt to fill the disk.
const MOST_BYTES: u64 = 1 << 30;

const LONGEST_PATH: usize = 200;

/// What this program was built for, and the only one whose versions it installs.
pub const ARCHITECTURE: &str = if cfg!(target_arch = "aarch64") {
    "arm64"
} else {
    "x64"
};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Manifest {
    pub version: semver::Version,
    /// See [`ARCHITECTURE`].
    pub architecture: String,
    /// Address of the release notes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notes: Option<String>,
    pub files: Vec<PackedFile>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PackedFile {
    /// Below the folder of the version, separated by `/`.
    pub path: String,
    pub size: u64,
    pub sha256: Sha256,
    /// Where the compressed file starts in the package.
    pub offset: u64,
    /// Its length there.
    pub packed: u64,
}

impl Manifest {
    pub(crate) fn parse(text: &str) -> Result<Self, PackageError> {
        let manifest: Self = serde_json::from_str(text)
            .map_err(|error| PackageError::Damaged(format!("the manifest: {error}")))?;
        manifest.check()?;
        Ok(manifest)
    }

    /// Whatever a manifest says, it only ever describes files inside of its own folder.
    pub fn check(&self) -> Result<(), PackageError> {
        let wrong = |what: &str| Err(PackageError::Damaged(format!("the manifest: {what}")));
        if !self.version.build.is_empty() {
            // Repairs use it to name a second folder of the same version.
            return wrong("the version has build metadata");
        }
        if !is_name(&format!("{}+99", self.version)) {
            return wrong("the version is too long for the name of a folder");
        }
        if self.architecture != ARCHITECTURE {
            return wrong(&format!("it is for {:?}", self.architecture));
        }
        if let Some(notes) = &self.notes
            && !notes.starts_with("https://")
        {
            return wrong("the notes have no https address");
        }

        // Paths are ASCII, so this is how Windows compares them.
        let paths: Vec<_> = self
            .files
            .iter()
            .map(|file| file.path.to_ascii_lowercase())
            .collect();
        let mut files = HashSet::new();
        for path in &paths {
            if !is_path(path) {
                return wrong(&format!(
                    "{path:?} is not a path that a version may contain"
                ));
            }
            if !files.insert(path.as_str()) {
                return wrong(&format!("{path:?} is there twice"));
            }
        }
        for path in &paths {
            let mut folders = path.match_indices('/').map(|(end, _)| &path[..end]);
            if let Some(both) = folders.find(|folder| files.contains(folder)) {
                return wrong(&format!("{both:?} is both a file and a folder"));
            }
        }
        if !self.files.iter().any(|file| file.path == PROGRAM) {
            return wrong("the program is missing");
        }

        let total = |length: fn(&PackedFile) -> u64| {
            self.files
                .iter()
                .try_fold(0_u64, |sum, file| sum.checked_add(length(file)))
                .is_some_and(|sum| sum <= MOST_BYTES)
        };
        if !total(|file| file.size) || !total(|file| file.packed) {
            return wrong("the files are too large");
        }
        let mut files: Vec<_> = self.files.iter().collect();
        files.sort_by_key(|file| file.offset);
        let mut end = 0;
        for file in files {
            if file.offset < end || file.packed == 0 {
                return wrong("files overlap in the package");
            }
            match file.offset.checked_add(file.packed) {
                Some(next) => end = next,
                None => return wrong("a file ends beyond any package"),
            }
        }
        Ok(())
    }
}

/// Allows only what the application needs. This leaves out everything that Windows understands
/// in its own way: drives, streams, short names such as `GOODFI~1.EXE` and other scripts, where
/// upper and lower case depend on the disk. Expects lower case.
fn is_path(path: &str) -> bool {
    path.len() <= LONGEST_PATH
        // Written here, not by the package.
        && ![RELEASE, CONFIRMED].contains(&path.split('/').next().unwrap_or_default())
        && path.split('/').all(|name| {
            !name.is_empty()
                && !name.ends_with('.')
                && !is_device(name)
                && name
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || "-_.+@".contains(c))
        })
}

/// Windows opens a device instead of a file for these names, with any extension.
fn is_device(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or(name).to_ascii_lowercase();
    match stem.as_str() {
        "con" | "prn" | "aux" | "nul" => true,
        _ => {
            stem.len() == 4
                && (stem.starts_with("com") || stem.starts_with("lpt"))
                && stem.ends_with(|last: char| last.is_ascii_digit())
        }
    }
}

/// A manifest whose signature is valid.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Release {
    manifest: Manifest,
    envelope: Vec<u8>,
}

/// The text of the manifest is kept as it was signed.
#[derive(Serialize, Deserialize)]
struct Envelope {
    manifest: String,
    signature: String,
}

impl Envelope {
    fn parse(envelope: &[u8]) -> Result<Self, PackageError> {
        serde_json::from_slice(envelope)
            .map_err(|error| PackageError::Damaged(format!("the release: {error}")))
    }
}

impl Release {
    /// One of the keys is enough: while a key is being replaced, both are trusted.
    pub fn open(envelope: &[u8], keys: &[PublicKey]) -> Result<Self, PackageError> {
        let Envelope {
            manifest,
            signature,
        } = Envelope::parse(envelope)?;
        let signature = hex::decode(&signature)
            .map(|bytes| Signature::from_bytes(&bytes))
            .ok_or(PackageError::Signature)?;
        let message = message(&manifest);
        let trusted = keys.iter().any(|key| {
            VerifyingKey::from_bytes(&key.0)
                .is_ok_and(|key| key.verify_strict(&message, &signature).is_ok())
        });
        if !trusted {
            return Err(PackageError::Signature);
        }
        Ok(Self {
            manifest: Manifest::parse(&manifest)?,
            envelope: envelope.to_vec(),
        })
    }

    /// Signs the text of a manifest. Returns the file that [`Release::open`] reads.
    pub fn sign(manifest: &str, key: &[u8; 32]) -> Result<Vec<u8>, PackageError> {
        Manifest::parse(manifest)?;
        let signature = SigningKey::from_bytes(key).sign(&message(manifest));
        let envelope = Envelope {
            manifest: manifest.to_owned(),
            signature: hex::encode(&signature.to_bytes()),
        };
        let mut text = serde_json::to_vec_pretty(&envelope)
            .map_err(|error| PackageError::Damaged(error.to_string()))?;
        text.push(b'\n');
        Ok(text)
    }

    pub fn manifest(&self) -> &Manifest {
        &self.manifest
    }

    /// The file that was opened, unchanged.
    pub fn envelope(&self) -> &[u8] {
        &self.envelope
    }

    /// Reads the manifest without checking who signed it. That is enough to find files whose
    /// content is compared with a signed manifest afterwards, and never enough to trust them.
    pub(crate) fn unverified(envelope: &[u8]) -> Result<Manifest, PackageError> {
        Manifest::parse(&Envelope::parse(envelope)?.manifest)
    }
}

fn message(manifest: &str) -> Vec<u8> {
    [PURPOSE, manifest.as_bytes()].concat()
}

/// Written as 64 hexadecimal digits.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct PublicKey(pub [u8; 32]);

impl PublicKey {
    pub fn of(key: &[u8; 32]) -> Self {
        Self(SigningKey::from_bytes(key).verifying_key().to_bytes())
    }
}

/// Written as 64 hexadecimal digits.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Sha256(pub [u8; 32]);

macro_rules! hexadecimal {
    ($name:ident, $error:literal) => {
        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(&hex::encode(&self.0))
            }
        }

        impl fmt::Debug for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                fmt::Display::fmt(self, f)
            }
        }

        impl FromStr for $name {
            type Err = &'static str;

            fn from_str(text: &str) -> Result<Self, Self::Err> {
                hex::decode(text).map(Self).ok_or($error)
            }
        }
    };
}

hexadecimal!(PublicKey, "not a public key");
hexadecimal!(Sha256, "not a SHA-256");

impl TryFrom<String> for Sha256 {
    type Error = &'static str;

    fn try_from(text: String) -> Result<Self, Self::Error> {
        text.parse()
    }
}

impl From<Sha256> for String {
    fn from(hash: Sha256) -> Self {
        hash.to_string()
    }
}
