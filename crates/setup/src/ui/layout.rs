//! Where everything on the window goes, at 100% scaling. The parts stand in one column, which
//! is centred between the title bar and the lower edge.

use super::canvas::Rect;
use super::folder;
use super::messages::shorten;
use super::model::{Action, Look, Middle, View};
use super::text::{Align, Fonts, Style, Text};
use super::theme::{size, text};
use windows::core::Result;

pub const WIDTH: f32 = 520.0;
pub const HEIGHT: f32 = 500.0;
pub const TITLE_BAR: f32 = 44.0;

/// Width of the cards and the texts.
const COLUMN: f32 = 392.0;
const MARGIN: f32 = 32.0;
const PADDING: f32 = 14.0;
const BUTTON_PADDING: f32 = 16.0;
const BUTTON_WIDTH: f32 = 88.0;
const BUTTON_GAP: f32 = 10.0;
const BAR_WIDTH: f32 = 280.0;
pub const BOX: f32 = 20.0;

const TITLE: Style = Style::new(text::WELCOME, 38.0, 700);
const LEAD: Style = Style::new(text::BODY, 22.0, 400);
pub const NAME: Style = Style::new(text::BODY, 20.0, 500);
pub const SMALL_NAME: Style = Style::new(text::LABEL, 20.0, 500);
pub const BRAND: Style = Style::new(text::LABEL, 20.0, 600);
pub const NOTE: Style = Style::new(text::LABEL, 20.0, 400);
pub const CAPTION: Style = Style::new(text::CAPTION, 20.0, 400);
const PATH: Style = Style {
    foreign: true,
    ..NOTE
};
const PERCENT: Style = Style {
    tabular: true,
    ..NOTE
};

/// A text at the upper left corner of `rect`.
pub struct Placed {
    pub text: Text,
    pub rect: Rect,
}

pub struct Layout {
    pub folder: Rect,
    pub title: Placed,
    pub text: Placed,
    pub notice: Option<Notice>,
    pub middle: Block,
    /// In the order of `View::buttons`.
    pub buttons: Vec<Rect>,
    pub license: Option<Rect>,
}

pub struct Notice {
    pub rect: Rect,
    pub icon: Rect,
    pub text: Placed,
}

pub enum Block {
    None,
    Install {
        card: Rect,
        title: Placed,
        folder: Placed,
        change: Rect,
        /// Between the rows.
        line: Rect,
        /// All of the row reacts.
        shortcut: Rect,
        shortcut_name: Placed,
        shortcut_box: Rect,
    },
    Uninstall {
        card: Rect,
        name: Placed,
        text: Placed,
        tick: Rect,
    },
    Progress {
        bar: Rect,
        percent: Option<Placed>,
    },
}

