//! Which version GitHub offers. What a release says about itself counts only once the signature
//! of its `release.json` has been checked, so the version number comes from there.

use crate::FetchError;
use gf_install::State;
use semver::{BuildMetadata, Version};
use serde::Deserialize;

const RELEASES: &str = "https://github.com/migodz/GoodFiles/releases";
/// Drafts are not part of the answer without an account. 60 requests an hour for each address.
const LIST: &str = "https://api.github.com/repos/migodz/GoodFiles/releases?per_page=20";
const ENVELOPE: &str = "release.json";

/// 20 releases with notes of the greatest length that GitHub allows.
const LARGEST_LIST: usize = 8 << 20;
const LARGEST_ENVELOPE: usize = 1 << 20;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Channel {
    Stable,
    /// Whatever is newest, also when that is a stable version.
    Preview,
}

/// Downloads the signed `release.json` of the newest release. `None` when nothing is released.
/// `get` takes an address and the most bytes to accept, see [`crate::Web::get`].
pub fn newest(
    channel: Channel,
    get: impl Fn(&str, usize) -> Result<Vec<u8>, FetchError>,
) -> Result<Option<Vec<u8>>, FetchError> {
    let address = match channel {
        // Needs no API, whose limit is soon used up where many people share an address.
        Channel::Stable => format!("{RELEASES}/latest/download/{ENVELOPE}"),
        Channel::Preview => match newest_release(&get(LIST, LARGEST_LIST)?)? {
            Some(version) => format!("{RELEASES}/download/v{version}/{ENVELOPE}"),
            None => return Ok(None),
        },
    };
    match get(&address, LARGEST_ENVELOPE) {
        Err(FetchError::Server(404)) => Ok(None),
        answer => answer.map(Some),
    }
}

#[derive(Deserialize)]
struct Release {
    tag_name: String,
    draft: bool,
    assets: Vec<Asset>,
}

#[derive(Deserialize)]
struct Asset {
    name: String,
}

fn newest_release(list: &[u8]) -> Result<Option<Version>, FetchError> {
    let releases: Vec<Release> =
        serde_json::from_slice(list).map_err(|_| FetchError::Unexpected("list of releases"))?;
    Ok(releases
        .iter()
        .filter(|release| !release.draft)
        .filter(|release| release.assets.iter().any(|asset| asset.name == ENVELOPE))
        .filter_map(|release| Version::parse(release.tag_name.strip_prefix('v')?).ok())
        .max())
}

pub fn package_address(version: &Version) -> String {
    format!("{RELEASES}/download/v{version}/GoodFiles-{version}-x64.pkg")
}

/// Never goes back, also when the user has just left the preview channel.
pub fn is_newer(current: &Version, offered: &Version) -> bool {
    offered.cmp_precedence(current).is_gt()
}

/// Later ones do more.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Request {
    Automatic,
    /// The user asked for it, and may try a version again that did not work before.
    Check,
    Download,
}

/// The version in the folder with this name. `1.2.0+2` is a second copy of `1.2.0`.
pub fn version_of(name: &str) -> Option<Version> {
    let mut version = Version::parse(name).ok()?;
    version.build = BuildMetadata::EMPTY;
    Some(version)
}

/// Whether to install the version that the release offers.
pub fn is_wanted(state: &State, offered: &Version, request: Request) -> bool {
    let failed = state
        .failed
        .as_ref()
        .and_then(|failed| version_of(&failed.version));
    version_of(&state.current).is_some_and(|current| is_newer(&current, offered))
        && (request != Request::Automatic || failed.as_ref() != Some(offered))
}

#[cfg(test)]
mod tests {
    use super::*;
    use gf_install::Failure;
    use std::cell::RefCell;

    fn version(text: &str) -> Version {
        Version::parse(text).unwrap()
    }

    /// Answers from a list of addresses, and with 404 for all others.
    fn check(
        channel: Channel,
        answers: &[(&str, &str)],
    ) -> (Result<Option<Vec<u8>>, FetchError>, Vec<String>) {
        let asked = RefCell::new(Vec::new());
        let result = newest(channel, |address, _| {
            asked.borrow_mut().push(address.to_owned());
            answers
                .iter()
                .find(|(known, _)| *known == address)
                .map(|(_, answer)| answer.as_bytes().to_vec())
                .ok_or(FetchError::Server(404))
        });
        (result, asked.into_inner())
    }

