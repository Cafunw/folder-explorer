//! Fences (groups that are always open, as a box over their cells) and headings / dividers: where their
//! parts are, what a press on them does, moving and resizing them by whole cells, and how they look
//! (Fence.tsx, Heading.tsx, the block part of dnd.ts).

use super::blocks::{self, FenceGeometry, FencePart, FENCE_INSET, FENCE_PAD_X, FENCE_PAD_Y, FENCE_TITLE};
use super::content::Then;
use super::desk::{Desk, Do};
use super::drag::Target;
use super::glyphs::{dashes, glyph, Glyph};
use super::grid::{self, GridInfo, ICON_TOP};
use super::model::{self, is_heading_id};
use super::paint::{rgba, Area, Canvas, Fill, Mask, RectF};
use super::scene;
use super::settings::{group_box_parts, group_box_shadows, resolve_group_box, Rgba};
use super::sound::Sound;
use super::text::{self, Align, Font};
use super::types::*;
use crate::lang::t;

/// Place of a fence's entries in `fx.at`: this mark and the fence's id.
pub const FENCE_PLACE: char = '\u{1}';
/// Pixels (CSS) before a press on a title bar becomes a move.
const MOVE_START: f64 = 5.0;
const BUTTON: f64 = 22.0;
const UI_FONT: &str = "Segoe UI Variable Text";
const WHITE: Rgba = Rgba::new(255, 255, 255, 1.0);

pub fn fence_place(id: &str) -> String {
    format!("{FENCE_PLACE}{id}")
}

/// What of a fence or heading is at a point.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    /// the title bar, or a heading: moves it
    Title,
    Fold,
    Edit,
    Body,
    /// what a locked fence shows instead of its icons
    Locked,
    Resize,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Mode {
    Move,
    Resize,
    /// headings: only the width
    Width,
}

/// A fence or heading being moved or resized.
pub struct BlockDrag {
    pub id: String,
    mode: Mode,
    start: (f64, f64),
    at: (f64, f64),
    /// from the block's corner (top left to move, bottom right to resize) to the pointer
    off: (f64, f64),
    pub started: bool,
    ctrl: bool,
    warned: bool,
    /// where it goes
    pub to: Option<Placement>,
    edge: i32,
    edge_since: i64,
}

/// A fence where it belongs (desktop CSS px).
#[derive(Clone, Copy, Debug)]
pub struct FenceView {
    pub b: RectF,
    pub body: RectF,
    /// corner of the cells it covers
    pub cell: (f64, f64),
    pub geo: FenceGeometry,
    pub icon: f64,
    pub scroll: f64,
    pub max_scroll: f64,
    content: f64,
    pub collapsed: bool,
    hidden: bool,
}

impl FenceView {
    /// Slot `i` from the cells' corner, without scrolling.
    fn slot(&self, i: usize) -> (f64, f64) {
        let (x, y) = blocks::fence_slot_xy(&self.geo, i);
        // inside the box's 1 px border
        (self.b.x - self.cell.0 + 1.0 + x, self.b.y - self.cell.1 + 1.0 + FENCE_TITLE + y)
    }

    fn moved(self, dx: f64, dy: f64) -> FenceView {
        let by = |r: RectF| RectF { x: r.x + dx, y: r.y + dy, ..r };
        FenceView { b: by(self.b), body: by(self.body), cell: (self.cell.0 + dx, self.cell.1 + dy), ..self }
    }
}

impl Desk {
    // ------------------------------------------------------------ where they are

    /// Where a fence or heading is, at its new size while it is resized.
    fn block_placement(&self, id: &str) -> Option<&Placement> {
        let preview = self.block.as_ref().filter(|b| b.id == id && b.mode != Mode::Move).and_then(|b| b.to.as_ref());
        preview.or_else(|| self.layout.placements.get(id))
    }

    /// The fences of a monitor's page.
    pub fn fences_on(&self, monitor: &str, page: i32) -> Vec<String> {
        let here = |(id, pl): &(&String, &Placement)| pl.m == monitor && pl.p == page && blocks::is_fence(&self.layout, id);
        self.layout.placements.iter().filter(here).map(|(id, _)| id.clone()).collect()
    }

    /// What a fence shows now, without what is being dragged.
    pub fn fence_entries(&self, id: &str) -> Vec<String> {
        let Some(f) = self.layout.folders.get(id).filter(|_| !self.hidden(id)) else { return Vec::new() };
        let mut list = self.group_entries(f);
        if self.dragging() {
            list.retain(|c| !self.dragged(c));
        }
        list
    }

    /// The free slot shown in a fence.
    pub fn fence_gap(&self, id: &str) -> Option<usize> {
        match self.held_over()? {
            Target::Reorder { folder, index } if folder == id && self.panel.is_none() => Some(*index),
            _ => None,
        }
    }

