//! The native desktop's window: messages in, pixels out, and the work the desk asks for.
//! desktop_window.rs keeps the window where it belongs (z-order, size, Explorer's icons hidden) exactly
//! like the WebView2 one.

use std::cell::{Cell, RefCell};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::Mutex;
use std::time::Duration;

use serde_json::Value;
use tauri::Listener;
use windows::core::{w, HSTRING, PCWSTR};
use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::DwmFlush;
use windows::Win32::Graphics::Gdi::{ClientToScreen, HDC};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Ole::OleInitialize;
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_DWORD};
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

use super::desk::{Desk, Do, Rename};
use super::drag::Target;
use super::edit::LONG_PRESS_MS;
use super::history::FileOp;
use super::layers::{self, destroy, present, Todo, GHOST, PANEL};
use super::paint::Canvas;
use super::shortcuts::{code_of_scan, key_name, KeyPress};
use super::outside::{copy_and_move, Keys};
use super::sound::{self, Sound};
use super::types::LockMethod;
use super::{actions, content, input, model, pick, settings, trim, DesktopItem, WM_FE_CALL, WM_FE_FRAME, WM_FE_ICONS};
use crate::env::{self, Point, Rect};
use crate::lang::t;
use crate::{commands, ctxmenu, desktop_window, explorer_menu, hello, icons, items, live, native_drop, quiet, shell, store, util, wallpaper, windows_mgr};

const WM_MOUSELEAVE: u32 = 0x02A3;

const TIMER_SAVE: usize = 1;
const TIMER_SETTINGS: usize = 2;
pub const TIMER_DRAG: usize = 3;
pub const TIMER_TOAST: usize = 4;
/// another app may have come to the front: close the open group
const TIMER_FRONT: usize = 5;
/// nothing happened for a while: give memory back
const TIMER_IDLE: usize = 6;
/// an icon is being held
const TIMER_PRESS: usize = 7;
const TIMER_MIRROR: usize = 8;
/// something changes by itself: day and night, an old entry, a lock
const TIMER_CLOCK: usize = 9;

const SAVE_AFTER: u32 = 350;
const IDLE_AFTER: u32 = 4000;

thread_local! {
    /// Lives on the main thread, like its windows.
    static DESK: RefCell<Option<Desk>> = const { RefCell::new(None) };
    static TRACKING: Cell<bool> = const { Cell::new(false) };
    static PANEL_TODO: Cell<Todo> = const { Cell::new(Todo::Nothing) };
    /// The desktop's canvas, kept while frames run.
    static CANVAS: RefCell<Option<Canvas>> = const { RefCell::new(None) };
    /// Changes wait for their timer: layout, settings.
    static UNSAVED: Cell<(bool, bool)> = const { Cell::new((false, false)) };
    /// What `TIMER_CLOCK` waits for.
    static WAKE: Cell<Option<i64>> = const { Cell::new(None) };
    /// The last key was a shortcut: it doesn't type as well.
    static EATEN: Cell<bool> = const { Cell::new(false) };
}

type Call = Box<dyn FnOnce(&mut Desk) + Send>;
static CALLS: Mutex<Vec<Call>> = Mutex::new(Vec::new());

/// Looks at the desk without working off what it asks for. None while it is in use or not there.
pub fn peek<R>(f: impl FnOnce(&mut Desk) -> R) -> Option<R> {
    DESK.with(|d| d.try_borrow_mut().ok()?.as_mut().map(f))
}

/// Runs `f` on the desk (main thread), then does what it asked for and paints what changed.
/// None while it is already in use (a message sent by Windows in between) or not there.
pub fn with<R>(f: impl FnOnce(&mut Desk) -> R) -> Option<R> {
    let r = peek(|d| {
        d.wake();
        let r = f(d);
        d.settle();
        r
    })?;
    if let Some(at) = peek(|d| d.next_wake()).filter(|at| WAKE.replace(*at) != *at) {
        // looked at again at least every quarter of an hour: the PC may sleep, the clock may be set
        let ms = at.map_or(0, |at| (at - util::now_ms() as i64).clamp(0, 15 * 60_000) as u32 + 50);
        unsafe {
            match at {
                Some(_) => drop(SetTimer(Some(desktop_window::desktop_hwnd()), TIMER_CLOCK, ms, None)),
                None => drop(KillTimer(Some(desktop_window::desktop_hwnd()), TIMER_CLOCK)),
            }
        }
    }
    let mut edit = None;
    for t in peek(|d| std::mem::take(&mut d.todo)).unwrap_or_default() {
        match t {
            Do::Rename(e) => edit = Some(e),
            t => run(t),
        }
    }
    let todo = PANEL_TODO.replace(Todo::Nothing);
    if todo == Todo::Open {
        layers::show_panel(todo); // looks at the screen before it changes
    }
    paint();
    if todo != Todo::Nothing && todo != Todo::Open {
        layers::show_panel(todo);
    }
    if moving() {
        start_frames();
    }
    // last: a group that comes to the front would take the keyboard from the edit box again
    if let Some(e) = edit {
        layers::start_edit(e);
    }
    Some(r)
}

// ---------------------------------------------------------------- frames

/// Frames are wanted; every run has its own number, so one that just ended can't go on as the next.
static FRAMES: AtomicBool = AtomicBool::new(false);
static FRAME_RUN: AtomicU32 = AtomicU32::new(0);
/// A frame waits in the queue: no second one behind it.
static FRAME_DUE: AtomicBool = AtomicBool::new(false);

fn moving() -> bool {
    peek(|d| (d.moving(), d.clock())).is_some_and(|(m, now)| m || layers::toast_moving(now))
}

/// Something moves: from now on a message arrives with every refresh of the screen, until nothing does.
fn start_frames() {
    if FRAMES.swap(true, Ordering::SeqCst) {
        return;
    }
    let run = FRAME_RUN.fetch_add(1, Ordering::SeqCst) + 1;
    let hwnd = desktop_window::desktop_hwnd().0 as isize;
    background(move || {
        while FRAMES.load(Ordering::SeqCst) && FRAME_RUN.load(Ordering::SeqCst) == run {
            if !FRAME_DUE.swap(true, Ordering::SeqCst) {
                let sent = unsafe { PostMessageW(Some(util::hwnd_from(hwnd)), WM_FE_FRAME, WPARAM(0), LPARAM(0)) };
                if sent.is_err() {
                    FRAME_DUE.store(false, Ordering::SeqCst);
                    return;
                }
            }
            if unsafe { DwmFlush() }.is_err() {
                std::thread::sleep(Duration::from_millis(16));
            }
        }
    });
}

fn frame() {
    FRAME_DUE.store(false, Ordering::SeqCst);
    with(Desk::tick);
    if let Some(now) = peek(|d| d.clock()).filter(|now| layers::toast_moving(*now)) {
        layers::draw_toast(now);
    }
    if !moving() {
        FRAMES.store(false, Ordering::SeqCst);
        CANVAS.set(None);
    }
}

/// No motion: a game is in front, the battery is being saved, or Windows' animations are off.
fn calm() -> bool {
    let mut on = windows::core::BOOL(1);
    unsafe {
        let _ = SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, Some(&mut on as *mut _ as *mut _), SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0));
    }
    let q = quiet::current();
    q.game || q.battery || !on.as_bool()
}

