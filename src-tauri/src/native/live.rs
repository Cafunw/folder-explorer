//! What moves on the desktop. Nothing here is told to animate: `settle` compares what should be seen
//! with what was seen before and sets the differences in motion (Tile.tsx `Positioned`, fx.css,
//! MonitorSurface.tsx). `tick` runs once per frame while something is on its way.

use std::collections::{HashMap, HashSet};

use super::anim::{Curve, Motion, EASE, EASE_OUT};
use super::desk::{Desk, Do};
use super::drag::Target;
use super::edit::Editing;
use super::fence::{fence_place, FENCE_PLACE};
use super::fx::{self, PageLook};
use super::paint::{Area, Bitmap, Canvas, Edge, Fill, Mask, Place, RectF};
use super::scene::{self, Mark, Picture, Pose};
use super::settings::{spring, tween};
use super::sound::Sound;
use super::types::*;
use super::{blocks, grid, model};
use super::desk::icon_key;

/// A dropped icon flies in from where it was let go if it turns up within this time.
const FLY_MS: f64 = 1500.0;
/// The icon that takes another one in shows it before the new group opens.
const MERGE_MS: f64 = 260.0;

/// Where an entry rests: a monitor's page or the open group, and the corner of its cell (window CSS px;
/// in a group from the card's corner, without scrolling).
#[derive(Clone, PartialEq, Debug)]
struct Spot {
    /// monitor id, `panel_place` or `fence_place`
    place: String,
    page: i32,
    x: f64,
    y: f64,
}

/// An entry and its corner in a fence.
type Slot = (String, f64, f64);

fn panel_place(folder: &str) -> String {
    format!("\0{folder}")
}

/// Everything about one entry that can be on its way.
struct Live {
    x: Motion,
    y: Motion,
    /// grows while something is held over it
    grow: Motion,
    /// the plate it becomes a group on
    plate: Motion,
    /// pulse after something went in
    bump: Motion,
    /// hover plate
    back: Motion,
    /// hover effect, 0..1
    hover: Motion,
    magnify: Motion,
    label: Motion,
    hop: f64,
    tilt: (f64, f64, f64),
    /// shape of the icon, for the shadow of a lifted one and the glow
    shade: Option<Mask>,
    /// device pixels it was last drawn on
    last: Area,
}

impl Live {
    fn resting(x: f64, y: f64, label: f64, last: Area) -> Live {
        let m = Motion::rest;
        Live {
            x: m(x),
            y: m(y),
            grow: m(1.0),
            plate: m(0.0),
            bump: m(1.0),
            back: m(0.0),
            hover: m(0.0),
            magnify: m(1.0),
            label: m(label),
            hop: f64::MIN,
            tilt: (1.0, 0.0, 0.0),
            shade: None,
            last,
        }
    }

    fn motions(&self) -> [&Motion; 9] {
        [&self.x, &self.y, &self.grow, &self.plate, &self.bump, &self.back, &self.hover, &self.magnify, &self.label]
    }

    fn moving(&self, now: f64) -> bool {
        now - self.hop < fx::HOP_MS || self.motions().iter().any(|m| !m.done(now))
    }

    /// Nothing about it differs from an entry that is just there.
    fn plain(&self, now: f64, label: f64) -> bool {
        !self.moving(now) && self.grow.to == 1.0 && self.plate.to == 0.0 && self.back.to == 0.0 && self.hover.to == 0.0 && self.magnify.to == 1.0 && self.label.to == label
    }
}

/// Something that happens a moment later.
struct Later {
    at: f64,
    folder: String,
}

/// What is behind an open group, blurred: a small picture and where it goes (device px of the window).
pub struct Veil {
    pub small: Bitmap,
    pub scale: f64,
    pub x: f64,
    pub y: f64,
}

impl Veil {
    pub fn place(&self, ox: f64, oy: f64) -> Place {
        let (k, x, y) = (self.scale, self.x - ox, self.y - oy);
        Place::of(|px, py| [px * k + x, py * k + y, 1.0])
    }
}

pub struct Fx {
    /// the time everything is drawn for: one moment per frame
    pub now: f64,
    /// no motion: battery saver, a game, or Windows' animations are off
    pub calm: bool,
    begun: bool,
    at: HashMap<String, Spot>,
    live: HashMap<String, Live>,
    /// let go here (desktop CSS px, corner of the cell), since when
    fly: HashMap<String, (f64, f64, f64)>,
    pages: HashMap<String, Motion>,
    /// pages as pictures, while a cube or cards turn
    snaps: HashMap<(String, i32), Bitmap>,
    /// the page indicators on the screen: their pills and how many pages they show
    dots: Vec<(RectF, usize)>,
    /// the desktop's icons: 1 = there, 0 = gone
    pub icons: Motion,
    /// the darkened, blurred desktop behind an open group
    veil: Motion,
    /// how dark it gets
    pub dim: f64,
    pub behind: Option<Veil>,
    /// a group that was closed, on its way back into its tile
    pub leaving: Option<super::card::Leaving>,
    pub editing: Editing,
    hovered: Option<String>,
    /// desktop CSS px
    pub pointer: (f64, f64),
    later: Option<Later>,
}

