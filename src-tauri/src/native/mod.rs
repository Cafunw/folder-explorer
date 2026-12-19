//! The desktop without a browser engine: one layered window painted with GDI. `pick` chooses it over the
//! WebView2 page when it can show everything the user has set up. Settings and search stay web pages and
//! only run while they are open.
//!
//! * `types`, `settings`, `grid`, `model`, `blocks`, `smart`, `kinds`, `visual`, `shortcuts`, `input`: the rules, ported from `src/`, without any Windows calls
//! * `paint`, `text`, `scene`, `card`: pixels; `anim`, `fx`, `live`: what moves; `sound`: clicks and chimes
//! * `content`: what each kind of group shows; `fence`: fences and headings; `bars`, `fan`: tabs and stacks
//! * `wall`, `decode`: the desktop's own wallpaper and image files; `glyphs`: little line icons
//! * `edit`: wiggling icons; `sizes`: the line under a label; `outside`: files from other apps
//! * `assets`: icon pictures; `desk`, `drag`, `panel`, `history`, `actions`: state and what the user does
//! * `window`, `layers`: the HWNDs; `trim`: memory; `pick`: this desktop or the page

mod actions;
mod anim;
mod assets;
mod bars;
pub mod blocks;
mod card;
mod content;
mod decode;
mod desk;
#[cfg(test)]
mod desk_tests;
mod drag;
mod edit;
mod fan;
mod fence;
mod fx;
mod glyphs;
pub mod grid;
mod history;
pub mod input;
pub mod kinds;
#[cfg(test)]
mod kinds_tests;
mod layers;
mod live;
pub mod model;
mod outside;
mod paint;
mod panel;
pub mod pick;
mod scene;
pub mod settings;
pub mod shortcuts;
mod sizes;
pub mod smart;
mod sound;
mod text;
mod trim;
pub mod types;
pub mod visual;
mod wall;
mod window;

pub use crate::env::{Environment, MonitorInfo};
#[cfg(test)]
pub use crate::env::{Point, Rect};
pub use crate::items::DesktopItem;

use windows::Win32::UI::WindowsAndMessaging::WM_APP;

/// Pictures arrived (assets.rs).
pub const WM_FE_ICONS: u32 = WM_APP + 0x40;
/// A closure for the desktop waits in the window's queue (window.rs).
pub const WM_FE_CALL: u32 = WM_APP + 0x41;
/// The screen was refreshed: the next frame of what moves (window.rs).
pub const WM_FE_FRAME: u32 = WM_APP + 0x42;

pub use pick::enabled;
pub use window::{create, save_now, shot, start};
