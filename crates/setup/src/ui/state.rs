//! What the window shows now, on its way from one page to the next.

use super::animation::{Ease, Moving, in_out};
use super::canvas::Rect;
use super::controls::{PARTS, Part, Shown};
use super::environment;
use super::layout::{Block, Layout, Tip};
use super::model::{Action, FolderPose, Middle, Model, View};
use super::scene::{Moment, Spot, switch_of};
use super::theme::{Theme, motion};
use super::work::Progress;
use std::sync::Arc;
use windows::Win32::Foundation::RECT;

/// What the person points at or has the focus on, and a text explains.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Hint {
    /// The path that is cut off.
    Path,
    /// The button that cannot close the window now.
    Close,
}

/// The page before, while it fades out.
pub struct Leaving {
    pub view: View,
    pub layout: Layout,
    visible: Moving,
    progress: f32,
}

/// How one page follows another: the old one is nearly gone before the new one shows, because
/// their titles are in the same place. The folder moves all the time and holds them together.
mod turn {
    use super::motion;

    /// Of the page before, evenly.
    pub const LEAVE: f64 = 80.0;
    /// Until the new page begins to show.
    pub const WAIT: f64 = 50.0;
    pub const ENTER: f64 = motion::NORMAL;
}

/// From where a page rises that tells how the work has ended.
const RISE: f32 = 6.0;

pub struct State {
    pub model: Model,
    pub view: View,
    pub layout: Layout,
    pub theme: Theme,
    pub scale: f32,
    pub still: bool,
    /// When the last page came.
    pub turned: f64,
    pub entered: Moving,
    pub leaving: Option<Leaving>,
    /// Of the folder, with which the page moves.
    pub top: Moving,
    pub rise: Moving,
    /// How visible the folder is.
    pub folder: Moving,
    pub switch: Moving,
    /// What explains itself now, and what will if the pointer stays there.
    pub tip: Option<(Hint, Tip, Moving)>,
    pub pointed: Option<Hint>,
    pub lift: Moving,
    pub sheets: [Moving; 3],
    pub progress: Moving,
    /// Since when the progress is not known.
    pub pulse: Option<f64>,
    pub hover: Vec<(Spot, Moving)>,
    pub pressed: Option<Spot>,
    /// The person uses the keyboard, so the focus shows.
    pub keyboard: bool,
    pub keys: bool,
    pub running: Option<Arc<Progress>>,
    /// Closes the window once the work has stopped.
    pub closing: bool,
    /// Pictures drawn so far.
    #[cfg(test)]
    pub drawn: usize,
}

impl State {
    pub fn new(model: Model, view: View, layout: Layout, theme: Option<Theme>) -> Self {
        let mut this = Self {
            theme: theme.unwrap_or_else(environment::theme),
            scale: 1.0,
            still: environment::reduces_motion(),
            turned: f64::NEG_INFINITY,
            entered: Moving::at_rest(1.0),
            leaving: None,
            top: Moving::at_rest(layout.folder.y),
            rise: Moving::at_rest(0.0),
            folder: Moving::at_rest(0.0),
            switch: Moving::at_rest(switch_of(&view)),
            tip: None,
            pointed: None,
            lift: Moving::at_rest(view.folder.lift),
            sheets: view.folder.sheets.map(Moving::at_rest),
            progress: Moving::at_rest(progress_of(&view)),
            pulse: None,
            hover: Vec::new(),
            pressed: None,
            keyboard: false,
            keys: environment::always_shows_keys(),
            running: None,
            closing: false,
            #[cfg(test)]
            drawn: 0,
            model,
            view,
            layout,
        };
        this.start_pulse(0.0);
        this
    }

    pub fn moves(&self, now: f64) -> bool {
        self.pulse.is_some()
            || [
                self.entered,
                self.top,
                self.rise,
                self.folder,
                self.switch,
                self.lift,
                self.progress,
            ]
            .iter()
            .chain(&self.sheets)
            .chain(self.hover.iter().map(|(_, visible)| visible))
            .chain(self.leaving.iter().map(|page| &page.visible))
            .chain(self.tip.iter().map(|(.., visible)| visible))
            .any(|value| value.moves(now))
    }

