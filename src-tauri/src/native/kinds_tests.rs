//! Fences, headings, stacks, tabs, the kinds of groups, locks, icon packs and the desktop's own wallpaper,
//! used without a window (see `desk_tests.rs`).

use serde_json::json;

use super::bars::PanelPart;
use super::content::{LIVE, REF};
use super::desk::{Desk, Do};
use super::desk_tests::*;
use super::drag::Target;
use super::fence::Part;
use super::grid;
use super::history::FileOp;
use super::model::{self, FolderPatch, FolderSpot};
use super::outside::Keys;
use super::paint::{rgba, Bitmap};
use super::shortcuts::KeyPress;
use super::types::*;
use crate::wallpaper::WallpaperInfo;

const DAY: i64 = 24 * 3600 * 1000;

fn monitor(d: &Desk) -> String {
    grid::primary_grid(&d.grids).unwrap().monitor_id.clone()
}

/// A group of `ids` at a cell, changed by `patch`.
fn group(d: &mut Desk, (c, r): (i32, i32), ids: &[&str], patch: FolderPatch) -> String {
    let ids: Vec<String> = ids.iter().map(|i| i.to_string()).collect();
    let (at, now) = (Placement::new(&monitor(d), 0, c, r), d.now());
    let (l, id) = model::create_folder_at(&d.layout, &d.grids, FolderSpot::Cell(&at), "G", None, &ids, now);
    let l = model::update_folder(&l, &d.grids, &id, &patch, now).unwrap_or(l);
    d.commit(l, None, &[]);
    d.settle();
    d.todo.clear();
    id
}

fn shown_as(display: GroupDisplay) -> FolderPatch {
    FolderPatch { display: Some(Some(display)), ..Default::default() }
}

fn sized(d: &mut Desk, f: &str, w: i32, h: i32) {
    // a new fence has a size already: None when it is this one
    if let Some(l) = model::resize_span(&d.layout, &d.grids, f, w, h) {
        d.commit(l, None, &[]);
    }
}

/// a, b and c in a fence of 3 × 2 cells at column 5, row 1.
fn with_fence() -> (Desk, String) {
    let mut d = desk();
    let f = group(&mut d, (5, 1), &["a.txt", "b.txt", "c.txt"], shown_as(GroupDisplay::Fence));
    sized(&mut d, &f, 3, 2);
    d.settle();
    d.todo.clear();
    (d, f)
}

/// Where a part of a fence is.
fn part(d: &Desk, f: &str, p: Part) -> (f64, f64) {
    let v = d.fence_view(f).unwrap();
    let at = match p {
        Part::Title => (v.b.x + v.b.w / 2.0, v.b.y + 14.0),
        Part::Fold => (v.b.x + 12.0, v.b.y + 14.0),
        Part::Edit => (v.b.x + v.b.w - 14.0, v.b.y + 14.0),
        Part::Resize => (v.b.x + v.b.w - 5.0, v.b.y + v.b.h - 5.0),
        _ => (v.b.x + v.b.w / 2.0, v.b.y + v.b.h - 30.0),
    };
    assert_eq!(d.block_at(at.0, at.1), Some((f.to_string(), p)));
    at
}

fn kids(d: &Desk, f: &str) -> Vec<String> {
    d.layout.folders[f].children.clone()
}

// ---------------------------------------------------------------- fences

#[test]
fn icons_in_a_fence_are_clicked_opened_and_dragged() {
    let (mut d, f) = with_fence();
    let a = centre(&d, "a.txt");
    assert_eq!(d.entry_at(a.0, a.1).as_deref(), Some("a.txt"));
    click(&mut d, a, false, false);
    assert_eq!(d.selection(), ["a.txt"]);
    d.double_click(a.0, a.1, false);
    assert!(d.todo.iter().any(|t| matches!(t, Do::Open { id, .. } if id == "a.txt")));
    d.todo.clear();

    // in front of the others: to the end of the fence
    let c = centre(&d, "c.txt");
    hold(&mut d, a, (c.0 + 40.0, c.1 + 10.0), false, 0);
    d.skew += 200;
    d.drag_tick(c.0 + 40.0, c.1 + 10.0);
    d.mouse_up(c.0 + 40.0, c.1 + 10.0);
    wait(&mut d, 1000);
    assert_eq!(kids(&d, &f), ["b.txt", "c.txt", "a.txt"]);

    // out to a free cell, and one from the desktop in
    let b = centre(&d, "b.txt");
    let free = cell(&d, 12, 5);
    drag(&mut d, b, free);
    wait(&mut d, 1000);
    assert_eq!((kids(&d, &f).len(), at(&d, "b.txt")), (2, Some((12, 5))));
    let e = centre(&d, "e.txt");
    let body = part(&d, &f, Part::Body);
    drag(&mut d, e, body);
    wait(&mut d, 1000);
    assert!(kids(&d, &f).contains(&"e.txt".to_string()) && at(&d, "e.txt").is_none());
    d.step(true);
    assert_eq!(kids(&d, &f).len(), 2);
}

