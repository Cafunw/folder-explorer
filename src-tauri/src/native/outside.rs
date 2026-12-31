//! Files dragged in from Explorer or any other app (src/desktop/externalDrop.ts). native_drop.rs talks
//! to Windows and reports the drag; here is what they are held over and what letting go does.

use super::desk::{Desk, Do};
use super::drag::{Target, RECYCLE_BIN};
use super::grid::{self, cell_key};
use super::history::FileOp;
use super::input::DropKind;
use super::model::{self, is_folder_id, is_heading_id};
use super::sound::Sound;
use super::types::*;
use super::blocks;
use crate::lang::t;
use crate::native_drop::Dest;

#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub struct Keys {
    pub ctrl: bool,
    pub shift: bool,
}

fn folder_of(path: &str) -> &str {
    let p = path.trim_end_matches(['\\', '/']);
    p.rfind(['\\', '/']).map_or(p, |i| &p[..i])
}

impl Desk {
    /// What files from outside would land on (desktop CSS px).
    fn outside_target(&mut self, x: f64, y: f64, keys: Keys) -> Option<Target> {
        if let Some(g) = self.panel_geometry() {
            let fan = self.fan().is_some();
            return (g.card.contains(x, y) && !fan).then(|| Target::Into(self.panel_content().grid));
        }
        let g = grid::grid_at(&self.grids, x, y)?.clone();
        let (lx, ly) = (x - g.left, y - g.top);
        let page = self.page(&g.monitor_id);
        let (c, r) = grid::cell_at(&g, lx, ly);
        let cell = Target::Cell { at: Placement::new(&g.monitor_id, page, c, r), displaced: None };
        let Some(who) = model::occupancy(&self.layout, &[]).get(&cell_key(&g.monitor_id, page, c, r)).cloned() else { return Some(cell) };
        if blocks::is_fence(&self.layout, &who) {
            return Some(Target::Into(who));
        }
        let b = grid::icon_box(&g, c, r);
        let pad = g.icon_size * 0.2;
        let on_icon = super::paint::RectF::new(b.x - pad, b.y - pad, b.w + 2.0 * pad, b.h + 2.0 * pad).contains(lx, ly);
        if is_heading_id(&who) || !on_icon {
            return Some(cell);
        }
        if is_folder_id(&who) {
            return Some(Target::Into(who));
        }
        if who == RECYCLE_BIN {
            return Some(Target::Recycle(who));
        }
        Some(match self.drop_kind(&who) {
            Some(DropKind::Dir(dir)) => Target::Real { id: who, dir },
            Some(DropKind::App(exe)) if self.settings.behavior.drop_on_app && !keys.shift => Target::App { id: who, exe },
            _ => Target::Merge(who),
        })
    }

    /// The drag is at a point. Returns where Windows should send it: real files come to us, ones that
    /// only exist inside an archive are written into a folder by the shell.
    pub fn outside_over(&mut self, x: f64, y: f64, keys: Keys, files: bool) -> Dest {
        let target = self.outside_target(x, y, keys);
        let into = |path: Option<String>| path.map_or(Dest::None, |path| Dest::Folder { path });
        let desktop = || into(Some(self.env.desktop_dir.clone()).filter(|d| !d.is_empty()));
        let dest = match &target {
            None => Dest::None,
            Some(_) if files => Dest::Accept,
            Some(Target::Real { dir, .. }) => into(Some(dir.clone())),
            Some(Target::App { .. } | Target::Recycle(_)) => Dest::None,
            Some(Target::Into(f)) => match self.layout.folders.get(f).map(|f| (f.kind, f.source.clone())) {
                Some((Some(GroupKind::Frequent), _)) | None => Dest::None,
                Some((Some(GroupKind::Live), source)) => into(source),
                _ => desktop(),
            },
            Some(_) => desktop(),
        };
        self.outside = target;
        dest
    }

    pub fn outside_left(&mut self) {
        self.outside = None;
    }

    /// Real files were let go at a point.
    pub fn outside_dropped(&mut self, x: f64, y: f64, keys: Keys, paths: Vec<String>) {
        self.outside = None;
        let Some(target) = self.outside_target(x, y, keys).filter(|_| !paths.is_empty()) else { return };
        match target {
            Target::Recycle(_) => self.todo.push(Do::RecycleOutside(paths)),
            Target::Real { dir, .. } => self.todo.push(Do::DropIntoDir { paths, dir, keys }),
            Target::App { id, exe } => {
                let own = self.item(&id).filter(|i| i.ext != ".url").map(|i| i.path.clone());
                let app = own.unwrap_or(exe);
                let paths = paths.into_iter().filter(|p| !p.eq_ignore_ascii_case(&app)).collect();
                self.todo.push(Do::DropOnApp { id, app, paths });
            }
            Target::Into(f) => match self.layout.folders.get(&f).map(|f| (f.kind, f.source.clone())) {
                Some((Some(GroupKind::Frequent), _)) => self.toast("Nothing can be dropped into this group", "Bu gruba bir şey bırakılamaz", "不能把任何东西放到这个分组里"),
                Some((Some(GroupKind::Live), Some(dir))) => self.todo.push(Do::DropIntoDir { paths, dir, keys }),
                _ => self.todo.push(Do::Import { paths, target: Target::Into(f) }),
            },
            t => self.todo.push(Do::Import { paths, target: t }),
        }
    }

