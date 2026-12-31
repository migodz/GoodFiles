//! Draws the window. The controls of Windows only show their part of this picture.

use super::canvas::{Canvas, Icon, Rect};
use super::folder::Folder;
use super::layout::{
    BRAND, Block, Layout, NAME, NOTE, PERCENT, Placed, SMALL_NAME, TITLE_BAR, Tip, WIDTH,
    is_filled, link_style,
};
use super::messages::Label;
use super::model::{Action, Badge, Button, FolderPose, Look, Middle, View};
use super::text::{Align, Fonts, Style};
use super::theme::{Color, Theme, radius};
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
    /// Where the folder is on its way to its place on the page, which goes with it.
    pub top: f32,
    /// How visible the folder is, which may come after the window.
    pub folder: f32,
    /// How much lower than its place the page is beside that.
    pub rise: f32,
    pub pose: FolderPose,
    pub progress: f32,
    /// Position of the moving part, from 0 to 1, when the progress is not known. `None`
    /// without animations.
    pub pulse: Option<f32>,
    /// From 0 to 1: off and on.
    pub switch: f32,
    /// How visible the hover state is.
    pub hover: Vec<(Spot, f32)>,
    pub pressed: Option<Spot>,
    /// Only while the keyboard is used.
    pub focus: Option<Action>,
    /// After Alt was pressed.
    pub keys: bool,
    pub can_close: bool,
    pub tip: f32,
}

/// How far a switch is on.
pub fn switch_of(view: &View) -> f32 {
    match view.middle {
        Middle::Install { shortcut_on, .. } => f32::from(u8::from(shortcut_on)),
        _ => 0.0,
    }
}

