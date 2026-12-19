//! An open group. It has a small window of its own above the apps, so the desktop itself stays behind
//! them; positions are CSS pixels of the desktop window, like everything else (FolderPanel.tsx).

use super::anim::{Curve, Motion};
use super::card::{Leaving, Opening};
use super::content::{Content, Then};
use super::desk::{Desk, Do};
use super::fx::{card_motion, Origin};
use super::grid::{self, GridInfo};
use super::live::Veil;
use super::kinds::bubble_cols;
use super::{blocks, model};
use super::paint::{Area, Bitmap, RectF};
use super::settings::{spring, tween};
use super::sound::Sound;
use super::types::*;

const PAD_X: f64 = 18.0;
const PAD_Y: f64 = 16.0;
/// Title inside an Android-style card.
const TITLE_H: f64 = 46.0;
/// Room around the card for its shadow.
pub const MARGIN: f64 = 72.0;
/// Room above an iOS-style card for its title.
pub const ABOVE: f64 = 84.0;

/// An entry of the open group and where it belongs.
type Slot = (String, f64, f64);

pub struct Panel {
    /// folder ids, the top-level one first
    pub stack: Vec<String>,
    pub monitor: String,
    pub scroll: f64,
    /// where it was opened from (an icon's box), None = the middle
    pub origin: Option<RectF>,
    /// what was on the screen around the card, blurred, and the part under it as large as it
    pub glass: Option<Veil>,
    pub behind: Option<(Area, Bitmap)>,
    pub opening: Opening,
    pub opened_at: f64,
    pub style: OpenStyle,
    /// the card's box on its way to another place or size: x, y, w, h
    card: Option<[Motion; 4]>,
    /// another group of the stack slides in: the one before, and from which side
    pub swap: Option<(String, f64, Motion)>,
    /// the card, while only its place changes
    pub picture: Option<Bitmap>,
}

/// Where everything is.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Geometry {
    pub card: RectF,
    pub ios: bool,
    pub cols: usize,
    pub cell_w: f64,
    pub cell_h: f64,
    pub icon: f64,
    /// first cell, from the card's corner
    pub x0: f64,
    pub y0: f64,
    /// height of all rows with their padding, and of the part that shows
    pub content_h: f64,
    pub view_h: f64,
    pub radius: f64,
}

impl Geometry {
    /// The window that holds the card, its shadow and its title.
    pub fn window(&self) -> RectF {
        let up = if self.ios { ABOVE } else { MARGIN };
        RectF::new(self.card.x - MARGIN, self.card.y - up, self.card.w + 2.0 * MARGIN, self.card.h + up + MARGIN)
    }

    /// Top left of slot `i` (desktop px).
    pub fn slot(&self, i: usize, scroll: f64) -> (f64, f64) {
        let (c, r) = ((i % self.cols) as f64, (i / self.cols) as f64);
        (self.card.x + self.x0 + c * self.cell_w, self.card.y + self.y0 + r * self.cell_h - scroll)
    }

    pub fn max_scroll(&self) -> f64 {
        (self.content_h - self.view_h).max(0.0)
    }

    /// Part of the card that scrolls.
    pub fn body(&self) -> RectF {
        let head = self.y0 - PAD_Y;
        RectF::new(self.card.x, self.card.y + head, self.card.w, self.card.h - head)
    }
}

