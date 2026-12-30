//! Writes pictures of every state, so that people and tests can look at them.

use super::arguments::Arguments;
use super::canvas::Canvas;
use super::environment;
use super::folder::{Folder, Painter};
use super::layout::{HEIGHT, Layout, Tip, WIDTH};
use super::messages::{Language, Messages};
use super::model::Model;
use super::pixels::{Pixels, Studio, detail};
use super::scene::{Around, Moment, Scene, close_button};
use super::simulate::{NAMES, Simulation};
use super::surface::Surface;
use super::text::Fonts;
use super::theme::{Theme, theme};
use super::work::Work;
use windows::Win32::Foundation::E_INVALIDARG;
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};
use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
use windows::core::{Result, s, w};

const LANGUAGES: [&str; 2] = ["zh-CN", "en"];
const THEMES: [&str; 2] = ["light", "dark"];
const SCALES: [f32; 4] = [1.0, 1.25, 1.5, 2.0];

pub fn run(arguments: &Arguments) -> Result<()> {
    // SAFETY: once for this thread, before anything uses it.
    unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()? };
    let test = &arguments.test;
    let path = test.render.clone().unwrap_or_default();
    std::fs::create_dir_all(&path)?;
    let studio = Studio::new()?;
    let painter = Painter::new()?;
    let mut folder = Folder::default();
    let chosen = |given: &Option<String>, all: &[&str]| match given {
        Some(given) => vec![given.clone()],
        None => all.iter().map(|&name| name.to_owned()).collect(),
    };
    for language in chosen(&arguments.language, &LANGUAGES) {
        let fonts = Fonts::new(Language::named(&language))?;
        for theme in chosen(&test.theme, &THEMES) {
            let colors = named_theme(&theme).ok_or(E_INVALIDARG)?;
            for scale in test.scale.map_or(SCALES.to_vec(), |scale| vec![scale]) {
                if folder.needs(scale, &colors) {
                    folder.receive(painter.layers(scale, &colors)?);
                }
                for name in chosen(&test.simulate, NAMES) {
                    let model = model(&name, &language).ok_or(E_INVALIDARG)?;
                    let pixels = picture(
                        &studio,
                        &fonts,
                        &mut folder,
                        &colors,
                        &model,
                        name.ends_with("-focus"),
                        name.ends_with("-tip"),
                        scale,
                    )?;
                    let percent = (scale * 100.0).round();
                    let file = format!("{name}-{language}-{theme}-{percent}.png");
                    studio.save(&pixels, &path.join(file))?;
                }
            }
        }
    }
    Ok(())
}

pub fn named_theme(name: &str) -> Option<Theme> {
    match name {
        "light" => Some(theme(false)),
        "dark" => Some(theme(true)),
        "contrast" => Some(environment::high_contrast()),
        _ => None,
    }
}

/// The model of a state in simulate.rs.
pub fn model(name: &str, language: &str) -> Option<Model> {
    let simulation = Simulation::named(name)?;
    let messages = Messages::new(Language::named(language));
    let mut model = Model::new(messages);
    model.started(simulation.start(), None);
    simulation.advance(name, &mut model);
    Some(model)
}

/// What the window shows at rest. With `keyboard`, as after its first keys.
#[expect(clippy::too_many_arguments, reason = "called from one place")]
fn picture(
    studio: &Studio,
    fonts: &Fonts,
    folder: &mut Folder,
    theme: &Theme,
    model: &Model,
    keyboard: bool,
    tip: bool,
    scale: f32,
) -> Result<Pixels> {
    let view = model.view();
    let layout = Layout::new(&view, fonts)?;
    let mut moment = Moment::of(&view, &layout);
    moment.can_close = !(model.is_busy() && model.uninstalls());
    if keyboard {
        moment.focus = view.first_focus();
        moment.keys = true;
    }
    let tip = match (tip, &layout.shortened) {
        (true, Some((anchor, path))) => Some(Tip::new(*anchor, path, true, fonts)?),
        (true, None) if !moment.can_close => {
            let text = model.messages.text("tooltip.closeLater");
            Some(Tip::new(close_button(), text, false, fonts)?)
        }
        _ => None,
    };
    moment.tip = 1.0;
    // Direct2D of Wine draws edges without smoothing them. A larger picture made smaller looks
    // as on Windows.
    let detail = if is_wine() { detail(scale) } else { 1 };
    let size = |length: f32| ((length * scale).round() as u32 * detail) as i32;
    let surface = Surface::new(&studio.direct2d, size(WIDTH), size(HEIGHT))?;
    surface.draw(scale * detail as f32, |target| {
        let scene = Scene {
            view: &view,
            layout: &layout,
            fonts,
            theme,
            moment: &moment,
        };
        let around = Around {
            leaving: None,
            tip: tip.as_ref(),
        };
        scene.draw(
            Canvas::larger(target, scale, detail as f32)?,
            folder,
            &around,
        )
    })?;
    let pixels = surface.pixels();
    Ok(if detail > 1 {
        pixels.shrunk(detail)
    } else {
        pixels
    })
}

fn is_wine() -> bool {
    // SAFETY: plain calls; the library belongs to every process.
    unsafe {
        GetModuleHandleW(w!("ntdll.dll"))
            .is_ok_and(|system| GetProcAddress(system, s!("wine_get_version")).is_some())
    }
}
