//! The window that installs, updates, repairs and removes the application. It draws itself
//! with Direct2D, because the computer may not have WebView2 yet, and it knows nothing about
//! installing: `work::Work` does that.
//!
//! `model` decides what is on the window, `layout` where, `scene` how it looks, and `window`
//! connects all of it with Windows.

pub mod arguments;
mod messages;
mod model;
pub mod silent;
mod theme;
pub mod work;

#[cfg(any(debug_assertions, feature = "simulate"))]
pub mod simulate;

mod animation;

#[cfg(windows)]
mod canvas;
#[cfg(windows)]
mod clipboard;
#[cfg(windows)]
mod controls;
#[cfg(windows)]
mod environment;
#[cfg(windows)]
mod folder;
#[cfg(windows)]
mod icon;
#[cfg(windows)]
mod layout;
#[cfg(windows)]
mod mailbox;
#[cfg(all(windows, any(debug_assertions, feature = "simulate")))]
mod measure;
#[cfg(windows)]
mod pixels;
#[cfg(all(windows, any(debug_assertions, feature = "simulate")))]
pub mod render;
#[cfg(windows)]
mod scene;
#[cfg(windows)]
mod state;
#[cfg(windows)]
mod surface;
#[cfg(windows)]
mod text;
#[cfg(windows)]
mod window;

#[cfg(windows)]
pub use window::run;

/// For `--measure`: `step` of the start is over, on any thread.
#[cfg(windows)]
#[cfg_attr(
    not(any(debug_assertions, feature = "simulate")),
    expect(unused_variables, reason = "nothing measures")
)]
pub fn reached(step: &'static str) {
    #[cfg(any(debug_assertions, feature = "simulate"))]
    measure::reached(step);
}
