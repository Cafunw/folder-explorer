//! Changing the layout: commit, undo / redo with the file operations that belong to them, and fitting
//! the layout to the files that are really on the desktop (src/desktop/store.ts).

use std::collections::HashMap;
use std::rc::Rc;

use super::desk::{Desk, Do, Rename};
use super::grid::{self, GridMap};
use super::types::*;
use super::{model, smart, DesktopItem};

const UNDO_MAX: usize = 100;
/// How long a place is kept for a file that is about to appear.
const EXPECT_MS: i64 = 20_000;

#[derive(Clone, Debug, PartialEq)]
pub enum FileOp {
    Recycle(Vec<String>),
    Rename { from: String, to: String },
    /// (from, to)
    Move(Vec<(String, String)>),
}

/// A layout as JSON: a tenth of the memory of the maps, and entries that follow each other share it.
#[derive(Clone)]
pub struct Snapshot(Rc<Vec<u8>>);

impl Snapshot {
    fn of(l: &Layout) -> Snapshot {
        Snapshot(Rc::new(serde_json::to_vec(l).unwrap_or_default()))
    }
    fn layout(&self) -> Option<Layout> {
        serde_json::from_slice(&self.0).ok()
    }
}

#[derive(Clone)]
pub struct Entry {
    before: Snapshot,
    after: Snapshot,
    pub op: Option<FileOp>,
}

/// Something on the desktop menu is about to create items (New ▸, Paste…).
struct NewItems {
    at: Option<Placement>,
    rename: bool,
    until: i64,
}

/// Where the icons were before the icon size started changing. Every size is laid out from there, so
/// going back to that size puts every icon back; dropped once anything else moves an icon.
struct SizeBase {
    placements: Map<Placement>,
    home: Map<Home>,
    grids: GridMap,
    shown: Map<Placement>,
}

#[derive(Default)]
pub struct History {
    undo: Vec<Entry>,
    redo: Vec<Entry>,
    /// an undo / redo with a file operation is running
    busy: bool,
    /// commits so far, to notice one made while a file operation ran
    count: u64,
    expected: HashMap<String, (Placement, i64)>,
    new_items: Option<NewItems>,
    last_new: Option<(String, i64)>,
    size_base: Option<SizeBase>,
}

impl Desk {
    /// Applies a user's change: undo entry, auto-arrange, save.
    pub fn commit(&mut self, next: Layout, op: Option<FileOp>, priority: &[String]) {
        let now = self.now();
        let mut after = next;
        // a new smart group / changed rule collects the matching loose items in the same undo step
        let groups = smart::smart_changed(&self.layout, &after);
        if !groups.is_empty() {
            if let Some(l) = smart::collect_smart(&after, &self.items, now, None, Some(&groups)) {
                after = l;
            }
        }
        if let Some(l) = model::drop_emptied_groups(&self.layout, &after, &self.grids, now) {
            after = l;
        }
        if self.settings.grid.auto_arrange {
            after = model::auto_arrange(&after, &self.grids, priority);
        }
        if after == self.layout && op.is_none() {
            return;
        }
        if let Some(l) = model::forget_homes(&self.layout, &after) {
            after = l;
        }
        let before = match self.history.undo.last() {
            Some(e) if e.after.layout().as_ref() == Some(&self.layout) => e.after.clone(),
            _ => Snapshot::of(&self.layout),
        };
        self.history.undo.push(Entry { before, after: Snapshot::of(&after), op });
        if self.history.undo.len() > UNDO_MAX {
            self.history.undo.remove(0);
        }
        self.history.redo.clear();
        self.history.count += 1;
        self.show_layout(after);
    }

    /// Replaces the layout without an undo entry.
    pub fn replace_layout(&mut self, next: Layout) {
        if next != self.layout {
            self.show_layout(next);
        }
    }

    fn show_layout(&mut self, next: Layout) {
        self.layout = next;
        self.after_layout();
        self.todo.push(Do::Save);
    }

