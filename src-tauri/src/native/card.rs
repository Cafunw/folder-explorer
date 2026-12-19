//! Drawing the open group: its card, the title above it, and both on their way out of the group's tile
//! and back (FolderPanel.tsx).

use super::anim::{Curve, Motion};
use super::desk::Desk;
use super::fx::{self, CardMotion, CardPose};
use super::paint::{Area, Bitmap, Canvas, Edge, Fill, Place, RectF};
use super::panel::{Geometry, ABOVE, MARGIN};
use super::scene;
use super::settings::{group_box_parts, group_box_shadows, resolve_group_box, Rgba, Shadow};
use super::text::{self, Align, Font};

/// How far a card has come out of its tile (1) or gone back into it (0).
#[derive(Clone, Copy)]
pub struct Opening {
    pub way: CardMotion,
    shown: Motion,
    fade: Motion,
    blur: Motion,
    /// the title above it
    title: Motion,
}

impl Opening {
    pub fn start(way: CardMotion, title: Curve, now: f64) -> Opening {
        let run = |c| Motion::run(0.0, 1.0, c, now);
        Opening { way, shown: run(way.open), fade: run(way.open_fade), blur: run(way.open_blur), title: run(title) }
    }

    pub fn close(&mut self, title: Curve, now: f64) {
        self.shown.go(0.0, self.way.close, now);
        self.fade.go(0.0, self.way.close_fade, now);
        self.blur.go(0.0, self.way.close, now);
        self.title.go(0.0, title, now);
    }

    pub fn done(&self, now: f64) -> bool {
        [&self.shown, &self.fade, &self.blur, &self.title].iter().all(|m| m.done(now))
    }

    pub fn fresh(&self, now: f64) -> bool {
        [&self.shown, &self.fade, &self.blur, &self.title].iter().any(|m| m.fresh(now))
    }

    fn pose(&self, now: f64) -> CardPose {
        self.way.hidden.towards_shown(self.shown.at(now), self.blur.at(now))
    }
}

/// A closed group whose card is still seen.
pub struct Leaving {
    pub picture: Bitmap,
    pub card: RectF,
    /// the title above the card (iOS style)
    pub title: Option<String>,
    pub opening: Opening,
}

/// A picture for a window of its own; `x`, `y` in device px of the desktop window.
pub struct Frame {
    pub canvas: Canvas,
    pub x: i32,
    pub y: i32,
}

impl Desk {
    /// The open group as it looks now, or the one that is closing. `changed` = more than its place.
    pub fn panel_frame(&mut self, changed: bool) -> Option<Frame> {
        let now = self.fx.now;
        let Some(_) = &self.panel else {
            let l = self.fx.leaving.take()?;
            let frame = self.compose(&l.picture, l.card, l.title.as_deref(), &l.opening, 8.0);
            self.fx.leaving = Some(l);
            return frame;
        };
        if let Some(f) = self.fan() {
            return self.fan_frame(&f);
        }
        let Some(p) = &mut self.panel else { return None };
        if changed {
            p.picture = None;
        }
        let opening = p.opening;
        if opening.done(now) {
            p.picture = None;
            let win = self.shown_geometry()?.window();
            let (x, y) = (self.look.px(win.x), self.look.px(win.y));
            let mut canvas = Canvas::new(self.look.px(win.w), self.look.px(win.h))?;
            self.draw_panel(&mut canvas);
            return Some(Frame { canvas, x, y });
        }
        let picture = match p.picture.take() {
            Some(b) => b,
            None => self.card_picture()?,
        };
        let g = self.shown_geometry()?;
        let title = self.panel_folder().and_then(|f| self.layout.folders.get(f)).map(|f| f.name.clone()).filter(|_| g.ios);
        let frame = self.compose(&picture, g.card, title.as_deref(), &opening, 14.0);
        if let Some(p) = &mut self.panel {
            p.picture = Some(picture);
        }
        frame
    }

    /// The card alone with its shadow, `MARGIN` around it.
    pub fn card_picture(&mut self) -> Option<Bitmap> {
        let g = self.shown_geometry()?;
        let k = self.look.k;
        let mut c = Canvas::new(self.look.px(g.card.w + 2.0 * MARGIN), self.look.px(g.card.h + 2.0 * MARGIN))?;
        c.clear(0);
        self.draw_card(&mut c, &g, (((g.card.x - MARGIN) * k).round(), ((g.card.y - MARGIN) * k).round()));
        Some(c.picture())
    }

