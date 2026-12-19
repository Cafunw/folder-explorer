//! Software drawing for the native desktop: premultiplied 0xAARRGGBB pixels, no GPU, no libraries.
//! A `Canvas` is a GDI DIB, so GDI can hand it to the layered window as it is.

use std::ffi::c_void;

use windows::Win32::Graphics::Gdi::*;

/// Premultiplied pixel from a straight colour and an alpha of 0..1.
pub fn rgba(r: u8, g: u8, b: u8, a: f64) -> u32 {
    let a = (a.clamp(0.0, 1.0) * 255.0 + 0.5) as u32;
    let m = |c: u8| (c as u32 * a + 127) / 255;
    a << 24 | m(r) << 16 | m(g) << 8 | m(b)
}

/// `p` × a/255, per channel.
#[inline]
pub fn scale(p: u32, a: u32) -> u32 {
    let rb = (p & 0x00ff_00ff) * a + 0x0080_0080;
    let rb = ((rb + ((rb >> 8) & 0x00ff_00ff)) >> 8) & 0x00ff_00ff;
    let ag = ((p >> 8) & 0x00ff_00ff) * a + 0x0080_0080;
    let ag = (ag + ((ag >> 8) & 0x00ff_00ff)) & 0xff00_ff00;
    rb | ag
}

#[inline]
fn over(dst: u32, src: u32) -> u32 {
    match src >> 24 {
        255 => src,
        0 => dst,
        a => src + scale(dst, 255 - a),
    }
}