    pub fn moment(&self, now: f64, focus: Option<Action>) -> Moment {
        Moment {
            entered: self.entered.at(now),
            top: self.top.at(now),
            rise: self.rise.at(now),
            folder: self.folder.at(now),
            switch: self.switch.at(now),
            tip: self
                .tip
                .as_ref()
                .map_or(0.0, |(.., visible)| visible.at(now)),
            pose: FolderPose {
                lift: self.lift.at(now),
                sheets: self.sheets.map(|sheet| sheet.at(now)),
            },
            progress: self.progress.at(now),
            pulse: self
                .pulse
                .map(|start| in_out(((now - start) / motion::PULSE).fract()) as f32),
            hover: self
                .hover
                .iter()
                .map(|(spot, visible)| (*spot, visible.at(now)))
                .collect(),
            pressed: self.pressed,
            focus: focus.filter(|_| self.keyboard),
            keys: self.keys,
            can_close: self.can_close(),
        }
    }

    pub fn can_close(&self) -> bool {
        !(self.model.is_busy() && self.model.uninstalls())
    }

    /// The page before, on its way out: it moves along with the new one.
    pub fn leaving(&self, now: f64) -> Option<(&Leaving, Moment)> {
        let page = self.leaving.as_ref()?;
        let entered = page.visible.at(now);
        (entered > 0.0).then(|| {
            let moment = Moment {
                entered,
                top: self.top.at(now),
                progress: page.progress,
                keys: self.keys,
                ..Moment::of(&page.view, &page.layout)
            };
            (page, moment)
        })
    }

    /// The folder is painted, and there is a page that it belongs to.
    pub fn show_folder(&mut self, now: f64) {
        self.folder = match self.still {
            true => Moving::at_rest(1.0),
            false => self.folder.to(1.0, now, motion::SLOW, Ease::Out),
        };
    }

    /// Everything at its end, as when the window appears.
    pub fn rest(&mut self) {
        self.entered = Moving::at_rest(1.0);
        self.leaving = None;
        self.folder = Moving::at_rest(self.folder.end());
        self.top = Moving::at_rest(self.layout.folder.y);
        self.rise = Moving::at_rest(0.0);
        self.switch = Moving::at_rest(switch_of(&self.view));
        self.lift = Moving::at_rest(self.view.folder.lift);
        self.sheets = self.view.folder.sheets.map(Moving::at_rest);
        self.progress = Moving::at_rest(progress_of(&self.view));
        if let Some((.., visible)) = &mut self.tip {
            *visible = Moving::at_rest(1.0);
        }
    }

    /// Whether anything changed.
    pub fn hover(&mut self, spot: Spot, over: bool, now: f64) -> bool {
        let known = self.hover.iter_mut().find(|(at, _)| *at == spot);
        let full = Moving::at_rest(1.0);
        match known {
            Some((_, visible)) => {
                let next = match over {
                    true => full,
                    false if self.still => Moving::at_rest(0.0),
                    false => visible.to(0.0, now, motion::FAST, Ease::Out),
                };
                std::mem::replace(visible, next) != next
            }
            None if over => {
                self.hover.push((spot, full));
                true
            }
            None => false,
        }
    }

    /// Goes to a new view, and tells whether it is another page.
    pub fn show(&mut self, view: View, layout: Layout, now: f64) -> bool {
        let works = |view: &View| matches!(view.middle, Middle::Progress { .. });
        let turned = view.title != self.view.title && !(works(&view) && works(&self.view));
        let progress = progress_of(&view);
        let FolderPose { lift, sheets } = view.folder;
        self.lift = self.lift.to(lift, now, motion::SLOW, Ease::Out);
        for (sheet, to) in self.sheets.iter_mut().zip(sheets) {
            *sheet = sheet.to(to, now, motion::SLOW, Ease::Out);
        }
        self.top = self.top.to(layout.folder.y, now, motion::SLOW, Ease::Out);
        let switch = switch_of(&view);
        let before = std::mem::replace(&mut self.view, view);
        let layout = std::mem::replace(&mut self.layout, layout);
        if turned {
            self.turned = now;
            self.leaving = Some(Leaving {
                visible: Moving::between(self.entered.at(now), 0.0, now, turn::LEAVE, Ease::Linear),
                progress: self.progress.at(now),
                view: before,
                layout,
            });
            let enters = now + turn::WAIT;
            self.entered = Moving::between(0.0, 1.0, enters, turn::ENTER, Ease::Out);
            let from = self.view.badge.map_or(0.0, |_| RISE);
            self.rise = Moving::between(from, 0.0, enters, turn::ENTER, Ease::Out);
            if self.folder.end() == 0.0 {
                // Not there yet, so it does not come from anywhere.
                self.top = Moving::at_rest(self.layout.folder.y);
                self.sheets = sheets.map(Moving::at_rest);
            }
            self.progress = Moving::at_rest(0.0);
            self.switch = Moving::at_rest(switch);
            self.pressed = None;
            self.tip = None;
            self.pointed = None;
            self.hover
                .retain(|(spot, _)| !matches!(spot, Spot::Control(_)));
        }
        if matches!(self.tip, Some((Hint::Path, ..))) {
            // Its path may be another one now.
            self.tip = None;
        }
        self.switch = self.switch.to(switch, now, motion::FAST, Ease::Out);
        // A new step begins at its left end.
        self.progress = if progress < self.progress.at(now) {
            Moving::at_rest(progress)
        } else {
            self.progress
                .to(progress, now, motion::NORMAL, Ease::Linear)
        };
        self.start_pulse(now);
        if self.still {
            self.rest();
        }
        turned
    }