    /// A card on its way, with its title (which rises by `rise` CSS px) on a canvas just large enough.
    fn compose(&self, picture: &Bitmap, card: RectF, title: Option<&str>, o: &Opening, rise: f64) -> Option<Frame> {
        let (now, k) = (self.fx.now, self.look.k);
        let pose = o.pose(now);
        // a picture drawn much smaller is averaged down first, a blurred one needs no detail
        let small = if pose.blur > 0.3 {
            Some(picture.half().blurred(pose.blur * k / 2.0))
        } else if pose.scale < 0.5 {
            Some(picture.half())
        } else {
            None
        };
        let b = small.as_ref().unwrap_or(picture);
        let size = picture.w as f64 / b.w as f64;
        let home = ((card.x + card.w / 2.0) * k, (card.y + card.h / 2.0) * k);
        let (dx, dy) = (pose.x * k, pose.y * k);
        let half = (b.w as f64 / 2.0, b.h as f64 / 2.0);
        let put = |ox: f64, oy: f64| {
            let home = (home.0 - ox, home.1 - oy);
            if pose.turn_x == 0.0 && pose.turn_y == 0.0 {
                return Place::flat(half, (home.0 + dx, home.1 + dy), pose.scale * size, 0.0);
            }
            // perspective() translate() scale() rotateX() rotateY(), seen from the card's own place
            let ((sx, cx), (sy, cy)) = (pose.turn_x.to_radians().sin_cos(), pose.turn_y.to_radians().sin_cos());
            Place::of(|u, v| {
                let (x, y) = ((u - half.0) * size, (v - half.1) * size);
                let (x1, z1) = (x * cy, -x * sy);
                let (y2, z2) = (y * cx - z1 * sx, y * sx + z1 * cx);
                let w = 1.0 - z2 / (fx::FLIP_DEPTH * k);
                [home.0 * w + dx + x1 * pose.scale, home.1 * w + dy + y2 * pose.scale, w]
            })
        };
        let shown = o.title.at(now).clamp(0.0, 1.0);
        let title = title.filter(|_| shown > 0.004);
        let mut area = put(0.0, 0.0).bounds(b.w, b.h);
        if title.is_some() {
            area = area.union(RectF::new((card.x - 60.0) * k, (card.y - ABOVE) * k, (card.w + 120.0) * k, (ABOVE + 10.0) * k).bounds());
        }
        area = area.intersect(Area { l: 0, t: 0, r: self.w, b: self.h });
        if area.is_empty() {
            area = Area { l: home.0 as i32, t: home.1 as i32, r: home.0 as i32 + 1, b: home.1 as i32 + 1 };
        }
        let mut canvas = Canvas::new(area.r - area.l, area.b - area.t)?;
        canvas.clear(0);
        let (ox, oy) = (area.l as f64, area.t as f64);
        canvas.warp(b, &put(ox, oy), (o.fade.at(now).clamp(0.0, 1.0) * 255.0) as u32, Edge::Clear);
        if let Some(name) = title {
            let card = RectF { y: card.y + rise * (1.0 - shown), ..card };
            self.draw_title(&mut canvas, true, name, card, (ox, oy), Rgba::new(255, 255, 255, shown));
        }
        Some(Frame { canvas, x: area.l, y: area.t })
    }

    /// Draws the open group at rest; the canvas' corner is at `geometry.window()`'s.
    pub fn draw_panel(&mut self, c: &mut Canvas) {
        c.clear(0);
        let Some(g) = self.shown_geometry() else { return };
        let (win, k) = (g.window(), self.look.k);
        let from = ((win.x * k).round(), (win.y * k).round());
        self.draw_card(c, &g, from);
        if let Some(f) = self.panel_folder().and_then(|f| self.layout.folders.get(f)).filter(|_| g.ios) {
            self.draw_title(c, true, &f.name, g.card, from, Rgba::new(255, 255, 255, 1.0));
        }
    }

