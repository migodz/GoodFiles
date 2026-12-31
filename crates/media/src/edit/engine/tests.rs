use super::geometry::{Geometry, LONGEST_SIDE, MOST_PIXELS};
use super::*;
use gf_contracts::media::Crop;

fn picture(width: u32, height: u32, color: impl Fn(u32, u32) -> [u8; 4]) -> Pixels {
    let positions = (0..height).flat_map(|y| (0..width).map(move |x| (x, y)));
    Pixels {
        width,
        height,
        data: positions.flat_map(|(x, y)| color(x, y)).collect(),
    }
}

/// Smooth areas, a colored disc, hard edges and fine texture.
fn scene(width: u32, height: u32) -> Pixels {
    picture(width, height, |x, y| {
        let (u, v) = (x as f32 / width as f32, y as f32 / height as f32);
        let disc = (u - 0.4).hypot((v - 0.5) * height as f32 / width as f32) < 0.15;
        let [r, g, b] = if disc {
            [210.0, 90.0, 40.0]
        } else if v > 0.7 {
            let texture = 30.0 * (u * 90.0).sin() * (v * 70.0).sin();
            [70.0 + texture, 110.0 + texture, 50.0 + texture]
        } else {
            [90.0 + 120.0 * u, 140.0 + 70.0 * v, 230.0 - 60.0 * u]
        };
        [r as u8, g as u8, b as u8, 255]
    })
}

/// Repeats itself, but not soon.
fn noise(x: u32, y: u32) -> u32 {
    let mixed =
        (x.wrapping_mul(374_761_393) ^ y.wrapping_mul(668_265_263)).wrapping_mul(1_274_126_177);
    (mixed ^ (mixed >> 15)) >> 8
}

fn ramp() -> Pixels {
    picture(256, 1, |x, _| [x as u8, x as u8, x as u8, 255])
}

fn adjusted(change: impl FnOnce(&mut Adjustments)) -> ImageEdit {
    let mut edit = ImageEdit::default();
    change(&mut edit.adjust);
    edit
}

fn apply(pixels: &Pixels, edit: &ImageEdit) -> Pixels {
    render(pixels, edit, 1.0).unwrap()
}

fn pixel(pixels: &Pixels, x: u32, y: u32) -> [u8; 4] {
    let start = (y * pixels.width + x) as usize * 4;
    pixels.data[start..start + 4].try_into().unwrap()
}

fn color_after(color: [u8; 3], edit: &ImageEdit) -> [i32; 3] {
    let [r, g, b] = color;
    let [r, g, b, _] = pixel(&apply(&picture(3, 3, |_, _| [r, g, b, 255]), edit), 1, 1);
    [r, g, b].map(i32::from)
}

fn mean(pixels: &Pixels) -> f64 {
    let sum: u64 = pixels.data.iter().map(|&value| u64::from(value)).sum();
    sum as f64 / pixels.data.len() as f64
}

fn difference(a: &Pixels, b: &Pixels) -> f64 {
    assert_eq!((a.width, a.height), (b.width, b.height));
    let pairs = a.data.iter().zip(&b.data);
    let sum: u64 = pairs.map(|(&a, &b)| u64::from(a.abs_diff(b))).sum();
    sum as f64 / a.data.len() as f64
}

/// How much neighbors in a row differ.
fn roughness(pixels: &Pixels) -> f64 {
    let green = |x, y| f64::from(pixel(pixels, x, y)[1]);
    let pairs = (0..pixels.height).flat_map(|y| (1..pixels.width).map(move |x| (x, y)));
    pairs
        .map(|(x, y)| (green(x, y) - green(x - 1, y)).abs())
        .sum::<f64>()
        / f64::from((pixels.width - 1) * pixels.height)
}

type Field = fn(&mut Adjustments) -> &mut f32;

const ALL: [(&str, Field); 12] = [
    ("exposure", |a| &mut a.exposure),
    ("contrast", |a| &mut a.contrast),
    ("highlights", |a| &mut a.highlights),
    ("shadows", |a| &mut a.shadows),
    ("whites", |a| &mut a.whites),
    ("blacks", |a| &mut a.blacks),
    ("temperature", |a| &mut a.temperature),
    ("tint", |a| &mut a.tint),
    ("vibrance", |a| &mut a.vibrance),
    ("saturation", |a| &mut a.saturation),
    ("sharpen", |a| &mut a.sharpen),
    ("denoise", |a| &mut a.denoise),
];