impl Layout {
    pub fn new(view: &View, fonts: &Fonts) -> Result<Self> {
        let left = (WIDTH - COLUMN) / 2.0;
        let mut y = 0.0;
        // Lays the next part below the others and returns its place.
        let mut next = |gap: f32, width: f32, height: f32| {
            let rect = Rect::new((WIDTH - width) / 2.0, y + gap, width, height);
            y = rect.bottom();
            rect
        };
        let picture = next(0.0, folder::WIDTH, folder::HEIGHT);
        let title = fonts.text(
            &view.title,
            TITLE,
            Some(WIDTH - MARGIN * 2.0),
            Align::Center,
        )?;
        let title = Placed {
            rect: next(20.0, WIDTH - MARGIN * 2.0, title.height),
            text: title,
        };
        let text = fonts.paragraph(&view.text, LEAD, COLUMN)?;
        let text = Placed {
            rect: centred(next(4.0, COLUMN, text.height), &text),
            text,
        };
        let notice = match &view.notice {
            None => None,
            Some(notice) => {
                let (padding, icon) = (12.0, 20.0);
                let start = padding + icon + 10.0;
                let text = fonts.text(
                    notice,
                    SMALL_NAME,
                    Some(COLUMN - start - padding),
                    Align::Left,
                )?;
                let rect = next(16.0, COLUMN, text.height + padding * 2.0);
                Some(Notice {
                    rect,
                    icon: Rect::new(rect.x + padding, rect.y + padding, icon, icon),
                    text: Placed {
                        rect: Rect::new(rect.x + start, rect.y + padding, text.width, text.height),
                        text,
                    },
                })
            }
        };
        let gap = if notice.is_some() { 10.0 } else { 20.0 };
        let middle = match &view.middle {
            Middle::None => Block::None,
            Middle::Install {
                title,
                folder,
                change,
                shortcut,
                ..
            } => {
                let (first, second) = (50.0, 44.0);
                let card = next(gap, COLUMN, first + second);
                let inner = card.x + PADDING;
                let width = |text| -> Result<f32> {
                    Ok(fonts.text(text, SMALL_NAME, None, Align::Left)?.width)
                };
                // The marked letter may appear later; then it takes some of the padding.
                let width = (width(&change.text)? + 22.0).max(width(&change.with_key)? + 12.0);
                let button = Rect::new(
                    card.right() - PADDING - width,
                    card.y + (first - 28.0) / 2.0,
                    width,
                    28.0,
                );
                let title = fonts.text(title, NAME, None, Align::Left)?;
                let room = button.x - 12.0 - (inner + title.width + 16.0);
                let short = shorten(folder, |text| {
                    fonts
                        .text(text, PATH, None, Align::Left)
                        .is_ok_and(|text| text.width <= room)
                });
                let folder = fonts.text(&short, PATH, None, Align::Left)?;
                let name = fonts.text(&shortcut.text, NAME, None, Align::Left)?;
                let row = Rect::new(card.x, card.y + first, card.w, second);
                Block::Install {
                    card,
                    folder: Placed {
                        rect: in_row(card, first, button.x - 12.0 - folder.width, &folder),
                        text: folder,
                    },
                    title: Placed {
                        rect: in_row(card, first, inner, &title),
                        text: title,
                    },
                    change: button,
                    line: Rect::new(inner, row.y, card.w - PADDING * 2.0, 1.0),
                    shortcut_name: Placed {
                        rect: in_row(row, second, inner, &name),
                        text: name,
                    },
                    shortcut_box: Rect::new(
                        row.right() - PADDING + 2.0 - BOX,
                        row.y + (second - BOX) / 2.0,
                        BOX,
                        BOX,
                    ),
                    shortcut: row,
                }
            }
            Middle::Uninstall { data, text, .. } => {
                let start = PADDING - 2.0 + BOX + 10.0;
                let room = COLUMN - start - PADDING;
                let name = fonts.text(&data.text, NAME, Some(room), Align::Left)?;
                let text = fonts.text(text, NOTE, Some(room), Align::Left)?;
                let padding = 12.0;
                let card = next(gap, COLUMN, name.height + text.height + padding * 2.0);
                let (x, top) = (card.x + start, card.y + padding);
                Block::Uninstall {
                    card,
                    tick: Rect::new(card.x + PADDING - 2.0, top, BOX, BOX),
                    text: Placed {
                        rect: Rect::new(x, top + name.height, text.width, text.height),
                        text,
                    },
                    name: Placed {
                        rect: Rect::new(x, top, name.width, name.height),
                        text: name,
                    },
                }
            }
            Middle::Progress { done, .. } => {
                let bar = next(26.0, BAR_WIDTH, 4.0);
                // The place stays when the number is not known, so that nothing jumps.
                let place = next(10.0, BAR_WIDTH, PERCENT.line);
                let percent = match done {
                    None => None,
                    Some(done) => {
                        let text = format!("{}%", (done * 100.0).floor());
                        let text = fonts.text(&text, PERCENT, Some(place.w), Align::Center)?;
                        Some(Placed { text, rect: place })
                    }
                };
                Block::Progress { bar, percent }
            }
        };
        let mut widths = Vec::new();
        for button in &view.buttons {
            // The marked letter may appear later; the button does not change its width.
            let text = fonts.text(&button.label.with_key, NAME, None, Align::Left)?;
            widths.push((text.width + BUTTON_PADDING * 2.0).max(BUTTON_WIDTH).ceil());
        }
        let mut buttons = Vec::new();
        if !widths.is_empty() {
            let gaps = BUTTON_GAP * (widths.len() - 1) as f32;
            let gap = match middle {
                Block::Progress { .. } => 16.0,
                _ => 22.0,
            };
            let row = next(gap, widths.iter().sum::<f32>() + gaps, size::BUTTON);
            let mut x = row.x;
            for width in widths {
                buttons.push(Rect::new(x, row.y, width, row.h));
                x += width + BUTTON_GAP;
            }
        }
        let mut layout = Self {
            folder: picture,
            title,
            text,
            notice,
            middle,
            buttons,
            license: None,
        };
        let mut bottom = HEIGHT - 28.0;
        if let Some(license) = &view.license {
            let text = fonts.text(&license.text, CAPTION, None, Align::Left)?;
            let width = text.width + 16.0;
            layout.license = Some(Rect::new((WIDTH - width) / 2.0, HEIGHT - 40.0, width, 24.0));
            bottom = HEIGHT - 48.0;
        }
        layout.move_down((TITLE_BAR + (bottom - TITLE_BAR - y) / 2.0).round());
        debug_assert!(left >= MARGIN);
        Ok(layout)
    }