#[test]
fn a_fence_is_moved_resized_and_folded() {
    let (mut d, f) = with_fence();
    let t = part(&d, &f, Part::Title);
    d.mouse_down(t.0, t.1, false, false);
    assert!(d.selection() == [f.clone()] && !d.moving_block());
    let g = grid::primary_grid(&d.grids).unwrap().clone();
    d.mouse_move(t.0 + g.cell_w * 3.0, t.1 + g.cell_h, false);
    assert!(d.moving_block() && d.todo.contains(&Do::BlockHeld));
    d.settle();
    d.mouse_up(t.0 + g.cell_w * 3.0, t.1 + g.cell_h);
    d.settle();
    assert_eq!(at(&d, &f), Some((8, 2)));
    // its icons come along
    wait(&mut d, 1500);
    assert_eq!(d.entry_at(centre(&d, "a.txt").0, centre(&d, "a.txt").1).as_deref(), Some("a.txt"));

    let r = part(&d, &f, Part::Resize);
    d.mouse_down(r.0, r.1, false, false);
    d.mouse_move(r.0 + g.cell_w, r.1 + g.cell_h, false);
    d.settle();
    d.mouse_up(r.0 + g.cell_w, r.1 + g.cell_h);
    d.settle();
    let pl = &d.layout.placements[&f];
    assert_eq!((pl.cols(), pl.rows()), (4, 3));

    // Escape puts a moved one back
    let t = part(&d, &f, Part::Title);
    d.mouse_down(t.0, t.1, false, false);
    d.mouse_move(t.0 - 300.0, t.1, false);
    d.back();
    d.mouse_up(t.0 - 300.0, t.1);
    assert_eq!(at(&d, &f), Some((8, 2)));

    let fold = part(&d, &f, Part::Fold);
    d.mouse_down(fold.0, fold.1, false, false);
    d.mouse_up(fold.0, fold.1);
    d.settle();
    assert!(d.layout.folders[&f].collapsed == Some(true) && d.fence_slots(&f).is_empty());
    // the cells below belong to the desktop's background now, but nothing is put there
    let v = d.fence_view(&f).unwrap();
    assert_eq!(d.block_at(v.b.x + 60.0, v.b.y + 120.0), None);
    let e = centre(&d, "e.txt");
    drag(&mut d, e, (v.b.x + 60.0, v.b.y + 120.0));
    assert!(kids(&d, &f).contains(&"e.txt".to_string()));
}

#[test]
fn the_buttons_menus_and_names_of_a_fence() {
    let (mut d, f) = with_fence();
    let e = part(&d, &f, Part::Edit);
    d.mouse_down(e.0, e.1, false, false);
    assert!(d.todo.contains(&Do::Dialog { kind: "customize", id: f.clone() }));
    d.todo.clear();
    let t = part(&d, &f, Part::Title);
    d.right_click(t.0, t.1, false);
    assert!(d.todo.contains(&Do::GroupMenu(f.clone())));
    d.todo.clear();
    d.double_click(t.0, t.1, false);
    let Some(Do::Rename(edit)) = d.todo.iter().find(|t| matches!(t, Do::Rename(_))) else { panic!("{:?}", d.todo) };
    assert!(!edit.centred && edit.at.h < 28.0 && edit.name == "G");
    d.commit_rename(&f, " Tools ");
    assert_eq!(d.layout.folders[&f].name, "Tools");
    // the empty part of the body: no selection, no marquee
    let b = part(&d, &f, Part::Body);
    d.mouse_down(b.0, b.1, false, false);
    d.mouse_move(b.0 + 200.0, b.1 + 200.0, false);
    assert!(d.selection().is_empty() && !d.marquee_on());
    d.mouse_up(b.0, b.1);

    d.settings.behavior.lock_layout = true;
    d.todo.clear();
    d.mouse_down(t.0, t.1, false, false);
    d.mouse_move(t.0 + 200.0, t.1, false);
    assert!(!d.moving_block() && d.todo.iter().any(|t| matches!(t, Do::Toast(_))));
    d.mouse_up(t.0 + 200.0, t.1);
}

#[test]
fn a_full_fence_scrolls_and_the_arrows_walk_through_it() {
    let mut d = desk();
    let all = ["a.txt", "b.txt", "c.txt", "d.txt", "e.txt", "f.txt", "g.txt", "h.txt"];
    let f = group(&mut d, (5, 1), &all, shown_as(GroupDisplay::Fence));
    sized(&mut d, &f, 2, 2);
    d.settle();
    let v = d.fence_view(&f).unwrap();
    assert!(v.max_scroll > 0.0);
    let b = (v.b.x + 30.0, v.b.y + 60.0);
    d.wheel(100.0, false, b);
    assert_eq!(d.fence_view(&f).unwrap().scroll, 100.0);
    assert_eq!(d.page(&monitor(&d)), 0); // the page stays
    d.wheel(10_000.0, false, b);
    assert_eq!(d.fence_view(&f).unwrap().scroll, v.max_scroll);

    d.select(vec![f.clone()]);
    assert!(key(&mut d, "ArrowDown", false, false));
    assert_eq!(d.selection(), ["a.txt"]);
    assert_eq!(d.fence_view(&f).unwrap().scroll, 0.0);
    for _ in 0..3 {
        key(&mut d, "ArrowDown", false, false);
    }
    assert_eq!(d.selection(), ["g.txt"]);
    assert!(d.fence_view(&f).unwrap().scroll > 0.0);
    key(&mut d, "ArrowRight", false, true);
    assert_eq!(d.selection(), ["g.txt", "h.txt"]);
    key(&mut d, "Home", false, false);
    key(&mut d, "ArrowUp", false, false);
    assert_eq!(d.selection(), [f]);
}

#[test]
fn a_group_in_a_fence_opens_from_its_own_tile() {
    let (mut d, f) = with_fence();
    let g = group(&mut d, (12, 1), &["e.txt", "f.txt"], FolderPatch::default());
    let l = model::move_into_folder(&d.layout, std::slice::from_ref(&g), &f, None, 0).unwrap();
    d.commit(l, None, &[]);
    d.settle();
    let tile = d.icon_box(&g).unwrap();
    click(&mut d, centre_of(tile), false, false);
    let p = d.panel.as_ref().unwrap();
    assert_eq!((p.stack.clone(), p.origin), (vec![f, g], Some(tile)));
}

fn centre_of(r: super::paint::RectF) -> (f64, f64) {
    (r.x + r.w / 2.0, r.y + r.h / 2.0)
}

// ---------------------------------------------------------------- headings

