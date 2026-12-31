//! What keys, menus, the tray and the other windows ask of the desktop (actions.ts, interaction.ts).

use super::desk::{Desk, Do};
use super::grid::{self, GridInfo};
use super::input::{self, CellRect, Dir};
use super::model::{self, SortInfo, SortKey};
use super::shortcuts::{match_shortcut, KeyPress, Scope};
use super::types::*;
use super::{blocks, DesktopItem};
use crate::ctxmenu::OwnItem;
use crate::lang::t;

/// StrCmpLogicalW: how Explorer orders names ("2" before "10").
fn by_name(a: &str, b: &str) -> std::cmp::Ordering {
    use windows::core::HSTRING;
    unsafe { windows::Win32::UI::Shell::StrCmpLogicalW(&HSTRING::from(a), &HSTRING::from(b)) }.cmp(&0)
}

fn entry(id: &str, text: &str) -> OwnItem {
    OwnItem { id: id.into(), text: text.into(), ..Default::default() }
}

/// Right-click menu of a heading or divider.
pub fn heading_menu(h: &Heading) -> Vec<OwnItem> {
    let choice = |id: &str, text: &str, on: bool| OwnItem { radio: true, checked: on, ..entry(id, text) };
    let (title, centred) = (h.style == HeadingStyle::Title, h.align == HeadingAlign::Center);
    let mut menu = vec![
        entry("edit", t("Edit", "Düzenle", "编辑")),
        OwnItem { items: vec![choice("left", t("Left", "Sol", "左"), !centred), choice("center", t("Center", "Orta", "居中"), centred)], ..entry("align", t("Align", "Hizala", "对齐")) },
        OwnItem { items: vec![choice("title", t("Heading", "Başlık", "标题"), title), choice("divider", t("Divider", "Ayraç", "分隔线"), !title)], ..entry("style", t("Style", "Biçim", "样式")) },
    ];
    if title {
        menu.push(OwnItem { checked: h.underline == Some(true), ..entry("underline", t("Underline", "Altı çizili", "下划线")) });
    }
    menu.push(OwnItem { sep: true, ..Default::default() });
    menu.push(entry("delete", t("Delete", "Sil", "删除")));
    menu
}

/// Right-click menu of a group.
pub fn group_menu(fence: bool, collapsed: bool) -> Vec<OwnItem> {
    vec![
        match (fence, collapsed) {
            (false, _) => entry("open", t("Open", "Aç", "打开")),
            (true, true) => entry("collapse", t("Expand", "Genişlet", "展开")),
            (true, false) => entry("collapse", t("Collapse", "Daralt", "折叠")),
        },
        entry("rename", t("Rename", "Yeniden adlandır", "重命名")),
        entry("settings", t("Customize…", "Özelleştir…", "自定义…")),
        OwnItem { sep: true, ..Default::default() },
        entry("dissolve", if fence { t("Dissolve fence", "Kutuyu dağıt", "解散围栏") } else { t("Ungroup", "Grubu dağıt", "取消分组") }),
        entry("delete", t("Delete with its contents", "İçindekilerle birlikte sil", "连同内容一起删除")),
    ]
}

impl Desk {
    // ------------------------------------------------------------ keyboard

