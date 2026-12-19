//! A "stack" group with a few entries opens as a fan that rises from its tile, like a Dock stack
//! (StackView.tsx). More of them open as a bubble, which is an ordinary card.

use super::anim::{Curve, Motion};
use super::card::Frame;
use super::content::Content;
use super::desk::Desk;
use super::kinds::{fan_layout, FanSpot, FAN_MAX};
use super::paint::{rgba, Area, Canvas, Edge, Fill, Place, RectF};
use super::scene;
use super::settings::{spring, tween};
use super::text::{self, Align, Font};
use super::types::*;
use super::grid;

/// CSS px from an icon to its label, and the label's room.
const LABEL_GAP: f64 = 10.0;
const LABEL_W: f64 = 220.0;
/// CSS px around everything, for shadows and springs that go too far.
const ROOM: f64 = 40.0;

pub struct Fan {
    pub size: f64,
    /// +1 = it bends and has its labels to the right
    side: f64,
    /// middle of the tile (desktop CSS px)
    home: (f64, f64),
    pub spots: Vec<(String, FanSpot)>,
}

impl Fan {
    fn icon(&self, s: &FanSpot) -> RectF {
        RectF::new(self.home.0 + s.x - self.size / 2.0, self.home.1 + s.y - self.size / 2.0, self.size, self.size)
    }

    /// Everything it may draw on.
    pub fn bounds(&self) -> RectF {
        let wide = self.size + LABEL_GAP + LABEL_W;
        let tile = RectF::new(self.home.0 - self.size / 2.0, self.home.1 - self.size / 2.0, self.size, self.size);
        let (mut l, mut t, mut r, mut b) = (tile.x, tile.y, tile.x + tile.w, tile.y + tile.h);
        for (_, s) in &self.spots {
            let i = self.icon(s);
            let x = if self.side > 0.0 { i.x } else { i.x + i.w - wide };
            (l, t, r, b) = (l.min(x), t.min(i.y), r.max(x + wide), b.max(i.y + i.h));
        }
        RectF::new(l - ROOM, t - ROOM, r - l + 2.0 * ROOM, b - t + 2.0 * ROOM)
    }
}

impl Desk {
    /// The open group, when it is a fan.
    pub fn fan(&self) -> Option<Fan> {
        let p = self.panel.as_ref().filter(|p| p.stack.len() == 1)?;
        let f = self.layout.folders.get(&p.stack[0]).filter(|f| f.display == Some(GroupDisplay::Stack))?;
        let Content { entries, hidden, .. } = self.content(&f.id);
        let o = p.origin.filter(|_| hidden.is_none() && (1..=FAN_MAX).contains(&entries.len()))?;
        let g = self.grids.get(&p.monitor).or_else(|| grid::primary_grid(&self.grids))?;
        let size = g.icon_size.round();
        let step = size + (size * 0.28).max(12.0);
        let home = (o.x + o.w / 2.0, o.y + o.h / 2.0);
        let (top, low) = (g.top + g.work_top, g.top + g.work_top + g.work_height);
        let side = if home.0 < g.left + g.work_left + g.work_width / 2.0 { 1.0 } else { -1.0 };
        let need = entries.len() as f64 * step + size / 2.0 + 8.0;
        let up = home.1 - top >= need || home.1 - top >= low - home.1;
        // a downward fan starts below the tile's label
        let drop = if up { 0.0 } else { (g.cell_h - size).max(0.0) * 0.7 };
        let spots = fan_layout(entries.len(), step, side, up).into_iter().map(|s| FanSpot { y: s.y + drop, ..s });
        Some(Fan { size, side, home, spots: entries.into_iter().zip(spots).collect() })
    }

    pub fn fan_entry_at(&self, fan: &Fan, x: f64, y: f64) -> Option<String> {
        fan.spots.iter().find(|(_, s)| fan.icon(s).inset(-2.0).contains(x, y)).map(|(id, _)| id.clone())
    }

    /// How entry `i` comes out, 0..1.
    fn fan_way(&self, i: usize) -> Motion {
        let a = self.motion();
        let style = self.panel.as_ref().map_or(a.open_style, |p| p.style);
        let (curve, delay) = match style {
            OpenStyle::Spring => (Curve::from(spring(&a, 0.5, 0.45)), 30.0),
            OpenStyle::Flip => (spring(&a, 0.55, 0.16).into(), 30.0),
            OpenStyle::Blur => (Curve::tween(tween(&a, 0.3)), 25.0),
            OpenStyle::Fade => (Curve::tween(tween(&a, 0.2)), 15.0),
            OpenStyle::Zoom => (spring(&a, 0.42, 0.2).into(), 20.0),
        };
        let since = self.panel.as_ref().map_or(0.0, |p| p.opened_at);
        Motion::run(0.0, 1.0, curve, since + if curve == Curve::Jump { 0.0 } else { i as f64 * delay })
    }

    pub fn fan_moving(&self, fan: &Fan) -> bool {
        let now = self.fx.now;
        (0..fan.spots.len()).any(|i| !self.fan_way(i).done(now))
    }

