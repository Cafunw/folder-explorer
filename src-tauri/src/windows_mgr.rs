//! Search & settings windows and the tray icon.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Mutex;

use serde::Serialize;
use serde_json::Value;
use tauri::menu::{CheckMenuItem, IsMenuItem, Menu, MenuItem, PredefinedMenuItem, Submenu};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::utils::config::WindowEffectsConfig;
use tauri::window::{Effect, EffectsBuilder};
use tauri::{AppHandle, Emitter, Manager, PhysicalPosition, PhysicalSize, WebviewUrl, WebviewWindowBuilder, Wry};
use windows::Win32::Foundation::POINT;
use windows::Win32::Graphics::Dwm::{DwmSetWindowAttribute, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND};
use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, MonitorFromPoint, MONITORINFO, MONITOR_DEFAULTTONEAREST};
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::WindowsAndMessaging::GetCursorPos;
use webview2_com::Microsoft::Web::WebView2::Win32::{
    ICoreWebView2Controller, ICoreWebView2_19, ICoreWebView2_3, COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL,
    COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW, COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL,
};

use crate::{desktop_window, quiet, store, util};

static PENDING_SEARCH: Mutex<Option<String>> = Mutex::new(None);
/// A menu action ({id}) this process was started for: `--new-group` (Windows' Yeni ▸ menu while the app was
/// not running).
static LAUNCH_ACTION: Mutex<Option<Value>> = Mutex::new(None);

pub struct TrayState {
    pub lock: CheckMenuItem<Wry>,
    pub win_icons: CheckMenuItem<Wry>,
    /// the other entries, retitled when the language changes
    items: Vec<MenuItem<Wry>>,
    new_menu: Submenu<Wry>,
}

/// Tray and window texts by menu id / window label, in the UI language.
fn text(id: &str) -> &'static str {
    use crate::lang::t;
    match id {
        "settings" => t("Settings", "Ayarlar", "设置"),
        "lock" => t("Lock layout", "Düzeni kilitle", "锁定布局"),
        "winicons" => t("Show Windows icons", "Windows simgelerine dön", "显示 Windows 图标"),
        "quit" => t("Quit", "Çıkış", "退出"),
        "addapp" => t("Add app…", "Uygulama ekle…", "添加应用…"),
        "new" => t("New", "Yeni", "新建"),
        "newgroup" => t("Group", "Grup", "分组"),
        "newsmart" => t("Smart group", "Akıllı grup", "智能分组"),
        "newlive" => t("Live folder", "Canlı klasör", "实时文件夹"),
        "newfrequent" => t("Most used", "En çok kullanılanlar", "最常用"),
        "newfence" => t("Fence", "Kutu", "围栏"),
        "newheading" => t("Heading", "Başlık", "标题"),
        "newdivider" => t("Divider", "Ayraç", "分隔线"),
        "editicons" => t("Edit icons", "Simgeleri düzenle", "编辑图标"),
        "search-window" => t("Folder Explorer Search", "Folder Explorer Arama", "Folder Explorer 搜索"),
        "settings-window" => t("Folder Explorer — Settings", "Folder Explorer — Ayarlar", "Folder Explorer — 设置"),
        _ => "",
    }
}

/// After a language change: the tray menu and the open windows' titles.
fn retitle(app: &AppHandle) {
    if let Some(st) = app.try_state::<TrayState>() {
        for i in &st.items {
            let _ = i.set_text(text(i.id().as_ref()));
        }
        let _ = st.lock.set_text(text("lock"));
        let _ = st.win_icons.set_text(text("winicons"));
        let _ = st.new_menu.set_text(text("new"));
    }
    for label in ["search", "settings"] {
        if let Some(w) = app.get_webview_window(label) {
            let _ = w.set_title(text(&format!("{label}-window")));
        }
    }
}

#[derive(Serialize, Clone)]
struct SearchOpen {
    initial: String,
}

#[derive(Serialize, Clone)]
struct TrayAction<'a> {
    action: &'a str,
}

fn effects(effect: Effect) -> WindowEffectsConfig {
    EffectsBuilder::new().effect(effect).build()
}

// ---------------------------------------------------------------- hidden webviews
//
// WebView2 does not notice when its window is hidden: a hidden search window kept rendering
// state and all of its memory. Hidden, a webview is told so (IsVisible = false, which also stops its
// frames and timers) and gives memory back; it is told again before it is shown.
// * search: suspended (TrySuspend) a few seconds after it was hidden;
// * desktop: suspended while every monitor is covered by a fullscreen app or the Windows icons are on.

