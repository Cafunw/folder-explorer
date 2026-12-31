//! What a group shows: its own children, a tab's, the most used items or the files of a real folder
//! (GroupContent.tsx, live.ts, locks.ts, `usePanelContent` in FolderPanel.tsx). The last two are no
//! children, so their entries have ids of their own: a mark in front of the item's id.

use std::collections::HashMap;

use super::desk::{Desk, Do};
use super::model::{self, FolderPatch, FolderSpot};
use super::smart::{self, Tab, DEFAULT_FREQUENT_LIMIT, DEFAULT_TEMP_DAYS, GENERAL_TAB};
use super::types::*;
use super::{blocks, kinds, DesktopItem};
use crate::lang::t;

/// An item shown a second time (a "most used" group only refers to it).
pub const REF: char = '\u{2}';
/// A file of a live group's folder; not on the desktop.
pub const LIVE: char = '\u{3}';
/// A group locks itself again this long after it was closed.
const RELOCK_MS: i64 = 5 * 60_000;
const DAY_MS: f64 = 24.0 * 3600.0 * 1000.0;

/// The id without its mark.
pub fn real(id: &str) -> &str {
    id.strip_prefix([REF, LIVE]).unwrap_or(id)
}

pub fn is_live(id: &str) -> bool {
    id.starts_with(LIVE)
}

/// Only shown here: it can't be moved, and the layout doesn't know it.
pub fn is_only_shown(id: &str) -> bool {
    id.starts_with([REF, LIVE])
}

pub fn dir_key(dir: &str) -> String {
    dir.replace('/', "\\").trim_end_matches('\\').to_lowercase()
}

/// A real folder some live group shows.
#[derive(Default)]
pub struct Dir {
    items: Vec<DesktopItem>,
    index: HashMap<String, usize>,
    loaded: bool,
    failed: bool,
}

/// A file of one of these folders.
pub fn in_dirs<'a>(dirs: &'a HashMap<String, Dir>, id: &str) -> Option<&'a DesktopItem> {
    dirs.values().find_map(|d| d.index.get(id).map(|&n| &d.items[n]))
}

/// What goes on once a group is unlocked.
#[derive(Clone, Debug, PartialEq)]
pub enum Then {
    Open(String),
    /// from inside an open group
    Enter(String),
    /// it shows what is in it where it is
    Show,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Content {
    /// the group a drop among the entries goes into: an open tab may be a group of its own
    pub grid: String,
    pub entries: Vec<String>,
    /// the entries are only some of that group's children (the "General" tab)
    pub loose: bool,
    pub tabs: Vec<Tab>,
    pub tab: String,
    pub read_only: bool,
    /// a locked group's tab
    pub hidden: Option<String>,
    /// entries of a temporary group that are past their days
    pub stale: usize,
    /// the real folder of a live group
    pub source: Option<String>,
}

impl Desk {
    // ------------------------------------------------------------ entries

    /// What a group lists now, as ids.
    pub fn group_entries(&self, f: &VirtualFolder) -> Vec<String> {
        match f.kind {
            Some(GroupKind::Frequent) => {
                let there = |id: &str| self.item(id).is_some();
                let ids = smart::frequent_items(&self.layout, there, f.limit.unwrap_or(DEFAULT_FREQUENT_LIMIT), self.now());
                ids.into_iter().map(|i| format!("{REF}{i}")).collect()
            }
            Some(GroupKind::Live) => {
                let dir = f.source.as_deref().and_then(|s| self.dirs.get(&dir_key(s)));
                dir.map(|d| d.items.iter().map(|i| format!("{LIVE}{}", i.id)).collect()).unwrap_or_default()
            }
            _ => f.children.clone(),
        }
    }

