//! Documents that are ZIP archives of XML: Office Open XML, OpenDocument and EPUB.

use super::{Stop, Text, html, office, sheets};
use crate::source::Source;
use gf_contracts::ErrorCode;
use quick_xml::events::{BytesStart, Event};
use quick_xml::{Reader, XmlVersion};
use std::io::{BufReader, Read, Seek};
use zip::ZipArchive;
use zip::result::ZipError;

/// A part that is longer once unpacked is cut off.
const LONGEST_PART: u64 = 256 << 20;

pub type Archive<'a> = ZipArchive<BufReader<Source<'a>>>;

impl From<ZipError> for Stop {
    fn from(error: ZipError) -> Self {
        match error {
            ZipError::Io(error) => error.into(),
            ZipError::UnsupportedArchive(ZipError::PASSWORD_REQUIRED)
            | ZipError::InvalidPassword => ErrorCode::PasswordRequired.into(),
            _ => ErrorCode::Corrupt.into(),
        }
    }
}

pub fn read(file: Source, text: &mut Text) -> Result<(), Stop> {
    let mut archive = ZipArchive::new(BufReader::new(file))?;
    if let Some(links) = part(&mut archive, "_rels/.rels")? {
        let main = links_of(&links, "")
            .into_iter()
            .find(|link| link.kind.ends_with("/officeDocument"));
        if let Some(main) = main {
            return match main.target.split('/').next() {
                Some("word") => office::word(&mut archive, &main.target, text),
                Some("ppt") => office::slides(&mut archive, &main.target, text),
                Some("xl") => sheets::read(reopen(archive)?, text),
                _ => Err(ErrorCode::Unsupported.into()),
            };
        }
    }
    if let Some(kind) = part(&mut archive, "mimetype")? {
        let manifest = part(&mut archive, "META-INF/manifest.xml")?;
        if manifest.is_some_and(|manifest| manifest.contains("encryption-data")) {
            return Err(ErrorCode::PasswordRequired.into());
        }
        let kind = kind.trim();
        if let Some(kind) = kind.strip_prefix("application/vnd.oasis.opendocument.") {
            let contents = part(&mut archive, "content.xml")?.ok_or(ErrorCode::Corrupt)?;
            return match kind {
                "spreadsheet" | "spreadsheet-template" => sheets::read(reopen(archive)?, text),
                "presentation" | "presentation-template" => {
                    office::open_document(&contents, true, text)
                }
                _ => office::open_document(&contents, false, text),
            };
        }
        if kind == "application/epub+zip" {
            return book(&mut archive, text);
        }
    }
    Err(ErrorCode::Unsupported.into())
}

