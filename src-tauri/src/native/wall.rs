//! The desktop's own wallpaper (Wallpaper.tsx): a colour, a gradient, a picture or Windows' own picture
//! blurred, per page and for the night, drifting with the pages. Without one the window is clear and
//! Windows' shows. Pictures are made on a worker thread, as large as they are shown. Also the accent
//! colour taken from whatever wallpaper there is.

use std::cell::RefCell;
use std::collections::HashMap;

use super::anim::{Curve, Motion, EASE_OUT};
use super::decode;
use super::desk::{Desk, Do};
use super::grid::{self, GridInfo};
use super::paint::{rgba, Area, Bitmap, Canvas, Edge, Fill, Place, RectF};
use super::scene;
use super::settings::{effective_accent, parse_color, tween, Rgba};
use super::types::*;
use super::{model, visual};
use crate::wallpaper::WallpaperInfo;

const DAY_MS: i64 = 24 * 60 * 60_000;
/// How many times smaller the blurred copy behind see-through boxes is.
const SMALL: i32 = 8;

#[derive(Clone, Debug, PartialEq)]
pub enum Paint {
    Color(Rgba),
    Gradient { from: Rgba, to: Rgba, angle: f64 },
    /// `position` as in `WallpaperInfo`; the box it fills, from the picture's corner (device px)
    Image { path: String, position: &'static str, back: Rgba, area: visual::Area },
}

/// A wallpaper to make: its size (device px) and how much it is blurred (device px, a Gaussian's sigma).
#[derive(Clone, Debug, PartialEq)]
pub struct Job {
    pub monitor: String,
    pub key: String,
    paint: Paint,
    w: i32,
    h: i32,
    blur: f64,
}

#[derive(Default)]
struct Shown {
    /// what it should be; "" = Windows' own
    want: String,
    now: Option<Bitmap>,
    old: Option<Bitmap>,
    fade: Option<Motion>,
    dim: Option<Motion>,
    /// CSS px it moves per page
    step: f64,
    /// blurred small copies by blur (tenths of a px)
    frosts: RefCell<HashMap<(u32, u32), Bitmap>>,
}

impl Walls {
    pub fn accent(&self) -> Option<&str> {
        self.accent.as_deref()
    }
}

#[derive(Default)]
pub struct Walls {
    infos: Vec<WallpaperInfo>,
    known: bool,
    night: bool,
    /// last local midnight (ms, like `Desk::now`)
    midnight: i64,
    by_monitor: HashMap<String, Shown>,
    accent_from: String,
    accent: Option<String>,
}

fn gradient(w: i32, h: i32, from: Rgba, to: Rgba, angle: f64) -> Bitmap {
    // CSS: 0deg = to the top, clockwise; the corners get the pure colours
    let (s, c) = angle.to_radians().sin_cos();
    let (hw, hh) = (w as f64 / 2.0, h as f64 / 2.0);
    let long = (w as f64 * s).abs() + (h as f64 * c).abs();
    let mix = |a: u8, b: u8, t: f64| a as f64 + (b as f64 - a as f64) * t;
    let mut px = Vec::with_capacity((w * h) as usize);
    for y in 0..h {
        for x in 0..w {
            let d = (x as f64 + 0.5 - hw) * s - (y as f64 + 0.5 - hh) * c;
            let t = (d / long.max(1e-6) + 0.5).clamp(0.0, 1.0);
            // a little noise of the position, so wide gradients show no bands
            let grain = (((x * 7 + y * 13) & 15) as f64 - 7.5) / 16.0;
            let v = |a, b| (mix(a, b, t) + grain + 0.5).clamp(0.0, 255.0) as u32;
            px.push(0xff00_0000 | v(from.r, to.r) << 16 | v(from.g, to.g) << 8 | v(from.b, to.b));
        }
    }
    Bitmap { w, h, px }
}

impl Job {
    /// Makes the picture (worker thread, COM apartment).
    pub fn run(&self) -> Option<Bitmap> {
        let (w, h) = (self.w, self.h);
        let sharp = match &self.paint {
            Paint::Color(c) => Bitmap { w, h, px: vec![scene::px(Rgba { a: 1.0, ..*c }); (w * h) as usize] },
            Paint::Gradient { from, to, angle } => gradient(w, h, *from, *to, *angle),
            Paint::Image { path, position, back, area } => {
                let mut at = *area;
                let tile = *position == "tile";
                let b = decode::picture(path, |iw, ih| {
                    if !tile {
                        at = visual::wallpaper_rect(position, iw, ih, *area);
                        return (at.w.round() as i32, at.h.round() as i32);
                    }
                    (iw as i32, ih as i32)
                })?;
                let mut c = Canvas::new(w, h)?;
                c.clear(scene::px(Rgba { a: 1.0, ..*back }));
                if tile {
                    for y in (0..h).step_by(b.h as usize) {
                        for x in (0..w).step_by(b.w as usize) {
                            c.blit(&b, x, y, 255);
                        }
                    }
                } else {
                    c.blit(&b, at.x.round() as i32, at.y.round() as i32, 255);
                }
                c.picture()
            }
        };
        if self.blur < 0.3 || !matches!(self.paint, Paint::Image { .. }) {
            return Some(sharp);
        }
        // a strong blur needs no detail: made small, blurred and drawn large again
        let n = ((self.blur / 3.0) as i32).clamp(1, 8);
        let small = sharp.shrunk(n).blurred(self.blur / n as f64);
        let mut c = Canvas::new(w, h)?;
        c.clear(0xff00_0000);
        c.warp(&small, &Place::of(|x, y| [x * w as f64 / small.w as f64, y * h as f64 / small.h as f64, 1.0]), 255, Edge::Same);
        Some(c.picture())
    }
}

/// The accent a picture gives.
pub fn accent_of(path: &str) -> Option<String> {
    let b = decode::picture(path, |_, _| (64, 64))?;
    let bytes: Vec<u8> = b.px.iter().flat_map(|p| [(p >> 16) as u8, (p >> 8) as u8, *p as u8, (p >> 24) as u8]).collect();
    visual::dominant_color(&bytes)
}

impl Desk {
    /// The accent colour in use: the user's, or the wallpaper's.
    pub fn accent(&self) -> &str {
        effective_accent(&self.settings, self.walls.accent.as_deref())
    }

