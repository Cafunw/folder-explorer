//! The native desktop's state: what is where, what is selected, and what a click does. It never calls
//! Windows itself (that could send messages back while it is borrowed): what has to happen outside
//! goes into `todo`, which window.rs works off afterwards.

use std::collections::HashMap;

use super::assets::{Icons, Source};
use super::bars::PanelPart;
use super::content::{self, is_live, is_only_shown, real, Dir, Then};
use super::drag::{Drag, Target};
use super::fence::{BlockDrag, Part, FENCE_PLACE};
use super::grid::{self, GridInfo, GridMap};
use super::glyphs::Glyph;
use super::history::{FileOp, History};
use super::input::{self, Click, DropKind};
use super::model::{self, is_folder_id, is_heading_id};
use super::paint::{Area, Canvas, Fill, RectF};
use super::panel::Panel;
use super::live::Fx;
use super::outside::Keys;
use super::sizes::Sizes;
use super::scene::{self, GroupBox, Label, Look, Marks, Mini, Picture, Pose};
use super::settings::{group_tile, label_font, resolve_group_box, theme_of, Theme};
use super::smart;
use super::sound::Sound;
use super::text::{Align, Font};
use super::types::*;
use super::visual::{self, PackIndex};
use super::wall::{self, Walls};
use super::{blocks, DesktopItem, Environment};

/// Pixels (CSS) the pointer moves before a press becomes a drag.
const DRAG_START: f64 = 6.0;
const MARQUEE_START: f64 = 4.0;