impl Default for Fx {
    fn default() -> Self {
        Fx {
            now: 0.0,
            calm: false,
            begun: false,
            at: HashMap::new(),
            live: HashMap::new(),
            fly: HashMap::new(),
            pages: HashMap::new(),
            snaps: HashMap::new(),
            dots: Vec::new(),
            icons: Motion::rest(1.0),
            veil: Motion::rest(0.0),
            dim: 0.0,
            behind: None,
            leaving: None,
            editing: Editing::off(),
            hovered: None,
            pointer: (-1.0, -1.0),
            later: None,
        }
    }
}

impl Fx {
    pub fn editing_on(&self) -> bool {
        self.editing.is_on()
    }
}

impl Desk {
    /// What something is held over: our own icons, or files from another app.
    pub fn held_over(&self) -> Option<&Target> {
        self.drag.as_ref().and_then(|d| d.target()).or(self.outside.as_ref())
    }

    /// The animation settings as they apply now.
    pub fn motion(&self) -> AnimationSettings {
        let mut a = self.settings.animation.clone();
        a.reduce_motion |= self.fx.calm;
        a
    }

    pub fn sound(&mut self, s: Sound) {
        if self.settings.animation.sounds {
            self.todo.push(Do::Sound(s));
        }
    }

    /// `ids` were let go with the corner of the first one's cell at `x`, `y`.
    pub fn fly_from(&mut self, ids: &[String], x: f64, y: f64) {
        let now = self.clock();
        for (i, id) in ids.iter().enumerate() {
            let off = i as f64 * 6.0;
            self.fx.fly.insert(id.clone(), (x + off, y + off, now));
        }
    }

    pub fn dont_fly(&mut self, id: &str) {
        self.fx.fly.remove(id);
    }

    /// Short "absorb" pulse after something was dropped in.
    pub fn bump(&mut self, id: &str) {
        if !self.motion().reduce_motion {
            self.wake();
            let now = self.fx.now;
            let curve = Curve::Spring(super::settings::Spring { duration: 0.45, bounce: 0.5 });
            self.live(id).bump = Motion::run(1.18, 1.0, curve, now);
        }
    }

    /// Opens the group that was just made once the icon has gone into it, and asks for its name.
    pub fn open_new_group(&mut self, folder: &str) {
        let wait = if self.motion().reduce_motion { 0.0 } else { MERGE_MS };
        self.fx.later = Some(Later { at: self.clock() + wait, folder: folder.to_string() });
        if wait == 0.0 {
            self.work_off_later();
        }
    }

    fn work_off_later(&mut self) {
        let due = self.fx.later.as_ref().is_some_and(|l| self.clock() >= l.at);
        let Some(l) = self.fx.later.take_if(|_| due) else { return };
        if !self.layout.folders.contains_key(&l.folder) {
            return; // undone meanwhile
        }
        if self.panel.is_some() {
            self.panel_enter(&l.folder);
        } else {
            self.open_folder(&l.folder);
        }
        self.start_rename(&l.folder);
    }

    // ------------------------------------------------------------ setting things in motion

    /// Something moves: frames are needed.
    pub fn moving(&self) -> bool {
        let now = self.fx.now;
        let fx = &self.fx;
        fx.later.is_some()
            || fx.live.values().any(|l| l.moving(now))
            || fx.pages.values().any(|m| !m.done(now))
            || !fx.icons.done(now)
            || !fx.veil.done(now)
            || self.walls_moving()
            || self.panel_moving()
            || self.editing_moving()
            || self.ghost_moving()
    }

    /// Brings the time up to date while nothing moves; while frames run, only they move it on.
    pub fn wake(&mut self) {
        if !self.moving() {
            self.fx.now = self.clock();
        }
    }

    /// Starts whatever has to move to where things are now. Called after every change, before painting.
    pub fn settle(&mut self) {
        self.wake();
        let a = self.motion();
        let first = !std::mem::replace(&mut self.fx.begun, true);
        self.settle_pages(&a, first);
        self.settle_walls(&a, first);
        self.settle_veil(&a, first);
        self.settle_panel();
        self.settle_places(&a, first);
        self.settle_looks(&a);
        self.settle_dots();
    }

    /// One frame.
    pub fn tick(&mut self) {
        self.fx.now = self.clock();
        self.work_off_later();
        let now = self.fx.now;
        let ids: Vec<String> = self.fx.live.keys().cloned().collect();
        for id in ids {
            self.touch_live(&id);
            let label = self.label_rest(&id);
            if self.fx.live.get(&id).is_some_and(|l| l.plain(now, label)) {
                self.fx.live.remove(&id);
            }
        }
        if self.fx.pages.values().any(|m| m.fresh(now)) || self.fx.icons.fresh(now) || self.fx.veil.fresh(now) {
            self.touch_all();
        }
        self.tick_walls();
        self.tick_panel();
        self.tick_ghost();
        self.tick_editing();
    }

