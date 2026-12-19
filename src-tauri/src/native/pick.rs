//! Which desktop paints: this one when it can show everything the user has set up, else the WebView2
//! page. Picked once, at start. A change that needs the other one starts the app again, and a crash of this
//! one brings the page back (the watchdog, desktop_window.rs).

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::OnceLock;
use std::time::Duration;

use serde_json::{json, Value};

use super::types::*;
use super::settings;
use crate::{desktop_window, store, util};

/// After this many crashes of one version the page stays, until the next version or until the user
/// turns the setting on again.
const MAX_CRASHES: u64 = 2;

/// What this desktop can't show (`lowRamWhy` in i18n.ts says it to the user): Windows' own wallpaper, blurred,
/// while a live wallpaper app draws over it. Only Windows can blur that, and only behind a page.
fn blocker(s: &Settings, live: bool) -> Option<&'static str> {
    let blurred = |w: &WallpaperSpec| w.source == WallpaperSource::Windows && w.blur > 0.0;
    let w = &s.wallpaper;
    let any = blurred(&w.spec) || w.per_page.values().any(blurred) || (w.day_night.enabled && blurred(&w.day_night.night));
    (live && any).then_some("wallpaper")
}

/// "on", "off", "crashed" or what is in the way.
fn state(raw: &Value, crashes: u64, live: bool) -> &'static str {
    let s = settings::normalize_settings(raw);
    if !s.performance.low_ram {
        "off"
    } else if crashes >= MAX_CRASHES {
        "crashed"
    } else {
        blocker(&s, live).unwrap_or("on")
    }
}

fn state_now() -> &'static str {
    state(&store::settings(), crashes(), desktop_window::live_wallpaper())
}

/// `state_now` at the start. At sign-in a live wallpaper app may only draw a moment after we are there; when the
/// page was needed for one the last time, it gets that moment (else every sign-in would change desktops).
fn state_at_start() -> &'static str {
    let mark = store::app_dir().join("live-wallpaper");
    let blurred = state(&store::settings(), crashes(), true) == "wallpaper";
    let mut live = desktop_window::live_wallpaper();
    if blurred && !live && arg("--autostart") && mark.exists() {
        let until = std::time::Instant::now() + Duration::from_secs(5);
        while !live && std::time::Instant::now() < until {
            std::thread::sleep(Duration::from_millis(50));
            live = desktop_window::live_wallpaper();
        }
    }
    if blurred && live {
        let _ = std::fs::write(mark, "");
    } else if mark.exists() {
        let _ = std::fs::remove_file(mark);
    }
    state(&store::settings(), crashes(), live)
}

/// What Settings shows: like `state`, and "restart" when only a new start is missing.
pub fn status() -> &'static str {
    match state_now() {
        "on" if !enabled() => "restart",
        s => s,
    }
}

fn arg(name: &str) -> bool {
    std::env::args().any(|a| a == name)
}

/// This process paints the desktop itself. `--native` and `--web` decide it by hand; dev builds use the
/// page unless told otherwise.
pub fn enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| arg("--native") || !cfg!(any(test, debug_assertions)) && !arg("--web") && state_at_start() == "on")
}

// ---------------------------------------------------------------- changing over

fn low_ram(raw: &Value) -> bool {
    settings::normalize_settings(raw).performance.low_ram
}

/// The state on disk changed (`before` = the settings until now): start again if the other desktop is
/// wanted now. The page only goes when the user turns the setting on, not in the middle of something.
pub fn saved(before: &Value) {
    if cfg!(any(test, debug_assertions)) {
        return;
    }
    if enabled() {
        if !arg("--native") && state_now() != "on" {
            change_over();
        }
    } else if !low_ram(before) && low_ram(&store::settings()) {
        let _ = std::fs::remove_file(crash_file());
        if state_now() == "on" {
            change_over();
        }
    }
}