    /// What Windows' wallpapers are (read again whenever they change).
    pub fn set_wallpapers(&mut self, infos: Vec<WallpaperInfo>) {
        self.walls.infos = infos;
        self.walls.known = true;
        self.touch_all();
    }

    /// The last local midnight; day and night are counted from it.
    pub fn set_midnight(&mut self, at: i64) {
        self.walls.midnight = at;
        self.touch_all();
    }

    fn day_ms(&self) -> i64 {
        (self.now() - self.walls.midnight).rem_euclid(DAY_MS)
    }

    /// When day and night change next.
    pub fn next_switch(&self) -> Option<i64> {
        let n = &self.settings.wallpaper.day_night;
        let next = visual::ms_to_next_switch(self.day_ms(), &n.day_start, &n.night_start).filter(|_| n.enabled)?;
        Some(self.now() + next + 250)
    }

    fn info_of(&self, monitor: &str) -> Option<&WallpaperInfo> {
        self.walls.infos.iter().find(|w| w.monitor_id == monitor).or_else(|| self.walls.infos.first())
    }

    /// The picture a monitor should show now and the px it moves per page; None = Windows' own.
    fn wanted_wall(&self, g: &GridInfo, spec: &WallpaperSpec) -> Option<(Job, f64)> {
        let info = self.info_of(&g.monitor_id);
        if !visual::draws_wallpaper(spec, info.is_some_and(|i| i.live), false) {
            return None;
        }
        let k = self.look.k;
        let pages = model::page_count(&self.layout, &g.monitor_id).max(self.page(&g.monitor_id) + 1) as usize;
        let step = if self.settings.animation.parallax { visual::parallax_step(g.width, pages) } else { 0.0 };
        let wide = g.width + step * (pages as f64 - 1.0);
        let (w, h) = ((wide * k).round() as i32, (g.height * k).round() as i32);
        let all = visual::Area { x: 0.0, y: 0.0, w: w as f64, h: h as f64 };
        let paint = match spec.source {
            WallpaperSource::Color => Paint::Color(parse_color(&spec.color)),
            WallpaperSource::Gradient => Paint::Gradient { from: parse_color(&spec.gradient.from), to: parse_color(&spec.gradient.to), angle: spec.gradient.angle },
            WallpaperSource::Image => Paint::Image { path: spec.image.clone()?, position: "fill", back: Rgba::new(0, 0, 0, 1.0), area: all },
            WallpaperSource::Windows => {
                let i = info?;
                // "span": one picture across all monitors
                let area = if i.position == "span" {
                    let (l, t) = self.grids.values().fold((f64::MAX, f64::MAX), |a, g| (a.0.min(g.left), a.1.min(g.top)));
                    let (r, b) = self.grids.values().fold((f64::MIN, f64::MIN), |a, g| (a.0.max(g.left + g.width), a.1.max(g.top + g.height)));
                    visual::Area { x: (l - g.left) * k, y: (t - g.top) * k, w: (r - l) * k, h: (b - t) * k }
                } else {
                    all
                };
                let back = parse_color(&i.color);
                match &i.path {
                    Some(p) => Paint::Image { path: p.clone(), position: i.position, back, area },
                    None => Paint::Color(back),
                }
            }
        };
        let version = info.filter(|_| spec.source == WallpaperSource::Windows).map_or("", |i| &i.version);
        let blur = spec.blur * k;
        let key = format!("{paint:?}|{w}x{h}|{blur}|{version}");
        Some((Job { monitor: g.monitor_id.clone(), key, paint, w, h, blur }, step))
    }

