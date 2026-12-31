//! Stands in for Media Foundation on other systems, where only development and tests run.

use super::Frame;
use super::about::About;
use gf_contracts::{ErrorCode, ErrorInfo};
use std::path::Path;

pub fn describe(_: &Path, _: &dyn Fn()) -> Result<About, ErrorInfo> {
    Err(ErrorCode::Unsupported.into())
}

pub fn peaks(_: &Path, _: (f64, u64), _: &dyn Fn()) -> Result<Vec<f32>, ErrorInfo> {
    Err(ErrorCode::Unsupported.into())
}

pub fn frames(_: &Path, _: &[f64], _: u32, _: &dyn Fn()) -> Result<Vec<Frame>, ErrorInfo> {
    Err(ErrorCode::Unsupported.into())
}
