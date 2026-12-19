//! The desktop without a browser engine: one layered window painted with GDI. Started with
//! `--native`; the WebView2 desktop stays the default until this one can do everything it can.
//! Settings and search stay web pages and only run while they are open.
//!
//! * `types`, `settings`, `grid`, `model`, `blocks`, `smart`, `shortcuts`, `input`, `kinds`,
//!   `visual`: the rules, ported from `src/`, without any Windows calls
//! * `paint`, `text`, `scene`, `card`: pixels; `anim`, `fx`, `live`: what moves; `sound`: clicks and chimes
//! * `edit`: wiggling icons; `sizes`: the line under a label; `outside`: files from other apps
//! * `assets`: icon pictures; `desk`, `drag`, `panel`, `history`, `actions`: state and what the user does
//! * `window`, `layers`: the HWNDs; `trim`: memory

// The rules are ported whole (marked `dead_code`): fences, headings, packs… are not on this desktop yet.
mod actions;
mod anim;
mod assets;
#[allow(dead_code)]
pub mod blocks;
mod card;
mod desk;
#[cfg(test)]
mod desk_tests;
mod drag;
mod edit;
mod fx;
#[allow(dead_code)]
pub mod grid;
mod history;
#[allow(dead_code)]
pub mod input;
#[allow(dead_code)]
pub mod kinds;
mod layers;
mod live;
#[allow(dead_code)]
pub mod model;
mod outside;
mod paint;
mod panel;
mod scene;
#[allow(dead_code)]
pub mod settings;
#[allow(dead_code)]
pub mod shortcuts;
mod sizes;
#[allow(dead_code)]
pub mod smart;
mod sound;
mod text;
mod trim;
pub mod types;
#[allow(dead_code)]
pub mod visual;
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

/// This process paints the desktop itself.
pub fn enabled() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::args().any(|a| a == "--native"))
}

pub use window::{create, save_now, shot, start};
