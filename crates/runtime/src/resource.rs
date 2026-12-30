use crate::{CancelToken, Context};

/// A page wants the contents of an address, see [`crate::Builder::resources`].
#[derive(Debug)]
pub struct ResourceRequest {
    /// Begins with `/`, as written in the address.
    pub path: String,
    /// What follows `?`, or an empty text.
    pub query: String,
    /// Contents of the `Range` header, such as `bytes=0-`. Players send it.
    pub range: Option<String>,
    /// Cancelled when the window closes. WebView2 does not tell when a page no longer wants a
    /// picture; a module that needs to know has to learn it by a command.
    pub cancel: CancelToken,
}

impl ResourceRequest {
    /// Splits `https://host/path?query` into the host and the rest.
    pub(crate) fn read(
        address: &str,
        range: Option<String>,
        cancel: CancelToken,
    ) -> Option<(String, Self)> {
        let address = address.strip_prefix("https://")?;
        let (host, rest) = address.split_at(address.find('/')?);
        let (path, query) = rest.split_once('?').unwrap_or((rest, ""));
        Some((
            host.to_owned(),
            Self {
                path: path.to_owned(),
                query: query.to_owned(),
                range,
                cancel,
            },
        ))
    }
}

/// The answer to a [`ResourceRequest`].
#[derive(Debug)]
pub struct Resource {
    /// HTTP status, such as 200, 206 or 404.
    pub status: u16,
    pub headers: Vec<(&'static str, String)>,
    pub body: Vec<u8>,
}

impl Resource {
    /// A complete answer. `kind` is its media type.
    pub fn bytes(kind: &str, body: Vec<u8>) -> Self {
        Self {
            status: 200,
            headers: vec![("Content-Type", kind.to_owned())],
            body,
        }
    }

    /// An answer without contents.
    pub fn status(status: u16) -> Self {
        Self {
            status,
            headers: vec![],
            body: vec![],
        }
    }
}

pub(crate) type ResourceHandler = Box<dyn Fn(&Context, &ResourceRequest) -> Resource + Send + Sync>;
