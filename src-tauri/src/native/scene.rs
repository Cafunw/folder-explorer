//! How a desktop cell looks: icon or group box, label, selection. Positions come in as CSS pixels of
//! the desktop window (like the grid) and are drawn at `Look::k` device pixels each.

use super::fx;
use super::glyphs::{glyph, Glyph};
use super::paint::{self, Area, Bitmap, Canvas, Edge, Fill, Mask, Place, RectF};
use super::settings::{GroupTile, Rgba, Theme};
use super::text::{self, Align, Font};
use super::types::SelectionStyle;

/// grid.rs ICON_TOP
pub const ICON_TOP: f64 = 5.0;
/// CSS px of drop shadow around an icon picture (see `icon_picture`).
const ICON_PAD: f64 = 6.0;
/// CSS px a label's shadow reaches.
const LABEL_PAD: f64 = 9.0;
/// Almost invisible, but not nothing: Windows sends the mouse through fully transparent pixels.
pub const BACKDROP: u32 = 0x0100_0000;

/// Premultiplied pixel of a colour.
pub fn px(c: Rgba) -> u32 {
    paint::rgba(c.r, c.g, c.b, c.a)
}

const WHITE: Rgba = Rgba::new(255, 255, 255, 1.0);

/// Everything the settings decide about the drawing.
pub struct Look {
    /// device pixels per CSS pixel
    pub k: f64,
    pub font: Font,
    pub labels: bool,
    pub label_lines: usize,
    pub theme: Theme,
    pub icon_opacity: f64,
    pub selection: SelectionStyle,
}

/// A label ready to draw: text and shadow coverage.
pub struct Label {
    pub text: String,
    glyphs: Mask,
    shadow: Mask,
    pad: i32,
}

impl Label {
    /// Height of the text (device px).
    pub fn height(&self) -> i32 {
        self.glyphs.h
    }
}

impl Look {
    pub fn px(&self, css: f64) -> i32 {
        (css * self.k).round() as i32
    }

    pub fn rect(&self, x: f64, y: f64, w: f64, h: f64) -> RectF {
        // whole device pixels, so 1 px lines stay sharp
        let (l, t) = ((x * self.k).round(), (y * self.k).round());
        RectF::new(l, t, ((x + w) * self.k).round() - l, ((y + h) * self.k).round() - t)
    }

    /// Text with this look's shadow, at most `max_w` CSS px wide.
    pub fn label(&self, s: &str, font: &Font, max_w: f64, lines: usize, align: Align) -> Label {
        let glyphs = text::render(s, font, max_w * self.k, lines, align);
        let pad = self.px(LABEL_PAD);
        let mut shadow = Mask::default();
        if let Some(layers) = self.theme.label_shadow.filter(|_| glyphs.w > 0) {
            let mut rest: Vec<f32> = Vec::new(); // what the layers still let through
            for s in &layers {
                let m = text::shadow(&glyphs, pad, s.blur / 2.0 * self.k, px(Rgba { a: 1.0, ..s.color }));
                let dy = self.px(s.y);
                if rest.is_empty() {
                    rest = vec![1.0; m.a.len()];
                    (shadow.w, shadow.h) = (m.w, m.h);
                }
                for y in dy.max(0)..m.h {
                    for x in 0..m.w {
                        let a = m.a[((y - dy) * m.w + x) as usize] as f32 / 255.0 * s.color.a as f32;
                        rest[(y * m.w + x) as usize] *= 1.0 - a;
                    }
                }
            }
            shadow.a = rest.iter().map(|r| ((1.0 - r) * 255.0 + 0.5) as u8).collect();
        }
        Label { text: s.to_string(), glyphs, shadow, pad }
    }

    /// `cx` = centre of the text, `y` = its top (CSS px).
    pub fn draw_label(&self, c: &mut Canvas, l: &Label, cx: f64, y: f64, opacity: f64) {
        let x = (cx * self.k - l.glyphs.w as f64 / 2.0).round() as i32;
        self.draw_label_at(c, l, x, self.px(y), opacity);
    }