#[test]
fn an_empty_edit_changes_nothing() {
    let source = picture(67, 45, |x, y| {
        [x as u8 * 3, y as u8 * 5, (x * y) as u8, (x * 7 + y) as u8]
    });
    assert_eq!(apply(&source, &ImageEdit::default()), source);
    // The whole picture as a crop and its own size are the same.
    let edit = ImageEdit {
        crop: Some(Crop {
            x: 0.0,
            y: 0.0,
            width: 1.0,
            height: 1.0,
        }),
        output_width: Some(67),
        ..ImageEdit::default()
    };
    assert_eq!(apply(&source, &edit), source);
    assert_eq!(render(&source, &ImageEdit::default(), 0.3).unwrap(), source);
}

#[test]
fn quarter_turns_flips_and_crops_move_pixels_exactly() {
    let source = picture(31, 17, |x, y| [x as u8, y as u8, 7, (x + y) as u8]);
    let edit = |quarter_turns, flip_horizontal, flip_vertical| ImageEdit {
        quarter_turns,
        flip_horizontal,
        flip_vertical,
        ..ImageEdit::default()
    };
    // The top left corner of a picture turned clockwise was at the bottom left.
    let turned = apply(&source, &edit(1, false, false));
    assert_eq!((turned.width, turned.height), (17, 31));
    assert_eq!(pixel(&turned, 0, 0), pixel(&source, 0, 16));
    assert_eq!(pixel(&turned, 16, 0), pixel(&source, 0, 0));
    for turns in 0..4 {
        let turned = apply(&source, &edit(turns, false, false));
        assert_eq!(apply(&turned, &edit((4 - turns) % 4, false, false)), source);
        // Flips follow what is seen after turning.
        let right = turned.width - 1;
        let flipped = apply(&source, &edit(turns, true, false));
        assert_eq!(pixel(&flipped, 2, 5), pixel(&turned, right - 2, 5));
        assert_eq!(flipped, apply(&turned, &edit(0, true, false)));
        let flipped = apply(&source, &edit(turns, false, true));
        assert_eq!(flipped, apply(&turned, &edit(0, false, true)));
        let both = apply(&source, &edit(turns, true, true));
        assert_eq!(both, apply(&turned, &edit(2, false, false)));
    }
    let mut cropped = edit(1, false, false);
    cropped.crop = Some(Crop {
        x: 5.0 / 17.0,
        y: 10.0 / 31.0,
        width: 6.0 / 17.0,
        height: 20.0 / 31.0,
    });
    let cropped = apply(&source, &cropped);
    assert_eq!((cropped.width, cropped.height), (6, 20));
    assert_eq!(pixel(&cropped, 0, 0), pixel(&turned, 5, 10));
    assert_eq!(pixel(&cropped, 5, 19), pixel(&turned, 10, 29));
}

#[test]
fn adjustments_also_work_on_turned_pictures() {
    let source = scene(90, 61);
    let mut edit = adjusted(|a| a.exposure = 0.3);
    let expected = apply(&source, &edit);
    edit.quarter_turns = 3;
    edit.flip_vertical = true;
    let turn = ImageEdit {
        adjust: Adjustments::default(),
        ..edit.clone()
    };
    assert_eq!(apply(&source, &edit), apply(&expected, &turn));
}

#[test]
fn no_corner_is_empty() {
    for (width, height) in [(600, 400), (400, 600), (300, 300), (1000, 50)] {
        for straighten in [-45.0, -12.0, 0.0, 0.3, 30.0, 45.0] {
            for (perspective_x, perspective_y) in [(0.0, 0.0), (0.0, 1.0), (-1.0, 0.4), (1.0, 1.0)]
            {
                for quarter_turns in 0..2 {
                    let edit = ImageEdit {
                        quarter_turns,
                        straighten,
                        perspective_x,
                        perspective_y,
                        ..ImageEdit::default()
                    };
                    let geometry = Geometry::new(width, height, &edit, 1.0).unwrap();
                    let Some(projection) = &geometry.projection else {
                        assert_eq!(straighten, 0.0);
                        continue;
                    };
                    let (w, h) = geometry.output;
                    let mut slack = f64::MAX;
                    for (x, y) in [(0, 0), (w, 0), (0, h), (w, h)] {
                        let at = projection
                            .rows
                            .map(|row| row[0] * f64::from(x) + row[1] * f64::from(y) + row[2]);
                        assert!(at[2] > 0.0);
                        for (at, side) in [(at[0] / at[2], width), (at[1] / at[2], height)] {
                            assert!(at > -0.001 && at < f64::from(side) + 0.001, "{edit:?}");
                            slack = slack.min(at.abs()).min((f64::from(side) - at).abs());
                        }
                    }
                    // And it is the largest such part.
                    assert!(slack < 0.01, "{slack} {edit:?}");
                }
            }
        }
    }
}