/// Four neighbouring pixels weighted by how far a point is from the first (0..256 to the right and down).
#[inline]
fn blend(p: [u32; 4], fx: u32, fy: u32) -> u32 {
    let d = (fx * fy) >> 8;
    let weight = [256 + d - fx - fy, fx - d, fy - d, d]; // together 256
    let (mut rb, mut ag) = (0u32, 0u32);
    for i in 0..4 {
        rb += (p[i] & 0x00ff_00ff) * weight[i];
        ag += (p[i] >> 8 & 0x00ff_00ff) * weight[i];
    }
    (rb >> 8 & 0x00ff_00ff) | (ag & 0xff00_ff00)
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct RectF {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

impl RectF {
    pub fn new(x: f64, y: f64, w: f64, h: f64) -> Self {
        RectF { x, y, w, h }
    }
    pub fn inset(self, d: f64) -> Self {
        RectF { x: self.x + d, y: self.y + d, w: self.w - 2.0 * d, h: self.h - 2.0 * d }
    }
    pub fn contains(&self, x: f64, y: f64) -> bool {
        x >= self.x && y >= self.y && x < self.x + self.w && y < self.y + self.h
    }
    /// The whole pixels it touches.
    pub fn bounds(&self) -> Area {
        Area {
            l: self.x.floor() as i32,
            t: self.y.floor() as i32,
            r: (self.x + self.w).ceil() as i32,
            b: (self.y + self.h).ceil() as i32,
        }
    }
}

/// Whole-pixel rectangle, right and bottom exclusive.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Area {
    pub l: i32,
    pub t: i32,
    pub r: i32,
    pub b: i32,
}

impl Area {
    pub fn is_empty(&self) -> bool {
        self.r <= self.l || self.b <= self.t
    }
    pub fn intersect(self, o: Area) -> Area {
        Area { l: self.l.max(o.l), t: self.t.max(o.t), r: self.r.min(o.r), b: self.b.min(o.b) }
    }
    /// Bounding box of both; an empty one doesn't count.
    pub fn union(self, o: Area) -> Area {
        if self.is_empty() {
            return o;
        }
        if o.is_empty() {
            return self;
        }
        Area { l: self.l.min(o.l), t: self.t.min(o.t), r: self.r.max(o.r), b: self.b.max(o.b) }
    }
    pub fn grow(self, d: i32) -> Area {
        Area { l: self.l - d, t: self.t - d, r: self.r + d, b: self.b + d }
    }
}

/// A picture ready to blit.
#[derive(Clone, Default)]
pub struct Bitmap {
    pub w: i32,
    pub h: i32,
    pub px: Vec<u32>,
}

/// Coverage only (text, shadows); the colour comes when it is drawn.
#[derive(Clone, Default)]
pub struct Mask {
    pub w: i32,
    pub h: i32,
    pub a: Vec<u8>,
}

impl Bitmap {
    /// From straight-alpha RGBA bytes.
    pub fn from_rgba(w: u32, h: u32, bytes: &[u8]) -> Bitmap {
        let px = bytes
            .as_chunks::<4>()
            .0
            .iter()
            .map(|p| {
                let a = p[3] as u32;
                let m = |c: u8| (c as u32 * a + 127) / 255;
                a << 24 | m(p[0]) << 16 | m(p[1]) << 8 | m(p[2])
            })
            .collect();
        Bitmap { w: w as i32, h: h as i32, px }
    }

    /// Fits the picture into `w` × `h` (keeping its shape, centred), averaging the source pixels.
    pub fn fitted(&self, w: i32, h: i32) -> Bitmap {
        if (self.w == w && self.h == h) || self.w <= 0 || self.h <= 0 {
            return self.clone();
        }
        let k = (w as f64 / self.w as f64).min(h as f64 / self.h as f64);
        let size = |n: i32, max: i32| ((n as f64 * k).round() as i32).clamp(1, max);
        let (dw, dh) = (size(self.w, w), size(self.h, h));
        let mut out = Bitmap { w, h, px: vec![0; (w * h) as usize] };
        let (ox, oy) = ((w - dw) / 2, (h - dh) / 2);
        let (cols, rows) = (spans(self.w, dw), spans(self.h, dh));
        for (y, row) in rows.iter().enumerate() {
            for (x, col) in cols.iter().enumerate() {
                let mut sum = [0f32; 4];
                for (sy, wy) in row.pixels() {
                    let line = (sy * self.w) as usize;
                    for (sx, wx) in col.pixels() {
                        let p = self.px[line + sx as usize];
                        for (i, s) in sum.iter_mut().enumerate() {
                            *s += ((p >> (i * 8)) & 255) as f32 * wx * wy;
                        }
                    }
                }
                let c = |i: usize| ((sum[i] + 0.5) as u32).min(255) << (i * 8);
                out.px[((oy + y as i32) * w + ox + x as i32) as usize] = c(0) | c(1) | c(2) | c(3);
            }
        }
        out
    }

    /// Half as wide and high, for drawing it much smaller without flicker.
    pub fn half(&self) -> Bitmap {
        self.shrunk(2)
    }

    /// `n` times smaller, each pixel the average of `n` × `n`.
    pub fn shrunk(&self, n: i32) -> Bitmap {
        let (w, h) = ((self.w / n).max(1), (self.h / n).max(1));
        let mut px = vec![0u32; (w * h) as usize];
        bands(&mut px, w, 0, self.w.saturating_mul(self.h), |y, line| {
            for (x, d) in line.iter_mut().enumerate() {
                let (mut sum, mut count) = ([0u32; 4], 0);
                for sy in y * n..((y + 1) * n).min(self.h) {
                    let from = sy * self.w;
                    for sx in x as i32 * n..((x as i32 + 1) * n).min(self.w) {
                        let p = self.px[(from + sx) as usize];
                        sum = [sum[0] + (p & 255), sum[1] + (p >> 8 & 255), sum[2] + (p >> 16 & 255), sum[3] + (p >> 24)];
                        count += 1;
                    }
                }
                let c = |i: usize| (sum[i] + count / 2) / count.max(1);
                *d = c(0) | c(1) << 8 | c(2) << 16 | c(3) << 24;
            }
        });
        Bitmap { w, h, px }
    }

    /// Blurred, transparency included.
    pub fn blurred(&self, sigma: f64) -> Bitmap {
        let mut ch: Vec<Mask> = (0..4).map(|i| self.channel(i * 8)).collect();
        std::thread::scope(|s| {
            for m in &mut ch {
                s.spawn(move || m.blur(sigma));
            }
        });
        // rounding may lift a colour above its alpha
        let at = |i: usize, c: usize| ch[c].a[i].min(ch[3].a[i]) as u32;
        let px = (0..self.px.len()).map(|i| at(i, 0) | at(i, 1) << 8 | at(i, 2) << 16 | at(i, 3) << 24).collect();
        Bitmap { w: self.w, h: self.h, px }
    }

    fn channel(&self, shift: u32) -> Mask {
        Mask { w: self.w, h: self.h, a: self.px.iter().map(|p| (p >> shift) as u8).collect() }
    }

    /// The picture's shape as a soft shadow (or a glow), `pad` larger on every side. Its own baked-in
    /// shadow doesn't count.
    pub fn silhouette(&self, pad: i32, sigma: f64) -> Mask {
        let (w, h) = (self.w + pad * 2, self.h + pad * 2);
        let mut m = Mask { w, h, a: vec![0; (w * h) as usize] };
        for y in 0..self.h {
            for x in 0..self.w {
                let a = self.px[(y * self.w + x) as usize] >> 24;
                m.a[((y + pad) * w + x + pad) as usize] = (a.saturating_sub(72) * 255 / 183) as u8;
            }
        }
        m.blur(sigma);
        m
    }

    /// Frosted glass: the picture (what is on the screen) without the pixels of `over` that lie on it,
    /// blurred, its colours a little stronger. Pixels where `skip` is set show something that isn't
    /// behind the glass. Opaque.
    pub fn frosted(&self, over: &Bitmap, skip: impl Fn(i32, i32) -> bool, sigma: f64, saturate: f64) -> Bitmap {
        // screen = over + (1 - alpha) × behind: blurring both sides and dividing leaves "behind", also
        // where an opaque icon hides it
        let n = self.px.len();
        let mut ch: Vec<Vec<f32>> = (0..4).map(|_| vec![0.0; n]).collect();
        for i in 0..n {
            if skip(i as i32 % self.w, i as i32 / self.w) {
                continue;
            }
            let (s, o) = (self.px[i], over.px[i]);
            let rest = 255 - (o >> 24);
            for (c, m) in ch.iter_mut().enumerate().take(3) {
                m[i] = ((s >> (c * 8) & 255).saturating_sub(o >> (c * 8) & 255)).min(rest) as f32;
            }
            ch[3][i] = rest as f32;
        }
        ch.iter_mut().for_each(|m| blur_lines(m, self.w, self.h, sigma));
        let px = (0..n)
            .map(|i| {
                let rest = (ch[3][i] as f64).max(1e-3);
                let c = |k: usize| (ch[k][i] as f64 * 255.0 / rest).min(255.0);
                let (b, g, r) = (c(0), c(1), c(2));
                let grey = 0.2126 * r + 0.7152 * g + 0.0722 * b;
                let v = |x: f64| (grey + (x - grey) * saturate).clamp(0.0, 255.0) as u32;
                0xff00_0000 | v(r) << 16 | v(g) << 8 | v(b)
            })
            .collect();
        Bitmap { w: self.w, h: self.h, px }
    }

    /// The picture on a plate `px` large, `inset` (a fraction of it) inside its edge, with `pad` clear pixels
    /// around it. `radii` = the corners as fractions: top left, top right, bottom right, bottom left.
    pub fn on_plate(&self, px: i32, pad: i32, radii: [f64; 4], inset: f64, color: u32) -> Bitmap {
        let side = px + pad * 2;
        let mut out = Bitmap { w: side, h: side, px: vec![0; (side * side) as usize] };
        let (r, half) = (RectF::new(pad as f64, pad as f64, px as f64, px as f64), side as f64 / 2.0);
        for (i, d) in out.px.iter_mut().enumerate() {
            let (x, y) = ((i as i32 % side) as f64 + 0.5, (i as i32 / side) as f64 + 0.5);
            let corner = match (x < half, y < half) {
                (true, true) => radii[0],
                (false, true) => radii[1],
                (false, false) => radii[2],
                (true, false) => radii[3],
            };
            *d = scale(color, level(coverage(r, corner * r.w, x, y)));
        }
        let inner = ((px as f64 * (1.0 - 2.0 * inset)).round() as i32).max(1);
        let (icon, at) = (self.fitted(inner, inner), pad + (px - inner) / 2);
        for y in 0..inner {
            for x in 0..inner {
                let d = &mut out.px[((y + at) * side + x + at) as usize];
                *d = over(*d, icon.px[(y * inner + x) as usize]);
            }
        }
        out
    }

    /// Adds a soft shadow below the picture: the result is `pad` larger on every side.
    pub fn with_shadow(&self, pad: i32, dy: i32, sigma: f64, alpha: f64) -> Bitmap {
        let (w, h) = (self.w + pad * 2, self.h + pad * 2);
        let mut m = Mask { w, h, a: vec![0; (w * h) as usize] };
        for y in 0..self.h {
            let to = y + pad + dy;
            if to < h {
                for x in 0..self.w {
                    m.a[(to * w + x + pad) as usize] = (self.px[(y * self.w + x) as usize] >> 24) as u8;
                }
            }
        }
        m.blur(sigma);
        let k = (alpha * 255.0) as u32;
        let mut px: Vec<u32> = m.a.iter().map(|&a| ((a as u32 * k + 127) / 255) << 24).collect();
        for y in 0..self.h {
            for x in 0..self.w {
                let d = &mut px[((y + pad) * w + x + pad) as usize];
                *d = over(*d, self.px[(y * self.w + x) as usize]);
            }
        }
        Bitmap { w, h, px }
    }
}

/// The stretch of source pixels one target pixel covers.
struct Span {
    a: f32,
    b: f32,
    /// the last source pixel there is (rounding may reach one further)
    max: i32,
}

fn spans(from: i32, to: i32) -> Vec<Span> {
    let k = from as f32 / to as f32;
    (0..to)
        .map(|i| {
            if k >= 1.0 {
                Span { a: i as f32 * k, b: (i + 1) as f32 * k, max: from - 1 }
            } else {
                // enlarging: blend the two nearest source pixels
                let c = (i as f32 + 0.5) * k;
                Span { a: (c - 0.5).max(0.0), b: (c + 0.5).min(from as f32), max: from - 1 }
            }
        })
        .collect()
}

impl Span {
    /// (source pixel, how much it counts); the weights add up to 1.
    fn pixels(&self) -> impl Iterator<Item = (i32, f32)> + '_ {
        let first = (self.a.floor() as i32).min(self.max);
        let last = (self.b.ceil() as i32 - 1).clamp(first, self.max);
        let total = (self.b - self.a).max(1e-6);
        (first..=last).map(move |i| (i, (self.b.min(i as f32 + 1.0) - self.a.max(i as f32)).max(0.0) / total))
    }
}