/// `n` entries (at least one slot is shown); `bars` = height of the tabs and the line under them.
pub fn geometry(g: &GridInfo, columns: usize, ios: bool, bubble: bool, n: usize, origin: Option<RectF>, bars: f64) -> Geometry {
    let n = n.max(1);
    let cols = if bubble {
        bubble_cols(n)
    } else if ios {
        columns
    } else {
        columns.min(3.max((n as f64).sqrt().ceil() as usize))
    }
    .max(1);
    let (cell_w, cell_h) = (g.cell_w + 6.0, g.cell_h + 4.0);
    let rows = n.div_ceil(cols);
    let head = if ios { 0.0 } else { TITLE_H } + bars;
    let content_h = rows as f64 * cell_h + PAD_Y * 2.0;
    let view_h = content_h.min(g.work_height * if ios { 0.6 } else { 0.55 });
    let grid_w = cols as f64 * cell_w;
    let w = (grid_w + PAD_X * 2.0).max(if bars > 0.0 { 360.0 } else { 0.0 });
    let h = view_h + head;
    let (ml, mt) = (g.left + g.work_left, g.top + g.work_top);
    let (mut x, mut y) = match origin {
        Some(o) if bubble => {
            let up = o.y - h - 12.0;
            (o.x + o.w / 2.0 - w / 2.0, if up < mt + 12.0 { o.y + o.h + (g.cell_h - g.icon_size).max(12.0) } else { up })
        }
        Some(o) if !ios => {
            let down = o.y + o.h + 10.0;
            (o.x + o.w / 2.0 - w / 2.0, if down + h > mt + g.work_height - 12.0 { o.y - h - 10.0 } else { down })
        }
        _ => (ml + (g.work_width - w) / 2.0, mt + (g.work_height - h) / 2.0 + if ios { 24.0 } else { 0.0 }),
    };
    x = x.min(ml + g.work_width - w - 12.0).max(ml + 12.0);
    y = y.min(mt + g.work_height - h - 12.0).max(mt + if ios { 96.0 } else { 12.0 });
    Geometry {
        card: RectF::new(x, y, w, h),
        ios,
        cols,
        cell_w,
        cell_h,
        icon: g.icon_size,
        x0: (w - grid_w) / 2.0,
        y0: head + PAD_Y,
        content_h,
        view_h,
        radius: if ios { 38.0 } else { 26.0 },
    }
}

impl Desk {
    pub fn panel_folder(&self) -> Option<&str> {
        self.panel.as_ref()?.stack.last().map(String::as_str)
    }

    pub fn panel_content(&self) -> Content {
        self.panel_folder().map(|f| self.content(f)).unwrap_or_default()
    }

    /// What the open group shows, without what is being dragged.
    pub fn panel_entries(&self) -> Vec<String> {
        let mut list = self.panel_content().entries;
        list.retain(|k| !self.dragged(k));
        list
    }

    pub fn panel_geometry(&self) -> Option<Geometry> {
        let p = self.panel.as_ref()?;
        let g = self.grids.get(&p.monitor).or_else(|| grid::primary_grid(&self.grids))?;
        let top = self.layout.folders.get(p.stack.first()?)?;
        let content = self.panel_content();
        let all = content.entries.len();
        // the slot a dragged icon would take counts too
        let slots = content.entries.iter().filter(|k| !self.dragged(k)).count() + self.panel_gap().is_some() as usize;
        let bubble = top.display == Some(GroupDisplay::Stack) && p.stack.len() == 1;
        let style = top.look.as_ref().and_then(|l| l.panel_style).unwrap_or(self.settings.folders.style);
        let ios = style == FolderStyle::Ios && !bubble;
        Some(geometry(g, self.settings.folders.panel_columns as usize, ios, bubble, all.max(slots), p.origin, content.bars()))
    }

    /// An iOS-style group is open: the desktop's icons give way.
    pub fn icons_give_way(&self) -> bool {
        self.panel_geometry().is_some_and(|g| g.ios)
    }