    fn settle_pages(&mut self, a: &AnimationSettings, first: bool) {
        let now = self.fx.now;
        let curve = fx::page_curve(a.page_transition, a);
        let want: Vec<(String, f64)> = self.grids.keys().map(|m| (m.clone(), self.page(m) as f64)).collect();
        for (m, to) in want {
            let p = self.fx.pages.entry(m).or_insert(Motion::rest(to));
            if p.go(to, if first { Curve::Jump } else { curve }, now) {
                self.touch_all();
            }
        }
        if !self.fx.snaps.is_empty() && self.fx.pages.values().all(|p| p.done(now)) {
            self.fx.snaps.clear();
            self.fx.snaps.shrink_to_fit();
        }
    }

    fn settle_veil(&mut self, a: &AnimationSettings, first: bool) {
        let now = self.fx.now;
        let icons = if self.settings.behavior.show_icons && !self.icons_give_way() { 1.0 } else { 0.0 };
        let fade = if first { Curve::Jump } else { Curve::css(tween(a, 0.22), EASE) };
        let open = self.panel.is_some();
        if open {
            self.fx.dim = if self.icons_give_way() { 0.26 } else if self.fan().is_some() { 0.22 } else { 0.12 };
        }
        if self.fx.icons.go(icons, fade, now) | self.fx.veil.go(open as i32 as f64, Curve::tween(tween(a, 0.25)), now) {
            self.touch_all();
        }
        if !open && self.fx.veil.done(now) {
            self.fx.behind = None;
        }
    }

    /// A page indicator comes, goes or counts another page (a drag offers one more).
    fn settle_dots(&mut self) {
        let dots: Vec<(RectF, usize)> = self.grids.values().filter_map(|g| self.dots(g)).map(|(pill, marks)| (pill, marks.len())).collect();
        if dots != self.fx.dots {
            let old = std::mem::replace(&mut self.fx.dots, dots.clone());
            for (r, _) in old.into_iter().chain(dots) {
                let a = self.look.rect(r.x, r.y, r.w, r.h).bounds().grow(2);
                self.touch(a);
            }
        }
    }

    /// Icons spring to their cells; one that was let go flies in from there.
    fn settle_places(&mut self, a: &AnimationSettings, first: bool) {
        let now = self.fx.now;
        self.fx.fly.retain(|_, f| now - f.2 < FLY_MS);
        let mut moved: Vec<(String, Spot)> = Vec::new();
        // (its place, its page, its entries)
        let fences: Vec<(String, i32, Vec<Slot>)> = {
            let placed = self.layout.placements.iter().filter(|(id, _)| blocks::is_fence(&self.layout, id));
            placed.map(|(id, pl)| (fence_place(id), pl.p, self.fence_slots(id))).collect()
        };
        {
            let (at, fly) = (&self.fx.at, &self.fx.fly);
            let mut look = |id: &str, place: &str, page: i32, x: f64, y: f64| {
                let same = at.get(id).is_some_and(|s| s.place == place && s.page == page && s.x == x && s.y == y);
                if !same || (!fly.is_empty() && fly.contains_key(id)) {
                    moved.push((id.to_string(), Spot { place: place.to_string(), page, x, y }));
                }
            };
            for (id, pl) in &self.layout.placements {
                let pl = self.displaced(id).unwrap_or(pl);
                if let Some(g) = self.grids.get(&pl.m).filter(|_| !self.dragged(id)) {
                    let (x, y) = grid::cell_xy(g, pl.c, pl.r);
                    look(id, &pl.m, pl.p, g.left + x, g.top + y);
                }
            }
            if let Some((folder, slots)) = self.panel_slots() {
                let place = panel_place(folder);
                for (id, x, y) in slots {
                    look(&id, &place, 0, x, y);
                }
            }
            for (place, page, slots) in &fences {
                for (id, x, y) in slots {
                    look(id, place, *page, *x, *y);
                }
            }
        }
        let curve = Curve::from(spring(a, 0.45, 0.16));
        for (id, spot) in moved {
            let in_panel = spot.place.starts_with('\0');
            let corner = self.place_corner(&spot.place);
            let fly = self.fx.fly.remove(&id).map(|(x, y, _)| (x - corner.0, y - corner.1));
            let from = fly.or_else(|| {
                let old = self.fx.at.get(&id).filter(|s| s.place == spot.place && s.page == spot.page)?;
                Some(self.fx.live.get(&id).map_or((old.x, old.y), |l| (l.x.at(now), l.y.at(now))))
            });
            let to = (spot.x, spot.y);
            // out of sight it needs no way
            let monitor = match spot.place.strip_prefix(FENCE_PLACE) {
                Some(fence) => self.layout.placements.get(fence).map_or("", |pl| &pl.m),
                None => &spot.place,
            };
            let seen = in_panel || self.fx.pages.get(monitor).is_some_and(|p| (p.at(now) - spot.page as f64).abs() < 1.0);
            self.fx.at.insert(id.clone(), spot);
            match from.filter(|f| *f != to && seen && !first && curve != Curve::Jump) {
                Some(f) => {
                    let l = self.live(&id);
                    (l.x, l.y) = (Motion::run(f.0, to.0, curve, now), Motion::run(f.1, to.1, curve, now));
                }
                None => {
                    if let Some(l) = self.fx.live.get_mut(&id) {
                        (l.x, l.y) = (Motion::rest(to.0), Motion::rest(to.1));
                    }
                }
            }
            self.touch_live(&id);
        }
        // an entry that comes back later starts anew
        let open = self.panel_folder().map(panel_place);
        let Desk { fx, layout, drag, .. } = self;
        let held: HashSet<&String> = drag.iter().flat_map(|d| d.ids.iter()).collect();
        let panel = open.as_ref();
        let in_fence: HashSet<(&str, &str)> = fences.iter().flat_map(|(place, _, slots)| slots.iter().map(move |s| (place.as_str(), s.0.as_str()))).collect();
        fx.at.retain(|id, s| {
            let there = match s.place.chars().next() {
                Some('\0') => Some(&s.place) == panel,
                Some(FENCE_PLACE) => in_fence.contains(&(s.place.as_str(), id.as_str())),
                _ => layout.placements.contains_key(id),
            };
            there && !held.contains(id)
        });
        let at = &fx.at;
        fx.live.retain(|id, _| at.contains_key(id));
    }

