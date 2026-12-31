//! Dragging icons on the desktop and in an open group (src/desktop/dnd.ts): what the pointer is over
//! decides what letting go would do, and staying there can open a group, turn the page or make room.

use super::anim::{Curve, Motion};
use super::desk::{Desk, Do};
use super::grid::{self, cell_key};
use super::input::DropKind;
use super::paint::{rgba, Bitmap, Canvas, Edge, Fill, Place, RectF};
use super::scene::{self, ICON_TOP};
use super::settings::Spring;
use super::sound::Sound;
use super::text::{self, Align, Font};
use super::types::*;
use super::{blocks, kinds, model};
use super::bars::PanelPart;

/// The Recycle Bin's item id.
pub const RECYCLE_BIN: &str = "::{645ff040-5081-101b-9f08-00aa002f954e}";

#[derive(Clone, PartialEq, Debug)]
pub enum Target {
    /// `displaced` makes room by moving to another cell
    Cell { at: Placement, displaced: Option<(String, Placement)> },
    Merge(String),
    Into(String),
    /// slot among the group's entries that aren't dragged
    Reorder { folder: String, index: usize },
    /// a real folder (or a shortcut to one): its id and directory
    Real { id: String, dir: String },
    Recycle(String),
    App { id: String, exe: String },
}

impl Target {
    /// The entry that shows it would take the drop.
    pub fn entry(&self) -> Option<&str> {
        match self {
            Target::Merge(id) | Target::Into(id) | Target::Recycle(id) | Target::Real { id, .. } | Target::App { id, .. } => Some(id),
            _ => None,
        }
    }
}

pub struct Drag {
    /// the one that was pressed first
    pub ids: Vec<String>,
    target: Option<Target>,
    /// what the pointer is over, and since when
    hover: String,
    since: i64,
    edge: i32,
    edge_since: i64,
    /// outside the open group since
    outside: i64,
    /// the pointer has been in the open group
    entered: bool,
    opened_at: i64,
    gap: Option<usize>,
    /// the fence the pointer is over and the free slot in it
    fence: Option<(String, usize)>,
    foreign_check: i64,
    pub shift: bool,
    /// the pointer (desktop CSS px), and where on the pressed cell it took hold
    at: (f64, f64),
    grab: (f64, f64),
    /// how large the icon under the pointer is, and its picture (with the name or without)
    size: Motion,
    picture: Option<(bool, Bitmap)>,
}

/// What staying over a group does.
enum Stay {
    Open,
    Enter,
    /// it is a tab: turn to it
    Tab(String),
}

/// CSS px around the dragged icon's cell, for its shadow and the cards behind it.
const GHOST_PAD: f64 = 40.0;

impl Drag {
    pub fn target(&self) -> Option<&Target> {
        self.target.as_ref()
    }

    /// Something takes the icon in: it gets smaller, and its name makes room for what the target says.
    fn merging(&self) -> bool {
        matches!(self.target, Some(Target::Merge(_) | Target::Into(_) | Target::App { .. }))
    }
}

impl Desk {
    pub fn dragging(&self) -> bool {
        self.drag.is_some()
    }

    pub fn dragged(&self, id: &str) -> bool {
        self.drag.as_ref().is_some_and(|d| d.ids.iter().any(|i| i == id))
    }

    /// The free slot shown in the open group.
    pub fn panel_gap(&self) -> Option<usize> {
        match self.drag.as_ref()?.target.as_ref()? {
            Target::Reorder { folder, index } if self.panel.is_some() && *folder == self.panel_content().grid => Some(*index),
            _ => None,
        }
    }

    /// Where a displaced entry is shown while something is held over its cell.
    pub fn displaced(&self, id: &str) -> Option<&Placement> {
        match self.drag.as_ref()?.target.as_ref()? {
            Target::Cell { displaced: Some((who, to)), .. } if who == id => Some(to),
            _ => None,
        }
    }