impl Mask {
    /// Gaussian blur as three box blurs.
    pub fn blur(&mut self, sigma: f64) {
        if sigma < 0.3 || self.w == 0 || self.h == 0 {
            return;
        }
        let mut line = Vec::new();
        for r in box_radii(sigma) {
            for y in 0..self.h {
                box_line(&mut self.a, (y * self.w) as usize, 1, self.w as usize, r, &mut line);
            }
            for x in 0..self.w {
                box_line(&mut self.a, x as usize, self.w as usize, self.h as usize, r, &mut line);
            }
        }
    }
}

/// Radii of three box blurs that together look like a Gaussian one.
fn box_radii(sigma: f64) -> [usize; 3] {
    // widths whose three passes add up to the wanted variance
    let ideal = (4.0 * sigma * sigma + 1.0).sqrt();
    let mut lo = ideal.floor() as i32;
    if lo % 2 == 0 {
        lo -= 1;
    }
    let m = ((12.0 * sigma * sigma - (3 * lo * lo + 12 * lo + 9) as f64) / (-4 * lo - 4) as f64).round() as i32;
    [0, 1, 2].map(|i| ((if i < m { lo } else { lo + 2 }) / 2) as usize)
}

/// `Mask::blur` without its rounding, for values that are divided by each other afterwards.
fn blur_lines(a: &mut [f32], w: i32, h: i32, sigma: f64) {
    let (w, h) = (w as usize, h as usize);
    let mut tmp: Vec<f32> = Vec::new();
    let mut pass = |a: &mut [f32], start: usize, step: usize, n: usize, r: usize| {
        tmp.clear();
        tmp.extend((0..n).map(|i| a[start + i * step]));
        let mut sum: f64 = tmp.iter().take(r + 1).map(|v| *v as f64).sum();
        for i in 0..n {
            a[start + i * step] = (sum / (2 * r + 1) as f64) as f32;
            if i + r + 1 < n {
                sum += tmp[i + r + 1] as f64;
            }
            if i >= r {
                sum -= tmp[i - r] as f64;
            }
        }
    };
    for r in box_radii(sigma) {
        (0..h).for_each(|y| pass(a, y * w, 1, w, r));
        (0..w).for_each(|x| pass(a, x, w, h, r));
    }
}

fn box_line(a: &mut [u8], start: usize, step: usize, n: usize, r: usize, tmp: &mut Vec<u8>) {
    tmp.clear();
    tmp.extend((0..n).map(|i| a[start + i * step]));
    let d = (2 * r + 1) as u32;
    let mut sum: u32 = tmp.iter().take(r + 1).map(|&v| v as u32).sum();
    for i in 0..n {
        a[start + i * step] = ((sum + d / 2) / d) as u8;
        if i + r + 1 < n {
            sum += tmp[i + r + 1] as u32;
        }
        if i >= r {
            sum -= tmp[i - r] as u32;
        }
    }
}

/// Where a picture goes: maps its pixels to the canvas, also in perspective.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Place([f64; 9]);

impl Place {
    /// From where each point goes, as x, y, w (seen at x / w, y / w; w = 1 without perspective).
    pub fn of(to: impl Fn(f64, f64) -> [f64; 3]) -> Place {
        let (o, x, y) = (to(0.0, 0.0), to(1.0, 0.0), to(0.0, 1.0));
        let row = |i: usize| [x[i] - o[i], y[i] - o[i], o[i]];
        let (a, b, c) = (row(0), row(1), row(2));
        Place([a[0], a[1], a[2], b[0], b[1], b[2], c[0], c[1], c[2]])
    }