/// From any thread: run `f` on the desk soon.
fn call(f: impl FnOnce(&mut Desk) + Send + 'static) {
    CALLS.lock().unwrap().push(Box::new(f));
    unsafe {
        let _ = PostMessageW(Some(desktop_window::desktop_hwnd()), WM_FE_CALL, WPARAM(0), LPARAM(0));
    }
}

fn background(f: impl FnOnce() + Send + 'static) {
    let _ = std::thread::Builder::new().name("fe-native-work".into()).spawn(f);
}

fn failed(d: &mut Desk) {
    d.sound(Sound::Error);
    d.toast("That didn't work", "İşlem yapılamadı", "操作失败");
}

/// Shell work on a thread of its own; a message when it fails.
fn try_background<T>(f: impl FnOnce() -> Result<T, String> + Send + 'static) {
    background(move || {
        if f().is_err() {
            call(failed);
        }
    });
}

/// Reads the desktop's files again and fits the layout to them.
fn refresh(renames: Vec<Rename>) {
    background(move || {
        if let Ok(items) = items::list_desktop_items() {
            call(move |d| d.apply_items(items, &renames));
        }
    });
}

fn run(d: Do) {
    let hwnd = desktop_window::desktop_hwnd();
    let timer = |id: usize, ms: u32| unsafe {
        SetTimer(Some(hwnd), id, ms, None);
    };
    match d {
        Do::Open { id, path } => try_background(move || {
            shell::open_item(path)?;
            call(move |d| d.record_open(&id));
            Ok(())
        }),
        Do::ItemMenu(names) => try_background(move || explorer_menu::show_items(names, None)),
        Do::DesktopMenu(x, y) => {
            let at = to_screen(x, y);
            try_background(move || desktop_window::show_context_menu(at));
        }
        Do::GroupMenu(id) => {
            let state = peek(|d| (d.is_fence(&id), d.layout.folders.get(&id).and_then(|f| f.collapsed) == Some(true)));
            let (fence, collapsed) = state.unwrap_or_default();
            background(move || {
                if let Ok(Some(action)) = ctxmenu::show_own(actions::group_menu(fence, collapsed), None) {
                    call(move |d| d.group_action(&action, &id));
                }
            });
        }
        Do::HeadingMenu(id) => {
            let Some(menu) = peek(|d| d.layout.headings.get(&id).map(actions::heading_menu)).flatten() else { return };
            background(move || {
                if let Ok(Some(action)) = ctxmenu::show_own(menu, None) {
                    call(move |d| d.heading_action(&action, &id));
                }
            });
        }
        Do::FileMenu { id, path } => try_background(move || {
            match ctxmenu::show(vec![path.clone()], None)?.as_deref() {
                Some("delete") => run_soon(Do::Recycle { ids: vec![id], paths: vec![path], permanent: false }),
                Some("rename") => call(move |d| d.start_rename(&id)),
                _ => {}
            }
            Ok(())
        }),
        Do::DragOut(paths) => {
            unsafe {
                let _ = ReleaseCapture();
            }
            let _ = shell::drag_out_main(paths);
        }
        Do::Watch(dir) => background(move || {
            let _ = live::watch(dir.clone());
            list_dir(dir);
        }),
        Do::Unwatch(dir) => background(move || live::unwatch(dir)),
        Do::BlockHeld => timer(TIMER_DRAG, 30),
        Do::MakeWall(job) => background(move || {
            let _com = util::ComApartment::sta();
            let picture = job.run();
            call(move |d| d.wall_made(&job.monitor, &job.key, picture));
        }),
        Do::FindAccent { from, path } => background(move || {
            let _com = util::ComApartment::sta();
            let found = super::wall::accent_of(&path);
            call(move |d| d.accent_found(&from, found));
        }),
        Do::Stem { key, path } => background(move || {
            let target = shell::shortcut_target(path).ok().flatten().map(|s| s.target);
            call(move |d| d.stem_found(key, target));
        }),
        Do::Search(text) => background(move || {
            if let Some(app) = util::app() {
                let _ = windows_mgr::show_search(app, text);
            }
        }),
        Do::Release => unsafe {
            let _ = ReleaseCapture();
        },
        Do::Save => {
            UNSAVED.set((true, UNSAVED.get().1));
            timer(TIMER_SAVE, SAVE_AFTER);
        }
        Do::SaveSettings => {
            UNSAVED.set((UNSAVED.get().0, true));
            timer(TIMER_SETTINGS, SAVE_AFTER);
        }
        Do::Refresh => refresh(Vec::new()),
        Do::Toast(text) => layers::show_toast(&text, false),
        Do::Notice(text) => layers::show_toast(&text, true),
        Do::Unlock(id) if peek(|d| d.layout.folders.get(&id).and_then(|f| f.lock.as_ref()).map(|l| l.method)).flatten() == Some(LockMethod::Pin) => {
            run(Do::Dialog { kind: "unlock", id });
        }
        Do::Unlock(id) => background(move || {
            if hello::verify(t("Open the locked group", "Kilitli grubu aç", "打开已锁定的分组").into()).unwrap_or(false) {
                call(move |d| d.was_unlocked(&id));
            }
        }),
        Do::PanelOpened => PANEL_TODO.set(Todo::Open),
        Do::PanelChanged if PANEL_TODO.get() < Todo::Draw => PANEL_TODO.set(Todo::Draw),
        Do::PanelMoved if PANEL_TODO.get() < Todo::Move => PANEL_TODO.set(Todo::Move),
        Do::PanelChanged | Do::PanelMoved => {}
        Do::PanelClosed => {
            PANEL_TODO.set(Todo::Move); // its card goes back into the tile
            TRACKING.set(false);
            unsafe {
                // the keys belong to the desktop again, unless another app already has them
                if GetForegroundWindow() == PANEL.get() {
                    let _ = SetForegroundWindow(hwnd);
                }
                // a drag that began in the group goes on over the desktop
                if peek(|d| d.dragging()) == Some(true) {
                    SetCapture(hwnd);
                }
            }
        }
        Do::DragStarted | Do::GhostChanged => layers::show_ghost(),
        Do::Sound(s) => {
            let volume = peek(|d| d.settings.animation.sound_volume).unwrap_or(0.0);
            if !quiet::game_quiet() {
                background(move || sound::play(s, volume));
            }
        }
        Do::DragEnded => {
            destroy(&GHOST);
            unsafe {
                let _ = KillTimer(Some(hwnd), TIMER_DRAG);
            }
        }
        Do::CheckForeign => drag_out(),
        Do::DropOnApp { id, app, paths } => try_background(move || {
            let effect = shell::drop_on_item(app, paths)?;
            call(move |d| d.record_open(&id));
            if effect == "move" {
                refresh(Vec::new());
            }
            Ok(())
        }),
        Do::MoveFiles { files, dir } => background(move || {
            // Windows' conflict dialog may skip a file or rename it: only real moves count
            let landed = shell::move_into_folder(files.iter().map(|f| f.1.clone()).collect(), dir).unwrap_or_default();
            let done = files.into_iter().zip(landed).filter_map(|((id, from), to)| to.map(|to| (id, from, to))).collect();
            call(|d| d.moved(done));
        }),
        Do::Recycle { ids, paths, permanent } => try_background(move || {
            // false = "No" in Windows' question
            if shell::recycle(paths.clone(), permanent)? {
                call(move |d| d.deleted(&ids, (!permanent).then_some(FileOp::Recycle(paths))));
            }
            Ok(())
        }),
        Do::DeleteGroup { id, name, paths } => try_background(move || {
            let text = t("Delete this group and move its files to the Recycle Bin?", "Bu grup silinsin ve dosyaları Geri Dönüşüm Kutusu'na taşınsın mı?", "删除这个分组，并把里面的文件移到回收站？");
            let text = HSTRING::from(format!("{name}\n\n{text}"));
            let sure = unsafe { MessageBoxW(Some(desktop_window::desktop_hwnd()), &text, w!("Folder Explorer"), MB_YESNO | MB_ICONWARNING | MB_DEFBUTTON2) };
            if sure == IDYES && (paths.is_empty() || shell::recycle(paths.clone(), false)?) {
                call(move |d| d.group_deleted(&id, paths));
            }
            Ok(())
        }),
        Do::AskRecycle { id, name, path } => try_background(move || {
            let text = HSTRING::from(format!("{name}\n\n{}", t("Move to the Recycle Bin?", "Geri Dönüşüm Kutusu'na taşınsın mı?", "移到回收站？")));
            let sure = unsafe { MessageBoxW(Some(desktop_window::desktop_hwnd()), &text, w!("Folder Explorer"), MB_YESNO | MB_ICONQUESTION) };
            if sure == IDYES && shell::recycle(vec![path.clone()], false)? {
                call(move |d| d.deleted(&[id], Some(FileOp::Recycle(vec![path]))));
            }
            Ok(())
        }),
        Do::RecycleOutside(paths) => try_background(move || {
            if shell::recycle(paths, false)? {
                call(|d| {
                    d.sound(Sound::Delete);
                    d.toast("Moved to the Recycle Bin", "Geri Dönüşüm Kutusu'na taşındı", "已移到回收站");
                });
            }
            Ok(())
        }),
        Do::DropIntoDir { paths, dir, keys } => try_background(move || {
            let (copy, from) = copy_and_move(paths, &dir, keys);
            if copy.is_empty() && from.is_empty() {
                return Ok(()); // they are there already
            }
            let copied = !copy.is_empty();
            if copied {
                shell::copy_into_folder(copy, dir.clone())?;
            }
            // Windows' conflict dialog may skip a file or rename it: only real moves count
            let landed = if from.is_empty() { Vec::new() } else { shell::move_into_folder(from.clone(), dir)? };
            let moves = from.into_iter().zip(landed).filter_map(|(a, b)| b.map(|b| (a, b))).collect();
            call(move |d| d.outside_moved(moves, copied));
            refresh(Vec::new());
            Ok(())
        }),
        Do::Import { paths, target } => import(paths, target),
        Do::SumFolder { path, stamp } => sum_folder(path, stamp),
        Do::LongPress => timer(TIMER_PRESS, LONG_PRESS_MS),
        Do::Mirror => timer(TIMER_MIRROR, 150),
        Do::FileStep { op, undoing, count } => background(move || {
            let ok = file_step(op, undoing).is_ok();
            call(move |d| d.step_done(undoing, ok, count));
        }),
        Do::Resolve { key, path } => background(move || {
            let found = shell::shortcut_target(path).ok().flatten();
            let kind = found.and_then(|s| input::shortcut_drop_kind(&s.target, s.is_dir));
            call(move |d| d.set_drop_kind(key, kind));
        }),
        Do::Rename(_) => {} // `with` does it
        Do::RenameFile { id, path, name } => background(move || {
            let to = shell::rename_item(path.clone(), name.clone(), false);
            call(move |d| d.renamed(&id, path, &name, to));
        }),
        Do::Files { what, paths } => try_background(move || match what {
            "copy" | "cut" => shell::clipboard_files(paths, what == "cut"),
            "copyPath" => shell::copy_text(paths.iter().map(|p| format!("\"{p}\"")).collect::<Vec<_>>().join("\r\n")),
            _ if paths.len() == 1 => shell::show_properties(paths[0].clone()),
            _ => ctxmenu::invoke_verb(paths, vec!["properties".into()]).map(|_| ()),
        }),
        Do::Paste => try_background(shell::paste),
        Do::Elsewhere(id) => match id.as_str() {
            "display" => try_background(|| shell::open_item("ms-settings:display".into())),
            "personalize" => try_background(|| shell::open_item("ms-settings:personalization".into())),
            "terminal" => {
                let dir = peek(|d| d.env.desktop_dir.clone()).unwrap_or_default();
                try_background(move || shell::open_terminal(dir));
            }
            _ => {}
        },
        Do::Dialog { kind, id } => {
            let dir = peek(|d| d.item(&id).map(|i| util::parent_dir(&i.path))).flatten().filter(|_| content::is_live(&id));
            show_dialog(match kind {
                "addApp" => serde_json::json!({ "kind": kind, "placement": null }),
                // `dir`: the file is in there, not on the desktop
                _ => serde_json::json!({ "kind": kind, "id": content::real(&id), "dir": dir }),
            });
        }
        Do::Customize { id, focus } => show_dialog(serde_json::json!({ "kind": "customize", "id": id, "focus": focus })),
    }
}

