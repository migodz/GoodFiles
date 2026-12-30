//! Names in archives that do not say which encoding they use.

use chardetng::{EncodingDetector, Iso2022JpDetection, Utf8Detection};
use encoding_rs::{Encoding, WINDOWS_1252};

/// Decodes all names of an archive the same way: a single short name says too little about the
/// encoding.
pub struct Names(&'static Encoding);

impl Names {
    pub fn guess<'a>(names: impl Iterator<Item = &'a [u8]>) -> Self {
        let mut detector = EncodingDetector::new(Iso2022JpDetection::Deny);
        for name in names.filter(|name| str::from_utf8(name).is_err()) {
            detector.feed(name, false);
            detector.feed(b"\n", false);
        }
        detector.feed(b"", true);
        Self(detector.guess(super::system::language(), Utf8Detection::Deny))
    }

    /// `None` for a name in a Western encoding, where ZIP and TAR use different ones.
    pub fn decode(&self, name: &[u8]) -> Option<String> {
        if let Ok(name) = str::from_utf8(name) {
            return Some(name.to_owned());
        }
        (self.0 != WINDOWS_1252).then(|| self.0.decode_without_bom_handling(name).0.into_owned())
    }

    pub fn decode_western(&self, name: &[u8]) -> String {
        self.decode(name).unwrap_or_else(|| {
            WINDOWS_1252
                .decode_without_bom_handling(name)
                .0
                .into_owned()
        })
    }
}