    /// Scaled and turned (degrees) about `centre` of the picture, which lands on `to`.
    pub fn flat(centre: (f64, f64), to: (f64, f64), scale: f64, degrees: f64) -> Place {
        let (s, c) = degrees.to_radians().sin_cos();
        Place::of(|x, y| {
            let (dx, dy) = ((x - centre.0) * scale, (y - centre.1) * scale);
            [to.0 + dx * c - dy * s, to.1 + dx * s + dy * c, 1.0]
        })
    }

    fn apply(&self, x: f64, y: f64) -> (f64, f64, f64) {
        let m = &self.0;
        (m[0] * x + m[1] * y + m[2], m[3] * x + m[4] * y + m[5], m[6] * x + m[7] * y + m[8])
    }

    /// Positive = its front is seen.
    fn facing(&self) -> f64 {
        let m = &self.0;
        m[0] * (m[4] * m[8] - m[5] * m[7]) - m[1] * (m[3] * m[8] - m[5] * m[6]) + m[2] * (m[3] * m[7] - m[4] * m[6])
    }

    fn inverse(&self) -> Place {
        let (m, d) = (&self.0, self.facing());
        let c = |a: usize, b: usize, p: usize, q: usize| (m[a] * m[q] - m[b] * m[p]) / d;
        Place([c(4, 5, 7, 8), c(2, 1, 8, 7), c(1, 2, 4, 5), c(5, 3, 8, 6), c(0, 2, 6, 8), c(2, 0, 5, 3), c(3, 4, 6, 7), c(1, 0, 7, 6), c(0, 1, 3, 4)])
    }

    /// The pixels a `w` × `h` picture lands on; empty when its back is seen.
    pub fn bounds(&self, w: i32, h: i32) -> Area {
        let corners = [(0.0, 0.0), (w as f64, 0.0), (0.0, h as f64), (w as f64, h as f64)].map(|(x, y)| self.apply(x, y));
        if self.facing() <= 1e-9 || corners.iter().any(|c| c.2 < 1e-3) {
            return Area::default();
        }
        let seen = corners.map(|(x, y, w)| (x / w, y / w));
        let edge = |f: fn(f64, f64) -> f64, start: f64| seen.iter().fold((start, start), |(x, y), p| (f(x, p.0), f(y, p.1)));
        let (lo, hi) = (edge(f64::min, f64::MAX), edge(f64::max, f64::MIN));
        Area { l: lo.0.floor() as i32, t: lo.1.floor() as i32, r: hi.0.ceil() as i32, b: hi.1.ceil() as i32 }
    }
}

/// What lies around a picture that is drawn larger or turned.
#[derive(Clone, Copy, PartialEq)]
pub enum Edge {
    Clear,
    /// its outermost pixels go on
    Same,
}

/// Runs `f` for every line of `width` pixels (numbered from `first`), on several threads when `work`, the
/// number of pixels it really touches, is worth starting them.
fn bands(px: &mut [u32], width: i32, first: i32, work: i32, f: impl Fn(i32, &mut [u32]) + Sync) {
    const PER_THREAD: i32 = 150_000;
    let lines = px.len() / width.max(1) as usize;
    let threads = match work / PER_THREAD {
        0 => 1,
        n => std::thread::available_parallelism().map_or(1, |cores| cores.get()).min(n as usize + 1).min(8),
    };
    let run = |from: i32, part: &mut [u32]| {
        for (i, line) in part.chunks_exact_mut(width.max(1) as usize).enumerate() {
            f(from + i as i32, line);
        }
    };
    if threads == 1 {
        return run(first, px);
    }
    let each = lines.div_ceil(threads);
    std::thread::scope(|s| {
        for (i, part) in px.chunks_mut(each * width as usize).enumerate() {
            let run = &run;
            s.spawn(move || run(first + (i * each) as i32, part));
        }
    });
}

/// How strong a text's edge pixels become for its colour: Chromium (Skia's `SkMaskGamma`, sRGB, full
/// contrast) makes thin white strokes brighter than their plain coverage, and dark ones a little darker.
/// Measured against Edge: 57 of 255 becomes 130 in white and 51 in black.
pub fn text_curve(color: u32) -> &'static [u8; 256] {
    static CURVES: std::sync::OnceLock<[[u8; 256]; 8]> = std::sync::OnceLock::new();
    let linear = |v: f64| if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) };
    let encoded = |v: f64| if v <= 0.0031308 { v * 12.92 } else { 1.055 * v.powf(1.0 / 2.4) - 0.055 };
    let curves = CURVES.get_or_init(|| {
        std::array::from_fn(|i| {
            // drawn on the opposite brightness, as Skia assumes
            let (ink, behind) = (i as f64 / 7.0, 1.0 - i as f64 / 7.0);
            std::array::from_fn(|c| {
                let c = c as f64 / 255.0;
                let c = c + (1.0 - c) * linear(behind) * c;
                let seen = encoded(linear(ink) * c + linear(behind) * (1.0 - c));
                (((seen - behind) / (ink - behind)).clamp(0.0, 1.0) * 255.0).round() as u8
            })
        })
    });
    let a = (color >> 24).max(1);
    let channel = |s: u32| (color >> s & 255) * 255 / a;
    let light = (channel(16) * 2126 + channel(8) * 7152 + channel(0) * 722) / 10000;
    &curves[(light.min(255) >> 5) as usize]
}

/// What a rounded box is filled with.
#[derive(Clone, Copy)]
pub enum Fill {
    Solid(u32),
    /// full at the top, gone at this fraction of the height
    Fade(u32, f64),
}

impl Fill {
    fn at(self, t: f64) -> u32 {
        match self {
            Fill::Solid(c) => c,
            Fill::Fade(c, end) => scale(c, level(1.0 - t / end.max(1e-6))),
        }
    }
}

pub struct Canvas {
    pub dc: HDC,
    bmp: HBITMAP,
    old: HGDIOBJ,
    bits: *mut u32,
    pub w: i32,
    pub h: i32,
    clip: Area,
}