/// Opens one of the web page's dialogs.
fn show_dialog(what: Value) {
    save_now(); // the page reads the layout from the disk
    try_background(move || windows_mgr::show_dialog(util::app().ok_or("no app")?, &what));
}

/// From any thread: `run` on the main one.
fn run_soon(what: Do) {
    call(move |d| d.todo.push(what));
}

/// Reads a live group's folder.
fn list_dir(dir: String) {
    let items = if std::path::Path::new(&dir).is_dir() { live::list_folder(dir.clone()).ok() } else { None };
    call(move |d| d.dir_listed(&dir, items));
}

/// The last local midnight, by the clock on the wall.
fn midnight() -> i64 {
    let n = unsafe { GetLocalTime() };
    let day = ((n.wHour as i64 * 60 + n.wMinute as i64) * 60 + n.wSecond as i64) * 1000 + n.wMilliseconds as i64;
    util::now_ms() as i64 - day
}

/// Reads what Windows' wallpapers are.
fn read_walls() {
    background(|| {
        if let Ok(list) = wallpaper::get_wallpapers() {
            call(move |d| d.set_wallpapers(list));
        }
        // a live wallpaper app that came later may need the other desktop
        pick::saved(&Value::Null);
    });
}

/// Files from another app come to the desktop: moved on the same drive, copied from another one.
fn import(paths: Vec<String>, target: Target) {
    let home = peek(|d| d.env.desktop_dir.clone()).unwrap_or_default();
    try_background(move || {
        let drive = |p: &str| p.get(..2).unwrap_or_default().to_lowercase();
        let (same, other): (Vec<String>, Vec<String>) = paths.into_iter().partition(|p| drive(p) == drive(&home));
        let mut landed = Vec::new();
        for (list, copy) in [(same, false), (other, true)] {
            if !list.is_empty() {
                landed.extend(shell::import_dropped(list, copy)?);
            }
        }
        call(move |d| d.place_imported(landed, target));
        Ok(())
    });
}

/// Folders to add up. Two at a time: a big tree takes a while, and the disk has other things to do.
fn sum_folder(path: String, stamp: u64) {
    static QUEUE: Mutex<(Vec<(String, u64)>, usize)> = Mutex::new((Vec::new(), 0));
    let mut q = QUEUE.lock().unwrap();
    q.0.push((path, stamp));
    if q.1 >= 2 {
        return;
    }
    q.1 += 1;
    drop(q);
    background(|| loop {
        let (path, stamp) = {
            let mut q = QUEUE.lock().unwrap();
            match q.0.pop() {
                Some(job) => job,
                None => {
                    q.1 -= 1;
                    return;
                }
            }
        };
        let bytes = std::path::Path::new(&path).is_dir().then(|| items::dir_size(&path));
        call(move |d| d.folder_summed(&path, stamp, bytes));
    });
}

