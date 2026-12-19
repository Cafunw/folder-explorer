//! The little line icons on groups and fences: Lucide's (ISC licence), the same the web desktop uses,
//! drawn from their SVG paths. Also dashed outlines.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use super::paint::{Mask, RectF};

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Glyph {
    ChevronRight,
    ChevronDown,
    Sliders,
    Lock,
    LockOpen,
    Sparkles,
    FolderSync,
    Star,
    Hourglass,
    Layers,
    PanelTop,
    Plus,
    Archive,
    FolderOpen,
}

/// On a 24 × 24 square. Only lines and round arcs, which is all these need.
fn path(g: Glyph) -> &'static str {
    match g {
        Glyph::ChevronRight => "m9 18 6-6-6-6",
        Glyph::ChevronDown => "m6 9 6 6 6-6",
        Glyph::Sliders => "M10 5H3M12 19H3M14 3v4M16 17v4M21 12h-9M21 19h-5M21 5h-7M8 10v4M8 12H3",
        Glyph::Lock => "M5 11h14a2 2 0 0 1 2 2v7a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2v-7a2 2 0 0 1 2-2zM7 11V7a5 5 0 0 1 10 0v4",
        Glyph::LockOpen => "M5 11h14a2 2 0 0 1 2 2v7a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2v-7a2 2 0 0 1 2-2zM7 11V7a5 5 0 0 1 9.9-1",
        Glyph::Sparkles => "M11.017 2.814a1 1 0 0 1 1.966 0l1.051 5.558a2 2 0 0 0 1.594 1.594l5.558 1.051a1 1 0 0 1 0 1.966l-5.558 1.051a2 2 0 0 0-1.594 1.594l-1.051 5.558a1 1 0 0 1-1.966 0l-1.051-5.558a2 2 0 0 0-1.594-1.594l-5.558-1.051a1 1 0 0 1 0-1.966l5.558-1.051a2 2 0 0 0 1.594-1.594zM20 2v4M22 4h-4M2 20a2 2 0 1 0 4 0a2 2 0 1 0-4 0",
        Glyph::FolderSync => "M9 20H4a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2h3.9a2 2 0 0 1 1.69.9l.81 1.2a2 2 0 0 0 1.67.9H20a2 2 0 0 1 2 2v.5M12 10v4h4m-4 0 1.535-1.605a5 5 0 0 1 8 1.5M22 22v-4h-4m4 0-1.535 1.605a5 5 0 0 1-8-1.5",
        Glyph::Star => "M11.525 2.295a.53.53 0 0 1 .95 0l2.31 4.679a2.123 2.123 0 0 0 1.595 1.16l5.166.756a.53.53 0 0 1 .294.904l-3.736 3.638a2.123 2.123 0 0 0-.611 1.878l.882 5.14a.53.53 0 0 1-.771.56l-4.618-2.428a2.122 2.122 0 0 0-1.973 0L6.396 21.01a.53.53 0 0 1-.77-.56l.881-5.139a2.122 2.122 0 0 0-.611-1.879L2.16 9.795a.53.53 0 0 1 .294-.906l5.165-.755a2.122 2.122 0 0 0 1.597-1.16z",
        Glyph::Hourglass => "M5 22h14M5 2h14M17 22v-4.172a2 2 0 0 0-.586-1.414L12 12l-4.414 4.414A2 2 0 0 0 7 17.828V22M7 2v4.172a2 2 0 0 0 .586 1.414L12 12l4.414-4.414A2 2 0 0 0 17 6.172V2",
        Glyph::Layers => "M12.83 2.18a2 2 0 0 0-1.66 0L2.6 6.08a1 1 0 0 0 0 1.83l8.58 3.91a2 2 0 0 0 1.66 0l8.58-3.9a1 1 0 0 0 0-1.83zM2 12a1 1 0 0 0 .58.91l8.6 3.91a2 2 0 0 0 1.65 0l8.58-3.9A1 1 0 0 0 22 12M2 17a1 1 0 0 0 .58.91l8.6 3.91a2 2 0 0 0 1.65 0l8.58-3.9A1 1 0 0 0 22 17",
        Glyph::PanelTop => "M5 3h14a2 2 0 0 1 2 2v14a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2zM3 9h18",
        Glyph::Plus => "M5 12h14M12 5v14",
        Glyph::Archive => "M3 3h18a1 1 0 0 1 1 1v3a1 1 0 0 1-1 1H3a1 1 0 0 1-1-1V4a1 1 0 0 1 1-1zM4 8v11a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V8M10 12h4",
        Glyph::FolderOpen => "m6 14 1.5-2.9A2 2 0 0 1 9.24 10H20a2 2 0 0 1 1.94 2.5l-1.54 6a2 2 0 0 1-1.95 1.5H4a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2h3.9a2 2 0 0 1 1.69.9l.81 1.2a2 2 0 0 0 1.67.9H18a2 2 0 0 1 2 2v2",
    }
}