    /// The pressed entry first, then the rest of the selection in reading order.
    fn drag_set(&self, primary: &str) -> Vec<String> {
        if self.selection().len() < 2 || !self.selection().iter().any(|i| i == primary) {
            return vec![primary.to_string()];
        }
        let mut rest: Vec<String> = self.selection().iter().filter(|i| *i != primary && !blocks::is_block(&self.layout, i)).cloned().collect();
        match self.panel_folder().and_then(|f| self.layout.folders.get(f)) {
            Some(f) => rest.sort_by_key(|i| f.children.iter().position(|c| c == i)),
            None => rest.sort_by_key(|i| self.layout.placements.get(i).map(|p| (p.p, p.c, p.r))),
        }
        rest.insert(0, primary.to_string());
        rest
    }

    /// Pressed at `from`, the pointer is at `at` now (desktop CSS px).
    pub fn start_drag(&mut self, primary: &str, from_panel: bool, from: (f64, f64), at: (f64, f64)) {
        if self.settings.behavior.lock_layout {
            self.toast("The layout is locked", "Düzen kilitli", "布局已锁定");
            self.sound(Sound::Error);
            return;
        }
        let ids = self.drag_set(primary);
        let now = self.now();
        self.wake();
        let corner = self.corner_of(primary).zip(self.place_of(primary)).map(|((x, y), (place, ..))| {
            let (px, py) = self.place_corner(place);
            (x + px, y + py)
        });
        let grab = corner.map_or((24.0, 24.0), |(x, y)| (from.0 - x, from.1 - y));
        // an icon of a fan goes wherever it is dropped: the fan is in the way
        let from_panel = from_panel && self.fan().is_none();
        if !from_panel && self.panel.is_some() {
            self.close_panel();
        }
        let gap_in = |list: &[String]| {
            let at = list.iter().position(|c| c == primary)?;
            Some(list[..at].iter().filter(|c| !ids.contains(c)).count())
        };
        let content = self.panel_content();
        let gap = if from_panel { gap_in(&content.entries) } else { None };
        // its own place in the fence, until the pointer goes elsewhere
        let fence = blocks::fence_of(&self.layout, primary).filter(|_| !from_panel).map(str::to_string);
        let fence = fence.and_then(|f| gap_in(&self.layout.folders.get(&f)?.children).map(|gap| (f, gap)));
        let target = match (gap, &fence) {
            (Some(index), _) => Some(Target::Reorder { folder: content.grid, index }),
            (None, Some((folder, index))) => Some(Target::Reorder { folder: folder.clone(), index: *index }),
            _ => None,
        };
        self.select(ids.clone());
        self.drag = Some(Drag {
            ids,
            target,
            hover: String::new(),
            since: now,
            edge: 0,
            edge_since: now,
            outside: 0,
            entered: from_panel,
            opened_at: now,
            gap,
            fence,
            foreign_check: now,
            shift: false,
            at,
            grab,
            size: Motion::rest(1.0),
            picture: None,
        });
        self.grow_ghost();
        self.touch_drag();
        self.todo.push(Do::DragStarted);
    }

    /// Repaints what a drag changes: the dragged cells, the target, the open group.
    fn touch_drag(&mut self) {
        let Some(d) = &self.drag else { return };
        let mut ids = d.ids.clone();
        ids.extend(d.target.as_ref().and_then(Target::entry).map(str::to_string));
        if let Some(Target::Reorder { folder, .. }) = &d.target {
            ids.push(folder.clone()); // a fence that makes room
        }
        let displaced = match &d.target {
            Some(Target::Cell { displaced: Some((id, to)), .. }) => Some((id.clone(), to.clone())),
            _ => None,
        };
        for id in ids {
            self.touch_id(&id);
        }
        if let Some((id, to)) = displaced {
            self.touch_id(&id);
            self.touch_cell(&to);
        }
        if self.panel.is_some() {
            self.todo.push(Do::PanelChanged);
        }
    }

    fn set_target(&mut self, t: Option<Target>) {
        if self.drag.as_ref().is_none_or(|d| d.target == t) {
            return;
        }
        self.touch_drag();
        if let Some(d) = &mut self.drag {
            d.target = t;
        }
        self.touch_drag();
        self.grow_ghost();
    }