/// The file operation of an undo (`undoing`) or a redo. Names are put back exactly as recorded.
fn file_step(op: FileOp, undoing: bool) -> Result<(), String> {
    let name = |p: &str| std::path::Path::new(p).file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    match op {
        FileOp::Recycle(paths) if undoing => shell::restore_from_recycle(paths).map(|_| ()),
        FileOp::Recycle(paths) => shell::recycle(paths, false)?.then_some(()).ok_or_else(|| "cancelled".into()),
        FileOp::Rename { from, to } => {
            let (path, target) = if undoing { (to, name(&from)) } else { (from, name(&to)) };
            shell::rename_item(path, target, true).map(|_| ())
        }
        FileOp::Move(list) => {
            for (from, to) in list {
                let (path, dir) = if undoing { (to, util::parent_dir(&from)) } else { (from, util::parent_dir(&to)) };
                if shell::move_into_folder(vec![path], dir)?.into_iter().flatten().next().is_none() {
                    return Err("not moved".into());
                }
            }
            Ok(())
        }
    }
}

/// Over another app's window the drag goes on as a normal Windows drag of the files.
fn drag_out() {
    let mut pid = 0;
    unsafe {
        GetWindowThreadProcessId(WindowFromPoint(layers::cursor()), Some(&mut pid));
    }
    if pid == std::process::id() || pid == 0 {
        return;
    }
    let paths = with(|d| {
        let ids = d.drag.as_ref().map(|x| x.ids.clone()).unwrap_or_default();
        d.end_drag(false);
        ids.iter().filter_map(|i| d.item(i)).map(|i| i.path.clone()).collect::<Vec<_>>()
    });
    if let Some(paths) = paths.filter(|p| !p.is_empty()) {
        unsafe {
            let _ = ReleaseCapture();
        }
        if shell::drag_out_main(paths).is_ok_and(|e| e == "move") {
            refresh(Vec::new());
        }
    }
}

// ---------------------------------------------------------------- places

pub fn scale_of(h: HWND) -> f64 {
    match unsafe { GetDpiForWindow(h) } {
        0 => 1.0,
        dpi => dpi as f64 / 96.0,
    }
}

/// CSS px of the desktop window → screen px.
pub fn to_screen(x: f64, y: f64) -> POINT {
    let o = desktop_window::window_origin();
    let k = scale_of(desktop_window::desktop_hwnd());
    POINT { x: o.x + (x * k).round() as i32, y: o.y + (y * k).round() as i32 }
}

fn from_screen(p: POINT) -> (f64, f64) {
    let o = desktop_window::window_origin();
    let k = scale_of(desktop_window::desktop_hwnd());
    ((p.x - o.x) as f64 / k, (p.y - o.y) as f64 / k)
}

/// Mouse position of a message in CSS px of the desktop window, whichever window got it.
fn point(hwnd: HWND, l: LPARAM) -> (f64, f64) {
    let mut p = POINT { x: (l.0 & 0xffff) as u16 as i16 as i32, y: ((l.0 >> 16) & 0xffff) as u16 as i16 as i32 };
    unsafe {
        let _ = ClientToScreen(hwnd, &mut p);
    }
    from_screen(p)
}

fn system_dark() -> bool {
    let (mut light, mut size) = (1u32, 4u32);
    unsafe {
        let _ = RegGetValueW(
            HKEY_CURRENT_USER,
            w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize"),
            w!("AppsUseLightTheme"),
            RRF_RT_REG_DWORD,
            None,
            Some(&mut light as *mut u32 as *mut _),
            Some(&mut size),
        );
    }
    light == 0
}

/// Paints what changed. The canvas lives no longer than the motion does: Windows keeps its own copy of
/// the window.
fn paint() {
    let hwnd = desktop_window::desktop_hwnd();
    let old = CANVAS.take();
    let painted = peek(|d| {
        let dirty = d.take_dirty();
        if dirty.is_empty() {
            return None;
        }
        let mut c = match old {
            Some(c) if (c.w, c.h) == (d.w, d.h) => c,
            _ => Canvas::new(d.w, d.h)?,
        };
        for a in &dirty {
            c.set_clip(*a);
            d.draw(&mut c);
        }
        Some((c, dirty))
    });
    if let Some((c, dirty)) = painted.flatten().filter(|_| !hwnd.is_invalid()) {
        for a in dirty {
            let whole = a.l <= 0 && a.t <= 0 && a.r >= c.w && a.b >= c.h;
            present(hwnd, &c, None, (!whole).then_some(a), 255);
        }
        if FRAMES.load(Ordering::SeqCst) {
            CANVAS.set(Some(c));
        }
        unsafe {
            SetTimer(Some(hwnd), TIMER_IDLE, IDLE_AFTER, None);
        }
    }
}

// ---------------------------------------------------------------- start

/// Creates the window (hidden, without a picture yet). Main thread.
pub fn create(title: PCWSTR, b: Rect) -> Result<HWND, String> {
    unsafe {
        let _ = OleInitialize(None);
        let inst: HINSTANCE = GetModuleHandleW(None).map_err(|e| e.message())?.into();
        let class = WNDCLASSW {
            style: CS_DBLCLKS,
            lpfnWndProc: Some(wndproc),
            hInstance: inst,
            hCursor: LoadCursorW(None, IDC_ARROW).map_err(|e| e.message())?,
            lpszClassName: w!("FolderExplorerDesktop"),
            ..Default::default()
        };
        RegisterClassW(&class);
        RegisterClassW(&WNDCLASSW { lpszClassName: layers::CLASS, lpfnWndProc: Some(layer_proc), ..class });
        let ex = WS_EX_LAYERED | WS_EX_TOOLWINDOW;
        CreateWindowExW(ex, class.lpszClassName, title, WS_POPUP, b.x, b.y, b.width, b.height, None, None, Some(inst), None).map_err(|e| e.message())
    }
}

fn size_of(hwnd: HWND) -> Option<(i32, i32)> {
    let mut r = RECT::default();
    unsafe { GetWindowRect(hwnd, &mut r) }.ok()?;
    Some((r.right - r.left, r.bottom - r.top))
}

/// Reads the state and paints the first picture; afterwards the window can be shown.
pub fn start(hwnd: HWND) -> Result<(), String> {
    let state = store::load_state();
    let env = env::environment(desktop_window::window_origin(), scale_of(hwnd));
    let size = size_of(hwnd).ok_or("the desktop window is gone")?;
    let desk = build(&state.layout, &state.settings, env, size, hwnd.0 as isize, items::list_desktop_items()?);
    DESK.with(|d| *d.borrow_mut() = Some(desk));
    with(|d| {
        d.fx.calm = calm();
        d.set_midnight(midnight());
    });
    read_walls();
    listen();
    native_drop::attach(hwnd);
    if let Some(p) = windows_mgr::take_launch_action() {
        menu_action(&p);
    }
    Ok(())
}