    fn release(tag: &str, draft: bool, assets: &[&str]) -> serde_json::Value {
        let assets: Vec<_> = assets
            .iter()
            .map(|name| serde_json::json!({ "name": name, "size": 1 }))
            .collect();
        serde_json::json!({
            "tag_name": tag, "draft": draft, "prerelease": tag.contains('-'), "assets": assets,
        })
    }

    const LATEST: &str =
        "https://github.com/migodz/GoodFiles/releases/latest/download/release.json";

    #[test]
    fn the_stable_channel_does_without_the_api() {
        let (result, asked) = check(Channel::Stable, &[(LATEST, "signed")]);
        assert_eq!(result, Ok(Some(b"signed".to_vec())));
        assert_eq!(asked, [LATEST]);
    }

    #[test]
    fn nothing_released_is_not_an_error() {
        assert_eq!(check(Channel::Stable, &[]).0, Ok(None));
        assert_eq!(check(Channel::Preview, &[(LIST, "[]")]).0, Ok(None));
    }

    #[test]
    fn failures_are_reported() {
        let offline = |_: &str, _: usize| Err(FetchError::Timeout);
        assert_eq!(newest(Channel::Stable, offline), Err(FetchError::Timeout));
        assert_eq!(newest(Channel::Preview, offline), Err(FetchError::Timeout));
        assert_eq!(
            check(Channel::Preview, &[(LIST, "<html>")]).0,
            Err(FetchError::Unexpected("list of releases"))
        );
    }

    #[test]
    fn the_preview_channel_takes_the_highest_complete_release() {
        let complete = ["release.json", "GoodFiles.pkg"];
        let mut releases = vec![
            release("v1.9.0", false, &complete),
            release("v1.10.0-preview.2", false, &complete),
            release("v1.10.0-preview.10", false, &complete),
            release("v1.11.0", true, &complete),
            release("v1.12.0", false, &["GoodFiles.pkg"]),
            release("nightly", false, &complete),
            release("2.0.0", false, &complete),
        ];
        let mut chosen = |more: Option<serde_json::Value>| {
            releases.extend(more);
            let list = serde_json::to_string(&releases).unwrap();
            check(Channel::Preview, &[(LIST, &list)]).1.pop().unwrap()
        };
        let folder = "https://github.com/migodz/GoodFiles/releases/download";
        assert_eq!(
            chosen(None),
            format!("{folder}/v1.10.0-preview.10/release.json")
        );
        assert_eq!(
            chosen(Some(release("v1.10.0", false, &complete))),
            format!("{folder}/v1.10.0/release.json")
        );
    }

    #[test]
    fn the_package_belongs_to_the_release() {
        assert_eq!(
            package_address(&version("1.2.0-preview.1")),
            "https://github.com/migodz/GoodFiles/releases/download/v1.2.0-preview.1/GoodFiles-1.2.0-preview.1-x64.pkg"
        );
    }

    #[test]
    fn only_higher_versions_are_newer() {
        let newer = |current, offered| is_newer(&version(current), &version(offered));
        assert!(newer("1.9.0", "1.10.0"));
        assert!(newer("1.10.0-preview.2", "1.10.0-preview.10"));
        assert!(newer("1.10.0-preview.2", "1.10.0"));
        assert!(!newer("1.10.0", "1.10.0"));
        assert!(!newer("1.10.0", "1.10.0+2"));
        assert!(!newer("1.10.0", "1.10.0-preview.2"));
        assert!(!newer("1.10.0-preview.2", "1.9.0"), "left the channel");
    }

    #[test]
    fn a_failed_version_is_installed_only_on_request() {
        let state = State {
            failed: Some(Failure {
                version: "1.1.0+2".into(),
                reason: String::new(),
            }),
            ..State::new("1.0.0".into())
        };
        let wanted = |offered, request| is_wanted(&state, &version(offered), request);
        assert!(!wanted("1.1.0", Request::Automatic));
        assert!(wanted("1.1.0", Request::Check));
        assert!(wanted("1.1.1", Request::Automatic));
        assert!(!wanted("1.0.0", Request::Check));
    }
}