    /// The pointer moved.
    pub fn drag_to(&mut self, x: f64, y: f64) {
        if let Some(d) = &mut self.drag {
            d.at = (x, y);
        }
    }

    // ------------------------------------------------------------ the icon under the pointer

    fn grow_ghost(&mut self) {
        self.wake();
        let (now, calm) = (self.fx.now, self.motion().reduce_motion);
        let Some(d) = &mut self.drag else { return };
        let curve = if calm { Curve::Jump } else { Curve::Spring(Spring { duration: 0.3, bounce: 0.3 }) };
        if d.size.go(if d.merging() { 0.86 } else { 1.06 }, curve, now) {
            self.todo.push(Do::GhostChanged);
        }
    }

    pub fn ghost_moving(&self) -> bool {
        self.drag.as_ref().is_some_and(|d| !d.size.done(self.fx.now))
    }

    pub fn tick_ghost(&mut self) {
        if self.drag.as_ref().is_some_and(|d| d.size.fresh(self.fx.now)) {
            self.todo.push(Do::GhostChanged);
        }
    }

    /// The dragged icon as it looks now, and from the picture's corner to the pointer (device px).
    pub fn ghost_frame(&mut self) -> Option<(Canvas, (i32, i32))> {
        let k = self.look.k;
        let g = grid::primary_grid(&self.grids)?.clone();
        let (named, scale) = self.drag.as_ref().map(|d| (!d.merging(), d.size.at(self.fx.now)))?;
        let old = self.drag.as_mut()?.picture.take().filter(|p| p.0 == named);
        let picture = match old {
            Some(p) => p.1,
            None => self.ghost_picture(&g, named)?,
        };
        let mut c = Canvas::new(picture.w, picture.h)?;
        c.clear(0);
        let label = if named && self.look.labels { 4.0 + self.settings.labels.size * 1.28 } else { 0.0 };
        // it grows about the middle of the icon and its name
        let middle = ((GHOST_PAD + g.cell_w / 2.0) * k, (GHOST_PAD + (ICON_TOP + g.icon_size + label) / 2.0) * k);
        c.warp(&picture, &Place::flat(middle, middle, scale, 0.0), 255, Edge::Clear);
        let d = self.drag.as_mut()?;
        d.picture = Some((named, picture));
        let grip = |v: f64| ((GHOST_PAD + v) * k).round() as i32;
        Some((c, (grip(d.grab.0), grip(d.grab.1))))
    }

