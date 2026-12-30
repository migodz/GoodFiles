//! What the window shows now, on its way from one page to the next.

use super::animation::{Ease, Moving, in_out};
use super::canvas::Rect;
use super::controls::{PARTS, Part, Shown};
use super::environment;
use super::layout::{Block, Layout};
use super::model::{Action, FolderPose, Middle, Model, View};
use super::scene::{Moment, Spot};
use super::theme::{Theme, motion};
use super::work::Progress;
use std::sync::Arc;
use windows::Win32::Foundation::RECT;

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
            || [self.entered, self.lift, self.progress]
                .iter()
                .chain(&self.sheets)
                .chain(self.hover.iter().map(|(_, visible)| visible))
                .any(|value| value.moves(now))
    }

    pub fn moment(&self, now: f64, focus: Option<Action>) -> Moment {
        Moment {
            entered: self.entered.at(now),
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
            can_close: !(self.model.is_busy() && self.model.uninstalls()),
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
        let turned = view.title != self.view.title;
        let progress = progress_of(&view);
        let FolderPose { lift, sheets } = view.folder;
        self.lift = self.lift.to(lift, now, motion::SLOW, Ease::Out);
        for (sheet, to) in self.sheets.iter_mut().zip(sheets) {
            *sheet = sheet.to(to, now, motion::SLOW, Ease::Out);
        }
        if turned {
            self.turned = now;
            self.entered = Moving::between(0.0, 1.0, now, motion::SLOW, Ease::Out);
            self.progress = Moving::at_rest(0.0);
            self.pressed = None;
            self.hover
                .retain(|(spot, _)| !matches!(spot, Spot::Control(_)));
        }
        // A new step begins at its left end.
        self.progress = if progress < self.progress.at(now) {
            Moving::at_rest(progress)
        } else {
            self.progress
                .to(progress, now, motion::NORMAL, Ease::Linear)
        };
        self.view = view;
        self.layout = layout;
        self.start_pulse(now);
        if self.still {
            self.entered = Moving::at_rest(1.0);
            self.lift = Moving::at_rest(lift);
            self.sheets = sheets.map(Moving::at_rest);
            self.progress = Moving::at_rest(progress);
        }
        turned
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
                (_, Action::License) => (&view.license.as_ref()?.marked, false),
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
            (Part::Notice, ..) => {
                let notice = layout.notice.as_ref()?;
                Some(text(notice.rect, view.notice.as_ref()?))
            }
            (Part::Folder, Block::Install { folder, .. }, Middle::Install { folder_name, .. }) => {
                Some(text(folder.rect, folder_name))
            }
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
