//! What an `EditChange` makes of the edit that a picture already has.
//!
//! An edit is a list of steps with a fixed order, and a turn of the finished picture has to
//! become part of it. Every step has a counterpart in the turned picture: first turning and
//! then doing the counterpart gives the same as doing the step and then turning.

use super::engine::Pixels;
use gf_contracts::media::{Adjustments, Crop, EditChange, ImageEdit};
use gf_contracts::{ErrorCode, ErrorInfo};

/// Fails with `invalidRequest` for a value outside its range.
pub fn check(edit: &ImageEdit) -> Result<(), ErrorInfo> {
    let within = |value: f32, most: f32| value.is_finite() && value.abs() <= most;
    let crop = edit.crop.is_none_or(|crop| {
        // Sums of rounded numbers may be a little more than 1.
        let part = |start: f32, length: f32| {
            within(start, 1.0) && start >= 0.0 && length > 0.0 && start + length <= 1.0001
        };
        part(crop.x, crop.width) && part(crop.y, crop.height)
    });
    let side = |side: Option<u32>| side != Some(0);
    let fits = edit.quarter_turns < 4
        && within(edit.straighten, 45.0)
        && within(edit.perspective_x, 1.0)
        && within(edit.perspective_y, 1.0)
        && crop
        && side(edit.output_width)
        && side(edit.output_height);
    if !fits {
        return Err(ErrorCode::InvalidRequest.into());
    }
    check_adjustments(&edit.adjust)
}

fn check_adjustments(adjust: &Adjustments) -> Result<(), ErrorInfo> {
    // Naming all of them, so that a new one cannot be forgotten.
    let Adjustments {
        exposure,
        contrast,
        highlights,
        shadows,
        whites,
        blacks,
        temperature,
        tint,
        vibrance,
        saturation,
        sharpen,
        denoise,
    } = *adjust;
    let all = [
        exposure,
        contrast,
        highlights,
        shadows,
        whites,
        blacks,
        temperature,
        tint,
        vibrance,
        saturation,
        sharpen,
        denoise,
    ];
    match all.iter().all(|value| (-1.0..=1.0).contains(value)) {
        true => Ok(()),
        false => Err(ErrorCode::InvalidRequest.into()),
    }
}

#[expect(dead_code, reason = "saving uses it")]
pub fn check_change(change: &EditChange) -> Result<(), ErrorInfo> {
    match change {
        EditChange::Replace { edit } => check(edit),
        EditChange::Adjust { adjust } => check_adjustments(adjust),
        EditChange::Turn { quarter_turns, .. } if *quarter_turns > 3 => {
            Err(ErrorCode::InvalidRequest.into())
        }
        EditChange::Turn { .. } => Ok(()),
    }
}

/// The whole edit after the change. The result is written in one way only, so that one which
/// changes nothing equals `ImageEdit::default()`.
#[cfg_attr(not(test), expect(dead_code, reason = "saving uses it"))]
pub fn combined(before: &ImageEdit, change: &EditChange) -> ImageEdit {
    let mut edit = match change {
        EditChange::Replace { edit } => edit.clone(),
        EditChange::Adjust { adjust } => ImageEdit {
            adjust: *adjust,
            ..before.clone()
        },
        EditChange::Turn {
            quarter_turns,
            flip_horizontal,
            flip_vertical,
        } => {
            let mut edit = before.clone();
            for _ in 0..quarter_turns % 4 {
                turn(&mut edit);
            }
            if *flip_horizontal {
                flip_horizontally(&mut edit);
            }
            if *flip_vertical {
                flip_vertically(&mut edit);
            }
            edit
        }
    };
    simplify(&mut edit);
    edit
}

/// A quarter turn clockwise: the left side becomes the top, and the top the right side.
fn turn(edit: &mut ImageEdit) {
    edit.quarter_turns = (edit.quarter_turns + 1) % 4;
    std::mem::swap(&mut edit.flip_horizontal, &mut edit.flip_vertical);
    (edit.perspective_x, edit.perspective_y) = (-edit.perspective_y, edit.perspective_x);
    if let Some(crop) = &mut edit.crop {
        *crop = Crop {
            x: rest(crop.y, crop.height),
            y: crop.x,
            width: crop.height,
            height: crop.width,
        };
    }
    std::mem::swap(&mut edit.output_width, &mut edit.output_height);
}