#[test]
fn straightening_turns_clockwise_and_keeps_the_proportions() {
    let source = picture(
        300,
        200,
        |_, y| if y < 100 { [255; 4] } else { [0, 0, 0, 255] },
    );
    let edit = ImageEdit {
        straighten: 10.0,
        ..ImageEdit::default()
    };
    let result = apply(&source, &edit);
    assert_eq!(
        (result.width, result.height),
        size_before_crop(300, 200, &edit)
    );
    let proportions = f64::from(result.width) / f64::from(result.height);
    assert!((proportions - 1.5).abs() < 0.02);
    let middle = result.height / 2;
    assert_eq!(pixel(&result, 5, middle)[0], 0);
    assert_eq!(pixel(&result, result.width - 6, middle)[0], 255);
    // The center stays where it is.
    let rise = |x: u32| {
        (0..result.height)
            .position(|y| pixel(&result, x, y)[0] < 128)
            .unwrap()
    };
    assert!(rise(result.width / 2).abs_diff(middle as usize) <= 1);
}

#[test]
fn perspective_enlarges_the_named_side() {
    let stripes = |x: u32| if (x / 10).is_multiple_of(2) { 255 } else { 0 };
    let source = picture(400, 400, |x, _| [stripes(x), 0, 0, 255]);
    let edit = ImageEdit {
        perspective_y: 0.8,
        ..ImageEdit::default()
    };
    let result = apply(&source, &edit);
    let changes = |y: u32| {
        let light = |x| pixel(&result, x, y)[0] > 127;
        (1..result.width)
            .filter(|&x| light(x) != light(x - 1))
            .count()
    };
    assert!(changes(2) + 8 < changes(result.height - 3));
}

#[test]
fn output_sizes_are_complete_and_limited() {
    let size = |width: u32, height: u32, wanted: (Option<u32>, Option<u32>), scale: f32| {
        let edit = ImageEdit {
            output_width: wanted.0,
            output_height: wanted.1,
            ..ImageEdit::default()
        };
        Geometry::new(width, height, &edit, scale).map(|geometry| geometry.output)
    };
    assert_eq!(size(600, 400, (Some(300), None), 1.0), Ok((300, 200)));
    assert_eq!(size(600, 400, (None, Some(100)), 1.0), Ok((150, 100)));
    assert_eq!(size(600, 400, (Some(50), Some(70)), 1.0), Ok((50, 70)));
    assert_eq!(size(600, 400, (Some(1200), None), 1.0), Ok((1200, 800)));
    assert_eq!(size(600, 400, (Some(0), None), 1.0), Ok((600, 400)));
    assert_eq!(size(600, 1, (Some(3), None), 1.0), Ok((3, 1)));
    // A preview has no more pixels than its source.
    assert_eq!(size(600, 400, (Some(1200), None), 0.5), Ok((600, 400)));
    assert_eq!(
        size(600, 400, (Some(1200), Some(400)), 0.5),
        Ok((1200, 400))
    );
    assert_eq!(size(600, 400, (Some(300), None), 0.5), Ok((300, 200)));
    for wanted in [
        (Some(u32::MAX), None),
        (None, Some(u32::MAX)),
        (Some(u32::MAX), Some(u32::MAX)),
        (Some(u32::MAX), Some(1)),
        (Some(30_000), Some(30_000)),
    ] {
        let error = size(600, 400, wanted, 1.0).unwrap_err();
        assert_eq!(error.code, ErrorCode::TooLarge);
    }
    let largest = (LONGEST_SIDE, (MOST_PIXELS / u64::from(LONGEST_SIDE)) as u32);
    let wanted = (Some(largest.0), Some(largest.1));
    assert_eq!(size(600, 400, wanted, 1.0), Ok(largest));
    // Never made smaller without being asked for.
    let error = size(40_000, 100, (None, None), 1.0).unwrap_err();
    assert_eq!(error.code, ErrorCode::TooLarge);
    assert_eq!(
        size(40_000, 100, (Some(20_000), None), 1.0),
        Ok((20_000, 50))
    );
}