/// Something for window.rs to do once the desk isn't borrowed any more.
#[derive(Debug, PartialEq)]
pub enum Do {
    /// open a file (its path) and count it
    Open { id: String, path: String },
    /// Explorer's own menu of these items (parsing names)
    ItemMenu(Vec<String>),
    /// Explorer's own desktop menu, at window CSS px
    DesktopMenu(f64, f64),
    Search(String),
    /// let go of the mouse
    Release,
    /// the layout changed: save it soon
    Save,
    SaveSettings,
    /// read the desktop's files again
    Refresh,
    Toast(String),
    /// a message that waits on the desktop to be clicked: a new version
    Notice(String),
    Sound(Sound),
    /// a locked group was clicked
    Unlock(String),
    PanelOpened,
    PanelChanged,
    /// the card moves, what is on it stays the same
    PanelMoved,
    PanelClosed,
    DragStarted,
    /// the dragged icon looks different
    GhostChanged,
    DragEnded,
    /// is the pointer over another app's window?
    CheckForeign,
    DropOnApp { id: String, app: String, paths: Vec<String> },
    /// (id, path) of each file
    MoveFiles { files: Vec<(String, String)>, dir: String },
    Recycle { ids: Vec<String>, paths: Vec<String>, permanent: bool },
    FileStep { op: FileOp, undoing: bool, count: u64 },
    /// what a shortcut points at, for drops on it
    Resolve { key: String, path: String },
    Rename(Edit),
    RenameFile { id: String, path: String, name: String },
    GroupMenu(String),
    HeadingMenu(String),
    /// Windows' classic menu of a file that isn't on the desktop: its id and path
    FileMenu { id: String, path: String },
    /// a Windows drag of files that aren't on the desktop
    DragOut(Vec<String>),
    /// follow a real folder (its path), or stop that (its key)
    Watch(String),
    Unwatch(String),
    /// a fence or heading follows the pointer: look at it a few times a second too
    BlockHeld,
    MakeWall(wall::Job),
    FindAccent { from: String, path: String },
    /// what a shortcut points at, for the icon pack
    Stem { key: String, path: String },
    DeleteGroup { id: String, name: String, paths: Vec<String> },
    /// the badge of a file: ask, then recycle it
    AskRecycle { id: String, name: String, path: String },
    /// files that are not on our desktop
    RecycleOutside(Vec<String>),
    DropIntoDir { paths: Vec<String>, dir: String, keys: Keys },
    /// bring files from outside to the desktop, then put them on the target
    Import { paths: Vec<String>, target: Target },
    /// how much is in a folder
    SumFolder { path: String, stamp: u64 },
    /// an icon is held: come back in a moment
    LongPress,
    /// Explorer's hidden icon view gets the same selection, for tools that read it
    Mirror,
    /// cut, copy, copyPath, properties
    Files { what: &'static str, paths: Vec<String> },
    Paste,
    /// a menu action that isn't about the layout
    Elsewhere(String),
    /// a window that is still a web page
    Dialog { kind: &'static str, id: String },
    /// the settings of a new group, at what it needs first
    Customize { id: String, focus: &'static str },
}

/// A file was renamed outside (lowercased paths).
#[derive(Clone, Debug, PartialEq, serde::Deserialize)]
pub struct Rename {
    pub from: String,
    pub to: String,
}

/// A name being edited in place.
#[derive(Clone, Debug, PartialEq)]
pub struct Edit {
    pub id: String,
    pub name: String,
    /// characters selected at the start (a file's name without its extension)
    pub select: usize,
    /// where the label is (desktop CSS px)
    pub at: RectF,
    /// font size (CSS px) and weight
    pub font: (f64, u32),
    pub centred: bool,
}

/// A pressed mouse button that may still become a click or a drag.
struct Press {
    x: f64,
    y: f64,
    ctrl: bool,
    /// the entry under it, None = the empty desktop
    id: Option<String>,
    in_panel: bool,
    moved: bool,
    /// it started the edit mode: letting go opens nothing
    long: bool,
    /// what was selected before a marquee that adds to it (Ctrl)
    before: Vec<String>,
}

pub struct Desk {
    pub env: Environment,
    pub settings: Settings,
    pub layout: Layout,
    /// every item, also the system icons that are switched off
    raw: Vec<DesktopItem>,
    pub items: Vec<DesktopItem>,
    by_id: HashMap<String, usize>,
    pub grids: GridMap,
    pages: HashMap<String, i32>,
    selection: Vec<String>,
    pub hover: Option<String>,
    press: Option<Press>,
    marquee: Option<RectF>,
    last_click: Option<Click>,
    /// the entry the arrow keys last moved to, and where a Shift range starts
    pub focus: Option<String>,
    pub anchor: Option<String>,
    /// Ctrl+wheel: the size before rounding, and when it last changed
    pub zoom: (f64, i64),
    pub wheel_sum: f64,
    pub wheel_until: i64,
    /// counted up to fetch every icon again (F5)
    pub icon_bust: u32,
    pub drag: Option<Drag>,
    pub panel: Option<Panel>,
    pub history: History,
    pub fx: Fx,
    pub sizes: Sizes,
    /// the real folders live groups show
    pub dirs: HashMap<String, Dir>,
    /// locked groups that may be seen now, and until when; None = while they are open
    pub unlocked: HashMap<String, Option<i64>>,
    pub after_unlock: Option<(String, Then)>,
    /// how far each fence is scrolled
    pub scrolls: HashMap<String, f64>,
    /// a fence or heading being moved or resized, and what of one is under the pointer
    pub block: Option<BlockDrag>,
    pub part: Option<(String, Part)>,
    /// what of the open group's bars is under the pointer
    pub panel_part: Option<PanelPart>,
    pub walls: Walls,
    pack: PackIndex,
    /// targets of shortcuts by id|modified, for the icon pack; None = asked, or nothing
    stems: HashMap<String, Option<String>>,
    size_labels: HashMap<String, (String, Label)>,
    /// what files dragged in from another app are held over
    pub outside: Option<Target>,
    #[cfg(not(test))]
    started: std::time::Instant,
    /// shortcuts by id|modified: what a drop on them does; None = asked, not known yet
    kinds: HashMap<String, Option<DropKind>>,
    pub look: Look,
    pub icons: Icons,
    /// by id, with the width and whether it is laid out in full (selected)
    pub labels: HashMap<String, ((bool, i32), Label)>,
    dirty: Vec<Area>,
    pub todo: Vec<Do>,
    system_dark: bool,
    /// The clock in tests (ms). It only moves when a test says so: on a slow machine real time would let
    /// animations skip frames.
    #[cfg(test)]
    pub skew: i64,
    /// device px of the window
    pub w: i32,
    pub h: i32,
}

fn make_look(s: &Settings, k: f64, system_dark: bool, accent: &str) -> Look {
    let family = label_font(&s.labels.font).unwrap_or_else(|| "Segoe UI Variable Text".into());
    Look {
        k,
        font: Font::new(&family, s.labels.size * k, s.labels.weight, s.labels.size * 1.28 * k),
        labels: s.grid.labels,
        label_lines: s.grid.label_lines as usize,
        theme: theme_of(s, system_dark, Some(accent)),
        icon_opacity: s.transparency.icon_opacity,
        selection: s.selection.style,
    }
}

impl Desk {
    pub fn new(env: Environment, settings: Settings, layout: Layout, size: (i32, i32), notify: isize, system_dark: bool) -> Desk {
        let look = make_look(&settings, env.scale_factor, system_dark, "");
        let grids = grid::compute_grids(&env, &settings);
        let mut d = Desk {
            env,
            settings,
            layout,
            raw: Vec::new(),
            items: Vec::new(),
            by_id: HashMap::new(),
            grids,
            pages: HashMap::new(),
            selection: Vec::new(),
            hover: None,
            press: None,
            marquee: None,
            last_click: None,
            focus: None,
            anchor: None,
            zoom: (1.0, 0),
            wheel_sum: 0.0,
            wheel_until: 0,
            icon_bust: 0,
            drag: None,
            panel: None,
            history: History::default(),
            fx: Fx::default(),
            sizes: Sizes::default(),
            dirs: HashMap::new(),
            unlocked: HashMap::new(),
            after_unlock: None,
            scrolls: HashMap::new(),
            block: None,
            part: None,
            panel_part: None,
            walls: Walls::default(),
            pack: PackIndex::default(),
            stems: HashMap::new(),
            size_labels: HashMap::new(),
            outside: None,
            #[cfg(not(test))]
            started: std::time::Instant::now(),
            kinds: HashMap::new(),
            look,
            icons: Icons::new(notify),
            labels: HashMap::new(),
            dirty: Vec::new(),
            todo: Vec::new(),
            system_dark,
            #[cfg(test)]
            skew: 0,
            w: size.0,
            h: size.1,
        };
        d.index_pack();
        d.sync_dirs();
        d.touch_all();
        d
    }

    // ------------------------------------------------------------ what changed on screen

    pub fn touch_all(&mut self) {
        self.dirty = vec![Area { l: 0, t: 0, r: self.w, b: self.h }];
    }

    pub fn now(&self) -> i64 {
        #[cfg(test)]
        return 1_800_000_000_000 + self.skew;
        #[cfg(not(test))]
        return crate::util::now_ms() as i64;
    }

    /// Milliseconds since the desk was made, for everything that moves.
    pub fn clock(&self) -> f64 {
        #[cfg(test)]
        return self.skew as f64;
        #[cfg(not(test))]
        return self.started.elapsed().as_secs_f64() * 1000.0;
    }

    pub fn marquee_on(&self) -> bool {
        self.marquee.is_some()
    }

    pub fn toast(&mut self, en: &'static str, tr: &'static str, zh: &'static str) {
        self.todo.push(Do::Toast(crate::lang::t(en, tr, zh).to_string()));
    }

    pub fn touch(&mut self, a: Area) {
        let a = a.intersect(Area { l: 0, t: 0, r: self.w, b: self.h });
        if a.is_empty() {
            return;
        }
        // areas that touch each other are painted together
        let mut a = a;
        self.dirty.retain(|d| {
            let apart = d.intersect(a).is_empty();
            if !apart {
                a = a.union(*d);
            }
            apart
        });
        self.dirty.push(a);
    }

    pub fn touch_cell(&mut self, pl: &Placement) {
        if let Some((x, y, w, h, size)) = self.cell_at(pl) {
            let a = scene::reach(&self.look, (x, y, w, h), size, false, None);
            self.touch(a);
        }
    }

    /// An entry on the desktop or in the open group looks different now.
    pub fn touch_id(&mut self, id: &str) {
        if self.panel.is_some() && !self.todo.contains(&Do::PanelChanged) && self.panel_entries().iter().any(|c| c == id) {
            self.todo.push(Do::PanelChanged);
        }
        if blocks::is_block(&self.layout, id) {
            return self.touch_block(id);
        }
        if let Some(f) = self.fence_holding(id) {
            return self.touch_block(&f);
        }
        if let Some((x, y, w, h, size)) = self.cell_of(id) {
            let a = scene::reach(&self.look, (x, y, w, h), size, true, self.labels.get(id).map(|l| &l.1));
            self.touch(a);
        }
    }

    pub fn take_dirty(&mut self) -> Vec<Area> {
        std::mem::take(&mut self.dirty)
    }

    // ------------------------------------------------------------ items, layout, settings

    pub fn raw_items(&self) -> Vec<DesktopItem> {
        self.raw.clone()
    }

    pub fn set_items(&mut self, items: Vec<DesktopItem>) {
        self.raw = items;
        self.items = self.raw.iter().filter(|i| self.settings.behavior.show_system_icons || i.kind != "system").cloned().collect();
        self.by_id = self.items.iter().enumerate().map(|(n, i)| (i.id.clone(), n)).collect();
        let items = &self.items;
        self.kinds.retain(|k, _| items.iter().any(|i| k.starts_with(&i.id)));
        self.after_layout();
    }

    /// The layout or the items changed: drop what is gone, paint everything.
    pub fn after_layout(&mut self) {
        self.sync_dirs();
        self.forget_unused();
        if self.panel.as_ref().is_some_and(|p| p.stack.iter().any(|f| !self.layout.folders.contains_key(f))) {
            self.close_panel(); // its last item left
        } else if self.panel.is_some() {
            self.todo.push(Do::PanelChanged);
        }
        self.touch_all();
    }

    pub fn set_settings(&mut self, s: Settings) {
        let accent = super::settings::effective_accent(&s, self.walls.accent()).to_string();
        let old = std::mem::replace(&mut self.look, make_look(&s, self.env.scale_factor, self.system_dark, &accent));
        let plate = |t: &Theme| (t.plate, t.plate_radius, t.plate_pad);
        if plate(&old.theme) != plate(&self.look.theme) {
            self.icon_bust += 1; // the plate is part of the pictures
        }
        self.grids = grid::compute_grids(&self.env, &s);
        let pack = s.icons.pack != self.settings.icons.pack;
        self.settings = s;
        if pack {
            self.index_pack();
        }
        self.labels.clear();
        self.size_labels.clear();
        self.check_editing();
        self.forget_unused();
        self.touch_all();
    }

    pub fn set_dark(&mut self, dark: bool) {
        self.system_dark = dark;
        self.refresh_look();
    }

    /// The colours come from somewhere else now.
    pub fn refresh_look(&mut self) {
        self.set_settings(self.settings.clone());
        if self.panel.is_some() {
            self.todo.push(Do::PanelChanged);
        }
    }

    fn index_pack(&mut self) {
        self.pack = self.settings.icons.pack.as_ref().map(|p| PackIndex::new(&p.map)).unwrap_or_default();
        self.stems.clear();
    }

    /// Settings saved by another window. Our own, coming back while the wheel still turns, would undo
    /// the last steps: the size on screen wins for a moment.
    pub fn settings_from_outside(&mut self, mut s: Settings) {
        if self.now() - self.zoom.1 < 1200 {
            s.grid.icon_scale = self.settings.grid.icon_scale;
        }
        if s != self.settings {
            self.apply_settings(s);
        }
    }

    pub fn set_env(&mut self, env: Environment, size: (i32, i32)) {
        self.env = env;
        (self.w, self.h) = size;
        self.set_settings(self.settings.clone());
    }

    /// Pictures and labels of things that are gone or shown at another size.
    fn forget_unused(&mut self) {
        let sizes: Vec<i32> = self.grids.values().flat_map(|g| [self.look.px(g.icon_size), self.mini_px(g.icon_size, 2), self.mini_px(g.icon_size, 3)]).collect();
        let (by_id, folders, dirs) = (&self.by_id, &self.layout.folders, &self.dirs);
        let known = |id: &str| if is_live(id) { content::in_dirs(dirs, real(id)).is_some() } else { by_id.contains_key(real(id)) };
        self.icons.retain(|k| known(&k.id) && sizes.contains(&k.px));
        self.labels.retain(|id, _| known(id) || folders.contains_key(id));
        self.size_labels.retain(|id, _| known(id) || folders.contains_key(id));
        self.scrolls.retain(|id, _| folders.contains_key(id));
        self.unlocked.retain(|id, _| folders.get(id).is_some_and(|f| f.lock.is_some()));
    }

    /// An item of the desktop, or a file of a live group.
    pub fn item(&self, id: &str) -> Option<&DesktopItem> {
        if is_live(id) {
            return self.live_item(real(id));
        }
        self.by_id.get(real(id)).map(|&n| &self.items[n])
    }

    pub fn name_of(&self, id: &str) -> &str {
        let own = self.layout.custom.get(real(id)).filter(|_| !is_live(id)).and_then(|c| c.name.as_deref()).filter(|n| !n.is_empty());
        own.or_else(|| self.layout.folders.get(id).map(|f| f.name.as_str()))
            .or_else(|| self.item(id).map(|i| i.name.as_str()))
            .unwrap_or("")
    }

    pub fn page(&self, monitor: &str) -> i32 {
        self.pages.get(monitor).copied().unwrap_or(0)
    }

    pub fn set_page(&mut self, monitor: &str, page: i32) {
        let page = page.max(0);
        if self.page(monitor) != page {
            self.sound(Sound::Page);
        }
        self.pages.insert(monitor.to_string(), page);
        self.hover = None;
        self.touch_all();
    }

    // ------------------------------------------------------------ geometry

    /// Cell of an entry on the page shown now (window CSS px), and its monitor's icon size.
    fn cell_of(&self, id: &str) -> Option<(f64, f64, f64, f64, f64)> {
        match self.displaced(id).or_else(|| self.layout.placements.get(id)) {
            Some(pl) => self.cell_at(pl),
            None => self.fence_cell_of(id),
        }
    }

    /// The fence that shows an entry.
    fn fence_holding(&self, id: &str) -> Option<String> {
        self.place_of(id)?.0.strip_prefix(FENCE_PLACE).map(str::to_string)
    }

    /// Cell of an entry in a fence of the page shown now.
    fn fence_cell_of(&self, id: &str) -> Option<(f64, f64, f64, f64, f64)> {
        let fence = self.fence_holding(id)?;
        let pl = self.layout.placements.get(&fence)?;
        let v = self.fence_view(&fence).filter(|v| pl.p == self.page(&pl.m) && !v.collapsed)?;
        let (_, x, y) = self.place_of(id)?;
        Some((v.cell.0 + x, v.cell.1 + y - v.scroll, v.geo.cell_w, v.geo.cell_h, v.icon))
    }

    fn cell_at(&self, pl: &Placement) -> Option<(f64, f64, f64, f64, f64)> {
        let g = self.grids.get(&pl.m)?;
        (pl.p == self.page(&pl.m)).then(|| {
            let (x, y) = grid::cell_xy(g, pl.c, pl.r);
            (g.left + x, g.top + y, g.cell_w * pl.cols() as f64, g.cell_h * pl.rows() as f64, g.icon_size)
        })
    }

    /// The icon of an entry on the desktop.
    pub fn icon_box(&self, id: &str) -> Option<RectF> {
        let (x, y, w, _, size) = self.cell_of(id)?;
        Some(RectF::new(x + (w - size) / 2.0, y + scene::ICON_TOP, size, size))
    }

    /// The entry whose cell is at a point of the window (CSS px).
    pub fn entry_at(&self, x: f64, y: f64) -> Option<String> {
        if !self.settings.behavior.show_icons || self.icons_give_way() {
            return None;
        }
        let g: &GridInfo = grid::grid_at(&self.grids, x, y)?;
        let page = self.page(&g.monitor_id);
        let c = ((x - g.left - g.origin_x) / g.cell_w).floor() as i32;
        let r = ((y - g.top - g.origin_y) / g.cell_h).floor() as i32;
        let covers = |pl: &Placement| {
            pl.m == g.monitor_id && pl.p == page && (pl.c..pl.c + pl.cols()).contains(&c) && (pl.r..pl.r + pl.rows()).contains(&r)
        };
        let id = self.layout.placements.iter().find(|(_, pl)| covers(pl)).map(|(id, _)| id.clone())?;
        if blocks::is_fence(&self.layout, &id) {
            return self.fence_entry_at(&id, x, y);
        }
        (!is_heading_id(&id)).then_some(id)
    }

    // ------------------------------------------------------------ selection and mouse

    pub fn selection(&self) -> &[String] {
        &self.selection
    }

    pub fn select(&mut self, ids: Vec<String>) {
        if ids == self.selection {
            return;
        }
        let changed: Vec<String> = self.selection.iter().filter(|i| !ids.contains(i)).chain(ids.iter().filter(|i| !self.selection.contains(i))).cloned().collect();
        for id in &changed {
            self.touch_id(id); // as it was: a long label reaches further down
        }
        self.selection = ids;
        self.todo.push(Do::Mirror);
        for id in &changed {
            self.labels.remove(id);
            if let Some((_, _, w, _, _)) = self.cell_of(id).filter(|_| !blocks::is_block(&self.layout, id)) {
                self.prepare_label(id, w);
            }
            self.touch_id(id);
        }
    }

    /// What hovering looks like is `settle_looks`' business.
    fn set_hover(&mut self, id: Option<String>) {
        self.hover = id;
    }

    pub fn mouse_leave(&mut self) {
        if self.press.is_none() {
            self.set_hover(None);
            self.set_parts(None, None);
        }
    }

    /// What of a fence, a heading or the open group's bars is under the pointer.
    fn set_parts(&mut self, block: Option<(String, Part)>, panel: Option<PanelPart>) {
        if self.part != block {
            let old = std::mem::replace(&mut self.part, block.clone());
            for (id, _) in old.into_iter().chain(block) {
                self.touch_block(&id);
            }
        }
        if self.panel_part != panel {
            self.panel_part = panel;
            self.todo.push(Do::PanelChanged);
        }
    }

    /// `in_panel` = the press was in the open group's window.
    pub fn mouse_down(&mut self, x: f64, y: f64, ctrl: bool, in_panel: bool) {
        if self.panel.is_some() && (!in_panel || self.beside_card(x, y)) {
            // the second click of a double click on the group's tile doesn't close it again
            if self.panel_age() > 350.0 {
                self.close_panel();
            }
            self.last_click = None;
            return;
        }
        if let Some((m, p)) = self.dot_at(x, y).filter(|_| !in_panel) {
            self.last_click = None;
            return self.set_page(&m, p);
        }
        if self.edit_press(x, y, in_panel) {
            self.last_click = None;
            return;
        }
        if let Some(part) = self.panel_part_at(x, y).filter(|_| in_panel) {
            self.last_click = None;
            return self.press_panel_part(part);
        }
        let id = if in_panel { self.panel_entry_at(x, y) } else { self.entry_at(x, y) };
        if let Some((block, part)) = self.block_at(x, y).filter(|_| !in_panel && id.is_none()) {
            self.last_click = None;
            return self.press_block(&block, part, x, y, ctrl);
        }
        if id.is_some() && !ctrl && self.settings.behavior.long_press_edit && !self.editing() {
            self.todo.push(Do::LongPress);
        }
        match &id {
            Some(i) if !ctrl && !self.selection.contains(i) => self.select(vec![i.clone()]),
            None if !ctrl => self.select(Vec::new()),
            _ => {}
        }
        self.press = Some(Press { x, y, ctrl, id, in_panel, moved: false, long: false, before: self.selection.clone() });
    }

    /// The icon the pointer has been holding without moving; letting go of it opens nothing now.
    pub fn held_still(&mut self) -> Option<String> {
        let p = self.press.as_mut().filter(|p| !p.moved && !p.ctrl)?;
        let id = p.id.clone()?;
        p.long = true;
        Some(id)
    }

    pub fn mouse_move(&mut self, x: f64, y: f64, in_panel: bool) {
        self.fx.pointer = (x, y);
        if self.dragging() {
            return self.drag_tick(x, y);
        }
        if self.block.is_some() {
            return self.block_move(x, y);
        }
        let Some(p) = &mut self.press else {
            let id = if in_panel { self.panel_entry_at(x, y) } else { self.entry_at(x, y) };
            let (block, part) = if in_panel { (None, self.panel_part_at(x, y)) } else { (self.block_at(x, y), None) };
            self.set_parts(block, part);
            if self.hover != id && self.fan().is_some() {
                self.todo.push(Do::PanelChanged);
            }
            return self.set_hover(id);
        };
        let start = match &p.id {
            Some(_) if self.fx.editing_on() => 2.0,
            Some(_) => DRAG_START,
            None => MARQUEE_START,
        };
        p.moved |= (x - p.x).hypot(y - p.y) >= start;
        if !p.moved {
            return;
        }
        if let Some(id) = p.id.clone() {
            let (in_panel, from) = (p.in_panel, (p.x, p.y));
            if is_only_shown(&id) {
                self.press = None;
                return self.drag_shown(&id);
            }
            if !self.settings.behavior.lock_layout {
                self.press = None;
            }
            self.start_drag(&id, in_panel, from, (x, y));
            return;
        }
        if p.in_panel || !self.settings.behavior.show_icons {
            return;
        }
        let r = RectF::new(x.min(p.x), y.min(p.y), (x - p.x).abs(), (y - p.y).abs());
        let mut ids = if p.ctrl { p.before.clone() } else { Vec::new() };
        for area in [self.marquee.replace(r), Some(r)].into_iter().flatten() {
            let a = self.look.rect(area.x, area.y, area.w, area.h).bounds().grow(2);
            self.touch(a);
        }
        let hit: Vec<String> = self.entries_in(r).into_iter().filter(|i| !ids.contains(i)).collect();
        ids.extend(hit);
        self.select(ids);
    }

    /// An entry that is only shown here was dragged: a live group's file goes as a Windows drag, a "most
    /// used" one stays.
    fn drag_shown(&mut self, id: &str) {
        self.todo.push(Do::Release);
        match self.item(id).map(|i| i.path.clone()).filter(|_| is_live(id)) {
            Some(path) => {
                self.close_panel();
                self.todo.push(Do::DragOut(vec![path]));
            }
            None => self.toast("This group is only a view; items stay where they are on the desktop", "Bu grup yalnızca bir görünüm; öğeler masaüstündeki yerinde kalır", "这个分组只是视图；项目留在桌面原处"),
        }
    }

    /// Entries whose icon or label a marquee touches. A fence is picked by its title bar.
    fn entries_in(&self, r: RectF) -> Vec<String> {
        let hit = |id: &String| {
            if blocks::is_fence(&self.layout, id) {
                let here = self.layout.placements.get(id).is_some_and(|pl| pl.p == self.page(&pl.m));
                let bar = self.fence_view(id).filter(|_| here).map(|v| RectF { h: blocks::FENCE_TITLE, ..v.b });
                return bar.is_some_and(|b| r.x < b.x + b.w && r.x + r.w > b.x && r.y < b.y + b.h && r.y + r.h > b.y);
            }
            self.cell_of(id).is_some_and(|(x, y, w, h, _)| {
                r.x < x + w - 4.0 && r.x + r.w > x + 4.0 && r.y < y + h - 2.0 && r.y + r.h > y + 2.0
            })
        };
        self.layout.placements.keys().filter(|id| hit(id)).cloned().collect()
    }

    pub fn mouse_up(&mut self, x: f64, y: f64) {
        self.todo.push(Do::Release);
        if self.dragging() {
            self.drag_to(x, y);
            return self.end_drag(true);
        }
        if self.block.is_some() {
            self.block_move(x, y);
            return self.end_block(true);
        }
        let Some(p) = self.press.take() else { return };
        if let Some(r) = self.marquee.take() {
            let a = self.look.rect(r.x, r.y, r.w, r.h).bounds().grow(2);
            self.touch(a);
        }
        if p.moved {
            self.last_click = None;
            return;
        }
        let Some(id) = p.id else {
            if !p.in_panel && !p.ctrl {
                self.plain_click(x, y);
            }
            return;
        };
        self.last_click = None;
        if p.ctrl {
            let mut sel = self.selection.clone();
            match sel.iter().position(|i| *i == id) {
                Some(n) => drop(sel.remove(n)),
                None => sel.push(id),
            }
            return self.select(sel);
        }
        self.select(vec![id.clone()]);
        if is_folder_id(&id) && !p.long {
            if p.in_panel {
                self.panel_enter(&id);
            } else {
                self.open_folder(&id);
            }
        }
    }

    /// Two clicks on the empty desktop close together hide or show the icons.
    fn plain_click(&mut self, x: f64, y: f64) {
        let cur = Click { t: self.now(), x, y };
        if !self.settings.behavior.double_click_hide {
            return;
        }
        if !input::is_double_click(self.last_click, cur, input::DOUBLE_CLICK_MS, input::DOUBLE_CLICK_PX) {
            self.last_click = Some(cur);
            return;
        }
        self.last_click = None;
        let show = !self.settings.behavior.show_icons;
        self.settings.behavior.show_icons = show;
        self.touch_all();
        self.todo.push(Do::SaveSettings);
        if !show {
            self.toast("Icons hidden. Double-click the desktop to show them.", "Simgeler gizlendi. Göstermek için masaüstüne çift tıkla.", "图标已隐藏。双击桌面可恢复显示。");
        }
    }

    pub fn double_click(&mut self, x: f64, y: f64, in_panel: bool) {
        let id = if in_panel { self.panel_entry_at(x, y) } else { self.entry_at(x, y) };
        if id.is_none() && in_panel {
            return match self.panel_part_at(x, y) {
                Some(PanelPart::Tab(tab)) if is_folder_id(&tab) => self.start_rename(&tab),
                _ => self.mouse_down(x, y, false, true),
            };
        }
        if let Some((block, part)) = self.block_at(x, y).filter(|_| id.is_none() && self.panel.is_none()) {
            self.todo.push(Do::Release);
            return if part == Part::Title { self.start_rename(&block) } else { self.mouse_down(x, y, false, false) };
        }
        match id {
            Some(id) if !is_folder_id(&id) && !self.editing() => self.open(&id),
            // the second press on the empty desktop: its release counts as the second click
            None if !in_panel => self.mouse_down(x, y, false, false),
            _ => {}
        }
    }

    pub fn right_click(&mut self, x: f64, y: f64, in_panel: bool) {
        if self.dragging() {
            return;
        }
        let id = if in_panel { self.panel_entry_at(x, y) } else { self.entry_at(x, y) };
        let Some(id) = id else {
            if let Some(PanelPart::Tab(id)) = self.panel_part_at(x, y).filter(|_| in_panel) {
                if is_folder_id(&id) {
                    self.todo.push(Do::Dialog { kind: "customize", id });
                }
                return;
            }
            if let Some((id, _)) = self.block_at(x, y).filter(|_| !in_panel) {
                self.select(vec![id.clone()]);
                self.todo.push(if is_heading_id(&id) { Do::HeadingMenu(id) } else { Do::GroupMenu(id) });
                return;
            }
            self.select(Vec::new());
            if self.panel.is_none() {
                let at = self.cell_under(x, y);
                self.expect_new_items(at);
                self.todo.push(Do::DesktopMenu(x, y));
            }
            return;
        };
        if is_folder_id(&id) {
            self.select(vec![id.clone()]);
            self.todo.push(Do::GroupMenu(id));
            return;
        }
        if !self.selection.contains(&id) {
            self.select(vec![id.clone()]);
        }
        if is_live(&id) {
            if let Some(path) = self.item(&id).map(|i| i.path.clone()) {
                self.todo.push(Do::FileMenu { id, path });
            }
            return;
        }
        // the one under the pointer first: its menu is the one Explorer shows
        let rest = self.selection.iter().filter(|i| **i != id);
        let names: Vec<String> = std::iter::once(&id).chain(rest).filter_map(|i| self.item(i)).map(|i| i.parsing_name.clone()).collect();
        if !names.is_empty() {
            self.todo.push(Do::ItemMenu(names));
        }
    }

    pub fn record_open(&mut self, id: &str) {
        if is_live(id) || id.is_empty() {
            return;
        }
        if let Some(l) = smart::record_open(&self.layout, id, self.now()) {
            self.layout = l;
            self.todo.push(Do::Save);
        }
    }

    pub fn open(&mut self, id: &str) {
        if is_folder_id(id) {
            return if self.panel.is_some() { self.panel_enter(id) } else { self.open_folder(id) };
        }
        if let Some(i) = self.item(id) {
            let id = if is_live(id) { id } else { real(id) };
            let d = Do::Open { id: id.to_string(), path: i.path.clone() };
            self.todo.push(d);
        }
    }

    pub fn open_selected(&mut self) {
        for id in self.selection.clone() {
            self.open(&id);
        }
    }

    pub fn type_to_search(&mut self, c: char) {
        if self.settings.behavior.type_to_search {
            self.close_panel();
            self.todo.push(Do::Search(c.to_string()));
        }
    }

    /// Escape: the drag, the open group, the selection.
    pub fn back(&mut self) {
        if self.dragging() {
            self.end_drag(false);
            self.todo.push(Do::Release);
        } else if self.block.is_some() {
            self.end_block(false);
            self.todo.push(Do::Release);
        } else if self.panel.is_some() {
            self.panel_back();
        } else if self.editing() {
            self.leave_editing();
        } else {
            self.select(Vec::new());
        }
    }

    // ------------------------------------------------------------ files

    /// Files go to the Recycle Bin (`permanent`: for good), groups are dissolved.
    pub fn delete(&mut self, ids: Vec<String>, permanent: bool) {
        let files: Vec<&DesktopItem> = ids.iter().filter_map(|i| self.item(i)).filter(|i| i.kind != "system").collect();
        if !files.is_empty() {
            let paths = files.iter().map(|i| i.path.clone()).collect();
            self.todo.push(Do::Recycle { ids, paths, permanent });
            return;
        }
        self.deleted(&ids, None);
    }

    /// The files of `ids` are gone: take them, the groups and the headings off the desktop.
    pub fn deleted(&mut self, ids: &[String], op: Option<FileOp>) {
        let (groups, rest): (Vec<String>, Vec<String>) = ids.iter().filter(|i| self.item(i).is_none_or(|x| x.kind != "system")).map(|i| real(i).to_string()).partition(|i| is_folder_id(i));
        let mut next = model::remove_ids(&self.layout, &rest);
        for g in &groups {
            if let Some(l) = model::dissolve_folder(&next, &self.grids, g, self.now()) {
                next = l;
            }
        }
        if ids.iter().any(|i| self.item(i).is_some()) {
            self.sound(Sound::Delete);
        }
        if matches!(op, Some(FileOp::Recycle(_))) {
            self.toast("Moved to the Recycle Bin. Ctrl+Z brings it back.", "Geri Dönüşüm Kutusu'na taşındı. Ctrl+Z geri getirir.", "已移到回收站。Ctrl+Z 可以恢复。");
        }
        self.commit(next, op, &[]);
        let keep = self.selection.iter().filter(|i| !ids.contains(i)).cloned().collect();
        self.select(keep);
    }

    /// Files landed in another folder: (id, from, to).
    pub fn moved(&mut self, done: Vec<(String, String, String)>) {
        if done.is_empty() {
            self.sound(Sound::Error);
            return self.toast("That didn't work", "İşlem yapılamadı", "操作失败");
        }
        self.sound(Sound::Drop);
        let ids: Vec<String> = done.iter().map(|d| d.0.clone()).collect();
        let next = model::remove_ids(&self.layout, &ids);
        self.commit(next, Some(FileOp::Move(done.into_iter().map(|d| (d.1, d.2)).collect())), &[]);
        self.toast("Moved. Ctrl+Z brings it back.", "Taşındı. Ctrl+Z geri getirir.", "已移动。Ctrl+Z 可以恢复。");
    }

    /// What dropping files on an icon does. A shortcut's target is looked up once, in the background.
    pub fn drop_kind(&mut self, id: &str) -> Option<DropKind> {
        let it = self.item(id)?;
        match it.kind {
            "folder" => return Some(DropKind::Dir(it.path.clone())),
            "system" => return None,
            _ if input::is_executable_path(&it.path) => return Some(DropKind::App(it.path.clone())),
            _ if !it.is_shortcut => return None,
            _ => {}
        }
        let (key, path) = (format!("{}|{}", it.id, it.modified), it.path.clone());
        if let Some(k) = self.kinds.get(&key) {
            return k.clone();
        }
        self.kinds.insert(key.clone(), None);
        self.todo.push(Do::Resolve { key, path });
        None
    }

    pub fn set_drop_kind(&mut self, key: String, kind: Option<DropKind>) {
        self.kinds.insert(key, kind);
    }

    // ------------------------------------------------------------ names

    pub fn start_rename(&mut self, id: &str) {
        if self.fan().is_some() {
            return;
        }
        let tab = self.tab_box(id);
        let block = blocks::is_block(&self.layout, id).then(|| self.block_edit_box(id)).flatten();
        if let Some((at, font, centred)) = tab.map(|r| (r.inset(2.0), (12.5, 600), true)).or(block.filter(|_| self.panel.is_none())) {
            let name = if is_heading_id(id) { self.layout.headings.get(id).map_or(String::new(), |h| h.text.clone()) } else { self.name_of(id).to_string() };
            let select = name.encode_utf16().count();
            self.select(vec![id.to_string()]);
            self.todo.push(Do::Rename(Edit { id: id.to_string(), name, select, at, font, centred }));
            return;
        }
        let name = self.name_of(id).to_string();
        let cell = match self.panel_geometry() {
            Some(g) => self.panel_entries().iter().position(|e| e == id).map(|i| {
                let (x, y) = g.slot(i, self.panel.as_ref().map_or(0.0, |p| p.scroll));
                (x, y, g.cell_w, g.icon)
            }),
            None => self.cell_of(id).map(|(x, y, w, _, size)| (x, y, w, size)),
        };
        // a group that is open shows its name as the title
        let title = || {
            let g = self.panel_geometry().filter(|_| self.panel_folder() == Some(id))?;
            Some(if g.ios { RectF::new(g.card.x + g.card.w / 2.0 - 170.0, g.card.y - 69.0, 340.0, 40.0) } else { RectF::new(g.card.x + 12.0, g.card.y + 9.0, 220.0, 28.0) })
        };
        let (at, font) = match cell {
            Some((x, y, w, size)) => {
                let px = self.settings.labels.size;
                (RectF::new(x - 8.0, y + scene::ICON_TOP + size + 3.0, w + 16.0, (px * 1.28 * 2.0 + 8.0).ceil()), (px, 400))
            }
            None => match title() {
                Some(r) => (r, (if r.h > 30.0 { 24.0 } else { 15.0 }, 600)),
                None => return,
            },
        };
        let dot = if is_folder_id(id) { None } else { name.rfind('.').filter(|d| *d > 0) };
        let select = name[..dot.unwrap_or(name.len())].encode_utf16().count();
        self.select(vec![id.to_string()]);
        self.todo.push(Do::Rename(Edit { id: id.to_string(), name, select, at, font, centred: true }));
    }

    pub fn commit_rename(&mut self, id: &str, value: &str) {
        let name = value.trim();
        if is_heading_id(id) {
            if let Some(l) = model::set_heading_text(&self.layout, id, name) {
                self.commit(l, None, &[]);
            }
            return;
        }
        if name.is_empty() || name == self.name_of(id) {
            return;
        }
        let id = if is_live(id) { id } else { real(id) };
        if is_folder_id(id) {
            if let Some(l) = model::rename_folder(&self.layout, id, name) {
                self.commit(l, None, &[]);
            }
            return;
        }
        let Some(it) = self.item(id) else { return };
        if it.kind == "system" {
            let l = model::set_custom(&self.layout, id, Some(name), None);
            return self.commit(l, None, &[]);
        }
        let d = Do::RenameFile { id: id.to_string(), path: it.path.clone(), name: name.to_string() };
        self.todo.push(d);
    }

    /// The file of `id` has a new path (or, `denied`, only its shown name can change).
    pub fn renamed(&mut self, id: &str, from: String, name: &str, to: Result<String, String>) {
        match to {
            // a file of a live group: its folder is being watched, only the undo step is ours
            Ok(to) if is_live(id) => self.commit(self.layout.clone(), Some(FileOp::Rename { from, to }), &[]),
            Err(_) if is_live(id) => self.toast("Couldn't rename it", "Yeniden adlandırılamadı", "重命名失败"),
            Ok(to) => {
                let new_id = to.to_lowercase();
                let next = model::remap_ids(&self.layout, &[(id.to_string(), new_id.clone())]).unwrap_or_else(|| self.layout.clone());
                // a custom display name wins over the file name: renaming the file clears it
                let next = if next.custom.get(&new_id).is_some_and(|c| c.name.is_some()) { model::set_custom(&next, &new_id, Some(""), None) } else { next };
                self.commit(next, Some(FileOp::Rename { from, to }), &[]);
                self.select(vec![new_id]);
                self.todo.push(Do::Refresh);
            }
            Err(e) if ["denied", "erişim", "0x80070005", "access"].iter().any(|w| e.to_lowercase().contains(w)) => {
                let l = model::set_custom(&self.layout, id, Some(name), None);
                self.commit(l, None, &[]);
                self.toast("Only the shown name was changed: the file needs administrator rights", "Yalnızca görünen ad değişti: dosya için yönetici izni gerekiyor", "只改了显示名称：该文件需要管理员权限");
            }
            Err(_) => self.toast("Couldn't rename it", "Yeniden adlandırılamadı", "重命名失败"),
        }
    }

    /// Ctrl+A: the open group or the page.
    pub fn select_page(&mut self) {
        if self.panel.is_some() {
            let ids = self.panel_entries();
            self.select(ids);
        } else if self.settings.behavior.show_icons {
            let ids = self.layout.placements.iter().filter(|(_, pl)| pl.p == self.page(&pl.m)).map(|(id, _)| id.clone()).collect();
            self.select(ids);
        }
    }

    // ------------------------------------------------------------ drawing

    /// Pictures arrived: show them.
    pub fn collect_icons(&mut self) {
        let (look, main) = (&self.look, self.main_sizes());
        let changed = self.icons.collect(|raw, px| look.finished(raw, px, &main));
        for key in changed {
            if self.panel.is_some() && !self.todo.contains(&Do::PanelChanged) {
                self.todo.push(Do::PanelChanged);
            }
            self.touch_id(&key.id);
            let shows = |f: &&VirtualFolder| f.children.contains(&key.id) || !model::holds_children(f);
            let parents: Vec<String> = self.layout.folders.values().filter(shows).map(|f| f.id.clone()).collect();
            for p in parents {
                self.touch_id(&p);
            }
        }
    }

    /// Device pixels of the icons that aren't little ones inside a group box.
    fn main_sizes(&self) -> Vec<i32> {
        self.grids.values().map(|g| self.look.px(g.icon_size)).collect()
    }

    #[cfg(test)]
    pub fn answer_icons(&mut self, raw: &super::paint::Bitmap) {
        let (look, main) = (&self.look, self.main_sizes());
        self.icons.answer(raw, |raw, px| look.finished(raw, px, &main));
        self.touch_all();
    }

    pub fn icons_loading(&self) -> bool {
        self.icons.loading()
    }

    pub fn icon_bytes(&self) -> usize {
        self.icons.bytes()
    }

    fn mini_px(&self, size: f64, n: usize) -> i32 {
        ((scene::mini_layout(size, n).0 * self.look.k).round() as i32).max(1)
    }

    /// Lays out the label of an entry in a cell `w` wide.
    pub fn prepare_label(&mut self, id: &str, w: f64) {
        let full = self.selection.iter().any(|i| i == id);
        let name = self.name_of(id);
        let how = (full, w as i32);
        if !self.look.labels || self.labels.get(id).is_some_and(|(h, l)| *h == how && l.text == name) {
            return;
        }
        let lines = if full { usize::MAX } else { self.look.label_lines };
        let label = self.look.label(name, &self.look.font, w - 16.0, lines, Align::Center);
        self.labels.insert(id.to_string(), (how, label));
    }

    /// Lays out the size under an entry's name, when sizes are shown.
    pub fn prepare_size(&mut self, id: &str, w: f64) {
        let Some(text) = self.size_text(id) else {
            self.size_labels.remove(id);
            return;
        };
        if self.size_labels.get(id).is_some_and(|l| l.0 == text) {
            return;
        }
        let s = &self.settings.labels;
        let px = s.size * 0.85 * self.look.k;
        let font = Font::new(&label_font(&s.font).unwrap_or_else(|| "Segoe UI Variable Text".into()), px, s.weight, px * 1.28);
        let label = self.look.label(&text, &font, w - 16.0, 1, Align::Center);
        self.size_labels.insert(id.to_string(), (text, label));
    }

    /// The size goes right under the name.
    pub fn draw_size(&self, c: &mut Canvas, id: &str, cx: f64, y: f64, opacity: f64) {
        if let Some((_, l)) = self.size_labels.get(id).filter(|_| opacity > 0.004) {
            let name = self.labels.get(id).filter(|_| self.look.labels).map_or(0.0, |l| l.1.height() as f64 / self.look.k + 3.0);
            self.look.draw_label(c, l, cx, y + name, 0.8 * opacity);
        }
    }

    /// Asks for the pictures an entry needs.
    pub fn want_pictures(&mut self, id: &str, size: f64) {
        let (main, kids): (bool, Vec<String>) = match self.layout.folders.get(id) {
            Some(f) if f.lock.is_none() => (false, self.group_entries(f).into_iter().take(9).collect()),
            Some(_) => (false, Vec::new()),
            None => (true, Vec::new()),
        };
        let px = self.look.px(size);
        if main {
            self.want(id, px);
        }
        if !kids.is_empty() {
            let mini = self.mini_px(size, self.preview_of(id));
            for k in kids {
                self.want(&k, mini);
            }
        }
    }

    fn want(&mut self, id: &str, px: i32) {
        let Some(it) = self.item(id).cloned() else { return };
        // the user's own picture, else the icon pack's, else Windows'
        let file = if is_live(id) { None } else { self.layout.custom.get(real(id)).and_then(|c| c.icon.clone()).or_else(|| self.pack_icon(&it)) };
        let version = format!("{}-{}-{}-{}", it.icon_version, it.recycle_full.unwrap_or(false) as u8, self.icon_bust, file.as_deref().unwrap_or(""));
        self.icons.want(icon_key(id), px, &version, || file.map_or_else(|| Source::Item(it.parsing_name.clone()), Source::File));
    }

    /// The icon pack's picture of an item, by its name or (a shortcut) by what it points at.
    fn pack_icon(&mut self, it: &DesktopItem) -> Option<String> {
        self.settings.icons.pack.as_ref()?;
        if let Some(p) = self.pack.find(&visual::pack_names(it)) {
            return Some(p.to_string());
        }
        if it.ext != ".lnk" {
            return None;
        }
        let key = format!("{}|{}", it.id, it.modified);
        match self.stems.get(&key) {
            Some(stem) => self.pack.find(&[stem.as_deref()?]).map(str::to_string),
            None => {
                self.stems.insert(key.clone(), None);
                self.todo.push(Do::Stem { key, path: it.path.clone() });
                None
            }
        }
    }

    pub fn stem_found(&mut self, key: String, target: Option<String>) {
        if let Some(t) = target {
            self.stems.insert(key, Some(visual::stem_of(&t).to_string()));
            self.touch_all();
        }
    }

    fn preview_of(&self, folder: &str) -> usize {
        let own = self.layout.folders.get(folder).and_then(|f| f.look.as_ref()).and_then(|l| l.preview);
        own.unwrap_or(self.settings.folders.preview) as usize
    }

    pub fn group_box<'a>(&'a self, f: &VirtualFolder, size: f64) -> GroupBox<'a> {
        let s = &self.settings;
        let look = f.look.as_ref();
        let color = f.color.as_deref().or(s.folders.default_color.as_deref());
        let n = self.preview_of(&f.id);
        let mini = self.mini_px(size, n);
        let picture = |id: &String| {
            if is_folder_id(id) {
                Mini::Group
            } else {
                self.icons.peek(icon_key(id), mini).map_or(Mini::Empty, Mini::Icon)
            }
        };
        let marks = Marks {
            lock: f.lock.is_some().then(|| if self.hidden(&f.id) { Glyph::Lock } else { Glyph::LockOpen }),
            kind: match f.kind {
                Some(GroupKind::Smart) => Some(Glyph::Sparkles),
                Some(GroupKind::Live) => Some(Glyph::FolderSync),
                Some(GroupKind::Frequent) => Some(Glyph::Star),
                Some(GroupKind::Temp) => Some(Glyph::Hourglass),
                _ => None,
            },
            display: match f.display {
                Some(GroupDisplay::Stack) => Some(Glyph::Layers),
                Some(GroupDisplay::Tabs) => Some(Glyph::PanelTop),
                _ => None,
            },
            stale: if f.lock.is_some() { 0 } else { smart::stale_items(f, self.now()).len() },
        };
        GroupBox {
            tile: group_tile(
                color,
                look.and_then(|l| l.opacity).unwrap_or(s.transparency.folder_tile),
                &resolve_group_box(&s.group_box, look),
                self.accent(),
                self.look.theme.dark,
            ),
            radius: look.and_then(|l| l.radius).unwrap_or(s.folders.radius),
            n,
            minis: if f.lock.is_some() { Vec::new() } else { self.group_entries(f).iter().take(n * n).map(picture).collect() },
            marks,
        }
    }

    /// Only the icon or group box of an entry, its corner at `x`, `y` (CSS px of the canvas).
    pub fn draw_icon(&self, c: &mut Canvas, id: &str, x: f64, y: f64, size: f64) {
        let pic = match self.layout.folders.get(id) {
            Some(f) => Picture::Group(self.group_box(f, size)),
            None => Picture::Icon(self.icons.nearest(icon_key(id), self.look.px(size))),
        };
        scene::tile(c, &self.look, (x, y - scene::ICON_TOP, size, size), size, &pic, None, &Pose::REST);
    }

    pub fn draw_marquee(&self, c: &mut Canvas) {
        if let Some(m) = self.marquee {
            let r = self.look.rect(m.x, m.y, m.w, m.h);
            let radius = self.settings.selection.marquee_radius * self.look.k;
            c.fill_round(r, radius, Fill::Solid(scene::px(self.look.theme.selection.fade(0.18))));
            c.ring(r, radius, self.look.k.round().max(1.0), scene::px(self.look.theme.selection.fade(0.8)));
        }
    }

    /// "Open with <app>" under an app files are held over, kept inside the window.
    pub fn draw_app_label(&self, c: &mut Canvas, id: &str, cx: f64, y: f64) {
        let k = self.look.k;
        let text = crate::lang::t("Open with {}", "{} ile aç", "用 {} 打开").replace("{}", self.name_of(id));
        let font = Font::new("Segoe UI Variable Text", 12.0 * k, 600, 16.0 * k);
        let m = super::text::render(&text, &font, 400.0 * k, 1, Align::Center);
        let (w, h) = (m.w as f64 + 20.0 * k, m.h as f64 + 7.0 * k);
        let x = (cx * k - w / 2.0).clamp(10.0 * k, (self.w as f64 - w - 10.0 * k).max(10.0 * k)).round();
        let r = RectF::new(x, (y * k).round(), w, h);
        c.box_shadow(r, h / 2.0, 4.0 * k, 14.0 * k, super::paint::rgba(0, 0, 0, 0.35));
        c.fill_round(r, h / 2.0, Fill::Solid(scene::px(self.look.theme.accent)));
        c.text(&m, (x + 10.0 * k) as i32, (r.y + 3.0 * k) as i32, 0xffff_ffff);
    }

    /// Dots, lines or "2 / 3" for the pages of a monitor.
    pub fn draw_dots(&self, c: &mut Canvas, g: &GridInfo, fade: f64) {
        let Some((pill, marks)) = self.dots(g) else { return };
        let k = self.look.k;
        let at = |r: RectF| RectF::new(r.x * k, r.y * k, r.w * k, r.h * k);
        let p = at(pill);
        let numbers = self.settings.page_indicator.style == IndicatorStyle::Numbers;
        c.fill_round(p, p.w.min(p.h) / 2.0, Fill::Solid(super::paint::rgba(0, 0, 0, if numbers { 0.35 } else { 0.18 } * fade)));
        if numbers {
            let count = model::page_count(&self.layout, &g.monitor_id).max(self.page(&g.monitor_id) + 1);
            let text = format!("{} / {}", self.page(&g.monitor_id) + 1, count);
            let m = super::text::render(&text, &Font::new("Segoe UI Variable Text", 12.0 * k, 400, 18.0 * k), p.w, 1, Align::Center);
            c.text(&m, (p.x + (p.w - m.w as f64) / 2.0) as i32, (p.y + (p.h - m.h as f64) / 2.0) as i32, scene::px(super::settings::Rgba::new(255, 255, 255, fade)));
            return;
        }
        let pos = self.page_pos(&g.monitor_id);
        for (i, m) in marks.iter().enumerate() {
            let here = (1.0 - (i as f64 - pos).abs()).max(0.0);
            let grow = if self.settings.page_indicator.style == IndicatorStyle::Dots { 0.125 * here } else { 0.0 };
            let r = at(m.inset(-m.w * grow));
            let white = super::settings::Rgba::new(255, 255, 255, (0.45 + 0.55 * here) * fade);
            c.fill_round(r, r.w.min(r.h) / 2.0, Fill::Solid(scene::px(white)));
        }
    }
}

/// Whose picture an entry shows: one that only refers to an item has the item's.
pub fn icon_key(id: &str) -> &str {
    if is_live(id) { id } else { real(id) }
}