fn flip_horizontally(edit: &mut ImageEdit) {
    edit.flip_horizontal ^= true;
    edit.straighten = -edit.straighten;
    edit.perspective_x = -edit.perspective_x;
    if let Some(crop) = &mut edit.crop {
        crop.x = rest(crop.x, crop.width);
    }
}

fn flip_vertically(edit: &mut ImageEdit) {
    edit.flip_vertical ^= true;
    edit.straighten = -edit.straighten;
    edit.perspective_y = -edit.perspective_y;
    if let Some(crop) = &mut edit.crop {
        crop.y = rest(crop.y, crop.height);
    }
}

/// What lies behind a part, which lies before it once the picture is mirrored.
fn rest(start: f32, length: f32) -> f32 {
    (1.0 - f64::from(start) - f64::from(length)).max(0.0) as f32
}

fn simplify(edit: &mut ImageEdit) {
    // Both together are half a turn.
    if edit.flip_horizontal && edit.flip_vertical {
        (edit.flip_horizontal, edit.flip_vertical) = (false, false);
        edit.quarter_turns = (edit.quarter_turns + 2) % 4;
    }
    let everything = Crop {
        x: 0.0,
        y: 0.0,
        width: 1.0,
        height: 1.0,
    };
    edit.crop = edit.crop.filter(|crop| *crop != everything);
}

/// The picture as it is meant to be shown. The number is that of EXIF.
pub fn upright(pixels: Pixels, orientation: u8) -> Result<Pixels, ErrorInfo> {
    let (quarter_turns, flip_horizontal) = match orientation {
        2 => (0, true),
        3 => (2, false),
        4 => (2, true),
        5 => (1, true),
        6 => (1, false),
        7 => (3, true),
        8 => (3, false),
        _ => return Ok(pixels),
    };
    let edit = ImageEdit {
        quarter_turns,
        flip_horizontal,
        ..ImageEdit::default()
    };
    super::engine::render(&pixels, &edit, 1.0)
}

#[cfg(test)]
mod tests {
    use super::super::engine::render;
    use super::*;

    /// Smooth, so that resampling at slightly different places gives nearly the same, and
    /// different in every corner.
    fn picture(width: u32, height: u32) -> Pixels {
        let mut data = Vec::new();
        for y in 0..height {
            for x in 0..width {
                let (u, v) = (x as f32 / width as f32, y as f32 / height as f32);
                let wave = 40.0 * (u * 9.0).sin() * (v * 7.0).cos();
                let color = [200.0 * u + wave, 200.0 * v + wave, 90.0 * (2.0 - u - v)];
                data.extend(color.map(|value| (value + 40.0).clamp(0.0, 255.0) as u8));
                data.push(255);
            }
        }
        Pixels {
            width,
            height,
            data,
        }
    }

    fn turns() -> impl Iterator<Item = EditChange> {
        (0..16).map(|number| EditChange::Turn {
            quarter_turns: number / 4,
            flip_horizontal: number & 1 != 0,
            flip_vertical: number & 2 != 0,
        })
    }

    fn edits() -> Vec<ImageEdit> {
        let whole = ImageEdit::default();
        let crop = Some(Crop {
            x: 0.1,
            y: 0.25,
            width: 0.6,
            height: 0.5,
        });
        let everything = ImageEdit {
            quarter_turns: 3,
            flip_vertical: true,
            straighten: -11.0,
            perspective_x: 0.5,
            perspective_y: -0.3,
            crop,
            output_width: Some(120),
            output_height: Some(90),
            adjust: Adjustments {
                contrast: 0.3,
                sharpen: 0.4,
                ..Adjustments::default()
            },
            ..whole.clone()
        };
        vec![
            whole.clone(),
            ImageEdit {
                quarter_turns: 1,
                flip_horizontal: true,
                ..whole.clone()
            },
            ImageEdit {
                crop,
                ..whole.clone()
            },
            ImageEdit {
                straighten: 7.0,
                ..whole.clone()
            },
            ImageEdit {
                perspective_x: 0.6,
                ..whole.clone()
            },
            ImageEdit {
                perspective_y: 0.6,
                straighten: 4.0,
                ..whole.clone()
            },
            ImageEdit {
                crop,
                output_width: Some(77),
                ..whole
            },
            everything,
        ]
    }