#[test]
fn reducing_averages_and_enlarging_is_smooth() {
    let source = picture(400, 300, |x, y| {
        let value = if (x + y) % 2 == 0 { 255 } else { 0 };
        [value, value, value, 255]
    });
    for straighten in [0.0, 8.0] {
        let edit = ImageEdit {
            straighten,
            output_width: Some(80),
            ..ImageEdit::default()
        };
        let small = apply(&source, &edit);
        for value in small.data.chunks(4).map(|pixel| pixel[0]) {
            assert!((118..=138).contains(&value), "{value}");
        }
    }
    let edit = ImageEdit {
        output_width: Some(1024),
        ..ImageEdit::default()
    };
    let large = apply(&ramp(), &edit);
    let row: Vec<_> = large.data[..4096].chunks(4).map(|pixel| pixel[0]).collect();
    assert!(row.windows(2).all(|pair| pair[1].abs_diff(pair[0]) <= 1));
}

#[test]
fn invisible_colors_do_not_show() {
    // A white shape on a transparent ground that is black, as many programs save it.
    let source = picture(200, 200, |x, y| {
        if (50..150).contains(&x) && (50..150).contains(&y) {
            [250, 250, 250, 255]
        } else {
            [0; 4]
        }
    });
    let mut edits = [0.0, 20.0].map(|straighten| ImageEdit {
        straighten,
        output_width: Some(77),
        ..ImageEdit::default()
    });
    edits[1].adjust.denoise = 1.0;
    edits[1].adjust.sharpen = 1.0;
    for edit in edits {
        let result = apply(&source, &edit);
        for pixel in result.data.chunks(4).filter(|pixel| pixel[3] > 8) {
            assert!(pixel[0] > 240, "{pixel:?}");
        }
        assert!(
            result
                .data
                .chunks(4)
                .any(|pixel| (20..230).contains(&pixel[3]))
        );
    }
}

#[test]
fn adjustments_keep_alpha() {
    let source = picture(80, 60, |x, y| [90, 140, 200, (x * 3 + y) as u8]);
    let edit = adjusted(|adjust| {
        for (_, field) in ALL {
            *field(adjust) = 0.5;
        }
    });
    let result = apply(&source, &edit);
    let pairs = result.data.chunks(4).zip(source.data.chunks(4));
    assert!(pairs.into_iter().all(|(a, b)| a[3] == b[3]));
}

#[test]
fn tones_move_in_the_named_direction() {
    let source = ramp();
    for (name, field) in ALL {
        let results = [-1.0, -0.6, -0.2, 0.0, 0.2, 0.6, 1.0]
            .map(|value| apply(&source, &adjusted(|adjust| *field(adjust) = value)));
        // No tone may become darker than one that was darker before.
        for result in &results {
            let green: Vec<_> = result.data.chunks(4).map(|pixel| pixel[1]).collect();
            assert!(green.is_sorted(), "{name}");
        }
        let grows = matches!(
            name,
            "exposure" | "highlights" | "shadows" | "whites" | "blacks"
        );
        if grows {
            for pair in results.windows(2) {
                assert!(mean(&pair[0]) + 0.3 < mean(&pair[1]), "{name}");
                let pairs = pair[0].data.iter().zip(&pair[1].data);
                assert!(pairs.into_iter().all(|(less, more)| less <= more), "{name}");
            }
        }
    }
    let grey = |value, edit: &ImageEdit| color_after([value; 3], edit)[0];
    // One stop doubles the light.
    let brighter = grey(100, &adjusted(|a| a.exposure = 0.5));
    let expected = color::encode(2.0 * color::decode(100.0 / 255.0)) * 255.0;
    assert!(
        (brighter as f32 - expected).abs() <= 1.0,
        "{brighter} {expected}"
    );
    // Exposure does not cut off bright tones.
    let exposed = apply(&source, &adjusted(|a| a.exposure = 1.0));
    assert!(pixel(&exposed, 250, 0)[0] < pixel(&exposed, 255, 0)[0]);
    let contrast = adjusted(|a| a.contrast = 0.7);
    assert!(grey(60, &contrast) < 60 && grey(200, &contrast) > 200);
    let flat = adjusted(|a| a.contrast = -0.7);
    assert!(grey(60, &flat) > 60 && grey(200, &flat) < 200);
    // Each one mostly concerns its own part.
    let shadows = adjusted(|a| a.shadows = 1.0);
    assert!(grey(50, &shadows) - 50 > 4 * (grey(200, &shadows) - 200));
    let highlights = adjusted(|a| a.highlights = -1.0);
    assert!(200 - grey(200, &highlights) > 4 * (50 - grey(50, &highlights)));
}

