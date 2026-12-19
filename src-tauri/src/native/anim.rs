//! Values that move. The springs are Motion's duration-based ones (motion-dom `spring`) and the tweens
//! CSS's, so everything takes the same path as on the WebView2 desktop.

use super::settings::{Spring, TWEEN_EASE};

/// CSS `ease` and `ease-out`.
pub const EASE: [f64; 4] = [0.25, 0.1, 0.25, 1.0];
pub const EASE_OUT: [f64; 4] = [0.0, 0.0, 0.58, 1.0];

/// A frame that comes this late after the end still draws the end.
const LAST_MS: f64 = 250.0;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Curve {
    /// no way in between
    Jump,
    Spring(Spring),
    /// seconds, cubic-bezier control points
    Tween(f64, [f64; 4]),
}

impl From<Spring> for Curve {
    fn from(s: Spring) -> Curve {
        if s.duration > 0.0 {
            Curve::Spring(s)
        } else {
            Curve::Jump
        }
    }
}

impl Curve {
    /// The settings' own easing.
    pub fn tween(seconds: f64) -> Curve {
        Curve::css(seconds, TWEEN_EASE)
    }

    pub fn css(seconds: f64, ease: [f64; 4]) -> Curve {
        if seconds > 0.0 {
            Curve::Tween(seconds, ease)
        } else {
            Curve::Jump
        }
    }

    fn seconds(&self) -> f64 {
        match self {
            Curve::Jump => 0.0,
            Curve::Spring(s) => s.duration.clamp(0.01, 10.0),
            Curve::Tween(d, _) => *d,
        }
    }
}

/// A number on its way. Times are milliseconds of the desk's clock.
#[derive(Clone, Copy, Debug)]
pub struct Motion {
    from: f64,
    pub to: f64,
    start: f64,
    curve: Curve,
}

impl Motion {
    pub fn rest(v: f64) -> Motion {
        Motion { from: v, to: v, start: 0.0, curve: Curve::Jump }
    }

    /// From `from` to `to`, starting now.
    pub fn run(from: f64, to: f64, curve: Curve, now: f64) -> Motion {
        Motion { from, to, start: now, curve }
    }

    /// Heads for `to` from where it is. Like Motion's springs with a duration it starts without the
    /// speed it had. False = it is going there already.
    pub fn go(&mut self, to: f64, curve: Curve, now: f64) -> bool {
        if self.to == to {
            return false;
        }
        *self = Motion::run(self.at(now), to, curve, now);
        true
    }

    /// Still on its way, or just arrived: it has to be drawn once more.
    pub fn fresh(&self, now: f64) -> bool {
        self.curve != Curve::Jump && now - self.start < self.curve.seconds() * 1000.0 + LAST_MS
    }

    pub fn done(&self, now: f64) -> bool {
        now - self.start >= self.curve.seconds() * 1000.0
    }

    pub fn at(&self, now: f64) -> f64 {
        if self.done(now) {
            return self.to;
        }
        let t = ((now - self.start) / 1000.0).max(0.0);
        let way = self.to - self.from;
        match self.curve {
            Curve::Jump => self.to,
            Curve::Tween(d, ease) => self.from + way * bezier(ease, t / d),
            Curve::Spring(s) => {
                let damping = (1.0 - s.bounce).clamp(0.05, 1.0);
                let duration = self.curve.seconds();
                if damping < 1.0 {
                    // the speed at which the swing has shrunk to a thousandth when the time is up
                    let root = (1.0 - damping * damping).sqrt();
                    let speed = (damping / root / 0.001).ln() / (damping * duration);
                    let swing = speed * root;
                    let side = damping * speed * way / swing;
                    self.to - (-damping * speed * t).exp() * (side * (swing * t).sin() + way * (swing * t).cos())
                } else {
                    /// e^-x (x + 1) = 0.001
                    const CRITICAL: f64 = 9.233_413;
                    let speed = CRITICAL / duration;
                    self.to - (-speed * t).exp() * way * (1.0 + speed * t)
                }
            }
        }
    }
}

/// y of a CSS cubic-bezier at x.
fn bezier([x1, y1, x2, y2]: [f64; 4], x: f64) -> f64 {
    if x <= 0.0 || x >= 1.0 {
        return x.clamp(0.0, 1.0);
    }
    let at = |a: f64, b: f64, s: f64| {
        let r = 1.0 - s;
        3.0 * r * r * s * a + 3.0 * r * s * s * b + s * s * s
    };
    let (mut lo, mut hi) = (0.0, 1.0);
    for _ in 0..24 {
        let s = (lo + hi) / 2.0;
        if at(x1, x2, s) < x {
            lo = s;
        } else {
            hi = s;
        }
    }
    at(y1, y2, (lo + hi) / 2.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn springs_are_motions_springs() {
        // printed by motion-dom's own `spring` for 10 → 110 after 0, 50, 100, 200, 300, 400, 700 ms
        let table: [(f64, f64, [f64; 7]); 7] = [
            (0.5, 0.16, [10.0, 33.3933, 67.6299, 103.9342, 110.6178, 110.487, 110.0]),
            (0.45, 0.16, [10.0, 37.3507, 74.0269, 106.8758, 110.7717, 110.2684, 110.0]),
            (0.62, 0.42, [10.0, 38.2875, 82.5309, 120.4412, 113.9008, 108.9691, 110.0]),
            (0.35, 0.35, [10.0, 64.2014, 109.5578, 112.1923, 109.6066, 110.0, 110.0]),
            (0.45, 0.5, [10.0, 66.4304, 119.7163, 112.2897, 108.5676, 110.4003, 110.0]),
            (0.3, 0.0, [10.0, 55.511, 91.2175, 108.4819, 110.0, 110.0, 110.0]),
            (0.4, 0.9, [10.0, 65.0184, 98.4631, 116.6606, 113.0642, 110.0, 110.0]),
        ];
        for (duration, bounce, values) in table {
            let m = Motion::run(10.0, 110.0, Spring { duration, bounce }.into(), 5000.0);
            for (t, want) in [0.0, 50.0, 100.0, 200.0, 300.0, 400.0, 700.0].into_iter().zip(values) {
                let got = m.at(5000.0 + t);
                assert!((got - want).abs() < 0.02, "{duration} s, bounce {bounce}, after {t} ms: {got}, Motion says {want}");
            }
        }
    }

    #[test]
    fn a_new_target_starts_from_the_place_it_has_reached() {
        let curve = Curve::from(Spring { duration: 0.5, bounce: 0.2 });
        let mut m = Motion::run(0.0, 100.0, curve, 0.0);
        let at = m.at(80.0);
        assert!(m.go(-50.0, curve, 80.0));
        assert!((m.at(80.0) - at).abs() < 1e-9);
        assert!(!m.go(-50.0, curve, 90.0), "already on its way");
        assert!(!m.done(579.0) && m.done(580.0));
        assert_eq!(m.at(580.0), -50.0);
    }

    #[test]
    fn tweens_follow_css() {
        assert!((bezier(EASE, 0.5) - 0.8024).abs() < 1e-3);
        assert!((bezier(EASE_OUT, 0.5) - 0.6846).abs() < 1e-3);
        assert_eq!((bezier(EASE, 0.0).round(), bezier(EASE, 1.0).round()), (0.0, 1.0));
        let m = Motion::run(0.0, 1.0, Curve::tween(0.2), 0.0);
        assert!(m.at(100.0) > 0.8 && m.at(200.0) == 1.0);
        assert_eq!(Motion::run(0.0, 7.0, Curve::tween(0.0), 0.0).at(0.0), 7.0);
    }
}