    /// True = the key did something.
    pub fn key(&mut self, e: &KeyPress, pointer: (f64, f64)) -> bool {
        let Some(hit) = match_shortcut(e, Scope::Desktop, &self.settings.shortcuts, !self.selection().is_empty()) else { return false };
        let one = match self.selection() {
            [id] => Some(id.clone()),
            _ => None,
        };
        match hit.id {
            "back" => self.back(),
            "undo" => self.step(true),
            "redo" => self.step(false),
            "selectAll" => self.select_page(),
            "open" => self.open_selected(),
            "rename" => {
                if let Some(id) = one {
                    self.start_rename(&id);
                }
            }
            "delete" | "deleteForGood" => {
                if !self.selection().is_empty() {
                    self.delete(self.selection().to_vec(), hit.id == "deleteForGood");
                }
            }
            "refresh" => self.refresh_icons(),
            "newGroup" => {
                self.close_panel();
                self.new_group(None);
            }
            "palette" => {
                self.close_panel();
                self.todo.push(Do::Search(">".into()));
            }
            "copy" | "cut" | "copyPath" | "properties" => self.on_files(hit.id),
            "paste" => {
                if self.panel.is_none() {
                    let at = self.cell_under(pointer.0, pointer.1);
                    self.expect_new_items(at);
                    self.todo.push(Do::Paste);
                }
            }
            "menu" => {
                let at = self.selection().last().and_then(|id| self.icon_box(id)).map(|b| (b.x + b.w / 2.0, b.y + b.h / 2.0));
                let (x, y) = at.unwrap_or(pointer);
                self.right_click(x, y, false);
            }
            "customize" => {
                if let Some(id) = one {
                    self.todo.push(Do::Dialog { kind: "customize", id });
                }
            }
            "quickLook" => {
                if let Some(id) = self.selection().first().cloned().filter(|_| self.settings.behavior.quick_look) {
                    self.todo.push(Do::Dialog { kind: "quicklook", id });
                }
            }
            _ => return self.walk(hit.id, hit.shift, pointer),
        }
        true
    }

    /// Cut, copy, copy path, properties of the selected files.
    fn on_files(&mut self, what: &'static str) {
        let system_too = what == "properties";
        let paths: Vec<String> = self.selection().iter().filter_map(|i| self.item(i)).filter(|i| system_too || i.kind != "system").map(|i| i.path.clone()).collect();
        if !paths.is_empty() {
            self.todo.push(Do::Files { what, paths });
        }
    }

    /// Arrows, Home / End and Page Up / Down.
    fn walk(&mut self, id: &str, shift: bool, pointer: (f64, f64)) -> bool {
        let dir = match id {
            "navUp" => Some(Dir::Up),
            "navDown" => Some(Dir::Down),
            "navLeft" => Some(Dir::Left),
            "navRight" => Some(Dir::Right),
            _ => None,
        };
        let edge = match id {
            "navFirst" => Some(true),
            "navLast" => Some(false),
            _ => None,
        };
        let turn = match id {
            "pagePrev" => -1,
            "pageNext" => 1,
            _ => 0,
        };
        if dir.is_none() && edge.is_none() && turn == 0 {
            return false;
        }
        if self.panel.is_some() {
            self.walk_panel(dir, edge, shift);
            return true;
        }
        if !self.settings.behavior.show_icons {
            return false;
        }
        if let Some((fence, id)) = self.focused_in_fence().filter(|_| turn == 0) {
            self.walk_fence(&fence, &id, dir, edge, shift);
            return true;
        }
        let cur = self.focus.clone().filter(|f| self.selection().contains(f)).or_else(|| self.selection().last().cloned()).filter(|c| self.layout.placements.contains_key(c));
        let at = cur.as_ref().map(|c| self.layout.placements[c].clone());
        let grid = at.as_ref().and_then(|p| self.grids.get(&p.m)).or_else(|| grid::grid_at(&self.grids, pointer.0, pointer.1));
        let Some((m, cols)) = grid.map(|g: &GridInfo| (g.monitor_id.clone(), g.cols)) else { return true };
        let page = at.as_ref().map_or(self.page(&m), |p| p.p);
        if turn != 0 {
            self.turn_page(&m, turn);
            return true;
        }
        let rects = self.page_rects(&m, page);
        let Some((cur, at)) = cur.zip(at) else {
            match input::first_last(&rects, edge != Some(false)).map(|r| r.id.clone()) {
                Some(id) => self.focus_on(id, false, &rects),
                None if matches!(dir, Some(Dir::Left | Dir::Right)) => self.turn_page(&m, if dir == Some(Dir::Right) { 1 } else { -1 }),
                None => {}
            }
            return true;
        };
        if dir == Some(Dir::Down) && !shift {
            // into the fence
            if let Some(first) = self.walkable(&cur).first().cloned() {
                self.focus_on(first, false, &[]);
                self.reveal_in_fence(&cur, 0);
                return true;
            }
        }
        let from = CellRect { id: cur, c: at.c, r: at.r, w: at.cols(), h: at.rows() };
        let next = match (edge, dir) {
            (Some(first), _) => input::first_last(&rects, first).map(|r| r.id.clone()),
            (None, Some(d)) => input::neighbour(&rects, &from, d).map(|r| r.id.clone()),
            _ => None,
        };
        if let Some(id) = next {
            self.focus_on(id, shift, &rects);
        } else if let Some(d @ (Dir::Left | Dir::Right)) = dir.filter(|_| !shift) {
            // past the page edge: the nearest entry of the next page
            let to = page + if d == Dir::Right { 1 } else { -1 };
            let there = self.page_rects(&m, to);
            let start = CellRect::cells(if d == Dir::Right { -1 } else { cols }, from.r, 1, from.h);
            if let Some(id) = input::neighbour(&there, &start, d).map(|r| r.id.clone()) {
                self.set_page(&m, to);
                self.focus_on(id, false, &there);
            }
        }
        true
    }

