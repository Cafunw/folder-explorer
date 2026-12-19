//! How things move (src/desktop/fx.ts): how a group opens, how pages change, hover magnify and tilt.
//! Only numbers, no pixels.

use super::anim::Curve;
use super::settings::{spring, tween};
use super::types::{AnimationSettings, OpenStyle, PageTransition};

// ---------------------------------------------------------------- an opening group

/// Where the card is drawn relative to its place, about its centre.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct CardPose {
    pub x: f64,
    pub y: f64,
    pub scale: f64,
    /// 3D turn in degrees
    pub turn_x: f64,
    pub turn_y: f64,
    /// CSS `blur()` in px
    pub blur: f64,
}

impl CardPose {
    pub const SHOWN: CardPose = CardPose { x: 0.0, y: 0.0, scale: 1.0, turn_x: 0.0, turn_y: 0.0, blur: 0.0 };

    /// `t` = 0 here, 1 shown (a spring may go past it); `blur` has its own way, also 0..1.
    pub fn towards_shown(&self, t: f64, blur: f64) -> CardPose {
        let mix = |a: f64, b: f64| a + (b - a) * t;
        CardPose {
            x: mix(self.x, 0.0),
            y: mix(self.y, 0.0),
            scale: mix(self.scale, 1.0).max(0.01),
            turn_x: mix(self.turn_x, 0.0),
            turn_y: mix(self.turn_y, 0.0),
            blur: (self.blur * (1.0 - blur)).max(0.0),
        }
    }
}

/// How a card comes and goes. Closing mirrors opening.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct CardMotion {
    /// before it opens and after it closed
    pub hidden: CardPose,
    pub open: Curve,
    pub open_fade: Curve,
    pub open_blur: Curve,
    pub close: Curve,
    pub close_fade: Curve,
}

/// The group's tile relative to the open card's centre.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Origin {
    pub x: f64,
    pub y: f64,
    pub scale: f64,
}

/// zoom = grows out of the tile; spring = the same, bouncier; flip = turns over in 3D from the tile;
/// blur = sharpens from a blurred, smaller card; fade = opacity and a slight scale.
pub fn card_motion(style: OpenStyle, a: &AnimationSettings, from: Option<Origin>) -> CardMotion {
    let sp = |duration, bounce| Curve::from(spring(a, duration, bounce));
    let tw = |duration| Curve::tween(tween(a, duration));
    let tile = from.unwrap_or(Origin { x: 0.0, y: 0.0, scale: 0.85 });
    let grown = CardPose { x: tile.x, y: tile.y, scale: tile.scale, ..CardPose::SHOWN };
    let still = |scale, blur| CardPose { scale, blur, ..CardPose::SHOWN };
    match style {
        OpenStyle::Zoom => {
            let (open, close) = (sp(0.5, 0.16), sp(0.38, 0.05));
            CardMotion { hidden: grown, open, open_fade: open, open_blur: Curve::Jump, close, close_fade: close }
        }
        OpenStyle::Spring => CardMotion {
            hidden: if from.is_some() { grown } else { still(0.6, 0.0) },
            open: sp(0.62, 0.42),
            open_fade: tw(0.14),
            open_blur: Curve::Jump,
            close: sp(0.34, 0.04),
            close_fade: tw(0.2),
        },
        OpenStyle::Flip => CardMotion {
            hidden: CardPose {
                scale: from.map_or(0.8, |f| f.scale.max(0.3)),
                turn_y: if tile.x < 0.0 { -110.0 } else { 110.0 },
                turn_x: 16.0,
                ..grown
            },
            open: sp(0.66, 0.14),
            open_fade: tw(0.12),
            open_blur: Curve::Jump,
            close: sp(0.42, 0.02),
            close_fade: tw(0.3),
        },
        OpenStyle::Blur => CardMotion {
            hidden: still(0.92, 18.0),
            open: sp(0.5, 0.08),
            open_fade: tw(0.28),
            open_blur: tw(0.34),
            close: tw(0.22),
            close_fade: tw(0.22),
        },
        OpenStyle::Fade => CardMotion {
            hidden: still(0.96, 0.0),
            open: tw(0.22),
            open_fade: tw(0.22),
            open_blur: Curve::Jump,
            close: tw(0.16),
            close_fade: tw(0.16),
        },
    }
}

/// The perspective a flipping card is seen with (CSS px).
pub const FLIP_DEPTH: f64 = 1100.0;

// ---------------------------------------------------------------- pages

/// How one page is drawn while the pages move. `rel` = page index minus the animated position.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum PageLook {
    Hidden,
    /// moved to the side by this many px, at this opacity
    Flat { dx: f64, opacity: f64 },
    /// smaller, about the monitor's centre
    Sunk { scale: f64, opacity: f64 },
    /// a face of a cube as wide as the monitor: its angle (radians) and how far the cube moved back
    Face { angle: f64, back: f64 },
}