#[test]
fn headings_are_made_edited_and_removed() {
    let mut d = desk();
    let m = monitor(&d);
    assert!(d.action("newheading", Some(Placement::new(&m, 0, 5, 3))));
    d.settle();
    let h = d.layout.headings.keys().next().unwrap().clone();
    assert_eq!((at(&d, &h), d.layout.placements[&h].cols()), (Some((5, 3)), 3));
    assert!(d.todo.iter().any(|t| matches!(t, Do::Rename(e) if e.id == h && e.name.is_empty() && !e.centred)));
    d.commit_rename(&h, "Work");
    for (action, want) in [("center", (HeadingStyle::Title, HeadingAlign::Center)), ("divider", (HeadingStyle::Divider, HeadingAlign::Center)), ("left", (HeadingStyle::Divider, HeadingAlign::Left))] {
        d.heading_action(action, &h);
        let x = &d.layout.headings[&h];
        assert_eq!((x.style, x.align, x.text.as_str()), (want.0, want.1, "Work"));
    }
    let c = cell(&d, 5, 3);
    assert_eq!((d.entry_at(c.0, c.1), d.block_at(c.0, c.1)), (None, Some((h.clone(), Part::Title))));
    d.right_click(c.0, c.1, false);
    assert!(d.todo.contains(&Do::HeadingMenu(h.clone())));
    // an icon dropped on it goes next to it
    let a = centre(&d, "a.txt");
    drag(&mut d, a, c);
    assert!(at(&d, "a.txt").is_some_and(|p| p != (5, 3)));
    d.select(vec![h.clone()]);
    assert!(key(&mut d, "Delete", false, false) && d.layout.headings.is_empty());
    d.step(true);
    assert_eq!(d.layout.headings.len(), 1);
}

// ---------------------------------------------------------------- stacks and tabs

#[test]
fn a_small_stack_is_a_fan_and_a_large_one_a_bubble() {
    let mut d = desk();
    let s = group(&mut d, (5, 5), &["a.txt", "b.txt", "c.txt"], shown_as(GroupDisplay::Stack));
    let tile = centre(&d, &s);
    click(&mut d, tile, false, false);
    wait(&mut d, 1500);
    let fan = d.fan().unwrap();
    assert_eq!(fan.spots.iter().map(|s| s.0.as_str()).collect::<Vec<_>>(), ["a.txt", "b.txt", "c.txt"]);
    assert!(!d.moving() && d.panel_frame(true).is_some());
    let first = (tile.0 + fan.spots[0].1.x, tile.1 + fan.spots[0].1.y);
    assert_eq!(d.panel_entry_at(first.0, first.1).as_deref(), Some("a.txt"));
    d.mouse_move(first.0, first.1, true);
    click(&mut d, first, false, true);
    assert!(d.selection() == ["a.txt"] && d.panel.is_some());

    // dragged out it can go anywhere: the fan is gone at once
    let to = cell(&d, 14, 2);
    d.mouse_down(first.0, first.1, false, true);
    d.mouse_move(first.0 + 10.0, first.1, true);
    assert!(d.panel.is_none() && d.dragging());
    d.mouse_move(to.0, to.1, false);
    d.mouse_up(to.0, to.1);
    wait(&mut d, 1500);
    assert_eq!((at(&d, "a.txt"), kids(&d, &s)), (Some((14, 2)), vec!["b.txt".to_string(), "c.txt".into()]));

    // beside an icon: it closes
    click(&mut d, tile, false, false);
    wait(&mut d, 1000);
    d.mouse_down(tile.0 + 300.0, tile.1, false, true);
    assert!(d.panel.is_none());
    wait(&mut d, 1000);
    assert!(!d.moving());

    let all: Vec<String> = ('a'..='l').map(|c| format!("{c}.txt")).collect();
    let l = model::move_into_folder(&d.layout, &all, &s, None, 0).unwrap();
    d.commit(l, None, &[]);
    d.settle();
    d.open_folder(&s);
    d.settle();
    assert!(d.fan().is_none() && d.panel_geometry().is_some_and(|g| g.cols == 4 && !g.ios));
}

fn tab(d: &Desk, id: &str) -> (f64, f64) {
    let g = d.panel_geometry().unwrap();
    let y = g.body().y - 18.0;
    let x = (0..400).map(|i| g.card.x + i as f64).find(|x| d.panel_part_at(*x, y) == Some(PanelPart::Tab(id.into())));
    (x.unwrap_or_else(|| panic!("no tab {id}")) + 8.0, y)
}

#[test]
fn groups_inside_a_tabs_group_are_its_tabs() {
    let mut d = desk();
    let inner = group(&mut d, (9, 5), &["c.txt", "d.txt"], FolderPatch::default());
    let t = group(&mut d, (5, 5), &["a.txt", "b.txt"], shown_as(GroupDisplay::Tabs));
    let l = model::move_into_folder(&d.layout, std::slice::from_ref(&inner), &t, Some(0), 0).unwrap();
    d.commit(l, None, &[]);
    d.open_folder(&t);
    wait(&mut d, 1500);
    assert_eq!(d.panel_entries(), ["a.txt", "b.txt"]); // General
    let at_tab = tab(&d, &inner);
    d.mouse_down(at_tab.0, at_tab.1, false, true);
    d.mouse_up(at_tab.0, at_tab.1);
    d.settle();
    assert_eq!((d.panel_entries(), d.panel_folder()), (vec!["c.txt".to_string(), "d.txt".into()], Some(t.as_str())));
    assert!(d.panel_frame(true).is_some());

    // an icon held over a tab turns to it; dropped there it goes in at its slot among what the tab shows
    let g = d.panel_geometry().unwrap();
    let c = (g.slot(0, 0.0).0 + g.cell_w / 2.0, g.slot(0, 0.0).1 + 30.0);
    let general = tab(&d, "general");
    d.mouse_down(c.0, c.1, false, true);
    d.mouse_move(c.0 + 10.0, c.1, true);
    d.mouse_move(general.0, general.1, true);
    assert_eq!(d.held_over(), Some(&Target::Into(t.clone())));
    d.skew += 1000;
    d.drag_tick(general.0, general.1);
    assert_eq!(d.panel_content().tab, "general");
    let slot = (g.slot(0, 0.0).0 + 4.0, g.slot(0, 0.0).1 + 80.0);
    d.mouse_move(slot.0, slot.1, true);
    d.skew += 200;
    d.drag_tick(slot.0, slot.1);
    d.mouse_up(slot.0, slot.1);
    d.settle();
    assert_eq!((kids(&d, &t), kids(&d, &inner)), (vec![inner.clone(), "c.txt".into(), "a.txt".into(), "b.txt".into()], vec!["d.txt".to_string()]));

    d.add_tab();
    let made = d.panel_content().tab;
    assert!(d.todo.iter().any(|t| matches!(t, Do::Rename(e) if e.id == made)));
    assert_eq!((d.panel_content().tabs.len(), d.panel_entries().len()), (3, 0));
    assert!(d.panel_frame(true).is_some());
}