    pub fn fence_view(&self, id: &str) -> Option<FenceView> {
        let f = self.layout.folders.get(id)?;
        let pl = self.block_placement(id)?;
        let g = self.grids.get(&pl.m)?;
        let collapsed = f.collapsed == Some(true);
        let geo = blocks::fence_geometry(g, pl, collapsed);
        let (cx, cy) = grid::cell_xy(g, pl.c, pl.r);
        let slots = self.fence_entries(id).len() + self.fence_gap(id).is_some() as usize;
        let content = blocks::fence_content_height(&geo, slots.max(1));
        let max_scroll = if content > geo.body_h + 1.0 { content - geo.body_h } else { 0.0 };
        Some(FenceView {
            b: RectF::new(g.left + geo.x, g.top + geo.y, geo.w, geo.h),
            body: RectF::new(g.left + geo.x, g.top + geo.body_y, geo.w, geo.body_h),
            cell: (g.left + cx, g.top + cy),
            geo,
            icon: g.icon_size,
            scroll: self.scrolls.get(id).copied().unwrap_or(0.0).clamp(0.0, max_scroll),
            max_scroll,
            content,
            collapsed,
            hidden: self.hidden(id),
        })
    }

    /// Where the entries of a fence belong, from its cells' corner without scrolling.
    pub fn fence_slots(&self, id: &str) -> Vec<(String, f64, f64)> {
        let Some(v) = self.fence_view(id).filter(|v| !v.collapsed) else { return Vec::new() };
        let gap = self.fence_gap(id);
        let place = |(i, c): (usize, String)| {
            let (x, y) = v.slot(if gap.is_some_and(|g| i >= g) { i + 1 } else { i });
            (c, x, y)
        };
        self.fence_entries(id).into_iter().enumerate().map(place).collect()
    }

    /// The heading's box (desktop CSS px).
    fn heading_box(&self, id: &str) -> Option<RectF> {
        let pl = self.block_placement(id)?;
        let g = self.grids.get(&pl.m)?;
        let (x, y) = grid::cell_xy(g, pl.c, pl.r);
        Some(RectF::new(g.left + x, g.top + y, g.cell_w * pl.cols() as f64, g.cell_h * pl.rows() as f64))
    }

    /// The fence or heading at a point of the page that is shown, and what of it.
    pub fn block_at(&self, x: f64, y: f64) -> Option<(String, Part)> {
        if !self.settings.behavior.show_icons || self.icons_give_way() {
            return None;
        }
        let g = grid::grid_at(&self.grids, x, y)?;
        let page = self.page(&g.monitor_id);
        let editable = !self.settings.behavior.lock_layout;
        let here = self.layout.placements.iter().filter(|(_, pl)| pl.m == g.monitor_id && pl.p == page);
        for (id, _) in here {
            if is_heading_id(id) {
                let Some(b) = self.heading_box(id).filter(|b| b.contains(x, y)) else { continue };
                let handle = RectF::new(b.x + b.w - 13.0, b.y + b.h * 0.25, 13.0, b.h * 0.5);
                return Some((id.clone(), if editable && handle.contains(x, y) { Part::Resize } else { Part::Title }));
            }
            if !blocks::is_fence(&self.layout, id) {
                continue;
            }
            let Some(v) = self.fence_view(id).filter(|v| v.b.contains(x, y)) else { continue };
            let (lx, right, low) = (x - v.b.x, v.b.x + v.b.w - x, v.b.y + v.b.h - y);
            let part = if editable && !v.collapsed && right < 16.0 && low < 16.0 {
                Part::Resize
            } else if y >= v.b.y + FENCE_TITLE {
                if v.hidden { Part::Locked } else { Part::Body }
            } else if lx < 3.0 + BUTTON {
                Part::Fold
            } else if right < 5.0 + BUTTON {
                Part::Edit
            } else {
                Part::Title
            };
            return Some((id.clone(), part));
        }
        None
    }

    /// The entry of a fence at a point.
    pub fn fence_entry_at(&self, id: &str, x: f64, y: f64) -> Option<String> {
        let v = self.fence_view(id).filter(|v| !v.collapsed && v.body.contains(x, y))?;
        let (bx, by) = (x - v.body.x - FENCE_PAD_X, y - v.body.y - FENCE_PAD_Y + v.scroll);
        let (c, r) = ((bx / v.geo.cell_w).floor(), (by / v.geo.cell_h).floor());
        if c < 0.0 || r < 0.0 || c >= v.geo.cols as f64 {
            return None;
        }
        let i = r as usize * v.geo.cols as usize + c as usize;
        let list = self.fence_entries(id);
        match self.fence_gap(id) {
            Some(gap) if i == gap => None,
            Some(gap) if i > gap => list.get(i - 1).cloned(),
            _ => list.get(i).cloned(),
        }
    }

    pub fn fence_scroll(&mut self, id: &str, by: f64) -> bool {
        let Some(v) = self.fence_view(id).filter(|v| v.max_scroll > 0.0) else { return false };
        let to = (v.scroll + by).clamp(0.0, v.max_scroll);
        if to != v.scroll {
            self.scrolls.insert(id.to_string(), to);
            self.touch_block(id);
        }
        true
    }

    /// Scrolls a fence until its entry `i` is seen.
    pub fn reveal_in_fence(&mut self, id: &str, i: usize) {
        let Some(v) = self.fence_view(id) else { return };
        // the row with the padding around it
        let y = blocks::fence_slot_xy(&v.geo, i).1 - FENCE_PAD_Y;
        let off = (y - v.scroll).min(0.0) + (y + v.geo.cell_h + 2.0 * FENCE_PAD_Y - v.scroll - v.body.h).max(0.0);
        if off != 0.0 {
            self.fence_scroll(id, off);
        }
    }

    /// Repaints a fence or heading.
    pub fn touch_block(&mut self, id: &str) {
        let a = self.block_reach(id);
        self.touch(a);
    }

