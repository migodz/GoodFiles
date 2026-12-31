//! Where everything on the window goes, at 100% scaling. A page is one group: the folder, the
//! title, the text, what belongs to it, and the buttons right below. Most pages begin at the
//! same height, and only those with more on them begin higher.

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

/// Where the folder is, unless the page would be too low then. Working and what comes after it
/// have room below, so nothing moves between them.
const FOLDER: f32 = 120.0;
/// How much lower than its middle a page may be. The title bar is nearly empty, so the page
/// looks higher than it is.
const LOWER: f32 = 9.0;

const HEADLINE_GAP: f32 = 18.0;
const TEXT_GAP: f32 = 4.0;
/// To what belongs to the text.
const CONTENT_GAP: f32 = 18.0;
const NOTICE_GAP: f32 = 12.0;
const BUTTONS_GAP: f32 = 22.0;
/// When nothing is between the text and the buttons.
const TEXT_BUTTONS_GAP: f32 = 28.0;
const FOOTER_GAP: f32 = 11.0;
const FOOTER: f32 = 24.0;
/// Between the code of a failure and the link that copies its details.
const NOTE_GAP: f32 = 16.0;
/// Of a link in the footer, with the gap to its text.
pub const LINK_ICON: f32 = 14.0;
const LINK_ICON_GAP: f32 = 5.0;
const LINK_PADDING: f32 = 6.0;
const ROW: f32 = 44.0;
pub const BOX: f32 = 20.0;
pub const SWITCH: (f32, f32) = (36.0, 22.0);
/// A longer path loses its middle.
const PATH_LINES: u32 = 3;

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
const TIP: Style = Style::new(text::CAPTION, 20.0, 500);
pub const PERCENT: Style = Style {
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
    pub footer: Option<Footer>,
    /// The path that the page shows without its middle, and where.
    pub shortened: Option<(Rect, String)>,
}

pub struct Footer {
    pub note: Option<Placed>,
    /// Where the link reacts.
    pub link: Rect,
    pub icon: Option<Rect>,
    /// Where the text of the link begins.
    pub start: f32,
}

/// The full text of what is cut off, or why a control does nothing now.
pub struct Tip {
    pub rect: Rect,
    pub text: Placed,
}

pub struct Notice {
    pub rect: Rect,
    pub icon: Rect,
    pub text: Placed,
}

pub enum Block {
    None,
    Path {
        card: Rect,
        text: Placed,
    },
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
        shortcut_switch: Rect,
    },
    Uninstall {
        card: Rect,
        name: Placed,
        text: Placed,
        tick: Rect,
    },
    Progress {
        bar: Rect,
        /// Where the number goes, which follows the bar.
        percent: Rect,
    },
}

impl Layout {
    pub fn new(view: &View, fonts: &Fonts) -> Result<Self> {
        let mut layout = Self::from(0.0, view, fonts)?;
        let end = |layout: &Self| {
            let last = [
                layout.footer.as_ref().map(|footer| footer.link),
                layout.buttons.first().copied(),
                layout.middle.rect(),
                Some(layout.text.rect),
            ];
            last.into_iter()
                .flatten()
                .next()
                .unwrap_or_default()
                .bottom()
        };
        let middle = TITLE_BAR + (HEIGHT - TITLE_BAR - end(&layout)) / 2.0;
        layout = Self::from(FOLDER.min(middle + LOWER).round(), view, fonts)?;
        Ok(layout)
    }