fn build(layout: &Value, raw: &Value, env: env::Environment, size: (i32, i32), notify: isize, items: Vec<DesktopItem>) -> Desk {
    let layout = model::normalize_layout(layout, t("Group", "Grup", "分组"));
    let mut d = Desk::new(env, settings::normalize_settings(raw), layout, size, notify, system_dark());
    if !d.layout.imported_from_windows {
        let w = desktop_window::get_windows_layout();
        let icons: Vec<model::WindowsIcon> = w.items.iter().map(|i| model::WindowsIcon { id: i.id.clone(), x: i.x as f64, y: i.y as f64 }).collect();
        let spacing = w.spacing.map(|s| (s.x as f64, s.y as f64));
        d.layout = model::import_windows_layout(&d.layout, spacing, &icons, &d.env, &d.grids, &items);
    }
    d.apply_items(items, &[]);
    d
}

/// An entry of the desktop menu, the tray menu or the palette: {id or action, cell}.
fn menu_action(p: &Value) {
    let id = p["id"].as_str().or(p["action"].as_str()).unwrap_or_default().to_string();
    let cell = model::clean_placement(&p["cell"]);
    call(move |d| {
        if !d.action(&id, cell) {
            d.todo.push(Do::Elsewhere(id));
        }
    });
}

/// The events the WebView2 desktop gets from the rest of the app.
fn listen() {
    let Some(app) = util::app() else { return };
    fn json(p: &str) -> Value {
        serde_json::from_str(p).unwrap_or(Value::Null)
    }
    app.listen_any("desktop-changed", |e| refresh(serde_json::from_value(json(e.payload())["renames"].take()).unwrap_or_default()));
    app.listen_any("settings-changed", |e| {
        let s = settings::normalize_settings(&json(e.payload())["settings"]);
        call(|d| d.settings_from_outside(s));
    });
    app.listen_any("environment-changed", |_| {
        call(|d| {
            let hwnd = desktop_window::desktop_hwnd();
            if let Some(size) = size_of(hwnd) {
                d.apply_env(env::environment(desktop_window::window_origin(), scale_of(hwnd)), size);
            }
        });
    });
    app.listen_any("wallpaper-changed", |_| read_walls());
    app.listen_any("folder-changed", |e| {
        let dir = json(e.payload())["dir"].as_str().unwrap_or_default().to_string();
        background(move || list_dir(dir));
    });
    app.listen_any("quiet-changed", |_| call(|d| d.fx.calm = calm()));
    for event in ["menu-action", "tray-action", "palette-action"] {
        app.listen_any(event, |e| menu_action(&json(e.payload())));
    }
    app.listen_any("open-virtual-folder", |e| {
        let id = json(e.payload())["folderId"].as_str().unwrap_or_default().to_string();
        call(move |d| {
            d.close_panel();
            d.open_folder(&id);
        });
    });
    app.listen_any("item-opened", |e| {
        let id = json(e.payload())["id"].as_str().unwrap_or_default().to_string();
        call(move |d| d.record_open(&id));
    });
    app.listen_any("update-available", |e| {
        let version = json(e.payload())["version"].as_str().unwrap_or_default().to_string();
        let text = t("is available. Click to install it.", "hazır. Yüklemek için tıkla.", "已可用。点击安装。");
        call(move |d| d.todo.push(Do::Notice(format!("Folder Explorer {version} {text}"))));
    });
    let keys = |p: &Value| Keys { ctrl: p["ctrl"] == true, shift: p["shift"] == true };
    // (physical px of the window, as native_drop.rs reports them)
    let place = |p: &Value, d: &Desk| (p["x"].as_f64().unwrap_or(0.0) / d.look.k, p["y"].as_f64().unwrap_or(0.0) / d.look.k);
    app.listen_any("native-drag", move |e| {
        let p = json(e.payload());
        call(move |d| {
            if p["phase"] == "leave" {
                return d.outside_left();
            }
            let (x, y) = place(&p, d);
            native_drop::set_dest(d.outside_over(x, y, keys(&p), p["files"] == true));
        });
    });
    app.listen_any("native-drop", move |e| {
        let p = json(e.payload());
        call(move |d| {
            let (x, y) = place(&p, d);
            let list = |key: &str| serde_json::from_value::<Vec<String>>(p[key].clone()).unwrap_or_default();
            match p["folder"].as_str() {
                Some(folder) => d.outside_extracted(x, y, keys(&p), list("names"), folder),
                None => d.outside_dropped(x, y, keys(&p), list("paths")),
            }
        });
    });
    // a dialog (DialogHost.tsx) changed the layout, or let the user into a locked group
    app.listen_any("layout-edited", |e| {
        let l = model::normalize_layout(&json(e.payload())["layout"], t("Group", "Grup", "分组"));
        call(move |d| d.commit(l, None, &[]));
    });
    app.listen_any("group-unlocked", |e| {
        let id = json(e.payload())["id"].as_str().unwrap_or_default().to_string();
        call(move |d| d.was_unlocked(&id));
    });
    app.listen_any("layout-replaced", |e| {
        let l = model::normalize_layout(&json(e.payload())["layout"], t("Group", "Grup", "分组"));
        call(move |d| d.commit(l, None, &[]));
        refresh(Vec::new());
    });
}

// ---------------------------------------------------------------- messages

fn down(k: VIRTUAL_KEY) -> bool {
    unsafe { GetKeyState(k.0 as i32) < 0 }
}

/// The character a key types with the Shift state now, without Ctrl and Alt.
fn printed(vk: u16, scan: u8) -> Option<char> {
    let mut state = [0u8; 256];
    if down(VK_SHIFT) {
        state[VK_SHIFT.0 as usize] = 0x80;
    }
    let mut buf = [0u16; 4];
    // 4 = leave the keyboard state alone (dead keys)
    let n = unsafe { ToUnicode(vk as u32, scan as u32, Some(&state), &mut buf, 4) };
    (n == 1).then(|| char::from_u32(buf[0] as u32)).flatten().filter(|c| !c.is_control())
}

/// Mouse and keyboard, the same for the desktop and the open group. None = not handled.
unsafe fn input_message(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM, in_panel: bool) -> Option<LRESULT> {
    match msg {
        WM_MOUSEMOVE => {
            if !TRACKING.replace(true) {
                let mut t = TRACKMOUSEEVENT { cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: hwnd, dwHoverTime: 0 };
                let _ = TrackMouseEvent(&mut t);
            }
            let (x, y) = point(hwnd, lp);
            layers::move_ghost();
            with(|d| {
                if let Some(drag) = &mut d.drag {
                    drag.shift = down(VK_SHIFT);
                }
                d.mouse_move(x, y, in_panel);
            });
        }
        WM_MOUSELEAVE => {
            TRACKING.set(false);
            with(Desk::mouse_leave);
        }
        WM_LBUTTONDOWN => {
            SetCapture(hwnd);
            let (x, y) = point(hwnd, lp);
            with(|d| d.mouse_down(x, y, down(VK_CONTROL), in_panel));
        }
        WM_LBUTTONUP => {
            let (x, y) = point(hwnd, lp);
            with(|d| d.mouse_up(x, y));
        }
        WM_LBUTTONDBLCLK => {
            SetCapture(hwnd);
            let (x, y) = point(hwnd, lp);
            with(|d| d.double_click(x, y, in_panel));
        }
        WM_RBUTTONUP => {
            let (x, y) = point(hwnd, lp);
            with(|d| d.right_click(x, y, in_panel));
        }
        WM_MOUSEWHEEL => {
            let notches = ((wp.0 >> 16) & 0xffff) as u16 as i16 as f64 / 120.0;
            let at = from_screen(layers::cursor());
            with(|d| d.wheel(-notches * 100.0, down(VK_CONTROL), at));
        }
        WM_KEYDOWN | WM_SYSKEYDOWN => {
            let vk = wp.0 as u16;
            let scan = ((lp.0 >> 16) & 0xff) as u8;
            let e = KeyPress {
                key: key_name(vk, printed(vk, scan)).unwrap_or_default(),
                code: code_of_scan(scan, lp.0 >> 24 & 1 == 1),
                ctrl: down(VK_CONTROL),
                shift: down(VK_SHIFT),
                alt: down(VK_MENU),
                meta: down(VK_LWIN) || down(VK_RWIN),
            };
            let at = from_screen(layers::cursor());
            if with(|d| d.key(&e, at)) != Some(true) {
                return None; // Alt+F4 and the like, and keys that type
            }
            EATEN.set(true);
        }
        WM_CHAR => {
            // AltGr holds Ctrl and Alt, and does type
            if !EATEN.replace(false) && down(VK_CONTROL) == down(VK_MENU) {
                if let Some(c) = char::from_u32(wp.0 as u32).filter(|c| !c.is_control() && !c.is_whitespace()) {
                    with(|d| d.type_to_search(c));
                }
            }
        }
        WM_KEYUP => {
            EATEN.set(false);
            return None;
        }
        _ => return None,
    }
    Some(LRESULT(0))
}