impl Moment {
    /// The view at rest.
    pub fn of(view: &View, layout: &Layout) -> Self {
        Self {
            entered: 1.0,
            top: layout.folder.y,
            folder: 1.0,
            rise: 0.0,
            switch: switch_of(view),
            tip: 0.0,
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

/// What is there besides the page itself.
#[derive(Default)]
pub struct Around<'a> {
    /// The page before, while it fades out.
    pub leaving: Option<&'a Scene<'a>>,
    pub tip: Option<&'a Tip>,
}

impl Scene<'_> {
    pub fn draw(&self, mut canvas: Canvas, folder: &mut Folder, around: &Around) -> Result<()> {
        let (colors, moment) = (&self.theme.colors, self.moment);
        // SAFETY: the colour lives until the call returns.
        unsafe {
            canvas
                .target
                .Clear(Some(&super::canvas::raw(colors.content, 1.0)))
        };
        self.title_bar(&canvas)?;
        let x = self.layout.folder.x;
        canvas.alpha = moment.folder;
        folder.draw(&canvas, x, moment.top, moment.pose)?;
        // Both pages move with the folder, so their titles are in the same place all the time.
        if let Some(leaving) = around.leaving {
            leaving.page(&mut canvas)?;
        }
        self.page(&mut canvas)?;
        canvas.placed((0.0, 0.0), Rect::default(), 0.0);
        if let Some(tip) = around.tip {
            canvas.alpha = moment.tip;
            canvas.fill(tip.rect, radius::CONTROL, colors.action)?;
            let (x, y) = (tip.text.rect.x, tip.text.rect.y);
            canvas.text(&tip.text.text, x, y, colors.action_text)?;
        }
        if self.theme.high_contrast {
            // Contrast themes remove the shadow of windows.
            let window = Rect::new(0.0, 0.0, WIDTH, super::layout::HEIGHT);
            canvas.alpha = 1.0;
            canvas.outline(window, 0.0, 1.0, colors.text)?;
        }
        Ok(())
    }

    /// Everything below the title bar except the folder.
    fn page(&self, canvas: &mut Canvas) -> Result<()> {
        let (colors, moment) = (&self.theme.colors, self.moment);
        let moved = moment.top - self.layout.folder.y;
        canvas.alpha = moment.entered;
        canvas.placed((0.0, moved), Rect::default(), 0.0);
        let canvas = &*canvas;
        if let Some(badge) = self.view.badge {
            self.badge(canvas, badge)?;
        }
        canvas.placed((0.0, moved + moment.rise), Rect::default(), 0.0);
        let write =
            |placed: &Placed, color| canvas.text(&placed.text, placed.rect.x, placed.rect.y, color);
        write(&self.layout.title, colors.text)?;
        let text = if self.view.warns {
            colors.warning
        } else {
            colors.text_secondary
        };
        write(&self.layout.text, text)?;
        if let Some(notice) = &self.layout.notice {
            canvas.fill(notice.rect, radius::PREVIEW, colors.warning_soft)?;
            if self.theme.high_contrast {
                self.card_line(canvas, notice.rect, radius::PREVIEW)?;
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
        self.middle(canvas)?;
        for (button, rect) in self.view.buttons.iter().zip(&self.layout.buttons) {
            self.button(canvas, button, *rect)?;
        }
        if let (Some(footer), Some(place)) = (&self.view.footer, &self.layout.footer) {
            if let Some(note) = &place.note {
                write(note, colors.text_tertiary)?;
            }
            let (color, icon) = match place.icon {
                Some(icon) => (colors.text_secondary, Some(icon)),
                None => (colors.text_tertiary, None),
            };
            let hover = moment.hover(Spot::Control(footer.action));
            let color = mix(color, colors.text, hover);
            if let Some(icon) = icon {
                let at = canvas.snap(icon);
                canvas.icon(Icon::Copy, (at.x, at.y), icon.w, color)?;
            }
            let (shown, underline) = self.shown(&footer.link);
            let text = self
                .fonts
                .text(shown, link_style(footer), None, Align::Left)?;
            match underline {
                Some(at) => text.underline(at)?,
                // Leads out of the window, as links do.
                None if icon.is_none() => text.underline_all()?,
                None => {}
            }
            let y = place.link.center().1 - text.height / 2.0;
            canvas.text(&text, place.start, y, color)?;
            self.focus(canvas, footer.action, place.link, radius::TAG, 0.0)?;
        }
        Ok(())
    }

    /// The text of a control, and the letter to underline.
    fn shown<'l>(&self, label: &'l Label) -> (&'l str, Option<usize>) {
        match self.moment.keys {
            true => (&label.with_key, label.underline),
            false => (&label.text, None),
        }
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
            Badge::Wait => (Icon::Warning, colors.warning),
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
                    shortcut_switch,
                    ..
                },
                Middle::Install {
                    change: change_label,
                    shortcut,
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
                self.switch(canvas, Action::DesktopShortcut, *shortcut_switch)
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
            (Block::Path { card, text }, _) => {
                canvas.fill(*card, radius::MENU, colors.well)?;
                self.card_line(canvas, *card, radius::MENU)?;
                write(text, colors.text)
            }
            (Block::Progress { bar, percent }, Middle::Progress { done, .. }) => {
                self.bar(canvas, *bar, done.is_some())?;
                if done.is_none() {
                    return Ok(());
                }
                // The number says what the bar shows. A little more, because sums of small
                // numbers may stay just below.
                let text = format!("{}%", (self.moment.progress * 100.0 + 0.01).floor());
                let width = Some(percent.w);
                let text = self.fonts.text(&text, PERCENT, width, Align::Center)?;
                canvas.text(&text, percent.x, percent.y, colors.text_tertiary)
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
        let filled = Rect::new(filled.x, snapped.y, filled.w, snapped.h);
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
            let strength = match button.look {
                // Any lighter, and its text would be hard to read.
                Look::Danger if pressed => 0.86,
                _ if pressed => 0.76,
                _ => 1.0 - 0.14 * hover,
            };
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
        let (shown, underline) = self.shown(label);
        let text = self.fonts.text(shown, style, None, Align::Left)?;
        if let Some(at) = underline {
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

    fn switch(&self, canvas: &Canvas, action: Action, rect: Rect) -> Result<()> {
        let (colors, on) = (&self.theme.colors, self.moment.switch);
        let contrast = self.theme.high_contrast;
        let radius = rect.h / 2.0;
        canvas.fill(rect, radius, mix(colors.track, colors.accent, on))?;
        if contrast {
            canvas.outline(rect, radius, 1.0, colors.text)?;
        }
        let place = canvas.snap(rect);
        let center = (
            place.x + radius + (place.w - 2.0 * radius) * on,
            place.y + radius,
        );
        let thumb = match contrast {
            true => mix(colors.thumb, colors.action_text, on),
            false => {
                let shadow = Color {
                    a: 0.2,
                    ..super::theme::rgb(0)
                };
                canvas.circle((center.0, center.1 + 0.75), 8.4, shadow)?;
                colors.thumb
            }
        };
        canvas.circle(center, 8.0, thumb)?;
        self.focus(canvas, action, rect, radius, 2.0)
    }

    fn tick(&self, canvas: &Canvas, action: Action, rect: Rect, on: bool) -> Result<()> {
        let colors = &self.theme.colors;
        let hover = self.moment.hover(Spot::Control(action));
        let shape = rect.grown(-1.0);
        if on {
            canvas.fill(shape, radius::KEY, colors.accent)?;
            let icon = rect.grown(2.0);
            canvas.icon(Icon::Check, (icon.x, icon.y), icon.w, colors.action_text)?;
        } else {
            let color = mix(colors.text_tertiary, colors.text, hover);
            canvas.outline(shape, radius::KEY, 1.5, color)?;
        }
        self.focus(canvas, action, shape, radius::KEY, 2.0)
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
