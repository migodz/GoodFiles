//! Stands in for the decoders of Windows on other systems, where only development and tests
//! run: pictures are not made smaller but passed on as they are.

use super::headers::Header;
use super::{Encoded, Encoding, Shown};
use crate::pictures::contents::Format;
use gf_contracts::{ErrorCode, ErrorInfo};
use std::path::Path;

pub fn size(contents: &[u8]) -> Result<Header, ErrorInfo> {
    behave(contents);
    Err(ErrorCode::Corrupt.into())
}

pub fn cover(_: &Path, _: u32) -> Result<Shown, ErrorInfo> {
    Err(ErrorCode::Unsupported.into())
}

pub fn decode(
    contents: &[u8],
    header: Option<Header>,
    _: Option<(u32, u32)>,
    _: u32,
) -> Result<Encoded, ErrorInfo> {
    behave(contents);
    let encoding = match Format::of(contents) {
        _ if header.is_none() => return Err(ErrorCode::Corrupt.into()),
        Some(Format::Jpeg) => Encoding::Jpeg,
        Some(Format::Png) => Encoding::Png,
        _ => return Err(ErrorCode::Unsupported.into()),
    };
    Ok(Encoded {
        encoding,
        bytes: contents.to_owned(),
    })
}

/// Tests need files that take long or end the process.
fn behave(contents: &[u8]) {
    if contents.ends_with(b"gf-test:slow") {
        std::thread::sleep(std::time::Duration::from_millis(300));
    }
    if contents.ends_with(b"gf-test:crash") {
        std::process::abort();
    }
}