    fn ghost_picture(&mut self, g: &grid::GridInfo, named: bool) -> Option<Bitmap> {
        let (k, size) = (self.look.k, g.icon_size);
        let ids = self.drag.as_ref()?.ids.clone();
        let px = |v: f64| (v * k).round() as i32;
        let mut c = Canvas::new(px(g.cell_w + 2.0 * GHOST_PAD), px(g.cell_h + 20.0 + 2.0 * GHOST_PAD))?;
        c.clear(0);
        let (x, y) = (GHOST_PAD + (g.cell_w - size) / 2.0, GHOST_PAD + ICON_TOP);
        let centre = ((x + size / 2.0) * k, (y + size / 2.0) * k);
        const PAD: f64 = 14.0;
        let single = |d: &mut Desk, id: &str| -> Option<Bitmap> {
            d.want_pictures(id, size);
            let mut one = Canvas::new(px(size + 2.0 * PAD), px(size + 2.0 * PAD))?;
            one.clear(0);
            d.draw_icon(&mut one, id, PAD, PAD, size);
            Some(one.picture())
        };
        // two more of them lie behind it
        for (i, id) in ids.iter().skip(1).take(2).enumerate() {
            let (b, n) = (single(self, id)?, i as f64 + 1.0);
            let to = (centre.0 + 5.0 * n * k, centre.1 + 4.0 * n * k);
            c.warp(&b, &Place::flat((b.w as f64 / 2.0, b.h as f64 / 2.0), to, 1.0, 4.0 * n), 178, Edge::Clear);
        }
        let b = single(self, &ids[0])?;
        let shadow = b.silhouette(px(24.0), 9.0 * k);
        let (sx, sy) = ((centre.0 - shadow.w as f64 / 2.0).round() as i32, (centre.1 + 10.0 * k - shadow.h as f64 / 2.0).round() as i32);
        c.mask(&shadow, sx, sy, rgba(0, 0, 0, 0.35));
        c.blit(&b, (centre.0 - b.w as f64 / 2.0).round() as i32, (centre.1 - b.h as f64 / 2.0).round() as i32, 255);
        if ids.len() > 1 {
            let n = text::render(&ids.len().to_string(), &Font::new("Segoe UI Variable Text", 12.0 * k, 700, 16.0 * k), 60.0 * k, 1, Align::Center);
            let w = (n.w as f64 + 12.0 * k).max(22.0 * k);
            let r = RectF::new((x + size - 6.0) * k - w, (y - 6.0) * k, w, 22.0 * k);
            c.box_shadow(r, 11.0 * k, 2.0 * k, 8.0 * k, rgba(0, 0, 0, 0.35));
            c.fill_round(r, 11.0 * k, Fill::Solid(scene::px(self.look.theme.accent)));
            c.text(&n, (r.x + (w - n.w as f64) / 2.0).round() as i32, (r.y + (r.h - n.h as f64) / 2.0).round() as i32, 0xffff_ffff);
        }
        if named && self.look.labels {
            let l = self.look.label(self.name_of(&ids[0]), &self.look.font, g.cell_w - 16.0, 2, Align::Center);
            self.look.draw_label(&mut c, &l, GHOST_PAD + g.cell_w / 2.0, y + size + 5.0, 0.95);
        }
        Some(c.picture())
    }

    /// How long (ms) the pointer has been over the same thing.
    pub fn dwell(&mut self, key: String) -> i64 {
        let now = self.now();
        let Some(d) = &mut self.drag else { return 0 };
        if d.hover != key {
            d.hover = key;
            d.since = now;
        }
        now - d.since
    }

    pub fn real_files(&self) -> bool {
        self.drag.as_ref().is_some_and(|d| d.ids.iter().all(|i| self.item(i).is_some_and(|i| i.kind != "system")))
    }

    fn can_merge(&self, with: &str) -> bool {
        let Some(d) = &self.drag else { return false };
        d.ids.iter().all(|id| {
            let parent = || self.layout.folders.values().find(|f| f.children.iter().any(|c| c == with));
            // a group can't end up inside itself
            let into_self = model::is_folder_id(id) && !model::is_folder_id(with) && parent().is_some_and(|p| model::is_inside(&self.layout, &p.id, id));
            id != with && !into_self
        })
    }

    /// Called on every move and a few times a second while nothing moves.
    pub fn drag_tick(&mut self, x: f64, y: f64) {
        let now = self.now();
        self.drag_to(x, y);
        let Some(d) = &mut self.drag else { return };
        if now - d.foreign_check > 140 {
            d.foreign_check = now;
            if self.real_files() {
                self.todo.push(Do::CheckForeign);
            }
        }
        if self.panel.is_some() {
            self.over_panel(x, y, now);
        } else {
            self.over_desktop(x, y, now);
        }
    }

