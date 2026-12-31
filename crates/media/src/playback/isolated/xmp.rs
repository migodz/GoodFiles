//! XMP: what programs for photos write about a picture, as XML.

use super::properties::Wanted;
use crate::text::zipped::{attribute, characters, events, xml_of};
use gf_contracts::media::PropertyKey;
use quick_xml::events::Event;

const MOST_NAMES: usize = 20;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Field {
    Title,
    Author,
    Rating,
}

impl Field {
    /// Everybody uses the prefixes of the specification.
    fn of(name: &str) -> Option<Self> {
        Some(match name {
            "dc:title" => Self::Title,
            "dc:creator" => Self::Author,
            "xmp:Rating" | "xap:Rating" => Self::Rating,
            _ => return None,
        })
    }
}

/// Reads as far as the text is in order.
pub fn read(xmp: Vec<u8>, wanted: &mut Wanted) {
    let mut titles = Vec::new();
    let mut authors = Vec::new();
    let mut rating = None;
    let mut field: Option<Field> = None;
    let mut text = String::new();
    let _ = events(&xml_of(xmp), |event| {
        match event {
            Event::Start(tag) => {
                // Short values may be written as attributes.
                if tag.name().as_ref() == "rdf:Description" {
                    rating = rating.take().or_else(|| attribute(tag, "Rating"));
                }
                field = Field::of(tag.name().as_ref()).or(field);
                text.clear();
            }
            Event::End(tag) => {
                let value = std::mem::take(&mut text).trim().to_owned();
                match field.filter(|_| !value.is_empty()) {
                    Some(Field::Title) => titles.push(value),
                    Some(Field::Author) if authors.len() < MOST_NAMES => authors.push(value),
                    Some(Field::Rating) => rating = Some(value),
                    _ => {}
                }
                if Field::of(tag.name().as_ref()).is_some() {
                    field = None;
                }
            }
            event if field.is_some() => characters(event, &mut text),
            _ => {}
        }
        Ok(())
    });
    // The first language is the default one.
    wanted.text(PropertyKey::Title, titles.first().map(String::as_str));
    wanted.text(PropertyKey::Author, Some(&authors.join("; ")));
    // Zero stands for none and a negative number for a rejected picture.
    let rating = rating.and_then(|rating| rating.trim().parse::<f64>().ok());
    if let Some(rating) = rating.filter(|rating| (1.0..=5.0).contains(rating)) {
        wanted.number(PropertyKey::Rating, rating.round());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gf_contracts::media::{Property, PropertyValue};

    #[test]
    fn values_may_be_elements_or_attributes() {
        let read = |inside: &str| {
            let mut wanted = Wanted::new(&[]);
            let text = format!("<x:xmpmeta><rdf:RDF>{inside}</rdf:RDF></x:xmpmeta>");
            read(text.into_bytes(), &mut wanted);
            let shown = |property: Property| match property.value {
                PropertyValue::Text(text) => text,
                other => format!("{other:?}"),
            };
            wanted.found.into_iter().map(shown).collect::<Vec<_>>()
        };
        assert_eq!(read("<rdf:Description xmp:Rating='3'/>"), ["Number(3.0)"]);
        assert_eq!(
            read(concat!(
                "<rdf:Description xmp:Rating='0'>",
                "<dc:title><rdf:Alt><rdf:li xml:lang='x-default'>Sea &amp; sky</rdf:li>",
                "<rdf:li xml:lang='de'>Meer</rdf:li></rdf:Alt></dc:title>",
                "<dc:creator><rdf:Seq><rdf:li>A</rdf:li><rdf:li>B</rdf:li></rdf:Seq>",
                "</dc:creator><xmp:Rating>5</xmp:Rating></rdf:Description>",
            )),
            ["Sea & sky", "A; B", "Number(5.0)"]
        );
        assert!(read("<rdf:Description xmp:Rating='-1'/>").is_empty());
        assert_eq!(read("<dc:title><rdf:li>Without an end"), ["Without an end"]);
    }
}