    /// The entries the arrows walk through in an open fence.
    fn walkable(&self, id: &str) -> Vec<String> {
        let open = blocks::is_fence(&self.layout, id) && self.layout.folders.get(id).is_some_and(|f| f.collapsed != Some(true));
        if open { self.fence_entries(id) } else { Vec::new() }
    }

    /// The selected entry in a fence the arrows go on from.
    fn focused_in_fence(&self) -> Option<(String, String)> {
        let cur = self.focus.as_ref().filter(|f| self.selection().contains(f)).or_else(|| self.selection().last())?;
        let fence = self.place_of(cur)?.0.strip_prefix(super::fence::FENCE_PLACE)?;
        Some((fence.to_string(), cur.clone()))
    }

    fn walk_fence(&mut self, fence: &str, cur: &str, dir: Option<Dir>, edge: Option<bool>, shift: bool) {
        let list = self.walkable(fence);
        let cols = self.fence_view(fence).map_or(1, |v| v.geo.cols.max(1) as usize);
        let Some(i) = list.iter().position(|c| c == cur) else { return self.focus_on(fence.to_string(), false, &[]) };
        let next = match (edge, dir) {
            (Some(first), _) => Some(if first { 0 } else { list.len() - 1 }),
            (None, Some(d)) => input::grid_step(i, list.len(), cols, d),
            _ => None,
        };
        if let Some(n) = next {
            let a = self.anchor.as_ref().filter(|_| shift).and_then(|a| list.iter().position(|c| c == a));
            if a.is_none() {
                self.anchor = Some(list[n].clone());
            }
            self.select(a.map_or_else(|| vec![list[n].clone()], |a| input::list_range(&list, a, n)));
            self.focus = Some(list[n].clone());
            return self.reveal_in_fence(fence, n);
        }
        // past an edge: up is the fence itself, the others its neighbours
        self.focus_on(fence.to_string(), false, &[]);
        if matches!(dir, Some(Dir::Left | Dir::Right | Dir::Down)) && i + 1 >= list.len().saturating_sub(cols) || matches!(dir, Some(Dir::Left | Dir::Right)) {
            let Some(at) = self.layout.placements.get(fence).cloned() else { return };
            let rects = self.page_rects(&at.m, at.p);
            let from = CellRect { id: fence.to_string(), c: at.c, r: at.r, w: at.cols(), h: at.rows() };
            if let Some(id) = dir.and_then(|d| input::neighbour(&rects, &from, d)).map(|r| r.id.clone()) {
                self.focus_on(id, false, &rects);
            }
        }
    }