    pub fn open_folder(&mut self, id: &str) {
        if !self.layout.folders.contains_key(id) {
            return;
        }
        if let Some(locked) = self.locked_on_path(id) {
            return self.ask_unlock(&locked, Then::Open(id.to_string()));
        }
        let stack = model::folder_path(&self.layout, id);
        let Some(top) = stack.first().cloned() else { return };
        // a group inside a fence comes out of its own tile there
        let tile = stack.get(1).filter(|_| blocks::is_fence(&self.layout, &top)).unwrap_or(&top);
        let origin = self.icon_box(tile);
        let monitor = self.layout.placements.get(&top).map(|p| p.m.clone()).or_else(|| grid::primary_grid(&self.grids).map(|g| g.monitor_id.clone()));
        let style = self.layout.folders.get(&top).and_then(|f| f.look.as_ref()).and_then(|l| l.open_style).unwrap_or(self.settings.animation.open_style);
        self.select(Vec::new());
        self.wake();
        let (now, a) = (self.fx.now, self.motion());
        self.fx.leaving = None;
        let title = Curve::tween(tween(&a, 0.26));
        self.panel = Some(Panel {
            stack,
            monitor: monitor.unwrap_or_default(),
            scroll: 0.0,
            origin,
            glass: None,
            behind: None,
            opening: Opening::start(card_motion(style, &a, None), title, now),
            opened_at: self.clock(),
            style,
            card: None,
            swap: None,
            picture: None,
        });
        self.panel_part = None;
        self.hold_locks();
        let fan = self.fan().map(|f| f.bounds());
        let card = fan.or_else(|| self.panel_geometry().map(|g| g.card));
        let from = origin.zip(card).map(|(o, c)| Origin {
            x: o.x + o.w / 2.0 - (c.x + c.w / 2.0),
            y: o.y + o.h / 2.0 - (c.y + c.h / 2.0),
            scale: if fan.is_some() { 0.35 } else { o.w / c.w },
        });
        let mut way = card_motion(if fan.is_some() { OpenStyle::Zoom } else { style }, &a, from);
        if fan.is_some() {
            // a fan goes back as a whole
            (way.close, way.close_fade) = (Curve::tween(tween(&a, 0.16)), Curve::tween(tween(&a, 0.16)));
        }
        if let Some(p) = &mut self.panel {
            p.opening = Opening::start(way, title, now);
        }
        self.todo.push(Do::PanelOpened);
        self.sound(Sound::Open);
    }

    pub fn panel_enter(&mut self, id: &str) {
        if let Some(locked) = self.locked_on_path(id) {
            return self.ask_unlock(&locked, Then::Enter(id.to_string()));
        }
        if self.panel.is_none() {
            return self.open_folder(id);
        }
        self.swap_to(1.0, |p| p.stack.push(id.to_string()));
    }

    pub fn panel_back(&mut self) {
        if self.panel.as_ref().is_some_and(|p| p.stack.len() > 1) {
            self.swap_to(-1.0, |p| drop(p.stack.pop()));
        } else {
            self.close_panel();
        }
    }

    /// Another group of the stack slides in, from the right (1) or the left (-1).
    fn swap_to(&mut self, side: f64, change: impl FnOnce(&mut Panel)) {
        self.select(Vec::new());
        self.wake();
        let (now, a) = (self.fx.now, self.motion());
        let Some(p) = &mut self.panel else { return };
        let old = p.stack.last().cloned().unwrap_or_default();
        change(p);
        p.scroll = 0.0;
        let t = Motion::run(0.0, 1.0, spring(&a, 0.4, 0.08).into(), now);
        p.swap = (!t.done(now)).then_some((old, side, t));
        self.panel_part = None;
        self.hold_locks();
        self.todo.push(Do::PanelChanged);
    }