#[derive(Clone, Copy)]
enum Rest {
    /// IsVisible false + memory target low
    Light,
    /// IsVisible false + memory target low + TrySuspend (script and timers stop too)
    Suspend,
}

static SEARCH_ACTIVE: AtomicBool = AtomicBool::new(true);
static DESKTOP_ACTIVE: AtomicBool = AtomicBool::new(true);
static SEARCH_REST_GEN: AtomicU64 = AtomicU64::new(0);
const SEARCH_SUSPEND_AFTER: std::time::Duration = std::time::Duration::from_secs(5);
/// Native desktop: how much later a hidden search is closed for good, and WebView2 with it.
const SEARCH_CLOSE_AFTER: std::time::Duration = std::time::Duration::from_secs(55);
/// A hidden search window waiting to be shown (its open number; 0 = none): the page asks for it
/// once the new query is painted (`reveal_search`), so a resumed webview never shows a blank /
/// stale acrylic frame first. Shown anyway after `SEARCH_REVEAL_FALLBACK`.
static SEARCH_REVEAL: AtomicU64 = AtomicU64::new(0);
static SEARCH_OPENS: AtomicU64 = AtomicU64::new(0);
const SEARCH_REVEAL_FALLBACK: std::time::Duration = std::time::Duration::from_millis(400);

fn active_flag(label: &str) -> &'static AtomicBool {
    match label {
        "search" => &SEARCH_ACTIVE,
        _ => &DESKTOP_ACTIVE,
    }
}

/// Tells webview `label` it is about to be shown (`active`) or was hidden. Runs on the main thread,
/// queued in order with tao's own show / hide and with events sent to the page.
fn set_webview_active(app: &AppHandle, label: &str, active: bool, rest: Rest) {
    if active_flag(label).swap(active, Ordering::SeqCst) == active {
        return;
    }
    let Some(win) = app.get_webview_window(label) else { return };
    let label = label.to_string();
    let _ = win.with_webview(move |wv| {
        // changed again before this ran: the later request wins
        if active_flag(&label).load(Ordering::SeqCst) != active {
            return;
        }
        unsafe { apply_active(&wv.controller(), active, rest) };
    });
}

/// Low whenever hidden: TrySuspend sets it too, but it may fail or be skipped, and a suspended
/// webview ignores the setter, so it is set first.
fn memory_target(active: bool) -> COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL {
    if active {
        COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL
    } else {
        COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW
    }
}

unsafe fn apply_active(c: &ICoreWebView2Controller, active: bool, rest: Rest) {
    use windows::core::{Interface, BOOL};
    // Dev builds never TrySuspend: a suspended page loses Vite's HMR websocket and on resume Vite's
    // client ("vite:ws:disconnect") reloads the whole page; hidden + low memory keeps the socket.
    let rest = if cfg!(debug_assertions) { Rest::Light } else { rest };
    let wv = c.CoreWebView2().ok();
    let v3 = wv.as_ref().and_then(|w| w.cast::<ICoreWebView2_3>().ok());
    let v19 = wv.as_ref().and_then(|w| w.cast::<ICoreWebView2_19>().ok());
    if active {
        if let Some(v3) = &v3 {
            let mut suspended = BOOL(0);
            if v3.IsSuspended(&mut suspended).is_ok() && suspended.as_bool() {
                let _ = v3.Resume();
            }
        }
        let _ = c.SetIsVisible(true);
        if let Some(v19) = &v19 {
            let _ = v19.SetMemoryUsageTargetLevel(memory_target(true));
        }
    } else {
        let _ = c.SetIsVisible(false);
        if let Some(v19) = &v19 {
            let _ = v19.SetMemoryUsageTargetLevel(memory_target(false));
        }
        match rest {
            Rest::Light => {}
            Rest::Suspend => {
                if let Some(v3) = &v3 {
                    let done = webview2_com::TrySuspendCompletedHandler::create(Box::new(|_, _| Ok(())));
                    let _ = v3.TrySuspend(&done);
                }
            }
        }
    }
}

/// The desktop webview runs unless the Windows icons are shown instead or fullscreen apps cover
/// every monitor.
pub fn sync_desktop_webview() {
    let Some(app) = util::app() else { return };
    let run = !desktop_window::windows_icons_mode() && !quiet::desktop_asleep();
    set_webview_active(app, "desktop", run, Rest::Suspend);
}