    fn page_rects(&self, m: &str, page: i32) -> Vec<CellRect> {
        let on = self.layout.placements.iter().filter(|(_, p)| p.m == m && p.p == page);
        on.map(|(id, p)| CellRect { id: id.clone(), c: p.c, r: p.r, w: p.cols(), h: p.rows() }).collect()
    }

    /// Selects `id`; with Shift the box from where the selection began.
    fn focus_on(&mut self, id: String, shift: bool, rects: &[CellRect]) {
        let find = |id: &str| rects.iter().find(|r| r.id == id);
        if !shift {
            self.anchor = Some(id.clone());
        } else if self.anchor.as_ref().is_none_or(|a| !self.selection().contains(a)) {
            self.anchor = self.selection().first().cloned();
        }
        let range = self.anchor.as_deref().filter(|_| shift).and_then(find).zip(find(&id)).map(|(a, b)| input::range_ids(rects, a, b));
        self.select(range.unwrap_or_else(|| vec![id.clone()]));
        self.focus = Some(id);
    }

    fn walk_panel(&mut self, dir: Option<Dir>, edge: Option<bool>, shift: bool) {
        if self.fan().is_some() {
            return;
        }
        let list = self.panel_entries();
        let Some(g) = self.panel_geometry().filter(|_| !list.is_empty()) else { return };
        let cur = self.focus.as_ref().filter(|f| self.selection().contains(f)).and_then(|f| list.iter().position(|i| i == f));
        let cur = cur.or_else(|| list.iter().position(|i| self.selection().contains(i)));
        let next = match (cur, edge, dir) {
            (_, Some(false), _) => list.len() - 1,
            (None, ..) | (_, Some(true), _) => 0,
            (Some(i), None, Some(d)) => match input::grid_step(i, list.len(), g.cols, d) {
                Some(n) => n,
                None => return,
            },
            _ => return,
        };
        if !shift {
            self.anchor = Some(list[next].clone());
        }
        let a = self.anchor.as_ref().filter(|_| shift).and_then(|a| list.iter().position(|i| i == a));
        self.select(a.map_or_else(|| vec![list[next].clone()], |a| input::list_range(&list, a, next)));
        self.focus = Some(list[next].clone());
        // keep it in sight
        let (_, y) = g.slot(next, self.panel.as_ref().map_or(0.0, |p| p.scroll));
        let body = g.body();
        let off = (y - 16.0 - body.y).min(0.0) + (y + g.cell_h + 16.0 - body.y - body.h).max(0.0);
        if off != 0.0 {
            self.panel_scroll(off);
        }
    }

    // ------------------------------------------------------------ pages and size

    pub fn turn_page(&mut self, monitor: &str, by: i32) {
        let next = self.page(monitor) + by;
        if (0..model::page_count(&self.layout, monitor)).contains(&next) {
            self.select(Vec::new());
            self.set_page(monitor, next);
        }
    }

    /// The wheel: pages, the open group's scrolling, or with Ctrl the icon size. `px` like a browser's
    /// deltaY (down = positive).
    pub fn wheel(&mut self, px: f64, ctrl: bool, at: (f64, f64)) {
        if ctrl && self.settings.behavior.ctrl_wheel_zoom {
            if self.dragging() {
                return;
            }
            let now = self.now();
            if now - self.zoom.1 > 400 {
                self.zoom.0 = self.settings.grid.icon_scale;
            }
            self.zoom = (input::zoom_by(self.zoom.0, px), now);
            let k = input::round_scale(self.zoom.0);
            if k != self.settings.grid.icon_scale {
                let mut s = self.settings.clone();
                s.grid.icon_scale = k;
                self.change_settings(s);
            }
            return;
        }
        if self.panel.is_some() {
            return self.panel_scroll(px);
        }
        let over = self.block_at(at.0, at.1).filter(|b| b.1 == super::fence::Part::Body || b.1 == super::fence::Part::Resize);
        if over.is_some_and(|(id, _)| self.fence_scroll(&id, px)) {
            return;
        }
        let now = self.now();
        if self.dragging() || self.moving_block() || now < self.wheel_until {
            return;
        }
        self.wheel_sum += px;
        if self.wheel_sum.abs() >= 60.0 {
            let by = if self.wheel_sum > 0.0 { 1 } else { -1 };
            self.wheel_sum = 0.0;
            if let Some(m) = grid::grid_at(&self.grids, at.0, at.1).map(|g| g.monitor_id.clone()) {
                let before = self.page(&m);
                self.turn_page(&m, by);
                if self.page(&m) != before {
                    self.wheel_until = now + 420;
                }
            }
        }
    }