    /// Device pixels a fence or heading is drawn on at rest; empty when its page isn't shown.
    pub fn block_reach(&self, id: &str) -> Area {
        let Some(pl) = self.block_placement(id).filter(|pl| pl.p == self.page(&pl.m)) else { return Area::default() };
        let Some(g) = self.grids.get(&pl.m) else { return Area::default() };
        let (x, y) = grid::cell_xy(g, pl.c, pl.r);
        let cells = self.look.rect(g.left + x, g.top + y, g.cell_w * pl.cols() as f64, g.cell_h * pl.rows() as f64).bounds();
        cells.grow(self.look.px(self.block_margin(id)))
    }

    /// How far a block's shadow reaches (CSS px).
    pub fn block_margin(&self, id: &str) -> f64 {
        let shadow = self.layout.folders.get(id).map_or(0.0, |f| resolve_group_box(&self.settings.group_box, f.look.as_ref()).shadow);
        if shadow > 0.0 {
            12.0 + 2.0 + 10.0 * shadow + 1.5 * (6.0 + 24.0 * shadow)
        } else {
            12.0
        }
    }

    // ------------------------------------------------------------ the mouse

    /// A press on a fence or heading (not on an icon in it). False = it goes on as a press on the desktop.
    pub fn press_block(&mut self, id: &str, part: Part, x: f64, y: f64, ctrl: bool) {
        match part {
            Part::Fold => {
                let folded = self.layout.folders.get(id).and_then(|f| f.collapsed) == Some(true);
                if let Some(l) = blocks::set_collapsed(&self.layout, id, !folded) {
                    self.commit(l, None, &[]);
                }
            }
            Part::Edit => {
                self.select(vec![id.to_string()]);
                self.todo.push(Do::Dialog { kind: "customize", id: id.to_string() });
                self.todo.push(Do::Release);
            }
            Part::Locked => {
                self.todo.push(Do::Release);
                self.ask_unlock(id, Then::Show);
            }
            Part::Body => {
                if !ctrl {
                    self.select(Vec::new());
                }
            }
            Part::Title | Part::Resize => {
                let Some(pl) = self.layout.placements.get(id).cloned() else { return };
                let Some(g) = self.grids.get(&pl.m) else { return };
                let mode = match part {
                    Part::Title => Mode::Move,
                    _ if is_heading_id(id) => Mode::Width,
                    _ => Mode::Resize,
                };
                let (cx, cy) = grid::cell_xy(g, pl.c, pl.r);
                let (mut ox, mut oy) = (g.left + cx, g.top + cy);
                if mode != Mode::Move {
                    ox += g.cell_w * pl.cols() as f64;
                    oy += g.cell_h * pl.rows() as f64;
                }
                if mode == Mode::Move && !ctrl && !self.selection().iter().any(|i| i == id) {
                    self.select(vec![id.to_string()]);
                }
                self.block = Some(BlockDrag {
                    id: id.to_string(),
                    mode,
                    start: (x, y),
                    at: (x, y),
                    off: (x - ox, y - oy),
                    started: false,
                    ctrl,
                    warned: false,
                    to: None,
                    edge: 0,
                    edge_since: 0,
                });
            }
        }
    }

    pub fn moving_block(&self) -> bool {
        self.block.as_ref().is_some_and(|b| b.started)
    }

    /// The pointer moved (or a page may have to turn) while a fence or heading is held.
    pub fn block_move(&mut self, x: f64, y: f64) {
        let locked = self.settings.behavior.lock_layout;
        let Some(b) = &mut self.block else { return };
        b.at = (x, y);
        if !b.started {
            if (x - b.start.0).hypot(y - b.start.1) < MOVE_START {
                return;
            }
            if locked {
                if !std::mem::replace(&mut b.warned, true) {
                    self.toast("The layout is locked", "Düzen kilitli", "布局已锁定");
                }
                return;
            }
            b.started = true;
            self.todo.push(Do::BlockHeld);
        }
        self.settle_block();
    }

    /// Where the held block would go.
    fn settle_block(&mut self) {
        let Some(b) = &self.block else { return };
        let (id, mode, (x, y)) = (b.id.clone(), b.mode, (b.at.0 - b.off.0, b.at.1 - b.off.1));
        let Some(pl) = self.layout.placements.get(&id).cloned() else { return self.end_block(false) };
        let to = if mode == Mode::Move {
            let Some(g) = grid::grid_at(&self.grids, b.at.0, b.at.1).cloned() else { return };
            self.turn_page_with_block(&g);
            blocks::snap_move(&self.layout, &self.grids, &id, &g, self.page(&g.monitor_id), x - g.left, y - g.top)
        } else {
            let Some(g) = self.grids.get(&pl.m).filter(|_| pl.p == self.page(&pl.m)) else { return };
            let size = blocks::snap_resize(&self.layout, &self.grids, &id, x - g.left, y - g.top, mode == Mode::Width);
            size.map(|(w, h)| model::with_span(&pl, w, h))
        };
        let Some(b) = &mut self.block else { return };
        if to.is_some() && b.to != to {
            b.to = to;
            self.touch_all();
        }
    }

