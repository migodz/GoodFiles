//! What the "automatic" button proposes. Everything here prefers doing nothing: a wrong
//! proposal is worse than none.

use super::color::{BLUE, EXPOSURE, GREEN, RED, TEMPERATURE, TINT, decode};
use super::{Pixels, render};
use gf_contracts::media::{Adjustments, Crop, EditSuggestion, ImageEdit};

/// Longest side of the picture that is examined; more pixels do not tell more.
const EXAMINED: u32 = 800;
/// The same for finding what a picture shows.
const OVERVIEW: u32 = 128;

/// Light, white balance, a straight horizon and up to three crops with different proportions.
/// The crops are relative to the straightened picture, as in `ImageEdit`.
pub fn suggest(pixels: &Pixels) -> EditSuggestion {
    let small = reduced(pixels, 0.0, EXAMINED);
    let straighten = small.as_ref().map_or(0.0, level);
    let overview = small
        .as_ref()
        .and_then(|small| reduced(small, straighten, OVERVIEW));
    EditSuggestion {
        adjust: small.as_ref().map(light).unwrap_or_default(),
        straighten,
        crops: overview.as_ref().map(crops).unwrap_or_default(),
    }
}

fn reduced(pixels: &Pixels, straighten: f32, longest: u32) -> Option<Pixels> {
    let mut edit = ImageEdit {
        straighten,
        ..ImageEdit::default()
    };
    if pixels.width.max(pixels.height) > longest {
        if pixels.width > pixels.height {
            edit.output_width = Some(longest);
        } else {
            edit.output_height = Some(longest);
        }
    }
    render(pixels, &edit, 1.0).ok()
}

/// Red, green and blue from 0 to 1 of the pixels that can be seen.
fn visible(pixels: &Pixels) -> impl Iterator<Item = [f32; 3]> {
    let all = pixels.data.as_chunks::<4>().0.iter();
    all.filter(|pixel| pixel[3] > 127)
        .map(|&[r, g, b, _]| [r, g, b].map(|value| f32::from(value) / 255.0))
}

fn brightness([r, g, b]: [f32; 3]) -> f32 {
    RED * r + GREEN * g + BLUE * b
}

fn light(pixels: &Pixels) -> Adjustments {
    let mut counts = [0u32; 256];
    for color in visible(pixels) {
        counts[(brightness(color) * 255.0 + 0.5) as usize] += 1;
    }
    let total: u32 = counts.iter().sum();
    // Too little to judge.
    if total < 64 {
        return Adjustments::default();
    }
    // Brightness that this share of the pixels does not exceed.
    let up_to = |share: f32| {
        let mut left = (total as f32 * share) as u32;
        let found = counts.iter().position(|&count| {
            let found = count > left;
            left = left.saturating_sub(count);
            found
        });
        found.unwrap_or(255) as f32 / 255.0
    };
    let (black, dark, middle) = (up_to(0.005), up_to(0.1), up_to(0.5));
    let (bright, white) = (up_to(0.9), up_to(0.995));
    // One plain color has no light to correct.
    if white - black < 0.05 {
        return Adjustments::default();
    }
    let stops = |from: f32, to: f32| (decode(to) / decode(from.max(0.02))).log2();

    // Dark and bright pictures are often meant to be so; unused space above is a better sign.
    let mut exposure = 0.3 * stops(middle, middle.clamp(0.3, 0.7));
    if white < 0.8 {
        exposure += 0.35 * stops(white, 0.92);
    }
    let exposure = exposure.min(stops(white, 1.0)).clamp(-0.5, 1.6);
    let exposure = if exposure.abs() < 0.1 { 0.0 } else { exposure };
    // Where the ends of the tones are after that.
    let brighter = (exposure / 2.4).exp2();
    let (black, white) = (black * brighter, (white * brighter).min(1.0));
    let spread = (bright - dark) * brighter;
    let gap = |distance: f32, factor: f32, most: f32| (distance.max(0.0) * factor).min(most);
    let (temperature, tint) = balance(pixels, total);
    let round = |value: f32| (value * 100.0).round() / 100.0 + 0.0;
    Adjustments {
        exposure: round(exposure / EXPOSURE),
        contrast: round(gap(0.35 - spread, 1.0, 0.25)),
        whites: round(gap(0.93 - white, 1.5, 0.3)),
        blacks: round(-gap(black - 0.08, 1.2, 0.2)),
        temperature: round(temperature),
        tint: round(tint),
        ..Adjustments::default()
    }
}

