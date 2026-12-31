//! Documents that are ZIP archives of XML: Office Open XML, OpenDocument and EPUB.

use super::open::{self, Kind};
use super::{Stop, Text, html, office, sheets};
use crate::source::Source;
use gf_contracts::ErrorCode;
use quick_xml::events::{BytesStart, Event};
use quick_xml::{Reader, XmlVersion};
use std::io::{BufReader, Read, Seek};
use zip::read::{ZipFile, ZipFileEntry};
use zip::result::ZipError;
use zip::{CompressionMethod, ZipArchive};

/// A part that is longer once unpacked is cut off.
pub const LONGEST_PART: u64 = 256 << 20;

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

/// What an archive contains. Names of parts are paths within the archive.
pub enum Container {
    /// The part with the text.
    Word(String),
    /// The part that lists the slides.
    Slides(String),
    Workbook,
    OpenText,
    OpenSlides,
    OpenWorkbook,
    Book,
    /// An ordinary archive, or a format that is not known.
    Other,
}

/// The part of an Office document that leads to all others.
pub fn main_part(archive: &mut Archive) -> Result<Option<String>, Stop> {
    let links = part(archive, "_rels/.rels")?;
    let mut links = links
        .map_or_else(Vec::new, |links| links_of(&links, ""))
        .into_iter();
    let main = links.find(|link| link.kind.ends_with("/officeDocument"));
    Ok(main.map(|link| link.target))
}

/// Fails with `passwordRequired` for encrypted documents.
pub fn identify(archive: &mut Archive) -> Result<Container, Stop> {
    if let Some(main) = main_part(archive)? {
        return Ok(match main.split('/').next() {
            Some("word") => Container::Word(main),
            Some("ppt") => Container::Slides(main),
            Some("xl") => Container::Workbook,
            _ => Container::Other,
        });
    }
    if let Some(kind) = part(archive, "mimetype")? {
        let manifest = part(archive, "META-INF/manifest.xml")?;
        if manifest.is_some_and(|manifest| manifest.contains("encryption-data")) {
            return Err(ErrorCode::PasswordRequired.into());
        }
        let kind = kind.trim();
        if let Some(kind) = kind.strip_prefix("application/vnd.oasis.opendocument.") {
            return Ok(match kind {
                "spreadsheet" | "spreadsheet-template" => Container::OpenWorkbook,
                "presentation" | "presentation-template" => Container::OpenSlides,
                _ => Container::OpenText,
            });
        }
        if kind == "application/epub+zip" {
            return Ok(Container::Book);
        }
    }
    Ok(Container::Other)
}

pub fn read(file: Source, text: &mut Text) -> Result<(), Stop> {
    let mut archive = ZipArchive::new(BufReader::new(file))?;
    match identify(&mut archive)? {
        Container::Word(main) => office::word(&mut archive, &main, text),
        Container::Slides(main) => office::slides(&mut archive, &main, text),
        Container::Workbook => sheets::read(archive, text),
        Container::OpenWorkbook => open::read(&mut archive, Kind::Sheets, text),
        Container::OpenText => open::read(&mut archive, Kind::Text, text),
        Container::OpenSlides => open::read(&mut archive, Kind::Slides, text),
        Container::Book => book(&mut archive, text),
        Container::Other => Err(ErrorCode::Unsupported.into()),
    }
}