    /// Asks for the wallpapers that should be there now and fades to them. Part of `settle`.
    pub fn settle_walls(&mut self, a: &AnimationSettings, first: bool) {
        let n = &self.settings.wallpaper.day_night;
        self.walls.night = n.enabled && visual::is_night(self.day_ms(), &n.day_start, &n.night_start);
        let now = self.fx.now;
        let curve = if first { Curve::Jump } else { Curve::css(tween(a, 0.45), EASE_OUT) };
        let grids: Vec<GridInfo> = self.grids.values().cloned().collect();
        for g in &grids {
            let wp = &self.settings.wallpaper;
            let spec = visual::wallpaper_for(wp, &g.monitor_id, self.page(&g.monitor_id), self.walls.night).spec;
            // what Windows shows isn't known yet
            let wait = spec.source == WallpaperSource::Windows && !self.walls.known;
            let (dim, wanted) = (spec.dim, if wait { None } else { self.wanted_wall(g, spec) });
            let (want, step) = wanted.as_ref().map_or((String::new(), 0.0), |(j, step)| (j.key.clone(), *step));
            let s = self.walls.by_monitor.entry(g.monitor_id.clone()).or_default();
            let mut changed = s.dim.get_or_insert(Motion::rest(dim)).go(dim, curve, now);
            if s.want != want {
                s.want = want;
                match wanted {
                    Some((job, _)) => self.todo.push(Do::MakeWall(job)),
                    None => {
                        s.old = s.now.take();
                        s.frosts.get_mut().clear();
                        s.fade = s.old.is_some().then(|| Motion::run(1.0, 0.0, curve, now));
                        changed = true;
                    }
                }
            }
            if s.now.is_some() && !s.want.is_empty() && s.step != step {
                s.step = step;
                changed = true;
            }
            if s.fade.is_some_and(|f| f.done(now)) && (s.old.is_some() || s.fade.is_some()) {
                s.old = None;
                s.fade = None;
                changed = true;
            }
            if changed {
                self.touch_all();
            }
        }
        self.walls.by_monitor.retain(|m, _| grids.iter().any(|g| g.monitor_id == *m));
        self.settle_accent();
    }