    /// The part of the blurred screen under the card, as large as it (device px of the window).
    fn look_through(&mut self, card: RectF) {
        let Some(p) = &mut self.panel else { return };
        let area = card.bounds();
        if p.behind.as_ref().is_some_and(|b| b.0 == area) {
            return;
        }
        p.behind = p.glass.as_ref().and_then(|v| {
            let mut c = Canvas::new(area.r - area.l, area.b - area.t)?;
            c.clear(0);
            c.warp(&v.small, &v.place(area.l as f64, area.t as f64), 255, Edge::Same);
            Some((area, c.picture()))
        });
    }

    /// The card with its shadow and everything on it; `ox`, `oy` = the canvas' corner (device px).
    fn draw_card(&mut self, c: &mut Canvas, g: &Geometry, (ox, oy): (f64, f64)) {
        let Some(id) = self.panel_folder().map(str::to_string) else { return };
        let Some(folder) = self.layout.folders.get(&id).cloned() else { return };
        let k = self.look.k;
        let at = |r: RectF| RectF::new((r.x * k).round() - ox, (r.y * k).round() - oy, (r.w * k).round(), (r.h * k).round());
        let card = at(g.card);
        let radius = g.radius * k;
        let dark = self.look.theme.dark;
        let fg = if dark { Rgba::new(255, 255, 255, 1.0) } else { Rgba::new(28, 28, 30, 1.0) };
        self.look_through(RectF { x: card.x + ox, y: card.y + oy, ..card });

        let look = folder.look.as_ref();
        let opacity = look.and_then(|l| l.panel_opacity).unwrap_or(self.settings.transparency.panel);
        let color = folder.color.clone().or_else(|| self.settings.folders.default_color.clone()).unwrap_or_else(|| self.accent().to_string());
        let parts = group_box_parts(&resolve_group_box(&self.settings.group_box, look), &color, dark);
        if opacity > 0.005 {
            let soft = |y: f64, blur: f64, a: f64| Shadow { x: 0.0, y, blur, color: Rgba::new(0, 0, 0, a), inset: false };
            let base = if dark { [soft(24.0, 60.0, 0.45), soft(4.0, 14.0, 0.25)] } else { [soft(24.0, 60.0, 0.22), soft(4.0, 14.0, 0.12)] };
            for s in group_box_shadows(&parts, &base).iter().filter(|s| !s.inset) {
                c.box_shadow(card, radius, s.y * k, s.blur * k, scene::px(s.color));
            }
            let glass = self.look.theme.glass;
            match self.panel.as_ref().and_then(|p| p.behind.as_ref()) {
                Some((_, b)) => {
                    c.picture_round(card, radius, b);
                    c.fill_round(card, radius, Fill::Solid(scene::px(Rgba { a: opacity, ..glass })));
                }
                // nothing to look through: more solid, so the names stay readable
                None => c.fill_round(card, radius, Fill::Solid(scene::px(Rgba { a: opacity.max(0.9), ..glass }))),
            }
        }
        if let Some(s) = parts.gradient {
            c.fill_round(card, radius, Fill::Fade(scene::px(s.top), s.end));
        }
        match parts.border {
            Some(b) => c.ring(card, radius, b.width * k, scene::px(b.color)),
            None => c.ring(card, radius, k.round().max(1.0), scene::px(fg.fade(0.16 * (opacity / 0.2).min(1.0)))),
        }
        if let Some(s) = parts.glow {
            c.inner_glow(card, radius, s.blur * k, scene::px(s.color));
        }
        if !g.ios {
            self.draw_title(c, false, &folder.name, g.card, (ox, oy), fg);
        }
        let content = self.panel_content();
        self.draw_bars(c, g, &content, (ox, oy), fg);

        let whole = c.clip();
        c.set_clip(at(g.body()).bounds().intersect(whole));
        let swap = self.panel.as_ref().and_then(|p| p.swap.as_ref()).map(|(old, side, t)| (old.clone(), *side, t.at(self.fx.now)));
        let way = g.card.w * 0.4;
        match swap {
            _ if content.hidden.is_some() => self.draw_locked(c, g, (ox, oy), fg),
            Some((old, side, t)) => {
                self.draw_entries(c, g, &old, (ox, oy), (-side * way * t, (1.0 - t).clamp(0.0, 1.0)), fg);
                self.draw_entries(c, g, &id, (ox, oy), (side * way * (1.0 - t), t.clamp(0.0, 1.0)), fg);
            }
            None => self.draw_entries(c, g, &id, (ox, oy), (0.0, 1.0), fg),
        }
        c.set_clip(whole);
        if g.max_scroll() > 0.0 {
            let scroll = self.panel.as_ref().map_or(0.0, |p| p.scroll);
            let body = at(g.body());
            let share = g.view_h / g.content_h;
            let track = body.h - 24.0 * k;
            let y = body.y + 12.0 * k + track * (1.0 - share) * (scroll / g.max_scroll());
            c.fill_round(RectF::new(body.x + body.w - 8.0 * k, y, 4.0 * k, track * share), 2.0 * k, Fill::Solid(scene::px(fg.fade(0.35))));
        }
    }

