//! The small windows around the native desktop: the open group, the dragged icon, a short message and
//! a name being edited. Each is as large as what it shows and only exists while it is needed.

use std::cell::{Cell, RefCell};
use std::thread::LocalKey;

use windows::core::{w, HSTRING, PCWSTR};
use windows::Win32::Foundation::{COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM};
use windows::Win32::Graphics::Dwm::{
    DwmGetWindowAttribute, DwmSetWindowAttribute, DWMWA_BORDER_COLOR, DWMWA_CLOAKED, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUNDSMALL,
};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::EM_SETSEL;
use windows::Win32::UI::Input::KeyboardAndMouse::{SetFocus, VK_ESCAPE, VK_RETURN};
use windows::Win32::UI::Shell::{DefSubclassProc, SetWindowSubclass};
use windows::Win32::UI::WindowsAndMessaging::*;

use super::anim::{Curve, Motion};
use super::desk::{Desk, Edit};
use super::live::Veil;
use super::paint::{rgba, scale, Area, Bitmap, Canvas, Edge, Fill, Place, RectF};
use super::settings::{label_font, spring, Rgba};
use super::text::{self, Align, Font};
use super::window::{peek, scale_of, to_screen, with, TIMER_DRAG, TIMER_TOAST};
use crate::{desktop_window, env};

pub const CLASS: PCWSTR = w!("FolderExplorerLayer");
const UI_FONT: &str = "Segoe UI Variable Text";
const TOAST_MS: u32 = 6000;
/// a notice lies on the desktop, under the apps: it waits to be seen
const NOTICE_MS: u32 = 10 * 60_000;

type Slot = LocalKey<Cell<HWND>>;

thread_local! {
    pub static PANEL: Cell<HWND> = const { Cell::new(HWND(std::ptr::null_mut())) };
    pub static GHOST: Cell<HWND> = const { Cell::new(HWND(std::ptr::null_mut())) };
    pub static TOAST: Cell<HWND> = const { Cell::new(HWND(std::ptr::null_mut())) };
    static EDIT: RefCell<Option<(HWND, Edit)>> = const { RefCell::new(None) };
    /// the message on the screen: its picture, where it goes, and how far it has come in
    static MESSAGE: RefCell<Option<(Bitmap, POINT, Motion)>> = const { RefCell::new(None) };
    /// the message is a notice: it can be clicked
    static NOTICE: Cell<bool> = const { Cell::new(false) };
    /// from the dragged icon's window corner to the pointer (device px)
    static GRIP: Cell<(i32, i32)> = const { Cell::new((0, 0)) };
}

fn instance() -> Option<HINSTANCE> {
    unsafe { GetModuleHandleW(None) }.ok().map(Into::into)
}

/// The window of a slot, made when it isn't there. With an owner it stays right above that window.
fn layer(slot: &'static Slot, ex: WINDOW_EX_STYLE, owner: Option<HWND>) -> HWND {
    let h = slot.get();
    if !h.is_invalid() {
        return h;
    }
    let ex = WS_EX_LAYERED | WS_EX_TOOLWINDOW | ex;
    let h = unsafe { CreateWindowExW(ex, CLASS, w!("Folder Explorer"), WS_POPUP, 0, 0, 1, 1, owner, None, instance(), None) }.unwrap_or_default();
    slot.set(h);
    h
}

pub fn destroy(slot: &'static Slot) {
    let h = slot.replace(HWND::default());
    if !h.is_invalid() {
        unsafe {
            let _ = DestroyWindow(h);
        }
    }
}

/// Hands the canvas to a layered window: all of it, or only the `dirty` part.
pub fn present(hwnd: HWND, c: &Canvas, at: Option<POINT>, dirty: Option<Area>, alpha: u8) {
    let size = SIZE { cx: c.w, cy: c.h };
    let src = POINT::default();
    let blend = BLENDFUNCTION { BlendOp: AC_SRC_OVER as u8, BlendFlags: 0, SourceConstantAlpha: alpha, AlphaFormat: AC_SRC_ALPHA as u8 };
    let dirty = dirty.map(|a| RECT { left: a.l, top: a.t, right: a.r, bottom: a.b });
    let info = UPDATELAYEREDWINDOWINFO {
        cbSize: std::mem::size_of::<UPDATELAYEREDWINDOWINFO>() as u32,
        hdcSrc: c.dc,
        pptDst: at.as_ref().map_or(std::ptr::null(), |p| p),
        psize: &size,
        pptSrc: &src,
        pblend: &blend,
        dwFlags: ULW_ALPHA,
        prcDirty: dirty.as_ref().map_or(std::ptr::null(), |r| r),
        ..Default::default()
    };
    unsafe {
        let _ = UpdateLayeredWindowIndirect(hwnd, &info);
    }
}

