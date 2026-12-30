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

#[cfg(debug_assertions)]
pub mod simulate;

mod animation;

#[cfg(windows)]
mod canvas;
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
#[cfg(windows)]
mod pixels;
#[cfg(all(windows, debug_assertions))]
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