    /// Held at the left or right edge of a monitor the next page comes (one empty one more).
    fn turn_page_with_block(&mut self, g: &GridInfo) {
        let now = self.now();
        let Some(b) = &mut self.block else { return };
        let lx = b.at.0 - g.left;
        let edge = if lx < g.work_left + 26.0 {
            -1
        } else if lx > g.work_left + g.work_width - 26.0 {
            1
        } else {
            0
        };
        if b.edge != edge {
            (b.edge, b.edge_since) = (edge, now);
        } else if edge != 0 && now - b.edge_since > 650 {
            b.edge_since = now;
            let next = self.page(&g.monitor_id) + edge;
            if (0..=model::page_count(&self.layout, &g.monitor_id)).contains(&next) {
                self.set_page(&g.monitor_id, next);
            }
        }
    }

    /// Lets go of a fence or heading; `apply` false = it stays where it was.
    pub fn end_block(&mut self, apply: bool) {
        let Some(b) = self.block.take() else { return };
        self.touch_all();
        if !b.started {
            if apply && b.mode == Mode::Move {
                let mut sel = if b.ctrl { self.selection().to_vec() } else { Vec::new() };
                match sel.iter().position(|i| *i == b.id) {
                    Some(n) => drop(sel.remove(n)),
                    None => sel.push(b.id),
                }
                self.select(sel);
            }
            return;
        }
        self.todo.push(Do::DragEnded);
        let (Some(to), Some(pl)) = (b.to.filter(|_| apply), self.layout.placements.get(&b.id)) else { return };
        let ids = [b.id.clone()];
        let next = if b.mode == Mode::Move {
            let at = Placement::new(&to.m, to.p, to.c, to.r);
            if (&pl.m, pl.p, pl.c, pl.r) == (&to.m, to.p, to.c, to.r) {
                return;
            }
            Some(model::move_to_cell(&self.layout, &self.grids, &ids, &b.id, &at, None, self.now()))
        } else {
            model::resize_span(&self.layout, &self.grids, &b.id, to.cols(), to.rows())
        };
        if let Some(l) = next {
            self.commit(l, None, &[]);
            self.sound(Sound::Drop);
        }
        self.select(ids.into());
    }

    // ------------------------------------------------------------ dragging icons over a fence

    /// What letting go over a fence would do: its title bar takes icons at the end, its body makes room.
    /// `was` = the fence the pointer was over before, with its free slot.
    pub fn over_fence(&mut self, id: &str, x: f64, y: f64, was: Option<(String, usize)>) -> Option<Target> {
        let f = self.layout.folders.get(id)?.clone();
        let ids = self.drag.as_ref()?.ids.clone();
        if ids.iter().any(|i| model::is_folder_id(i) && model::is_inside(&self.layout, id, i)) {
            return None;
        }
        let into = Target::Into(id.to_string());
        if !model::accepts_drops(Some(&f)) {
            // a live group moves the files into its folder; a "most used" one takes nothing
            self.dwell(format!("fence:{id}"));
            return (f.kind == Some(GroupKind::Live) && self.real_files()).then_some(into);
        }
        let v = self.fence_view(id)?;
        let g = grid::grid_at(&self.grids, x, y)?;
        let hit = blocks::fence_hit(&v.geo, x - g.left, y - g.top, v.scroll);
        if hit.part == FencePart::Title || v.hidden {
            self.dwell(format!("fence:{id}"));
            return Some(into);
        }
        if y < v.body.y + 18.0 {
            self.fence_scroll(id, -8.0);
        } else if y > v.b.y + v.b.h - 18.0 {
            self.fence_scroll(id, 8.0);
        }
        let kids = self.fence_entries(id);
        let at = blocks::slot_at(hit.bx, hit.by, v.geo.cols, v.geo.cell_w, v.geo.cell_h, kids.len());
        // coming in from elsewhere the free slot is at the end: an icon can still be dropped on another one
        let mut gap = was.filter(|w| w.0 == id).map_or(kids.len(), |w| w.1.min(kids.len()));
        if at.slot != gap {
            let child = if at.slot < gap { kids.get(at.slot) } else { kids.get(at.slot - 1) };
            if let Some(child) = child.cloned() {
                let (cw, ch) = (v.geo.cell_w, v.geo.cell_h);
                let icon = RectF::new(at.col as f64 * cw + (cw - v.icon) / 2.0, at.row as f64 * ch + ICON_TOP, v.icon, v.icon);
                if icon.inset(-v.icon * 0.2).contains(hit.bx, hit.by) {
                    self.keep_fence_gap(id, gap);
                    return self.icon_target(&child, false);
                }
            }
            if self.dwell(format!("fslot:{id}:{}", at.slot)) > 90 {
                gap = at.slot;
            }
        } else {
            self.dwell(format!("fslot:{id}:{}", at.slot));
        }
        self.keep_fence_gap(id, gap);
        Some(Target::Reorder { folder: id.to_string(), index: gap })
    }

    // ------------------------------------------------------------ names