impl Canvas {
    /// Pages of the DIB cost memory only once they are touched, so a large canvas with a small clip
    /// stays cheap.
    pub fn new(w: i32, h: i32) -> Option<Canvas> {
        if w <= 0 || h <= 0 {
            return None;
        }
        unsafe {
            let dc = CreateCompatibleDC(None);
            if dc.is_invalid() {
                return None;
            }
            let bi = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: w,
                    biHeight: -h,
                    biPlanes: 1,
                    biBitCount: 32,
                    ..Default::default()
                },
                ..Default::default()
            };
            let mut bits: *mut c_void = std::ptr::null_mut();
            let Ok(bmp) = CreateDIBSection(None, &bi, DIB_RGB_COLORS, &mut bits, None, 0) else {
                let _ = DeleteDC(dc);
                return None;
            };
            let old = SelectObject(dc, bmp.into());
            Some(Canvas { dc, bmp, old, bits: bits as *mut u32, w, h, clip: Area { l: 0, t: 0, r: w, b: h } })
        }
    }

    pub fn set_clip(&mut self, a: Area) {
        self.clip = a.intersect(Area { l: 0, t: 0, r: self.w, b: self.h });
    }

    pub fn clip(&self) -> Area {
        self.clip
    }

    /// Pixels `x0..x1` of line `y`. Callers clip first.
    fn line(&mut self, y: i32, x0: i32, x1: i32) -> &mut [u32] {
        assert!(y >= 0 && y < self.h && x0 >= 0 && x1 <= self.w && x0 <= x1);
        // SAFETY: the DIB holds w × h pixels, lives as long as `self`, and the range is checked.
        unsafe { std::slice::from_raw_parts_mut(self.bits.add((y * self.w + x0) as usize), (x1 - x0) as usize) }
    }

    /// Replaces the clip area with `px`.
    pub fn clear(&mut self, px: u32) {
        let c = self.clip;
        if c.is_empty() {
            return;
        }
        for y in c.t..c.b {
            self.line(y, c.l, c.r).fill(px);
        }
    }

    pub fn pixels(&mut self) -> Vec<u32> {
        (0..self.h).flat_map(|y| self.line(y, 0, self.w).to_vec()).collect()
    }

    /// `opacity` 0..255
    pub fn blit(&mut self, b: &Bitmap, x: i32, y: i32, opacity: u32) {
        let a = Area { l: x, t: y, r: x + b.w, b: y + b.h }.intersect(self.clip);
        if a.is_empty() || opacity == 0 {
            return;
        }
        for py in a.t..a.b {
            let s = ((py - y) * b.w + a.l - x) as usize;
            let src = &b.px[s..s + (a.r - a.l) as usize];
            for (d, &s) in self.line(py, a.l, a.r).iter_mut().zip(src) {
                *d = over(*d, if opacity >= 255 { s } else { scale(s, opacity) });
            }
        }
    }

    /// Draws `b` where `place` puts it, blending its pixels. `opacity` 0..255
    pub fn warp(&mut self, b: &Bitmap, place: &Place, opacity: u32, edge: Edge) {
        let a = place.bounds(b.w, b.h).intersect(self.clip);
        if a.is_empty() || opacity == 0 {
            return;
        }
        let inv = place.inverse().0.map(|v| v as f32);
        let (bw, bh, width) = (b.w, b.h, self.w);
        // without perspective the source moves on evenly along a line
        let even = inv[6] == 0.0 && inv[7] == 0.0;
        let px = b.px.as_slice();
        // the four neighbours of a point, also at and past the edges
        let around = move |x: i32, y: i32| -> [u32; 4] {
            if x >= 0 && y >= 0 && x + 1 < bw && y + 1 < bh {
                let i = (y * bw + x) as usize;
                let (top, low) = (&px[i..i + 2], &px[i + bw as usize..i + bw as usize + 2]);
                return [top[0], top[1], low[0], low[1]];
            }
            let one = |x: i32, y: i32| match edge {
                Edge::Same => px[(y.clamp(0, bh - 1) * bw + x.clamp(0, bw - 1)) as usize],
                Edge::Clear if x < 0 || y < 0 || x >= bw || y >= bh => 0,
                Edge::Clear => px[(y * bw + x) as usize],
            };
            [one(x, y), one(x + 1, y), one(x, y + 1), one(x + 1, y + 1)]
        };
        // SAFETY: the DIB holds w × h pixels and lives as long as `self`; `a` lies inside.
        let lines = unsafe { std::slice::from_raw_parts_mut(self.bits.add((a.t * width) as usize), ((a.b - a.t) * width) as usize) };
        bands(lines, width, a.t, (a.r - a.l) * (a.b - a.t), |y, line| {
            let fy = y as f32 + 0.5;
            let (u0, v0, w0) = (inv[1] * fy + inv[2], inv[4] * fy + inv[5], inv[7] * fy + inv[8]);
            for (i, d) in line[a.l as usize..a.r as usize].iter_mut().enumerate() {
                let fx = (a.l + i as i32) as f32 + 0.5;
                let w = if even { inv[8] } else { inv[6] * fx + w0 };
                let (u, v) = ((inv[0] * fx + u0) / w - 0.5, (inv[3] * fx + v0) / w - 0.5);
                if edge == Edge::Clear && (u <= -1.0 || v <= -1.0 || u >= bw as f32 || v >= bh as f32) {
                    continue;
                }
                let (x, y) = (u.floor(), v.floor());
                let near = around(x as i32, y as i32);
                if near == [0; 4] {
                    continue;
                }
                let p = blend(near, ((u - x) * 256.0) as u32, ((v - y) * 256.0) as u32);
                *d = over(*d, if opacity >= 255 { p } else { scale(p, opacity) });
            }
        });
    }

    /// Soft ellipse: `color` in the middle, nothing at the edge.
    pub fn halo(&mut self, r: RectF, color: u32) {
        let a = r.bounds().intersect(self.clip);
        if a.is_empty() || r.w <= 0.0 || r.h <= 0.0 {
            return;
        }
        for y in a.t..a.b {
            let dy = (y as f64 + 0.5 - r.y - r.h / 2.0) / (r.h / 2.0);
            for (i, d) in self.line(y, a.l, a.r).iter_mut().enumerate() {
                let dx = ((a.l + i as i32) as f64 + 0.5 - r.x - r.w / 2.0) / (r.w / 2.0);
                let c = level(1.0 - dx.hypot(dy));
                if c != 0 {
                    *d = over(*d, scale(color, c));
                }
            }
        }
    }

    pub fn picture(&mut self) -> Bitmap {
        Bitmap { w: self.w, h: self.h, px: self.pixels() }
    }

    /// The part of the canvas inside `a`.
    pub fn cut(&mut self, a: Area) -> Bitmap {
        let a = a.intersect(Area { l: 0, t: 0, r: self.w, b: self.h });
        if a.is_empty() {
            return Bitmap::default();
        }
        let px = (a.t..a.b).flat_map(|y| self.line(y, a.l, a.r).to_vec()).collect();
        Bitmap { w: a.r - a.l, h: a.b - a.t, px }
    }

    /// Draws `b`, as large as the box, inside a rounded box.
    pub fn picture_round(&mut self, r: RectF, radius: f64, b: &Bitmap) {
        let a = r.bounds().intersect(self.clip);
        if a.is_empty() {
            return;
        }
        let o = r.bounds();
        let radius = radius.clamp(0.0, r.w.min(r.h) / 2.0);
        for y in a.t..a.b {
            for (i, d) in self.line(y, a.l, a.r).iter_mut().enumerate() {
                let x = a.l + i as i32;
                let (bx, by) = ((x - o.l).min(b.w - 1), (y - o.t).min(b.h - 1));
                let c = level(coverage(r, radius, x as f64 + 0.5, y as f64 + 0.5));
                if c != 0 {
                    *d = over(*d, scale(b.px[(by * b.w + bx) as usize], c));
                }
            }
        }
    }

    /// Draws a rendered text, its edges as strong as a browser's.
    pub fn text(&mut self, m: &Mask, x: i32, y: i32, color: u32) {
        let curve = text_curve(color);
        self.cover(m, x, y, color, |c| curve[c as usize]);
    }

    /// Draws `color` through a coverage mask.
    pub fn mask(&mut self, m: &Mask, x: i32, y: i32, color: u32) {
        self.cover(m, x, y, color, |c| c);
    }

    fn cover(&mut self, m: &Mask, x: i32, y: i32, color: u32, strength: impl Fn(u8) -> u8) {
        let a = Area { l: x, t: y, r: x + m.w, b: y + m.h }.intersect(self.clip);
        if a.is_empty() {
            return;
        }
        for py in a.t..a.b {
            let s = ((py - y) * m.w + a.l - x) as usize;
            let src = &m.a[s..s + (a.r - a.l) as usize];
            for (d, &c) in self.line(py, a.l, a.r).iter_mut().zip(src) {
                if c != 0 {
                    *d = over(*d, scale(color, strength(c) as u32));
                }
            }
        }
    }

    /// Rounded box with smooth edges.
    pub fn fill_round(&mut self, r: RectF, radius: f64, fill: Fill) {
        let a = r.bounds().intersect(self.clip);
        if a.is_empty() || r.w <= 0.0 || r.h <= 0.0 {
            return;
        }
        let radius = radius.clamp(0.0, r.w.min(r.h) / 2.0);
        let edge = radius.ceil() as i32 + 1;
        let b = r.bounds();
        // between the corners the coverage is the same on the whole line
        let (il, ir) = (b.l + edge, b.r - edge);
        for y in a.t..a.b {
            let cy = y as f64 + 0.5;
            let color = fill.at((cy - r.y) / r.h);
            let mid = scale(color, level(coverage(r, radius, r.x + r.w / 2.0, cy)));
            for (i, d) in self.line(y, a.l, a.r).iter_mut().enumerate() {
                let x = a.l + i as i32;
                if x >= il && x < ir {
                    *d = over(*d, mid);
                } else {
                    let c = level(coverage(r, radius, x as f64 + 0.5, cy));
                    if c != 0 {
                        *d = over(*d, scale(color, c));
                    }
                }
            }
        }
    }

    /// Line of `width` inside the edge of a rounded box.
    pub fn ring(&mut self, r: RectF, radius: f64, width: f64, color: u32) {
        let a = r.bounds().intersect(self.clip);
        if a.is_empty() || width <= 0.0 {
            return;
        }
        let radius = radius.clamp(0.0, r.w.min(r.h) / 2.0);
        let inner = r.inset(width);
        let ri = (radius - width).max(0.0);
        let depth = (radius.max(width).ceil() as i32) + 1;
        let b = r.bounds();
        for y in a.t..a.b {
            // below and above the corners only the left and right edge are there
            let middle = y >= b.t + depth && y < b.b - depth;
            let (skip_l, skip_r) = (b.l + width.ceil() as i32 + 1, b.r - width.ceil() as i32 - 1);
            let cy = y as f64 + 0.5;
            for (i, d) in self.line(y, a.l, a.r).iter_mut().enumerate() {
                let x = a.l + i as i32;
                if middle && x >= skip_l && x < skip_r {
                    continue;
                }
                let cx = x as f64 + 0.5;
                let c = level(coverage(r, radius, cx, cy) - coverage(inner, ri, cx, cy));
                if c != 0 {
                    *d = over(*d, scale(color, c));
                }
            }
        }
    }

    /// CSS `box-shadow: inset 0 0 blur color`: a glow along the inside of the edge.
    pub fn inner_glow(&mut self, r: RectF, radius: f64, blur: f64, color: u32) {
        let a = r.bounds().intersect(self.clip);
        if a.is_empty() {
            return;
        }
        let sigma = (blur / 2.0).max(0.1);
        let radius = radius.clamp(0.0, r.w.min(r.h) / 2.0);
        for y in a.t..a.b {
            let cy = y as f64 + 0.5;
            for (i, d) in self.line(y, a.l, a.r).iter_mut().enumerate() {
                let cx = (a.l + i as i32) as f64 + 0.5;
                let t = distance(r, radius, cx, cy);
                let c = level(coverage(r, radius, cx, cy) / (1.0 + (-1.7 * t / sigma).exp()));
                if c != 0 {
                    *d = over(*d, scale(color, c));
                }
            }
        }
    }

    /// CSS `box-shadow: 0 dy blur color` of a rounded box: soft, and not drawn under the box itself.
    pub fn box_shadow(&mut self, r: RectF, radius: f64, dy: f64, blur: f64, color: u32) {
        let sigma = (blur / 2.0).max(0.1);
        let s = RectF { y: r.y + dy, ..r };
        let a = s.inset(-3.0 * sigma).bounds().intersect(self.clip);
        if a.is_empty() {
            return;
        }
        let radius = radius.clamp(0.0, r.w.min(r.h) / 2.0);
        for y in a.t..a.b {
            let cy = y as f64 + 0.5;
            for (i, d) in self.line(y, a.l, a.r).iter_mut().enumerate() {
                let cx = (a.l + i as i32) as f64 + 0.5;
                let outside = 1.0 - coverage(r, radius, cx, cy);
                if outside <= 0.0 {
                    continue;
                }
                // a logistic curve is close to the blurred edge (normal distribution)
                let t = distance(s, radius.max(sigma), cx, cy) / sigma;
                let c = level(outside / (1.0 + (1.7 * t).exp()));
                if c != 0 {
                    *d = over(*d, scale(color, c));
                }
            }
        }
    }
}

