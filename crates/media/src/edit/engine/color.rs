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

/// Added to a number, this leaves its nearest whole one in the lowest bits. That is quicker than
/// converting it. The number must be smaller than a third of this one.
pub(super) const WHOLE: f32 = 12_582_912.0;

/// Pixels that are looked up together. The numbers around the table are then calculated side
/// by side, and only the reading itself is done one by one.
const GROUP: usize = 16;

/// Two curves as one table, from 0 to `most`. Each step has both values there, and how much
/// they grow up to the next one.
struct Curves {
    values: Box<[[f32; 4]; STEPS + 1]>,
    steps: f32,
}

impl Curves {
    fn new(most: f32, value: impl Fn(f32) -> [f32; 2]) -> Self {
        let at = |step: usize| value(step.min(STEPS) as f32 / STEPS as f32 * most);
        let mut values = Box::new([[0.0; 4]; STEPS + 1]);
        let mut next = at(0);
        for (step, out) in values.iter_mut().enumerate() {
            let low = next;
            next = at(step + 1);
            *out = [low[0], low[1], next[0] - low[0], next[1] - low[1]];
        }
        Self {
            values,
            steps: STEPS as f32 / most,
        }
    }

    /// The values of both curves at each of these places, which are not negative.
    #[inline(always)]
    fn at(&self, places: &[f32; GROUP]) -> [[f32; GROUP]; 2] {
        let mut steps = [0; GROUP];
        let mut parts = [0.0; GROUP];
        for index in 0..GROUP {
            let place = places[index] * self.steps;
            // The nearest one to half a step less is the one below.
            let step = place - 0.5 + WHOLE;
            steps[index] = step.to_bits() & (2 * STEPS as u32 - 1);
            parts[index] = place - (step - WHOLE);
        }
        let mut found = [[0.0; GROUP]; 4];
        for index in 0..GROUP {
            let values = &self.values[(steps[index] as usize).min(STEPS)];
            for (found, value) in found.iter_mut().zip(values) {
                found[index] = *value;
            }
        }
        let [mut first, mut second, more, other] = found;
        for index in 0..GROUP {
            first[index] += more[index] * parts[index];
            second[index] += other[index] * parts[index];
        }
        [first, second]
    }
}

/// Multiplies the light of a channel, and turns the result into the stored value again.
struct Light {
    /// Above this value, the powers in [`decode`] and [`encode`] cancel each other out, and a
    /// straight line remains.
    straight: f32,
    slope: f32,
    /// For darker ones. It is so fine that the nearest value will do, and exact for the values
    /// that a picture has before anything has changed them.
    dark: Box<[f32; 4096]>,
}

impl Light {
    const STEPS: f32 = 255.0 * 16.0;

    fn new(gain: f32) -> Self {
        let straight = larger(DARK, encode(DARK_LIGHT / gain));
        let value = |step: usize| {
            let place = step as f32 / Self::STEPS;
            // Never read much above.
            if place > straight + 0.01 {
                0.0
            } else {
                encode(decode(place) * gain)
            }
        };
        Self {
            straight,
            slope: gain.powf(1.0 / 2.4),
            dark: Box::new(std::array::from_fn(value)),
        }
    }

    #[inline(always)]
    fn apply(&self, values: &mut [f32; GROUP]) {
        let mut dark = 0;
        for value in &*values {
            dark += u32::from(*value <= self.straight);
        }
        let before = *values;
        for value in &mut *values {
            *value = (*value + 0.055) * self.slope - 0.055;
        }
        if dark == 0 {
            return;
        }
        for (value, before) in values.iter_mut().zip(before) {
            if before <= self.straight {
                *value = self.dark[((before * Self::STEPS + WHOLE).to_bits() & 4095) as usize];
            }
        }
    }
}

/// The adjustments prepared for many pixels.
pub(super) struct Color {
    /// Exposure and white balance. Results above 1 are kept for the curve of the brightness.
    light: Option<[Light; 3]>,
    tone: Option<Tone>,
    saturation: f32,
    vibrance: f32,
}

struct Tone {
    /// The brightness, and how much the color grows with it.
    curves: Curves,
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
        let light = lit.then(|| gains.map(Light::new));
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
    #[inline(always)]
    pub fn apply(&self, planes: [&mut [f32]; 3]) {
        let [red, green, blue] = planes;
        let (red, red_end) = red.as_chunks_mut::<GROUP>();
        let (green, green_end) = green.as_chunks_mut::<GROUP>();
        let (blue, blue_end) = blue.as_chunks_mut::<GROUP>();
        for ((red, green), blue) in red.iter_mut().zip(green).zip(blue) {
            self.change([red, green, blue]);
        }
        let mut end = [[0.0; GROUP]; 3];
        let ends = [red_end, green_end, blue_end];
        for (group, end) in end.iter_mut().zip(&ends) {
            group[..end.len()].copy_from_slice(end);
        }
        self.change(end.each_mut());
        for (group, end) in end.iter().zip(ends) {
            end.copy_from_slice(&group[..end.len()]);
        }
    }

    #[inline(always)]
    fn change(&self, [red, green, blue]: [&mut [f32; GROUP]; 3]) {
        if let Some(light) = &self.light {
            for (light, values) in light.iter().zip([&mut *red, green, blue]) {
                light.apply(values);
            }
        }
        let mut before = [0.0; GROUP];
        for x in 0..GROUP {
            before[x] = RED * red[x] + GREEN * green[x] + BLUE * blue[x];
        }
        let [after, strength] = match &self.tone {
            Some(tone) => tone.curves.at(&before),
            None => [before, [1.0; GROUP]],
        };
        for x in 0..GROUP {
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

/// The stored value up to which the light grows evenly, and the light there.
const DARK: f32 = 0.04045;
const DARK_LIGHT: f32 = 0.003_130_8;

/// From the stored value to the amount of light.
pub(super) fn decode(value: f32) -> f32 {
    if value <= DARK {
        value / 12.92
    } else {
        ((value + 0.055) / 1.055).powf(2.4)
    }
}

pub(super) fn encode(light: f32) -> f32 {
    if light <= DARK_LIGHT {
        light * 12.92
    } else {
        1.055 * light.powf(1.0 / 2.4) - 0.055
    }
}

impl Tone {
    fn new(adjust: &Adjustments, most: f32) -> Self {
        let brightness = |x: f32| {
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
        };
        let curves = Curves::new(most, |x| {
            let bright = brightness(x);
            let ratio = (bright + 0.02) / (x + 0.02);
            // Where shadows get much brighter, full color would show the noise in them.
            let color = if ratio > 1.0 { ratio.powf(0.7) } else { ratio };
            [bright, color]
        });
        Self { curves }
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