    /// Where the name of a fence or the text of a heading is edited: box, font size, weight, centred.
    pub fn block_edit_box(&self, id: &str) -> Option<(RectF, (f64, u32), bool)> {
        if is_heading_id(id) {
            let (h, b) = (self.layout.headings.get(id)?, self.heading_box(id)?);
            let centred = h.align == HeadingAlign::Center;
            let px = if h.style == HeadingStyle::Title { (self.heading_size(id) * 0.8).max(13.0) } else { 13.0 };
            let tall = px * 1.4 + 6.0;
            let y = if h.style == HeadingStyle::Title { b.y + b.h - 14.0 - tall } else { b.y + (b.h - tall) / 2.0 };
            return Some((RectF::new(b.x + 10.0, y, b.w - 20.0, tall), (px, 600), centred));
        }
        let v = self.fence_view(id)?;
        Some((RectF::new(v.b.x + 27.0, v.b.y + 3.0, (v.b.w - 56.0).max(60.0), BUTTON), (12.5, 600), false))
    }

    fn heading_size(&self, id: &str) -> f64 {
        let icon = self.layout.placements.get(id).and_then(|pl| self.grids.get(&pl.m)).map_or(48.0, |g| g.icon_size);
        (icon * 0.42).clamp(15.0, 28.0).round()
    }

    /// Badge that dissolves a fence or removes a heading while the icons are edited (top left of its box).
    pub fn block_badge(&self, id: &str) -> Option<(f64, f64)> {
        if is_heading_id(id) {
            let b = self.heading_box(id)?;
            return Some((b.x - 4.0, b.y + b.h / 2.0 - 10.0));
        }
        let v = self.fence_view(id)?;
        Some((v.cell.0 + FENCE_INSET - 8.0, v.cell.1 + FENCE_INSET - 8.0))
    }

    // ------------------------------------------------------------ drawing

    /// A fence or heading of a page, moved by `dx` CSS px.
    pub fn draw_block(&mut self, c: &mut Canvas, id: &str, dx: f64, fade: f64) {
        let held = self.block.as_ref().is_some_and(|b| b.id == id && b.started && b.mode == Mode::Move);
        let opacity = fade * if held { 0.45 } else { 1.0 };
        let rest = match is_heading_id(id) {
            true => self.heading_box(id).map(|b| (b.x, b.y)),
            false => self.fence_view(id).map(|v| v.cell),
        };
        let Some(rest) = rest else { return };
        // it springs to its cells like an icon
        let now = self.corner_of(id).unwrap_or(rest);
        let (dx, dy) = (now.0 - rest.0 + dx, now.1 - rest.1);
        let (k, whole) = (self.look.k, c.clip());
        let reach = {
            let pl = self.block_placement(id).cloned();
            let Some((pl, g)) = pl.and_then(|pl| Some((pl.clone(), self.grids.get(&pl.m)?.clone()))) else { return };
            let r = self.look.rect(rest.0 + dx, rest.1 + dy, g.cell_w * pl.cols() as f64, g.cell_h * pl.rows() as f64);
            r.bounds().grow((self.block_margin(id) * k) as i32)
        };
        let area = reach.intersect(whole);
        if area.is_empty() || opacity <= 0.004 {
            return;
        }
        if opacity > 0.996 {
            c.set_clip(area);
            self.paint_block(c, id, dx, dy);
            c.set_clip(whole);
            return;
        }
        // see-through as one picture
        let Some(mut layer) = Canvas::new(self.w, self.h) else { return };
        layer.set_clip(area);
        layer.clear(0);
        self.paint_block(&mut layer, id, dx, dy);
        let b = layer.cut(area);
        c.blit(&b, area.l, area.t, (opacity * 255.0 + 0.5) as u32);
    }

    fn paint_block(&mut self, c: &mut Canvas, id: &str, dx: f64, dy: f64) {
        if is_heading_id(id) {
            self.paint_heading(c, id, dx, dy);
        } else if let Some(v) = self.fence_view(id) {
            self.paint_fence(c, id, v.moved(dx, dy));
        }
        if let Some((x, y)) = self.block_badge(id) {
            self.draw_badge_at(c, id, x + dx, y + dy, 1.0);
        }
    }

    fn hovered_part(&self, id: &str) -> Option<Part> {
        self.part.as_ref().filter(|p| p.0 == id && !self.dragging()).map(|p| p.1)
    }

    /// Text with the shadow fences and headings have.
    fn lettering(&self, c: &mut Canvas, m: &Mask, x: i32, y: i32, color: Rgba, wide: bool) {
        let k = self.look.k;
        let layers: &[(f64, f64, f64)] = if wide { &[(1.0, 3.0, 0.6), (0.0, 8.0, 0.35)] } else { &[(1.0, 3.0, 0.6)] };
        for (dy, blur, a) in layers.iter().rev() {
            let pad = ((blur + 2.0) * k) as i32;
            let shade = Rgba::new(0, 0, 0, a * color.a);
            let s = text::shadow(m, pad, blur / 2.0 * k, scene::px(Rgba { a: 1.0, ..shade }));
            c.mask(&s, x - pad, y - pad + (dy * k).round() as i32, scene::px(shade));
        }
        c.text(m, x, y, scene::px(color));
    }