    /// Hover, drop targets, labels that only show on hover.
    fn settle_looks(&mut self, a: &AnimationSettings) {
        let now = self.fx.now;
        let css = |seconds: f64, ease| if a.reduce_motion { Curve::Jump } else { Curve::css(seconds, ease) };
        let busy = self.dragging() || self.marquee_on() || self.editing() || self.moving_block();
        let effect = if busy || a.reduce_motion { HoverEffect::None } else { a.hover };
        let hover = self.hover.clone().filter(|id| self.fx.at.contains_key(id));
        let target = self.held_over().and_then(|t| Some((t.entry()?.to_string(), matches!(t, Target::Merge(_)))));
        let row = if effect == HoverEffect::Magnify { hover.as_deref().map(|h| self.row_of(h)).unwrap_or_default() } else { HashMap::new() };

        let mut ids: HashSet<String> = self.fx.live.keys().cloned().collect();
        ids.extend(hover.clone());
        ids.extend(target.iter().map(|t| t.0.clone()));
        ids.extend(row.keys().cloned());
        for id in ids {
            let on = hover.as_ref() == Some(&id);
            let (grow, plate) = match &target {
                Some((t, merge)) if *t == id => (if *merge { 1.14 } else { 1.12 }, *merge),
                _ => (1.0, false),
            };
            let label = if on { 1.0 } else { self.label_rest(&id) };
            let entered = on && self.fx.hovered.as_ref() != Some(&id);
            let shaded = matches!(effect, HoverEffect::Lift | HoverEffect::Glow);
            let shade = if on && shaded && self.fx.live.get(&id).is_none_or(|l| l.shade.is_none()) { self.shade_of(&id) } else { None };
            let tilt = if on && effect == HoverEffect::Tilt { Some(self.tilt_of(&id)) } else { None };
            let l = self.live(&id);
            let time = match effect {
                HoverEffect::Tilt => css(0.12, EASE_OUT),
                HoverEffect::Glow => css(0.18, EASE),
                _ => css(0.16, EASE),
            };
            let mut changed = l.grow.go(grow, spring(a, 0.35, 0.35).into(), now);
            changed |= l.plate.go(plate as i32 as f64, spring(a, 0.3, 0.3).into(), now);
            changed |= l.back.go(on as i32 as f64, css(0.12, EASE), now);
            changed |= l.hover.go((on && effect != HoverEffect::None) as i32 as f64, time, now);
            changed |= l.magnify.go(row.get(&id).copied().unwrap_or(1.0), css(0.11, EASE_OUT), now);
            changed |= l.label.go(label, css(0.12, EASE), now);
            if entered && effect == HoverEffect::Bounce {
                l.hop = now;
                changed = true;
            }
            if let Some(t) = tilt.filter(|t| *t != l.tilt) {
                l.tilt = t;
                changed = true;
            }
            l.shade = shade.or(l.shade.take());
            if changed {
                self.touch_live(&id);
            }
        }
        self.fx.hovered = hover;
    }

    /// The state of an entry that moves; made when there is none.
    fn live(&mut self, id: &str) -> &mut Live {
        if !self.fx.live.contains_key(id) {
            let (x, y) = self.fx.at.get(id).map_or((0.0, 0.0), |s| (s.x, s.y));
            let l = Live::resting(x, y, self.label_rest(id), self.reach_of(id));
            self.fx.live.insert(id.to_string(), l);
        }
        self.fx.live.get_mut(id).expect("just made")
    }