// ---------------------------------------------------------------- kinds

#[test]
fn a_live_group_shows_a_real_folder() {
    let mut d = desk();
    let patch = FolderPatch { kind: Some(Some(GroupKind::Live)), source: Some(Some("D:\\In".into())), ..Default::default() };
    let (at_, now) = (Placement::new(&monitor(&d), 0, 5, 1), d.now());
    let (l, g) = model::create_folder_at(&d.layout, &d.grids, FolderSpot::Cell(&at_), "In", None, &[], now);
    let l = model::update_folder(&l, &d.grids, &g, &patch, now).unwrap();
    d.commit(l, None, &[]);
    assert!(d.todo.contains(&Do::Watch("D:\\In".into())));
    d.open_folder(&g);
    d.settle();
    assert_eq!(d.empty_text(&d.panel_content()), "Loading…");
    let files = ["x.png", "y.pdf"].map(|n| {
        let mut i = item(n, "file");
        i.path = format!("D:\\In\\{n}");
        i.id = i.path.to_lowercase();
        i
    });
    d.dir_listed("d:/in/", Some(files.to_vec()));
    d.settle();
    let x = format!("{LIVE}d:\\in\\x.png");
    assert_eq!((d.panel_entries().len(), d.name_of(&x)), (2, "x.png"));
    wait(&mut d, 1500);
    let g0 = d.panel_geometry().unwrap();
    let p = (g0.slot(0, 0.0).0 + g0.cell_w / 2.0, g0.slot(0, 0.0).1 + 30.0);
    assert_eq!(d.panel_part_at(g0.card.x + 60.0, g0.body().y - 10.0), Some(PanelPart::Path));

    d.todo.clear();
    d.double_click(p.0, p.1, true);
    assert!(d.todo.contains(&Do::Open { id: x.clone(), path: "D:\\In\\x.png".into() }));
    d.record_open(&x);
    assert!(d.layout.usage.is_empty()); // not a desktop item
    d.right_click(p.0, p.1, true);
    assert!(d.todo.contains(&Do::FileMenu { id: x.clone(), path: "D:\\In\\x.png".into() }));
    assert!(key(&mut d, "Delete", false, false));
    assert!(d.todo.iter().any(|t| matches!(t, Do::Recycle { paths, .. } if paths[..] == ["D:\\In\\x.png"])));
    d.renamed(&x, "D:\\In\\x.png".into(), "z.png", Ok("D:\\In\\z.png".into()));
    d.step(true);
    assert!(d.todo.iter().any(|t| matches!(t, Do::FileStep { op: FileOp::Rename { .. }, undoing: true, .. })));
    assert_eq!(d.layout.placements.len(), 13);

    d.todo.clear();
    d.mouse_down(p.0, p.1, false, true);
    d.mouse_move(p.0 + 20.0, p.1, true);
    assert!(d.todo.contains(&Do::DragOut(vec!["D:\\In\\x.png".into()])) && !d.dragging() && d.panel.is_none());
    d.mouse_up(p.0, p.1);

    // desktop files dropped on it go into the folder; without the group nobody watches it
    let a = centre(&d, "a.txt");
    let tile = centre(&d, &g);
    d.todo.clear();
    drag(&mut d, a, tile);
    assert!(d.todo.iter().any(|t| matches!(t, Do::MoveFiles { dir, .. } if dir == "D:\\In")));
    d.deleted(&[g], None);
    assert!(d.todo.contains(&Do::Unwatch("d:\\in".into())));
}

#[test]
fn the_most_used_items_are_only_shown() {
    let mut d = desk();
    let g = group(&mut d, (5, 1), &[], FolderPatch { kind: Some(Some(GroupKind::Frequent)), display: Some(Some(GroupDisplay::Fence)), ..Default::default() });
    sized(&mut d, &g, 3, 2);
    for id in ["c.txt", "a.txt", "c.txt"] {
        d.record_open(id);
    }
    d.settle();
    let (c, a) = (format!("{REF}c.txt"), format!("{REF}a.txt"));
    assert_eq!(d.fence_entries(&g), [c.clone(), a]);
    // the same item is on the desktop too: each has its own place, hover and selection
    let (shown, own) = (centre(&d, &c), centre(&d, "c.txt"));
    assert!(shown != own && d.name_of(&c) == "c.txt");
    d.mouse_move(shown.0, shown.1, false);
    wait(&mut d, 300);
    assert!(d.pose(&c).back == 1.0 && d.pose("c.txt").back == 0.0);
    d.double_click(shown.0, shown.1, false);
    assert!(d.todo.iter().any(|t| matches!(t, Do::Open { id, .. } if id == "c.txt")));
    d.mouse_down(shown.0, shown.1, false, false);
    d.mouse_move(shown.0 + 50.0, shown.1, false);
    assert!(!d.dragging() && d.todo.iter().any(|t| matches!(t, Do::Toast(_))));
    d.mouse_up(shown.0, shown.1);
    // nothing can be put in
    let b = centre(&d, "b.txt");
    drag(&mut d, b, shown);
    assert!(at(&d, "b.txt").is_some() && kids(&d, &g).is_empty());
    // deleting what is shown deletes the item
    d.select(vec![c.clone()]);
    d.todo.clear();
    key(&mut d, "Delete", false, false);
    let Some(Do::Recycle { ids, .. }) = d.todo.iter().find(|t| matches!(t, Do::Recycle { .. })) else { panic!() };
    d.deleted(&ids.clone(), None);
    assert!(at(&d, "c.txt").is_none());
}