pub fn page_look(mode: PageTransition, rel: f64, width: f64) -> PageLook {
    let a = rel.abs();
    if a < 1e-4 {
        return PageLook::Flat { dx: 0.0, opacity: 1.0 };
    }
    if a >= 1.0 - 1e-4 {
        return PageLook::Hidden;
    }
    match mode {
        PageTransition::Slide => PageLook::Flat { dx: rel * width, opacity: 1.0 },
        PageTransition::Fade => PageLook::Flat { dx: 0.0, opacity: 1.0 - a },
        // the page on the right slides over, the one on the left sinks back and fades
        PageTransition::Cards if rel > 0.0 => PageLook::Flat { dx: rel * width, opacity: 1.0 },
        PageTransition::Cards => PageLook::Sunk { scale: 1.0 + 0.12 * rel, opacity: 1.0 + 0.75 * rel },
        PageTransition::Cube => {
            // the cube moves back while it turns, so the shared edge stays at the screen's depth
            let (d, th) = (width / 2.0, a * std::f64::consts::FRAC_PI_2);
            PageLook::Face { angle: rel * std::f64::consts::FRAC_PI_2, back: d + d * (th.sin() + th.cos() - 1.0) }
        }
    }
}

/// Where a point of a cube's face (from the monitor's centre) is seen: x, y, w.
pub fn cube_point(angle: f64, back: f64, width: f64, x: f64, y: f64) -> [f64; 3] {
    let (d, depth) = (width / 2.0, (width * 1.5).round());
    let z = d * angle.cos() - x * angle.sin() - back;
    [x * angle.cos() + d * angle.sin(), y, 1.0 - z / depth]
}

pub fn page_curve(mode: PageTransition, a: &AnimationSettings) -> Curve {
    match mode {
        PageTransition::Slide => spring(a, 0.5, 0.1).into(),
        PageTransition::Cube => spring(a, 0.75, 0.05).into(),
        PageTransition::Cards => spring(a, 0.55, 0.06).into(),
        PageTransition::Fade => Curve::tween(tween(a, 0.32)),
    }
}

// ---------------------------------------------------------------- hover

/// Cells from the hovered icon's centre within which its row grows.
pub const MAGNIFY_REACH: f64 = 2.5;

/// Dock-like magnification by distance (in cells) from the pointer: 1.3 at 0, 1 from 2 on.
pub fn magnify(distance: f64) -> f64 {
    let d = distance.abs();
    if d >= 2.0 {
        return 1.0;
    }
    1.0 + 0.3 * (1.0 + (std::f64::consts::PI * d / 2.0).cos()) / 2.0
}

/// 3D tilt toward the pointer: its offset from the icon's centre in half-sizes. The edge under the
/// pointer is pressed away. Returns the axis and the angle in degrees.
pub fn tilt(dx: f64, dy: f64) -> (f64, f64, f64) {
    let (x, y) = (dx.clamp(-1.0, 1.0), dy.clamp(-1.0, 1.0));
    let len = x.hypot(y);
    if len < 0.01 {
        return (1.0, 0.0, 0.0);
    }
    (-y / len, x / len, 14.0 * len.min(1.0))
}

/// The perspective a tilting icon is seen with (CSS px).
pub const TILT_DEPTH: f64 = 260.0;

/// A point of a picture turned by `degrees` about the axis (`ax`, `ay`, 0): x, y and depth.
pub fn turned((ax, ay): (f64, f64), degrees: f64, x: f64, y: f64) -> [f64; 3] {
    let (s, c) = degrees.to_radians().sin_cos();
    let dot = (ax * x + ay * y) * (1.0 - c);
    [x * c + ax * dot, y * c + ay * dot, s * (ax * y - ay * x)]
}

/// Height (px, up is negative) of the small hop at `t` ms after the pointer came in.
pub fn hop(t: f64) -> f64 {
    // keyframes at 0, 35, 70 and 100 % of 460 ms, each eased out
    let stops = [(0.0, 0.0), (0.35, -7.0), (0.70, 1.0), (1.0, 0.0)];
    let t = (t / HOP_MS).clamp(0.0, 1.0);
    for w in stops.windows(2) {
        if t <= w[1].0 {
            let part = Curve::css(1.0, super::anim::EASE_OUT);
            let m = super::anim::Motion::run(w[0].1, w[1].1, part, 0.0);
            return m.at((t - w[0].0) / (w[1].0 - w[0].0) * 1000.0);
        }
    }
    0.0
}

pub const HOP_MS: f64 = 460.0;

#[cfg(test)]
mod tests {
    use super::super::settings::default_settings;
    use super::*;