    /// The fan as it looks now.
    pub fn fan_frame(&mut self, fan: &Fan) -> Option<Frame> {
        let k = self.look.k;
        let b = self.look.rect(fan.bounds().x, fan.bounds().y, fan.bounds().w, fan.bounds().h).bounds();
        let area = b.intersect(Area { l: 0, t: 0, r: self.w, b: self.h });
        let mut c = Canvas::new(area.r - area.l, area.b - area.t)?;
        c.clear(0);
        let now = self.fx.now;
        let style = self.panel.as_ref().map_or(OpenStyle::Zoom, |p| p.style);
        for (i, (id, s)) in fan.spots.iter().enumerate() {
            self.want_pictures(id, fan.size);
            let way = self.fan_way(i);
            let v = way.at(now);
            let a = v.clamp(0.0, 1.0);
            if a <= 0.004 {
                continue;
            }
            // from the tile to its place; "blur" comes from nearby, "fade" grows where it is
            let (from, small, turn) = match style {
                OpenStyle::Fade => ((0.0, 0.0), 0.9, s.rot),
                OpenStyle::Blur => ((-s.x * 0.3, -s.y * 0.3), 0.7, s.rot),
                _ => ((-s.x, -s.y), 0.35, s.rot * v),
            };
            let to = (fan.home.0 + s.x + from.0 * (1.0 - v), fan.home.1 + s.y + from.1 * (1.0 - v));
            let Some((picture, centre)) = self.fan_item(id, fan) else { continue };
            let place = Place::flat(centre, (to.0 * k - area.l as f64, to.1 * k - area.t as f64), small + (1.0 - small) * v, turn);
            c.warp(&picture, &place, (a * 255.0) as u32, Edge::Clear);
        }
        Some(Frame { canvas: c, x: area.l, y: area.t })
    }

    /// The fan at rest, as large as its bounds (for closing it).
    pub fn fan_picture(&mut self, fan: &Fan) -> Option<super::paint::Bitmap> {
        let b = fan.bounds();
        let r = self.look.rect(b.x, b.y, b.w, b.h).bounds();
        let Frame { mut canvas, x, y } = self.fan_frame(fan)?;
        let mut c = Canvas::new(r.r - r.l, r.b - r.t)?;
        c.clear(0);
        c.blit(&canvas.picture(), x - r.l, y - r.t, 255);
        Some(c.picture())
    }

    /// One entry with its label, and where the icon's centre is on the picture.
    fn fan_item(&self, id: &str, fan: &Fan) -> Option<(super::paint::Bitmap, (f64, f64))> {
        let (k, size) = (self.look.k, fan.size);
        const PAD: f64 = 16.0;
        let name = text::render(self.name_of(id), &Font::new("Segoe UI Variable Text", 12.5 * k, 400, 17.0 * k), (LABEL_W - 20.0) * k, 1, Align::Left);
        let label = (name.w as f64 - 2.0 * text::SIDE) / k + 20.0;
        let w = size + LABEL_GAP + label + 2.0 * PAD;
        let mut c = Canvas::new(self.look.px(w), self.look.px(size + 2.0 * PAD))?;
        c.clear(0);
        let x = if fan.side > 0.0 { PAD } else { PAD + label + LABEL_GAP };
        let hot = self.hover.as_deref() == Some(id);
        let icon = self.look.rect(x, PAD, size, size);
        if self.selection().iter().any(|i| i == id) {
            c.fill_round(icon, icon.w * 0.22, Fill::Solid(scene::px(self.look.theme.accent_soft)));
            c.ring(icon.inset(-2.0 * k), icon.w * 0.22 + 2.0 * k, 2.0 * k, scene::px(self.look.theme.accent.fade(0.6)));
        }
        if hot {
            // a little larger under the pointer
            let side = self.look.px(size + 2.0 * PAD);
            let mut one = Canvas::new(side, side)?;
            one.clear(0);
            self.draw_icon(&mut one, id, PAD, PAD, size);
            let mid = side as f64 / 2.0;
            c.warp(&one.picture(), &Place::flat((mid, mid), (icon.x + icon.w / 2.0, icon.y + icon.h / 2.0), 1.06, 0.0), 255, Edge::Clear);
        } else {
            self.draw_icon(&mut c, id, x, PAD, size);
        }
        let (lh, lx) = (24.0, if fan.side > 0.0 { PAD + size + LABEL_GAP } else { PAD });
        let r = self.look.rect(lx, PAD + (size - lh) / 2.0, label, lh);
        c.box_shadow(r, 8.0 * k, 2.0 * k, 8.0 * k, rgba(0, 0, 0, 0.3));
        c.fill_round(r, 8.0 * k, Fill::Solid(rgba(20, 20, 24, 0.82)));
        c.text(&name, (r.x + 10.0 * k - text::SIDE).round() as i32, (r.y + (r.h - name.h as f64) / 2.0).round() as i32, 0xffff_ffff);
        Some((c.picture(), (icon.x + icon.w / 2.0, icon.y + icon.h / 2.0)))
    }
}
