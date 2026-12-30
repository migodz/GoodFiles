//! Stands in for Windows, so that everything else can be built and tested on any system.

use crate::credential::Memory;
use crate::http::{Http, Request, Response};
use gf_contracts::ErrorCode;
use gf_runtime::{CancelToken, Result};

pub type CredentialManager = Memory;

#[derive(Default)]
pub struct WinHttp {}

impl Http for WinHttp {
    fn send(&self, _request: &Request, _cancel: &CancelToken) -> Result<Response> {
        Err(ErrorCode::Unavailable.into())
    }
}