    pub fn content(&self, id: &str) -> Content {
        let Some(f) = self.layout.folders.get(id) else { return Content::default() };
        let tabbed = f.display == Some(GroupDisplay::Tabs) && model::holds_children(f);
        let tabs = if tabbed { smart::tabs_of(&self.layout, id) } else { Vec::new() };
        let tab = if tabbed { smart::active_tab_of(&self.layout, id) } else { String::new() };
        let open = tabs.iter().find(|t| t.id == tab);
        let grid = open.and_then(|t| t.folder_id.clone()).unwrap_or_else(|| id.to_string());
        let Some(view) = self.layout.folders.get(&grid) else { return Content::default() };
        let hidden = (grid != id && self.hidden(&grid)).then(|| grid.clone());
        let loose = open.is_some_and(|t| t.folder_id.is_none());
        let entries = match open {
            _ if hidden.is_some() => Vec::new(),
            Some(t) if loose => t.items.clone(),
            _ => self.group_entries(view),
        };
        Content {
            entries,
            loose,
            tab,
            read_only: !model::holds_children(view),
            stale: smart::stale_items(view, self.now()).len(),
            source: view.source.clone().filter(|_| view.kind == Some(GroupKind::Live) && hidden.is_none()),
            hidden,
            grid,
            tabs,
        }
    }

    /// The words in an empty group.
    pub fn empty_text(&self, c: &Content) -> &'static str {
        let Some(f) = self.layout.folders.get(&c.grid) else { return "" };
        match f.kind {
            Some(GroupKind::Frequent) => t("You haven't opened anything yet.\nItems you open show up here.", "Henüz bir şey açmadın.\nAçtığın öğeler burada görünür.", "你还没有打开过任何东西。\n打开过的项目会显示在这里。"),
            Some(GroupKind::Live) => match f.source.as_deref().map(|s| self.dirs.get(&dir_key(s))) {
                None => t("Choose a folder for this group first", "Önce bu gruba bir klasör seç", "请先为这个分组选择一个文件夹"),
                Some(Some(d)) if d.failed => t("Folder not found", "Klasör bulunamadı", "找不到文件夹"),
                Some(Some(d)) if d.loaded => t("This folder is empty", "Bu klasör boş", "这个文件夹是空的"),
                _ => t("Loading…", "Yükleniyor…", "正在加载…"),
            },
            _ if !c.tabs.is_empty() => t("This tab is empty.\nDrag icons here or onto the tab's name.", "Bu sekme boş.\nSimgeleri buraya ya da sekmenin adına sürükle.", "这个标签页是空的。\n把图标拖到这里或标签页名称上。"),
            _ => t("This group is empty.\nDrag icons here.", "Bu grup boş.\nSimgeleri buraya sürükle.", "这个分组是空的。\n把图标拖到这里。"),
        }
    }

    // ------------------------------------------------------------ real folders

    pub fn live_item(&self, id: &str) -> Option<&DesktopItem> {
        in_dirs(&self.dirs, id)
    }

    /// Watches the folders of the live groups there are now, and no others.
    pub fn sync_dirs(&mut self) {
        let wanted: HashMap<String, String> = self
            .layout
            .folders
            .values()
            .filter(|f| f.kind == Some(GroupKind::Live))
            .filter_map(|f| f.source.clone())
            .map(|s| (dir_key(&s), s))
            .collect();
        let gone: Vec<String> = self.dirs.keys().filter(|k| !wanted.contains_key(*k)).cloned().collect();
        for k in gone {
            self.dirs.remove(&k);
            self.todo.push(Do::Unwatch(k));
        }
        for (k, dir) in wanted {
            if let std::collections::hash_map::Entry::Vacant(e) = self.dirs.entry(k) {
                e.insert(Dir::default());
                self.todo.push(Do::Watch(dir));
            }
        }
    }

    /// A watched folder was read; None = it isn't there.
    pub fn dir_listed(&mut self, dir: &str, items: Option<Vec<DesktopItem>>) {
        let Some(d) = self.dirs.get_mut(&dir_key(dir)) else { return };
        let failed = items.is_none();
        let items = items.unwrap_or_default();
        let index = items.iter().enumerate().map(|(n, i)| (i.id.clone(), n)).collect();
        *d = Dir { items, index, loaded: true, failed };
        self.after_layout();
        let keep = self.selection().iter().filter(|i| !is_live(i) || self.item(i).is_some()).cloned().collect();
        self.select(keep);
    }