    /// Repaints an entry where it was and where it is.
    fn touch_live(&mut self, id: &str) {
        if self.fx.at.get(id).is_some_and(|s| s.place.starts_with('\0')) {
            if !self.todo.contains(&Do::PanelChanged) {
                self.todo.push(Do::PanelChanged);
            }
            return;
        }
        if let Some(fence) = self.fx.at.get(id).and_then(|s| s.place.strip_prefix(FENCE_PLACE)).map(str::to_string) {
            let area = self.reach_of(&fence);
            return self.touch(area);
        }
        let area = self.reach_of(id);
        if let Some(l) = self.fx.live.get_mut(id) {
            let last = std::mem::replace(&mut l.last, area);
            self.touch(last);
        }
        self.touch(area);
    }

    /// How visible the label of an entry is when nothing happens to it.
    fn label_rest(&self, id: &str) -> f64 {
        if self.settings.labels.hover_only && !self.selection().iter().any(|i| i == id) {
            0.0
        } else {
            1.0
        }
    }

    /// How large the entries around the hovered one in its row are, by the pointer's distance.
    fn row_of(&self, id: &str) -> HashMap<String, f64> {
        let Some(me) = self.fx.at.get(id) else { return HashMap::new() };
        let cell = self.cell_size(&me.place).map_or(80.0, |c| c.0);
        let px = self.fx.pointer.0 - self.place_corner(&me.place).0;
        let near = self.fx.at.iter().filter(|(_, s)| s.place == me.place && s.page == me.page && (s.y - me.y).abs() < 4.0 && (s.x - me.x).abs() <= fx::MAGNIFY_REACH * cell);
        near.map(|(id, s)| (id.clone(), fx::magnify((s.x + cell / 2.0 - px) / cell))).collect()
    }

    fn tilt_of(&self, id: &str) -> (f64, f64, f64) {
        let Some((x, y, w, h)) = self.hover_box(id) else { return (1.0, 0.0, 0.0) };
        // the icon sits in the upper part of the cell
        let half = w.min(h) / 2.0;
        fx::tilt((self.fx.pointer.0 - x - w / 2.0) / half, (self.fx.pointer.1 - y - half) / half)
    }

    /// The cell under the pointer (desktop CSS px).
    fn hover_box(&self, id: &str) -> Option<(f64, f64, f64, f64)> {
        let s = self.fx.at.get(id)?;
        let ((w, h), (x, y)) = (self.cell_size(&s.place)?, self.place_corner(&s.place));
        Some((x + s.x, y + s.y, w, h))
    }

    /// Size of the cells of a place.
    fn cell_size(&self, place: &str) -> Option<(f64, f64)> {
        if let Some(fence) = place.strip_prefix(FENCE_PLACE) {
            return self.fence_view(fence).map(|v| (v.geo.cell_w, v.geo.cell_h));
        }
        let panel = || self.panel_geometry().map(|g| (g.cell_w, g.cell_h));
        self.grids.get(place).map(|g| (g.cell_w, g.cell_h)).or_else(panel)
    }

    /// Where the corner the spots of a place are counted from is now (desktop CSS px).
    pub fn place_corner(&self, place: &str) -> (f64, f64) {
        if place.starts_with('\0') {
            return self.panel_corner();
        }
        match place.strip_prefix(FENCE_PLACE).and_then(|f| Some((self.corner_of(f)?, self.fence_view(f)?.scroll))) {
            Some(((x, y), scroll)) => (x, y - scroll),
            None => (0.0, 0.0),
        }
    }

    /// Where an entry rests: its place and its corner there.
    pub fn place_of(&self, id: &str) -> Option<(&str, f64, f64)> {
        self.fx.at.get(id).map(|s| (s.place.as_str(), s.x, s.y))
    }

    pub fn placed_at(&self, id: &str, fence: &str) -> bool {
        self.place_of(id).is_some_and(|(p, ..)| p.strip_prefix(FENCE_PLACE) == Some(fence))
    }

    fn shade_of(&self, id: &str) -> Option<Mask> {
        let s = self.fx.at.get(id)?;
        let size = self.grids.get(&s.place).or_else(|| grid::primary_grid(&self.grids))?.icon_size;
        let b = self.icons.peek(icon_key(id), self.look.px(size))?;
        let k = self.look.k;
        let sigma = if self.settings.animation.hover == HoverEffect::Glow { 3.0 } else { 2.5 };
        Some(b.silhouette(self.look.px(9.0), sigma * k))
    }

    /// `settle` has placed the entries of this group.
    pub fn placed_in(&self, folder: &str) -> bool {
        let place = panel_place(folder);
        self.fx.at.values().any(|s| s.place == place)
    }

    // ------------------------------------------------------------ drawing

    /// Corner of an entry's cell now, like `Spot`.
    pub fn corner_of(&self, id: &str) -> Option<(f64, f64)> {
        let now = self.fx.now;
        let s = self.fx.at.get(id)?;
        Some(self.fx.live.get(id).map_or((s.x, s.y), |l| (l.x.at(now), l.y.at(now))))
    }