impl Drop for Canvas {
    fn drop(&mut self) {
        unsafe {
            SelectObject(self.dc, self.old);
            let _ = DeleteObject(self.bmp.into());
            let _ = DeleteDC(self.dc);
        }
    }
}

fn level(c: f64) -> u32 {
    (c.clamp(0.0, 1.0) * 255.0 + 0.5) as u32
}

/// Signed distance to the edge of a rounded box (negative inside).
fn distance(r: RectF, radius: f64, x: f64, y: f64) -> f64 {
    let qx = (x - (r.x + r.w / 2.0)).abs() - r.w / 2.0 + radius;
    let qy = (y - (r.y + r.h / 2.0)).abs() - r.h / 2.0 + radius;
    qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - radius
}

fn coverage(r: RectF, radius: f64, x: f64, y: f64) -> f64 {
    (0.5 - distance(r, radius, x, y)).clamp(0.0, 1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn checked(w: i32, h: i32) -> Bitmap {
        let px = (0..w * h).map(|i| if (i % w / 4 + i / w / 4) % 2 == 0 { rgba(200, 40, 40, 1.0) } else { rgba(20, 60, 220, 0.6) }).collect();
        Bitmap { w, h, px }
    }

    #[test]
    fn blending_neighbours_stays_premultiplied_and_exact_at_the_pixels() {
        let p = [rgba(255, 255, 255, 1.0), rgba(255, 0, 0, 0.5), 0, rgba(0, 255, 40, 0.9)];
        assert_eq!(blend(p, 0, 0), p[0]);
        for fx in 0..=256 {
            for fy in (0..=256).step_by(16) {
                let c = blend(p, fx, fy);
                assert!([0, 8, 16].iter().all(|s| (c >> s & 255) <= (c >> 24)), "{fx} {fy}: {c:08x}");
                assert_eq!(blend([0xffff_ffff; 4], fx, fy), 0xffff_ffff);
            }
        }
    }

    #[test]
    fn a_picture_put_in_its_place_unchanged_stays_the_same() {
        let b = checked(40, 24);
        let mut c = Canvas::new(80, 60).unwrap();
        c.clear(0);
        c.warp(&b, &Place::flat((20.0, 12.0), (35.0, 30.0), 1.0, 0.0), 255, Edge::Clear);
        let mut d = Canvas::new(80, 60).unwrap();
        d.clear(0);
        d.blit(&b, 15, 18, 255);
        assert!(c.pixels() == d.pixels());
    }

    #[test]
    fn turning_twice_by_half_a_turn_comes_back_and_the_back_is_not_drawn() {
        let p = Place::flat((20.0, 12.0), (50.0, 40.0), 1.7, 33.0);
        let (x, y, w) = p.apply(3.0, 9.0);
        let (u, v, q) = p.inverse().apply(x / w, y / w);
        assert!((u / q - 3.0).abs() < 1e-9 && (v / q - 9.0).abs() < 1e-9);
        let mirrored = Place::of(|x, y| [100.0 - x, y, 1.0]);
        assert!(mirrored.bounds(40, 24).is_empty());
    }

    #[test]
    fn a_large_picture_is_drawn_the_same_on_several_threads() {
        let b = checked(900, 700);
        let place = Place::of(|x, y| [x * 0.9 + 30.0, y * 0.95 + 10.0, 1.0 + x * 1e-4]);
        let mut whole = Canvas::new(1000, 720).unwrap();
        whole.clear(0);
        whole.warp(&b, &place, 200, Edge::Clear);
        let mut strips = Canvas::new(1000, 720).unwrap();
        strips.clear(0);
        for t in (0..720).step_by(90) {
            strips.set_clip(Area { l: 0, t, r: 1000, b: t + 90 });
            strips.warp(&b, &place, 200, Edge::Clear);
        }
        assert!(whole.pixels() == strips.pixels());
    }

    #[test]
    fn glass_shows_what_is_behind_our_own_icons() {
        // a wall of one colour with opaque and half transparent icons on it
        let wall = rgba(40, 120, 200, 1.0);
        let (w, h) = (64, 48);
        let icon = |i: i32| match (i % w / 8 + i / w / 8) % 4 {
            0 => rgba(250, 250, 250, 1.0),
            1 => rgba(250, 20, 20, 0.5),
            _ => 0,
        };
        let ours = Bitmap { w, h, px: (0..w * h).map(icon).collect() };
        let screen = Bitmap { w, h, px: ours.px.iter().map(|o| over(wall, *o)).collect() };
        for p in screen.frosted(&ours, |_, _| false, 6.0, 1.0).px {
            for s in [0, 8, 16] {
                assert!(((p >> s & 255) as i32 - (wall >> s & 255) as i32).abs() <= 5, "{p:08x}");
            }
        }
        // an app on the left half isn't behind the glass
        let app = Bitmap { w, h, px: (0..w * h).map(|i| if i % w < w / 2 { 0xffff_ffff } else { wall }).collect() };
        let none = Bitmap { w, h, px: vec![0; (w * h) as usize] };
        let p = app.frosted(&none, |x, _| x < w / 2, 6.0, 1.0).px[(24 * w + 30) as usize];
        assert!(((p >> 16 & 255) as i32 - 40).abs() <= 5, "{p:08x}");
    }

    #[test]
    fn text_edges_are_as_strong_as_in_edge() {
        // (coverage, what Edge shows) of white and of black text
        for (color, seen) in [(0xffff_ffff, [(6, 42), (57, 130), (85, 156), (141, 196), (226, 242)]), (0xff00_0000, [(13, 11), (57, 51), (85, 77), (141, 131), (226, 225)])] {
            for (c, want) in seen {
                let got = text_curve(color)[c];
                assert!((got as i32 - want).abs() <= 2, "{color:08x}: {c} became {got}, Edge shows {want}");
            }
            assert_eq!((text_curve(color)[0], text_curve(color)[255]), (0, 255));
        }
        // how transparent the colour is doesn't matter
        assert_eq!(text_curve(rgba(255, 255, 255, 0.4)), text_curve(0xffff_ffff));
    }

    #[test]
    fn blending_keeps_colours_premultiplied() {
        for d in [0u32, rgba(255, 255, 255, 1.0), rgba(10, 200, 90, 0.4)] {
            for a in 0..=20 {
                let p = over(d, rgba(255, 128, 0, a as f64 / 20.0));
                let al = p >> 24;
                assert!((p >> 16 & 255) <= al && (p >> 8 & 255) <= al && (p & 255) <= al, "{p:08x}");
            }
        }
        assert_eq!(over(rgba(9, 9, 9, 1.0), rgba(255, 0, 0, 1.0)), 0xffff0000);
        assert_eq!(scale(0xffffffff, 255), 0xffffffff);
        assert_eq!(scale(0xffffffff, 0), 0);
    }

    #[test]
    fn a_round_box_is_solid_inside_and_empty_in_its_corners() {
        let mut c = Canvas::new(40, 40).unwrap();
        c.clear(0);
        c.fill_round(RectF::new(5.0, 5.0, 30.0, 30.0), 10.0, Fill::Solid(0xffffffff));
        let px = c.pixels();
        let at = |x: usize, y: usize| px[y * 40 + x] >> 24;
        assert_eq!((at(20, 20), at(20, 5), at(5, 20), at(34, 20)), (255, 255, 255, 255));
        assert_eq!((at(5, 5), at(34, 34), at(4, 20), at(20, 35)), (0, 0, 0, 0));
    }

    #[test]
    fn the_clip_is_respected_everywhere() {
        let mut c = Canvas::new(30, 30).unwrap();
        c.clear(0);
        c.set_clip(Area { l: 10, t: 10, r: 20, b: 20 });
        let r = RectF::new(-5.0, -5.0, 50.0, 50.0);
        c.fill_round(r, 4.0, Fill::Solid(0xffffffff));
        c.ring(r, 4.0, 2.0, 0xffffffff);
        c.box_shadow(RectF::new(12.0, 12.0, 4.0, 4.0), 1.0, 2.0, 20.0, 0xff000000);
        c.blit(&Bitmap { w: 60, h: 60, px: vec![0xffffffff; 3600] }, -10, -10, 200);
        c.mask(&Mask { w: 60, h: 60, a: vec![255; 3600] }, -10, -10, 0xffffffff);
        for (i, p) in c.pixels().iter().enumerate() {
            let (x, y) = (i % 30, i / 30);
            assert_eq!(*p != 0, (10..20).contains(&x) && (10..20).contains(&y), "{x},{y}");
        }
    }

    #[test]
    fn a_ring_leaves_the_middle_alone() {
        let mut c = Canvas::new(60, 60).unwrap();
        c.clear(0);
        c.ring(RectF::new(5.0, 5.0, 50.0, 50.0), 12.0, 2.0, 0xffffffff);
        let px = c.pixels();
        let at = |x: usize, y: usize| px[y * 60 + x] >> 24;
        assert_eq!((at(30, 5), at(30, 6), at(5, 30), at(54, 30), at(30, 54)), (255, 255, 255, 255, 255));
        assert_eq!((at(30, 7), at(7, 30), at(30, 30), at(52, 30), at(12, 12)), (0, 0, 0, 0, 0));
    }

    #[test]
    fn scaling_keeps_the_average_and_the_shape() {
        let src = Bitmap { w: 64, h: 32, px: vec![0xff80_4020; 64 * 32] };
        let small = src.fitted(16, 16);
        assert_eq!((small.w, small.h), (16, 16));
        assert_eq!(small.px[8 * 16 + 8], 0xff80_4020);
        assert_eq!(small.px[0], 0); // wider than high: bars above and below
        assert_eq!(src.fitted(128, 64).px[32 * 128 + 64], 0xff80_4020);
        for (from, to) in (1..130).flat_map(|f| [1, 7, 10, 21, 33, 48, 97].map(|t| (f, t))) {
            let solid = Bitmap { w: from, h: from, px: vec![0xffff_ffff; (from * from) as usize] }.fitted(to, to);
            assert!(solid.px.iter().all(|&p| p >> 24 > 250), "{from} -> {to}");
        }
    }

    #[test]
    fn a_blur_spreads_without_losing_much() {
        let mut m = Mask { w: 41, h: 41, a: vec![0; 41 * 41] };
        for y in 16..25 {
            for x in 16..25 {
                m.a[y * 41 + x] = 255;
            }
        }
        let sum = |m: &Mask| m.a.iter().map(|&v| v as f64).sum::<f64>();
        let before = sum(&m);
        m.blur(2.0);
        assert!(m.a[20 * 41 + 20] > 200 && m.a[20 * 41 + 14] > 0 && m.a[0] == 0);
        assert!((sum(&m) / before - 1.0).abs() < 0.05);
    }
}