    // ------------------------------------------------------------ locks

    /// What is in the group must not be seen now.
    pub fn hidden(&self, id: &str) -> bool {
        self.layout.folders.get(id).is_some_and(|f| f.lock.is_some()) && !self.unlocked.contains_key(id)
    }

    /// The first locked group on the way to `id`, itself included.
    pub fn locked_on_path(&self, id: &str) -> Option<String> {
        model::folder_path(&self.layout, id).into_iter().find(|f| self.hidden(f))
    }

    pub fn ask_unlock(&mut self, id: &str, then: Then) {
        self.after_unlock = Some((id.to_string(), then));
        self.todo.push(Do::Unlock(id.to_string()));
    }

    /// Windows Hello or the PIN was right.
    pub fn was_unlocked(&mut self, id: &str) {
        self.unlocked.insert(id.to_string(), Some(self.now() + RELOCK_MS));
        self.touch_all();
        if self.panel.is_some() {
            self.todo.push(Do::PanelChanged);
        }
        match self.after_unlock.take().filter(|(of, _)| of == id) {
            Some((_, Then::Open(f))) => self.open_folder(&f),
            Some((_, Then::Enter(f))) => self.panel_enter(&f),
            _ => {}
        }
    }

    /// Open groups stay unlocked; closed ones for a few minutes more.
    pub fn hold_locks(&mut self) {
        let open = self.panel.as_ref().map(|p| p.stack.clone()).unwrap_or_default();
        let later = self.now() + RELOCK_MS;
        for (id, until) in &mut self.unlocked {
            *until = if open.contains(id) { None } else { Some(until.unwrap_or(later)) };
        }
    }

    // ------------------------------------------------------------ time

    /// When something changes by itself: an item gets too old for a temporary group, a group locks again,
    /// day turns into night.
    pub fn next_wake(&self) -> Option<i64> {
        let now = self.now();
        let expiry = |f: &VirtualFolder| {
            let ms = (f.temp_days.unwrap_or(DEFAULT_TEMP_DAYS) * DAY_MS) as i64;
            f.added.iter().flat_map(|a| a.values()).map(|at| at + ms + 1).filter(|at| *at > now).min()
        };
        let temp = self.layout.folders.values().filter(|f| f.kind == Some(GroupKind::Temp)).filter_map(expiry).min();
        let relock = self.unlocked.values().flatten().copied().min();
        [temp, relock, self.next_switch()].into_iter().flatten().min()
    }

    /// `next_wake` came.
    pub fn woke(&mut self) {
        let now = self.now();
        self.unlocked.retain(|_, until| until.is_none_or(|u| u > now));
        self.touch_all();
        if self.panel.is_some() {
            self.todo.push(Do::PanelChanged);
        }
    }

    // ------------------------------------------------------------ tabs, archive, new groups

    pub fn open_tab(&mut self, tab: &str) {
        let Some(owner) = self.panel_folder().map(str::to_string) else { return };
        if let Some(l) = smart::set_active_tab(&self.layout, &owner, tab) {
            self.select(Vec::new());
            if let Some(p) = &mut self.panel {
                p.scroll = 0.0;
            }
            self.replace_layout(l);
        }
    }

    pub fn add_tab(&mut self) {
        let Some(owner) = self.panel_folder().map(str::to_string) else { return };
        let spot = FolderSpot::Folder { folder_id: &owner, index: None };
        let (l, id) = model::create_folder_at(&self.layout, &self.grids, spot, t("New tab", "Yeni sekme", "新建标签页"), None, &[], self.now());
        let l = smart::set_active_tab(&l, &owner, &id).unwrap_or(l);
        self.commit(l, None, &[]);
        self.start_rename(&id);
    }

    /// The name on a tab.
    pub fn tab_name<'a>(&'a self, tab: &'a Tab) -> &'a str {
        match &tab.folder_id {
            Some(f) => self.name_of(f),
            None => {
                debug_assert_eq!(tab.id, GENERAL_TAB);
                t("General", "Genel", "通用")
            }
        }
    }