    /// `x`, `y` = top left in device pixels.
    pub fn draw_label_at(&self, c: &mut Canvas, l: &Label, x: i32, y: i32, opacity: f64) {
        if l.glyphs.w == 0 {
            return;
        }
        if self.theme.label_bg.a > 0.0 {
            let r = RectF::new((x - self.px(3.0)) as f64, (y - self.px(1.0)) as f64, (l.glyphs.w + self.px(6.0)) as f64, (l.glyphs.h + self.px(3.0)) as f64);
            c.fill_round(r, 6.0 * self.k, Fill::Solid(px(self.theme.label_bg.fade(opacity))));
        }
        if let Some([s, _]) = self.theme.label_shadow {
            c.mask(&l.shadow, x - l.pad, y - l.pad, px(Rgba { a: opacity, ..s.color }));
        }
        c.text(&l.glyphs, x, y, px(self.theme.label_color.fade(opacity)));
    }

    /// An icon as it is drawn; a little one inside a group box (not of the `main` sizes) has no shadow and
    /// no plate of its own.
    pub fn finished(&self, raw: &Bitmap, px: i32, main: &[i32]) -> Bitmap {
        if main.contains(&px) {
            self.icon_picture(raw, px)
        } else {
            raw.fitted(px, px)
        }
    }

    /// The picture of an icon `px` device pixels large, with its soft drop shadow around it or on its plate.
    pub fn icon_picture(&self, raw: &Bitmap, px: i32) -> Bitmap {
        if let Some(plate) = self.theme.plate {
            let t = &self.theme;
            return raw.on_plate(px, self.px(ICON_PAD), t.plate_radius, t.plate_pad, self::px(plate));
        }
        raw.fitted(px, px).with_shadow(self.px(ICON_PAD), self.px(2.0), 1.5 * self.k, 0.28)
    }
}

/// One little picture on a closed group.
pub enum Mini<'a> {
    Icon(&'a Bitmap),
    /// a group inside the group
    Group,
    /// its picture isn't there yet
    Empty,
}

/// What a closed group says about itself.
#[derive(Default)]
pub struct Marks {
    /// instead of the little pictures
    pub lock: Option<Glyph>,
    /// top right and bottom left
    pub kind: Option<Glyph>,
    pub display: Option<Glyph>,
    /// how many entries are too old (top left)
    pub stale: usize,
}

/// A closed group's box.
pub struct GroupBox<'a> {
    pub tile: GroupTile,
    /// 0..0.5 of the size
    pub radius: f64,
    /// pictures per row (2 or 3)
    pub n: usize,
    pub minis: Vec<Mini<'a>>,
    pub marks: Marks,
}

pub enum Picture<'a> {
    /// from `Look::icon_picture`; None = still loading
    Icon(Option<&'a Bitmap>),
    Group(GroupBox<'a>),
}

/// What letting go over an entry would do to it.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Mark {
    Into,
    Recycle,
    /// the files open with this app
    App,
}

/// How a cell is drawn at this moment.
#[derive(Clone, Copy)]
pub struct Pose<'a> {
    pub selected: bool,
    /// hover plate, 0..1
    pub back: f64,
    pub mark: Option<Mark>,
    /// the plate an icon becomes a group on, 0..1 (a spring may go past it), its corners' share
    pub plate: f64,
    pub plate_radius: f64,
    /// the icon: moved up or down (CSS px), larger, tilted (axis, degrees)
    pub dy: f64,
    pub scale: f64,
    pub tilt: Option<((f64, f64), f64)>,
    /// turned in place (degrees), while the icons are edited
    pub turn: f64,
    /// shadow of a lifted icon and glow, 0..1, with the icon's shape
    pub lift: f64,
    pub glow: f64,
    pub shade: Option<&'a Mask>,
    pub label: f64,
    /// opacity of everything
    pub fade: f64,
}

impl Pose<'_> {
    pub const REST: Pose<'static> = Pose {
        selected: false,
        back: 0.0,
        mark: None,
        plate: 0.0,
        plate_radius: 0.0,
        dy: 0.0,
        scale: 1.0,
        tilt: None,
        turn: 0.0,
        lift: 0.0,
        glow: 0.0,
        shade: None,
        label: 1.0,
        fade: 1.0,
    };

    /// Nothing reaches further than usual.
    pub fn is_plain(&self) -> bool {
        self.mark.is_none() && self.plate == 0.0 && self.dy == 0.0 && self.scale == 1.0 && self.tilt.is_none() && self.turn == 0.0 && self.lift == 0.0 && self.glow == 0.0
    }
}

/// Side of one little picture, and the space around and between them, of a box `size` large.
pub fn mini_layout(size: f64, n: usize) -> (f64, f64, f64) {
    let (pad, gap) = if n == 3 { (size * 0.12, size * 0.055) } else { (size * 0.16, size * 0.08) };
    ((size - pad * 2.0 - gap * (n as f64 - 1.0)) / n as f64, pad, gap)
}