    /// A picture is ready; None = it couldn't be made (Windows' own stays).
    pub fn wall_made(&mut self, monitor: &str, key: &str, picture: Option<Bitmap>) {
        self.wake();
        let (now, a) = (self.fx.now, self.motion());
        let g = self.grids.get(monitor).cloned();
        let step = g.and_then(|g| {
            let spec = visual::wallpaper_for(&self.settings.wallpaper, monitor, self.page(monitor), self.walls.night).spec;
            self.wanted_wall(&g, spec).map(|w| w.1)
        });
        let Some(s) = self.walls.by_monitor.get_mut(monitor).filter(|s| s.want == key) else { return };
        let Some(b) = picture else {
            return self.toast("The wallpaper picture can't be read", "Duvar kâğıdı resmi okunamıyor", "无法读取壁纸图片");
        };
        let curve = Curve::css(tween(&a, 0.45), EASE_OUT);
        s.old = s.now.replace(b);
        s.frosts.get_mut().clear();
        s.step = step.unwrap_or(0.0);
        s.fade = Some(Motion::run(0.0, 1.0, curve, now));
        self.touch_all();
    }

    pub fn walls_moving(&self) -> bool {
        let now = self.fx.now;
        self.walls.by_monitor.values().any(|s| s.fade.is_some() || s.dim.is_some_and(|d| !d.done(now)))
    }

    pub fn tick_walls(&mut self) {
        let now = self.fx.now;
        let moves = |s: &Shown| s.fade.is_some() || s.dim.is_some_and(|d| d.fresh(now));
        if self.walls.by_monitor.values().any(moves) {
            self.touch_all();
        }
    }

    /// Something of ours lies behind the icons.
    pub fn walls_shown(&self) -> bool {
        let now = self.fx.now;
        self.walls.by_monitor.values().any(|s| s.now.is_some() || s.old.is_some() || s.dim.is_some_and(|d| d.at(now) > 0.0))
    }

    /// A wallpaper of our own covers this monitor.
    pub fn has_wall(&self, monitor: &str) -> bool {
        self.walls.by_monitor.get(monitor).is_some_and(|s| s.now.is_some())
    }

    /// Left edge of a monitor's picture (device px of the window).
    fn wall_x(&self, g: &GridInfo, s: &Shown) -> i32 {
        ((g.left - self.page_pos(&g.monitor_id) * s.step) * self.look.k).round() as i32
    }

    pub fn draw_walls(&self, c: &mut Canvas) {
        let (now, whole) = (self.fx.now, c.clip());
        for g in self.grids.values() {
            let Some(s) = self.walls.by_monitor.get(&g.monitor_id) else { continue };
            let box_ = self.look.rect(g.left, g.top, g.width, g.height);
            let area = box_.bounds().intersect(whole);
            let dim = s.dim.map_or(0.0, |d| d.at(now));
            if area.is_empty() || (s.now.is_none() && s.old.is_none() && dim <= 0.0) {
                continue;
            }
            c.set_clip(area);
            let (x, y) = (self.wall_x(g, s), self.look.px(g.top));
            let fade = s.fade.map_or(255, |f| (f.at(now).clamp(0.0, 1.0) * 255.0) as u32);
            if let Some(old) = &s.old {
                // under the new one until that is opaque; or fading out
                c.blit(old, x, y, if s.now.is_some() { 255 } else { fade });
            }
            if let Some(b) = &s.now {
                c.blit(b, x, y, fade);
            }
            if dim > 0.0 {
                c.fill_round(box_, 0.0, Fill::Solid(rgba(0, 0, 0, dim)));
            }
        }
        c.set_clip(whole);
    }

