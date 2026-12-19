//! Which desktop paints: this one when it can show everything the user has set up, else the WebView2
//! page. Picked once, at start. A change that needs the other one starts the app again, and a crash of this
//! one brings the page back (the watchdog, desktop_window.rs).

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::OnceLock;
use std::time::Duration;

use serde_json::{json, Value};

use super::types::*;
use super::{model, settings};
use crate::{desktop_window, store, util};

/// After this many crashes of one version the page stays, until the next version or until the user
/// turns the setting on again.
const MAX_CRASHES: u64 = 2;

/// What this desktop can't show yet (`lowRamWhy` in i18n.ts says it to the user).
fn blocker(l: &Layout, s: &Settings) -> Option<&'static str> {
    let special = |f: &VirtualFolder| f.kind.is_some_and(|k| k != GroupKind::Group) || f.display.is_some_and(|d| d != GroupDisplay::Panel);
    let own = |w: &WallpaperSpec| w.source != WallpaperSource::Windows || w.blur > 0.0 || w.dim > 0.0;
    let w = &s.wallpaper;
    if l.folders.values().any(special) {
        Some("groups")
    } else if !l.headings.is_empty() {
        Some("headings")
    } else if s.icons.pack.is_some() {
        Some("pack")
    } else if own(&w.spec) || w.per_page.values().any(own) || (w.day_night.enabled && own(&w.day_night.night)) {
        Some("wallpaper")
    } else if w.accent_from_wallpaper {
        Some("accent")
    } else {
        None
    }
}

/// "on", "off", "crashed" or what is in the way.
fn state(layout: &Value, raw: &Value, crashes: u64) -> &'static str {
    let s = settings::normalize_settings(raw);
    if !s.performance.low_ram {
        "off"
    } else if crashes >= MAX_CRASHES {
        "crashed"
    } else {
        blocker(&model::normalize_layout(layout, ""), &s).unwrap_or("on")
    }
}

fn state_now() -> &'static str {
    let st = store::load_state();
    state(&st.layout, &st.settings, crashes())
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
    *ON.get_or_init(|| arg("--native") || !cfg!(any(test, debug_assertions)) && !arg("--web") && state_now() == "on")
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
            change_over(None);
        }
    } else if !low_ram(before) && low_ram(&store::settings()) {
        let _ = std::fs::remove_file(crash_file());
        if state_now() == "on" {
            change_over(None);
        }
    }
}

/// Starts the app again with the other desktop. `then` is a menu action ({id, cell}) only the page knows:
/// it runs there once it is up.
pub fn change_over(then: Option<Value>) {
    static ONCE: AtomicBool = AtomicBool::new(false);
    if ONCE.swap(true, Ordering::SeqCst) {
        return;
    }
    std::thread::spawn(move || {
        // what was just changed is saved a moment later
        std::thread::sleep(Duration::from_millis(900));
        let Some(app) = util::app() else { return };
        let mut args = Vec::new();
        if let Some(a) = then {
            args.extend(["--web".to_string(), "--then".to_string(), a.to_string()]);
        }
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

    fn with(layout: Value, settings: Value) -> &'static str {
        state(&layout, &settings, 0)
    }

    fn group(extra: Value) -> Value {
        let mut g = json!({ "id": "v:1", "name": "G", "color": null, "children": ["a.txt", "b.txt"] });
        g.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
        json!({ "version": 1, "folders": { "v:1": g }, "placements": { "v:1": { "m": "M1", "p": 0, "c": 0, "r": 0 } } })
    }

    #[test]
    fn a_fresh_install_and_plain_groups_need_no_page() {
        assert_eq!(with(Value::Null, Value::Null), "on");
        assert_eq!(with(group(json!({})), json!({ "icons": { "shape": "circle" }, "theme": "dark" })), "on");
        assert_eq!(with(group(json!({ "kind": "group", "display": "panel" })), Value::Null), "on");
    }

    #[test]
    fn what_this_desktop_cannot_show_keeps_the_page() {
        for g in [json!({ "display": "fence" }), json!({ "display": "stack" }), json!({ "display": "tabs" }), json!({ "kind": "frequent" })] {
            assert_eq!(with(group(g.clone()), Value::Null), "groups", "{g}");
        }
        for (s, why) in [
            (json!({ "icons": { "pack": { "name": "P", "map": { "a": "a.png" } } } }), "pack"),
            (json!({ "wallpaper": { "source": "color" } }), "wallpaper"),
            (json!({ "wallpaper": { "blur": 4 } }), "wallpaper"),
            (json!({ "wallpaper": { "dim": 0.2 } }), "wallpaper"),
            (json!({ "wallpaper": { "perPage": { "M1|0": { "source": "gradient" } } } }), "wallpaper"),
            (json!({ "wallpaper": { "dayNight": { "enabled": true } } }), "wallpaper"),
            (json!({ "wallpaper": { "accentFromWallpaper": true } }), "accent"),
        ] {
            assert_eq!(with(Value::Null, s.clone()), why, "{s}");
        }
        let mut headed = model::empty_layout();
        let h = json!({ "id": "h:1", "text": "H", "style": "title", "align": "left" });
        headed.headings.insert("h:1".into(), serde_json::from_value(h).unwrap());
        assert_eq!(blocker(&headed, &settings::default_settings()), Some("headings"));
    }

    #[test]
    fn the_setting_and_two_crashes_turn_it_off() {
        let off = json!({ "performance": { "lowRam": false } });
        assert_eq!(with(Value::Null, off.clone()), "off");
        assert!(!low_ram(&off) && low_ram(&Value::Null));
        assert_eq!(state(&Value::Null, &Value::Null, 1), "on");
        assert_eq!(state(&Value::Null, &Value::Null, 2), "crashed");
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
