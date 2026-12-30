//! Decoded pixels and what the application does with them itself.

/// Lines from top to bottom without gaps, in the order blue, green, red and, with four
/// channels, how opaque the pixel is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pixels {
    pub width: u32,
    pub height: u32,
    pub channels: usize,
    pub data: Vec<u8>,
}

impl Pixels {
    /// The picture as it is meant to be shown. The number is that of EXIF.
    pub fn turned(self, orientation: u8) -> Self {
        if !(2..=8).contains(&orientation) {
            return self;
        }
        let (width, height) = (self.width as usize, self.height as usize);
        let exchanged = orientation >= 5;
        let (new_width, new_height) = if exchanged {
            (height, width)
        } else {
            (width, height)
        };
        // Where the pixel that is shown at a place is stored.
        let stored = |x: usize, y: usize| match orientation {
            2 => (width - 1 - x, y),
            3 => (width - 1 - x, height - 1 - y),
            4 => (x, height - 1 - y),
            5 => (y, x),
            6 => (y, height - 1 - x),
            7 => (width - 1 - y, height - 1 - x),
            _ => (width - 1 - y, x),
        };
        let mut data = Vec::with_capacity(self.data.len());
        for y in 0..new_height {
            for x in 0..new_width {
                let (x, y) = stored(x, y);
                let start = (y * width + x) * self.channels;
                data.extend_from_slice(&self.data[start..start + self.channels]);
            }
        }
        Self {
            width: new_width as u32,
            height: new_height as u32,
            channels: self.channels,
            data,
        }
    }

    /// Leaves out the fourth channel when every pixel is opaque.
    pub fn without_needless_alpha(self) -> Self {
        let (pixels, _) = self.data.as_chunks::<4>();
        if self.channels == 4 && pixels.iter().all(|pixel| pixel[3] == u8::MAX) {
            self.without_alpha()
        } else {
            self
        }
    }

    pub fn without_alpha(mut self) -> Self {
        if self.channels == 4 {
            let (pixels, _) = self.data.as_chunks::<4>();
            let colors = pixels.iter().flat_map(|pixel| &pixel[..3]);
            self.data = colors.copied().collect();
            self.channels = 3;
        }
        self
    }

    /// Puts the picture on a larger transparent one. `None` when it does not fit.
    pub fn placed(&self, left: u32, top: u32, width: u32, height: u32) -> Option<Self> {
        let fits = self.channels == 4
            && left.checked_add(self.width)? <= width
            && top.checked_add(self.height)? <= height;
        if !fits {
            return None;
        }
        let line = width as usize * 4;
        let mut data = vec![0; line * height as usize];
        let own_line = self.width as usize * 4;
        let lines = data.chunks_exact_mut(line).skip(top as usize);
        for (into, from) in lines.zip(self.data.chunks_exact(own_line)) {
            into[left as usize * 4..][..own_line].copy_from_slice(from);
        }
        Some(Self {
            width,
            height,
            channels: 4,
            data,
        })
    }
}

/// The largest size with this ratio whose longer side is at most `step`.
pub fn fit(width: u32, height: u32, step: u32) -> (u32, u32) {
    let longer = width.max(height);
    if longer <= step {
        return (width, height);
    }
    let scaled = |side: u32| {
        let side = u64::from(side) * u64::from(step) + u64::from(longer) / 2;
        u32::try_from(side / u64::from(longer)).map_or(step, |side| side.max(1))
    };
    (scaled(width), scaled(height))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One channel, so that the numbers are easy to read.
    fn letters(width: u32, text: &str) -> Pixels {
        Pixels {
            width,
            height: text.len() as u32 / width,
            channels: 1,
            data: text.into(),
        }
    }

    #[test]
    fn every_orientation_shows_the_same_picture() {
        // How a camera stores "abc" over "def" for each number, line by line.
        for (orientation, width, stored) in [
            (1, 3, "abcdef"),
            (2, 3, "cbafed"),
            (3, 3, "fedcba"),
            (4, 3, "defabc"),
            (5, 2, "adbecf"),
            (6, 2, "cfbead"),
            (7, 2, "fcebda"),
            (8, 2, "daebfc"),
        ] {
            let shown = letters(width, stored).turned(orientation);
            assert_eq!(shown, letters(3, "abcdef"), "{orientation}");
        }
    }

    #[test]
    fn a_picture_that_only_claims_transparency_becomes_opaque() {
        let picture = |alpha: u8| Pixels {
            width: 2,
            height: 1,
            channels: 4,
            data: vec![1, 2, 3, 255, 4, 5, 6, alpha],
        };
        let opaque = picture(255).without_needless_alpha();
        assert_eq!((opaque.channels, opaque.data), (3, vec![1, 2, 3, 4, 5, 6]));
        assert_eq!(picture(254).without_needless_alpha(), picture(254));
    }

    #[test]
    fn a_part_takes_its_place_in_the_whole() {
        let part = Pixels {
            width: 1,
            height: 1,
            channels: 4,
            data: vec![9; 4],
        };
        let whole = part.placed(1, 1, 2, 2).unwrap();
        assert_eq!(whole.data[..12], [0; 12]);
        assert_eq!(whole.data[12..], [9; 4]);
        assert_eq!(part.placed(2, 0, 2, 2), None);
        assert_eq!(part.placed(u32::MAX, 0, 2, 2), None);
    }

    #[test]
    fn sizes_keep_their_ratio_and_never_grow() {
        assert_eq!(fit(4000, 3000, 512), (512, 384));
        assert_eq!(fit(3000, 4000, 512), (384, 512));
        assert_eq!(fit(300, 200, 512), (300, 200));
        assert_eq!(fit(10_000, 1, 128), (128, 1));
    }
}