/// CSS px around a group box that is drawn as a picture: its shadow.
const GROUP_PAD: f64 = 14.0;

/// Draws one cell: `x`, `y`, `w`, `h`, the icon `size` large (CSS px of the window).
pub fn tile(c: &mut Canvas, look: &Look, (x, y, w, h): (f64, f64, f64, f64), size: f64, pic: &Picture, label: Option<&Label>, p: &Pose) {
    let k = look.k;
    back(c, look, x, y, w, h, p);
    let (ix, iy) = (x + (w - size) / 2.0, y + ICON_TOP + p.dy);
    let icon = |inset: f64| {
        let side = size * p.scale * (1.0 - 2.0 * inset);
        RectF::new((ix + (size - side) / 2.0) * k, (iy + (size - side) / 2.0) * k, side * k, side * k)
    };
    if p.plate > 0.01 {
        let side = size * 1.32 * (0.6 + 0.4 * p.plate);
        let r = RectF::new((ix + (size - side) / 2.0) * k, (iy + (size - side) / 2.0) * k, side * k, side * k);
        let (radius, a) = (r.w * p.plate_radius, p.plate.min(1.0) * p.fade);
        c.box_shadow(r, radius, 8.0 * k, 24.0 * k, paint::rgba(0, 0, 0, 0.25 * a));
        c.fill_round(r, radius, Fill::Solid(px(WHITE.fade(0.28 * a))));
        c.ring(r, radius, k.round().max(1.0), px(WHITE.fade(0.35 * a)));
    }
    let shade = |c: &mut Canvas, dy: f64, color: u32| {
        if let Some(m) = p.shade {
            let (cx, cy) = ((ix + size / 2.0) * k, (iy + size / 2.0 + dy) * k);
            c.mask(m, (cx - m.w as f64 / 2.0).round() as i32, (cy - m.h as f64 / 2.0).round() as i32, color);
        }
    };
    if p.lift > 0.0 {
        let contact = RectF::new((ix + size * 0.16) * k, (iy + size + 1.0) * k, size * 0.68 * k, 8.0 * k);
        c.halo(contact, paint::rgba(0, 0, 0, 0.32 * p.lift * p.fade));
        shade(c, 6.0, paint::rgba(0, 0, 0, 0.38 * p.lift * p.fade));
    }
    if p.glow > 0.0 {
        c.halo(icon(-0.22), px(look.theme.accent.fade(0.62 * p.glow * p.fade)));
        shade(c, 0.0, px(look.theme.accent.fade(0.85 * p.glow * p.fade)));
    }

    let opacity = look.icon_opacity * p.fade;
    let solid = (opacity * 255.0 + 0.5) as u32;
    let flat = (p.scale - 1.0).abs() < 1e-3 && p.tilt.is_none() && p.turn == 0.0;
    let exact = look.px(size) + 2 * look.px(ICON_PAD);
    // its centre (device px), turned towards the pointer as seen from the cell's centre
    let centre = ((ix + size / 2.0) * k, (iy + size / 2.0) * k);
    let place = |b: &Bitmap, scale: f64| {
        let half = (b.w as f64 / 2.0, b.h as f64 / 2.0);
        let Some((axis, degrees)) = p.tilt else { return Place::flat(half, centre, scale, p.turn) };
        let eye = ((x + w / 2.0) * k, (y + h / 2.0) * k);
        Place::of(|u, v| {
            let [tx, ty, tz] = fx::turned(axis, degrees, (u - half.0) * scale, (v - half.1) * scale);
            let depth = 1.0 - tz / (fx::TILT_DEPTH * k);
            [centre.0 + tx + eye.0 * (depth - 1.0), centre.1 + ty + eye.1 * (depth - 1.0), depth]
        })
    };
    match pic {
        Picture::Icon(Some(b)) if flat && b.w == exact => {
            let pad = look.px(ICON_PAD);
            c.blit(b, look.px(ix) - pad, look.px(iy) - pad, solid);
        }
        Picture::Icon(Some(b)) => c.warp(b, &place(b, p.scale * exact as f64 / b.w as f64), solid, Edge::Clear),
        Picture::Icon(None) => {}
        Picture::Group(g) if flat => group(c, look, ix, iy, size, g, opacity),
        Picture::Group(g) => {
            let side = look.px(size + 2.0 * GROUP_PAD);
            if let Some(mut t) = Canvas::new(side, side) {
                t.clear(0);
                group(&mut t, look, GROUP_PAD, GROUP_PAD, size, g, 1.0);
                let b = t.picture();
                c.warp(&b, &place(&b, p.scale), solid, Edge::Clear);
            }
        }
    }
    if let Some(m) = p.mark {
        let (r, accent) = (icon(-0.10), look.theme.accent);
        let (line, soft) = match m {
            Mark::Into => (WHITE.fade(0.85), look.theme.accent_soft),
            Mark::Recycle => (Rgba::new(255, 107, 107, 1.0), Rgba::new(255, 80, 80, 0.3)),
            Mark::App => (accent, look.theme.accent_soft),
        };
        let radius = r.w * 0.28;
        if m == Mark::App {
            c.box_shadow(r, radius, 0.0, 16.0 * k, px(soft.fade(p.fade)));
            c.fill_round(r, radius, Fill::Solid(px(accent.fade(0.16 * p.fade))));
        }
        c.ring(r.inset(-4.0 * k), radius + 4.0 * k, 4.0 * k, px(soft.fade(p.fade)));
        c.ring(r, radius, 2.0 * k, px(line.fade(p.fade)));
    }
    if let Some(l) = label.filter(|_| p.label * p.fade > 0.004 && p.mark != Some(Mark::App)) {
        look.draw_label(c, l, x + w / 2.0, y + ICON_TOP + size + 5.0, p.label * p.fade);
    }
}