    fn paint_fence(&mut self, c: &mut Canvas, id: &str, v: FenceView) {
        let Some(f) = self.layout.folders.get(id).cloned() else { return };
        let k = self.look.k;
        let dev = |r: RectF| self.look.rect(r.x, r.y, r.w, r.h);
        let (r, line) = (dev(v.b), k.round().max(1.0));
        let look = f.look.as_ref();
        let s = &self.settings;
        let opacity = look.and_then(|l| l.opacity).unwrap_or(s.transparency.folder_tile);
        let blur = look.and_then(|l| l.blur).unwrap_or(s.transparency.folder_tile_blur);
        let radius = (look.and_then(|l| l.radius).unwrap_or(s.folders.radius) * v.icon * 0.6).clamp(4.0, 18.0) * k;
        let color = f.color.clone().or_else(|| s.folders.default_color.clone());
        let tint = color.clone().unwrap_or_else(|| self.accent().to_string());
        let parts = group_box_parts(&resolve_group_box(&s.group_box, look), &tint, self.look.theme.dark);
        let visible = opacity > 0.005;

        for s in group_box_shadows(&parts, &[]).iter().filter(|s| !s.inset) {
            c.box_shadow(r, radius, s.y * k, s.blur * k, scene::px(s.color));
        }
        if visible && blur > 0.0 {
            self.frost(c, r, radius, blur, 1.4);
        }
        // dark glass, or the group's own colour
        let fill = color.as_deref().map_or(Rgba::new(18, 18, 22, opacity), |h| super::settings::rgba(h, opacity));
        c.fill_round(r, radius, Fill::Solid(scene::px(fill)));
        if let Some(s) = parts.gradient {
            c.fill_round(r, radius, Fill::Fade(scene::px(s.top), s.end));
        }
        match parts.border {
            Some(b) => c.ring(r, radius, b.width * k, scene::px(b.color)),
            None => c.ring(r, radius, line, rgba(255, 255, 255, if visible { 0.14 } else { 0.08 })),
        }
        if let Some(s) = parts.glow {
            c.inner_glow(r, radius, s.blur * k, scene::px(s.color));
        }

        let whole = c.clip();
        c.set_clip(r.bounds().intersect(whole));
        self.paint_title_bar(c, id, &f.name, &v);
        if !v.collapsed {
            c.set_clip(dev(v.body).bounds().intersect(r.bounds()).intersect(whole));
            self.paint_fence_body(c, id, &v);
            if self.hovered_part(id).is_some() || self.selection().iter().any(|i| i == id) {
                self.paint_resize_mark(c, r);
            }
        }
        c.set_clip(whole);

        // outline: taking a drop, or selected
        let into = self.held_over().is_some_and(|t| matches!(t, Target::Into(f) | Target::Reorder { folder: f, .. } if f == id));
        let around = |d: f64| (r.inset(-d * k), radius + d * k);
        if into && self.panel.is_none() {
            let (o, rad) = around(5.0);
            c.ring(o, rad, 5.0 * k, scene::px(self.look.theme.accent_soft));
            let (o, rad) = around(3.0);
            c.ring(o, rad, 2.0 * k, rgba(255, 255, 255, 0.85));
        } else if self.selection().iter().any(|i| i == id) {
            let (o, rad) = around(3.0);
            c.ring(o, rad, 2.0 * k, scene::px(self.look.theme.accent.fade(0.75)));
        }
    }

    fn paint_title_bar(&self, c: &mut Canvas, id: &str, name: &str, v: &FenceView) {
        let k = self.look.k;
        let part = self.hovered_part(id);
        let button = |c: &mut Canvas, x: f64, g: Glyph, size: f64, on: bool, dim: f64| {
            let r = self.look.rect(x, v.b.y + 1.0 + (FENCE_TITLE - BUTTON) / 2.0, BUTTON, BUTTON);
            if on {
                c.fill_round(r, 6.0 * k, Fill::Solid(rgba(255, 255, 255, 0.16)));
            }
            let m = glyph(g, size * k, 1.8);
            let at = |from: f64, room: f64, n: i32| (from + (room - n as f64) / 2.0).round() as i32;
            c.mask(&m, at(r.x, r.w, m.w), at(r.y, r.h, m.h), rgba(255, 255, 255, if on { 1.0 } else { dim }));
        };
        let chevron = if v.collapsed { Glyph::ChevronRight } else { Glyph::ChevronDown };
        button(c, v.b.x + 3.0, chevron, 14.0, part == Some(Part::Fold), 0.6);
        if part.is_some() || self.selection().iter().any(|i| i == id) {
            button(c, v.b.x + v.b.w - 5.0 - BUTTON, Glyph::Sliders, 13.0, part == Some(Part::Edit), 0.7);
        }
        let middle = |h: i32| ((v.b.y + 1.0 + FENCE_TITLE / 2.0) * k - h as f64 / 2.0).round() as i32;
        let mut right = v.b.x + v.b.w - 9.0 - BUTTON;
        let count = self.fence_entries(id).len();
        if v.collapsed && count > 0 {
            let m = text::render(&count.to_string(), &Font::new(UI_FONT, 11.0 * k, 600, 16.0 * k), 80.0 * k, 1, Align::Center);
            let w = m.w as f64 + 12.0 * k;
            let pill = RectF::new(right * k - w, (v.b.y + 1.0 + FENCE_TITLE / 2.0 - 8.0) * k, w, 16.0 * k);
            c.fill_round(pill, pill.h / 2.0, Fill::Solid(rgba(255, 255, 255, 0.18)));
            c.text(&m, (pill.x + 6.0 * k).round() as i32, middle(m.h), 0xffff_ffff);
            right -= w / k + 4.0;
        }
        let x = v.b.x + 3.0 + BUTTON + 4.0;
        let m = text::render(name, &Font::new(UI_FONT, 12.5 * k, 600, 17.0 * k), ((right - x) * k).max(1.0), 1, Align::Left);
        self.lettering(c, &m, (x * k - text::SIDE).round() as i32, middle(m.h), WHITE, false);
        if !v.collapsed {
            let y = v.b.y + FENCE_TITLE;
            c.fill_round(self.look.rect(v.b.x + 1.0, y, v.b.w - 2.0, 1.0), 0.0, Fill::Solid(rgba(255, 255, 255, 0.1)));
        }
    }