/// The notice of a new version was clicked.
fn install_update() {
    call(|d| d.toast("Downloading the update; Folder Explorer restarts by itself", "Güncelleme indiriliyor; Folder Explorer kendiliğinden yeniden açılır", "正在下载更新；Folder Explorer 将自动重启"));
    background(|| {
        let done = util::app().map(|app| tauri::async_runtime::block_on(crate::update::install(app)));
        if !matches!(done, Some(Ok(()))) {
            call(|d| d.toast("Couldn't get the update. Try again later", "Güncelleme alınamadı. Daha sonra yeniden dene", "无法获取更新。请稍后重试"));
        }
    });
}

/// The open group, the dragged icon and the message.
unsafe extern "system" fn layer_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if msg == WM_CTLCOLOREDIT || msg == WM_ERASEBKGND {
        return layers::edit_colors(hwnd, msg, HDC(wp.0 as *mut _));
    }
    if msg == WM_LBUTTONUP && layers::is_notice(hwnd) {
        install_update();
        return LRESULT(0);
    }
    if hwnd == PANEL.get() {
        if msg == WM_ACTIVATE && (wp.0 & 0xffff) as u32 == WA_INACTIVE {
            // a menu, or another app? Look once it has settled
            SetTimer(Some(desktop_window::desktop_hwnd()), TIMER_FRONT, 300, None);
        }
        // (a card on its way back into its tile isn't there for the mouse any more)
        let open = peek(|d| d.panel.is_some()).unwrap_or(true);
        if let Some(r) = input_message(hwnd, msg, wp, lp, open) {
            return r;
        }
    }
    DefWindowProcW(hwnd, msg, wp, lp)
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if let Some(r) = input_message(hwnd, msg, wp, lp, false) {
        return r;
    }
    match msg {
        WM_FE_CALL => {
            let calls = std::mem::take(&mut *CALLS.lock().unwrap());
            for f in calls {
                with(f);
            }
        }
        WM_FE_ICONS => drop(with(Desk::collect_icons)),
        WM_FE_FRAME => frame(),
        WM_TIMER => timer(hwnd, wp.0),
        WM_SETTINGCHANGE if wp.0 as u32 == SPI_SETCLIENTAREAANIMATION.0 => drop(with(|d| d.fx.calm = calm())),
        WM_SETTINGCHANGE if lp.0 != 0 => {
            if PCWSTR(lp.0 as *const u16).to_string().is_ok_and(|s| s == "ImmersiveColorSet") {
                let dark = system_dark();
                with(|d| d.set_dark(dark));
            }
            return DefWindowProcW(hwnd, msg, wp, lp);
        }
        WM_ERASEBKGND => return LRESULT(1),
        WM_NCDESTROY => {
            save_now();
            DESK.with(|d| drop(d.try_borrow_mut().map(|mut d| d.take())));
            // owned by Windows' desktop window, so it dies with it when Explorer restarts
            if !desktop_window::is_quitting() {
                if let Some(app) = util::app() {
                    desktop_window::restart_and_exit(app);
                }
            }
        }
        _ => return DefWindowProcW(hwnd, msg, wp, lp),
    }
    LRESULT(0)
}

unsafe fn timer(hwnd: HWND, id: usize) {
    if id != TIMER_DRAG {
        let _ = KillTimer(Some(hwnd), id);
    }
    match id {
        TIMER_SAVE => {
            UNSAVED.set((false, UNSAVED.get().1));
            if let Some(l) = layout_json() {
                background(move || {
                    match store::save_layout(l) {
                        Ok(()) => pick::saved(&Value::Null),
                        Err(_) => call(|d| d.toast("Couldn't save the layout", "Düzen kaydedilemedi", "无法保存布局")),
                    }
                });
            }
        }
        TIMER_SETTINGS => {
            UNSAVED.set((UNSAVED.get().0, false));
            let s = settings_json();
            if let Some((s, app)) = s.zip(util::app()) {
                try_background(move || {
                    store::save_settings(s.clone())?;
                    commands::broadcast_settings(app, &s);
                    Ok(())
                });
            }
        }
        TIMER_DRAG => {
            let (x, y) = from_screen(layers::cursor());
            let button = if GetSystemMetrics(SM_SWAPBUTTON) != 0 { VK_RBUTTON } else { VK_LBUTTON };
            if GetAsyncKeyState(button.0 as i32) < 0 {
                with(|d| if d.moving_block() { d.block_move(x, y) } else { d.drag_tick(x, y) });
            } else {
                // let go where no window of ours heard it
                with(|d| d.mouse_up(x, y));
            }
        }
        TIMER_PRESS => drop(with(Desk::long_press)),
        TIMER_MIRROR => {
            let paths = peek(|d| d.selection().iter().filter_map(|i| d.item(i)).map(|i| i.parsing_name.clone()).collect::<Vec<_>>());
            background(move || drop(explorer_menu::mirror_selection(paths.unwrap_or_default())));
        }
        TIMER_TOAST => {
            layers::end_toast();
            start_frames();
        }
        TIMER_FRONT => {
            let fg = GetForegroundWindow();
            let mut pid = 0;
            GetWindowThreadProcessId(fg, Some(&mut pid));
            if explorer_menu::menu_kind().is_some() || desktop_window::is_shell_ui_class(&desktop_window::class_name(fg)) {
                SetTimer(Some(hwnd), TIMER_FRONT, 300, None);
            } else if pid != std::process::id() && !fg.is_invalid() {
                with(Desk::close_panel);
            }
        }
        TIMER_CLOCK => {
            WAKE.set(None); // set again when there is something more to wait for
            with(|d| {
                d.set_midnight(midnight());
                d.woke();
            });
        }
        TIMER_IDLE => trim::idle(),
        _ => {}
    }
}

fn layout_json() -> Option<Value> {
    peek(|d| serde_json::to_value(&d.layout).ok()).flatten()
}

fn settings_json() -> Option<Value> {
    peek(|d| serde_json::to_value(&d.settings).ok()).flatten()
}