    /// One step back (`undoing`) or forward. A file operation comes first, on a worker thread.
    pub fn step(&mut self, undoing: bool) {
        if self.history.busy {
            return;
        }
        let from = if undoing { &mut self.history.undo } else { &mut self.history.redo };
        let Some(e) = from.pop() else {
            if undoing {
                self.toast("Nothing to undo", "Geri alınacak bir şey yok");
            }
            return;
        };
        match e.op.clone() {
            Some(op) => {
                self.history.busy = true;
                self.todo.push(Do::FileStep { op, undoing, count: self.history.count });
                self.history.redo.push(e); // parked; `step_done` takes it back
            }
            None => self.finish_step(e, undoing, true, false),
        }
    }

    /// The file operation of a step is done (or failed).
    pub fn step_done(&mut self, undoing: bool, ok: bool, count: u64) {
        self.history.busy = false;
        // a change committed meanwhile cleared the redo stack, and with it the parked entry
        let meanwhile = self.history.count != count;
        if let Some(e) = self.history.redo.pop() {
            self.finish_step(e, undoing, ok, meanwhile);
        }
        self.todo.push(Do::Refresh);
    }

    fn finish_step(&mut self, e: Entry, undoing: bool, ok: bool, meanwhile: bool) {
        let target = if undoing { e.before.layout() } else { e.after.layout() };
        // back on the undo stack when redone or when its undo failed, else on the redo stack
        if ok != undoing {
            self.history.undo.push(e);
        } else if !meanwhile {
            self.history.redo.push(e);
        }
        if !ok {
            self.toast("That didn't work", "İşlem yapılamadı");
            return;
        }
        if let Some(mut l) = target.filter(|_| !meanwhile) {
            l.usage = std::mem::take(&mut self.layout.usage); // open counts can't be undone
            self.show_layout(l);
        }
        if undoing {
            self.toast("Undone", "Geri alındı");
        } else {
            self.toast("Redone", "Yinelendi");
        }
    }

    // ------------------------------------------------------------ items

    /// A file that is about to appear goes near `pl`.
    pub fn expect_item(&mut self, id: String, pl: Placement) {
        let until = self.now() + EXPECT_MS;
        self.history.expected.insert(id, (pl, until));
    }

    /// Whatever brand-new items appear next land near `at`; with `rename`, a single one is renamed.
    pub fn expect_new_items(&mut self, at: Option<Placement>, rename: bool) {
        self.history.new_items = Some(NewItems { at, rename, until: self.now() + EXPECT_MS });
    }

    /// Explorer wanted to rename what its New menu just made (in its hidden view): rename it here.
    pub fn rename_new_item(&mut self) {
        let now = self.now();
        match self.history.last_new.take().filter(|(_, at)| now - at < 10_000) {
            Some((id, _)) if self.layout.placements.contains_key(&id) => self.start_rename(&id),
            _ => {
                if let Some(n) = &mut self.history.new_items {
                    n.rename = true; // not here yet: rename it when it shows up
                }
            }
        }
    }

