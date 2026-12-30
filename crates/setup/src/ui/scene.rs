//! Draws the window. The controls of Windows only show their part of this picture.

use super::canvas::{Canvas, Icon, Rect};
use super::folder::Folder;
use super::layout::{
    BRAND, Block, CAPTION, Layout, NAME, NOTE, Placed, SMALL_NAME, TITLE_BAR, WIDTH, is_filled,
};
use super::messages::Label;
use super::model::{Action, Badge, Button, FolderPose, Look, Middle, View};
use super::text::{Align, Fonts, Style};
use super::theme::{Color, Theme, radius};
use windows::Win32::Graphics::Direct2D::ID2D1RenderTarget;
use windows::core::Result;

/// What the pointer or the focus can be on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Spot {
    Control(Action),
    Minimize,
    Close,
}

/// Everything that changes from picture to picture while the view stays the same.
#[derive(Debug, Clone, PartialEq)]
pub struct Moment {
    /// 0 when the page has just changed, 1 when it is there.
    pub entered: f32,
    /// How far the picture is from its place, while it moves there from the last page.
    pub shift: f32,
    pub pose: FolderPose,
    pub progress: f32,
    /// Position of the moving part, from 0 to 1, when the progress is not known. `None`
    /// without animations.
    pub pulse: Option<f32>,
    /// How visible the hover state is.
    pub hover: Vec<(Spot, f32)>,
    pub pressed: Option<Spot>,
    /// Only while the keyboard is used.
    pub focus: Option<Action>,
    /// After Alt was pressed.
    pub keys: bool,
    pub can_close: bool,
}

impl Moment {
    /// The view at rest.
    pub fn of(view: &View) -> Self {
        Self {
            entered: 1.0,
            shift: 0.0,
            pose: view.folder,
            progress: match view.middle {
                Middle::Progress { done, .. } => done.unwrap_or(0.0),
                _ => 0.0,
            },
            pulse: None,
            hover: Vec::new(),
            pressed: None,
            focus: None,
            keys: false,
            can_close: true,
        }
    }

    fn hover(&self, spot: Spot) -> f32 {
        let found = self.hover.iter().find(|(at, _)| *at == spot);
        found.map_or(0.0, |(_, visible)| *visible)
    }
}

pub fn minimize_button() -> Rect {
    Rect::new(WIDTH - 84.0, 6.0, 40.0, 32.0)
}

pub fn close_button() -> Rect {
    Rect::new(WIDTH - 44.0, 6.0, 40.0, 32.0)
}

pub struct Scene<'a> {
    pub view: &'a View,
    pub layout: &'a Layout,
    pub fonts: &'a Fonts,
    pub theme: &'a Theme,
    pub moment: &'a Moment,
}