// ---------------------------------------------------------------- the open group

/// How many times smaller the blurred screen is kept: it has no detail to lose.
const SMALL: i32 = 8;

/// The windows over our desktop that hide it (device px of the desktop window).
fn apps_above(hwnd: HWND, origin: (i32, i32)) -> Vec<Area> {
    let mut out = Vec::new();
    let mut h = hwnd;
    unsafe {
        while let Ok(next) = GetWindow(h, GW_HWNDPREV) {
            h = next;
            let ex = GetWindowLongPtrW(h, GWL_EXSTYLE) as u32;
            // overlays the mouse goes through (a game bar, a screen filter) hide nothing
            let overlay = WS_EX_TRANSPARENT.0 | WS_EX_LAYERED.0;
            if !IsWindowVisible(h).as_bool() || IsIconic(h).as_bool() || ex & overlay == overlay {
                continue;
            }
            let mut cloaked = 0u32;
            let _ = DwmGetWindowAttribute(h, DWMWA_CLOAKED, &mut cloaked as *mut u32 as *mut _, 4);
            let mut r = RECT::default();
            if cloaked == 0 && GetWindowRect(h, &mut r).is_ok() {
                out.push(Area { l: r.left - origin.0, t: r.top - origin.1, r: r.right - origin.0, b: r.bottom - origin.1 });
            }
        }
    }
    out
}

/// A part of the screen as it is (device px of the desktop window).
fn grab(a: Area, origin: (i32, i32)) -> Option<Bitmap> {
    let mut c = Canvas::new(a.r - a.l, a.b - a.t)?;
    let ok = unsafe {
        let screen = GetDC(None);
        let ok = BitBlt(c.dc, 0, 0, c.w, c.h, Some(screen), a.l + origin.0, a.t + origin.1, SRCCOPY).is_ok();
        ReleaseDC(None, screen);
        let _ = GdiFlush();
        ok
    };
    ok.then(|| c.picture())
}

/// Takes the picture an open group lies on: what is behind it, blurred, once for the desktop (behind
/// the apps) and once for the card (over them), both without our own icons, which give way. A picture of
/// one moment, so it costs nothing while the group stays open.
fn look_behind(hwnd: HWND) {
    let origin = desktop_window::window_origin();
    let origin = (origin.x, origin.y);
    let apps = apps_above(hwnd, origin);
    peek(|d| {
        let (Some(geo), k) = (d.panel_geometry(), d.look.k) else { return };
        let middle = (geo.card.x + geo.card.w / 2.0, geo.card.y + geo.card.h / 2.0);
        let Some(g) = super::grid::grid_at(&d.grids, middle.0, middle.1).cloned() else { return };
        let screen = d.look.rect(g.left, g.top, g.width, g.height).bounds().intersect(Area { l: 0, t: 0, r: d.w, b: d.h });
        let Some(picture) = grab(screen, origin) else { return };
        let ours = Canvas::new(d.w, d.h).map(|mut c| {
            c.set_clip(screen);
            d.draw(&mut c);
            c.cut(screen)
        });
        let Some(ours) = ours else { return };
        let (mut picture, mut ours) = (picture.shrunk(SMALL), ours.shrunk(SMALL));
        let covered = |x: i32, y: i32| {
            let (x, y) = (screen.l + x * SMALL + SMALL / 2, screen.t + y * SMALL + SMALL / 2);
            apps.iter().any(|a| x >= a.l && x < a.r && y >= a.t && y < a.b)
        };
        let hidden: Vec<bool> = (0..picture.px.len() as i32).map(|i| covered(i % picture.w, i / picture.w)).collect();
        let free = hidden.iter().filter(|h| !**h).count();
        // a wallpaper of our own is opaque: nothing shines through it, so it is what is behind
        if let Some(wall) = d.has_wall(&g.monitor_id).then(|| d.wall_picture(screen, SMALL)).flatten().filter(|w| w.px.len() == picture.px.len()) {
            picture.px.iter_mut().zip(&wall.px).zip(&hidden).filter(|(_, h)| !**h).for_each(|((p, w), _)| *p = *w);
            ours.px.fill(0);
        }
        let veil = |small: Bitmap| Veil { small, scale: SMALL as f64, x: screen.l as f64, y: screen.t as f64 };
        let dark = 255 - (d.fx.dim * 255.0) as u32;
        let dimmed = |mut b: Bitmap| {
            b.px.iter_mut().for_each(|p| *p = scale(*p, dark) | 0xff00_0000);
            b
        };
        // where an app lies over the desktop nobody sees our icons; the desktop there can't be seen either
        if geo.ios && free * 50 > hidden.len() {
            let w = picture.w;
            let wall = picture.frosted(&ours, |x, y| hidden[(y * w + x) as usize], 26.0 * k / SMALL as f64, 1.3);
            d.fx.behind = Some(veil(dimmed(wall)));
        }
        ours.px.iter_mut().zip(&hidden).filter(|(_, h)| **h).for_each(|(p, _)| *p = 0);
        let glass = picture.frosted(&ours, |_, _| false, d.settings.transparency.panel_blur * k / SMALL as f64, 1.7);
        if let Some(p) = &mut d.panel {
            p.glass = Some(veil(dimmed(glass)));
        }
    });
}