fn rest_search(app: &AppHandle) {
    set_webview_active(app, "search", false, Rest::Light);
    // Frozen only after a moment: an invoke still on its way back must reach the page first, or its
    // continuation (which may hide the window) would run when the search is shown the next time.
    let gen = SEARCH_REST_GEN.fetch_add(1, Ordering::SeqCst) + 1;
    let app = app.clone();
    std::thread::spawn(move || {
        std::thread::sleep(SEARCH_SUSPEND_AFTER);
        if SEARCH_REST_GEN.load(Ordering::SeqCst) != gen || SEARCH_ACTIVE.load(Ordering::SeqCst) {
            return;
        }
        if crate::native::enabled() {
            // nothing else needs WebView2: a search that isn't used again soon takes it along
            std::thread::sleep(SEARCH_CLOSE_AFTER);
            if SEARCH_REST_GEN.load(Ordering::SeqCst) == gen && !SEARCH_ACTIVE.load(Ordering::SeqCst) {
                if let Some(w) = app.get_webview_window("search") {
                    let _ = w.destroy();
                }
            }
            return;
        }
        if let Some(win) = app.get_webview_window("search") {
            let _ = win.with_webview(move |wv| {
                if SEARCH_REST_GEN.load(Ordering::SeqCst) == gen && !SEARCH_ACTIVE.load(Ordering::SeqCst) {
                    unsafe { apply_active(&wv.controller(), false, Rest::Suspend) };
                }
            });
        }
    });
}

fn round_corners(hwnd: isize) {
    unsafe {
        let pref = DWMWCP_ROUND;
        let _ = DwmSetWindowAttribute(
            util::hwnd_from(hwnd),
            DWMWA_WINDOW_CORNER_PREFERENCE,
            &pref as *const _ as *const _,
            std::mem::size_of_val(&pref) as u32,
        );
    }
}

/// Physical rect of the work area of the monitor under the cursor + its scale.
fn cursor_monitor() -> (i32, i32, i32, i32, f64) {
    unsafe {
        let mut pt = POINT::default();
        let _ = GetCursorPos(&mut pt);
        let hmon = MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST);
        let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
        let _ = GetMonitorInfoW(hmon, &mut mi);
        let (mut dx, mut dy) = (96u32, 96u32);
        let _ = GetDpiForMonitor(hmon, MDT_EFFECTIVE_DPI, &mut dx, &mut dy);
        let r = mi.rcWork;
        (r.left, r.top, r.right - r.left, r.bottom - r.top, dx as f64 / 96.0)
    }
}

pub fn show_search(app: &AppHandle, initial: String) -> Result<(), String> {
    *PENDING_SEARCH.lock().unwrap() = Some(initial.clone());
    let win = match app.get_webview_window("search") {
        Some(w) => w,
        None => {
            let w = WebviewWindowBuilder::new(app, "search", WebviewUrl::App("index.html?view=search".into()))
                .title(text("search-window"))
                .decorations(false)
                .transparent(true)
                .always_on_top(true)
                .skip_taskbar(true)
                .resizable(false)
                .maximizable(false)
                .minimizable(false)
                .shadow(true)
                .visible(false)
                .inner_size(680.0, 480.0)
                .effects(effects(Effect::Acrylic))
                .initialization_script("window.__FE_VIEW__ = 'search';")
                .on_page_load(|w, payload| {
                    if matches!(payload.event(), tauri::webview::PageLoadEvent::Finished) {
                        let initial = PENDING_SEARCH.lock().unwrap().clone().unwrap_or_default();
                        let _ = w.emit_to("search", "search-open", SearchOpen { initial });
                    }
                })
                .build()
                .map_err(|e| e.to_string())?;
            if let Ok(h) = w.hwnd() {
                round_corners(h.0 as isize);
            }
            w
        }
    };
    let (x, y, width, height, scale) = cursor_monitor();
    let w = (680.0 * scale).round() as i32;
    let h = (480.0 * scale).round() as i32;
    let _ = win.set_size(PhysicalSize::new(w as u32, h as u32));
    let _ = win.set_position(PhysicalPosition::new(x + (width - w) / 2, y + (height as f64 * 0.16) as i32));
    SEARCH_REST_GEN.fetch_add(1, Ordering::SeqCst);
    set_webview_active(app, "search", true, Rest::Light);
    if win.is_visible().unwrap_or(false) {
        let _ = win.set_focus();
    } else {
        let open = SEARCH_OPENS.fetch_add(1, Ordering::SeqCst) + 1;
        SEARCH_REVEAL.store(open, Ordering::SeqCst);
        let app = app.clone();
        std::thread::spawn(move || {
            std::thread::sleep(SEARCH_REVEAL_FALLBACK);
            if SEARCH_REVEAL.compare_exchange(open, 0, Ordering::SeqCst, Ordering::SeqCst).is_ok() {
                show_search_now(&app);
            }
        });
    }
    let _ = app.emit_to("search", "search-open", SearchOpen { initial });
    Ok(())
}