    /// Shows an explanation, or takes it away at once.
    pub fn explain(&mut self, tip: Option<(Hint, Tip)>, now: f64) {
        self.tip = tip.map(|(hint, tip)| {
            let visible = match self.still {
                true => Moving::at_rest(1.0),
                false => Moving::between(0.0, 1.0, now, motion::FAST, Ease::Out),
            };
            (hint, tip, visible)
        });
    }

    fn start_pulse(&mut self, now: f64) {
        let unknown = matches!(self.view.middle, Middle::Progress { done: None, .. });
        self.pulse = (unknown && !self.still).then(|| self.pulse.unwrap_or(now));
    }

    /// What every control in `PARTS` shows.
    pub fn shown(&self) -> Vec<Option<Shown>> {
        let (view, layout) = (&self.view, &self.layout);
        let places = layout.controls(view);
        let text = |rect: Rect, name: &str| {
            let pixel = |length: f32| (length * self.scale).round() as i32;
            Shown {
                place: RECT {
                    left: pixel(rect.x),
                    top: pixel(rect.y),
                    right: pixel(rect.right()),
                    bottom: pixel(rect.bottom()),
                },
                name: name.to_owned(),
                enabled: true,
                checked: false,
                percent: 0,
            }
        };
        let control = |action: Action| {
            let (_, place) = places.iter().find(|(at, _)| *at == action)?;
            let button = view.buttons.iter().find(|button| button.action == action);
            let (name, checked) = match (&view.middle, action) {
                (
                    Middle::Install {
                        shortcut,
                        shortcut_on,
                        ..
                    },
                    Action::DesktopShortcut,
                ) => (&shortcut.marked, *shortcut_on),
                (Middle::Uninstall { data, on, .. }, Action::DeleteData) => (&data.marked, *on),
                (Middle::Install { change_name, .. }, Action::ChangeFolder) => (change_name, false),
                (_, Action::License | Action::CopyDetails) => {
                    (&view.footer.as_ref()?.link.marked, false)
                }
                _ => (&button?.label.marked, false),
            };
            Some(Shown {
                enabled: button.is_none_or(|button| button.enabled),
                checked,
                ..text(*place, name)
            })
        };
        let of = |part: &Part| match (part, &layout.middle, &view.middle) {
            (Part::Title, ..) => Some(text(layout.title.rect, &view.title)),
            (Part::Text, ..) => Some(text(layout.text.rect, &view.text)),
            (Part::Note, ..) => {
                let note = layout.footer.as_ref()?.note.as_ref()?;
                Some(text(note.rect, view.footer.as_ref()?.note.as_ref()?))
            }
            (Part::Notice, ..) => {
                let notice = layout.notice.as_ref()?;
                Some(text(notice.rect, view.notice.as_ref()?))
            }
            (Part::Folder, Block::Install { folder, .. }, Middle::Install { folder_name, .. }) => {
                Some(text(folder.rect, folder_name))
            }
            (Part::Folder, Block::Path { card, .. }, Middle::Path(path)) => Some(text(*card, path)),
            (
                Part::DataText,
                Block::Uninstall { text: place, .. },
                Middle::Uninstall { text: name, .. },
            ) => Some(text(place.rect, name)),
            (Part::Progress, Block::Progress { bar, .. }, Middle::Progress { done, .. }) => {
                Some(Shown {
                    percent: (done.unwrap_or(0.0) * 100.0) as usize,
                    ..text(*bar, "")
                })
            }
            (Part::Control(action), ..) => control(*action),
            _ => None,
        };
        PARTS.iter().map(of).collect()
    }
}

fn progress_of(view: &View) -> f32 {
    match view.middle {
        Middle::Progress { done, .. } => done.unwrap_or(0.0),
        _ => 0.0,
    }
}