/// Starts the app again with the other desktop.
fn change_over() {
    static ONCE: AtomicBool = AtomicBool::new(false);
    if ONCE.swap(true, Ordering::SeqCst) {
        return;
    }
    std::thread::spawn(move || {
        // what was just changed is saved a moment later
        std::thread::sleep(Duration::from_millis(900));
        let Some(app) = util::app() else { return };
        let mut args = Vec::new();
        if tauri::Manager::get_webview_window(app, "settings").is_some() {
            args.push("--settings".to_string());
        }
        desktop_window::start_again(app, &args);
    });
}

// ---------------------------------------------------------------- crashes

fn crash_file() -> PathBuf {
    store::app_dir().join("native-crashes.json")
}

fn crashes_in(text: &str, version: &str) -> u64 {
    let v: Value = serde_json::from_str(text).unwrap_or(Value::Null);
    v["count"].as_u64().filter(|_| v["version"] == version).unwrap_or(0)
}

fn crashes() -> u64 {
    std::fs::read_to_string(crash_file()).map_or(0, |t| crashes_in(&t, env!("CARGO_PKG_VERSION")))
}

pub fn count_crash() {
    let v = json!({ "version": env!("CARGO_PKG_VERSION"), "count": crashes() + 1 });
    let _ = std::fs::write(crash_file(), v.to_string());
}

/// Exit codes of a process that broke, not of one that was ended (Task Manager, signing out).
pub fn is_crash(code: u32) -> bool {
    // a Rust panic, breakpoint, access violation, illegal instruction, division by zero, stack overflow,
    // heap corruption, abort, C++ exception
    matches!(code, 101 | 0x8000_0003 | 0xC000_0005 | 0xC000_001D | 0xC000_0094 | 0xC000_00FD | 0xC000_0374 | 0xC000_0409 | 0xE06D_7363)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_blur_over_a_live_wallpaper_needs_the_page() {
        let blurred = json!({ "wallpaper": { "blur": 4 } });
        for s in [
            Value::Null,
            json!({ "icons": { "shape": "circle", "pack": { "name": "P", "map": { "a": "a.png" } } } }),
            json!({ "wallpaper": { "source": "color", "blur": 4, "dim": 0.2, "accentFromWallpaper": true } }),
        ] {
            assert_eq!((state(&s, 0, false), state(&s, 0, true)), ("on", "on"), "{s}");
        }
        let night = json!({ "wallpaper": { "dayNight": { "enabled": true, "night": { "source": "windows", "blur": 4 } } } });
        let page = json!({ "wallpaper": { "perPage": { "M1|0": { "source": "windows", "blur": 4 } } } });
        for s in [blurred, night, page] {
            assert_eq!((state(&s, 0, false), state(&s, 0, true)), ("on", "wallpaper"), "{s}");
        }
    }

    #[test]
    fn the_setting_and_two_crashes_turn_it_off() {
        let off = json!({ "performance": { "lowRam": false } });
        assert_eq!(state(&off, 0, false), "off");
        assert!(!low_ram(&off) && low_ram(&Value::Null));
        assert_eq!(state(&Value::Null, 1, false), "on");
        assert_eq!(state(&Value::Null, 2, false), "crashed");
    }

    #[test]
    fn crashes_count_for_one_version() {
        assert_eq!(crashes_in(r#"{"version":"1.0.0","count":2}"#, "1.0.0"), 2);
        assert_eq!(crashes_in(r#"{"version":"1.0.0","count":2}"#, "1.0.1"), 0);
        assert_eq!(crashes_in("broken", "1.0.0"), 0);
    }

    #[test]
    fn being_ended_is_no_crash() {
        assert!(is_crash(0xC000_0005) && is_crash(0xC000_0409) && is_crash(101));
        // a normal end, Task Manager, signing out, Ctrl+C
        for code in [0, 1, 0x4001_0004, 0xC000_013A] {
            assert!(!is_crash(code), "{code:x}");
        }
    }
}