/// The search page painted what `show_search` asked for: show the window now.
pub fn reveal_search(app: &AppHandle) {
    if SEARCH_REVEAL.swap(0, Ordering::SeqCst) != 0 {
        show_search_now(app);
    }
}

fn show_search_now(app: &AppHandle) {
    if let Some(win) = app.get_webview_window("search") {
        let _ = win.show();
        let _ = win.set_focus();
    }
}

pub fn take_search_initial() -> String {
    PENDING_SEARCH.lock().unwrap().take().unwrap_or_default()
}

/// Tray Yeni ▸ Grup and Windows' Yeni ▸ Folder Explorer grubu: the desktop comes to the front
/// with a new, empty group whose name is being edited.
pub fn new_group(app: &AppHandle) {
    desktop_window::set_raised(true, true);
    let _ = app.emit_to("desktop", "tray-action", TrayAction { action: "new-group" });
}

pub fn set_launch_action(action: Value) {
    *LAUNCH_ACTION.lock().unwrap() = Some(action).filter(|a| a["id"].is_string());
}

/// The desktop asks once it is ready, and does it then (it is raised already).
pub fn take_launch_action() -> Option<Value> {
    let pending = LAUNCH_ACTION.lock().unwrap().take();
    if pending.is_some() {
        desktop_window::set_raised(true, true);
    }
    pending
}

pub fn hide_search(app: &AppHandle) {
    SEARCH_REVEAL.store(0, Ordering::SeqCst);
    if let Some(w) = app.get_webview_window("search") {
        let _ = w.hide();
        rest_search(app);
    }
}

/// A dialog of the native desktop (`what` = the page's DialogState): the desktop's own web dialogs on a
/// clear page over the whole desktop. The page closes the window when the dialog is done, and WebView2
/// goes with it. Not on the main thread.
pub fn show_dialog(app: &AppHandle, what: &serde_json::Value) -> Result<(), String> {
    if let Some(w) = app.get_webview_window("dialogs") {
        let _ = w.set_focus();
        return Ok(()); // one at a time
    }
    let (o, (w, h)) = (desktop_window::window_origin(), desktop_window::window_size());
    let win = WebviewWindowBuilder::new(app, "dialogs", WebviewUrl::App("index.html?view=dialogs".into()))
        .title("Folder Explorer")
        .decorations(false)
        .transparent(true)
        .background_color(tauri::window::Color(0, 0, 0, 0))
        .skip_taskbar(true)
        .resizable(false)
        .maximizable(false)
        .minimizable(false)
        .shadow(false)
        .visible(false)
        .initialization_script(format!("window.__FE_VIEW__ = 'dialogs'; window.__FE_DIALOG__ = {what};"))
        .build()
        .map_err(|e| e.to_string())?;
    let _ = win.set_size(PhysicalSize::new(w as u32, h as u32));
    let _ = win.set_position(PhysicalPosition::new(o.x, o.y));
    let _ = win.show();
    let _ = win.set_focus();
    Ok(())
}

pub fn open_settings(app: &AppHandle) -> Result<(), String> {
    settings_window(app, "window.__FE_VIEW__ = 'settings';")
}

/// After a change of desktops: the settings page the user was on.
pub fn open_settings_again(app: &AppHandle) -> Result<(), String> {
    settings_window(app, "window.__FE_VIEW__ = 'settings'; window.__FE_AGAIN__ = true;")
}

fn settings_window(app: &AppHandle, script: &str) -> Result<(), String> {
    if let Some(w) = app.get_webview_window("settings") {
        let _ = w.unminimize();
        let _ = w.show();
        let _ = w.set_focus();
        return Ok(());
    }
    let w = WebviewWindowBuilder::new(app, "settings", WebviewUrl::App("index.html?view=settings".into()))
        .title(text("settings-window"))
        .inner_size(1000.0, 700.0)
        .min_inner_size(820.0, 560.0)
        .center()
        .transparent(true)
        .effects(effects(Effect::Mica))
        .initialization_script(script)
        .visible(true)
        .build()
        .map_err(|e| e.to_string())?;
    let _ = w.set_focus();
    Ok(())
}

pub fn quit(app: &AppHandle) {
    desktop_window::mark_quitting(true);
    desktop_window::restore_icons();
    app.exit(0);
}