    fn move_down(&mut self, by: f32) {
        let mut rects = vec![&mut self.folder, &mut self.title.rect, &mut self.text.rect];
        if let Some(notice) = &mut self.notice {
            rects.extend([&mut notice.rect, &mut notice.icon, &mut notice.text.rect]);
        }
        match &mut self.middle {
            Block::None => {}
            Block::Install {
                card,
                title,
                folder,
                change,
                line,
                shortcut,
                shortcut_name,
                shortcut_box,
            } => rects.extend([
                card,
                &mut title.rect,
                &mut folder.rect,
                change,
                line,
                shortcut,
                &mut shortcut_name.rect,
                shortcut_box,
            ]),
            Block::Uninstall {
                card,
                name,
                text,
                tick,
            } => rects.extend([card, &mut name.rect, &mut text.rect, tick]),
            Block::Progress { bar, percent } => {
                rects.push(bar);
                rects.extend(percent.iter_mut().map(|percent| &mut percent.rect));
            }
        }
        rects.extend(self.buttons.iter_mut());
        for rect in rects {
            rect.y += by;
        }
    }

    /// Where the controls react.
    pub fn controls(&self, view: &View) -> Vec<(Action, Rect)> {
        let mut controls = Vec::new();
        match &self.middle {
            Block::Install {
                change, shortcut, ..
            } => {
                controls.push((Action::ChangeFolder, *change));
                controls.push((Action::DesktopShortcut, *shortcut));
            }
            Block::Uninstall { card, .. } => controls.push((Action::DeleteData, *card)),
            Block::None | Block::Progress { .. } => {}
        }
        let actions = view.buttons.iter().map(|button| button.action);
        controls.extend(actions.zip(self.buttons.iter().copied()));
        controls.extend(self.license.map(|license| (Action::License, license)));
        controls
    }
}

/// In the middle of the first `height` of `row`.
fn in_row(row: Rect, height: f32, x: f32, text: &Text) -> Rect {
    Rect::new(
        x,
        row.y + (height - text.height) / 2.0,
        text.width,
        text.height,
    )
}

/// The place of a centred text, which may have been laid out narrower than its column.
fn centred(column: Rect, text: &Text) -> Rect {
    // SAFETY: a plain call.
    let width = unsafe { text.layout.GetMaxWidth() };
    Rect::new(
        column.x + (column.w - width) / 2.0,
        column.y,
        width,
        column.h,
    )
}

/// How a button of this look is filled: with colour, or only on hover.
pub fn is_filled(look: Look) -> bool {
    matches!(look, Look::Primary | Look::Danger)
}

#[cfg(test)]
mod tests {
    use super::super::messages::{Label, Language};
    use super::super::model::{Model, Screen};
    use super::super::render::model;
    use super::super::simulate::NAMES;
    use super::super::work::Problem;
    use super::*;