#[test]
fn old_entries_of_a_temporary_group_go_to_its_archive() {
    let mut d = desk();
    let patch = FolderPatch { kind: Some(Some(GroupKind::Temp)), temp_days: Some(Some(2.0)), ..Default::default() };
    let g = group(&mut d, (5, 1), &["a.txt", "b.txt"], patch);
    let due = d.next_wake().unwrap();
    assert!((due - d.now() - 2 * DAY).abs() < 10);
    d.open_folder(&g);
    assert_eq!((d.panel_content().stale, d.panel_content().bars()), (0, 0.0));
    d.skew += 2 * DAY + 10;
    d.woke();
    d.settle();
    assert_eq!(d.panel_content().stale, 2);
    let f = d.layout.folders[&g].clone();
    assert_eq!(d.group_box(&f, 48.0).marks.stale, 2);
    assert!(d.panel_frame(true).is_some());
    d.press_panel_part(PanelPart::Archive);
    let archive = d.layout.folders.values().find(|f| f.name == "Archive").unwrap().clone();
    assert_eq!(archive.children, ["a.txt", "b.txt"]);
    assert_eq!(d.layout.folders[&g].archive_id.as_deref(), Some(archive.id.as_str()));
    d.step(true);
    assert_eq!(kids(&d, &g).len(), 2);
}

#[test]
fn new_groups_ask_for_what_they_need() {
    let mut d = desk();
    let at_ = || Some(Placement::new("M1", 0, 6, 6));
    d.action("newsmart", at_());
    let smart = d.layout.folders.values().find(|f| f.kind == Some(GroupKind::Smart)).unwrap().id.clone();
    assert!(d.todo.contains(&Do::Customize { id: smart.clone(), focus: "rule" }));
    d.action("newlive", None);
    assert!(d.todo.iter().any(|t| matches!(t, Do::Customize { focus: "source", .. })));
    d.action("newfrequent", None);
    d.action("newfence", at_());
    assert!(d.layout.folders.len() == 4 && d.todo.iter().any(|t| matches!(t, Do::Rename(_))));
    // the dialog saved a rule: what matches goes in
    let rule = SmartRule { all: true, conditions: vec![SmartCondition::Name { op: NameOp::StartsWith, value: "a".into() }] };
    let l = model::update_folder(&d.layout, &d.grids, &smart, &FolderPatch { rule: Some(Some(rule)), ..Default::default() }, 0).unwrap();
    d.commit(l, None, &[]);
    assert_eq!(kids(&d, &smart), ["a.txt"]);
}

// ---------------------------------------------------------------- locks

#[test]
fn a_locked_group_is_open_for_a_while_after_it_was_unlocked() {
    let (mut d, f) = with_fence();
    let lock = || FolderPatch { lock: Some(Some(GroupLock { method: LockMethod::Pin, hash: Some("ab".repeat(32)), salt: Some("cd".repeat(16)) })), ..Default::default() };
    let l = model::update_folder(&d.layout, &d.grids, &f, &lock(), 0).unwrap();
    d.commit(l, None, &[]);
    d.settle();
    assert!(d.fence_entries(&f).is_empty());
    let v = d.fence_view(&f).unwrap();
    let at_ = (v.b.x + 60.0, v.b.y + 80.0);
    assert_eq!(d.block_at(at_.0, at_.1), Some((f.clone(), Part::Locked)));
    d.todo.clear();
    d.mouse_down(at_.0, at_.1, false, false);
    assert!(d.todo.contains(&Do::Unlock(f.clone())));
    d.was_unlocked(&f);
    d.settle();
    assert_eq!(d.fence_entries(&f).len(), 3);
    d.skew += 5 * 60_000 + 1;
    d.woke();
    assert!(d.fence_entries(&f).is_empty());

    // an ordinary one: asked once, then it opens; it stays so while it is open
    let g = group(&mut d, (12, 1), &["e.txt"], lock());
    d.open_folder(&g);
    assert!(d.panel.is_none() && d.todo.contains(&Do::Unlock(g.clone())));
    d.was_unlocked(&g);
    assert_eq!(d.panel_folder(), Some(g.as_str()));
    d.skew += 60 * 60_000;
    d.woke();
    assert!(!d.hidden(&g) && d.next_wake().is_none());
    d.close_panel();
    assert!(!d.hidden(&g) && d.next_wake().is_some());
    let shown = d.layout.folders[&g].clone();
    assert!(d.group_box(&shown, 48.0).minis.is_empty());
    d.skew += 5 * 60_000 + 1;
    d.woke();
    assert!(d.hidden(&g));
}

// ---------------------------------------------------------------- icon packs

#[test]
fn an_icon_pack_is_used_by_name_and_by_a_shortcuts_target() {
    let mut d = desk();
    let mut link = item("play.lnk", "file");
    (link.is_shortcut, link.ext) = (true, ".lnk".into());
    let mut items = d.raw_items();
    items.push(link);
    d.apply_items(items, &[]);
    let s = super::settings::normalize_settings(&json!({ "icons": { "pack": { "name": "P", "map": { "a": "C:\\m\\a.svg", "game": "C:\\m\\g.png" } } } }));
    d.set_settings(s);
    d.todo.clear();
    d.want_pictures("a.txt", 48.0);
    assert_eq!(d.icons.asked("a.txt"), Some("C:\\m\\a.svg".to_string()));
    d.want_pictures("b.txt", 48.0);
    assert_eq!(d.icons.asked("b.txt"), None);
    d.want_pictures("play.lnk", 48.0);
    let Some(Do::Stem { key, .. }) = d.todo.iter().find(|t| matches!(t, Do::Stem { .. })).cloned_stem() else { panic!("{:?}", d.todo) };
    d.stem_found(key, Some("D:\\Games\\Game.exe".into()));
    d.want_pictures("play.lnk", 48.0);
    assert_eq!(d.icons.asked("play.lnk"), Some("C:\\m\\g.png".to_string()));
}

