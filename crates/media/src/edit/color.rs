//! Light and color, for each pixel by itself.
//!
//! White balance and exposure act on the amount of light. The other tones are one smooth curve
//! on the brightness, and the color follows it, so that no channel is cut off alone and hues
//! stay what they are.

use gf_contracts::media::Adjustments;

/// Shares of red, green and blue in the brightness (Rec. 709).
pub(super) const RED: f32 = 0.2126;
pub(super) const GREEN: f32 = 0.7152;
pub(super) const BLUE: f32 = 0.0722;

/// Stops for a value of 1.
pub(super) const EXPOSURE: f32 = 2.0;
pub(super) const TEMPERATURE: f32 = 0.5;
pub(super) const TINT: f32 = 0.35;

const STEPS: usize = 1024;

/// A curve as a table, from 0 to `most`.
struct Curve {
    values: Box<[f32; STEPS + 2]>,
    steps: f32,
}

impl Curve {
    fn new(most: f32, value: impl Fn(f32) -> f32) -> Self {
        let mut values = Box::new([0.0; STEPS + 2]);
        for (step, out) in values.iter_mut().enumerate() {
            *out = value(step.min(STEPS) as f32 / STEPS as f32 * most);
        }
        Self {
            values,
            steps: STEPS as f32 / most,
        }
    }

    #[inline(always)]
    fn at(&self, x: f32) -> f32 {
        let x = x * self.steps;
        let index = (x as usize).min(STEPS);
        let (low, high) = (self.values[index], self.values[index + 1]);
        low + (high - low) * (x - index as f32)
    }
}

/// The adjustments prepared for many pixels.
pub(super) struct Color {
    /// Exposure and white balance. Results above 1 are kept for the curve of the brightness.
    light: Option<[Curve; 3]>,
    tone: Option<Tone>,
    saturation: f32,
    vibrance: f32,
}

struct Tone {
    brightness: Curve,
    /// How much the color grows with the brightness.
    color: Curve,
}

#[derive(Default)]
pub(super) struct Scratch {
    /// Before the curve.
    before: Vec<f32>,
    after: Vec<f32>,
    strength: Vec<f32>,
}

impl Color {
    /// `None` when nothing changes.
    pub fn new(adjust: &Adjustments) -> Option<Self> {
        let curved = [
            adjust.contrast,
            adjust.highlights,
            adjust.shadows,
            adjust.whites,
            adjust.blacks,
        ];
        let lit = [adjust.exposure, adjust.temperature, adjust.tint];
        let lit = lit.iter().any(|&value| value != 0.0);
        let curved = curved.iter().any(|&value| value != 0.0);
        if !lit && !curved && adjust.saturation == 0.0 && adjust.vibrance == 0.0 {
            return None;
        }
        let gains = gains(adjust);
        let light = lit.then(|| gains.map(|gain| Curve::new(1.0, |x| encode(decode(x) * gain))));
        let [red, green, blue] = gains.map(encode);
        let most = (RED * red + GREEN * green + BLUE * blue).max(1.0);
        Some(Self {
            light,
            tone: (lit || curved).then(|| Tone::new(adjust, most)),
            saturation: 1.0 + adjust.saturation,
            vibrance: adjust.vibrance,
        })
    }

    /// Changes one row.
    pub fn apply(&self, planes: [&mut [f32]; 3], scratch: &mut Scratch) {
        let width = planes[0].len();
        if let Some(light) = &self.light {
            let [red, green, blue] = light;
            let [r, g, b] = planes;
            for ((r, g), b) in r.iter_mut().zip(g.iter_mut()).zip(b.iter_mut()) {
                (*r, *g, *b) = (red.at(*r), green.at(*g), blue.at(*b));
            }
            self.finish([r, g, b], width, scratch);
        } else {
            self.finish(planes, width, scratch);
        }
    }

    fn finish(&self, planes: [&mut [f32]; 3], width: usize, scratch: &mut Scratch) {
        let [red, green, blue] = planes.map(|plane| &mut plane[..width]);
        let Scratch {
            before,
            after,
            strength,
        } = scratch;
        before.resize(width, 0.0);
        after.resize(width, 0.0);
        strength.resize(width, 0.0);
        let (before, after, strength) = (
            &mut before[..width],
            &mut after[..width],
            &mut strength[..width],
        );
        for x in 0..width {
            before[x] = RED * red[x] + GREEN * green[x] + BLUE * blue[x];
        }
        if let Some(tone) = &self.tone {
            for x in 0..width {
                after[x] = tone.brightness.at(before[x]);
                strength[x] = tone.color.at(before[x]);
            }
        } else {
            after.copy_from_slice(before);
            strength.fill(1.0);
        }
        for x in 0..width {
            let (r, g, b) = (red[x], green[x], blue[x]);
            let (from, to) = (before[x], after[x]);
            let (high, low) = (larger(larger(r, g), b), smaller(smaller(r, g), b));
            let factor = strength[x] * self.saturation * self.vivid(r, g, b, high, low);
            // Where a channel would exceed its limit, the pixel gets darker by a part of the
            // excess and paler for the rest. Only darker would look dull, only paler makes red
            // flowers pink.
            let excess = larger(0.0, to + (high - from) * factor - 1.0);
            let share = 1.0 / (1.0 + 0.6 * excess);
            let (to, factor) = (to * share, factor * share);
            let above = (1.0 - to) / ((high - from) * factor + 1e-6);
            let below = to / ((from - low) * factor + 1e-6);
            let factor = factor * smaller(1.0, smaller(above, below));
            let mix = |value: f32| smaller(1.0, larger(0.0, to + (value - from) * factor));
            (red[x], green[x], blue[x]) = (mix(r), mix(g), mix(b));
        }
    }

