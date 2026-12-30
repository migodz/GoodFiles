//! Addresses of model services.

use gf_contracts::ErrorCode;
use gf_runtime::Result;
use std::net::Ipv4Addr;

/// `https`, or `http` for this computer, without user name, query and fragment.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Address {
    pub secure: bool,
    /// In lower case; an IPv6 address in brackets.
    pub host: String,
    pub port: u16,
    /// Empty, or begins with `/`. Never ends with it.
    pub path: String,
}

impl Address {
    pub fn parse(text: &str) -> Result<Self> {
        read(text.trim()).ok_or_else(|| ErrorCode::InvalidRequest.into())
    }

    pub fn is_this_computer(&self) -> bool {
        is_this_computer(&self.host)
    }

    pub fn same_server(&self, other: &Self) -> bool {
        (self.secure, &self.host, self.port) == (other.secure, &other.host, other.port)
    }
}

impl std::fmt::Display for Address {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let scheme = if self.secure { "https" } else { "http" };
        write!(f, "{scheme}://{}", self.host)?;
        if self.port != usual_port(self.secure) {
            write!(f, ":{}", self.port)?;
        }
        f.write_str(&self.path)
    }
}

fn usual_port(secure: bool) -> u16 {
    if secure { 443 } else { 80 }
}

fn is_this_computer(host: &str) -> bool {
    host == "localhost"
        || host == "[::1]"
        || host.parse().is_ok_and(|ip: Ipv4Addr| ip.is_loopback())
}

fn read(text: &str) -> Option<Address> {
    let (scheme, rest) = text.split_once("://")?;
    let secure = match scheme.to_ascii_lowercase().as_str() {
        "https" => true,
        "http" => false,
        _ => return None,
    };
    let (server, path) = rest.split_at(rest.find('/').unwrap_or(rest.len()));
    // The brackets of an IPv6 address contain colons too.
    let after_host = server.rfind(']').map_or(0, |end| end + 1);
    let (host, port) = match server[after_host..].split_once(':') {
        Some((name, port)) => (&server[..after_host + name.len()], port.parse().ok()?),
        None => (server, usual_port(secure)),
    };
    let host = host.to_lowercase();
    let named = |c: char| c.is_alphanumeric() || matches!(c, '-' | '.' | '_');
    let valid = host == "[::1]" || (!host.is_empty() && host.chars().all(named));
    let plain = |c: char| c.is_ascii_graphic() && !matches!(c, '?' | '#' | '\\' | '"' | '<' | '>');
    if !valid || port == 0 || !path.chars().all(plain) || !(secure || is_this_computer(&host)) {
        return None;
    }
    Some(Address {
        secure,
        host,
        port,
        path: path.trim_end_matches('/').to_owned(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_are_written_in_one_way() {
        for (typed, written) in [
            (
                " https://API.Example.com/v1/ ",
                "https://api.example.com/v1",
            ),
            ("HTTPS://api.example.com:443", "https://api.example.com"),
            (
                "https://api.example.com:8443/",
                "https://api.example.com:8443",
            ),
            ("http://localhost:11434/v1", "http://localhost:11434/v1"),
            ("http://127.0.0.1:1234", "http://127.0.0.1:1234"),
            ("http://[::1]:80/v1", "http://[::1]/v1"),
        ] {
            assert_eq!(Address::parse(typed).unwrap().to_string(), written);
        }
    }

    #[test]
    fn what_could_send_a_key_elsewhere_is_refused() {
        for text in [
            "",
            "api.example.com",
            "ftp://api.example.com",
            "http://api.example.com",
            "http://192.168.0.2:11434",
            "http://localhost.example.com",
            "http://127.0.0.1.example.com",
            "https://user:pass@api.example.com",
            "https://api.example.com@evil.example",
            "https://api.example.com/v1?key=1",
            "https://api.example.com/v1#a",
            "https://api.example.com:0",
            "https://api.example.com:x",
            "https://api.example.com\\@evil.example",
            "https://api.example.com/a b",
            "https://api.example.com/\r\nHost: evil.example",
            "https://",
            "https:///v1",
            "https://[::2]",
        ] {
            assert!(Address::parse(text).is_err(), "{text}");
        }
    }
}