    /// What CSS `backdrop-filter: blur() saturate()` shows behind a box (device px): our own wallpaper. Windows'
    /// lies behind the window and can't be blurred there, so without ours nothing is drawn.
    pub fn frost(&self, c: &mut Canvas, r: RectF, radius: f64, blur: f64, saturate: f64) {
        let k = self.look.k;
        let Some(g) = grid::grid_at(&self.grids, (r.x + r.w / 2.0) / k, (r.y + r.h / 2.0) / k) else { return };
        let Some(s) = self.walls.by_monitor.get(&g.monitor_id) else { return };
        let Some(b) = s.now.as_ref().filter(|_| !r.bounds().intersect(c.clip()).is_empty()) else { return };
        let mut frosts = s.frosts.borrow_mut();
        let key = ((blur * 10.0) as u32, (saturate * 10.0) as u32);
        let small = frosts.entry(key).or_insert_with(|| {
            let b = b.shrunk(SMALL);
            let none = Bitmap { px: vec![0; b.px.len()], ..Bitmap { w: b.w, h: b.h, px: Vec::new() } };
            b.frosted(&none, |_, _| false, (blur * k / SMALL as f64).max(0.3), saturate)
        });
        let a = r.bounds();
        let Some(mut t) = Canvas::new(a.r - a.l, a.b - a.t) else { return };
        t.clear(0);
        let (ox, oy) = ((self.wall_x(g, s) - a.l) as f64, (self.look.px(g.top) - a.t) as f64);
        let n = SMALL as f64;
        t.warp(small, &Place::of(|x, y| [x * n + ox, y * n + oy, 1.0]), 255, Edge::Same);
        let dim = s.dim.map_or(0.0, |d| d.at(self.fx.now));
        if dim > 0.0 {
            t.fill_round(RectF::new(0.0, 0.0, t.w as f64, t.h as f64), 0.0, Fill::Solid(rgba(0, 0, 0, dim)));
        }
        c.picture_round(r, radius, &t.picture());
    }

    /// The wallpapers alone in an area of the window, small (see `layers::look_behind`).
    pub fn wall_picture(&self, area: Area, n: i32) -> Option<Bitmap> {
        let mut c = Canvas::new(self.w, self.h)?;
        c.set_clip(area);
        c.clear(0xff00_0000);
        self.draw_walls(&mut c);
        Some(c.cut(area).shrunk(n))
    }

    // ------------------------------------------------------------ accent

    /// The accent follows the main monitor's wallpaper, when the user wants that.
    fn settle_accent(&mut self) {
        let from = self.accent_source().unwrap_or_default();
        if from == self.walls.accent_from {
            return;
        }
        self.walls.accent_from = from.clone();
        match from.split_once('|') {
            Some(("colors", list)) => {
                let found = visual::accent_from_colors(&list.split(',').collect::<Vec<_>>());
                self.accent_found(&from, found);
            }
            Some((_, path)) => self.todo.push(Do::FindAccent { from: from.clone(), path: path.to_string() }),
            None => self.accent_found(&from, None),
        }
    }

    fn accent_source(&self) -> Option<String> {
        let wp = &self.settings.wallpaper;
        let g = grid::primary_grid(&self.grids).filter(|_| wp.accent_from_wallpaper)?;
        let spec = visual::wallpaper_for(wp, &g.monitor_id, self.page(&g.monitor_id), self.walls.night).spec;
        Some(match spec.source {
            WallpaperSource::Windows => {
                let i = self.info_of(&g.monitor_id)?;
                match &i.path {
                    Some(p) => format!("{}|{p}", i.version),
                    None => format!("colors|{}", i.color),
                }
            }
            WallpaperSource::Image => format!("image|{}", spec.image.as_ref()?),
            WallpaperSource::Gradient => format!("colors|{},{}", spec.gradient.from, spec.gradient.to),
            WallpaperSource::Color => format!("colors|{}", spec.color),
        })
    }

    pub fn accent_found(&mut self, from: &str, accent: Option<String>) {
        if self.walls.accent_from == from && self.walls.accent != accent {
            self.walls.accent = accent;
            self.refresh_look();
        }
    }
}
