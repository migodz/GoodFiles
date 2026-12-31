//! Measures picture edits: `cargo run --release -p gf-media --example edit_speed`.
//!
//! The first group is what the editor asks for with each step of a slider, the second one is
//! saving a photo of 24 megapixels.

#[path = "../src/edit/engine/mod.rs"]
#[allow(dead_code, unused_imports)]
mod engine;

use engine::{Pixels, histogram, render, suggest};
use gf_contracts::media::{Adjustments, Crop, ImageEdit};
use std::hint::black_box;
use std::time::Instant;

fn main() {
    for (name, width, height, scale, runs) in [
        ("1600 x 1067", 1600, 1067, 1600.0 / 6000.0, 30),
        ("1792 x 1344", 1792, 1344, 1792.0 / 4000.0, 30),
        ("6000 x 4000", 6000, 4000, 1.0, 5),
    ] {
        println!("{name}: median and slowest of {runs}, in milliseconds");
        let picture = picture(width, height);
        for (name, edit) in edits() {
            report(name, runs, || {
                black_box(render(&picture, &edit, scale).is_ok());
            });
        }
        report("histogram", runs, || {
            black_box(histogram(&picture));
        });
        report("suggest", runs, || {
            black_box(suggest(&picture));
        });
    }
}

fn report(name: &str, runs: usize, work: impl Fn()) {
    work();
    let mut times: Vec<f64> = (0..runs)
        .map(|_| {
            let start = Instant::now();
            work();
            start.elapsed().as_secs_f64() * 1000.0
        })
        .collect();
    times.sort_by(f64::total_cmp);
    println!(
        "  {name:<32}{:>8.1}{:>8.1}",
        times[runs / 2],
        times[runs - 1]
    );
}

fn edits() -> Vec<(&'static str, ImageEdit)> {
    let light = Adjustments {
        exposure: 0.3,
        contrast: 0.2,
        highlights: -0.5,
        shadows: 0.5,
        whites: 0.1,
        blacks: -0.1,
        temperature: 0.2,
        tint: 0.1,
        vibrance: 0.3,
        saturation: 0.1,
        ..Adjustments::default()
    };
    let sharp = Adjustments {
        sharpen: 0.5,
        ..light
    };
    let all = Adjustments {
        denoise: 0.5,
        ..sharp
    };
    let adjusted = |adjust| ImageEdit {
        adjust,
        ..ImageEdit::default()
    };
    let straightened = |adjust| ImageEdit {
        straighten: 3.0,
        ..adjusted(adjust)
    };
    vec![
        ("nothing", ImageEdit::default()),
        (
            "quarter turn",
            ImageEdit {
                quarter_turns: 1,
                ..ImageEdit::default()
            },
        ),
        ("light and color", adjusted(light)),
        ("light, color, sharpen", adjusted(sharp)),
        ("all adjustments", adjusted(all)),
        ("straighten", straightened(Adjustments::default())),
        (
            "straighten, perspective, all",
            ImageEdit {
                perspective_y: 0.4,
                crop: Some(Crop {
                    x: 0.02,
                    y: 0.02,
                    width: 0.96,
                    height: 0.96,
                }),
                ..straightened(all)
            },
        ),
        (
            "half the width, all",
            ImageEdit {
                output_width: Some(800),
                ..adjusted(all)
            },
        ),
    ]
}

/// Smooth areas, edges and noise. A small generator keeps every run the same.
fn picture(width: u32, height: u32) -> Pixels {
    let mut state = 1u32;
    let mut data = Vec::with_capacity(width as usize * height as usize * 4);
    for y in 0..height {
        for x in 0..width {
            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let noise = (state >> 28) as u8;
            let edge = if (x / 97 + y / 61) % 2 == 0 { 40 } else { 0 };
            let slope = (x * 180 / width) as u8;
            data.extend([
                slope + edge + noise,
                200 - slope + noise,
                edge * 4 + noise,
                255,
            ]);
        }
    }
    Pixels {
        width,
        height,
        data,
    }
}