/// What the open group's window needs.
#[derive(Clone, Copy, PartialEq, PartialOrd)]
pub enum Todo {
    Nothing,
    /// only its place or opacity changed
    Move,
    Draw,
    /// it just opened: look at what is behind it and come to the front
    Open,
}

/// Draws the open group (or the one that is closing); without either its window goes.
pub fn show_panel(todo: Todo) {
    let hwnd = desktop_window::desktop_hwnd();
    if todo == Todo::Open && peek(|d| !d.fx.calm && d.fan().is_none()) == Some(true) {
        look_behind(hwnd);
    }
    let Some(Some(f)) = peek(|d| d.panel_frame(todo >= Todo::Draw)) else { return destroy(&PANEL) };
    let o = desktop_window::window_origin();
    let h = layer(&PANEL, WINDOW_EX_STYLE(0), None);
    present(h, &f.canvas, Some(POINT { x: o.x + f.x, y: o.y + f.y }), None, 255);
    if todo == Todo::Open {
        unsafe {
            let _ = SetWindowPos(h, Some(HWND_TOP), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_SHOWWINDOW);
            let _ = SetForegroundWindow(h);
        }
    }
}

// ---------------------------------------------------------------- the dragged icon

/// Draws the dragged icon under the pointer.
pub fn show_ghost() {
    let Some(Some((c, grip))) = peek(Desk::ghost_frame) else { return };
    GRIP.set(grip);
    let fresh = GHOST.get().is_invalid();
    let h = layer(&GHOST, WS_EX_TRANSPARENT | WS_EX_NOACTIVATE | WS_EX_TOPMOST, None);
    let p = cursor();
    present(h, &c, Some(POINT { x: p.x - grip.0, y: p.y - grip.1 }), None, 255);
    if fresh {
        unsafe {
            let _ = ShowWindow(h, SW_SHOWNOACTIVATE);
            SetTimer(Some(desktop_window::desktop_hwnd()), TIMER_DRAG, 30, None);
        }
    }
}

pub fn move_ghost() {
    let h = GHOST.get();
    if !h.is_invalid() {
        let (p, (gx, gy)) = (cursor(), GRIP.get());
        unsafe {
            let _ = SetWindowPos(h, None, p.x - gx, p.y - gy, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE);
        }
    }
}

pub fn cursor() -> POINT {
    let mut p = POINT::default();
    unsafe {
        let _ = GetCursorPos(&mut p);
    }
    p
}

// ---------------------------------------------------------------- messages

/// The message's window: over everything and not there for the mouse, or (a notice) on the desktop.
fn toast_window() -> HWND {
    if NOTICE.get() {
        layer(&TOAST, WS_EX_NOACTIVATE, Some(desktop_window::desktop_hwnd()))
    } else {
        layer(&TOAST, WS_EX_TRANSPARENT | WS_EX_NOACTIVATE | WS_EX_TOPMOST, None)
    }
}

pub fn is_notice(hwnd: HWND) -> bool {
    NOTICE.get() && !hwnd.is_invalid() && hwnd == TOAST.get()
}