/// Hover and selection plate behind a cell.
fn back(c: &mut Canvas, look: &Look, x: f64, y: f64, w: f64, h: f64, p: &Pose) {
    let r = look.rect(x + 3.0, y + 1.0, w - 6.0, h - 3.0);
    let (radius, line) = (9.0 * look.k, look.k.round().max(1.0));
    let s = look.theme.selection.fade(p.fade);
    let (fill, edge, width) = match (p.selected, look.selection) {
        (true, SelectionStyle::Fill) => (px(s.fade(0.30)), px(s.fade(0.55)), line),
        (true, SelectionStyle::Outline) => (0, px(s.fade(0.90)), 2.0 * look.k),
        (true, SelectionStyle::Glow) => {
            c.box_shadow(r, radius, 0.0, 16.0 * look.k, px(s.fade(0.60)));
            (px(s.fade(0.14)), px(s.fade(0.55)), line)
        }
        (false, _) if p.back > 0.0 => (px(WHITE.fade(0.10 * p.back * p.fade)), px(WHITE.fade(0.14 * p.back * p.fade)), line),
        _ => return,
    };
    c.fill_round(r, radius, Fill::Solid(fill));
    c.ring(r, radius, width, edge);
}

fn group(c: &mut Canvas, look: &Look, x: f64, y: f64, size: f64, g: &GroupBox, fade: f64) {
    let px = |c: Rgba| px(c.fade(fade));
    let r = look.rect(x, y, size, size);
    let radius = r.w * g.radius;
    let line = look.k.round().max(1.0);
    let t = &g.tile;
    for s in t.shadows.iter().filter(|s| !s.inset) {
        c.box_shadow(r, radius, s.y * look.k, s.blur * look.k, px(s.color));
    }
    c.fill_round(r, radius, Fill::Solid(px(t.background)));
    let clip = c.clip();
    if let Some(sheen) = t.gradient {
        // light from above, gone at `end` of the height
        c.set_clip(Area { b: (r.y + r.h * sheen.end) as i32, ..r.bounds() }.intersect(clip));
        c.fill_round(r, radius, Fill::Fade(px(sheen.top), sheen.end));
        c.set_clip(clip);
    }
    c.ring(r, radius, (t.border.width * look.k).max(if t.border.width > 0.0 { 1.0 } else { 0.0 }), px(t.border.color));
    for s in t.shadows.iter().filter(|s| s.inset) {
        if s.blur > 0.0 {
            c.inner_glow(r, radius, s.blur * look.k, px(s.color));
        } else {
            // light catching the top edge
            c.set_clip(Area { b: (r.y + radius).ceil() as i32, ..r.bounds() }.intersect(clip));
            c.ring(RectF { y: r.y + line, h: r.h + radius, ..r }, radius, line, px(s.color));
            c.set_clip(clip);
        }
    }
    let (mini, pad, gap) = mini_layout(size, g.n);
    for (i, m) in g.minis.iter().enumerate().take(g.n * g.n) {
        let (col, row) = ((i % g.n) as f64, (i / g.n) as f64);
        let (mx, my) = (x + pad + col * (mini + gap), y + pad + row * (mini + gap));
        match m {
            Mini::Icon(b) => {
                let (dx, dy) = ((mini * look.k - b.w as f64) / 2.0, (mini * look.k - b.h as f64) / 2.0);
                c.blit(b, (mx * look.k + dx).round() as i32, (my * look.k + dy).round() as i32, (fade * 255.0 + 0.5) as u32);
            }
            Mini::Group => {
                let r = look.rect(mx, my, mini, mini);
                c.fill_round(r, r.w * 0.28, Fill::Solid(px(WHITE.fade(0.35))));
                c.ring(r, r.w * 0.28, line, px(WHITE.fade(0.4)));
            }
            Mini::Empty => {}
        }
    }
    marks(c, look, (x, y, size), g, fade);
}