    /// Everything of the layout at 100%; other scalings only enlarge the picture.
    fn check(name: &str, model: &Model, fonts: &Fonts) {
        let view = model.view();
        let layout = Layout::new(&view, fonts).unwrap();
        let page = Rect::new(MARGIN, TITLE_BAR, WIDTH - MARGIN * 2.0, HEIGHT - TITLE_BAR);
        let inside = |inner: Rect, outer: Rect, what: &str| {
            let fits = inner.x >= outer.x - 0.5
                && inner.y >= outer.y - 0.5
                && inner.right() <= outer.right() + 0.5
                && inner.bottom() <= outer.bottom() + 0.5;
            assert!(fits, "{name}: {what} {inner:?} {outer:?}");
        };
        let taken = |placed: &Placed| {
            let (rect, text) = (placed.rect, &placed.text);
            Rect::new(rect.x, rect.y, text.width, text.height)
        };
        assert!(layout.title.text.lines == 1, "{name}");
        for placed in [&layout.title, &layout.text] {
            assert!(placed.text.width <= placed.rect.w + 0.5, "{name}");
        }
        inside(layout.folder, page, "folder");
        inside(layout.text.rect, page, "text");
        if let Some(notice) = &layout.notice {
            inside(taken(&notice.text), notice.rect, "notice");
        }
        let width = |label: &Label, style| {
            let text = fonts.text(&label.with_key, style, None, Align::Left);
            text.unwrap().width
        };
        match (&layout.middle, &view.middle) {
            (
                Block::Install {
                    card,
                    title,
                    folder,
                    change,
                    shortcut_name,
                    shortcut_box,
                    ..
                },
                Middle::Install {
                    change: label,
                    shortcut,
                    ..
                },
            ) => {
                inside(*card, page, "card");
                inside(*change, *card, "change");
                assert!(taken(title).right() + 12.0 <= folder.rect.x, "{name}");
                assert!(taken(folder).right() + 8.0 <= change.x, "{name}");
                assert!(width(label, SMALL_NAME) + 8.0 <= change.w, "{name}");
                let name_end = shortcut_name.rect.x + width(shortcut, NAME);
                assert!(name_end + 8.0 <= shortcut_box.x, "{name}");
            }
            (
                Block::Uninstall {
                    card,
                    name: title,
                    text,
                    ..
                },
                _,
            ) => {
                inside(*card, page, "card");
                inside(taken(title), *card, "name");
                inside(taken(text), *card, "explanation");
                assert!(taken(title).bottom() <= text.rect.y + 0.5, "{name}");
            }
            _ => {}
        }
        let end = layout.license.map_or(HEIGHT - 16.0, |license| license.y);
        for (button, rect) in view.buttons.iter().zip(&layout.buttons) {
            inside(*rect, page, "button");
            assert!(width(&button.label, NAME) + 16.0 <= rect.w, "{name}");
            assert!(rect.bottom() <= end, "{name}");
        }
    }

    #[test]
    fn every_text_has_room_in_every_state() {
        // SAFETY: once for this thread, before anything uses it.
        unsafe {
            use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};
            CoInitializeEx(None, COINIT_APARTMENTTHREADED).unwrap();
        }
        for language in ["zh-CN", "en"] {
            let fonts = Fonts::new(Language::named(language)).unwrap();
            for name in NAMES {
                check(name, &model(name, language).unwrap(), &fonts);
            }
            let long = "Long".repeat(30);
            let mut failed = model("install", language).unwrap();
            for problem in [
                Problem::AccessDenied {
                    folder: format!("C:\\{long}\\{long}\\{long}").into(),
                },
                Problem::InUse {
                    program: Some(long),
                },
            ] {
                failed.screen = Screen::Failed(problem);
                check("long name", &failed, &fonts);
            }
            failed.screen = Screen::NotOpened {
                code: "0x80070005".to_owned(),
            };
            check("not opened", &failed, &fonts);
        }
    }
}