/// White balance from the pixels that are nearly grey. When all of them lean the same way, that
/// is the light and not what the picture shows.
fn balance(pixels: &Pixels, total: u32) -> (f32, f32) {
    let mut count = 0u32;
    let mut sums = [0.0f64; 4];
    for color in visible(pixels) {
        let high = color.iter().copied().fold(0.0, f32::max);
        let low = color.iter().copied().fold(1.0, f32::min);
        if !(0.15..0.96).contains(&high) || high - low > 0.3 * high {
            continue;
        }
        let [r, g, b] = color.map(|value| decode(value.max(0.02)).log2());
        // How much warmer than cold, and how much greener than purple.
        let (warm, green) = (f64::from(r - b), f64::from(g - (r + b) / 2.0));
        for (sum, value) in sums
            .iter_mut()
            .zip([warm, green, warm * warm, green * green])
        {
            *sum += value;
        }
        count += 1;
    }
    if f64::from(count) < 0.2 * f64::from(total) {
        return (0.0, 0.0);
    }
    let [warm, green, warm_squared, green_squared] = sums.map(|sum| sum / f64::from(count));
    let correct = |mean: f64, squared: f64, unit: f32, tolerated: f64| {
        let variation = (squared - mean * mean).max(0.0).sqrt();
        let certain = mean.abs() - tolerated - 0.7 * variation;
        (0.6 * certain.max(0.0) * mean.signum()) as f32 / unit
    };
    (
        -correct(warm, warm_squared, 2.0 * TEMPERATURE, 0.12).clamp(-0.25, 0.25),
        correct(green, green_squared, TINT, 0.1).clamp(-0.15, 0.15),
    )
}

/// Steps of a quarter of a degree, from -45 to 45.
const ANGLES: usize = 360;
/// Side of the squares in which the direction of edges is measured.
const SQUARE: usize = 16;

/// The angle that makes the horizon horizontal or buildings upright, 0 when it is not certain.
fn level(pixels: &Pixels) -> f32 {
    let (width, height) = (pixels.width as usize, pixels.height as usize);
    if width < 4 * SQUARE || height < 4 * SQUARE {
        return 0.0;
    }
    let values: Vec<f32> = pixels
        .data
        .as_chunks::<4>()
        .0
        .iter()
        .map(|&[r, g, b, a]| brightness([r, g, b].map(f32::from)) * f32::from(a) / 65025.0)
        .collect();
    let mut weights = [0.0f32; ANGLES];
    for top in (1..height - SQUARE - 1).step_by(SQUARE / 2) {
        for left in (1..width - SQUARE - 1).step_by(SQUARE / 2) {
            let (angle, weight) = direction(&values, width, left, top);
            let bin = ((angle + 45.0) * 4.0) as usize;
            weights[bin.min(ANGLES - 1)] += weight;
        }
    }
    // Edges around an angle, which are all within a degree of it.
    let around = |bin: usize| {
        let bins = bin.saturating_sub(4)..(bin + 5).min(ANGLES);
        bins.clone().map(|bin| weights[bin]).sum::<f32>()
    };
    let center = ANGLES / 2;
    // A camera is seldom held worse than this, so other lines are part of the scene.
    let possible = center - 40..=center + 40;
    let best = possible.max_by(|&a, &b| around(a).total_cmp(&around(b)));
    let best = best.unwrap_or(center);
    let strength = around(best);
    let all: f32 = weights.iter().sum();
    // Lines of half the width of the picture, much more than by chance, and none that are
    // straight already.
    let needed = width.min(height) as f32 / SQUARE as f32;
    if strength < needed || strength < 0.3 * all || around(center) > 0.4 * strength {
        return 0.0;
    }
    let bins = best - 4..best + 5;
    let mean = bins.map(|bin| weights[bin] * ((bin as f32 + 0.5) / 4.0 - 45.0));
    let angle = mean.sum::<f32>() / strength;
    if angle.abs() < 0.4 {
        return 0.0;
    }
    -(angle * 10.0).round() / 10.0
}