/// The workbook reader opens the archive by itself.
pub fn reopen(archive: Archive<'_>) -> Result<Source<'_>, Stop> {
    let mut file = archive.into_inner().into_inner();
    file.rewind()?;
    Ok(file)
}

/// Documents use one method of compression and lock their contents in their own ways. What else
/// the library can read depends on the needs of other modules, which must not change anything
/// here.
pub fn check(part: &ZipFileEntry) -> Result<(), Stop> {
    if part.encrypted() {
        return Err(ErrorCode::PasswordRequired.into());
    }
    match part.compression() {
        CompressionMethod::Stored | CompressionMethod::Deflated => Ok(()),
        _ => Err(ErrorCode::Unsupported.into()),
    }
}

/// Opens a part for reading. `None` when there is no such part.
pub fn open_part<'a, 'b>(
    archive: &'a mut Archive<'b>,
    name: &str,
) -> Result<Option<ZipFile<'a, BufReader<Source<'b>>>>, Stop> {
    let Some(index) = archive.index_for_name(name) else {
        return Ok(None);
    };
    check(&archive.by_index_data(index)?)?;
    Ok(Some(archive.by_index(index)?))
}

/// `None` when there is no such part.
pub fn part(archive: &mut Archive, name: &str) -> Result<Option<String>, Stop> {
    let Some(part) = open_part(archive, name)? else {
        return Ok(None);
    };
    Ok(Some(xml_of(cut(part, LONGEST_PART)?.0)))
}

/// Like [`part`], and notes in the text when the part is longer than what is read.
pub fn part_for(
    text: &mut Text,
    archive: &mut Archive,
    name: &str,
) -> Result<Option<String>, Stop> {
    text.go_on()?;
    let Some(part) = open_part(archive, name)? else {
        return Ok(None);
    };
    let (bytes, truncated) = cut(part, LONGEST_PART)?;
    text.truncated |= truncated;
    Ok(Some(xml_of(bytes)))
}

/// Reads up to a limit, and tells whether there is more.
pub fn cut(contents: impl Read, limit: u64) -> std::io::Result<(Vec<u8>, bool)> {
    let mut bytes = Vec::new();
    contents.take(limit + 1).read_to_end(&mut bytes)?;
    let more = bytes.len() as u64 > limit;
    if more {
        bytes.pop();
    }
    Ok((bytes, more))
}

/// Text of a part, which is UTF-8 unless a mark says otherwise.
pub fn xml_of(bytes: Vec<u8>) -> String {
    let encoding = encoding_rs::Encoding::for_bom(&bytes).map_or(encoding_rs::UTF_8, |bom| bom.0);
    match encoding.decode_with_bom_removal(&bytes).0 {
        // Already valid, which saves a copy of a long part.
        std::borrow::Cow::Borrowed(valid) if valid.len() == bytes.len() => {
            String::from_utf8(bytes).unwrap_or_default()
        }
        decoded => decoded.into_owned(),
    }
}

/// Calls `visitor` for every event of a short part, such as a list of others. Damaged XML gives
/// what stands before the damage, because that is still worth finding.
pub fn events(xml: &str, visitor: impl FnMut(&Event) -> Result<(), Stop>) -> Result<(), Stop> {
    walk(xml, visitor).map(drop)
}

/// Like [`events`] for a part of any length, and tells whether the XML is whole.
pub fn visit(
    xml: &str,
    text: &mut Text,
    mut visitor: impl FnMut(&Event, &mut Text) -> Result<(), Stop>,
) -> Result<bool, Stop> {
    let mut count = 0;
    walk(xml, |event| {
        text.after(count)?;
        count += 1;
        visitor(event, text)
    })
}

fn walk(xml: &str, mut visitor: impl FnMut(&Event) -> Result<(), Stop>) -> Result<bool, Stop> {
    let mut reader = Reader::from_str(xml);
    let config = reader.config_mut();
    config.expand_empty_elements = true;
    config.check_end_names = false;
    config.allow_unmatched_ends = true;
    config.allow_dangling_amp = true;
    let mut open = 0_usize;
    let mut any = false;
    loop {
        match reader.read_event() {
            Ok(Event::Eof) => return Ok(any && open == 0),
            Err(_) => return Ok(false),
            Ok(event) => {
                match event {
                    Event::Start(_) => {
                        open += 1;
                        any = true;
                    }
                    Event::End(_) => open = open.saturating_sub(1),
                    _ => {}
                }
                visitor(&event)?;
            }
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
    /// Address outside the archive, such as that of a web page.
    #[expect(dead_code, reason = "the previews need it")]
    pub external: Option<String>,
}

/// `folder` is that of the part to which the relationships belong, without a slash at the end.
pub fn links_of(xml: &str, folder: &str) -> Vec<Link> {
    let mut links = Vec::new();
    let _ = events(xml, |event| {
        if let Event::Start(element) = event
            && AsRef::<str>::as_ref(&element.local_name()) == "Relationship"
        {
            let value = |name| attribute(element, name).unwrap_or_default();
            let address = value("Target");
            links.push(Link {
                id: value("Id"),
                kind: value("Type"),
                target: resolve(folder, &address),
                external: (value("TargetMode") == "External").then_some(address),
            });
        }
        Ok(())
    });
    links
}

/// Path of an address that is relative to a folder of the archive.
pub fn resolve(folder: &str, address: &str) -> String {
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
    for chapter in Book::open(archive)?.chapters {
        text.go_on()?;
        match part_for(text, archive, &chapter)? {
            Some(contents) => html::add(&contents, text)?,
            None => text.damaged = true,
        }
    }
    Ok(())
}

/// What the package file of an electronic book lists, as paths within the archive.
pub struct Book {
    #[expect(dead_code, reason = "the previews need it")]
    pub package: String,
    pub chapters: Vec<String>,
    #[expect(dead_code, reason = "the previews need it")]
    pub cover: Option<String>,
}

impl Book {
    /// Fails with `unsupported` when the chapters are encrypted, which needs the shop's reader.
    pub fn open(archive: &mut Archive) -> Result<Self, Stop> {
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
        let folder = folder_of(&package);
        let mut files = std::collections::HashMap::new();
        let mut chapters = Vec::new();
        let mut cover = None;
        // The old way to name the cover: the number of a file.
        let mut cover_id = None;
        events(&contents, |event| {
            let Event::Start(element) = event else {
                return Ok(());
            };
            match element.local_name().as_ref() {
                "item" => {
                    if let (Some(id), Some(address)) =
                        (attribute(element, "id"), attribute(element, "href"))
                    {
                        let file = resolve(folder, &unquote(&address));
                        let kinds = attribute(element, "properties").unwrap_or_default();
                        if kinds.split_whitespace().any(|kind| kind == "cover-image") {
                            cover = Some(file.clone());
                        }
                        files.insert(id, file);
                    }
                }
                "itemref" => chapters.extend(attribute(element, "idref")),
                "meta" if attribute(element, "name").as_deref() == Some("cover") => {
                    cover_id = attribute(element, "content");
                }
                _ => {}
            }
            Ok(())
        })?;
        let chapters: Vec<String> = chapters
            .iter()
            .filter_map(|chapter| files.get(chapter).cloned())
            .collect();
        // Encryption of fonts is common and harmless.
        let mut protected = std::collections::HashSet::new();
        if let Some(encryption) = part(archive, "META-INF/encryption.xml")? {
            events(&encryption, |event| {
                if let Event::Start(element) = event
                    && AsRef::<str>::as_ref(&element.local_name()) == "CipherReference"
                {
                    let address = attribute(element, "URI").unwrap_or_default();
                    protected.insert(resolve("", &unquote(&address)));
                }
                Ok(())
            })?;
        }
        if chapters.iter().any(|file| protected.contains(file)) {
            return Err(ErrorCode::Unsupported.into());
        }
        let cover = cover.or_else(|| files.get(&cover_id?).cloned());
        Ok(Self {
            package,
            chapters,
            cover,
        })
    }
}

/// Resolves `%20` and the like.
pub fn unquote(address: &str) -> String {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn contents_over_the_limit_are_reported() {
        assert_eq!(cut(&b"abc"[..], 3).unwrap(), (b"abc".to_vec(), false));
        assert_eq!(cut(&b"abcd"[..], 3).unwrap(), (b"abc".to_vec(), true));
    }
}