/// The workbook reader opens the archive by itself.
fn reopen(archive: Archive<'_>) -> Result<Source<'_>, Stop> {
    let mut file = archive.into_inner().into_inner();
    file.rewind()?;
    Ok(file)
}

/// `None` when there is no such part.
pub fn part(archive: &mut Archive, name: &str) -> Result<Option<String>, Stop> {
    let mut bytes = Vec::new();
    match archive.by_name(name) {
        Ok(part) => part.take(LONGEST_PART).read_to_end(&mut bytes)?,
        Err(ZipError::FileNotFound) => return Ok(None),
        Err(error) => return Err(error.into()),
    };
    let encoding = encoding_rs::Encoding::for_bom(&bytes).map_or(encoding_rs::UTF_8, |bom| bom.0);
    Ok(Some(match encoding.decode_with_bom_removal(&bytes).0 {
        // Already valid, which saves a copy of a long part.
        std::borrow::Cow::Borrowed(valid) if valid.len() == bytes.len() => {
            String::from_utf8(bytes).unwrap_or_default()
        }
        decoded => decoded.into_owned(),
    }))
}

/// Calls `visit` for every event. Damaged XML gives what stands before the damage, because
/// that is still worth finding.
pub fn events(xml: &str, mut visit: impl FnMut(&Event) -> Result<(), Stop>) -> Result<(), Stop> {
    let mut reader = Reader::from_str(xml);
    let config = reader.config_mut();
    config.expand_empty_elements = true;
    config.check_end_names = false;
    config.allow_unmatched_ends = true;
    config.allow_dangling_amp = true;
    loop {
        match reader.read_event() {
            Ok(Event::Eof) | Err(_) => return Ok(()),
            Ok(event) => visit(&event)?,
        }
    }
}

pub fn attribute(element: &BytesStart, name: &str) -> Option<String> {
    let mut attributes = element.html_attributes();
    let found = attributes.with_checks(false).flatten().find(|attribute| {
        let key = attribute.key;
        AsRef::<str>::as_ref(&key.local_name()) == name
    })?;
    let value = found.normalized_value(XmlVersion::Implicit1_0).ok()?;
    Some(value.into_owned())
}

/// Text of an event inside an element that holds text.
pub fn characters(event: &Event, to: &mut String) {
    match event {
        Event::Text(text) => to.push_str(&text.xml10_content()),
        Event::CData(text) => to.push_str(&text.xml10_content()),
        Event::GeneralRef(entity) => {
            let named = match AsRef::<str>::as_ref(entity) {
                "amp" => Some('&'),
                "lt" => Some('<'),
                "gt" => Some('>'),
                "quot" => Some('"'),
                "apos" => Some('\''),
                _ => entity.resolve_char_ref().ok().flatten(),
            };
            to.extend(named);
        }
        _ => {}
    }
}

/// A relationship between two parts of an Office document.
pub struct Link {
    pub id: String,
    pub kind: String,
    /// Path within the archive.
    pub target: String,
}

/// `folder` is that of the part to which the relationships belong, without a slash at the end.
pub fn links_of(xml: &str, folder: &str) -> Vec<Link> {
    let mut links = Vec::new();
    let _ = events(xml, |event| {
        if let Event::Start(element) = event
            && AsRef::<str>::as_ref(&element.local_name()) == "Relationship"
        {
            let value = |name| attribute(element, name).unwrap_or_default();
            links.push(Link {
                id: value("Id"),
                kind: value("Type"),
                target: resolve(folder, &value("Target")),
            });
        }
        Ok(())
    });
    links
}

/// Path of an address that is relative to a folder of the archive.
fn resolve(folder: &str, address: &str) -> String {
    let address = address.split('#').next().unwrap_or("");
    let mut parts: Vec<&str> = match address.starts_with('/') {
        true => vec![],
        false => folder.split('/').filter(|part| !part.is_empty()).collect(),
    };
    for part in address.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            _ => parts.push(part),
        }
    }
    parts.join("/")
}

pub fn folder_of(part: &str) -> &str {
    part.rsplit_once('/').map_or("", |(folder, _)| folder)
}

fn book(archive: &mut Archive, text: &mut Text) -> Result<(), Stop> {
    let container = part(archive, "META-INF/container.xml")?.ok_or(ErrorCode::Corrupt)?;
    let mut package = None;
    events(&container, |event| {
        if let Event::Start(element) = event
            && AsRef::<str>::as_ref(&element.local_name()) == "rootfile"
        {
            package = package.take().or_else(|| attribute(element, "full-path"));
        }
        Ok(())
    })?;
    let package = package.ok_or(ErrorCode::Corrupt)?;
    let contents = part(archive, &package)?.ok_or(ErrorCode::Corrupt)?;
    let mut files = std::collections::HashMap::new();
    let mut chapters = Vec::new();
    events(&contents, |event| {
        if let Event::Start(element) = event {
            match element.local_name().as_ref() {
                "item" => {
                    if let (Some(id), Some(address)) =
                        (attribute(element, "id"), attribute(element, "href"))
                    {
                        files.insert(id, resolve(folder_of(&package), &unquote(&address)));
                    }
                }
                "itemref" => chapters.extend(attribute(element, "idref")),
                _ => {}
            }
        }
        Ok(())
    })?;
    let protected = part(archive, "META-INF/encryption.xml")?.unwrap_or_default();
    for chapter in chapters {
        let Some(file) = files.get(&chapter) else {
            continue;
        };
        // Encryption of fonts is common and harmless; that of chapters needs the shop's reader.
        if protected.contains(file.as_str()) {
            return Err(ErrorCode::Unsupported.into());
        }
        (text.alive)();
        if let Some(contents) = part(archive, file)? {
            html::add(&contents, text)?;
        }
    }
    Ok(())
}

/// Resolves `%20` and the like.
fn unquote(address: &str) -> String {
    let mut bytes = Vec::with_capacity(address.len());
    let mut rest = address.as_bytes();
    while let Some((&first, after)) = rest.split_first() {
        let code = (first == b'%')
            .then(|| std::str::from_utf8(after.get(..2)?).ok())
            .flatten()
            .and_then(|digits| u8::from_str_radix(digits, 16).ok());
        bytes.push(code.unwrap_or(first));
        rest = if code.is_some() { &after[2..] } else { after };
    }
    String::from_utf8_lossy(&bytes).into_owned()
}