    /// Vibrance: mostly for pale colors, and less for those of skin.
    #[inline(always)]
    fn vivid(&self, r: f32, g: f32, b: f32, high: f32, low: f32) -> f32 {
        let range = high - low;
        let pale = 1.0 - range / (high + 1e-3);
        // Skin of every shade lies between red and yellow.
        let hue = (g - b) / (range + 1e-3);
        let ordered = if (r >= g) & (g >= b) { 1.0 } else { 0.0 };
        let away = (hue - 0.42) * 2.6;
        let skin = ordered * larger(0.0, 1.0 - away * away);
        let more = pale * (1.0 - 0.6 * skin) * 1.2;
        let less = 0.4 + 0.4 * pale;
        1.0 + self.vibrance * if self.vibrance > 0.0 { more } else { less }
    }
}

/// `f32::max` treats values that are not numbers in a special way, which costs time.
#[inline(always)]
pub(super) fn larger(a: f32, b: f32) -> f32 {
    if a > b { a } else { b }
}

#[inline(always)]
pub(super) fn smaller(a: f32, b: f32) -> f32 {
    if a < b { a } else { b }
}

/// Factors for the light in each channel. White balance keeps the brightness of grey.
fn gains(adjust: &Adjustments) -> [f32; 3] {
    let red = (adjust.temperature * TEMPERATURE).exp2();
    let green = (-adjust.tint * TINT).exp2();
    let blue = 1.0 / red;
    let grey = RED * red + GREEN * green + BLUE * blue;
    let exposure = (adjust.exposure * EXPOSURE).exp2() / grey;
    [red * exposure, green * exposure, blue * exposure]
}

/// From the stored value to the amount of light.
pub(super) fn decode(value: f32) -> f32 {
    if value <= 0.04045 {
        value / 12.92
    } else {
        ((value + 0.055) / 1.055).powf(2.4)
    }
}

pub(super) fn encode(light: f32) -> f32 {
    if light <= 0.003_130_8 {
        light * 12.92
    } else {
        1.055 * light.powf(1.0 / 2.4) - 0.055
    }
}

impl Tone {
    fn new(adjust: &Adjustments, most: f32) -> Self {
        let brightness = Curve::new(most, |x| {
            let x = roll_off(x, most);
            let x = both_ways(x, adjust.blacks, |x, amount| {
                x + 0.12 * amount * (1.0 - x).powi(4)
            });
            let x = both_ways(x, adjust.shadows, lift);
            // Bright tones are the mirror image of dark ones.
            let x = 1.0 - both_ways(1.0 - x, -adjust.highlights, lift);
            let x = 1.0
                - both_ways(1.0 - x, -adjust.whites, |x, amount| {
                    x + 0.12 * amount * (1.0 - x).powi(4)
                });
            both_ways(x, adjust.contrast, |x, amount| {
                let turn = std::f32::consts::TAU;
                x - 0.6 * amount * (turn * x).sin() / turn
            })
        });
        let color = Curve::new(most, |x| {
            let ratio = (brightness.at(x) + 0.02) / (x + 0.02);
            // Where shadows get much brighter, full color would show the noise in them.
            if ratio > 1.0 { ratio.powf(0.7) } else { ratio }
        });
        Self { brightness, color }
    }
}

/// Fits what exposure made brighter than white below it, instead of cutting it off. Darker
/// tones stay as they are.
fn roll_off(x: f32, most: f32) -> f32 {
    const KNEE: f32 = 0.6;
    if x <= KNEE {
        return x;
    }
    let (over, limit) = ((x - KNEE) / (1.0 - KNEE), (most - KNEE) / (1.0 - KNEE));
    KNEE + (1.0 - KNEE) * over * (1.0 + over / (limit * limit)) / (1.0 + over)
}

/// Brightens the darkest fifth most, and nothing at both ends.
fn lift(x: f32, amount: f32) -> f32 {
    x + 2.0 * amount * x * (1.0 - x).powi(4)
}

/// Applies a rising curve for a positive amount and its inverse for a negative one, which
/// therefore rises as well and undoes the former.
fn both_ways(x: f32, amount: f32, curve: impl Fn(f32, f32) -> f32) -> f32 {
    if amount == 0.0 {
        return x;
    }
    if amount > 0.0 {
        return curve(x, amount).clamp(0.0, 1.0);
    }
    let (mut low, mut high) = (0.0, 1.0);
    for _ in 0..22 {
        let middle = (low + high) / 2.0;
        if curve(middle, -amount) < x {
            low = middle;
        } else {
            high = middle;
        }
    }
    (low + high) / 2.0
}