    fn over_panel(&mut self, x: f64, y: f64, now: i64) {
        let (Some(g), Some(folder)) = (self.panel_geometry(), self.panel_folder().map(str::to_string)) else { return };
        if !g.card.contains(x, y) {
            let Some(d) = &mut self.drag else { return };
            // a group that just sprang open: until the pointer reaches it, letting go drops into it
            if !d.entered && now - d.opened_at < 2500 {
                d.outside = 0;
                self.set_target(Some(Target::Into(folder)));
                return;
            }
            if d.outside == 0 {
                d.outside = now;
            }
            let leave = now - d.outside > 420;
            if leave {
                d.outside = now;
                d.gap = None;
            }
            self.set_target(None);
            if leave {
                self.panel_back();
            }
            return;
        }
        let scroll = self.panel.as_ref().map_or(0.0, |p| p.scroll);
        if let Some(d) = &mut self.drag {
            d.entered = true;
            d.outside = 0;
        }
        let content = self.panel_content();
        if let Some(PanelPart::Tab(tab)) = self.panel_part_at(x, y) {
            let into = if model::is_folder_id(&tab) { tab.clone() } else { folder };
            let t = self.group_target(&into, Stay::Tab(tab));
            return self.set_target(t);
        }
        if content.read_only || content.hidden.is_some() {
            return self.set_target(None);
        }
        if y < g.body().y + 28.0 {
            self.panel_scroll(-10.0);
        } else if y > g.card.y + g.card.h - 28.0 {
            self.panel_scroll(10.0);
        }
        let kids = self.panel_entries();
        let (lx, ly) = (x - g.card.x - g.x0, y - g.card.y - g.y0 + scroll);
        let col = ((lx / g.cell_w).floor().max(0.0) as usize).min(g.cols - 1);
        let row = (ly / g.cell_h).floor().max(0.0) as usize;
        let slot = (row * g.cols + col).min(kids.len());
        let gap = self.drag.as_ref().and_then(|d| d.gap).filter(|i| *i <= kids.len()).unwrap_or(kids.len());
        let mut to = gap;
        if slot != gap {
            let child = if slot < gap { kids.get(slot) } else { kids.get(slot - 1) };
            if let Some(child) = child.cloned() {
                let icon = RectF::new(col as f64 * g.cell_w + (g.cell_w - g.icon) / 2.0, row as f64 * g.cell_h + grid::ICON_TOP, g.icon, g.icon);
                if icon.inset(-g.icon * 0.2).contains(lx, ly) {
                    let t = self.icon_target(&child, true);
                    self.set_target(t);
                    return;
                }
            }
            if self.dwell(format!("slot:{slot}")) > 90 {
                to = slot;
            }
        } else {
            self.dwell(format!("slot:{slot}"));
        }
        if let Some(d) = &mut self.drag {
            d.gap = Some(to);
        }
        self.set_target(Some(Target::Reorder { folder: content.grid, index: to }));
    }

    pub fn keep_fence_gap(&mut self, id: &str, gap: usize) {
        if let Some(d) = &mut self.drag {
            d.fence = Some((id.to_string(), gap));
        }
    }

    fn over_desktop(&mut self, x: f64, y: f64, now: i64) {
        let Some(g) = grid::grid_at(&self.grids, x, y).cloned() else { return self.set_target(None) };
        let (lx, ly) = (x - g.left, y - g.top);
        self.turn_page_at_edge(&g, lx, now);
        let page = self.page(&g.monitor_id);
        let (c, r) = grid::cell_at(&g, lx, ly);
        let at = Placement::new(&g.monitor_id, page, c, r);
        let Some(d) = &mut self.drag else { return };
        let was = d.fence.take();
        let ids = d.ids.clone();
        let mut occ = model::occupancy(&self.layout, &ids);
        let cell = |displaced| Some(Target::Cell { at: at.clone(), displaced });
        let Some(who) = occ.get(&cell_key(&g.monitor_id, page, c, r)).cloned() else {
            self.dwell(format!("cell:{c}:{r}"));
            return self.set_target(cell(None));
        };
        if blocks::is_fence(&self.layout, &who) {
            let t = self.over_fence(&who, x, y, was);
            return self.set_target(t);
        }
        if model::is_heading_id(&who) {
            return self.set_target(cell(None));
        }
        let b = grid::icon_box(&g, c, r);
        let pad = g.icon_size * 0.2;
        if RectF::new(b.x - pad, b.y - pad, b.w + 2.0 * pad, b.h + 2.0 * pad).contains(lx, ly) {
            let t = self.icon_target(&who, false);
            return self.set_target(t);
        }
        // the edge of a taken cell: its entry makes room (for a single icon)
        let waited = self.dwell(format!("room:{who}"));
        if ids.len() > 1 {
            return self.set_target(cell(None));
        }
        if waited > 170 {
            let origin = self.layout.placements.get(&ids[0]).filter(|o| o.m == g.monitor_id && o.p == page).cloned();
            let to = origin.unwrap_or_else(|| {
                occ.insert(cell_key(&g.monitor_id, page, c, r), ids[0].clone());
                model::nearest_free(&occ, &self.grids, &at)
            });
            self.set_target(cell(Some((who, to))));
        }
    }