    /// Moves what is too old in a temporary group into its archive group next to it.
    pub fn archive_stale(&mut self, id: &str) {
        let now = self.now();
        let Some(f) = self.layout.folders.get(id) else { return };
        let stale = smart::stale_items(f, now);
        if stale.is_empty() {
            return;
        }
        let name = t("Archive", "Arşiv", "归档");
        let parent = model::parent_map(&self.layout).get(id).map(|p| p.to_string());
        let (mut next, archive) = match kinds::archive_group(&self.layout, id, parent.as_deref(), name) {
            Some(a) => (self.layout.clone(), a),
            None => {
                let color = self.settings.folders.default_color.clone();
                let place = self.layout.placements.get(id).cloned();
                let spot = match (&parent, &place) {
                    (Some(p), _) => {
                        let at = self.layout.folders.get(p).and_then(|f| f.children.iter().position(|c| c == id));
                        FolderSpot::Folder { folder_id: p, index: at.map(|i| i + 1) }
                    }
                    (None, Some(pl)) => FolderSpot::Cell(pl),
                    _ => return,
                };
                model::create_folder_at(&self.layout, &self.grids, spot, name, color.as_deref(), &[], now)
            }
        };
        if let Some(l) = model::move_into_folder(&next, &stale, &archive, None, now) {
            next = l;
        }
        if let Some(f) = next.folders.get_mut(id) {
            f.archive_id = Some(archive);
        }
        self.commit(next, None, &[]);
        let n = stale.len();
        self.todo.push(Do::Toast(match crate::lang::t("en", "tr", "zh") {
            "tr" => format!("{n} öğe Arşiv grubuna taşındı. Ctrl+Z geri getirir."),
            "zh" => format!("{n} 个项目已移到归档分组。Ctrl+Z 可以恢复。"),
            _ =>
                format!("{n} {} moved to the Archive group. Ctrl+Z brings it back.", if n == 1 { "item" } else { "items" }),
        }));
    }

    /// New ▸ Smart group / Live folder / Most used. The first two ask for what they need at once.
    pub fn new_kind(&mut self, cell: Option<Placement>, kind: GroupKind) {
        let at = cell.unwrap_or_else(|| self.free_cell((1, 1)));
        let name = match kind {
            GroupKind::Smart => t("Smart group", "Akıllı grup", "智能分组"),
            GroupKind::Live => t("Live folder", "Canlı klasör", "实时文件夹"),
            _ => t("Most used", "En çok kullanılanlar", "最常用"),
        };
        let (color, now) = (self.settings.folders.default_color.clone(), self.now());
        let (l, id) = model::create_folder_at(&self.layout, &self.grids, FolderSpot::Cell(&at), name, color.as_deref(), &[], now);
        let rule = (kind == GroupKind::Smart).then(|| Some(SmartRule { all: true, conditions: Vec::new() }));
        let l = model::update_folder(&l, &self.grids, &id, &FolderPatch { kind: Some(Some(kind)), rule, ..Default::default() }, now).unwrap_or(l);
        self.commit(l, None, &[]);
        self.select(vec![id.clone()]);
        match kind {
            GroupKind::Smart => self.todo.push(Do::Customize { id, focus: "rule" }),
            GroupKind::Live => self.todo.push(Do::Customize { id, focus: "source" }),
            _ => {}
        }
    }

    // ------------------------------------------------------------ headings

    pub fn new_heading(&mut self, cell: Option<Placement>, style: HeadingStyle) {
        let asked = cell.is_some();
        let at = cell.unwrap_or_else(|| self.free_cell((blocks::HEADING_WIDTH, 1)));
        let (l, id) = blocks::create_heading_near(&self.layout, &self.grids, &at, style);
        self.commit(l, None, &[]);
        self.select(vec![id.clone()]);
        if asked {
            self.start_rename(&id);
        }
    }
}
