//! Icon edit mode (Jiggle.tsx): the icons wiggle and carry a remove badge, dragging starts at once and a
//! click launches nothing. Holding an icon, the desktop menu or the palette starts it; Esc, a click on
//! the empty desktop or "Done" ends it.

use super::anim::{Curve, Motion};
use super::content::is_only_shown;
use super::desk::{Desk, Do};
use super::grid::{self, GridInfo};
use super::model::{is_folder_id, is_heading_id};
use super::paint::{rgba, Bitmap, Canvas, Edge, Fill, Mask, Place, RectF};
use super::scene::{self, ICON_TOP};
use super::settings::{spring, Rgba};
use super::sound::Sound;
use super::text::{self, Align, Font};
use super::types::IndicatorPosition;
use crate::lang::t;

/// How long an icon has to be held.
pub const LONG_PRESS_MS: u32 = 600;
/// The wiggle is a small turn: twenty-five pictures a second are smooth enough.
const WIGGLE_MS: f64 = 40.0;
/// The badges pop up within this time.
const BADGE_MS: f64 = 180.0;

pub struct Editing {
    on: bool,
    since: f64,
    /// when the icons were last drawn
    drawn: f64,
    /// the pill at the top, 0..1
    pill: Motion,
    /// their size (device px) and the pictures of both badges
    badges: Option<(f64, [Bitmap; 2])>,
}

impl Editing {
    pub fn is_on(&self) -> bool {
        self.on
    }