/// x0, y0, x1, y1
type Line = [f64; 4];

struct Numbers<'a>(&'a [u8]);

impl Numbers<'_> {
    fn skip(&mut self) {
        while let [b' ' | b',', rest @ ..] = self.0 {
            self.0 = rest;
        }
    }

    fn next(&mut self) -> f64 {
        self.skip();
        let (mut n, mut dot) = (0, false);
        for (i, c) in self.0.iter().enumerate() {
            match c {
                b'-' if i == 0 => {}
                b'.' if !dot => dot = true,
                b'0'..=b'9' => {}
                _ => break,
            }
            n = i + 1;
        }
        let (number, rest) = self.0.split_at(n);
        self.0 = rest;
        std::str::from_utf8(number).ok().and_then(|s| s.parse().ok()).unwrap_or(0.0)
    }

    /// 0 or 1, which may stand right before the next number.
    fn flag(&mut self) -> bool {
        self.skip();
        let on = self.0.first() == Some(&b'1');
        self.0 = self.0.get(1..).unwrap_or_default();
        on
    }
}

/// A circle's arc between two points, as SVG describes it.
fn arc(out: &mut Vec<Line>, (x0, y0): (f64, f64), r: f64, large: bool, sweep: bool, (x1, y1): (f64, f64)) {
    let (hx, hy) = ((x0 - x1) / 2.0, (y0 - y1) / 2.0);
    let h2 = hx * hx + hy * hy;
    if h2 == 0.0 {
        return;
    }
    let r = r.max(h2.sqrt());
    let c = ((r * r - h2) / h2).max(0.0).sqrt() * if large == sweep { -1.0 } else { 1.0 };
    let (cx, cy) = (c * hy, -c * hx);
    let (from, to) = ((hy - cy).atan2(hx - cx), (-hy - cy).atan2(-hx - cx));
    let mut turn = to - from;
    if sweep && turn < 0.0 {
        turn += std::f64::consts::TAU;
    } else if !sweep && turn > 0.0 {
        turn -= std::f64::consts::TAU;
    }
    let (cx, cy) = (cx + (x0 + x1) / 2.0, cy + (y0 + y1) / 2.0);
    let steps = (turn.abs() / 0.25).ceil().max(1.0) as i32;
    let mut last = (x0, y0);
    for i in 1..=steps {
        let a = from + turn * i as f64 / steps as f64;
        let next = if i == steps { (x1, y1) } else { (cx + r * a.cos(), cy + r * a.sin()) };
        out.push([last.0, last.1, next.0, next.1]);
        last = next;
    }
}

fn lines(path: &str) -> Vec<Line> {
    let mut out = Vec::new();
    let mut n = Numbers(path.as_bytes());
    let (mut at, mut start, mut cmd) = ((0.0, 0.0), (0.0, 0.0), b'M');
    loop {
        n.skip();
        match n.0.first() {
            None => return out,
            Some(c) if c.is_ascii_alphabetic() => {
                cmd = *c;
                n.0 = &n.0[1..];
            }
            _ => {}
        }
        let base = if cmd.is_ascii_lowercase() { at } else { (0.0, 0.0) };
        let mut to = at;
        match cmd.to_ascii_lowercase() {
            b'm' => {
                at = (base.0 + n.next(), base.1 + n.next());
                start = at;
                // more points after it are lines
                cmd = if cmd == b'm' { b'l' } else { b'L' };
                continue;
            }
            b'l' => to = (base.0 + n.next(), base.1 + n.next()),
            b'h' => to.0 = base.0 + n.next(),
            b'v' => to.1 = base.1 + n.next(),
            b'a' => {
                let r = n.next();
                n.next();
                n.next();
                let (large, sweep) = (n.flag(), n.flag());
                to = (base.0 + n.next(), base.1 + n.next());
                arc(&mut out, at, r, large, sweep, to);
                at = to;
                continue;
            }
            _ => to = start,
        }
        out.push([at.0, at.1, to.0, to.1]);
        at = to;
    }
}

/// Lines with round ends, `width` wide, on a mask `w` × `h`.
fn strokes(lines: impl Iterator<Item = Line>, w: i32, h: i32, width: f64) -> Mask {
    let mut m = Mask { w, h, a: vec![0; (w.max(0) * h.max(0)) as usize] };
    let reach = width / 2.0 + 0.5;
    for [x0, y0, x1, y1] in lines {
        let (dx, dy) = (x1 - x0, y1 - y0);
        let len2 = (dx * dx + dy * dy).max(1e-9);
        let range = |a: f64, b: f64, max: i32| ((a.min(b) - reach).floor().max(0.0) as i32)..((a.max(b) + reach).ceil() as i32).min(max);
        for y in range(y0, y1, h) {
            for x in range(x0, x1, w) {
                let (px, py) = (x as f64 + 0.5 - x0, y as f64 + 0.5 - y0);
                let t = ((px * dx + py * dy) / len2).clamp(0.0, 1.0);
                let c = (reach - (px - t * dx).hypot(py - t * dy)).clamp(0.0, 1.0);
                let a = &mut m.a[(y * w + x) as usize];
                *a = (*a).max((c * 255.0 + 0.5) as u8);
            }
        }
    }
    m
}