/// The app is going (main thread): a change still waiting for its timer is written now.
pub fn save_now() {
    let (layout, settings) = UNSAVED.take();
    if let Some(l) = layout_json().filter(|_| layout) {
        let _ = store::save_layout(l);
    }
    if let Some(s) = settings_json().filter(|_| settings) {
        let _ = store::save_settings(s);
    }
}

// ---------------------------------------------------------------- picture without a window

/// `--native-shot <state.json> <out.png> [group]`: paints the desktop (or the open group of that name)
/// from a saved state into a file, for checking the drawing without touching the screen.
pub fn shot(state: &str, out: &str, group: Option<&str>) -> Result<(), String> {
    let raw = std::fs::read_to_string(state).map_err(|e| e.to_string())?;
    let raw: Value = serde_json::from_str(&raw).map_err(|e| e.to_string())?;
    let b = env::virtual_bounds();
    let k = env::monitors().first().map_or(1.0, |m| m.scale);
    let env = env::environment(Point { x: b.x, y: b.y }, k);
    let mut d = build(&raw["layout"], &raw["settings"], env, (b.width, b.height), 0, items::list_desktop_items()?);
    if let Some(id) = group.and_then(|g| d.layout.folders.values().find(|f| f.name == g).map(|f| f.id.clone())) {
        d.open_folder(&id);
    }
    d.fx.calm = true;
    d.settle();
    let win = d.panel_geometry().map(|g| g.window());
    let draw = |d: &mut Desk| -> Result<Canvas, String> {
        let (w, h) = win.map_or((d.w, d.h), |w| ((w.w * k) as i32, (w.h * k) as i32));
        let mut c = Canvas::new(w, h).ok_or("no canvas")?;
        if win.is_some() {
            d.draw_panel(&mut c);
        } else {
            d.draw(&mut c);
        }
        Ok(c)
    };
    let t = std::time::Instant::now();
    draw(&mut d)?;
    let first = t.elapsed();
    while d.icons_loading() {
        std::thread::sleep(std::time::Duration::from_millis(5));
        d.collect_icons();
    }
    let loaded = t.elapsed();
    let t = std::time::Instant::now();
    let mut c = draw(&mut d)?;
    println!("first picture {first:?}, icons after {loaded:?}, full repaint {:?}, icon pictures {} KB", t.elapsed(), d.icon_bytes() / 1024);
    let rgba: Vec<u8> = c.pixels().iter().flat_map(|p| on_dark(*p)).collect();
    std::fs::write(out, icons::encode_png(c.w as u32, c.h as u32, &rgba)?).map_err(|e| e.to_string())
}

/// A premultiplied pixel on a dark background, as RGBA.
fn on_dark(p: u32) -> [u8; 4] {
    let rest = 255 - (p >> 24);
    let ch = |s: u32, bg: u32| ((p >> s & 255) + bg * rest / 255).min(255) as u8;
    [ch(16, 46), ch(8, 52), ch(0, 64), 255]
}

#[cfg(test)]
mod film {
    use super::super::card::Frame;
    use super::super::grid;
    use super::super::live::Veil;
    use super::super::paint::{rgba, Bitmap, RectF};
    use super::super::types::*;
    use super::*;

    /// A colourful wall, so glass and shadows can be judged.
    fn wall(w: i32, h: i32) -> Bitmap {
        let mut c = Canvas::new(w, h).unwrap();
        c.clear(rgba(24, 60, 110, 1.0));
        for (x, y, r, color) in [(0.2, 0.3, 700.0, rgba(230, 90, 120, 0.9)), (0.75, 0.25, 800.0, rgba(250, 190, 80, 0.9)), (0.5, 0.8, 900.0, rgba(60, 200, 190, 0.9))] {
            c.halo(RectF::new(w as f64 * x - r, h as f64 * y - r, r * 2.0, r * 2.0), color);
        }
        c.picture()
    }

    struct Strip {
        wall: Bitmap,
        cut: RectF,
        frames: Vec<Bitmap>,
    }

    impl Strip {
        /// What the screen would show: wall, desktop, open group, dragged icon.
        fn shoot(&mut self, d: &mut Desk) {
            d.settle();
            let mut c = Canvas::new(d.w, d.h).unwrap();
            d.draw(&mut c);
            let desktop = c.picture();
            c.blit(&self.wall, 0, 0, 255);
            c.blit(&desktop, 0, 0, 255);
            if let Some(Frame { mut canvas, x, y }) = d.panel_frame(true) {
                c.blit(&canvas.picture(), x, y, 255);
            }
            let at = d.fx.pointer;
            if let Some((mut g, grip)) = d.ghost_frame() {
                c.blit(&g.picture(), (at.0 * d.look.k) as i32 - grip.0, (at.1 * d.look.k) as i32 - grip.1, 255);
            }
            self.frames.push(c.cut(self.cut.bounds()));
        }

        fn save(&self, path: String, columns: i32) {
            let f = &self.frames[0];
            let rows = (self.frames.len() as i32 + columns - 1) / columns;
            let mut c = Canvas::new((f.w + 8) * columns, (f.h + 8) * rows).unwrap();
            c.clear(0xff00_0000);
            for (i, f) in self.frames.iter().enumerate() {
                let at = ((i as i32 % columns) * (f.w + 8), (i as i32 / columns) * (f.h + 8));
                c.blit(f, at.0, at.1, 255);
            }
            let mut b = c.picture();
            while b.w > 1800 {
                b = b.half();
            }
            let rgba: Vec<u8> = b.px.iter().flat_map(|p| [(p >> 16) as u8, (p >> 8) as u8, *p as u8, 255]).collect();
            std::fs::write(path, icons::encode_png(b.w as u32, b.h as u32, &rgba).unwrap()).unwrap();
        }
    }

    /// The state in FE_FILM_STATE with every icon there.
    fn real_desk() -> Desk {
        let raw: Value = serde_json::from_str(&std::fs::read_to_string(std::env::var("FE_FILM_STATE").unwrap()).unwrap()).unwrap();
        let b = env::virtual_bounds();
        let env = env::environment(Point { x: b.x, y: b.y }, env::monitors().first().map_or(1.0, |m| m.scale));
        let _com = util::ComApartment::sta();
        let mut d = build(&raw["layout"], &raw["settings"], env, (b.width, b.height), 0, items::list_desktop_items().unwrap());
        for _ in 0..2 {
            d.settle();
            d.draw(&mut Canvas::new(d.w, d.h).unwrap());
            while d.icons_loading() {
                std::thread::sleep(Duration::from_millis(5));
                d.collect_icons();
            }
        }
        d
    }