    /// Settings changed here: show them now, save them (and tell the other windows) soon.
    pub fn change_settings(&mut self, s: Settings) {
        self.apply_settings(s);
        self.todo.push(Do::SaveSettings);
    }

    pub fn refresh_icons(&mut self) {
        self.icon_bust += 1;
        self.touch_all();
        self.todo.push(Do::Refresh);
    }

    // ------------------------------------------------------------ menus

    /// Our entries of the desktop menu, the tray menu and the palette. False = not one of them.
    pub fn action(&mut self, id: &str, cell: Option<Placement>) -> bool {
        match id {
            "renameNew" => self.rename_new_item(),
            "newgroup" | "new-group" => self.new_group(cell),
            "newfence" => {
                let at = cell.clone().unwrap_or_else(|| self.free_cell(model::DEFAULT_FENCE_SIZE));
                let (l, id) = blocks::create_fence_at(&self.layout, &self.grids, &at, t("New fence", "Yeni kutu", "新建围栏"), self.settings.folders.default_color.as_deref());
                self.commit(l, None, &[]);
                self.select(vec![id.clone()]);
                if cell.is_some() {
                    self.start_rename(&id);
                }
            }
            "newsmart" => self.new_kind(cell, GroupKind::Smart),
            "newlive" => self.new_kind(cell, GroupKind::Live),
            "newfrequent" => self.new_kind(cell, GroupKind::Frequent),
            "newheading" => self.new_heading(cell, HeadingStyle::Title),
            "newdivider" => self.new_heading(cell, HeadingStyle::Divider),
            "editicons" => {
                self.close_panel();
                self.enter_editing();
            }
            "add-app" | "addapp" => {
                self.close_panel();
                self.todo.push(Do::Dialog { kind: "addApp", id: String::new() });
            }
            "refresh" => self.refresh_icons(),
            "undo" => self.step(true),
            "redo" => self.step(false),
            "toggle-lock" => {
                let mut s = self.settings.clone();
                s.behavior.lock_layout = !s.behavior.lock_layout;
                self.change_settings(s);
            }
            "autoarrange" => {
                let mut s = self.settings.clone();
                s.grid.auto_arrange = !s.grid.auto_arrange;
                self.change_settings(s);
            }
            "showicons" => {
                let mut s = self.settings.clone();
                s.behavior.show_icons = !s.behavior.show_icons;
                self.change_settings(s);
            }
            "view:large" | "view:medium" | "view:small" => {
                let mut s = self.settings.clone();
                s.grid.icon_scale = if id == "view:large" { 2.0 } else if id == "view:small" { 0.67 } else { 1.0 };
                self.change_settings(s);
            }
            "sort:name" | "sort:type" | "sort:date" | "sort:size" => {
                let key = match id {
                    "sort:name" => SortKey::Name,
                    "sort:type" => SortKey::Type,
                    "sort:date" => SortKey::Date,
                    _ => SortKey::Size,
                };
                self.sort(cell.map(|c| c.m), key);
            }
            _ => return false,
        }
        true
    }

    fn sort(&mut self, monitor: Option<String>, key: SortKey) {
        let Some(m) = monitor.or_else(|| grid::primary_grid(&self.grids).map(|g| g.monitor_id.clone())) else { return };
        let info = |id: &str| {
            let name = self.name_of(id).to_string();
            match self.item(id) {
                Some(i) => SortInfo { name, ext: i.ext.clone(), modified: i.modified, size: i.size, group: sort_group(i) },
                None => SortInfo { name, ext: String::new(), modified: 0, size: 0, group: 1 },
            }
        };
        if let Some(l) = model::sort_monitor(&self.layout, &self.grids, &m, key, &info, &by_name) {
            self.commit(l, None, &[]);
        }
    }