    #[test]
    fn turning_an_edited_picture_equals_editing_and_then_turning() {
        let source = picture(240, 160);
        for (number, before) in edits().into_iter().enumerate() {
            let edited = render(&source, &before, 1.0).unwrap();
            for change in turns() {
                let alone = combined(&ImageEdit::default(), &change);
                let expected = render(&edited, &alone, 1.0).unwrap();
                let edit = combined(&before, &change);
                check(&edit).unwrap();
                let found = render(&source, &edit, 1.0).unwrap();
                let case = format!("{number}, {change:?}");
                let sizes = [found.width, found.height, expected.width, expected.height];
                assert!(sizes[0].abs_diff(sizes[2]) <= 1, "{case}: {sizes:?}");
                assert!(sizes[1].abs_diff(sizes[3]) <= 1, "{case}: {sizes:?}");
                if (sizes[0], sizes[1]) != (sizes[2], sizes[3]) {
                    continue;
                }
                let differences = found.data.iter().zip(&expected.data);
                let most = differences.map(|(a, b)| a.abs_diff(*b)).max();
                assert!(most <= Some(6), "{case}: {most:?}");
            }
        }
    }

    #[test]
    fn turning_all_the_way_leaves_nothing() {
        let quarter = EditChange::Turn {
            quarter_turns: 1,
            flip_horizontal: false,
            flip_vertical: false,
        };
        let mut edit = ImageEdit::default();
        for _ in 0..4 {
            assert!(edit.quarter_turns < 4);
            edit = combined(&edit, &quarter);
        }
        assert_eq!(edit, ImageEdit::default());
        for change in turns() {
            let there = combined(&ImageEdit::default(), &change);
            // Every one of them is undone by one of them.
            let mut back = turns().map(|change| combined(&there, &change));
            assert!(back.any(|edit| edit == ImageEdit::default()), "{change:?}");
        }
    }

    #[test]
    fn adjusting_keeps_turns_crop_and_size() {
        let adjust = Adjustments {
            exposure: 0.5,
            ..Adjustments::default()
        };
        for before in edits() {
            let after = combined(&before, &EditChange::Adjust { adjust });
            assert_eq!(after.adjust, adjust);
            let adjust = before.adjust;
            assert_eq!(ImageEdit { adjust, ..after }, before);
        }
    }

    #[test]
    fn values_outside_their_range_are_refused() {
        let wrong: [fn(&mut ImageEdit); 12] = [
            |edit| edit.quarter_turns = 4,
            |edit| edit.straighten = 45.1,
            |edit| edit.straighten = f32::NAN,
            |edit| edit.perspective_x = -1.01,
            |edit| edit.perspective_y = f32::INFINITY,
            |edit| edit.output_width = Some(0),
            |edit| edit.output_height = Some(0),
            |edit| edit.adjust.exposure = 1.01,
            |edit| edit.adjust.denoise = f32::NAN,
            |edit| set_crop(edit, 0.5, 0.6),
            |edit| set_crop(edit, 0.5, 0.0),
            |edit| set_crop(edit, -0.1, 0.5),
        ];
        fn set_crop(edit: &mut ImageEdit, start: f32, length: f32) {
            edit.crop = Some(Crop {
                x: 0.0,
                y: start,
                width: 1.0,
                height: length,
            });
        }
        for (number, change) in wrong.iter().enumerate() {
            let mut edit = ImageEdit::default();
            assert!(check(&edit).is_ok());
            change(&mut edit);
            assert!(check(&edit).is_err(), "{number}");
        }
        for edit in edits() {
            assert!(check(&edit).is_ok());
        }
    }
}