#[test]
fn any_combination_of_tones_keeps_their_order() {
    let source = ramp();
    for seed in 0..200 {
        let edit = adjusted(|adjust| {
            for (index, (_, field)) in ALL[..6].iter().enumerate() {
                *field(adjust) = (noise(seed, index as u32) % 5) as f32 / 2.0 - 1.0;
            }
        });
        let result = apply(&source, &edit);
        let green: Vec<_> = result.data.chunks(4).map(|pixel| pixel[1]).collect();
        assert!(green.is_sorted(), "{edit:?}");
    }
}

#[test]
fn colors_move_in_the_named_direction() {
    let grey = [128; 3];
    let [r, g, b] = color_after(grey, &adjusted(|a| a.temperature = 0.5));
    assert!(r > 135 && b < 121 && (g - 128).abs() < 6);
    let [r, g, b] = color_after(grey, &adjusted(|a| a.tint = 0.5));
    assert!(r > g + 5 && b > g + 5);
    let [r, g, b] = color_after(grey, &adjusted(|a| a.saturation = 1.0));
    assert_eq!([r, g, b], [128; 3]);

    let range = |color, edit: &ImageEdit| {
        let color = color_after(color, edit);
        color.into_iter().max().unwrap() - color.into_iter().min().unwrap()
    };
    let (pale, skin) = ([110, 125, 140], [140, 122, 110]);
    for field in [ALL[8].1, ALL[9].1] {
        let ranges = [-1.0, -0.4, 0.0, 0.4, 1.0]
            .map(|value| range(pale, &adjusted(|adjust| *field(adjust) = value)));
        assert!(ranges.is_sorted_by(|a, b| a < b), "{ranges:?}");
    }
    assert_eq!(range(pale, &adjusted(|a| a.saturation = -1.0)), 0);
    let vibrant = adjusted(|a| a.vibrance = 1.0);
    // Pale colors gain more than strong ones, skin less than others.
    assert!(range(skin, &vibrant) < range(pale, &vibrant));
    let strong = [40, 90, 220];
    let gain =
        |color| f64::from(range(color, &vibrant)) / f64::from(range(color, &ImageEdit::default()));
    assert!(gain(pale) > gain(strong) + 0.2);
}

#[test]
fn hues_survive_extremes() {
    let source = scene(120, 80);
    for value in [-1.0, 1.0] {
        for index in [0, 1, 2, 3, 4, 5, 8, 9] {
            let (name, field) = ALL[index];
            let result = apply(&source, &adjusted(|adjust| *field(adjust) = value));
            for (new, old) in result.data.chunks(4).zip(source.data.chunks(4)) {
                for (a, b) in [(0, 1), (1, 2), (0, 2)] {
                    let (new, old) = (
                        i32::from(new[a]) - i32::from(new[b]),
                        i32::from(old[a]) - i32::from(old[b]),
                    );
                    // The order of the channels makes the hue.
                    assert!(old == 0 || new * old.signum() >= -1, "{name} {value}");
                }
            }
        }
    }
}

#[test]
fn detail_grows_shrinks_and_leaves_plain_areas_alone() {
    let source = scene(300, 200);
    let rough = [-1.0, -0.5, 0.0, 0.5, 1.0]
        .map(|value| roughness(&apply(&source, &adjusted(|adjust| adjust.sharpen = value))));
    assert!(rough.is_sorted_by(|a, b| a < b), "{rough:?}");

    let plain = picture(200, 150, |_, _| [90, 120, 30, 255]);
    for value in [-1.0, 1.0] {
        let edit = adjusted(|adjust| (adjust.sharpen, adjust.denoise) = (value, 1.0));
        assert!(difference(&apply(&plain, &edit), &plain) < 0.01);
    }
}

