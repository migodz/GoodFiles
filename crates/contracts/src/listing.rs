//! Binary frames for folder contents.
//!
//! JSON is too slow for folders with 100,000 items, so rows travel in two kinds of frames:
//! `Entries` carries the items in columns, `Order` carries the row order after grouping,
//! sorting and filtering. Changing these therefore resends only `Order` (4 bytes per row), and the
//! interface can draw any row without asking the host, which rules out blank rows while
//! scrolling. The decoder is `ui/packages/contracts/src/listing.ts`; both sides are tested
//! against `crates/contracts/fixtures/listing-*.bin`.
//!
//! Layout, little endian, every column aligned to 8 bytes:
//!
//! | Offset | Type | Field |
//! | --- | --- | --- |
//! | 0 | u32 | magic `GFL1` |
//! | 4 | u32 | frame kind: 1 entries, 2 order |
//! | 8 | u32 | listing |
//! | 12 | u32 | revision, increases with every frame of a listing |
//! | 16 | u32 | first entry (entries) or 0 (order) |
//! | 20 | u32 | count |
//! | 24 | u32 | entries: length of the name column in UTF-16 units; order: total entries |
//! | 28 | u32 | flags: bit 0, the listing is complete |
//!
//! Entries columns: size f64, modified f64, created f64 (milliseconds, NaN when unknown),
//! attributes u32, name offset u32 (count + 1), extension length u16, kind u8, names u16.
//! Order column: entry u32.

use crate::{FileKind, ListingId};

pub const MAGIC: u32 = u32::from_le_bytes(*b"GFL1");
pub const HEADER_LEN: usize = 32;
pub const FLAG_COMPLETE: u32 = 1;

/// Item attributes, independent of the Windows attribute bits.
pub mod attributes {
    pub const HIDDEN: u32 = 1;
    pub const SYSTEM: u32 = 1 << 1;
    pub const READ_ONLY: u32 = 1 << 2;
    /// Symbolic link or junction.
    pub const LINK: u32 = 1 << 3;
    /// Content is in the cloud and not on this device.
    pub const CLOUD_ONLY: u32 = 1 << 4;
    pub const COMPRESSED: u32 = 1 << 5;
    pub const ENCRYPTED: u32 = 1 << 6;
    /// The folder has at least one visible item.
    pub const HAS_CHILDREN: u32 = 1 << 7;
    /// Managed by a cloud service like the next three, and always kept on this device.
    pub const ALWAYS_KEEP: u32 = 1 << 8;
    /// The cloud service is transferring it. This and the rest are found after the rows have
    /// been sent; the rows then follow again.
    pub const SYNCING: u32 = 1 << 9;
    pub const SYNC_ERROR: u32 = 1 << 10;
    /// The copy on this device is current. It may be removed to free up space.
    pub const IN_SYNC: u32 = 1 << 11;
    /// Others can open it over the network.
    pub const SHARED: u32 = 1 << 12;
}

#[derive(Debug, Clone, PartialEq)]
pub struct EntryRow<'a> {
    /// UTF-16, exactly as Windows stores it; may contain unpaired surrogates.
    pub name: &'a [u16],
    /// Length of the extension including the dot, 0 when there is none.
    pub extension_len: u16,
    /// `None` for folders whose size is unknown.
    pub size: Option<u64>,
    pub modified_ms: Option<i64>,
    pub created_ms: Option<i64>,
    pub attributes: u32,
    pub kind: FileKind,
}

struct Header {
    kind: u32,
    listing: ListingId,
    revision: u32,
    first: u32,
    count: u32,
    extra: u32,
    complete: bool,
}

fn header(out: &mut Vec<u8>, h: &Header) {
    let flags = if h.complete { FLAG_COMPLETE } else { 0 };
    for word in [
        MAGIC,
        h.kind,
        h.listing.0,
        h.revision,
        h.first,
        h.count,
        h.extra,
        flags,
    ] {
        out.extend_from_slice(&word.to_le_bytes());
    }
}

fn align(out: &mut Vec<u8>) {
    out.resize(out.len().next_multiple_of(8), 0);
}