trait ClonedStem {
    fn cloned_stem(self) -> Option<Do>;
}
impl ClonedStem for Option<&Do> {
    fn cloned_stem(self) -> Option<Do> {
        match self {
            Some(Do::Stem { key, path }) => Some(Do::Stem { key: key.clone(), path: path.clone() }),
            _ => None,
        }
    }
}

// ---------------------------------------------------------------- wallpaper

fn with_settings(d: &mut Desk, raw: serde_json::Value) {
    d.apply_settings(super::settings::normalize_settings(&raw));
    make_walls(d);
}

/// Does the worker threads' work.
fn make_walls(d: &mut Desk) {
    for _ in 0..3 {
        d.settle();
        let jobs: Vec<_> = std::mem::take(&mut d.todo);
        for j in jobs {
            match j {
                Do::MakeWall(job) => {
                    let b = job.run();
                    d.wall_made(&job.monitor, &job.key, b);
                }
                other => d.todo.push(other),
            }
        }
    }
}

fn pixel(d: &mut Desk, x: i32, y: i32) -> u32 {
    let mut c = super::paint::Canvas::new(d.w, d.h).unwrap();
    d.draw(&mut c);
    c.pixels()[(y * d.w + x) as usize]
}

#[test]
fn colours_gradients_dimming_and_the_night() {
    let mut d = desk();
    d.fx.calm = true;
    assert_eq!(pixel(&mut d, 1000, 900) >> 24, 1); // clear: Windows' own shows
    with_settings(&mut d, json!({ "wallpaper": { "dim": 0.5 } }));
    assert_eq!(pixel(&mut d, 1000, 900) >> 24, 128);
    with_settings(&mut d, json!({ "wallpaper": { "source": "color", "color": "#204060" } }));
    assert_eq!(pixel(&mut d, 1000, 900), 0xff20_4060);
    with_settings(&mut d, json!({ "wallpaper": { "source": "color", "color": "#204060", "dim": 0.5 } }));
    assert_eq!(pixel(&mut d, 1000, 900) & 0xffff_ff00, 0xff10_2000);
    with_settings(&mut d, json!({ "wallpaper": { "source": "gradient", "gradient": { "from": "#000000", "to": "#ffffff", "angle": 90 } } }));
    let (l, r) = (pixel(&mut d, 600, 900) & 255, pixel(&mut d, 1800, 900) & 255);
    assert!(l < 90 && r > 220, "{l} {r}");
    // a page of its own
    with_settings(&mut d, json!({ "wallpaper": { "perPage": { "M1|1": { "source": "color", "color": "#ff0000" } } } }));
    assert_eq!(pixel(&mut d, 1000, 900) >> 24, 1);
    let mut l = d.layout.clone();
    l.placements.insert("l.txt".into(), Placement::new("M1", 1, 0, 0));
    d.commit(l, None, &[]);
    d.set_page("M1", 1);
    make_walls(&mut d);
    assert_eq!(pixel(&mut d, 1000, 900), 0xffff_0000);
    d.set_page("M1", 0);
    make_walls(&mut d);
    assert_eq!(pixel(&mut d, 1000, 900) >> 24, 1);

    // six in the evening, night from seven
    let night = json!({ "wallpaper": { "dayNight": { "enabled": true, "dayStart": "07:00", "nightStart": "19:00", "night": { "source": "color", "color": "#000080" } } } });
    let now = d.now();
    d.set_midnight(now - 18 * 3_600_000);
    with_settings(&mut d, night);
    assert_eq!(pixel(&mut d, 1000, 900) >> 24, 1);
    let due = d.next_wake().unwrap() - d.now();
    assert!((due - 3_600_000).abs() < 1000);
    d.skew += due;
    d.woke();
    make_walls(&mut d);
    assert_eq!(pixel(&mut d, 1000, 900), 0xff00_0080);
}

#[test]
fn windows_own_picture_is_blurred_unless_something_live_covers_it() {
    let _com = crate::util::ComApartment::sta();
    let file = std::env::temp_dir().join(format!("fe-wall-{}.png", std::process::id()));
    let px: Vec<u8> = (0..64 * 36).flat_map(|i| if i % 64 < 32 { [255, 0, 0, 255] } else { [0, 0, 255, 255] }).collect();
    std::fs::write(&file, crate::icons::encode_png(64, 36, &px).unwrap()).unwrap();
    let info = |live| WallpaperInfo { monitor_id: "M1".into(), path: Some(file.to_string_lossy().into()), position: "fill", color: "#000000".into(), version: "1".into(), live };
    let mut d = desk();
    d.fx.calm = true;
    d.set_wallpapers(vec![info(false)]);
    with_settings(&mut d, json!({ "wallpaper": { "blur": 30 } }));
    let mid = pixel(&mut d, 960, 900);
    assert!((mid >> 16 & 255) > 60 && (mid & 255) > 60, "{mid:08x}"); // both colours run into each other
    assert_eq!(pixel(&mut d, 600, 900), 0xffff_0000);
    // the accent of the picture
    with_settings(&mut d, json!({ "wallpaper": { "accentFromWallpaper": true } }));
    let Some(Do::FindAccent { from, path }) = d.todo.iter().find(|t| matches!(t, Do::FindAccent { .. })) else { panic!() };
    let (from, found) = (from.clone(), super::wall::accent_of(path));
    assert!(found.is_some());
    d.accent_found(&from, found.clone());
    assert_eq!((d.accent(), Some(d.look.theme.accent)), (found.as_deref().unwrap(), found.as_deref().map(super::settings::parse_color)));
    d.set_wallpapers(vec![info(true)]);
    with_settings(&mut d, json!({ "wallpaper": { "blur": 30 } }));
    assert!(!d.has_wall("M1"));
    let _ = std::fs::remove_file(&file);
}

