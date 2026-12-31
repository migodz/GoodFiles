//! What documents say about themselves.

use gf_contracts::media::{Property, PropertyKey, PropertyValue};

const LONGEST_TEXT: usize = 500;

/// Properties in the order in which they are shown, each once.
#[derive(Default)]
pub struct Facts(Vec<Property>);

impl Facts {
    pub fn text(&mut self, key: PropertyKey, text: &str) {
        let text = text.trim();
        if !text.is_empty() {
            let text = text.chars().take(LONGEST_TEXT).collect();
            self.add(key, PropertyValue::Text(text));
        }
    }

    /// Programs write 0 for what they did not count.
    pub fn count(&mut self, key: PropertyKey, count: u32) {
        if count > 0 {
            self.add(key, PropertyValue::Number(count.into()));
        }
    }

    fn add(&mut self, key: PropertyKey, value: PropertyValue) {
        if !self.0.iter().any(|known| known.key == key) {
            self.0.push(Property { key, value });
        }
    }

    pub fn finish(self) -> Vec<Property> {
        self.0
    }
}