#[test]
fn noise_goes_and_edges_stay() {
    let noisy = picture(300, 200, |x, y| {
        let base = if x < 150 { 60 } else { 180 };
        let value = |shift: u32| (base + noise(x, y * 3 + shift) % 21) as u8;
        [value(0), value(1), value(2), 255]
    });
    let reduced = |value| apply(&noisy, &adjusted(|adjust| adjust.denoise = value));
    let rough = [0.0, 0.3, 0.6, 1.0].map(|value| roughness(&reduced(value)));
    assert!(rough.is_sorted_by(|a, b| a > b), "{rough:?}");
    assert!(rough[3] < 0.35 * rough[0], "{rough:?}");
    let result = reduced(1.0);
    let step = i32::from(pixel(&result, 151, 80)[1]) - i32::from(pixel(&result, 148, 80)[1]);
    assert!(step > 95, "{step}");
    assert_eq!(reduced(-1.0), noisy);
}

#[test]
fn bands_leave_no_seams() {
    // Every row is the same, so a difference can only come from the borders of the bands.
    let source = picture(120, 400, |x, _| {
        let value = |shift| (noise(x, shift) % 200) as u8;
        [value(0), value(1), value(2), 255]
    });
    let edit = adjusted(|adjust| (adjust.sharpen, adjust.denoise) = (0.8, 0.6));
    let result = apply(&source, &edit);
    let first = &result.data[..480];
    for row in result.data.chunks(480) {
        assert!(row.iter().zip(first).all(|(a, b)| a.abs_diff(*b) <= 1));
    }
}

#[test]
#[cfg(target_arch = "x86_64")]
fn every_processor_makes_the_same_picture() {
    if !is_x86_feature_detected!("avx2") {
        return;
    }
    let everything = Adjustments {
        exposure: -0.3,
        contrast: 0.4,
        highlights: -0.5,
        shadows: 0.6,
        temperature: 0.2,
        vibrance: 0.5,
        sharpen: 0.7,
        denoise: 0.6,
        ..Adjustments::default()
    };
    let mut pixels = scene(211, 173);
    for see_through in [false, true] {
        for (straighten, perspective_x, output_width) in
            [(0.0, 0.0, None), (3.0, 0.4, None), (0.0, 0.0, Some(120))]
        {
            let edit = ImageEdit {
                straighten,
                perspective_x,
                output_width,
                adjust: everything,
                ..ImageEdit::default()
            };
            let [four, eight] = [false, true].map(|eight| make(3, &pixels, &edit, 0.7, eight));
            assert!(
                four.unwrap() == eight.unwrap(),
                "{see_through} {straighten}"
            );
        }
        for (index, pixel) in pixels.data.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            pixel[3] = (index % 251) as u8;
        }
    }
}

#[test]
fn a_reduced_preview_looks_like_the_saved_picture() {
    let original = scene(1600, 1066);
    let half = |pixels: &Pixels| {
        let edit = ImageEdit {
            output_width: Some(pixels.width.div_ceil(2)),
            output_height: Some(pixels.height.div_ceil(2)),
            ..ImageEdit::default()
        };
        apply(pixels, &edit)
    };
    let reduced = half(&original);
    let light =
        adjusted(|a| (a.exposure, a.contrast, a.shadows, a.vibrance) = (0.4, 0.3, 0.5, 0.5));
    let sharp = adjusted(|a| a.sharpen = 1.0);
    let soft = adjusted(|a| a.sharpen = -1.0);
    let calm = adjusted(|a| a.denoise = 1.0);
    let cropped = ImageEdit {
        crop: Some(Crop {
            x: 0.1,
            y: 0.2,
            width: 0.5,
            height: 0.6,
        }),
        ..light.clone()
    };
    let moved = ImageEdit {
        straighten: 7.0,
        perspective_y: 0.5,
        quarter_turns: 1,
        ..cropped.clone()
    };
    for (name, edit) in [
        ("light", light),
        ("sharp", sharp),
        ("soft", soft),
        ("calm", calm),
        ("cropped", cropped),
        ("moved", moved),
    ] {
        let preview = render(&reduced, &edit, 0.5).unwrap();
        let mut saved = half(&apply(&original, &edit));
        // Both sizes are rounded.
        assert!(saved.width.abs_diff(preview.width) <= 1);
        if (saved.width, saved.height) != (preview.width, preview.height) {
            let same = ImageEdit {
                output_width: Some(preview.width),
                output_height: Some(preview.height),
                ..ImageEdit::default()
            };
            saved = apply(&saved, &same);
        }
        let difference = difference(&preview, &saved);
        assert!(difference < 1.0, "{name}: {difference}");
    }
    // Asking for a size gives this size in both.
    let edit = ImageEdit {
        output_width: Some(400),
        ..ImageEdit::default()
    };
    let (preview, saved) = (
        render(&reduced, &edit, 0.5).unwrap(),
        apply(&original, &edit),
    );
    assert!(difference(&preview, &saved) < 1.0);
}