    fn paint_fence_body(&mut self, c: &mut Canvas, id: &str, v: &FenceView) {
        let k = self.look.k;
        let (cx, cy) = ((v.body.x + v.body.w / 2.0) * k, (v.body.y + v.body.h / 2.0) * k);
        let words = |c: &mut Canvas, s: &str, y: f64, a: f64| {
            let m = text::render(s, &Font::new(UI_FONT, 12.0 * k, 400, 16.0 * k), (v.body.w - 16.0).max(1.0) * k, 3, Align::Center);
            c.text(&m, (cx - m.w as f64 / 2.0).round() as i32, (y - m.h as f64 / 2.0).round() as i32, rgba(255, 255, 255, a));
        };
        if v.hidden {
            let m = glyph(Glyph::Lock, 18.0 * k, 1.8);
            c.mask(&m, (cx - m.w as f64 / 2.0).round() as i32, (cy - 20.0 * k).round() as i32, rgba(255, 255, 255, 0.75));
            return words(c, t("Locked", "Kilitli", "已锁定"), cy + 10.0 * k, 0.75);
        }
        let entries = self.fence_entries(id);
        let gap = self.fence_gap(id);
        if entries.is_empty() && gap.is_none() {
            let said = match self.layout.folders.get(id).map(|f| f.kind) {
                Some(Some(GroupKind::Live | GroupKind::Frequent)) => self.empty_text(&self.content(id)),
                _ => t("Drag icons here", "Simgeleri buraya sürükle", "把图标拖到这里"),
            };
            return words(c, said, cy, 0.6);
        }
        let mut list = Vec::with_capacity(entries.len());
        for (i, child) in entries.into_iter().enumerate() {
            // (from the cells' corner) where it is on its way, else its slot
            let (x, y) = self.corner_of(&child).filter(|_| self.placed_at(&child, id)).unwrap_or_else(|| v.slot(if gap.is_some_and(|g| i >= g) { i + 1 } else { i }));
            let (x, y) = (v.cell.0 + x, v.cell.1 + y - v.scroll);
            if y + v.geo.cell_h < v.body.y - 8.0 || y > v.body.y + v.body.h + 8.0 {
                continue;
            }
            self.prepare_label(&child, v.geo.cell_w);
            self.prepare_size(&child, v.geo.cell_w);
            self.want_pictures(&child, v.icon);
            let p = self.pose(&child);
            list.push((p.selected as u8 * 2 + !p.is_plain() as u8, child, x, y));
        }
        list.sort_by_key(|e| e.0);
        for (_, child, x, y) in &list {
            self.draw_tile(c, child, (*x, *y, v.geo.cell_w, v.geo.cell_h), v.icon, 1.0);
        }
        if v.max_scroll > 0.0 {
            let track = v.body.h - 8.0;
            let (share, at) = (v.body.h / v.content, v.scroll / v.max_scroll);
            let bar = RectF::new((v.body.x + v.body.w - 7.0) * k, (v.body.y + 2.0 + track * (1.0 - share) * at) * k, 3.0 * k, track * share * k);
            c.fill_round(bar, 1.5 * k, Fill::Solid(rgba(255, 255, 255, 0.3)));
        }
    }

    /// Two slanted lines in the corner that resizes a fence.
    fn paint_resize_mark(&self, c: &mut Canvas, r: RectF) {
        let k = self.look.k;
        let side = 16.0 * k;
        let n = side.ceil() as i32;
        // the gradient's stripes, 50–58 % and 70–78 % of the way to the corner
        let share = |x: i32, y: i32| (x as f64 + y as f64 + 1.0) / (2.0 * side);
        let soft = 0.7 / (2.0 * side);
        let stripe = |t: f64, a: f64, b: f64| ((t - a) / soft + 0.5).clamp(0.0, 1.0).min(((b - t) / soft + 0.5).clamp(0.0, 1.0));
        let a = (0..n * n).map(|i| {
            let t = share(i % n, i / n);
            (stripe(t, 0.5, 0.58).max(stripe(t, 0.7, 0.78)) * 255.0) as u8
        });
        let m = Mask { w: n, h: n, a: a.collect() };
        c.mask(&m, (r.x + r.w) as i32 - n, (r.y + r.h) as i32 - n, rgba(255, 255, 255, 0.55));
    }