    const W: f64 = 1000.0;
    const MODES: [PageTransition; 4] = [PageTransition::Slide, PageTransition::Cube, PageTransition::Cards, PageTransition::Fade];

    #[test]
    fn a_card_grows_out_of_its_tile() {
        let a = default_settings().animation;
        let from = Origin { x: -300.0, y: 120.0, scale: 0.2 };
        let m = card_motion(OpenStyle::Zoom, &a, Some(from));
        let start = m.hidden.towards_shown(0.0, 1.0);
        assert_eq!((start.x, start.y, start.scale), (-300.0, 120.0, 0.2));
        assert_eq!(m.hidden.towards_shown(1.0, 1.0), CardPose::SHOWN);
    }

    #[test]
    fn a_flip_turns_towards_the_tile() {
        let a = default_settings().animation;
        let turn = |x| card_motion(OpenStyle::Flip, &a, Some(Origin { x, y: 0.0, scale: 0.2 })).hidden.turn_y;
        assert_eq!((turn(-200.0), turn(200.0)), (-110.0, 110.0));
    }

    #[test]
    fn reduced_motion_makes_every_style_instant() {
        let mut a = default_settings().animation;
        a.reduce_motion = true;
        for style in [OpenStyle::Zoom, OpenStyle::Spring, OpenStyle::Flip, OpenStyle::Blur, OpenStyle::Fade] {
            let m = card_motion(style, &a, None);
            assert!([m.open, m.open_fade, m.open_blur, m.close, m.close_fade].iter().all(|c| *c == Curve::Jump), "{style:?}");
        }
    }

    #[test]
    fn the_current_page_is_untouched_and_far_ones_are_hidden() {
        for mode in MODES {
            assert_eq!(page_look(mode, 0.0, W), PageLook::Flat { dx: 0.0, opacity: 1.0 });
            assert_eq!((page_look(mode, 1.0, W), page_look(mode, -2.0, W)), (PageLook::Hidden, PageLook::Hidden));
        }
        assert_eq!(page_look(PageTransition::Slide, -0.25, W), PageLook::Flat { dx: -250.0, opacity: 1.0 });
        let PageLook::Flat { opacity, .. } = page_look(PageTransition::Fade, 0.3, W) else { panic!() };
        assert!((opacity - 0.7).abs() < 1e-9);
        let PageLook::Sunk { scale, opacity } = page_look(PageTransition::Cards, -0.6, W) else { panic!() };
        assert!((scale - 0.928).abs() < 1e-9 && (opacity - 0.55).abs() < 1e-9);
    }

    #[test]
    fn the_faces_of_the_cube_share_an_edge_at_the_screens_depth() {
        for pos in [0.1, 0.5, 0.8] {
            let face = |rel| match page_look(PageTransition::Cube, rel, W) {
                PageLook::Face { angle, back } => (angle, back),
                other => panic!("{other:?}"),
            };
            let (out, inn) = (face(-pos), face(1.0 - pos));
            let a = cube_point(out.0, out.1, W, W / 2.0, 80.0);
            let b = cube_point(inn.0, inn.1, W, -W / 2.0, 80.0);
            assert!((a[0] / a[2] - b[0] / b[2]).abs() < 1e-6 && (a[2] - b[2]).abs() < 1e-9, "{a:?} {b:?}");
            assert!((a[2] - 1.0).abs() < 1e-9, "not in front of the screen: it would be cut off");
        }
    }

    #[test]
    fn magnify_falls_off_with_the_distance() {
        assert!((magnify(0.0) - 1.3).abs() < 1e-9 && (magnify(-1.0) - 1.15).abs() < 1e-9);
        assert_eq!((magnify(2.0), magnify(5.0)), (1.0, 1.0));
    }

    #[test]
    fn tilt_presses_the_edge_under_the_pointer_away() {
        assert_eq!(tilt(0.0, 0.0), (1.0, 0.0, 0.0));
        let (x, y, a) = tilt(1.0, 0.0);
        assert!(turned((x, y), a, 10.0, 0.0)[2] < 0.0, "the right edge goes back");
        let (x, y, a) = tilt(0.0, -1.0);
        assert!(turned((x, y), a, 0.0, -10.0)[2] < 0.0, "the top edge goes back");
        assert_eq!(tilt(3.0, 0.0).2, 14.0);
    }

    #[test]
    fn a_hop_goes_up_and_comes_back() {
        assert!([0.0, HOP_MS, 2.0 * HOP_MS].iter().all(|t| hop(*t).abs() < 1e-9));
        assert!((hop(0.35 * HOP_MS) + 7.0).abs() < 1e-6 && (hop(0.7 * HOP_MS) - 1.0).abs() < 1e-6);
    }
}