#[test]
fn a_picture_that_is_gone_leaves_windows_wallpaper() {
    let mut d = desk();
    with_settings(&mut d, json!({ "wallpaper": { "source": "image", "image": "C:\\nowhere\\x.jpg" } }));
    assert!(!d.has_wall("M1") && d.todo.iter().any(|t| matches!(t, Do::Toast(_))));
}

// ---------------------------------------------------------------- painting

/// A desktop with one of everything.
fn zoo() -> (Desk, Vec<String>) {
    let mut d = desk();
    let f = group(&mut d, (4, 0), &["a.txt", "b.txt", "c.txt", "d.txt", "e.txt", "f.txt", "g.txt"], shown_as(GroupDisplay::Fence));
    sized(&mut d, &f, 2, 2);
    let stack = group(&mut d, (8, 0), &["h.txt"], shown_as(GroupDisplay::Stack));
    let tabs = group(&mut d, (9, 0), &["i.txt"], shown_as(GroupDisplay::Tabs));
    let smart = group(&mut d, (10, 0), &[], FolderPatch { kind: Some(Some(GroupKind::Smart)), ..Default::default() });
    d.action("newheading", Some(Placement::new("M1", 0, 8, 2)));
    d.action("newdivider", Some(Placement::new("M1", 0, 8, 3)));
    let mut ids = vec![f, stack, tabs, smart];
    ids.extend(d.layout.headings.keys().cloned());
    d.commit_rename(&ids[4].clone(), "Work");
    d.select(Vec::new());
    d.settle();
    d.todo.clear();
    (d, ids)
}

#[test]
fn fences_headings_and_walls_repaint_what_they_change() {
    for wall in [json!({}), json!({ "groupBox": { "shadow": 1, "glow": 1 }, "wallpaper": { "source": "gradient", "dim": 0.2 } })] {
        let (mut d, ids) = zoo();
        with_settings(&mut d, wall);
        wait(&mut d, 1000);
        let icon = Bitmap { w: 8, h: 8, px: vec![rgba(230, 120, 40, 1.0); 64] };
        d.draw(&mut super::paint::Canvas::new(d.w, d.h).unwrap());
        d.answer_icons(&icon);
        let mut s = Screen::new(&mut d, "hover over blocks");
        let (a, title) = (centre(&d, "a.txt"), part(&d, &ids[0], Part::Title));
        let head = cell(&d, 8, 2);
        for p in [title, a, (a.0, a.1 + 60.0), part(&d, &ids[0], Part::Resize), head, (head.0, head.1 + 96.0), (1500.0, 900.0)] {
            d.mouse_move(p.0, p.1, false);
            s.run(&mut d, 160);
        }
        s.name = "scroll and select in a fence";
        d.wheel(70.0, false, a);
        s.frame(&mut d);
        d.wheel(-70.0, false, a);
        s.frame(&mut d);
        click(&mut d, a, false, false);
        s.frame(&mut d);
        s.name = "drag inside, over and out of a fence";
        let l = centre(&d, "l.txt");
        for (from, way) in [(a, [centre(&d, "b.txt"), title, (900.0, 600.0)]), (l, [a, (a.0 + 70.0, a.1 + 10.0), title])] {
            d.mouse_down(from.0, from.1, false, false);
            d.mouse_move(from.0 + 9.0, from.1, false);
            for p in way {
                d.mouse_move(p.0, p.1, false);
                s.run(&mut d, 240);
            }
            d.back();
            d.mouse_up(from.0, from.1);
            s.run(&mut d, 800);
        }
        s.name = "move a fence and a heading";
        for from in [title, head] {
            d.mouse_down(from.0, from.1, false, false);
            for to in [(from.0 + 120.0, from.1 + 240.0), (from.0 + 400.0, from.1 + 500.0)] {
                d.mouse_move(to.0, to.1, false);
                s.frame(&mut d);
            }
            d.mouse_up(from.0 + 400.0, from.1 + 500.0);
            s.run(&mut d, 800);
        }
        s.name = "resize and fold";
        let r = part(&d, &ids[0], Part::Resize);
        d.mouse_down(r.0, r.1, false, false);
        d.mouse_move(r.0 + 90.0, r.1 + 10.0, false);
        s.frame(&mut d);
        d.mouse_up(r.0 + 90.0, r.1 + 10.0);
        s.run(&mut d, 600);
        let f = part(&d, &ids[0], Part::Fold);
        click(&mut d, f, false, false);
        s.run(&mut d, 200);
        s.name = "edit";
        d.enter_editing();
        s.run(&mut d, 400);
        let badge = d.block_badge(&ids[0]).unwrap();
        assert_eq!(d.badge_at(badge.0 + 8.0, badge.1 + 8.0, false), Some(ids[0].clone()));
        d.leave_editing();
        s.run(&mut d, 600);
        s.name = "fan";
        let stack = centre(&d, &ids[1]);
        click(&mut d, stack, false, false);
        s.run(&mut d, 600);
        assert!(d.fan().is_some());
        d.close_panel();
        s.run(&mut d, 800);
    }
}