/// An icon `size` device px large; `stroke` as Lucide's `strokeWidth`.
pub fn glyph(g: Glyph, size: f64, stroke: f64) -> Rc<Mask> {
    thread_local! {
        static DRAWN: RefCell<HashMap<(Glyph, u32, u32), Rc<Mask>>> = RefCell::new(HashMap::new());
    }
    let key = (g, (size * 16.0) as u32, (stroke * 16.0) as u32);
    DRAWN.with_borrow_mut(|d| {
        let draw = || {
            let (k, side) = (size / 24.0, size.ceil() as i32);
            let scaled = lines(path(g)).into_iter().map(|l| l.map(|v| v * k));
            Rc::new(strokes(scaled, side, side, stroke * k))
        };
        Rc::clone(d.entry(key).or_insert_with(draw))
    })
}

/// A dashed line inside the edge of a rounded box, like CSS `border: width dashed`. The mask's corner is the
/// box's.
pub fn dashes(r: RectF, radius: f64, width: f64) -> Mask {
    let (w, h) = (r.w.ceil() as i32, r.h.ceil() as i32);
    let half = width / 2.0;
    let (x0, y0, x1, y1) = (half, half, r.w - half, r.h - half);
    let c = (radius - half).clamp(0.0, (x1 - x0).min(y1 - y0).max(0.0) / 2.0);
    let mut edge: Vec<Line> = Vec::new();
    for (from, to, corner) in [
        ((x0 + c, y0), (x1 - c, y0), (x1, y0 + c)),
        ((x1, y0 + c), (x1, y1 - c), (x1 - c, y1)),
        ((x1 - c, y1), (x0 + c, y1), (x0, y1 - c)),
        ((x0, y1 - c), (x0, y0 + c), (x0 + c, y0)),
    ] {
        edge.push([from.0, from.1, to.0, to.1]);
        if c > 0.0 {
            arc(&mut edge, to, c, false, true, corner);
        }
    }
    let all: f64 = edge.iter().map(|l| (l[2] - l[0]).hypot(l[3] - l[1])).sum();
    // as many dashes as fit, as long as the gaps between them
    let dash = all / ((all / (width * 6.0)).round().max(1.0) * 2.0);
    let (mut out, mut done) = (Vec::new(), 0.0);
    for [ax, ay, bx, by] in edge {
        let len = (bx - ax).hypot(by - ay);
        let mut t = 0.0;
        while t < len {
            let (n, rest) = (((done + t) / dash).floor(), dash - (done + t) % dash);
            let to = (t + rest.max(1e-3)).min(len);
            if n as i64 % 2 == 0 {
                let at = |t: f64| (ax + (bx - ax) * t / len, ay + (by - ay) * t / len);
                let (p, q) = (at(t), at(to));
                out.push([p.0, p.1, q.0, q.1]);
            }
            t = to;
        }
        done += len;
    }
    strokes(out.into_iter(), w, h, width)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_stay_on_their_square_and_arcs_bend_the_right_way() {
        use Glyph::*;
        for g in [ChevronRight, ChevronDown, Sliders, Lock, LockOpen, Sparkles, FolderSync, Star, Hourglass, Layers, PanelTop, Plus, Archive, FolderOpen] {
            let l = lines(path(g));
            assert!(!l.is_empty() && l.iter().flatten().all(|v| (1.0..=23.0).contains(v)), "{g:?}: {l:?}");
        }
        // the lock's bow: from (7, 7) over the top to (17, 7)
        let bow = lines("M7 11V7a5 5 0 0 1 10 0v4");
        let top = bow.iter().map(|l| l[1]).fold(f64::MAX, f64::min);
        assert!((top - 2.0).abs() < 0.1, "{top}");
        assert_eq!(bow.last().unwrap()[2..], [17.0, 11.0]);
        // numbers run into each other: .53.53, -2-2
        assert_eq!(lines("M1 1l.5.25-.5-.25").last().unwrap()[2..], [1.0, 1.0]);
    }

    #[test]
    fn dashes_run_around_the_box_with_gaps() {
        let m = dashes(RectF::new(0.0, 0.0, 100.0, 60.0), 10.0, 2.0);
        assert_eq!((m.w, m.h), (100, 60));
        let top: Vec<bool> = (12..88).map(|x| m.a[(m.w + x) as usize] > 128).collect();
        assert!(top.iter().any(|on| *on) && top.iter().any(|on| !*on));
        assert_eq!(m.a[(30 * m.w + 50) as usize], 0); // nothing in the middle
    }
}