    pub fn free_cell(&self, size: (i32, i32)) -> Placement {
        let m = grid::primary_grid(&self.grids).map(|g| g.monitor_id.clone()).unwrap_or_default();
        model::first_free(&model::occupancy(&self.layout, &[]), &self.grids, &m, self.page(&m), 0, size)
    }

    pub fn new_group(&mut self, cell: Option<Placement>) {
        let at = cell.unwrap_or_else(|| self.free_cell((1, 1)));
        let color = self.settings.folders.default_color.clone();
        let (l, id) = model::create_folder_at(&self.layout, &self.grids, model::FolderSpot::Cell(&at), t("New group", "Yeni grup", "新建分组"), color.as_deref(), &[], self.now());
        self.commit(l, None, &[]);
        self.open_folder(&id);
        self.start_rename(&id);
    }

    pub fn heading_action(&mut self, action: &str, id: &str) {
        let Some(h) = self.layout.headings.get(id) else { return };
        let patch = match action {
            "edit" => return self.start_rename(id),
            "delete" => return self.deleted(&[id.to_string()], None),
            "underline" => model::HeadingPatch { underline: Some(h.underline != Some(true)), ..Default::default() },
            "left" | "center" => model::HeadingPatch { align: Some(if action == "left" { HeadingAlign::Left } else { HeadingAlign::Center }), ..Default::default() },
            "title" | "divider" => model::HeadingPatch { style: Some(if action == "title" { HeadingStyle::Title } else { HeadingStyle::Divider }), ..Default::default() },
            _ => return,
        };
        if let Some(l) = model::set_heading(&self.layout, id, &patch) {
            self.commit(l, None, &[]);
        }
    }

    pub fn group_action(&mut self, action: &str, id: &str) {
        let Some(f) = self.layout.folders.get(id) else { return };
        match action {
            "open" if self.panel.is_some() => self.panel_enter(id),
            "open" => self.open_folder(id),
            "rename" => self.start_rename(id),
            "settings" => self.todo.push(Do::Dialog { kind: "customize", id: id.to_string() }),
            "collapse" => {
                if let Some(l) = blocks::set_collapsed(&self.layout, id, f.collapsed != Some(true)) {
                    self.commit(l, None, &[]);
                }
            }
            "dissolve" => self.deleted(&[id.to_string()], None),
            "delete" => {
                let inside = model::descendants(&self.layout, id);
                let files: Vec<&DesktopItem> = inside.iter().filter_map(|i| self.item(i)).filter(|i| i.kind != "system").collect();
                let paths = files.iter().map(|i| i.path.clone()).collect();
                self.todo.push(Do::DeleteGroup { id: id.to_string(), name: f.name.clone(), paths });
            }
            _ => {}
        }
    }

    /// The group and everything in it are gone (the files are in the Recycle Bin).
    pub fn group_deleted(&mut self, id: &str, paths: Vec<String>) {
        let next = model::remove_deep(&self.layout, &[id.to_string()]);
        let op = (!paths.is_empty()).then_some(super::history::FileOp::Recycle(paths));
        self.commit(next, op, &[]);
        self.toast("Deleted. Ctrl+Z brings it back.", "Silindi. Ctrl+Z geri getirir.", "已删除。Ctrl+Z 可以恢复。");
    }

    pub fn is_fence(&self, id: &str) -> bool {
        blocks::is_fence(&self.layout, id)
    }
}

/// System icons first, then folders and groups, then files.
fn sort_group(i: &DesktopItem) -> i32 {
    match i.kind {
        "system" => 0,
        "folder" => 1,
        _ => 2,
    }
}