/// A short message at the bottom of the main screen; a `notice` can be clicked.
pub fn show_toast(message: &str, notice: bool) {
    let hwnd = desktop_window::desktop_hwnd();
    let k = scale_of(hwnd);
    let Some(m) = env::monitors().into_iter().next() else { return };
    let dark = peek(|d| d.look.theme.dark).unwrap_or(true);
    let glyphs = text::render(message, &Font::new(UI_FONT, 13.0 * k, 400, 19.0 * k), 520.0 * k, 3, Align::Center);
    let (pad_x, pad_y, room) = ((18.0 * k) as i32, (11.0 * k) as i32, (24.0 * k) as i32);
    let Some(mut c) = Canvas::new(glyphs.w + (pad_x + room) * 2, glyphs.h + (pad_y + room) * 2) else { return };
    c.clear(0);
    let card = RectF::new(room as f64, room as f64, (glyphs.w + pad_x * 2) as f64, (glyphs.h + pad_y * 2) as f64);
    let radius = 12.0 * k;
    c.box_shadow(card, radius, 6.0 * k, 22.0 * k, rgba(0, 0, 0, 0.4));
    let (bg, fg) = if dark { (rgba(36, 36, 40, 0.97), rgba(245, 245, 247, 1.0)) } else { (rgba(250, 250, 252, 0.97), rgba(28, 28, 30, 1.0)) };
    c.fill_round(card, radius, Fill::Solid(bg));
    c.ring(card, radius, k.round().max(1.0), scale(fg, 36));
    c.text(&glyphs, room + pad_x, room + pad_y, fg);
    let at = POINT { x: m.work.x + (m.work.width - c.w) / 2, y: m.work.y + m.work.height - c.h - (6.0 * k) as i32 };
    let (now, curve) = peek(|d| (d.clock(), Curve::from(spring(&d.motion(), 0.35, 0.2)))).unwrap_or((0.0, Curve::Jump));
    if NOTICE.replace(notice) != notice {
        destroy(&TOAST);
    }
    MESSAGE.set(Some((c.picture(), at, Motion::run(0.0, 1.0, curve, now))));
    draw_toast(now);
    unsafe {
        let h = toast_window();
        if notice {
            // right above the desktop: a new window would come in over the apps
            let above = GetWindow(hwnd, GW_HWNDPREV).unwrap_or(HWND_TOP);
            let _ = SetWindowPos(h, Some(above), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOOWNERZORDER | SWP_SHOWWINDOW);
        } else {
            let _ = ShowWindow(h, SW_SHOWNOACTIVATE);
        }
        SetTimer(Some(hwnd), TIMER_TOAST, if notice { NOTICE_MS } else { TOAST_MS }, None);
    }
}

/// The message has been there long enough.
pub fn end_toast() {
    let Some((now, curve)) = peek(|d| (d.clock(), Curve::from(spring(&d.motion(), 0.35, 0.2)))) else { return };
    MESSAGE.with_borrow_mut(|m| {
        if let Some(m) = m {
            m.2.go(0.0, curve, now);
        }
    });
    draw_toast(now);
}

/// A message is coming or going.
pub fn toast_moving(now: f64) -> bool {
    MESSAGE.with_borrow(|m| m.as_ref().is_some_and(|m| m.2.fresh(now) || m.2.to == 0.0))
}

/// Draws the message as far as it has come: it rises and grows a little; gone = its window goes too.
pub fn draw_toast(now: f64) {
    let drawn = MESSAGE.with_borrow(|m| {
        let (b, at, t) = m.as_ref()?;
        if t.to == 0.0 && t.done(now) {
            return None;
        }
        let (v, k) = (t.at(now), scale_of(desktop_window::desktop_hwnd()));
        // (from below when it comes, only half as far when it goes)
        let (rise, small) = if t.to == 1.0 { (16.0, 0.04) } else { (8.0, 0.02) };
        let mut c = Canvas::new(b.w, b.h)?;
        c.clear(0);
        let middle = (b.w as f64 / 2.0, b.h as f64 / 2.0);
        c.warp(b, &Place::flat(middle, middle, 1.0 - small * (1.0 - v), 0.0), (v.clamp(0.0, 1.0) * 255.0) as u32, Edge::Clear);
        Some((c, POINT { x: at.x, y: at.y + ((1.0 - v) * rise * k).round() as i32 }))
    });
    match drawn {
        Some((c, at)) => present(toast_window(), &c, Some(at), None, 255),
        None => {
            MESSAGE.set(None);
            destroy(&TOAST);
        }
    }
}

// ---------------------------------------------------------------- names