    pub fn close_panel(&mut self) {
        if self.panel.is_none() {
            return;
        }
        self.select(Vec::new());
        self.hover = None;
        self.wake();
        let (now, a) = (self.fx.now, self.motion());
        let fan = self.fan();
        let g = self.shown_geometry().map(|g| fan.as_ref().map_or(g, |f| Geometry { card: f.bounds(), ios: false, ..g }));
        let title = g.filter(|g| g.ios).and_then(|_| self.layout.folders.get(self.panel_folder()?)).map(|f| f.name.clone());
        let picture = match &fan {
            _ if a.reduce_motion => None,
            Some(f) => self.fan_picture(f),
            None => self.card_picture(),
        };
        let Some(p) = self.panel.take() else { return };
        self.panel_part = None;
        self.hold_locks();
        self.fx.leaving = picture.zip(g).map(|(picture, g)| {
            let mut opening = p.opening;
            opening.close(Curve::tween(tween(&a, 0.26)), now);
            Leaving { picture, card: g.card, title, opening }
        });
        self.todo.push(Do::PanelClosed);
        self.sound(Sound::Close);
    }

    /// Milliseconds since the group opened.
    pub fn panel_age(&self) -> f64 {
        self.panel.as_ref().map_or(0.0, |p| self.clock() - p.opened_at)
    }

    /// A point of the open group's window that isn't on the card (its shadow).
    pub fn beside_card(&self, x: f64, y: f64) -> bool {
        if let Some(f) = self.fan() {
            return self.fan_entry_at(&f, x, y).is_none();
        }
        self.panel_geometry().is_some_and(|g| !g.card.contains(x, y))
    }

    // ------------------------------------------------------------ motion

    /// Where the entries of the open group belong, from the card's corner without scrolling.
    pub fn panel_slots(&self) -> Option<(&str, Vec<Slot>)> {
        if self.fan().is_some() {
            return None;
        }
        let (g, folder, gap) = (self.panel_geometry()?, self.panel_folder()?, self.panel_gap());
        let place = |(i, id): (usize, String)| {
            let (x, y) = g.slot(if gap.is_some_and(|at| i >= at) { i + 1 } else { i }, 0.0);
            (id, x - g.card.x, y - g.card.y)
        };
        Some((folder, self.panel_entries().into_iter().enumerate().map(place).collect()))
    }

    /// Where `panel_slots`' corner is on the desktop (CSS px), scrolled.
    pub fn panel_corner(&self) -> (f64, f64) {
        self.panel_geometry().map_or((0.0, 0.0), |g| (g.card.x, g.card.y - self.panel.as_ref().map_or(0.0, |p| p.scroll)))
    }

    /// The geometry with the card where it is right now.
    pub fn shown_geometry(&self) -> Option<Geometry> {
        let g = self.panel_geometry()?;
        let card = match self.panel.as_ref()?.card.as_ref().map(|c| c.map(|m| m.at(self.fx.now))) {
            Some([x, y, w, h]) => RectF::new(x, y, w, h),
            None => g.card,
        };
        Some(Geometry { card, ..g })
    }

    /// The card springs to its new box when a row comes or goes.
    pub fn settle_panel(&mut self) {
        let Some(g) = self.panel_geometry() else { return };
        let now = self.fx.now;
        let Some(p) = &mut self.panel else { return };
        let (want, curve) = ([g.card.x, g.card.y, g.card.w, g.card.h], p.opening.way.open);
        let card = p.card.get_or_insert(want.map(Motion::rest));
        let changed = card.iter_mut().zip(want).fold(false, |c, (m, to)| m.go(to, curve, now) || c);
        if changed {
            self.todo.push(Do::PanelChanged);
        }
    }

    pub fn panel_moving(&self) -> bool {
        let now = self.fx.now;
        self.fx.leaving.is_some()
            || self.fan().is_some_and(|f| self.fan_moving(&f))
            || self.panel.as_ref().is_some_and(|p| !p.opening.done(now) || p.swap.is_some() || p.card.iter().flatten().any(|m| !m.done(now)))
    }