/// How far the edges in a square are from horizontal or vertical, in degrees clockwise, and how
/// much that counts: 0 to 1.
fn direction(values: &[f32], width: usize, left: usize, top: usize) -> (f32, f32) {
    let (mut across, mut down, mut both) = (0.0, 0.0, 0.0);
    for y in top..top + SQUARE {
        for x in left..left + SQUARE {
            let at = |x: usize, y: usize| values[y * width + x];
            let sides = |x: usize| 3.0 * (at(x, y - 1) + at(x, y + 1)) + 10.0 * at(x, y);
            let ends = |y: usize| 3.0 * (at(x - 1, y) + at(x + 1, y)) + 10.0 * at(x, y);
            let (dx, dy) = (
                (sides(x + 1) - sides(x - 1)) / 32.0,
                (ends(y + 1) - ends(y - 1)) / 32.0,
            );
            across += dx * dx;
            down += dy * dy;
            both += dx * dy;
        }
    }
    let energy = across + down;
    let difference: f32 = across - down;
    let clear = (difference * difference + 4.0 * both * both).sqrt() / (energy + 1e-6);
    // Weak edges are noise, and those with several directions are not lines.
    let weight = ((clear - 0.9) * 12.0).clamp(0.0, 1.0) * (energy * 10.0).min(1.0);
    let angle = (2.0 * both).atan2(difference).to_degrees() / 2.0;
    (angle - 90.0 * (angle / 90.0).round(), weight)
}

/// Sums over any rectangle in constant time.
struct Sums {
    width: usize,
    values: Vec<f64>,
}

impl Sums {
    fn new(width: usize, height: usize, value: impl Fn(usize, usize) -> f32) -> Self {
        let mut values = vec![0.0; (width + 1) * (height + 1)];
        for y in 0..height {
            let mut row = 0.0;
            for x in 0..width {
                row += f64::from(value(x, y));
                values[(y + 1) * (width + 1) + x + 1] = values[y * (width + 1) + x + 1] + row;
            }
        }
        Self { width, values }
    }

    fn of(&self, x: usize, y: usize, width: usize, height: usize) -> f32 {
        let at = |x: usize, y: usize| self.values[y * (self.width + 1) + x];
        let (right, bottom) = (x + width, y + height);
        (at(right, bottom) - at(x, bottom) - at(right, y) + at(x, y)) as f32
    }
}