#[test]
fn strange_values_are_harmless() {
    let source = scene(40, 30);
    let strange = [f32::NAN, f32::INFINITY, f32::NEG_INFINITY];
    for value in strange {
        let edit = ImageEdit {
            straighten: value,
            perspective_x: value,
            perspective_y: value,
            ..adjusted(|adjust| ALL.iter().for_each(|(_, field)| *field(adjust) = value))
        };
        assert_eq!(render(&source, &edit, value).unwrap(), source);
    }
    let much = adjusted(|adjust| adjust.exposure = 50.0);
    let most = adjusted(|adjust| adjust.exposure = 1.0);
    assert_eq!(apply(&source, &much), apply(&source, &most));
    let edit = ImageEdit {
        quarter_turns: 255,
        straighten: 1e30,
        perspective_x: -1e30,
        ..adjusted(|adjust| ALL.iter().for_each(|(_, field)| *field(adjust) = 1e30))
    };
    assert!(render(&source, &edit, -5.0).is_ok());

    let cropped = |x, y, width, height| {
        let crop = Some(Crop {
            x,
            y,
            width,
            height,
        });
        let edit = ImageEdit {
            crop,
            ..ImageEdit::default()
        };
        render(&source, &edit, 1.0).map(|result| (result.width, result.height))
    };
    let invalid = Err(ErrorInfo::new(ErrorCode::InvalidRequest));
    assert_eq!(cropped(-1.0, 0.5, 3.0, 3.0), Ok((40, 15)));
    assert_eq!(cropped(0.5, 0.5, 1e-9, 1e-9), Ok((1, 1)));
    assert_eq!(cropped(0.0, 0.0, 0.0, 1.0), invalid);
    assert_eq!(cropped(1.0, 0.0, 1.0, 1.0), invalid);
    assert_eq!(cropped(0.0, -2.0, 1.0, 1.0), invalid);
    assert_eq!(cropped(0.0, 0.0, 1.0, f32::NAN), invalid);
    assert_eq!(cropped(0.0, 0.0, f32::INFINITY, 1.0), invalid);

    for (width, height, bytes) in [(0, 0, 0), (2, 2, 15), (u32::MAX, u32::MAX, 4), (4, 1, 20)] {
        let broken = Pixels {
            width,
            height,
            data: vec![9; bytes],
        };
        let error = render(&broken, &ImageEdit::default(), 1.0).unwrap_err();
        assert_eq!(error.code, ErrorCode::InvalidRequest);
        assert!(suggest(&broken).crops.is_empty());
    }
}

#[test]
fn the_smallest_pictures_can_be_edited() {
    let all = adjusted(|adjust| ALL.iter().for_each(|(_, field)| *field(adjust) = 0.7));
    for (width, height) in [(1, 1), (1, 50), (50, 1), (3, 2)] {
        let source = picture(width, height, |x, y| [x as u8 * 4, y as u8 * 4, 99, 200]);
        for straighten in [0.0, 33.0] {
            for output_width in [None, Some(1), Some(120)] {
                let edit = ImageEdit {
                    straighten,
                    output_width,
                    ..all.clone()
                };
                assert!(render(&source, &edit, 1.0).is_ok());
            }
        }
        let _ = suggest(&source);
    }
}

#[test]
fn histograms_count_visible_pixels() {
    let source = picture(10, 10, |x, y| match y {
        0 => [200, 200, 200, 0],
        _ if x < 5 => [10, 20, 30, 255],
        _ => [10, 21, 31, 255],
    });
    let histogram = histogram(&source);
    assert_eq!(histogram.red.len(), 256);
    assert_eq!((histogram.red[10], histogram.red[200]), (1.0, 0.0));
    assert_eq!((histogram.green[20], histogram.green[21]), (0.5, 0.5));
    assert_eq!((histogram.blue[30], histogram.blue[31]), (0.5, 0.5));
    // 18.6 and 19.4, mostly from green.
    assert_eq!(
        (histogram.luminance[18], histogram.luminance[19]),
        (0.0, 1.0)
    );
}