    pub fn off() -> Editing {
        Editing { on: false, since: 0.0, drawn: 0.0, pill: Motion::rest(0.0), badges: None }
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Badge {
    /// a file: to the Recycle Bin
    Delete,
    /// a group or heading: its contents stay
    Remove,
}

/// A stable pseudo-random wiggle per entry, so the icons don't move in step: how far it is into it (ms)
/// and how long one turn takes (ms).
fn phase(id: &str) -> (f64, f64) {
    let mut h: u32 = 2166136261;
    for u in id.encode_utf16() {
        h = (h ^ u as u32).wrapping_mul(16777619);
    }
    ((h as f64 / 4294967296.0) * 500.0, 230.0 + (h >> 8 & 63) as f64)
}

/// Degrees an entry is turned at `ms`.
fn wiggle(id: &str, ms: f64) -> f64 {
    let (offset, turn) = phase(id);
    let way = (ms + offset) / turn;
    let part = if way as i64 % 2 == 0 { way.fract() } else { 1.0 - way.fract() };
    // ease-in-out between the two ends
    let eased = part * part * (3.0 - 2.0 * part);
    -1.8 + 3.6 * eased
}

/// A badge `d` device px large with its shadow around it.
fn badge_picture(kind: Badge, d: f64, k: f64) -> Option<Bitmap> {
    let pad = 8.0 * k;
    let side = (d + 2.0 * pad).ceil() as i32;
    let mut c = Canvas::new(side, side)?;
    c.clear(0);
    let r = RectF::new((side as f64 - d) / 2.0, (side as f64 - d) / 2.0, d, d);
    let fill = if kind == Badge::Delete { rgba(214, 52, 52, 0.94) } else { rgba(58, 58, 64, 0.94) };
    c.box_shadow(r, d / 2.0, k, 4.0 * k, rgba(0, 0, 0, 0.45));
    c.fill_round(r, d / 2.0, Fill::Solid(fill));
    c.ring(r, d / 2.0, k.round().max(1.0), rgba(255, 255, 255, 0.6));
    // × or −: two strokes or one, as dots close together
    let (centre, arm, w) = (side as f64 / 2.0, d * 0.2, 1.8 * k);
    let strokes: &[(f64, f64)] = if kind == Badge::Delete { &[(1.0, 1.0), (1.0, -1.0)] } else { &[(1.4, 0.0)] };
    for (dx, dy) in strokes {
        for i in 0..=16 {
            let t = (i as f64 / 8.0 - 1.0) * arm;
            let dot = RectF::new(centre + dx * t - w / 2.0, centre + dy * t - w / 2.0, w, w);
            c.fill_round(dot, w / 2.0, Fill::Solid(0xffff_ffff));
        }
    }
    Some(c.picture())
}

impl Desk {
    pub fn editing(&self) -> bool {
        self.fx.editing.on
    }

    /// Frames are needed for it.
    pub fn editing_moving(&self) -> bool {
        (self.editing() && !self.fx.calm) || !self.fx.editing.pill.done(self.fx.now)
    }

    pub fn enter_editing(&mut self) {
        if self.editing() {
            return;
        }
        if self.settings.behavior.lock_layout {
            self.toast("The layout is locked", "Düzen kilitli", "布局已锁定");
            return self.sound(Sound::Error);
        }
        self.wake();
        self.fx.editing.on = true;
        self.fx.editing.since = self.fx.now;
        self.move_pill(1.0);
        self.sound(Sound::EditOn);
    }

    pub fn leave_editing(&mut self) {
        if self.editing() {
            self.wake();
            self.fx.editing.on = false;
            self.fx.editing.badges = None;
            self.move_pill(0.0);
            self.sound(Sound::EditOff);
        }
    }

    fn move_pill(&mut self, to: f64) {
        let curve = Curve::from(spring(&self.motion(), 0.36, 0.2));
        let now = self.fx.now;
        self.fx.editing.pill.go(to, curve, now);
        self.touch_all();
        self.todo.push(Do::PanelChanged);
    }

    pub fn tick_editing(&mut self) {
        let now = self.fx.now;
        let e = &mut self.fx.editing;
        let due = e.on && now - e.drawn >= WIGGLE_MS;
        if due {
            e.drawn = now;
        }
        if due || e.pill.fresh(now) {
            self.touch_all();
            if self.panel.is_some() {
                self.todo.push(Do::PanelChanged);
            }
        }
    }

    /// Degrees an entry is turned right now.
    pub fn wiggle_of(&self, id: &str) -> f64 {
        if self.editing() && !self.fx.calm && !is_only_shown(id) {
            wiggle(id, self.fx.editing.drawn)
        } else {
            0.0
        }
    }

    /// The pointer has been down on an icon for `LONG_PRESS_MS`.
    pub fn long_press(&mut self) {
        let Some(id) = self.held_still() else { return };
        self.enter_editing();
        if self.editing() {
            self.select(vec![id]);
        }
    }

    pub fn badge_of(&self, id: &str) -> Option<Badge> {
        if !self.editing() {
            return None;
        }
        if is_folder_id(id) || is_heading_id(id) {
            return Some(Badge::Remove);
        }
        self.item(id).filter(|i| i.kind != "system" && !is_only_shown(id)).map(|_| Badge::Delete)
    }

    /// Badge of an icon whose box is `icon` (CSS px).
    fn badge_box(icon: RectF) -> RectF {
        let d = (icon.w * 0.38).clamp(16.0, 22.0);
        RectF::new(icon.x - 6.0, icon.y - 6.0, d, d)
    }

    /// The entry whose badge is at a point of the desktop or the open group.
    pub fn badge_at(&self, x: f64, y: f64, in_panel: bool) -> Option<String> {
        if !self.editing() {
            return None;
        }
        let hit = |icon: RectF| Self::badge_box(icon).inset(-2.0).contains(x, y);
        if in_panel {
            if self.fan().is_some() {
                return None;
            }
            let (g, scroll) = (self.panel_geometry()?, self.panel.as_ref()?.scroll);
            let at = |i: usize| {
                let (sx, sy) = g.slot(i, scroll);
                RectF::new(sx + (g.cell_w - g.icon) / 2.0, sy + ICON_TOP, g.icon, g.icon)
            };
            return self.panel_entries().into_iter().enumerate().find(|(i, id)| hit(at(*i)) && self.badge_of(id).is_some()).map(|e| e.1);
        }
        let shown = |id: &str| self.layout.placements.get(id).is_some_and(|pl| pl.p == self.page(&pl.m));
        let d = self.fx.editing.badges.as_ref().map_or(20.0, |b| b.0 / self.look.k);
        let on_block = |id: &str| self.block_badge(id).filter(|_| shown(id)).is_some_and(|(bx, by)| RectF::new(bx, by, d, d).inset(-2.0).contains(x, y));
        let mut inside = Vec::new();
        for id in self.layout.placements.keys() {
            if super::blocks::is_block(&self.layout, id) {
                if on_block(id) {
                    return Some(id.clone());
                }
                if !is_heading_id(id) && shown(id) {
                    inside.extend(self.fence_entries(id));
                }
            } else if self.icon_box(id).is_some_and(hit) && self.badge_of(id).is_some() {
                return Some(id.clone());
            }
        }
        inside.into_iter().find(|id| self.icon_box(id).is_some_and(hit) && self.badge_of(id).is_some())
    }

    pub fn press_badge(&mut self, id: &str) {
        match self.badge_of(id) {
            Some(Badge::Remove) => self.deleted(&[id.to_string()], None),
            Some(Badge::Delete) => {
                if let Some(path) = self.item(id).map(|i| i.path.clone()) {
                    self.todo.push(Do::AskRecycle { id: id.to_string(), name: self.name_of(id).to_string(), path });
                }
            }
            None => {}
        }
    }

    /// Draws the two badges once for icons `size` large: a hundred of them are on the screen, many times
    /// a second, and their soft shadows are the slow part.
    pub fn prepare_badges(&mut self, size: f64) {
        let k = self.look.k;
        let d = Self::badge_box(RectF::new(0.0, 0.0, size, size)).w * k;
        if self.editing() && self.fx.editing.badges.as_ref().is_none_or(|b| b.0 != d) {
            let both = [Badge::Delete, Badge::Remove].map(|b| badge_picture(b, d, k).unwrap_or_default());
            self.fx.editing.badges = Some((d, both));
        }
    }

    pub fn draw_badge(&self, c: &mut Canvas, id: &str, icon: RectF, fade: f64) {
        let (Some(kind), Some((_, both))) = (self.badge_of(id), self.fx.editing.badges.as_ref()) else { return };
        let k = self.look.k;
        let grown = self.badge_grown();
        let b = &both[(kind == Badge::Remove) as usize];
        let at = Self::badge_box(icon);
        self.put_badge(c, b, ((at.x + at.w / 2.0) * k, (at.y + at.h / 2.0) * k), grown, fade);
    }

    /// The badge of a fence or heading, its corner at `x`, `y`.
    pub fn draw_badge_at(&self, c: &mut Canvas, id: &str, x: f64, y: f64, fade: f64) {
        let (Some(kind), Some((d, both))) = (self.badge_of(id), self.fx.editing.badges.as_ref()) else { return };
        let k = self.look.k;
        self.put_badge(c, &both[(kind == Badge::Remove) as usize], (x * k + d / 2.0, y * k + d / 2.0), self.badge_grown(), fade);
    }

    fn badge_grown(&self) -> f64 {
        let age = ((self.fx.now - self.fx.editing.since) / BADGE_MS).clamp(0.0, 1.0);
        if self.fx.calm { 1.0 } else { 1.0 - (1.0 - age) * (1.0 - age) }
    }

    fn put_badge(&self, c: &mut Canvas, b: &Bitmap, (cx, cy): (f64, f64), grown: f64, fade: f64) {
        let opacity = (grown * fade * 255.0) as u32;
        if grown < 1.0 {
            let place = Place::flat((b.w as f64 / 2.0, b.h as f64 / 2.0), (cx, cy), 0.2 + 0.8 * grown, 0.0);
            c.warp(b, &place, opacity, Edge::Clear);
        } else {
            c.blit(b, (cx - b.w as f64 / 2.0).round() as i32, (cy - b.h as f64 / 2.0).round() as i32, opacity);
        }
    }

    // ------------------------------------------------------------ the pill

    fn pill_texts(&self) -> (Mask, Mask) {
        let k = self.look.k;
        let font = |weight| Font::new("Segoe UI Variable Text", 12.5 * k, weight, 18.0 * k);
        let line = |s: &str, weight| text::render(s, &font(weight), 600.0 * k, 1, Align::Center);
        (line(t("Drag icons · remove with − / ×", "Simgeleri sürükle · − / × ile kaldır", "拖动图标 · 用 − / × 移除"), 400), line(t("Done", "Bitti", "完成"), 600))
    }

    /// The pill at the top of a monitor and the button in it (CSS px).
    fn pill(&self, g: &GridInfo, hint: f64, done: f64) -> (RectF, RectF) {
        let top = if self.settings.page_indicator.position == IndicatorPosition::Top { 40.0 } else { 12.0 };
        let (bw, h) = (done + 28.0, 38.0);
        let w = 16.0 + hint + 12.0 + bw + 5.0;
        let x = g.left + g.work_left + (g.work_width - w) / 2.0;
        let y = g.top + g.work_top + top;
        (RectF::new(x, y, w, h), RectF::new(x + w - bw - 5.0, y + 5.0, bw, h - 10.0))
    }

    /// "Done" or the rest of the pill is at a point: Some(true) / Some(false).
    pub fn pill_at(&self, x: f64, y: f64) -> Option<bool> {
        if !self.editing() {
            return None;
        }
        let g = grid::grid_at(&self.grids, x, y)?;
        let (a, b) = self.pill_texts();
        let k = self.look.k;
        let (pill, button) = self.pill(g, a.w as f64 / k, b.w as f64 / k);
        pill.contains(x, y).then(|| button.contains(x, y))
    }

    pub fn draw_pill(&self, c: &mut Canvas, g: &GridInfo) {
        let v = self.fx.editing.pill.at(self.fx.now);
        if v <= 0.004 {
            return;
        }
        let (k, a) = (self.look.k, v.clamp(0.0, 1.0));
        let (hint, done) = self.pill_texts();
        let (pill, button) = self.pill(g, hint.w as f64 / k, done.w as f64 / k);
        let dy = -14.0 * (1.0 - v);
        let at = |r: RectF| RectF::new(r.x * k, (r.y + dy) * k, r.w * k, r.h * k);
        let (p, b) = (at(pill), at(button));
        let dark = self.look.theme.dark;
        let fg = if dark { Rgba::new(255, 255, 255, a) } else { Rgba::new(28, 28, 30, a) };
        c.box_shadow(p, p.h / 2.0, 6.0 * k, 20.0 * k, rgba(0, 0, 0, 0.35 * a));
        c.fill_round(p, p.h / 2.0, Fill::Solid(scene::px(Rgba { a: 0.9 * a, ..self.look.theme.glass })));
        c.ring(p, p.h / 2.0, k.round().max(1.0), scene::px(fg.fade(0.16)));
        c.text(&hint, (p.x + 16.0 * k) as i32, (p.y + (p.h - hint.h as f64) / 2.0) as i32, scene::px(fg));
        c.fill_round(b, b.h / 2.0, Fill::Solid(scene::px(Rgba { a, ..self.look.theme.accent })));
        c.text(&done, (b.x + (b.w - done.w as f64) / 2.0) as i32, (b.y + (b.h - done.h as f64) / 2.0) as i32, rgba(255, 255, 255, a));
    }

    /// A press while editing: true = it was for the badges or the pill, or ended the mode.
    pub fn edit_press(&mut self, x: f64, y: f64, in_panel: bool) -> bool {
        if !self.editing() {
            return false;
        }
        if let Some(id) = self.badge_at(x, y, in_panel) {
            self.press_badge(&id);
            return true;
        }
        if in_panel {
            return false;
        }
        match self.pill_at(x, y) {
            Some(true) => self.leave_editing(),
            Some(false) => {}
            None if self.panel.is_none() && self.entry_at(x, y).is_none() && self.block_at(x, y).is_none() && self.dot_at(x, y).is_none() => self.leave_editing(),
            None => return false,
        }
        true
    }

    /// The layout became locked.
    pub fn check_editing(&mut self) {
        if self.editing() && self.settings.behavior.lock_layout {
            self.leave_editing();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_wiggle_is_stable_small_and_different_for_every_icon() {
        assert_eq!(phase("a"), phase("a"));
        assert_ne!(phase("c:\\a.lnk"), phase("c:\\b.lnk"));
        let mut far = 0f64;
        for ms in 0..2000 {
            let (a, b) = (wiggle("x", ms as f64), wiggle("x", ms as f64 + 1.0));
            assert!(a.abs() <= 1.8 + 1e-9 && (a - b).abs() < 0.05, "no jumps: {a} {b}");
            far = far.max(a.abs());
        }
        assert!(far > 1.79);
    }
}