    pub fn tick_panel(&mut self) {
        let now = self.fx.now;
        if let Some(l) = &self.fx.leaving {
            if l.opening.done(now) {
                self.fx.leaving = None;
            }
            self.todo.push(Do::PanelMoved);
        }
        if self.fan().is_some_and(|f| self.fan_moving(&f)) {
            self.todo.push(Do::PanelMoved);
        }
        let Some(p) = &mut self.panel else { return };
        let mut redraw = p.card.iter().flatten().any(|m| m.fresh(now));
        if let Some(s) = &p.swap {
            redraw = true;
            if s.2.done(now) {
                p.swap = None;
            }
        }
        if redraw {
            self.todo.push(Do::PanelChanged);
        } else if p.opening.fresh(now) {
            self.todo.push(Do::PanelMoved);
        }
    }

    pub fn panel_scroll(&mut self, by: f64) {
        let Some(max) = self.panel_geometry().map(|g| g.max_scroll()) else { return };
        if let Some(p) = &mut self.panel {
            let to = (p.scroll + by).clamp(0.0, max);
            if to != p.scroll {
                p.scroll = to;
                self.todo.push(Do::PanelChanged);
            }
        }
    }

    /// The entry of the open group at a point (desktop px).
    pub fn panel_entry_at(&self, x: f64, y: f64) -> Option<String> {
        if let Some(f) = self.fan() {
            return self.fan_entry_at(&f, x, y);
        }
        let g = self.panel_geometry()?;
        if !g.body().contains(x, y) {
            return None;
        }
        let scroll = self.panel.as_ref()?.scroll;
        let (c, r) = (((x - g.card.x - g.x0) / g.cell_w).floor(), ((y - g.card.y - g.y0 + scroll) / g.cell_h).floor());
        if c < 0.0 || r < 0.0 || c as usize >= g.cols {
            return None;
        }
        let i = r as usize * g.cols + c as usize;
        let list = self.panel_entries();
        match self.panel_gap() {
            Some(gap) if i == gap => None,
            Some(gap) if i > gap => list.get(i - 1).cloned(),
            _ => list.get(i).cloned(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn grid() -> GridInfo {
        GridInfo {
            monitor_id: "M".into(),
            primary: true,
            left: 0.0,
            top: 0.0,
            width: 1920.0,
            height: 1080.0,
            work_left: 0.0,
            work_top: 0.0,
            work_width: 1920.0,
            work_height: 1032.0,
            origin_x: 3.0,
            origin_y: 3.0,
            cols: 24,
            rows: 10,
            cell_w: 79.0,
            cell_h: 96.0,
            icon_size: 48.0,
        }
    }

    #[test]
    fn an_ios_group_is_centred_and_scrolls_when_it_is_long() {
        let g = geometry(&grid(), 5, true, false, 7, None, 0.0);
        assert_eq!((g.cols, g.max_scroll()), (5, 0.0));
        assert!((g.card.x + g.card.w / 2.0 - 960.0).abs() < 0.01);
        let long = geometry(&grid(), 5, true, false, 80, None, 0.0);
        assert!(long.max_scroll() > 0.0 && long.card.h <= 1032.0 * 0.6 + 0.01);
    }

    #[test]
    fn a_small_card_stays_on_the_screen_next_to_its_icon() {
        for (x, y) in [(5.0, 5.0), (1860.0, 980.0), (900.0, 500.0)] {
            for bubble in [false, true] {
                let g = geometry(&grid(), 5, false, bubble, 4, Some(RectF::new(x, y, 48.0, 48.0)), 0.0);
                assert!(g.card.x >= 12.0 && g.card.y >= 12.0 && g.card.x + g.card.w <= 1908.0 && g.card.y + g.card.h <= 1020.0, "{g:?}");
            }
        }
    }

    #[test]
    fn slots_run_row_by_row() {
        let g = geometry(&grid(), 5, true, false, 7, None, 0.0);
        let (a, b, c) = (g.slot(0, 0.0), g.slot(1, 0.0), g.slot(5, 10.0));
        assert_eq!((b.0 - a.0, b.1 - a.1), (g.cell_w, 0.0));
        assert_eq!((c.0 - a.0, c.1 - a.1), (0.0, g.cell_h - 10.0));
    }
}