    /// With the folder at `top`.
    fn from(top: f32, view: &View, fonts: &Fonts) -> Result<Self> {
        let at =
            |y: f32, width: f32, height: f32| Rect::new((WIDTH - width) / 2.0, y, width, height);
        let picture = at(top, folder::WIDTH, folder::HEIGHT);
        let title = fonts.text(
            &view.title,
            TITLE,
            Some(WIDTH - MARGIN * 2.0),
            Align::Center,
        )?;
        let title = Placed {
            rect: at(
                picture.bottom() + HEADLINE_GAP,
                WIDTH - MARGIN * 2.0,
                title.height,
            ),
            text: title,
        };
        let text = fonts.paragraph(&view.text, LEAD, COLUMN)?;
        let text = Placed {
            rect: centred(
                at(title.rect.bottom() + TEXT_GAP, COLUMN, text.height),
                &text,
            ),
            text,
        };
        let mut content = text.rect.bottom() + CONTENT_GAP;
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
                let rect = at(content, COLUMN, text.height + padding * 2.0);
                content = rect.bottom() + NOTICE_GAP;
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
        let mut shortened = None;
        let middle = match &view.middle {
            Middle::None => Block::None,
            Middle::Path(path) => {
                let room = COLUMN - PADDING * 2.0;
                let lay = |text: &str| fonts.text(text, PATH, Some(room), Align::Center);
                let short = shorten(path, |text| {
                    lay(text).is_ok_and(|text| text.lines <= PATH_LINES && text.width <= room)
                });
                let text = lay(&short)?;
                let padding = 12.0;
                let card = at(content, COLUMN, text.height + padding * 2.0);
                if short != *path {
                    shortened = Some((card, path.clone()));
                }
                Block::Path {
                    card,
                    text: Placed {
                        rect: Rect::new(card.x + PADDING, card.y + padding, room, text.height),
                        text,
                    },
                }
            }
            Middle::Install {
                title,
                folder,
                change,
                shortcut,
                ..
            } => {
                let card = at(content, COLUMN, ROW * 2.0);
                let inner = card.x + PADDING;
                let width = |text| -> Result<f32> {
                    Ok(fonts.text(text, SMALL_NAME, None, Align::Left)?.width)
                };
                // The marked letter may appear later; then it takes some of the padding.
                let width = (width(&change.text)? + 22.0).max(width(&change.with_key)? + 20.0);
                let button = Rect::new(
                    card.right() - PADDING - width,
                    card.y + (ROW - 28.0) / 2.0,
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
                let path = fonts.text(&short, PATH, None, Align::Left)?;
                let path = Placed {
                    rect: in_row(card, button.x - 12.0 - path.width, &path),
                    text: path,
                };
                if short != *folder {
                    let row = Rect::new(path.rect.x, card.y, path.rect.w, ROW);
                    shortened = Some((row, folder.clone()));
                }
                let name = fonts.text(&shortcut.text, NAME, None, Align::Left)?;
                let row = Rect::new(card.x, card.y + ROW, card.w, ROW);
                Block::Install {
                    card,
                    folder: path,
                    title: Placed {
                        rect: in_row(card, inner, &title),
                        text: title,
                    },
                    change: button,
                    line: Rect::new(inner, row.y, card.w - PADDING * 2.0, 1.0),
                    shortcut_name: Placed {
                        rect: in_row(row, inner, &name),
                        text: name,
                    },
                    shortcut_switch: Rect::new(
                        row.right() - PADDING - SWITCH.0,
                        row.y + (ROW - SWITCH.1) / 2.0,
                        SWITCH.0,
                        SWITCH.1,
                    ),
                    shortcut: row,
                }
            }
            Middle::Uninstall { data, text, .. } => {
                let start = PADDING - 1.0 + BOX + 9.0;
                // Lines end unevenly on the right, so the longest may come closer to the edge.
                let room = COLUMN - start - 8.0;
                let name = fonts.text(&data.text, NAME, Some(room), Align::Left)?;
                let text = fonts.text(text, NOTE, Some(room), Align::Left)?;
                let padding = 12.0;
                let card = at(content, COLUMN, name.height + text.height + padding * 2.0);
                let (x, top) = (card.x + start, card.y + padding);
                Block::Uninstall {
                    card,
                    tick: Rect::new(card.x + PADDING - 1.0, top, BOX, BOX),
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
            Middle::Progress { .. } => {
                let bar = at(content + 8.0, BAR_WIDTH, 4.0);
                // The place stays when the number is not known, so that nothing jumps.
                let percent = at(bar.bottom() + 8.0, BAR_WIDTH, PERCENT.line);
                Block::Progress { bar, percent }
            }
        };
        let above = middle
            .rect()
            .or(notice.as_ref().map(|notice| notice.rect))
            .map_or(text.rect.bottom() + TEXT_BUTTONS_GAP, |block| {
                block.bottom() + BUTTONS_GAP
            });
        let mut widths = Vec::new();
        for button in &view.buttons {
            // The marked letter may appear later; the button does not change its width.
            let text = fonts.text(&button.label.with_key, NAME, None, Align::Left)?;
            widths.push((text.width + BUTTON_PADDING * 2.0).max(BUTTON_WIDTH).ceil());
        }
        let mut buttons = Vec::new();
        if !widths.is_empty() {
            let gaps = BUTTON_GAP * (widths.len() - 1) as f32;
            let row = at(above, widths.iter().sum::<f32>() + gaps, size::BUTTON);
            let mut x = row.x;
            for width in widths {
                buttons.push(Rect::new(x, row.y, width, row.h));
                x += width + BUTTON_GAP;
            }
        }
        let footer = match &view.footer {
            None => None,
            Some(footer) => {
                let y = above + size::BUTTON + FOOTER_GAP;
                let style = link_style(footer);
                let width =
                    |text| -> Result<f32> { Ok(fonts.text(text, style, None, Align::Left)?.width) };
                // What is visible is in the middle. The marked letter, which may appear later,
                // only makes the link longer.
                let (shown, with_key) = (width(&footer.link.text)?, width(&footer.link.with_key)?);
                let icon = if footer.has_icon() {
                    LINK_ICON + LINK_ICON_GAP
                } else {
                    0.0
                };
                let note = match &footer.note {
                    Some(note) => Some(fonts.text(note, NOTE, None, Align::Left)?),
                    None => None,
                };
                let before = note.as_ref().map_or(0.0, |note| note.width + NOTE_GAP);
                let all = at(y, before + icon + shown, FOOTER);
                let start = all.x + before;
                Some(Footer {
                    link: Rect::new(
                        start - LINK_PADDING,
                        y,
                        icon + with_key + LINK_PADDING * 2.0,
                        FOOTER,
                    ),
                    icon: footer.has_icon().then(|| {
                        let y = y + (FOOTER - LINK_ICON) / 2.0;
                        Rect::new(start, y, LINK_ICON, LINK_ICON)
                    }),
                    start: start + icon,
                    note: note.map(|note| Placed {
                        rect: Rect::new(
                            all.x,
                            y + (FOOTER - note.height) / 2.0,
                            note.width,
                            note.height,
                        ),
                        text: note,
                    }),
                })
            }
        };
        Ok(Self {
            folder: picture,
            title,
            text,
            notice,
            middle,
            buttons,
            footer,
            shortened,
        })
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
            Block::None | Block::Path { .. } | Block::Progress { .. } => {}
        }
        let actions = view.buttons.iter().map(|button| button.action);
        controls.extend(actions.zip(self.buttons.iter().copied()));
        let footers = view.footer.iter().zip(&self.footer);
        controls.extend(footers.map(|(footer, place)| (footer.action, place.link)));
        controls
    }
}

impl Block {
    fn rect(&self) -> Option<Rect> {
        match self {
            Self::None => None,
            Self::Path { card, .. } | Self::Install { card, .. } | Self::Uninstall { card, .. } => {
                Some(*card)
            }
            Self::Progress { percent, .. } => Some(*percent),
        }
    }
}

impl Tip {
    /// Above `anchor`, or below it where there is no room.
    pub fn new(anchor: Rect, text: &str, is_path: bool, fonts: &Fonts) -> Result<Self> {
        const EDGE: f32 = 8.0;
        const GAP: f32 = 6.0;
        const PADDING: (f32, f32) = (10.0, 6.0);
        let style = Style {
            foreign: is_path,
            ..TIP
        };
        let most = WIDTH - (EDGE + PADDING.0) * 2.0;
        let mut lines = fonts.text(text, style, None, Align::Left)?;
        if lines.width > most {
            lines = fonts.text(text, style, Some(most), Align::Left)?;
        }
        let (width, height) = (
            lines.width.ceil() + PADDING.0 * 2.0,
            lines.height + PADDING.1 * 2.0,
        );
        let x = anchor.center().0 - width / 2.0;
        let above = anchor.y - GAP - height;
        let rect = Rect::new(
            x.clamp(EDGE, (WIDTH - EDGE - width).max(EDGE)),
            if above >= EDGE {
                above
            } else {
                anchor.bottom() + GAP
            },
            width,
            height,
        );
        Ok(Self {
            text: Placed {
                rect: Rect::new(
                    rect.x + PADDING.0,
                    rect.y + PADDING.1,
                    lines.width,
                    lines.height,
                ),
                text: lines,
            },
            rect,
        })
    }
}

/// In the middle of the first row of a card.
fn in_row(card: Rect, x: f32, text: &Text) -> Rect {
    Rect::new(
        x,
        card.y + (ROW - text.height) / 2.0,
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

/// A link to a page is smaller than one that does something here.
pub fn link_style(footer: &super::model::Footer) -> Style {
    if footer.has_icon() { NOTE } else { CAPTION }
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

    fn taken_by(placed: &Placed) -> Rect {
        let (rect, text) = (placed.rect, &placed.text);
        Rect::new(rect.x, rect.y, text.width, text.height)
    }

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
        let taken = taken_by;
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
                    shortcut_switch,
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
                assert!(width(label, SMALL_NAME) + 20.0 <= change.w, "{name}");
                let name_end = shortcut_name.rect.x + width(shortcut, NAME);
                assert!(name_end + 8.0 <= shortcut_switch.x, "{name}");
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
                assert_eq!(title.text.lines, 1, "{name}");
                inside(taken(text), *card, "explanation");
                assert!(taken(title).bottom() <= text.rect.y + 0.5, "{name}");
            }
            (Block::Path { card, text }, _) => {
                inside(*card, page, "card");
                inside(taken(text), *card, "path");
            }
            _ => {}
        }
        let end = match &layout.footer {
            Some(footer) => {
                inside(footer.link, page, "footer");
                let shown = view.footer.as_ref().unwrap();
                let style = link_style(shown);
                let link = fonts.text(&shown.link.text, style, None, Align::Left);
                let right = footer.start + link.unwrap().width;
                let first = footer.icon.map_or(footer.start, |icon| icon.x);
                let mut left = first;
                if let Some(note) = &footer.note {
                    left = note.rect.x;
                    assert!((first - note.rect.right() - 16.0).abs() < 0.5, "{name}");
                }
                assert!(((left + right) / 2.0 - WIDTH / 2.0).abs() < 0.5, "{name}");
                let end = footer.start + width(&shown.link, style);
                assert!(footer.link.x < first && end < footer.link.right(), "{name}");
                footer.link.y
            }
            None => HEIGHT - 16.0,
        };
        // The buttons belong to what is above them, and nothing lies over anything else.
        let text = Some(layout.text.rect);
        let notice = layout.notice.as_ref().map(|notice| notice.rect);
        let blocks = [
            text,
            notice,
            layout.middle.rect(),
            layout.buttons.first().copied(),
        ];
        let blocks: Vec<_> = blocks.into_iter().flatten().collect();
        for pair in blocks.windows(2) {
            let gap = pair[1].y - pair[0].bottom();
            assert!((12.0..=40.0).contains(&gap), "{name}: {gap}");
        }
        // About as much room above the page as below it.
        let last = layout.footer.as_ref().map(|footer| footer.link);
        let last = last.or(blocks.last().copied()).unwrap();
        let (above, below) = (layout.folder.y - TITLE_BAR, HEIGHT - last.bottom());
        assert!(above >= 24.0 && below >= 16.0, "{name}: {above} {below}");
        assert!((above - below).abs() <= 60.0, "{name}: {above} {below}");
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
                    program: Some(long.clone()),
                },
            ] {
                failed.screen = Screen::Failed(problem);
                check("long name", &failed, &fonts);
            }
            failed.screen = Screen::NotOpened {
                code: "0x80070005".to_owned(),
            };
            check("not opened", &failed, &fonts);