/// The lock and the little badges in a group box's corners.
fn marks(c: &mut Canvas, look: &Look, (x, y, size): (f64, f64, f64), g: &GroupBox, fade: f64) {
    let (k, m) = (look.k, &g.marks);
    let px = |c: Rgba| px(c.fade(fade));
    let sign = |c: &mut Canvas, g: Glyph, side: f64, stroke: f64, (cx, cy): (f64, f64), color: Rgba| {
        let b = glyph(g, side * k, stroke);
        c.mask(&b, (cx * k - b.w as f64 / 2.0).round() as i32, (cy * k - b.h as f64 / 2.0).round() as i32, px(color));
    };
    if let Some(l) = m.lock {
        let at = (x + size / 2.0, y + size / 2.0);
        sign(c, l, (size * 0.4).max(12.0), 2.2, (at.0, at.1 + 1.0), Rgba::new(0, 0, 0, 0.45));
        sign(c, l, (size * 0.4).max(12.0), 2.2, at, WHITE.fade(0.92));
    }
    let b = (size * 0.27).round().max(11.0);
    let inset = (g.radius * size * 0.3 - b * 0.22).max(1.0);
    let plate = |c: &mut Canvas, bx: f64, by: f64, w: f64, color: Rgba| {
        let r = RectF::new(bx * k, by * k, w * k, b * k);
        c.box_shadow(r, r.h / 2.0, k, 3.0 * k, px(Rgba::new(0, 0, 0, 0.35)));
        c.fill_round(r, r.h / 2.0, Fill::Solid(px(color)));
    };
    let dark = Rgba::new(16, 16, 20, 0.58);
    for (g, bx, by) in [(m.kind, x + size - inset - b, y + inset), (m.display, x + inset, y + size - inset - b)] {
        if let Some(g) = g {
            plate(c, bx, by, b, dark);
            sign(c, g, (b * 0.62).round(), 2.4, (bx + b / 2.0, by + b / 2.0), WHITE);
        }
    }
    if m.stale > 0 {
        let t = text::render(&m.stale.to_string(), &Font::new("Segoe UI Variable Text", (b * 0.6).max(8.0) * k, 700, b * k), 60.0 * k, 1, Align::Center);
        let w = ((t.w as f64 - 2.0 * text::SIDE) / k + 6.0).max(b);
        plate(c, x + inset, y + inset, w, Rgba::new(245, 158, 11, 1.0));
        c.text(&t, ((x + inset + w / 2.0) * k - t.w as f64 / 2.0).round() as i32, ((y + inset + b / 2.0) * k - t.h as f64 / 2.0).round() as i32, px(WHITE));
    }
}

/// Device pixels a cell may draw on: its shadows and a long selected label reach past it.
pub fn reach(look: &Look, (x, y, w, h): (f64, f64, f64, f64), size: f64, selected: bool, label: Option<&Label>) -> Area {
    let r = look.rect(x, y, w, h).bounds().grow(look.px(LABEL_PAD + 3.0));
    let text = label.map_or(i32::MIN, |l| look.px(y + ICON_TOP + size + 5.0) + l.glyphs.h + l.pad + look.px(2.0));
    let glow = if selected && look.selection == SelectionStyle::Glow { look.px(24.0) } else { 0 };
    Area { b: r.b.max(text), ..r }.grow(glow)
}