/// Encodes entries `first..first + rows.len()`. Resending an entry replaces it.
pub fn encode_entries(
    listing: ListingId,
    revision: u32,
    first: u32,
    complete: bool,
    rows: &[EntryRow<'_>],
) -> Vec<u8> {
    let units: usize = rows.iter().map(|r| r.name.len()).sum();
    let mut out = Vec::with_capacity(HEADER_LEN + rows.len() * 36 + units * 2 + 64);
    header(
        &mut out,
        &Header {
            kind: 1,
            listing,
            revision,
            first,
            count: rows.len() as u32,
            extra: units as u32,
            complete,
        },
    );
    let float = |v: Option<f64>| v.unwrap_or(f64::NAN).to_le_bytes();
    for r in rows {
        out.extend_from_slice(&float(r.size.map(|v| v as f64)));
    }
    for r in rows {
        out.extend_from_slice(&float(r.modified_ms.map(|v| v as f64)));
    }
    for r in rows {
        out.extend_from_slice(&float(r.created_ms.map(|v| v as f64)));
    }
    for r in rows {
        out.extend_from_slice(&r.attributes.to_le_bytes());
    }
    align(&mut out);
    let mut offset = 0u32;
    out.extend_from_slice(&offset.to_le_bytes());
    for r in rows {
        offset += r.name.len() as u32;
        out.extend_from_slice(&offset.to_le_bytes());
    }
    align(&mut out);
    for r in rows {
        out.extend_from_slice(&r.extension_len.to_le_bytes());
    }
    align(&mut out);
    out.extend(rows.iter().map(|r| r.kind as u8));
    align(&mut out);
    for r in rows {
        for unit in r.name {
            out.extend_from_slice(&unit.to_le_bytes());
        }
    }
    align(&mut out);
    out
}

/// Encodes the visible rows, top to bottom, as entry numbers.
pub fn encode_order(
    listing: ListingId,
    revision: u32,
    total_entries: u32,
    complete: bool,
    order: &[u32],
) -> Vec<u8> {
    let mut out = Vec::with_capacity(HEADER_LEN + order.len() * 4 + 8);
    header(
        &mut out,
        &Header {
            kind: 2,
            listing,
            revision,
            first: 0,
            count: order.len() as u32,
            extra: total_entries,
            complete,
        },
    );
    for entry in order {
        out.extend_from_slice(&entry.to_le_bytes());
    }
    align(&mut out);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    fn sample() -> (Vec<u8>, Vec<u8>) {
        let names: Vec<Vec<u16>> = ["样片", "画册版式 V3.pdf", "README"]
            .iter()
            .map(|n| n.encode_utf16().collect())
            .collect();
        let rows = [
            EntryRow {
                name: &names[0],
                extension_len: 0,
                size: None,
                modified_ms: Some(1_798_500_000_000),
                created_ms: None,
                attributes: attributes::HAS_CHILDREN,
                kind: FileKind::Folder,
            },
            EntryRow {
                name: &names[1],
                extension_len: 4,
                size: Some(25_794_970),
                modified_ms: Some(1_798_453_800_000),
                created_ms: Some(1_798_000_000_000),
                attributes: attributes::READ_ONLY,
                kind: FileKind::Pdf,
            },
            EntryRow {
                name: &names[2],
                extension_len: 0,
                size: Some(0),
                modified_ms: Some(-1),
                created_ms: Some(0),
                attributes: 0,
                kind: FileKind::Other,
            },
        ];
        (
            encode_entries(ListingId(7), 1, 0, true, &rows),
            encode_order(ListingId(7), 2, 3, true, &[0, 2, 1]),
        )
    }

    /// The TypeScript decoder reads the same files. Set `GF_WRITE_FIXTURES=1` to update them.
    #[test]
    fn frames_match_the_shared_fixtures() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures");
        let (entries, order) = sample();
        for (name, bytes) in [
            ("listing-entries.bin", entries),
            ("listing-order.bin", order),
        ] {
            let path = dir.join(name);
            if std::env::var_os("GF_WRITE_FIXTURES").is_some() {
                std::fs::create_dir_all(&dir).unwrap();
                std::fs::write(&path, &bytes).unwrap();
            }
            assert_eq!(std::fs::read(&path).unwrap(), bytes, "{name} is stale");
        }
    }

    #[test]
    fn frames_are_aligned_even_when_empty() {
        assert_eq!(encode_entries(ListingId(1), 1, 0, false, &[]).len() % 8, 0);
        assert_eq!(
            encode_order(ListingId(1), 1, 0, false, &[]).len(),
            HEADER_LEN
        );
    }
}
