//! A small picture of a file for a model, which gets nothing else of the file.

use super::isolated::{Decode, DecodeParams, Encoding};
use super::{Pictures, may_read};
use crate::extract::of_file;
use gf_contracts::ErrorCode;
use gf_runtime::{CancelToken, Context, Result};
use gf_worker::{Failure, FilePath};
use std::path::Path;

/// Models see no more than this.
const LARGEST: u32 = 1024;

/// JPEG or PNG without the information that a camera adds, such as the place.
pub struct Reduced {
    /// `image/jpeg` or `image/png`.
    pub kind: &'static str,
    pub bytes: Vec<u8>,
}

impl Pictures {
    /// Width and height are at most `size`. Always decoded and encoded again: a small file as it
    /// is would keep what the camera wrote. Neither a thumbnail of a file in the cloud nor one
    /// from the cache takes its place, because nothing tells what they lack.
    pub fn reduced(
        &self,
        context: &Context,
        path: &Path,
        size: u32,
        cancel: &CancelToken,
    ) -> Result<Reduced> {
        if size == 0 {
            return Err(ErrorCode::InvalidRequest.into());
        }
        if !may_read(path) {
            return Err(ErrorCode::Unsupported.into());
        }
        let decode = || {
            let turn = self
                .turns
                .take(context.arrived_ms(), &|| cancel.is_cancelled());
            let _turn = turn.ok_or(Failure::Cancelled)?;
            let params = DecodeParams {
                file: FilePath::from(path),
                step: size.min(LARGEST),
            };
            let answer = self.workers.call::<Decode>(&params, cancel)?;
            // The process that read the file is not trusted.
            let (kind, beginning): (_, &[u8]) = match answer.result {
                Encoding::Jpeg => ("image/jpeg", &[0xFF, 0xD8, 0xFF]),
                Encoding::Png => ("image/png", b"\x89PNG\r\n\x1A\n"),
            };
            let bytes = answer.bytes;
            match bytes.starts_with(beginning) {
                true => Ok(Reduced { kind, bytes }),
                false => Err(Failure::Crashed),
            }
        };
        decode().map_err(|failure| of_file(failure).at(path.to_string_lossy()))
    }
}