    fn turn_page_at_edge(&mut self, g: &grid::GridInfo, lx: f64, now: i64) {
        let edge = if lx < g.work_left + 26.0 {
            -1
        } else if lx > g.work_left + g.work_width - 26.0 {
            1
        } else {
            0
        };
        let Some(d) = &mut self.drag else { return };
        if d.edge != edge {
            d.edge = edge;
            d.edge_since = now;
        } else if edge != 0 && now - d.edge_since > 650 {
            d.edge_since = now + 350;
            let next = self.page(&g.monitor_id) + edge;
            // one empty page after the last takes new icons
            if (0..=model::page_count(&self.layout, &g.monitor_id)).contains(&next) {
                self.set_page(&g.monitor_id, next);
            }
        }
    }

    /// What dropping on an entry's icon does: into a group, a real folder, an app, else a new group.
    pub fn icon_target(&mut self, id: &str, in_panel: bool) -> Option<Target> {
        if model::is_folder_id(id) {
            return self.group_target(id, if in_panel { Stay::Enter } else { Stay::Open });
        }
        if self.real_files() {
            match self.drop_kind(id) {
                Some(DropKind::Dir(dir)) => {
                    self.dwell(format!("real:{id}"));
                    return Some(Target::Real { id: id.into(), dir });
                }
                Some(DropKind::App(exe)) if self.settings.behavior.drop_on_app && !self.drag.as_ref().is_some_and(|d| d.shift) => {
                    self.dwell(format!("app:{id}"));
                    return Some(Target::App { id: id.into(), exe });
                }
                _ => {}
            }
        }
        if id == RECYCLE_BIN {
            self.dwell("recycle".into());
            return Some(Target::Recycle(id.into()));
        }
        self.dwell(format!("merge:{id}"));
        self.can_merge(id).then(|| Target::Merge(id.into()))
    }

    /// Into a group; staying over it opens it.
    fn group_target(&mut self, id: &str, stay: Stay) -> Option<Target> {
        let waited = self.dwell(format!("into:{id}"));
        let f = self.layout.folders.get(id)?;
        let ids = &self.drag.as_ref()?.ids;
        if ids.iter().any(|i| model::is_folder_id(i) && model::is_inside(&self.layout, id, i)) {
            return None;
        }
        match f.kind {
            Some(GroupKind::Frequent) => return None,
            Some(GroupKind::Live) if !self.real_files() => return None,
            _ => {}
        }
        let opens = model::accepts_drops(Some(f)) && !matches!(f.display, Some(GroupDisplay::Stack | GroupDisplay::Fence)) && self.locked_on_path(id).is_none();
        if waited > 950 && opens {
            let now = self.now();
            if let Some(d) = &mut self.drag {
                d.since = now + 10_000;
                d.gap = None;
                d.entered = false;
                d.opened_at = now;
                d.outside = 0;
            }
            match stay {
                Stay::Open => self.open_folder(id),
                Stay::Enter => self.panel_enter(id),
                Stay::Tab(tab) => {
                    self.open_tab(&tab);
                    if let Some(d) = &mut self.drag {
                        d.entered = true;
                    }
                }
            }
        }
        Some(Target::Into(id.into()))
    }