#[test]
fn the_brightness_of_gray_is_its_value() {
    let histogram = histogram(&ramp());
    assert_eq!(histogram.luminance, vec![1.0; 256]);
    assert_eq!(histogram.luminance, histogram.red);
}

/// Buildings: rectangles in several shades before a sky.
fn town(width: u32, height: u32) -> Pixels {
    picture(width, height, |x, y| {
        let house = x / 60;
        let top = height / 3 + noise(house, 0) % (height / 3);
        let window = x % 20 > 12 && y % 24 > 14;
        let value = match () {
            () if y < top => 225 - (y / 8) as u8,
            () if window => 25,
            () => (60 + noise(house, 1) % 110) as u8,
        };
        [value, value, value, 255]
    })
}

#[test]
fn a_tilted_picture_is_levelled() {
    let source = town(900, 600);
    assert_eq!(suggest(&source).straighten, 0.0);
    for tilt in [-8.0, -2.5, 1.5, 5.0] {
        let edit = ImageEdit {
            straighten: tilt,
            ..ImageEdit::default()
        };
        let found = suggest(&apply(&source, &edit)).straighten;
        assert!((found + tilt).abs() < 0.4, "{tilt}: {found}");
    }
    // Nothing to go by.
    let grain = picture(400, 300, |x, y| {
        let value = (noise(x, y) % 256) as u8;
        [value, value, value, 255]
    });
    assert_eq!(suggest(&grain).straighten, 0.0);
}

#[test]
fn light_is_corrected_only_when_needed() {
    let good = town(600, 400);
    let few = suggest(&good).adjust;
    for (name, field) in ALL {
        assert!(field(&mut few.clone()).abs() < 0.12, "{name}: {few:?}");
    }
    let dark = apply(&good, &adjusted(|adjust| adjust.exposure = -0.8));
    let found = suggest(&dark).adjust;
    assert!(found.exposure > 0.15, "{found:?}");
    let corrected = ImageEdit {
        adjust: found,
        ..ImageEdit::default()
    };
    let corrected = apply(&dark, &corrected);
    assert!(difference(&corrected, &good) < 0.8 * difference(&dark, &good));

    let warm = apply(&good, &adjusted(|adjust| adjust.temperature = 0.4));
    assert!(suggest(&warm).adjust.temperature < -0.1);
    let cold = apply(&good, &adjusted(|adjust| adjust.temperature = -0.4));
    assert!(suggest(&cold).adjust.temperature > 0.1);
    let green = apply(&good, &adjusted(|adjust| adjust.tint = -0.6));
    assert!(suggest(&green).adjust.tint > 0.05);
    // A single color is a color and not a cast.
    let plain = picture(100, 100, |_, _| [90, 80, 60, 255]);
    let found = suggest(&plain);
    assert!(
        ALL.iter()
            .all(|(_, field)| *field(&mut found.adjust.clone()) == 0.0)
    );
}

#[test]
fn crops_keep_what_stands_out() {
    let source = picture(900, 600, |x, y| {
        let inside = (x as f32 - 640.0).hypot(y as f32 - 330.0) < 60.0;
        if inside {
            [230, 60, 40, 255]
        } else {
            [120, (130 + y / 40) as u8, 125, 255]
        }
    });
    let found = suggest(&source).crops;
    assert_eq!(found.len(), 3);
    let mut ratios = vec![];
    for crop in &found {
        assert!(crop.x >= 0.0 && crop.x + crop.width <= 1.0001);
        assert!(crop.y >= 0.0 && crop.y + crop.height <= 1.0001);
        assert!(crop.x < 580.0 / 900.0 && crop.x + crop.width > 700.0 / 900.0);
        assert!(crop.y < 270.0 / 600.0 && crop.y + crop.height > 390.0 / 600.0);
        ratios.push(crop.width * 1.5 / crop.height);
    }
    assert!((ratios[0] - 1.5).abs() < 0.05 && (ratios[1] - 1.0).abs() < 0.05);
    let plain = picture(300, 200, |_, _| [50, 60, 70, 255]);
    assert!(suggest(&plain).crops.is_empty());
}