#[test]
fn everything_is_drawn_on_two_screens_in_every_page_style() {
    let mut d = two_screens();
    let f = group(&mut d, (4, 1), &["a.txt", "b.txt"], shown_as(GroupDisplay::Fence));
    sized(&mut d, &f, 2, 2);
    let at_ = model::with_span(&Placement::new("M2", 0, 2, 1), 2, 2);
    let l = model::move_to_cell(&d.layout, &d.grids, std::slice::from_ref(&f), &f, &at_, None, 0);
    d.commit(l, None, &[]);
    wait(&mut d, 1000);
    assert_eq!(d.layout.placements[&f].m, "M2");
    let a = centre(&d, "a.txt");
    assert!(a.0 < 1280.0);
    click(&mut d, a, false, false);
    assert_eq!(d.selection(), ["a.txt"]);
    assert_eq!(d.outside_over(a.0, a.1, Keys::default(), true), crate::native_drop::Dest::Accept);
    d.outside_left();
    with_settings(&mut d, json!({ "wallpaper": { "source": "gradient" }, "animation": { "parallax": true } }));
    let mut l = d.layout.clone();
    l.placements.insert("c.txt".into(), Placement::new("M2", 1, 0, 0));
    d.commit(l, None, &[]);
    for mode in [PageTransition::Slide, PageTransition::Cube, PageTransition::Cards, PageTransition::Fade] {
        d.settings.animation.page_transition = mode;
        for page in [1, 0] {
            d.set_page("M2", page);
            for _ in 0..4 {
                wait(&mut d, 100);
                make_walls(&mut d);
                d.draw(&mut super::paint::Canvas::new(d.w, d.h).unwrap());
            }
            wait(&mut d, 1200);
        }
    }
    assert!(d.has_wall("M1") && d.has_wall("M2"));
}

/// Something typed goes on working with a group of every kind open.
#[test]
fn keys_reach_every_kind() {
    let (mut d, ids) = zoo();
    for id in &ids[..4] {
        d.open_folder(id);
        wait(&mut d, 600);
        for k in ["ArrowRight", "ArrowDown", "End", "F2", "Enter"] {
            d.key(&KeyPress { key: k.into(), ..Default::default() }, (10.0, 10.0));
            d.settle();
        }
        d.close_panel();
        wait(&mut d, 600);
    }
    assert!(!d.moving());
}

/// Pictures of one of everything, and where it all is, to compare with the web page's own styles.
/// FE_SHEET_OUT = a folder. `cargo test --lib sheet_of_kinds -- --ignored`
#[test]
#[ignore]
fn sheet_of_kinds() {
    let out = std::env::var("FE_SHEET_OUT").unwrap();
    let save = |name: &str, px: &[u32], w: i32, (l, t, r, b): (i32, i32, i32, i32)| {
        // on the colour the reference has behind it
        let seen = |p: u32, s: u32, bg: u32| ((p >> s & 255) + bg * (255 - (p >> 24)) / 255).min(255) as u8;
        let rgba: Vec<u8> = (t..b).flat_map(|y| (l..r).map(move |x| (y * w + x) as usize)).flat_map(|i| [seen(px[i], 16, 40), seen(px[i], 8, 80), seen(px[i], 0, 120), 255]).collect();
        std::fs::write(format!("{out}/{name}.png"), crate::icons::encode_png((r - l) as u32, (b - t) as u32, &rgba).unwrap()).unwrap();
    };
    let icon = Bitmap { w: 8, h: 8, px: vec![rgba(230, 120, 40, 1.0); 64] };
    let (mut d, ids) = zoo();
    d.fx.calm = true;
    let locked = FolderPatch { lock: Some(Some(GroupLock { method: LockMethod::Pin, hash: Some("ab".repeat(32)), salt: Some("cd".repeat(16)) })), display: Some(Some(GroupDisplay::Fence)), ..Default::default() };
    let l = group(&mut d, (4, 3), &["k.txt"], locked);
    sized(&mut d, &l, 2, 2);
    d.select(vec![ids[0].clone()]);
    let shoot = |d: &mut Desk, name: &str, cut| {
        for _ in 0..2 {
            d.settle();
            let mut c = super::paint::Canvas::new(d.w, d.h).unwrap();
            d.draw(&mut c);
            save(name, &c.pixels(), d.w, cut);
            d.answer_icons(&icon);
        }
    };
    shoot(&mut d, "desktop", (310, 0, 950, 500));
    let t = part(&d, &ids[0], Part::Edit);
    d.mouse_move(t.0, t.1, false);
    shoot(&mut d, "hover", (310, 0, 950, 500));
    with_settings(&mut d, json!({ "wallpaper": { "source": "gradient", "gradient": { "from": "#ff8040", "to": "#2040a0", "angle": 135 }, "dim": 0.1 }, "groupBox": { "shadow": 0.6 } }));
    shoot(&mut d, "wall", (310, 0, 950, 500));
    let v = d.fence_view(&ids[0]).unwrap();
    let mut geo = json!({ "fence": [v.b.x, v.b.y, v.b.w, v.b.h], "cell": [v.geo.cell_w, v.geo.cell_h], "icon": v.icon });
    with_settings(&mut d, json!({}));
    let inner = group(&mut d, (14, 5), &["l.txt"], FolderPatch::default());
    let l = model::move_into_folder(&d.layout, std::slice::from_ref(&inner), &ids[2], None, 0).unwrap();
    d.commit(l, None, &[]);
    for (name, id) in [("tabs", &ids[2]), ("fan", &ids[1])] {
        d.open_folder(id);
        wait(&mut d, 1500);
        for _ in 0..2 {
            let mut f = d.panel_frame(true).unwrap();
            let (w, h) = (f.canvas.w, f.canvas.h);
            save(name, &f.canvas.pixels(), w, (0, 0, w, h));
            if name == "tabs" {
                let g = d.panel_geometry().unwrap();
                geo["card"] = json!([g.card.x - f.x as f64, g.card.y - f.y as f64, g.card.w, g.card.h, w, h]);
            }
            d.answer_icons(&icon);
        }
        d.close_panel();
        wait(&mut d, 500);
    }
    std::fs::write(format!("{out}/geo.json"), geo.to_string()).unwrap();
}