    /// The entries of a group of the stack, moved by `dx` CSS px and this visible.
    fn draw_entries(&mut self, c: &mut Canvas, g: &Geometry, folder: &str, (ox, oy): (f64, f64), (dx, fade): (f64, f64), fg: Rgba) {
        let k = self.look.k;
        let current = self.panel_folder() == Some(folder);
        let content = self.content(folder);
        let entries = if current { self.panel_entries() } else { content.entries.clone() };
        let gap = self.panel_gap().filter(|_| current);
        if entries.is_empty() && gap.is_none() {
            let font = Font::new("Segoe UI Variable Text", 13.0 * k, 400, 18.0 * k);
            let words = self.empty_text(&content);
            for (i, line) in words.lines().enumerate() {
                let m = text::render(line, &font, g.card.w * k, 1, Align::Center);
                let x = ((g.card.x + g.card.w / 2.0 + dx) * k - ox) as i32 - m.w / 2;
                let b = g.body();
                let y = ((b.y + b.h / 2.0) * k - oy) as i32 - m.h + i as i32 * m.h;
                c.text(&m, x, y, scene::px(fg.fade(0.7 * fade)));
            }
        }
        let scroll = if current { self.panel.as_ref().map_or(0.0, |p| p.scroll) } else { 0.0 };
        let placed = current && self.placed_in(folder);
        self.prepare_badges(g.icon);
        for (i, id) in entries.iter().enumerate() {
            let (sx, sy) = g.slot(if gap.is_some_and(|g| i >= g) { i + 1 } else { i }, scroll);
            let (x, y) = match self.corner_of(id).filter(|_| placed) {
                Some((x, y)) => (g.card.x + x, g.card.y + y - scroll),
                None => (sx, sy),
            };
            if y + g.cell_h < g.card.y || y > g.card.y + g.card.h {
                continue;
            }
            self.prepare_label(id, g.cell_w);
            self.prepare_size(id, g.cell_w);
            self.want_pictures(id, g.icon);
            // `draw_tile` works in desktop px; the canvas starts at its own corner
            self.draw_tile(c, id, (x + dx - ox / k, y - oy / k, g.cell_w, g.cell_h), g.icon, fade);
        }
    }

    /// Above the card in its middle (iOS style), or inside at its top left.
    fn draw_title(&self, c: &mut Canvas, ios: bool, name: &str, card: RectF, (ox, oy): (f64, f64), color: Rgba) {
        let k = self.look.k;
        let (px, line, room) = if ios { (26.0, 35.0, card.w + 100.0) } else { (15.0, 20.0, card.w - 36.0) };
        let font = Font::new("Segoe UI Variable Text", px * k, 600, line * k).spaced(if ios { -0.01 * px * k } else { 0.0 });
        let m = text::render(name, &font, room * k, 1, if ios { Align::Center } else { Align::Left });
        let left = if ios { (card.x + card.w / 2.0) * k - m.w as f64 / 2.0 } else { (card.x + 18.0) * k - text::SIDE };
        let x = (left - ox).round() as i32;
        let y = ((card.y + if ios { -66.0 } else { 14.0 }) * k - oy).round() as i32;
        // dark under white letters, light under dark ones
        let (dy, blur, a) = if ios { (2.0, 12.0, 0.45) } else { (1.0, 4.0, 0.4) };
        let halo = if ios || self.look.theme.dark { Rgba::new(0, 0, 0, a * color.a) } else { Rgba::new(255, 255, 255, a * color.a) };
        let pad = ((blur + 2.0) * k) as i32;
        c.mask(&text::shadow(&m, pad, blur / 2.0 * k, scene::px(Rgba { a: 1.0, ..halo })), x - pad, y - pad + (dy * k) as i32, scene::px(halo));
        c.text(&m, x, y, scene::px(color));
    }
}