pub fn setup_tray(app: &AppHandle) -> Result<(), String> {
    let settings = store::settings();
    crate::lang::set_from(&settings);
    let item = |id: &str| MenuItem::with_id(app, id, text(id), true, None::<&str>).map_err(|e| e.to_string());
    let settings_item = item("settings")?;
    let locked = settings.pointer("/behavior/lockLayout").and_then(|v| v.as_bool()).unwrap_or(false);
    let lock = CheckMenuItem::with_id(app, "lock", text("lock"), true, locked, None::<&str>).map_err(|e| e.to_string())?;
    let win_icons = CheckMenuItem::with_id(app, "winicons", text("winicons"), true, false, None::<&str>)
        .map_err(|e| e.to_string())?;
    let sep = PredefinedMenuItem::separator(app).map_err(|e| e.to_string())?;
    let quit_item = item("quit")?;
    let add_app = item("addapp")?;
    // ids = the desktop's menu actions (runMenuAction); "newgroup" keeps its own path (new_group)
    let new_items = [
        item("newgroup")?,
        item("newsmart")?,
        item("newlive")?,
        item("newfrequent")?,
        item("newfence")?,
        item("newheading")?,
        item("newdivider")?,
    ];
    let new_refs: Vec<&dyn IsMenuItem<Wry>> = new_items.iter().map(|i| i as _).collect();
    let new_menu = Submenu::with_id_and_items(app, "new", text("new"), true, &new_refs).map_err(|e| e.to_string())?;
    let edit_icons = item("editicons")?;
    let menu = Menu::with_items(app, &[&new_menu, &edit_icons, &add_app, &settings_item, &lock, &win_icons, &sep, &quit_item])
        .map_err(|e| e.to_string())?;

    let mut items = new_items.to_vec();
    items.extend([edit_icons, add_app, settings_item, quit_item]);
    app.manage(TrayState { lock: lock.clone(), win_icons: win_icons.clone(), items, new_menu });

    let mut builder = TrayIconBuilder::with_id("main")
        .tooltip("Folder Explorer")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| match event.id().as_ref() {
            "settings" => {
                let _ = open_settings(app);
            }
            "newgroup" => new_group(app),
            id @ ("newsmart" | "newlive" | "newfrequent" | "newfence" | "newheading" | "newdivider" | "editicons") => {
                // like "Yeni grup": the desktop comes to the front, the new block lands in the first free cell
                desktop_window::set_raised(true, true);
                let _ = app.emit_to("desktop", "tray-action", TrayAction { action: id });
            }
            "addapp" => {
                // shown in the desktop window, which comes to the front for it
                desktop_window::set_raised(true, true);
                let _ = app.emit_to("desktop", "tray-action", TrayAction { action: "add-app" });
            }
            "lock" => {
                // The UI owns the setting; it toggles it and calls save_settings, which re-syncs the check.
                let _ = app.emit_to("desktop", "tray-action", TrayAction { action: "toggle-lock" });
            }
            "winicons" => {
                let enabled = !desktop_window::windows_icons_mode();
                desktop_window::set_windows_icons_mode(enabled);
                if let Some(st) = app.try_state::<TrayState>() {
                    let _ = st.win_icons.set_checked(enabled);
                }
            }
            "quit" => quit(app),
            _ => {}
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = event {
                let _ = open_settings(tray.app_handle());
            }
        });
    if let Some(icon) = app.default_window_icon() {
        builder = builder.icon(icon.clone());
    }
    builder.build(app).map_err(|e| e.to_string())?;
    Ok(())
}

/// Applies settings that live on the Rust side (startup shortcut, tray check state, New menu).
pub fn apply_settings(app: &AppHandle, settings: &serde_json::Value) {
    if crate::lang::set_from(settings) {
        retitle(app);
    }
    // "Windows ile başlat" = a shortcut in the Startup folder (opt-in; never for dev builds)
    if !cfg!(debug_assertions) {
        let autostart = settings.pointer("/behavior/startWithWindows").and_then(|v| v.as_bool()).unwrap_or(false);
        std::thread::spawn(move || {
            let _ = crate::startup::set(autostart);
        });
    }
    if let Some(st) = app.try_state::<TrayState>() {
        let locked = settings.pointer("/behavior/lockLayout").and_then(|v| v.as_bool()).unwrap_or(false);
        let _ = st.lock.set_checked(locked);
    }
    quiet::apply_settings(settings);
    // a dev build points the entry at target\debug: fine, the click only reaches the running app (main.rs)
    let entry = settings.pointer("/behavior/newMenuEntry").and_then(|v| v.as_bool()).unwrap_or(true);
    std::thread::spawn(move || crate::shell_new::sync(entry));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hidden_webviews_aim_for_low_memory() {
        assert_eq!(memory_target(false), COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW);
        assert_eq!(memory_target(true), COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL);
    }
}