/// Rectangles around what stands out, placed by the rule of thirds.
fn crops(pixels: &Pixels) -> Vec<Crop> {
    let (width, height) = (pixels.width as usize, pixels.height as usize);
    // Nothing remains to be cut from a tiny or extremely narrow picture.
    if width.min(height) < 24 {
        return vec![];
    }
    let interest = interest(pixels, width, height);
    let at = |x: usize, y: usize| interest[y * width + x];
    let sums = Sums::new(width, height, at);
    let across = Sums::new(width, height, |x, y| at(x, y) * (x as f32 + 0.5));
    let down = Sums::new(width, height, |x, y| at(x, y) * (y as f32 + 0.5));
    let total = sums.of(0, 0, width, height);
    if total <= 0.0 {
        return vec![];
    }
    let area = (width * height) as f32;

    // Higher is better. Everything is relative to the whole picture.
    let score = |x: usize, y: usize, w: usize, h: usize| {
        let inside = sums.of(x, y, w, h);
        if inside <= 0.0 {
            return f32::MIN;
        }
        let center = (
            (across.of(x, y, w, h) / inside - x as f32) / w as f32,
            (down.of(x, y, w, h) / inside - y as f32) / h as f32,
        );
        let third = |at: f32| (at - 1.0 / 3.0).abs().min((at - 2.0 / 3.0).abs());
        // The frame should not pass through what stands out. At the border of the picture there
        // is nothing to be gained by moving it.
        let sides = [
            (x > 0, sums.of(x, y, 2, h)),
            (y > 0, sums.of(x, y, w, 2)),
            (x + w < width, sums.of(x + w - 2, y, 2, h)),
            (y + h < height, sums.of(x, y + h - 2, w, 2)),
        ];
        let cut = sides.iter().filter(|(cuts, _)| *cuts);
        let cut = cut.map(|(_, sum)| sum).sum::<f32>() / (2 * (w + h)) as f32;
        inside / total
            - 0.5 * (w * h) as f32 / area
            - 0.4 * (third(center.0) + third(center.1))
            - 0.25 * cut / (total / area)
    };

    let own = width as f32 / height as f32;
    let others = if width >= height {
        [1.0, 16.0 / 9.0, 4.0 / 3.0]
    } else {
        [1.0, 4.0 / 5.0, 2.0 / 3.0]
    };
    let mut ratios = vec![own];
    for ratio in others {
        if ratios.len() < 3 && ratios.iter().all(|known| (ratio / known).ln().abs() > 0.08) {
            ratios.push(ratio);
        }
    }
    let best = |ratio: f32| {
        let largest = (width as f32).min(height as f32 * ratio);
        let mut best: Option<(f32, [usize; 4])> = None;
        for size in [0.95, 0.88, 0.8, 0.72, 0.64, 0.56] {
            let w = ((largest * size).round() as usize).clamp(8, width);
            let h = ((largest * size / ratio).round() as usize).clamp(8, height);
            for y in (0..=height - h).step_by(2) {
                for x in (0..=width - w).step_by(2) {
                    let score = score(x, y, w, h);
                    if best.is_none_or(|(known, _)| score > known) {
                        best = Some((score, [x, y, w, h]));
                    }
                }
            }
        }
        best.map(|(_, [x, y, w, h])| Crop {
            x: x as f32 / width as f32,
            y: y as f32 / height as f32,
            width: w as f32 / width as f32,
            height: h as f32 / height as f32,
        })
    };
    ratios.into_iter().filter_map(best).collect()
}

/// How much each pixel stands out: by brightness from what is around it, and by color from the
/// picture as a whole.
fn interest(pixels: &Pixels, width: usize, height: usize) -> Vec<f32> {
    let colors: Vec<[f32; 3]> = pixels
        .data
        .as_chunks::<4>()
        .0
        .iter()
        .map(|&[r, g, b, a]| {
            let [r, g, b] = [r, g, b].map(|value| f32::from(value) * f32::from(a) / 65025.0);
            let y = brightness([r, g, b]);
            [y, r - y, b - y]
        })
        .collect();
    let at = |x: usize, y: usize| colors[y * width + x];
    let planes = [0, 1, 2].map(|plane| Sums::new(width, height, |x, y| at(x, y)[plane]));
    let count = (width * height) as f32;
    let whole = planes
        .each_ref()
        .map(|sums| sums.of(0, 0, width, height) / count);
    let around = |sums: &Sums, x: usize, y: usize, reach: usize| {
        let (left, top) = (x.saturating_sub(reach), y.saturating_sub(reach));
        let (w, h) = (
            (x + reach + 1).min(width) - left,
            (y + reach + 1).min(height) - top,
        );
        sums.of(left, top, w, h) / (w * h) as f32
    };
    let raw = Sums::new(width, height, |x, y| {
        let [light, warm, cold] = at(x, y);
        let contrast = (light - around(&planes[0], x, y, 9)).abs();
        contrast + 1.5 * ((warm - whole[1]).abs() + (cold - whole[2]).abs())
    });
    let mean = raw.of(0, 0, width, height) / count;
    // What is below the average is background.
    let mut interest = Vec::with_capacity(width * height);
    for y in 0..height {
        for x in 0..width {
            interest.push((around(&raw, x, y, 2) - 1.2 * mean - 0.01).max(0.0));
        }
    }
    interest
}