impl Scene<'_> {
    pub fn draw(&self, target: &ID2D1RenderTarget, scale: f32, folder: &mut Folder) -> Result<()> {
        let (colors, moment) = (&self.theme.colors, self.moment);
        let mut canvas = Canvas::new(target, scale)?;
        // SAFETY: the colour lives until the call returns.
        unsafe { target.Clear(Some(&super::canvas::raw(colors.content, 1.0))) };
        self.title_bar(&canvas)?;
        canvas.moved(moment.shift);
        let place = self.layout.folder;
        folder.draw(&canvas, place.x, place.y, self.theme, moment.pose)?;
        canvas.alpha = moment.entered;
        if let Some(badge) = self.view.badge {
            self.badge(&canvas, badge)?;
        }
        let write =
            |placed: &Placed, color| canvas.text(&placed.text, placed.rect.x, placed.rect.y, color);
        write(&self.layout.title, colors.text)?;
        write(&self.layout.text, colors.text_secondary)?;
        if let Some(notice) = &self.layout.notice {
            canvas.fill(notice.rect, radius::PREVIEW, colors.warning_soft)?;
            if self.theme.high_contrast {
                self.card_line(&canvas, notice.rect, radius::PREVIEW)?;
            }
            let icon = notice.icon;
            canvas.ring(
                icon.center(),
                icon.w * 96.0 / 256.0,
                icon.w / 16.0,
                colors.warning,
            )?;
            canvas.icon(Icon::Warning, (icon.x, icon.y), icon.w, colors.warning)?;
            write(&notice.text, colors.warning)?;
        }
        self.middle(&canvas)?;
        for (button, rect) in self.view.buttons.iter().zip(&self.layout.buttons) {
            self.button(&canvas, button, *rect)?;
        }
        if let (Some(label), Some(rect)) = (&self.view.license, self.layout.license) {
            let color = mix(
                colors.text_tertiary,
                colors.text,
                moment.hover(Spot::Control(Action::License)),
            );
            let text = self.fonts.text(&label.text, CAPTION, None, Align::Left)?;
            text.underline_all()?;
            let (x, y) = rect.center();
            canvas.text(&text, x - text.width / 2.0, y - text.height / 2.0, color)?;
            self.focus(&canvas, Action::License, rect, radius::TAG, 0.0)?;
        }
        canvas.moved(0.0);
        if self.theme.high_contrast {
            // Contrast themes remove the shadow of windows.
            let window = Rect::new(0.0, 0.0, WIDTH, super::layout::HEIGHT);
            canvas.alpha = 1.0;
            canvas.outline(window, 0.0, 1.0, colors.text)?;
        }
        Ok(())
    }

    fn title_bar(&self, canvas: &Canvas) -> Result<()> {
        let colors = &self.theme.colors;
        canvas.logo(16.0, (TITLE_BAR - 18.0) / 2.0, 18.0, colors.text)?;
        let name = self.fonts.text("GoodFiles", BRAND, None, Align::Left)?;
        let y = (TITLE_BAR - name.height) / 2.0;
        canvas.text(&name, 42.0, y, colors.text)?;
        let version = self
            .fonts
            .text(&self.view.version, NOTE, None, Align::Left)?;
        canvas.text(&version, 42.0 + name.width + 8.0, y, colors.text_tertiary)?;

        for (spot, rect, icon) in [
            (Spot::Minimize, minimize_button(), Icon::Minimize),
            (Spot::Close, close_button(), Icon::Close),
        ] {
            let enabled = spot != Spot::Close || self.moment.can_close;
            let hover = if enabled {
                self.moment.hover(spot)
            } else {
                0.0
            };
            let pressed = enabled && self.moment.pressed == Some(spot);
            let mut color = colors.text_secondary;
            if spot == Spot::Close {
                let alpha = if pressed { hover * 0.86 } else { hover };
                canvas.fill(rect, radius::ICON_BUTTON, faded(colors.close_hover, alpha))?;
                color = mix(color, colors.close_text, hover);
            } else {
                let back = if pressed {
                    colors.pressed
                } else {
                    colors.hover
                };
                canvas.fill(rect, radius::ICON_BUTTON, faded(back, hover))?;
                color = mix(color, colors.text, hover);
            }
            if !enabled {
                color = faded(color, 0.4);
            }
            let (x, y) = rect.center();
            canvas.icon(icon, (x - 6.0, y - 6.0), 12.0, color)?;
        }
        Ok(())
    }

    fn badge(&self, canvas: &Canvas, badge: Badge) -> Result<()> {
        let colors = &self.theme.colors;
        let folder = self.layout.folder;
        let center = (folder.right() - 5.0, folder.bottom() - 5.0);
        let (icon, color) = match badge {
            Badge::Done => (Icon::Check, colors.success),
            Badge::Failed => (Icon::Warning, colors.danger),
        };
        canvas.circle(center, 17.0, colors.content)?;
        canvas.circle(center, 14.0, color)?;
        // The icon has a circle of its own at 208 of 256 units.
        let size = 28.0 * 256.0 / 208.0;
        let corner = (center.0 - size / 2.0, center.1 - size / 2.0);
        canvas.icon(icon, corner, size, colors.content)
    }

    fn middle(&self, canvas: &Canvas) -> Result<()> {
        let colors = &self.theme.colors;
        let write =
            |placed: &Placed, color| canvas.text(&placed.text, placed.rect.x, placed.rect.y, color);
        match (&self.layout.middle, &self.view.middle) {
            (
                Block::Install {
                    card,
                    title,
                    folder,
                    change,
                    line,
                    shortcut_name,
                    shortcut_box,
                    ..
                },
                Middle::Install {
                    change: change_label,
                    shortcut,
                    shortcut_on,
                    ..
                },
            ) => {
                canvas.fill(*card, radius::MENU, colors.well)?;
                self.card_line(canvas, *card, radius::MENU)?;
                write(title, colors.text)?;
                write(folder, colors.text_secondary)?;
                let spot = Spot::Control(Action::ChangeFolder);
                canvas.fill(*change, radius::ICON_BUTTON, colors.segment)?;
                let back = if self.moment.pressed == Some(spot) {
                    colors.pressed
                } else {
                    colors.hover
                };
                let hover = self.moment.hover(spot);
                canvas.fill(*change, radius::ICON_BUTTON, faded(back, hover))?;
                canvas.outline(*change, radius::ICON_BUTTON, self.ring(hover), colors.ring)?;
                self.label(canvas, change_label, *change, SMALL_NAME, colors.text)?;
                self.focus(
                    canvas,
                    Action::ChangeFolder,
                    *change,
                    radius::ICON_BUTTON,
                    2.0,
                )?;
                let line = Rect::new(line.x, line.y, line.w, canvas.hair(1.0));
                canvas.fill(line, 0.0, colors.line)?;
                self.named(canvas, shortcut, shortcut_name)?;
                self.tick(canvas, Action::DesktopShortcut, *shortcut_box, *shortcut_on)
            }
            (
                Block::Uninstall {
                    card,
                    name,
                    text,
                    tick,
                },
                Middle::Uninstall { data, on, .. },
            ) => {
                canvas.fill(*card, radius::MENU, colors.well)?;
                self.card_line(canvas, *card, radius::MENU)?;
                self.named(canvas, data, name)?;
                write(text, colors.text_tertiary)?;
                self.tick(canvas, Action::DeleteData, *tick, *on)
            }
            (Block::Progress { bar, percent }, Middle::Progress { done, .. }) => {
                self.bar(canvas, *bar, done.is_some())?;
                match percent {
                    Some(percent) => write(percent, colors.text_tertiary),
                    None => Ok(()),
                }
            }
            _ => Ok(()),
        }
    }

    fn bar(&self, canvas: &Canvas, bar: Rect, known: bool) -> Result<()> {
        let colors = &self.theme.colors;
        let radius = bar.h / 2.0;
        canvas.fill(bar, radius, colors.track)?;
        if self.theme.high_contrast {
            canvas.outline(bar.grown(1.0), radius + 1.0, 1.0, colors.text)?;
        }
        let part = match (known, self.moment.pulse) {
            (true, _) => (0.0, self.moment.progress),
            // Comes in on the left and leaves on the right.
            (false, Some(pulse)) => (pulse * 1.3 - 0.3, 0.3),
            (false, None) => (0.0, 0.4),
        };
        let (start, end) = (part.0.max(0.0), (part.0 + part.1).min(1.0));
        let filled = Rect::new(bar.x + bar.w * start, bar.y, bar.w * (end - start), bar.h);
        if filled.w <= 0.0 {
            return Ok(());
        }
        // Not on whole pixels, because it moves.
        let brush = canvas.brush(colors.accent)?;
        let snapped = canvas.snap(bar);
        let filled = Rect::new(filled.x, snapped.y, filled.w.max(snapped.h), snapped.h);
        // SAFETY: the rectangle lives until the call returns.
        unsafe {
            canvas
                .target
                .FillRoundedRectangle(&filled.rounded(snapped.h / 2.0), &brush);
        }
        Ok(())
    }

    fn button(&self, canvas: &Canvas, button: &Button, rect: Rect) -> Result<()> {
        let colors = &self.theme.colors;
        let spot = Spot::Control(button.action);
        let hover = if button.enabled {
            self.moment.hover(spot)
        } else {
            0.0
        };
        let pressed = button.enabled && self.moment.pressed == Some(spot);
        let text = if is_filled(button.look) {
            let (back, text) = match button.look {
                Look::Danger => (colors.danger, colors.danger_text),
                _ => (colors.action, colors.action_text),
            };
            let strength = if pressed { 0.76 } else { 1.0 - 0.14 * hover };
            // Over the page itself, so the text on it stays as clear as it was.
            canvas.fill(rect, radius::CONTROL, mix(colors.content, back, strength))?;
            text
        } else {
            let back = if pressed {
                colors.pressed
            } else {
                colors.hover
            };
            canvas.fill(rect, radius::CONTROL, faded(back, hover))?;
            canvas.outline(rect, radius::CONTROL, self.ring(hover), colors.ring)?;
            if button.enabled {
                colors.text
            } else {
                self.theme.disabled
            }
        };
        self.label(canvas, &button.label, rect, NAME, text)?;
        self.focus(canvas, button.action, rect, radius::CONTROL, 2.0)
    }

    /// Width of the line around a button. Contrast themes have no colour for hover.
    fn ring(&self, hover: f32) -> f32 {
        if self.theme.high_contrast && hover > 0.0 {
            2.0
        } else {
            1.0
        }
    }

    /// The text of a button, in its middle.
    fn label(
        &self,
        canvas: &Canvas,
        label: &Label,
        rect: Rect,
        style: Style,
        color: Color,
    ) -> Result<()> {
        let shown = if self.moment.keys {
            &label.with_key
        } else {
            &label.text
        };
        let text = self.fonts.text(shown, style, None, Align::Left)?;
        if let (true, Some(at)) = (self.moment.keys, label.underline) {
            text.underline(at)?;
        }
        let (x, y) = rect.center();
        canvas.text(&text, x - text.width / 2.0, y - text.height / 2.0, color)
    }

    /// The text of a check box, which `placed` has laid out without its key.
    fn named(&self, canvas: &Canvas, label: &Label, placed: &Placed) -> Result<()> {
        let color = self.theme.colors.text;
        let (x, y) = (placed.rect.x, placed.rect.y);
        match (self.moment.keys, label.underline) {
            (true, Some(at)) => {
                // SAFETY: a plain call.
                let width = unsafe { placed.text.layout.GetMaxWidth() };
                let width = (placed.text.lines > 1).then_some(width);
                let text = self.fonts.text(&label.with_key, NAME, width, Align::Left)?;
                text.underline(at)?;
                canvas.text(&text, x, y, color)
            }
            _ => canvas.text(&placed.text, x, y, color),
        }
    }

    fn tick(&self, canvas: &Canvas, action: Action, rect: Rect, on: bool) -> Result<()> {
        let colors = &self.theme.colors;
        let hover = self.moment.hover(Spot::Control(action));
        let corner = (rect.x, rect.y);
        if on {
            canvas.icon(Icon::CheckBoxOn, corner, rect.w, colors.accent)?;
            canvas.icon(Icon::Check, corner, rect.w, colors.action_text)?;
        } else {
            let color = mix(colors.text_tertiary, colors.text, hover);
            canvas.icon(Icon::CheckBox, corner, rect.w, color)?;
        }
        let shape = rect.grown(-rect.w / 8.0);
        self.focus(canvas, action, shape, 1.25, 2.0)
    }

    fn focus(
        &self,
        canvas: &Canvas,
        action: Action,
        rect: Rect,
        radius: f32,
        gap: f32,
    ) -> Result<()> {
        if self.moment.focus != Some(action) {
            return Ok(());
        }
        canvas.focus_ring(rect, radius, gap, self.theme.colors.accent)
    }

    /// Where its background hardly differs from the page, a card needs a line.
    fn card_line(&self, canvas: &Canvas, rect: Rect, radius: f32) -> Result<()> {
        let color = match (self.theme.high_contrast, self.theme.dark) {
            (true, _) => self.theme.colors.text,
            (_, true) => self.theme.colors.line,
            _ => return Ok(()),
        };
        canvas.outline(rect, radius, 1.0, color)
    }
}

fn faded(color: Color, alpha: f32) -> Color {
    Color {
        a: color.a * alpha,
        ..color
    }
}

/// `part` of the way from one opaque colour to another.
fn mix(from: Color, to: Color, part: f32) -> Color {
    let mix = |from: u8, to: u8| {
        (f32::from(from) + (f32::from(to) - f32::from(from)) * part).round() as u8
    };
    Color {
        r: mix(from.r, to.r),
        g: mix(from.g, to.g),
        b: mix(from.b, to.b),
        a: 1.0,
    }
}