            // The state of the installation is damaged while the application runs.
            let mut both = model("install", language).unwrap();
            both.start.as_mut().unwrap().running = true;
            check("install-running", &both, &fonts);

            // Nothing moves from the work to its end.
            let top = |name| {
                let view = model(name, language).unwrap().view();
                Layout::new(&view, &fonts).unwrap().folder.y
            };
            for name in [
                "installed",
                "webview",
                "canceling",
                "updated",
                "uninstalled",
                "disk-full",
                "update",
            ] {
                assert_eq!(top(name), top("files"), "{name}");
            }

            // What is cut off can be read in full.
            let view = model("install-long-path", language).unwrap().view();
            let layout = Layout::new(&view, &fonts).unwrap();
            let (anchor, path) = layout.shortened.unwrap();
            let Middle::Install { folder, .. } = &view.middle else {
                panic!();
            };
            assert_eq!(path, *folder);
            for text in [path.clone(), path.repeat(4)] {
                let tip = Tip::new(anchor, &text, true, &fonts).unwrap();
                let window = Rect::new(0.0, 0.0, WIDTH, HEIGHT);
                for (inner, outer) in [(taken_by(&tip.text), tip.rect), (tip.rect, window)] {
                    assert!(inner.x >= outer.x && inner.right() <= outer.right() + 0.5);
                    assert!(inner.y >= outer.y && inner.bottom() <= outer.bottom() + 0.5);
                }
                assert!(tip.rect.bottom() <= anchor.y);
            }
        }
    }
}
