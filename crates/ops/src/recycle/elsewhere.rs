//! Other systems have no such recycle bin.

use super::{Settings, bins::Drives};
use gf_contracts::ErrorCode;
use gf_runtime::Result;
use std::path::{Path, PathBuf};

pub struct System;

impl Drives for System {
    fn roots(&self) -> Vec<PathBuf> {
        vec![]
    }

    fn settings(&self, _root: &Path) -> Settings {
        Settings {
            enabled: false,
            capacity: None,
        }
    }
}

fn absent<T>() -> Result<T> {
    Err(ErrorCode::NoRecycleBin.into())
}

pub fn user() -> Option<&'static str> {
    Some("user")
}

pub fn limit(_path: &Path) -> Option<u64> {
    Some(u64::MAX)
}

pub fn refresh() {}

pub fn place(_id: &str) -> Result<PathBuf> {
    absent()
}

pub fn original(_place: &Path) -> Result<(PathBuf, i64)> {
    absent()
}

pub fn forget(_place: &Path) {}