    /// How long the frames of each motion take to paint. `cargo test --lib frame_times -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn frame_times() {
        let mut d = real_desk();
        let mut c = Canvas::new(d.w, d.h).unwrap();
        let mut run = |d: &mut Desk, name: &str, ms: i64| {
            let mut times = Vec::new();
            for _ in 0..ms / 7 {
                let t = std::time::Instant::now();
                d.skew += 7;
                d.tick();
                d.settle();
                for a in d.take_dirty() {
                    c.set_clip(a);
                    d.draw(&mut c);
                }
                if d.todo.drain(..).any(|t| matches!(t, Do::PanelChanged | Do::PanelMoved | Do::PanelOpened | Do::PanelClosed)) {
                    d.panel_frame(false);
                }
                times.push(t.elapsed().as_secs_f64() * 1000.0);
            }
            times.retain(|t| *t > 0.05); // frames that had nothing to paint don't count
            if times.is_empty() {
                return;
            }
            times.sort_by(f64::total_cmp);
            println!("{name:<16} median {:5.1} ms, worst {:5.1} ms", times[times.len() / 2], times[times.len() - 1]);
        };
        let group = d.layout.folders.values().max_by_key(|f| f.children.len()).map(|f| f.id.clone()).unwrap();
        let g = grid::primary_grid(&d.grids).unwrap().clone();
        let a = d.icon_box(&group).unwrap();
        d.mouse_move(a.x + 10.0, a.y + 10.0, false);
        run(&mut d, "hover", 160);
        d.mouse_leave();
        d.open_folder(&group);
        run(&mut d, "group opens", 250);
        run(&mut d, "", 500);
        d.close_panel();
        run(&mut d, "group closes", 250);
        run(&mut d, "", 500);
        run(&mut d, "", 500);
        let whole = |d: &mut Desk, name: &str| {
            let mut c = Canvas::new(d.w, d.h).unwrap();
            d.draw(&mut c);
            let t = std::time::Instant::now();
            for _ in 0..20 {
                d.draw(&mut c);
            }
            println!("{name:<16} {:5.1} ms each", t.elapsed().as_secs_f64() * 50.0);
        };
        whole(&mut d, "page whole desk");
        d.enter_editing();
        run(&mut d, "editing", 1500);
        whole(&mut d, "page wiggling");
        d.fx.calm = true;
        whole(&mut d, "page badges only");
        d.fx.calm = false;
        d.leave_editing();
        run(&mut d, "", 500);
        let mut l = d.layout.clone();
        l.placements.values_mut().filter(|p| p.c > 10).for_each(|p| p.p = 1);
        d.commit(l, None, &[]);
        for mode in [PageTransition::Slide, PageTransition::Cube, PageTransition::Cards, PageTransition::Fade] {
            d.settings.animation.page_transition = mode;
            d.set_page(&g.monitor_id, 1);
            run(&mut d, &format!("page {mode:?}"), 280);
            run(&mut d, "", 900);
            d.set_page(&g.monitor_id, 0);
            run(&mut d, "", 900);
        }
    }

    /// Film strips of everything that moves, from the state in FE_FILM_STATE into the folder FE_FILM_OUT.
    /// Never shows or reads the real screen. `cargo test --lib film -- --ignored`
    #[test]
    #[ignore]
    fn film() {
        let out = std::env::var("FE_FILM_OUT").unwrap();
        let b = env::virtual_bounds();
        let k = env::monitors().first().map_or(1.0, |m| m.scale);
        let wall = wall(b.width, b.height);
        let whole = RectF::new(0.0, 0.0, b.width as f64, b.height as f64);
        let mut d = real_desk();
        let step = |d: &mut Desk, ms: i64| {
            d.skew += ms;
            d.tick();
        };
        let group = d.layout.folders.values().max_by_key(|f| f.children.len()).map(|f| f.id.clone()).unwrap();
        let tile = d.icon_box(&group).unwrap();
        for style in [OpenStyle::Zoom, OpenStyle::Flip, OpenStyle::Blur] {
            d.settings.animation.open_style = style;
            let mut s = Strip { wall: wall.clone(), cut: whole, frames: Vec::new() };
            d.open_folder(&group);
            // the blurred wall, as `look_behind` makes it
            let small = wall.shrunk(8);
            let none = Bitmap { px: vec![0; small.px.len()], ..small.clone() };
            let veil = |sigma: f64, sat: f64| {
                let mut b = small.frosted(&none, |_, _| false, sigma * k / 8.0, sat);
                b.px.iter_mut().for_each(|p| *p = super::super::paint::scale(*p, 189) | 0xff00_0000);
                Veil { small: b, scale: 8.0, x: 0.0, y: 0.0 }
            };
            d.fx.behind = Some(veil(26.0, 1.3));
            d.panel.as_mut().unwrap().glass = Some(veil(36.0, 1.7));
            for ms in [0, 50, 50, 50, 70, 500] {
                step(&mut d, ms);
                s.shoot(&mut d);
            }
            d.close_panel();
            for ms in [50, 60, 70] {
                step(&mut d, ms);
                s.shoot(&mut d);
            }
            step(&mut d, 2000);
            d.settle();
            s.save(format!("{out}/open-{style:?}.png").to_lowercase(), 3);
        }

        // hovering, then dragging an icon onto another one
        let g = grid::primary_grid(&d.grids).unwrap().clone();
        let ids: Vec<String> = d.layout.placements.iter().filter(|(id, p)| !model::is_folder_id(id) && p.c < 3).map(|(id, _)| id.clone()).take(2).collect();
        let (a, z) = (d.icon_box(&ids[0]).unwrap(), d.icon_box(&ids[1]).unwrap());
        let cut = RectF::new(0.0, 0.0, (g.cell_w * 6.0 * k).min(700.0), (z.y.max(a.y).max(tile.y).min(500.0) + 140.0) * k);
        let mut s = Strip { wall: wall.clone(), cut, frames: Vec::new() };
        let mid = |r: RectF| (r.x + r.w / 2.0, r.y + r.h / 2.0);
        for effect in [HoverEffect::Lift, HoverEffect::Glow, HoverEffect::Tilt] {
            d.settings.animation.hover = effect;
            d.mouse_move(mid(a).0 + 12.0, mid(a).1 - 8.0, false);
            d.settle();
            step(&mut d, 400);
            s.shoot(&mut d);
            d.mouse_leave();
            d.settle();
            step(&mut d, 400);
        }
        d.mouse_down(mid(a).0, mid(a).1, false, false);
        d.mouse_move(mid(a).0 + 20.0, mid(a).1 + 10.0, false);
        d.settle();
        d.mouse_move(150.0, 60.0, false);
        step(&mut d, 400);
        s.shoot(&mut d);
        for ms in [60, 400] {
            d.mouse_move(mid(z).0 + 6.0, mid(z).1 + 6.0, false);
            d.settle();
            step(&mut d, ms);
            s.shoot(&mut d);
        }
        d.mouse_move(200.0, 120.0, false);
        step(&mut d, 400);
        d.mouse_up(200.0, 120.0);
        for ms in [40, 60, 500] {
            d.settle();
            step(&mut d, ms);
            s.shoot(&mut d);
        }
        s.save(format!("{out}/drag.png"), 3);

        // the icons being edited, with their sizes
        d.settings.labels.show_size = true;
        d.enter_editing();
        let mut s = Strip { wall: wall.clone(), cut: RectF::new(0.0, 0.0, b.width as f64, 560.0), frames: Vec::new() };
        step(&mut d, 400);
        s.shoot(&mut d);
        s.save(format!("{out}/edit.png"), 1);
        d.leave_editing();

        // pages
        for mode in [PageTransition::Slide, PageTransition::Cube, PageTransition::Cards] {
            let mut d = real_desk();
            d.settings.animation.page_transition = mode;
            let mut l = d.layout.clone();
            l.placements.values_mut().filter(|p| p.c > 10).for_each(|p| p.p = 1);
            d.commit(l, None, &[]);
            d.settle();
            let mut s = Strip { wall: wall.clone(), cut: whole, frames: Vec::new() };
            d.turn_page(&g.monitor_id, 1);
            for ms in [0, 70, 60, 90, 700] {
                d.settle();
                step(&mut d, ms);
                s.shoot(&mut d);
            }
            s.save(format!("{out}/page-{mode:?}.png").to_lowercase(), 3);
        }
    }
}