    /// The desktop's files changed: fit the layout to them.
    pub fn apply_items(&mut self, raw: Vec<DesktopItem>, renames: &[Rename]) {
        let first = self.items.is_empty();
        let before: Vec<String> = self.items.iter().map(|i| i.id.clone()).collect();
        self.set_items(raw);
        let now = self.now();
        let mut layout = None;
        if !renames.is_empty() {
            let pairs: Vec<(String, String)> = renames.iter().map(|r| (r.from.clone(), r.to.clone())).collect();
            layout = model::remap_ids(&self.layout, &pairs);
        }
        let base = layout.as_ref().unwrap_or(&self.layout);

        // brand-new items from the New menu / Paste land where the user right-clicked
        let mut rename = None;
        let mut places = Vec::new();
        if self.history.new_items.as_ref().is_some_and(|n| n.until > now) && !first {
            let known = |id: &str| before.iter().any(|b| b == id) || base.remembered.contains_key(id) || self.history.expected.contains_key(id);
            let fresh: Vec<String> = self.items.iter().filter(|i| !known(&i.id)).map(|i| i.id.clone()).collect();
            if !fresh.is_empty() {
                if let Some(n) = self.history.new_items.take() {
                    places.extend(n.at.iter().flat_map(|at| fresh.iter().map(|id| (id.clone(), at.clone()))));
                    if fresh.len() == 1 {
                        if n.rename {
                            rename = Some(fresh[0].clone());
                        } else {
                            self.history.last_new = Some((fresh[0].clone(), now));
                        }
                    }
                }
            }
        }
        for (id, at) in places {
            self.expect_item(id, at);
        }
        self.history.expected.retain(|_, (_, until)| *until > now);

        let base = layout.as_ref().unwrap_or(&self.layout);
        if !self.grids.is_empty() {
            let expected: HashMap<String, Placement> = self.history.expected.iter().map(|(id, (pl, _))| (id.clone(), pl.clone())).collect();
            // items that just appeared go into matching smart groups, unless the user put them somewhere
            let mut fresh = smart::new_item_ids(base, &self.items);
            fresh.retain(|id| !expected.contains_key(id));
            let mut next = model::reconcile(base, &self.items, &self.grids, Some(&expected), now);
            if !fresh.is_empty() {
                if let Some(l) = smart::collect_smart(&next, &self.items, now, Some(&fresh), None) {
                    next = l;
                }
            }
            if self.settings.grid.auto_arrange {
                next = model::auto_arrange(&next, &self.grids, &[]);
            }
            self.replace_layout(next);
        }
        let gone = |id: &String| self.item(id).is_none() && !self.layout.folders.contains_key(id) && !self.layout.headings.contains_key(id);
        let keep: Vec<String> = self.selection().iter().filter(|id| !gone(id)).cloned().collect();
        self.select(keep);
        if let Some(id) = rename.filter(|id| self.layout.placements.contains_key(id) && self.panel.is_none()) {
            self.start_rename(&id);
        }
    }

    // ------------------------------------------------------------ settings

    pub fn apply_settings(&mut self, s: Settings) {
        let (a, b) = (&self.settings.grid, &s.grid);
        let arranged = a.auto_arrange != b.auto_arrange;
        let resized = a != b || self.settings.labels.size != s.labels.size || self.settings.labels.show_size != s.labels.show_size;
        let icons = self.settings.behavior.show_system_icons != s.behavior.show_system_icons;
        if resized {
            let stale = |x: &SizeBase| arranged || x.shown != self.layout.placements;
            if self.history.size_base.as_ref().is_none_or(stale) {
                self.history.size_base = Some(SizeBase {
                    placements: self.layout.placements.clone(),
                    home: self.layout.home.clone(),
                    grids: self.grids.clone(),
                    shown: self.layout.placements.clone(),
                });
            }
        }
        self.set_settings(s);
        if resized {
            if let Some(x) = &self.history.size_base {
                let base = Layout { placements: x.placements.clone(), home: x.home.clone(), ..self.layout.clone() };
                let next = model::anchor_to_edges(&base, &x.grids, &self.grids).unwrap_or(base);
                self.replace_layout(next);
            }
        }
        if resized || icons {
            let raw = self.raw_items();
            self.apply_items(raw, &[]);
        }
        if let Some(x) = self.history.size_base.as_mut().filter(|_| resized) {
            x.shown = self.layout.placements.clone();
        }
    }

    /// Monitors, resolution or scaling changed.
    pub fn apply_env(&mut self, env: super::Environment, size: (i32, i32)) {
        self.history.size_base = None;
        self.set_env(env, size);
        let raw = self.raw_items();
        self.apply_items(raw, &[]);
    }

    /// The cell under a point of the window (CSS px).
    pub fn cell_under(&self, x: f64, y: f64) -> Option<Placement> {
        let g = grid::grid_at(&self.grids, x, y)?;
        let (c, r) = grid::cell_at(g, x - g.left, y - g.top);
        Some(Placement::new(&g.monitor_id, self.page(&g.monitor_id), c, r))
    }
}
