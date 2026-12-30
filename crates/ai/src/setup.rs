//! Checks what the user enters for a cloud model.

use crate::address::Address;
use crate::{cloud, credential};
use gf_contracts::ai::CloudSetup;
use gf_contracts::{ErrorCode, Secret};
use gf_runtime::Result;

/// The setup as it is stored and used, with the key that belongs to it.
///
/// `stored` is the current one. Its key is taken when none was entered, but only for the same
/// provider and server, so that nobody can have it sent elsewhere. An empty key means none.
pub fn check(setup: CloudSetup, stored: Option<&CloudSetup>) -> Result<CloudSetup> {
    let mut address = Address::parse(&setup.base_url)?;
    // Many services show the whole address in their documentation.
    if let Some(base) = address.path.strip_suffix("/chat/completions") {
        address.path.truncate(base.len());
    }
    let model = setup.model.trim();
    if !cloud::is_provider(&setup.provider) || model.is_empty() || model.contains(char::is_control)
    {
        return Err(ErrorCode::InvalidRequest.into());
    }

    let own = stored
        .filter(|stored| stored.provider == setup.provider && is_at(&stored.base_url, &address));
    let entered = setup.api_key.map(|Secret(key)| key.trim().to_owned());
    let key = match entered {
        None => own.and_then(|own| own.api_key.clone()),
        Some(key) if key.is_empty() => None,
        // It becomes part of a header.
        Some(key) if key.chars().all(|c| c.is_ascii_graphic()) => Some(Secret(key)),
        Some(_) => return Err(ErrorCode::Unauthorized.into()),
    };
    if key.is_none() && !address.is_this_computer() && setup.provider != cloud::OTHER {
        return Err(ErrorCode::Unauthorized.into());
    }

    let checked = CloudSetup {
        provider: setup.provider,
        base_url: address.to_string(),
        model: model.to_owned(),
        api_key: key,
    };
    if credential::write(&checked)?.len() > credential::LONGEST {
        return Err(ErrorCode::InvalidRequest.into());
    }
    Ok(checked)
}

/// The server alone, by which it is told from others.
pub fn server(setup: &CloudSetup) -> Option<String> {
    let address = Address::parse(&setup.base_url).ok()?;
    let path = String::new();
    Some(Address { path, ..address }.to_string())
}

/// Whether the same server receives the data as before.
pub fn same_server(stored: Option<&CloudSetup>, new: &CloudSetup) -> bool {
    let new = Address::parse(&new.base_url);
    stored.is_some_and(|stored| new.is_ok_and(|new| is_at(&stored.base_url, &new)))
}

fn is_at(url: &str, address: &Address) -> bool {
    Address::parse(url).is_ok_and(|old| old.same_server(address))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn setup(provider: &str, base_url: &str, key: Option<&str>) -> CloudSetup {
        CloudSetup {
            provider: provider.into(),
            base_url: base_url.into(),
            model: " some-model ".into(),
            api_key: key.map(|key| Secret(key.into())),
        }
    }

    fn code(result: Result<CloudSetup>) -> ErrorCode {
        result.unwrap_err().code
    }

    #[test]
    fn what_was_entered_is_tidied() {
        let entered = setup(
            "other",
            "https://AI.example.com/v1/chat/completions/",
            Some(" key\n"),
        );
        let checked = check(entered, None).unwrap();
        assert_eq!(checked.base_url, "https://ai.example.com/v1");
        assert_eq!(checked.model, "some-model");
        assert_eq!(checked.api_key, Some(Secret("key".into())));
    }

    #[test]
    fn a_stored_key_stays_with_its_server() {
        let stored = check(
            setup("openai", "https://api.openai.com/v1", Some("key")),
            None,
        );
        let stored = stored.unwrap();
        let again = |provider, url| check(setup(provider, url, None), Some(&stored));

        let same = again("openai", "https://api.openai.com/v2").unwrap();
        assert_eq!(same.api_key, stored.api_key);
        for (provider, url) in [
            ("openai", "https://evil.example/v1"),
            ("openai", "https://api.openai.com:444/v1"),
            ("deepseek", "https://api.openai.com/v1"),
        ] {
            assert_eq!(code(again(provider, url)), ErrorCode::Unauthorized);
        }
        // No key is needed here, and the stored one is not used.
        for (provider, url) in [
            ("openai", "http://localhost/v1"),
            ("other", "https://api.openai.com/v1"),
        ] {
            assert_eq!(again(provider, url).unwrap().api_key, None);
        }
    }

    #[test]
    fn a_key_can_be_removed_only_where_none_is_needed() {
        let cleared = |provider, url| {
            let stored = check(setup(provider, url, Some("key")), None).unwrap();
            check(setup(provider, url, Some(" ")), Some(&stored))
        };
        let local = cleared("ollama", "http://localhost:11434/v1").unwrap();
        assert_eq!(local.api_key, None);
        let cloud = cleared("openai", "https://api.openai.com/v1");
        assert_eq!(code(cloud), ErrorCode::Unauthorized);
    }

    #[test]
    fn invalid_values_are_refused() {
        let url = "https://api.openai.com/v1";
        let split = check(setup("openai", url, Some("a\r\nHost: b")), None);
        assert_eq!(code(split), ErrorCode::Unauthorized);
        let mut no_model = setup("openai", url, Some("key"));
        no_model.model = " ".into();
        for wrong in [
            no_model,
            setup("unknown", url, Some("key")),
            setup("openai", "http://api.openai.com/v1", Some("key")),
            setup("openai", url, Some(&"k".repeat(3000))),
        ] {
            assert_eq!(code(check(wrong, None)), ErrorCode::InvalidRequest);
        }
    }
}
