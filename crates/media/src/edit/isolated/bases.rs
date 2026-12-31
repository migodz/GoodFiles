//! Reduced pictures that stay in memory while they are edited, so that every step of a slider
//! only computes the edit.

use super::decode;
use crate::edit::engine::{self, Pixels};
use crate::location;
use crate::pictures::isolated::with_file;
use gf_contracts::ErrorInfo;
use gf_contracts::media::ImageEdit;
use std::path::{Path, PathBuf};

/// The picture on the screen, the same one smaller for the presets, and the one before.
const MOST: usize = 4;
const MOST_BYTES: usize = 400 << 20;

#[derive(Default)]
pub struct Bases {
    /// The one used last at the end.
    kept: Vec<Base>,
}

pub struct Base {
    path: PathBuf,
    /// Of the contents of the file.
    stamp: String,
    pub pixels: Pixels,
    /// Size relative to the original.
    pub scale: f32,
    pub profile: Option<Vec<u8>>,
}

impl Base {
    fn longer(&self) -> u32 {
        self.pixels.width.max(self.pixels.height)
    }
}

impl Bases {
    /// The picture of a file whose longer side has at least `step` pixels, if it has so many,
    /// and not many more.
    pub fn get(&mut self, path: &Path, step: u32, alive: &dyn Fn()) -> Result<&Base, ErrorInfo> {
        let stamp = location::look(path, alive)?.stamp();
        self.kept
            .retain(|base| base.path != path || base.stamp == stamp);
        let enough =
            |base: &Base| base.path == path && (base.longer() >= step || base.scale == 1.0);
        let suits = |base: &Base| enough(base) && base.longer() <= step.saturating_mul(3) / 2;
        let base = if let Some(place) = self.kept.iter().position(suits) {
            self.kept.remove(place)
        } else if let Some(larger) = self.kept.iter().find(|base| enough(base)) {
            reduced(larger, step)?
        } else {
            let original = with_file(path, alive, |file| Ok(file.size()?.shown()))?;
            let (decoded, about) = decode(path, step, alive)?;
            let pixels = decoded.pixels;
            let longer = |(width, height): (u32, u32)| width.max(height).max(1) as f32;
            Base {
                path: path.to_owned(),
                stamp,
                scale: (longer((pixels.width, pixels.height)) / longer(original)).min(1.0),
                pixels,
                profile: about.profile,
            }
        };
        self.kept.push(base);
        let bytes = |kept: &[Base]| {
            kept.iter()
                .map(|base| base.pixels.data.len())
                .sum::<usize>()
        };
        while self.kept.len() > MOST || self.kept.len() > 1 && bytes(&self.kept) > MOST_BYTES {
            self.kept.remove(0);
        }
        Ok(&self.kept[self.kept.len() - 1])
    }
}

fn reduced(larger: &Base, step: u32) -> Result<Base, ErrorInfo> {
    let mut smaller = ImageEdit::default();
    if larger.pixels.width >= larger.pixels.height {
        smaller.output_width = Some(step);
    } else {
        smaller.output_height = Some(step);
    }
    let pixels = engine::render(&larger.pixels, &smaller, 1.0)?;
    let longer = pixels.width.max(pixels.height);
    Ok(Base {
        path: larger.path.clone(),
        stamp: larger.stamp.clone(),
        scale: larger.scale * longer as f32 / larger.longer() as f32,
        pixels,
        profile: larger.profile.clone(),
    })
}