    /// Files out of an archive were written into `folder` under these names.
    pub fn outside_extracted(&mut self, x: f64, y: f64, keys: Keys, names: Vec<String>, folder: &str) {
        self.outside = None;
        let desktop = self.env.desktop_dir.trim_end_matches(['\\', '/']).to_string();
        if folder.trim_end_matches(['\\', '/']).eq_ignore_ascii_case(&desktop) {
            if let Some(target) = self.outside_target(x, y, keys) {
                return self.place_imported(names.iter().map(|n| format!("{desktop}\\{n}")).collect(), target);
            }
        }
        self.todo.push(Do::Refresh);
    }

    /// Puts files that are on the desktop now where the drop asked: a cell, a group, or a new group.
    pub fn place_imported(&mut self, paths: Vec<String>, target: Target) {
        let ids: Vec<String> = paths.iter().map(|p| p.to_lowercase()).collect();
        let (known, fresh): (Vec<String>, Vec<String>) = ids.into_iter().partition(|id| self.item(id).is_some());
        let now = self.now();
        let mut next = self.layout.clone();
        let folder = match target {
            Target::Cell { at, .. } => {
                if let Some(first) = known.first() {
                    next = model::move_to_cell(&next, &self.grids, &known, first, &at, None, now);
                }
                for id in &fresh {
                    self.expect_item(id.clone(), at.clone());
                }
                None
            }
            Target::Merge(with) => {
                let name = t("New group", "Yeni grup", "新建分组");
                let color = self.settings.folders.default_color.clone();
                let made = model::merge_into_new_folder(&next, &with, &known, name, color.as_deref(), now).or_else(|| {
                    // only new files: the target alone becomes a group first
                    let at = next.placements.get(&with)?.clone();
                    Some(model::create_folder_at(&next, &self.grids, model::FolderSpot::Cell(&at), name, color.as_deref(), &[with], now))
                });
                made.map(|(l, id)| {
                    next = l;
                    id
                })
            }
            Target::Into(f) => {
                if let Some(l) = model::move_into_folder(&next, &known, &f, None, now) {
                    next = l;
                }
                Some(f)
            }
            _ => None,
        };
        if let Some(f) = folder {
            let count = next.folders.get(&f).map_or(0, |x| x.children.len());
            for (i, id) in fresh.iter().enumerate() {
                next.remembered.insert(id.clone(), Remembered { at: now, placement: None, folder: Some(f.clone()), index: Some(count + i) });
            }
            self.bump(&f);
        }
        self.sound(Sound::Drop);
        if known.is_empty() {
            self.replace_layout(next);
        } else {
            self.commit(next, None, &[]);
        }
        self.todo.push(Do::Refresh);
    }

    /// Files went into a real folder: moved ones (from, to) can be undone.
    pub fn outside_moved(&mut self, moves: Vec<(String, String)>, copied: bool) {
        if moves.is_empty() {
            return if copied { self.toast("Copied", "Kopyalandı", "已复制") } else { self.toast("That didn't work", "İşlem yapılamadı", "操作失败") };
        }
        // icons of our desktop that went with them leave the layout in the same step
        let gone: Vec<String> = moves.iter().map(|m| m.0.to_lowercase()).filter(|id| self.item(id).is_some()).collect();
        let next = model::remove_ids(&self.layout, &gone);
        self.commit(next, Some(FileOp::Move(moves)), &[]);
        self.sound(Sound::Drop);
        self.toast("Moved. Ctrl+Z brings it back.", "Taşındı. Ctrl+Z geri getirir.", "已移动。Ctrl+Z 可以恢复。");
    }
}

/// Which of `paths` a drop into `dir` copies and which it moves; those that are there already stay.
pub fn copy_and_move(paths: Vec<String>, dir: &str, keys: Keys) -> (Vec<String>, Vec<String>) {
    use super::input::{drop_effect, DropEffect};
    let dir = dir.trim_end_matches(['\\', '/']);
    let there = |p: &String| folder_of(p).eq_ignore_ascii_case(dir) || p.trim_end_matches(['\\', '/']).eq_ignore_ascii_case(dir);
    paths.into_iter().filter(|p| !there(p)).partition(|p| drop_effect(p, dir, keys.ctrl, keys.shift) == DropEffect::Copy)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn like_explorer_the_same_volume_moves_and_another_copies() {
        let all = || vec!["C:\\a\\x.txt".to_string(), "D:\\b\\y.txt".into(), "C:\\to\\z.txt".into(), "C:\\to".into()];
        let (copy, moved) = copy_and_move(all(), "C:\\to\\", Keys::default());
        assert_eq!((copy, moved), (vec!["D:\\b\\y.txt".to_string()], vec!["C:\\a\\x.txt".to_string()]));
        let (copy, moved) = copy_and_move(all(), "C:\\to", Keys { ctrl: true, shift: false });
        assert_eq!((copy.len(), moved.len()), (2, 0));
        let (copy, moved) = copy_and_move(all(), "C:\\to", Keys { ctrl: false, shift: true });
        assert_eq!((copy.len(), moved.len()), (0, 2));
    }
}