/// The box a name is edited in: dark, with a border in the accent colour, over the label.
pub fn start_edit(e: Edit) {
    finish_edit(true);
    let k = scale_of(desktop_window::desktop_hwnd());
    let at = to_screen(e.at.x, e.at.y);
    let px = |v: f64| (v * k).round() as i32;
    let (w, h) = (px(e.at.w), px(e.at.h));
    let (family, accent) = peek(|d| (label_font(&d.settings.labels.font), d.look.theme.accent)).unwrap_or((None, Rgba::new(59, 130, 246, 1.0)));
    let family = family.filter(|_| e.font.1 == 400).unwrap_or_else(|| UI_FONT.into());
    let style = WS_CHILD | WS_VISIBLE | WINDOW_STYLE((if e.centred { ES_CENTER } else { ES_LEFT } | ES_MULTILINE | ES_AUTOVSCROLL) as u32);
    unsafe {
        let Ok(host) = CreateWindowExW(WS_EX_TOOLWINDOW | WS_EX_TOPMOST, CLASS, w!("Folder Explorer"), WS_POPUP, at.x, at.y, w, h, None, None, instance(), None) else { return };
        let border = COLORREF(accent.r as u32 | (accent.g as u32) << 8 | (accent.b as u32) << 16);
        let _ = DwmSetWindowAttribute(host, DWMWA_BORDER_COLOR, &border as *const _ as *const _, 4);
        let _ = DwmSetWindowAttribute(host, DWMWA_WINDOW_CORNER_PREFERENCE, &DWMWCP_ROUNDSMALL as *const _ as *const _, 4);
        let (side, above) = (px(4.0), px(2.0));
        let Ok(edit) = CreateWindowExW(WINDOW_EX_STYLE(0), w!("EDIT"), &HSTRING::from(&e.name), style, side, above, w - 2 * side, h - 2 * above, Some(host), None, instance(), None) else {
            let _ = DestroyWindow(host);
            return;
        };
        let font = CreateFontW(
            -px(e.font.0),
            0,
            0,
            0,
            e.font.1 as i32,
            0,
            0,
            0,
            DEFAULT_CHARSET,
            OUT_TT_PRECIS,
            CLIP_DEFAULT_PRECIS,
            FONT_QUALITY(CLEARTYPE_NATURAL_QUALITY as u8),
            0,
            &HSTRING::from(family),
        );
        SendMessageW(edit, WM_SETFONT, Some(WPARAM(font.0 as usize)), Some(LPARAM(0)));
        let _ = SetWindowSubclass(edit, Some(edit_proc), 1, font.0 as usize);
        SendMessageW(edit, EM_SETSEL, Some(WPARAM(0)), Some(LPARAM(e.select as isize)));
        EDIT.with(|x| *x.borrow_mut() = Some((edit, e)));
        let _ = ShowWindow(host, SW_SHOW);
        let _ = SetForegroundWindow(host);
        let _ = SetFocus(Some(edit));
    }
}

/// rgb(20, 20, 24), as GDI writes it
const EDIT_BACK: COLORREF = COLORREF(0x0018_1414);

/// The name box paints itself (`WM_ERASEBKGND`) or asks for its colours (`WM_CTLCOLOREDIT`).
pub fn edit_colors(host: HWND, msg: u32, dc: HDC) -> LRESULT {
    thread_local! {
        static BACK: HBRUSH = unsafe { CreateSolidBrush(EDIT_BACK) };
    }
    let back = BACK.with(|b| *b);
    unsafe {
        if msg == WM_ERASEBKGND {
            let mut r = RECT::default();
            let _ = GetClientRect(host, &mut r);
            FillRect(dc, &r, back);
            return LRESULT(1);
        }
        SetTextColor(dc, COLORREF(0x00ff_ffff));
        SetBkColor(dc, EDIT_BACK);
    }
    LRESULT(back.0 as isize)
}

/// Closes the edit box; taken out of its slot first, so losing the focus doesn't finish it twice.
pub fn finish_edit(save: bool) {
    let Some((h, e)) = EDIT.with(|x| x.borrow_mut().take()) else { return };
    let mut buf = vec![0u16; 512];
    let n = unsafe {
        let n = GetWindowTextW(h, &mut buf) as usize;
        let _ = DestroyWindow(GetAncestor(h, GA_ROOT));
        n
    };
    if save {
        // a name is one line
        let name = String::from_utf16_lossy(&buf[..n]).replace(['\r', '\n'], " ");
        with(|d| d.commit_rename(&e.id, &name));
    }
}

unsafe extern "system" fn edit_proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM, _id: usize, font: usize) -> LRESULT {
    match msg {
        WM_KEYDOWN if wp.0 as u16 == VK_RETURN.0 || wp.0 as u16 == VK_ESCAPE.0 => {
            finish_edit(wp.0 as u16 == VK_RETURN.0);
            return LRESULT(0);
        }
        WM_CHAR if wp.0 == 13 || wp.0 == 27 => return LRESULT(0),
        WM_KILLFOCUS => finish_edit(true),
        WM_NCDESTROY => {
            let _ = DeleteObject(HGDIOBJ(font as *mut _));
        }
        _ => {}
    }
    DefSubclassProc(h, msg, wp, lp)
}