    /// Ends the drag; `drop` = do what the target says, else everything flies back.
    pub fn end_drag(&mut self, drop: bool) {
        self.touch_drag();
        let Some(d) = self.drag.take() else { return };
        self.todo.push(Do::DragEnded);
        if self.panel.is_some() {
            self.todo.push(Do::PanelChanged);
        }
        // dropped or not, they come from where they were let go
        self.fly_from(&d.ids, d.at.0 - d.grab.0, d.at.1 - d.grab.1);
        let Some(target) = d.target.filter(|_| drop) else { return };
        let (ids, now) = (d.ids, self.now());
        match target {
            Target::Cell { at, displaced } => {
                let displaced = displaced.as_ref().map(|(id, to)| (id.as_str(), to));
                let next = model::move_to_cell(&self.layout, &self.grids, &ids, &ids[0], &at, displaced, now);
                self.commit(next, None, &ids);
                self.sound(Sound::Drop);
            }
            Target::Merge(with) => {
                let name = crate::lang::t("New group", "Yeni grup", "新建分组");
                let color = self.settings.folders.default_color.clone();
                if let Some((next, id)) = model::merge_into_new_folder(&self.layout, &with, &ids, name, color.as_deref(), now) {
                    self.dont_fly(&with);
                    self.commit(next, None, &[]);
                    self.sound(Sound::Merge);
                    self.open_new_group(&id);
                }
            }
            Target::Into(folder) => self.drop_into(ids.clone(), &folder, None),
            Target::Reorder { folder, index } => self.drop_into(ids.clone(), &folder, Some(index)),
            Target::Real { id, dir } => {
                let ids: Vec<String> = ids.iter().filter(|i| **i != id).cloned().collect();
                self.move_to_dir(&ids, dir);
            }
            Target::Recycle(_) => self.delete(ids.clone(), false),
            Target::App { id, exe } => {
                let paths = ids.iter().filter(|i| **i != id).filter_map(|i| self.item(i)).map(|i| i.path.clone()).collect();
                let own = self.item(&id).filter(|i| i.ext != ".url").map(|i| i.path.clone());
                // a .url has no drop target of its own: its file target gets the files
                self.todo.push(Do::DropOnApp { id, app: own.unwrap_or(exe), paths });
            }
        }
        let l = &self.layout;
        let kept = ids.into_iter().filter(|i| l.placements.contains_key(i) || model::is_folder_id(i) || blocks::fence_of(l, i).is_some()).collect();
        if self.panel.is_none() {
            self.select(kept);
        }
    }

    fn drop_into(&mut self, ids: Vec<String>, folder: &str, index: Option<usize>) {
        let Some(f) = self.layout.folders.get(folder) else { return };
        match (f.kind, f.source.clone()) {
            (Some(GroupKind::Live), Some(dir)) => return self.move_to_dir(&ids, dir),
            (Some(GroupKind::Live | GroupKind::Frequent), _) => {
                return self.toast("Nothing can be dropped into this group", "Bu gruba bir şey bırakılamaz", "不能把任何东西放到这个分组里");
            }
            _ => {}
        }
        // some tabs show only a part of the group: their slots are counted among what they show
        let content = self.panel_content();
        let index = match index {
            Some(i) if content.loose && content.grid == folder => {
                let all = self.layout.folders.get(folder).map(|f| f.children.clone()).unwrap_or_default();
                Some(kinds::display_to_child_index(&all, &content.entries, &ids, i as i32))
            }
            i => i,
        };
        match model::move_into_folder(&self.layout, &ids, folder, index, self.now()) {
            Some(next) => {
                self.commit(next, None, &[]);
                self.sound(Sound::Drop);
                if index.is_none() {
                    self.bump(folder);
                }
            }
            None => {
                self.toast("A group can't go into itself", "Bir grup kendi içine konamaz", "分组不能放进自己里面");
                self.sound(Sound::Error);
            }
        }
    }

    /// Moves the files of desktop items into a real directory.
    fn move_to_dir(&mut self, ids: &[String], dir: String) {
        let files: Vec<(String, String)> = ids.iter().filter_map(|i| self.item(i)).filter(|i| i.kind != "system").map(|i| (i.id.clone(), i.path.clone())).collect();
        if !files.is_empty() {
            self.todo.push(Do::MoveFiles { files, dir });
        }
    }
}