    pub fn pose(&self, id: &str) -> Pose<'_> {
        let mut p = Pose { selected: self.selection().iter().any(|i| i == id), plate_radius: self.settings.folders.radius, label: self.label_rest(id), ..Pose::REST };
        p.turn = self.wiggle_of(id);
        p.mark = self.held_over().filter(|t| t.entry() == Some(id)).and_then(|t| match t {
            Target::Merge(_) => None,
            Target::Recycle(_) => Some(Mark::Recycle),
            Target::App { .. } => Some(Mark::App),
            _ => Some(Mark::Into),
        });
        let Some(l) = self.fx.live.get(id) else { return p };
        let now = self.fx.now;
        let h = l.hover.at(now);
        p.back = l.back.at(now);
        p.plate = l.plate.at(now);
        p.label = l.label.at(now);
        p.scale = l.grow.at(now) * l.bump.at(now) * l.magnify.at(now);
        p.shade = l.shade.as_ref();
        match self.settings.animation.hover {
            HoverEffect::Lift => (p.dy, p.lift) = (-3.0 * h, h),
            HoverEffect::Grow => p.scale *= 1.0 + 0.08 * h,
            HoverEffect::Glow => p.glow = h,
            HoverEffect::Tilt if h > 0.0 => p.tilt = Some(((l.tilt.0, l.tilt.1), l.tilt.2 * h)),
            HoverEffect::Bounce => p.dy = fx::hop(now - l.hop),
            _ => {}
        }
        p
    }

    /// Device pixels an entry on the desktop is drawn on now; empty when its page isn't shown.
    fn reach_of(&self, id: &str) -> Area {
        let Some((s, g)) = self.fx.at.get(id).and_then(|s| Some((s, self.grids.get(&s.place)?))) else { return Area::default() };
        if s.page != self.page(&s.place) {
            return Area::default();
        }
        let (x, y) = self.corner_of(id).unwrap_or((s.x, s.y));
        if blocks::is_block(&self.layout, id) {
            let (dx, dy) = (self.look.px(x - s.x), self.look.px(y - s.y));
            let a = self.block_reach(id);
            // on its way it may lie between two pixels
            return Area { l: a.l + dx, t: a.t + dy, r: a.r + dx, b: a.b + dy }.grow(2);
        }
        let (w, h) = self.layout.placements.get(id).map_or((1, 1), |p| (p.cols(), p.rows()));
        let p = self.pose(id);
        let cell = (x, y, g.cell_w * w as f64, g.cell_h * h as f64);
        let mut a = scene::reach(&self.look, cell, g.icon_size, p.selected, self.labels.get(id).map(|l| &l.1));
        if !p.is_plain() {
            a = a.grow(self.look.px(g.icon_size * 0.5 + 12.0));
        }
        a
    }

    /// Paints the canvas' clip area from scratch.
    pub fn draw(&mut self, c: &mut Canvas) {
        let now = self.fx.now;
        let veil = self.fx.veil.at(now).clamp(0.0, 1.0);
        let dark = super::paint::rgba(0, 0, 0, self.fx.dim * veil);
        if self.walls_shown() {
            c.clear(scene::BACKDROP);
            self.draw_walls(c);
            let all = c.clip();
            c.fill_round(RectF::new(all.l as f64, all.t as f64, (all.r - all.l) as f64, (all.b - all.t) as f64), 0.0, Fill::Solid(dark));
        } else {
            c.clear(scene::BACKDROP.max(dark));
        }
        if let Some(b) = self.fx.behind.as_ref().filter(|_| veil > 0.0) {
            c.warp(&b.small, &b.place(0.0, 0.0), (veil * 255.0) as u32, Edge::Same);
        }
        let fade = self.fx.icons.at(now);
        if fade > 0.0 {
            let grids: Vec<grid::GridInfo> = self.grids.values().cloned().collect();
            for g in &grids {
                self.prepare_badges(g.icon_size);
                self.draw_pages(c, g, fade);
                self.draw_outlines(c, g);
                self.draw_dots(c, g, fade);
                self.draw_pill(c, g);
            }
        }
        self.draw_marquee(c);
    }

    /// The page or pages of a monitor that are in sight.
    fn draw_pages(&mut self, c: &mut Canvas, g: &grid::GridInfo, fade: f64) {
        let pos = self.page_pos(&g.monitor_id);
        let mode = self.settings.animation.page_transition;
        let mut pages: Vec<i32> = vec![pos.floor() as i32, pos.ceil() as i32];
        pages.dedup();
        pages.sort_by(|a, b| (*b as f64 - pos).abs().total_cmp(&(*a as f64 - pos).abs())); // the nearer one on top
        if mode == PageTransition::Cards {
            pages.sort(); // the page on the right lies over the other
        }
        let whole = c.clip();
        let moving = pages.len() > 1;
        if moving {
            c.set_clip(self.look.rect(g.left, g.top, g.width, g.height).bounds().intersect(whole));
        }
        for p in pages {
            match fx::page_look(mode, p as f64 - pos, g.width) {
                PageLook::Hidden => {}
                PageLook::Flat { dx, opacity } => self.draw_page(c, g, p, dx, opacity * fade),
                PageLook::Sunk { scale, opacity } => {
                    let place = self.page_place(g, |x, y| [x * scale, y * scale, 1.0]);
                    c.warp(self.snap(g, p), &place, (opacity * fade * 255.0) as u32, Edge::Clear);
                }
                PageLook::Face { angle, back } => {
                    let place = self.page_place(g, |x, y| fx::cube_point(angle, back, g.width, x, y));
                    c.warp(self.snap(g, p), &place, (fade * 255.0) as u32, Edge::Clear);
                }
            }
        }
        c.set_clip(whole);
    }

    /// Puts the picture of a page where `to` moves its points (CSS px from the monitor's centre).
    fn page_place(&self, g: &grid::GridInfo, to: impl Fn(f64, f64) -> [f64; 3]) -> Place {
        let k = self.look.k;
        let (hw, hh) = (g.width / 2.0, g.height / 2.0);
        let (cx, cy) = ((g.left + hw) * k, (g.top + hh) * k);
        Place::of(|px, py| {
            let [x, y, w] = to(px / k - hw, py / k - hh);
            [x * k + cx * w, y * k + cy * w, w]
        })
    }

    /// A page as a picture, kept while the pages move.
    fn snap(&mut self, g: &grid::GridInfo, page: i32) -> &Bitmap {
        let key = (g.monitor_id.clone(), page);
        if !self.fx.snaps.contains_key(&key) {
            let a = self.look.rect(g.left, g.top, g.width, g.height).bounds();
            let picture = Canvas::new(self.w, self.h).map(|mut c| {
                c.set_clip(a);
                c.clear(0);
                self.draw_page(&mut c, g, page, 0.0, 1.0);
                c.cut(a)
            });
            self.fx.snaps.insert(key.clone(), picture.unwrap_or_default());
        }
        &self.fx.snaps[&key]
    }

    fn draw_page(&mut self, c: &mut Canvas, g: &grid::GridInfo, page: i32, dx: f64, fade: f64) {
        let clip = c.clip();
        let on_page = |pl: &Placement| pl.m == g.monitor_id && pl.p == page;
        let shown: Vec<(String, i32, i32)> = self
            .layout
            .placements
            .iter()
            .map(|(id, pl)| (id, self.displaced(id).unwrap_or(pl)))
            .filter(|(id, pl)| on_page(pl) && !self.dragged(id))
            .map(|(id, pl)| (id.clone(), pl.cols(), pl.rows()))
            .collect();
        // fences and headings lie under the icons
        let (blocks, shown): (Vec<_>, Vec<_>) = shown.into_iter().partition(|(id, ..)| blocks::is_block(&self.layout, id));
        for (id, ..) in &blocks {
            self.draw_block(c, id, dx, fade);
        }
        let mut list = Vec::with_capacity(shown.len());
        for (id, cols, rows) in shown {
            let Some((x, y)) = self.corner_of(&id) else { continue };
            let (w, h) = (g.cell_w * cols as f64, g.cell_h * rows as f64);
            self.prepare_label(&id, w);
            self.prepare_size(&id, w);
            let p = self.pose(&id);
            let (selected, plain) = (p.selected, p.is_plain());
            let mut reach = scene::reach(&self.look, (x + dx, y, w, h), g.icon_size, selected, self.labels.get(&id).map(|l| &l.1));
            if !plain {
                reach = reach.grow(self.look.px(g.icon_size * 0.5 + 12.0));
            }
            if !reach.intersect(clip).is_empty() {
                self.want_pictures(&id, g.icon_size);
                list.push((id, x + dx, y, w, h, selected as u8 * 2 + !plain as u8));
            }
        }
        // a selected entry's long label and what moves lie over their neighbours
        list.sort_by_key(|e| e.5);
        for (id, x, y, w, h, _) in &list {
            self.draw_tile(c, id, (*x, *y, *w, *h), g.icon_size, fade);
        }
    }

    /// One entry with everything that is going on with it.
    pub fn draw_tile(&self, c: &mut Canvas, id: &str, (x, y, w, h): (f64, f64, f64, f64), size: f64, fade: f64) {
        let pic = match self.layout.folders.get(id) {
            Some(f) => Picture::Group(self.group_box(f, size)),
            None => Picture::Icon(self.icons.nearest(icon_key(id), self.look.px(size))),
        };
        let p = self.pose(id);
        let pose = Pose { fade: p.fade * fade, ..p };
        if let Some(f) = self.layout.folders.get(id).filter(|_| p.is_plain() && pose.fade > 0.99) {
            let look = f.look.as_ref();
            let t = &self.settings.transparency;
            let blur = look.and_then(|l| l.blur).unwrap_or(t.folder_tile_blur);
            if blur > 0.0 && look.and_then(|l| l.opacity).unwrap_or(t.folder_tile) > 0.005 {
                let r = self.look.rect(x + (w - size) / 2.0, y + scene::ICON_TOP, size, size);
                self.frost(c, r, r.w * look.and_then(|l| l.radius).unwrap_or(self.settings.folders.radius), blur, 1.6);
            }
        }
        scene::tile(c, &self.look, (x, y, w, h), size, &pic, self.labels.get(id).map(|l| &l.1), &pose);
        if pose.mark == Some(Mark::App) {
            self.draw_app_label(c, id, x + w / 2.0, y + scene::ICON_TOP + size * 1.12 + 6.0);
        } else {
            self.draw_size(c, id, x + w / 2.0, y + scene::ICON_TOP + size + 5.0, pose.label * pose.fade);
        }
        self.draw_badge(c, id, RectF::new(x + (w - size) / 2.0, y + scene::ICON_TOP, size, size), pose.fade);
    }

    /// Position between a monitor's pages.
    pub fn page_pos(&self, monitor: &str) -> f64 {
        self.fx.pages.get(monitor).map_or(self.page(monitor) as f64, |p| p.at(self.fx.now)).max(0.0)
    }

    // ------------------------------------------------------------ page dots

    /// The indicator's pill and what lies on it: one box per page.
    pub fn dots(&self, g: &grid::GridInfo) -> Option<(RectF, Vec<RectF>)> {
        let s = &self.settings.page_indicator;
        let extra = (self.dragging() || self.moving_block() || self.outside.is_some()) as i32;
        let count = (model::page_count(&self.layout, &g.monitor_id) + extra).max(self.page(&g.monitor_id) + 1);
        if count < 2 || s.style == IndicatorStyle::Hidden {
            return None;
        }
        let upright = matches!(s.position, IndicatorPosition::Left | IndicatorPosition::Right);
        // a page's mark along the pill and across it, the gap, the pill's padding
        let (along, across, gap, pad, side) = match s.style {
            IndicatorStyle::Line => (18.0, 3.0, 5.0, 10.0, 8.0),
            IndicatorStyle::Numbers => (if upright { 54.0 } else { 64.0 }, if upright { 40.0 } else { 20.0 }, 0.0, 3.0, 2.0),
            _ => (7.0, 7.0, 8.0, 10.0, 6.0),
        };
        let n = if s.style == IndicatorStyle::Numbers { 1 } else { count } as f64;
        let (long, thick) = (n * along + (n - 1.0) * gap + 2.0 * pad, across + 2.0 * side);
        let (w, h) = if upright { (thick, long) } else { (long, thick) };
        // centre: in the free band right of or below the grid when there is room, else near the edge
        let (right, bottom) = (g.work_left + g.work_width, g.work_top + g.work_height);
        let (band_r, band_b) = (right - (g.origin_x + g.cols as f64 * g.cell_w), bottom - (g.origin_y + g.rows as f64 * g.cell_h));
        let band = |b: f64| if b >= 28.0 { b / 2.0 } else { 14.0 };
        let (cx, cy) = (g.work_left + g.work_width / 2.0, g.work_top + g.work_height / 2.0);
        let (cx, cy) = match s.position {
            IndicatorPosition::Top => (cx, g.work_top + 14.0),
            IndicatorPosition::Left => (g.work_left + 14.0, cy),
            IndicatorPosition::Right => (right - band(band_r), cy),
            IndicatorPosition::Bottom => (cx, bottom - band(band_b)),
        };
        // whole on the screen
        let inside = |c: f64, half: f64, from: f64, size: f64| c.min(from + size - half - 2.0).max(from + half + 2.0);
        let (cx, cy) = (inside(cx, w / 2.0, g.work_left, g.work_width), inside(cy, h / 2.0, g.work_top, g.work_height));
        let pill = RectF::new(g.left + cx - w / 2.0, g.top + cy - h / 2.0, w, h);
        let mark = |i: i32| {
            let at = pad + i as f64 * (along + gap);
            if upright {
                RectF::new(pill.x + side, pill.y + at, across, along)
            } else {
                RectF::new(pill.x + at, pill.y + side, along, across)
            }
        };
        Some((pill, (0..n as i32).map(mark).collect()))
    }

    /// The page a click at a point of the indicator goes to.
    pub fn dot_at(&self, x: f64, y: f64) -> Option<(String, i32)> {
        if !self.settings.behavior.show_icons || self.icons_give_way() {
            return None;
        }
        let g = grid::grid_at(&self.grids, x, y)?;
        let (pill, marks) = self.dots(g)?;
        if !pill.contains(x, y) {
            return None;
        }
        let page = self.page(&g.monitor_id);
        if marks.len() == 1 {
            // "2 / 3": its halves step back and forth
            let half = if pill.w >= pill.h { x < pill.x + pill.w / 2.0 } else { y < pill.y + pill.h / 2.0 };
            let last = model::page_count(&self.layout, &g.monitor_id) - 1;
            return Some((g.monitor_id.clone(), (page + if half { -1 } else { 1 }).clamp(0, last.max(0))));
        }
        let far = |m: &RectF| (m.x + m.w / 2.0 - x).hypot(m.y + m.h / 2.0 - y);
        let nearest = (0..marks.len()).min_by(|a, b| far(&marks[*a]).total_cmp(&far(&marks[*b])))?;
        Some((g.monitor_id.clone(), nearest as i32))
    }
}