    fn paint_heading(&mut self, c: &mut Canvas, id: &str, dx: f64, dy: f64) {
        let (Some(h), Some(b)) = (self.layout.headings.get(id).cloned(), self.heading_box(id)) else { return };
        let b = RectF { x: b.x + dx, y: b.y + dy, ..b };
        let k = self.look.k;
        let (part, selected) = (self.hovered_part(id), self.selection().iter().any(|i| i == id));
        let plate = self.look.rect(b.x + 3.0, b.y + 4.0, b.w - 6.0, b.h - 8.0);
        if selected {
            c.fill_round(plate, 9.0 * k, Fill::Solid(scene::px(self.look.theme.accent_softer)));
            c.ring(plate, 9.0 * k, k.round().max(1.0), scene::px(self.look.theme.accent.fade(0.55)));
        } else if part.is_some() {
            c.fill_round(plate, 9.0 * k, Fill::Solid(rgba(255, 255, 255, 0.07)));
            c.ring(plate, 9.0 * k, k.round().max(1.0), rgba(255, 255, 255, 0.1));
        }
        let centred = h.align == HeadingAlign::Center;
        let (left, room) = (b.x + 12.0, b.w - 24.0);
        if h.style == HeadingStyle::Title {
            let px = self.heading_size(id);
            let font = Font::new(UI_FONT, px * k, 600, px * 1.2 * k).spaced(-0.01 * px * k);
            let said = if h.text.is_empty() { t("Heading", "Başlık", "标题") } else { &h.text };
            let m = text::render(said, &font, room * k, 1, if centred { Align::Center } else { Align::Left });
            let low = b.y + b.h - 14.0; // under the line
            let y = ((low - 2.0 - 4.0) * k).round() as i32 - m.h;
            let x = if centred { (left + room / 2.0) * k - m.w as f64 / 2.0 } else { left * k - text::SIDE };
            self.lettering(c, &m, x.round() as i32, y, WHITE.fade(if h.text.is_empty() { 0.4 } else { 1.0 }), true);
            if h.underline == Some(true) {
                let line = self.look.rect(left, low - 2.0, room, 2.0);
                c.box_shadow(line, 0.0, k, 2.0 * k, rgba(0, 0, 0, 0.5));
                c.fill_round(line, 0.0, Fill::Solid(rgba(255, 255, 255, 0.7)));
            }
        } else {
            let cy = b.y + b.h / 2.0;
            let line = |c: &mut Canvas, x: f64, w: f64| {
                if w > 0.0 {
                    let r = self.look.rect(x, cy - 1.0, w, 2.0);
                    c.box_shadow(r, k, k, 2.0 * k, rgba(0, 0, 0, 0.45));
                    c.fill_round(r, k, Fill::Solid(rgba(255, 255, 255, 0.6)));
                }
            };
            if h.text.is_empty() {
                line(c, left, room);
            } else {
                let upper = if self.settings.language == Language::Tr { h.text.replace('i', "İ").to_uppercase() } else { h.text.to_uppercase() };
                let m = text::render(&upper, &Font::new(UI_FONT, 12.0 * k, 600, 16.0 * k).spaced(0.04 * 12.0 * k), room * 0.7 * k, 1, Align::Left);
                let w = (m.w as f64 - 2.0 * text::SIDE) / k;
                let x = if centred { left + (room - w) / 2.0 } else { left };
                if centred {
                    line(c, left, x - 10.0 - left);
                }
                self.lettering(c, &m, (x * k - text::SIDE).round() as i32, (cy * k - m.h as f64 / 2.0).round() as i32, WHITE, false);
                line(c, x + w + 10.0, left + room - x - w - 10.0);
            }
        }
        if !self.settings.behavior.lock_layout && (part.is_some() || selected) {
            let r = RectF::new((b.x + b.w - 11.0) * k, (b.y + b.h * 0.25) * k, 8.0 * k, b.h * 0.5 * k);
            c.fill_round(r, 4.0 * k, Fill::Solid(rgba(255, 255, 255, 0.45)));
        }
    }

    /// Where a moved block will land, and the cells folded fences keep for themselves.
    pub fn draw_outlines(&self, c: &mut Canvas, g: &GridInfo) {
        let k = self.look.k;
        let page = self.page(&g.monitor_id);
        let cells = |pl: &Placement, grow: f64| {
            let (x, y) = grid::cell_xy(g, pl.c, pl.r);
            let i = FENCE_INSET - grow;
            self.look.rect(g.left + x + i, g.top + y + i, g.cell_w * pl.cols() as f64 - 2.0 * i, g.cell_h * pl.rows() as f64 - 2.0 * i)
        };
        if self.dragging() || self.moving_block() {
            for id in self.fences_on(&g.monitor_id, page) {
                let folded = self.layout.folders.get(&id).and_then(|f| f.collapsed) == Some(true);
                if let Some(pl) = self.layout.placements.get(&id).filter(|_| folded) {
                    let r = cells(pl, 0.0);
                    c.mask(&dashes(r, 10.0 * k, 1.5 * k), r.x as i32, r.y as i32, rgba(255, 255, 255, 0.35));
                }
            }
        }
        let Some(b) = self.block.as_ref().filter(|b| b.started && b.mode == Mode::Move) else { return };
        if let Some(pl) = b.to.as_ref().filter(|pl| pl.m == g.monitor_id && pl.p == page) {
            let r = cells(pl, 1.0);
            let a = self.look.theme.accent;
            // 85 % accent, the rest white
            let mix = |v: u8| (v as f64 * 0.85 + 255.0 * 0.15) as u8;
            c.fill_round(r, 12.0 * k, Fill::Solid(scene::px(self.look.theme.accent_softer)));
            c.mask(&dashes(r, 12.0 * k, 2.0 * k), r.x as i32, r.y as i32, rgba(mix(a.r), mix(a.g), mix(a.b), 1.0));
        }
    }
}
