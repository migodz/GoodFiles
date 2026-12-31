//! One value for each entry. What a saved file has is read there; only what differs from it is
//! in the memory of the process.

use crate::map::{Plain, View};

/// Keeps the memory close to what is used; doubling would waste up to half of it.
pub fn grow<T>(column: &mut Vec<T>, more: usize) {
    if column.capacity() - column.len() < more {
        column.reserve_exact(more.max(column.len() / 8).max(256));
    }
}

/// So many values are copied when one of them changes. Few, because changes are often far from
/// each other: a page would be copied for each of them.
const BLOCK: usize = 16;

const NONE: u32 = u32::MAX;

#[derive(Default)]
pub struct Column<T> {
    base: View<T>,
    /// Where the copy of each block of `base` is, in blocks. Empty while there are none.
    places: Vec<u32>,
    copies: Vec<T>,
    /// What comes after `base`.
    tail: Vec<T>,
}

impl<T: Plain> Column<T> {
    pub fn new(base: View<T>) -> Self {
        Self {
            base,
            places: vec![],
            copies: vec![],
            tail: vec![],
        }
    }

    pub fn len(&self) -> usize {
        self.base.slice().len() + self.tail.len()
    }

    #[inline]
    pub fn get(&self, at: usize) -> T {
        let base = self.base.slice();
        let Some(&value) = base.get(at) else {
            return self.tail[at - base.len()];
        };
        if let Some(&place) = self.places.get(at / BLOCK)
            && place != NONE
        {
            return self.copies[place as usize * BLOCK + at % BLOCK];
        }
        value
    }

    /// Copies nothing when the value stays the same.
    pub fn set(&mut self, at: usize, value: T) {
        if self.get(at) == value {
            return;
        }
        let length = self.base.slice().len();
        if at >= length {
            self.tail[at - length] = value;
            return;
        }
        self.change(at, value);
    }

    fn change(&mut self, at: usize, value: T) {
        let base = self.base.slice();
        if self.places.is_empty() {
            self.places = vec![NONE; base.len().div_ceil(BLOCK)];
        }
        let block = at / BLOCK;
        if self.places[block] == NONE {
            self.places[block] = (self.copies.len() / BLOCK) as u32;
            let start = block * BLOCK;
            grow(&mut self.copies, BLOCK);
            self.copies
                .extend_from_slice(&base[start..base.len().min(start + BLOCK)]);
            self.copies
                .resize(self.copies.len().next_multiple_of(BLOCK), T::default());
        }
        self.copies[self.places[block] as usize * BLOCK + at % BLOCK] = value;
    }

    pub fn push(&mut self, value: T) {
        grow(&mut self.tail, 1);
        self.tail.push(value);
    }

    pub fn shrink(&mut self) {
        self.tail.shrink_to_fit();
    }

    /// Memory of the process in use.
    pub fn bytes(&self) -> usize {
        self.base.bytes()
            + 4 * self.places.capacity()
            + size_of::<T>() * (self.copies.capacity() + self.tail.capacity())
    }

    /// The part of it that is a copy of a whole file.
    pub fn base(&self) -> usize {
        self.base.bytes()
    }

    pub fn mapped(&self) -> usize {
        self.base.mapped()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::map::Map;

    #[test]
    fn changes_are_kept_apart_from_the_file() {
        // More than one block, and not a whole number of them.
        for length in [1_u32, 16, 100] {
            let map = Map::memory(4 * length as usize, |bytes| {
                for (at, value) in bytes.chunks_mut(4).zip(0_u32..) {
                    at.copy_from_slice(&value.to_ne_bytes());
                }
                Ok(())
            });
            let mut column: Column<u32> =
                Column::new(map.unwrap().parts().next(length as usize).unwrap());
            let mut expected: Vec<u32> = (0..length).collect();
            let unchanged = column.bytes();
            for (at, &value) in expected.iter().enumerate() {
                column.set(at, value);
            }
            assert_eq!(column.bytes(), unchanged);
            for at in [0, 5, 15, 16, 31, 99, 0, 98] {
                if at < expected.len() {
                    expected[at] += 1000;
                    column.set(at, expected[at]);
                }
                expected.push(at as u32);
                column.push(at as u32);
                let last = expected.len() - 1;
                expected[last] += 7;
                column.set(last, expected[last]);
                assert_eq!(column.len(), expected.len());
                for (at, &value) in expected.iter().enumerate() {
                    assert_eq!(column.get(at), value, "{length} {at}");
                }
            }
        }
    }
}
