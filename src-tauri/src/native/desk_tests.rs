//! What the user does, without a window: presses, drags and keys go straight into the desk.

use super::desk::{Desk, Do};
use super::grid;
use super::drag::Target;
use super::history::FileOp;
use super::outside::Keys;
use super::paint::{Area, Canvas};
use super::settings::default_settings;
use super::shortcuts::KeyPress;
use super::types::*;
use super::{model, DesktopItem};
use crate::native_drop::Dest;

fn item(id: &str, kind: &'static str) -> DesktopItem {
    let ext = id.rfind('.').map_or(String::new(), |d| id[d..].to_string());
    DesktopItem {
        id: id.into(),
        kind,
        path: format!("C:\\Desktop\\{id}"),
        parsing_name: format!("C:\\Desktop\\{id}"),
        name: id.into(),
        ext,
        is_shortcut: false,
        is_public: false,
        modified: 1,
        size: 10,
        icon_version: "1".into(),
        recycle_full: None,
    }
}

/// Twelve files a.txt … l.txt, one after another from the top left.
fn desk() -> Desk {
    let items = ('a'..='l').map(|c| item(&format!("{c}.txt"), "file")).collect();
    let mut d = Desk::new(grid::test_env((1920, 1080), (1920, 1032), 48), default_settings(), model::empty_layout(), (1920, 1080), 0, true);
    d.apply_items(items, &[]);
    d.settle();
    d.todo.clear();
    d
}

/// Lets `ms` pass, a frame every 10 ms, like window.rs does.
fn wait(d: &mut Desk, ms: i64) {
    for _ in 0..ms / 10 {
        d.skew += 10;
        d.tick();
        d.settle();
    }
}

fn centre(d: &Desk, id: &str) -> (f64, f64) {
    let b = d.icon_box(id).unwrap_or_else(|| panic!("{id} is not on the page"));
    (b.x + b.w / 2.0, b.y + b.h / 2.0)
}

/// Middle of the icon of a cell.
fn cell(d: &Desk, c: i32, r: i32) -> (f64, f64) {
    let g = grid::primary_grid(&d.grids).unwrap();
    let b = grid::icon_box(g, c, r);
    (g.left + b.x + b.w / 2.0, g.top + b.y + b.h / 2.0)
}

fn at(d: &Desk, id: &str) -> Option<(i32, i32)> {
    d.layout.placements.get(id).map(|p| (p.c, p.r))
}

fn click(d: &mut Desk, (x, y): (f64, f64), ctrl: bool, in_panel: bool) {
    d.mouse_down(x, y, ctrl, in_panel);
    d.mouse_up(x, y);
    d.settle();
}

/// Press at `from`, then move to `to` in two steps and stay for `wait` ms.
fn hold(d: &mut Desk, from: (f64, f64), to: (f64, f64), in_panel: bool, wait: i64) {
    d.mouse_down(from.0, from.1, false, in_panel);
    d.mouse_move(from.0 + 8.0, from.1, in_panel);
    d.settle();
    d.mouse_move(to.0, to.1, in_panel);
    d.settle();
    d.skew += wait;
    d.tick();
    d.drag_tick(to.0, to.1);
    d.settle();
}

fn drag(d: &mut Desk, from: (f64, f64), to: (f64, f64)) {
    hold(d, from, to, false, 0);
    d.mouse_up(to.0, to.1);
    d.settle();
}

fn key(d: &mut Desk, key: &str, ctrl: bool, shift: bool) -> bool {
    let code = key.chars().next().filter(|c| key.len() == 1 && c.is_ascii_alphanumeric()).map(|c| c.to_ascii_uppercase());
    d.key(&KeyPress { key: key.into(), code, ctrl, shift, ..Default::default() }, (960.0, 500.0))
}

fn only_group(d: &Desk) -> String {
    assert_eq!(d.layout.folders.len(), 1);
    d.layout.folders.keys().next().unwrap().clone()
}

/// a.txt and b.txt in a group, closed.
fn with_group() -> (Desk, String) {
    let mut d = desk();
    let (a, b) = (centre(&d, "a.txt"), centre(&d, "b.txt"));
    drag(&mut d, a, b);
    wait(&mut d, 1500);
    let g = only_group(&d);
    d.close_panel();
    wait(&mut d, 1000);
    d.todo.clear();
    (d, g)
}

#[test]
fn clicks_select() {
    let mut d = desk();
    let (a, b) = (centre(&d, "a.txt"), centre(&d, "b.txt"));
    click(&mut d, a, false, false);
    assert_eq!(d.selection(), ["a.txt"]);
    click(&mut d, b, true, false);
    assert_eq!(d.selection(), ["a.txt", "b.txt"]);
    click(&mut d, a, true, false);
    assert_eq!(d.selection(), ["b.txt"]);
    click(&mut d, (1500.0, 700.0), false, false);
    assert!(d.selection().is_empty());
}

#[test]
fn a_double_click_opens_once() {
    let mut d = desk();
    let a = centre(&d, "a.txt");
    click(&mut d, a, false, false);
    d.double_click(a.0, a.1, false);
    d.mouse_up(a.0, a.1);
    let opened = d.todo.iter().filter(|t| matches!(t, Do::Open { id, .. } if id == "a.txt")).count();
    assert_eq!(opened, 1);
}

#[test]
fn a_marquee_selects_what_it_touches() {
    let mut d = desk();
    let (from, to) = ((1500.0, 900.0), cell(&d, 0, 1));
    d.mouse_down(from.0, from.1, false, false);
    d.mouse_move(800.0, 600.0, false);
    assert!(d.selection().is_empty());
    d.mouse_move(to.0, to.1, false);
    let g = grid::primary_grid(&d.grids).unwrap();
    let expected = d.layout.placements.values().filter(|p| p.r >= 1 && p.c <= 1500 / g.cell_w as i32).count();
    assert_eq!(d.selection().len(), expected);
    assert!(!d.selection().contains(&"a.txt".to_string()), "a.txt is above the box");
    d.mouse_up(to.0, to.1);
    assert_eq!(d.selection().len(), expected, "letting go keeps the selection");
}

#[test]
fn an_icon_moves_to_a_free_cell_and_back() {
    let mut d = desk();
    let before = d.layout.clone();
    let (from, to) = (centre(&d, "a.txt"), cell(&d, 10, 4));
    drag(&mut d, from, to);
    assert_eq!(at(&d, "a.txt"), Some((10, 4)));
    assert_eq!(d.layout.placements.len(), 12);
    assert!(d.todo.contains(&Do::DragStarted) && d.todo.contains(&Do::DragEnded) && d.todo.contains(&Do::Save));
    let after = d.layout.clone();
    assert!(key(&mut d, "z", true, false));
    assert_eq!(d.layout.placements, before.placements);
    assert!(key(&mut d, "y", true, false));
    assert_eq!(d.layout.placements, after.placements);
}

#[test]
fn escape_cancels_a_drag() {
    let mut d = desk();
    let before = d.layout.clone();
    let (from, to) = (centre(&d, "a.txt"), cell(&d, 10, 4));
    hold(&mut d, from, to, false, 0);
    assert!(d.dragging());
    key(&mut d, "Escape", false, false);
    assert!(!d.dragging());
    d.mouse_up(to.0, to.1);
    assert_eq!(d.layout, before);
}

#[test]
fn a_locked_layout_stays() {
    let mut d = desk();
    d.settings.behavior.lock_layout = true;
    let before = d.layout.clone();
    let (from, to) = (centre(&d, "a.txt"), cell(&d, 10, 4));
    drag(&mut d, from, to);
    assert_eq!(d.layout, before);
    assert!(!d.dragging());
}

#[test]
fn several_icons_move_together() {
    let mut d = desk();
    let (a, b) = (centre(&d, "a.txt"), centre(&d, "b.txt"));
    click(&mut d, a, false, false);
    click(&mut d, b, true, false);
    let to = cell(&d, 10, 2);
    drag(&mut d, b, to);
    assert_eq!(at(&d, "b.txt"), Some((10, 2)), "the one that was grabbed lands under the pointer");
    assert!(at(&d, "a.txt").is_some_and(|c| c.0 >= 10), "{:?}", at(&d, "a.txt"));
    assert_eq!(d.selection().len(), 2);
}

#[test]
fn the_edge_of_a_taken_cell_swaps() {
    let mut d = desk();
    let (from, target) = (centre(&d, "a.txt"), at(&d, "c.txt").unwrap());
    let (origin, g) = (at(&d, "a.txt").unwrap(), grid::primary_grid(&d.grids).unwrap().clone());
    let (x, y) = grid::cell_xy(&g, target.0, target.1);
    let edge = (g.left + x + 2.0, g.top + y + g.cell_h - 3.0);
    hold(&mut d, from, edge, false, 300);
    d.mouse_up(edge.0, edge.1);
    assert_eq!((at(&d, "a.txt"), at(&d, "c.txt")), (Some(target), Some(origin)));
}

#[test]
fn an_icon_on_an_icon_makes_a_group() {
    let mut d = desk();
    let before = d.layout.clone();
    let (a, b) = (centre(&d, "a.txt"), centre(&d, "b.txt"));
    drag(&mut d, a, b);
    let g = only_group(&d);
    assert_eq!(d.layout.folders[&g].children.len(), 2);
    assert!(d.panel.is_none(), "the icon goes in first");
    wait(&mut d, 300);
    assert_eq!(d.panel_folder(), Some(g.as_str()), "the new group is open");
    assert!(d.todo.iter().any(|t| matches!(t, Do::Rename(e) if e.id == g)), "and asks for its name");
    d.commit_rename(&g, "  Work ");
    assert_eq!(d.name_of(&g), "Work");
    d.close_panel();
    d.step(true);
    d.step(true);
    assert_eq!((&d.layout.placements, d.layout.folders.len()), (&before.placements, 0));
}

#[test]
fn an_icon_goes_into_a_group_and_out_again() {
    let (mut d, g) = with_group();
    let (c, tile) = (centre(&d, "c.txt"), centre(&d, &g));
    drag(&mut d, c, tile);
    assert_eq!(d.layout.folders[&g].children.last().map(String::as_str), Some("c.txt"));
    assert_eq!(at(&d, "c.txt"), None);

    // open it, press its first icon and leave the card
    click(&mut d, tile, false, false);
    wait(&mut d, 800);
    assert_eq!(d.panel_folder(), Some(g.as_str()));
    let geo = d.panel_geometry().unwrap();
    let first = d.panel_entries()[0].clone();
    let (x, y) = geo.slot(0, 0.0);
    let from = (x + geo.cell_w / 2.0, y + 30.0);
    assert_eq!(d.panel_entry_at(from.0, from.1), Some(first.clone()));
    let to = cell(&d, 20, 8);
    hold(&mut d, from, to, true, 600);
    assert!(d.panel.is_none(), "staying outside closes the group");
    d.drag_tick(to.0, to.1);
    d.mouse_up(to.0, to.1);
    assert_eq!(at(&d, &first), Some((20, 8)));
    assert_eq!(d.layout.folders[&g].children.len(), 2);
}

#[test]
fn icons_change_places_inside_a_group() {
    let (mut d, g) = with_group();
    let (c, tile) = (centre(&d, "c.txt"), centre(&d, &g));
    drag(&mut d, c, tile);
    click(&mut d, tile, false, false);
    wait(&mut d, 800);
    let before = d.panel_entries();
    let geo = d.panel_geometry().unwrap();
    let slot = |i: usize| {
        let (x, y) = geo.slot(i, 0.0);
        (x + geo.cell_w / 2.0, y + 30.0)
    };
    // the right edge of the last slot: its icon makes room instead of becoming a group
    let end = (slot(2).0 + geo.cell_w / 2.0 - 2.0, slot(2).1 + 40.0);
    hold(&mut d, slot(0), end, true, 200);
    d.mouse_up(end.0, end.1);
    assert_eq!(d.panel_entries(), [before[1].clone(), before[2].clone(), before[0].clone()]);
    assert!(d.panel.is_some());
}

#[test]
fn staying_over_a_group_opens_it() {
    let (mut d, g) = with_group();
    let (c, tile) = (centre(&d, "c.txt"), centre(&d, &g));
    hold(&mut d, c, tile, false, 1000);
    assert_eq!(d.panel_folder(), Some(g.as_str()));
    assert!(d.dragging());
    d.mouse_up(tile.0, tile.1);
    assert_eq!(d.layout.folders[&g].children.len(), 3, "dropped before reaching the card: still into the group");
}

#[test]
fn arrows_walk_and_shift_extends() {
    let mut d = desk();
    let a = centre(&d, "a.txt");
    click(&mut d, a, false, false);
    assert!(key(&mut d, "ArrowDown", false, false));
    assert_eq!(d.selection(), ["b.txt"]);
    assert!(key(&mut d, "ArrowDown", false, true));
    let mut sel = d.selection().to_vec();
    sel.sort();
    assert_eq!(sel, ["b.txt", "c.txt"]);
    key(&mut d, "a", true, false);
    assert_eq!(d.selection().len(), 12);
    key(&mut d, "Escape", false, false);
    assert!(d.selection().is_empty());
    assert!(!key(&mut d, "x", false, false), "a letter types");
}

#[test]
fn enter_opens_and_arrows_walk_in_a_group() {
    let (mut d, g) = with_group();
    let tile = centre(&d, &g);
    click(&mut d, tile, false, false);
    let list = d.panel_entries();
    key(&mut d, "ArrowRight", false, false);
    assert_eq!(d.selection(), [list[0].clone()]);
    key(&mut d, "ArrowRight", false, false);
    assert_eq!(d.selection(), [list[1].clone()]);
    d.todo.clear();
    key(&mut d, "Enter", false, false);
    assert!(matches!(&d.todo[0], Do::Open { id, .. } if *id == list[1]));
}

#[test]
fn delete_recycles_and_undo_asks_for_the_file_back() {
    let mut d = desk();
    let a = centre(&d, "a.txt");
    click(&mut d, a, false, false);
    d.todo.clear();
    key(&mut d, "Delete", false, false);
    let Some(Do::Recycle { ids, paths, permanent: false }) = d.todo.pop() else { panic!("{:?}", d.todo) };
    assert_eq!(at(&d, "a.txt"), Some((0, 0)), "nothing happens before Windows is done");
    d.deleted(&ids, Some(FileOp::Recycle(paths)));
    assert_eq!(at(&d, "a.txt"), None);
    d.todo.clear();
    d.step(true);
    let Some(Do::FileStep { undoing: true, count, .. }) = d.todo.pop() else { panic!() };
    d.step_done(true, true, count);
    assert_eq!(at(&d, "a.txt"), Some((0, 0)));
}

#[test]
fn a_failed_undo_can_be_tried_again() {
    let mut d = desk();
    d.deleted(&["a.txt".to_string()], Some(FileOp::Recycle(vec!["x".into()])));
    d.todo.clear();
    d.step(true);
    let Some(Do::FileStep { count, .. }) = d.todo.pop() else { panic!() };
    d.step_done(true, false, count);
    assert_eq!(at(&d, "a.txt"), None);
    d.todo.clear();
    d.step(true);
    assert!(matches!(d.todo.last(), Some(Do::FileStep { .. })));
}

#[test]
fn a_renamed_file_keeps_its_place() {
    let mut d = desk();
    let a = centre(&d, "a.txt");
    click(&mut d, a, false, false);
    key(&mut d, "F2", false, false);
    let Some(Do::Rename(e)) = d.todo.pop() else { panic!() };
    assert_eq!((e.name.as_str(), e.select), ("a.txt", 1));
    d.commit_rename(&e.id, "notes.txt");
    let Some(Do::RenameFile { id, path, name }) = d.todo.pop() else { panic!() };
    d.renamed(&id, path, &name, Ok("C:\\Desktop\\notes.txt".into()));
    assert_eq!(at(&d, "c:\\desktop\\notes.txt"), Some((0, 0)));
    assert_eq!(at(&d, "a.txt"), None);
}

#[test]
fn resizing_with_the_wheel_comes_back_to_the_same_places() {
    let mut d = desk();
    let (from, to) = (centre(&d, "a.txt"), cell(&d, 20, 9));
    drag(&mut d, from, to);
    let (before, size) = (d.layout.placements.clone(), d.settings.grid.icon_scale);
    let mut moved = false;
    for dir in [-100.0, 100.0] {
        for _ in 0..6 {
            d.wheel(dir, true, (900.0, 500.0));
            moved |= d.layout.placements != before;
        }
    }
    assert!(moved, "the last column doesn't exist at a larger size");
    let mut s = d.settings.clone();
    s.grid.icon_scale = size; // six steps up and down may round a little differently
    d.change_settings(s);
    assert_eq!(d.layout.placements, before);
}

#[test]
fn the_wheel_turns_one_page_at_a_time() {
    let mut d = desk();
    let m = grid::primary_grid(&d.grids).unwrap().monitor_id.clone();
    let mut l = d.layout.clone();
    l.placements.get_mut("l.txt").unwrap().p = 1;
    d.commit(l, None, &[]);
    d.wheel(100.0, false, (900.0, 500.0));
    d.wheel(100.0, false, (900.0, 500.0));
    assert_eq!(d.page(&m), 1);
    d.skew += 500;
    d.wheel(100.0, false, (900.0, 500.0));
    assert_eq!(d.page(&m), 1, "there is no third page");
    d.skew += 500;
    d.wheel(-100.0, false, (900.0, 500.0));
    assert_eq!(d.page(&m), 0);
}

#[test]
fn two_clicks_on_the_empty_desktop_hide_the_icons() {
    let mut d = desk();
    let p = (1500.0, 700.0);
    for shown in [false, true] {
        click(&mut d, p, false, false);
        d.double_click(p.0, p.1, false);
        d.mouse_up(p.0, p.1);
        assert_eq!(d.settings.behavior.show_icons, shown);
        d.skew += 5000;
    }
}

#[test]
fn a_new_file_lands_where_the_menu_was_opened() {
    let mut d = desk();
    let (x, y) = cell(&d, 12, 5);
    d.right_click(x, y, false);
    assert!(matches!(d.todo.last(), Some(Do::DesktopMenu(..))));
    let mut items = d.raw_items();
    items.push(item("new.txt", "file"));
    d.apply_items(items, &[]);
    assert_eq!(at(&d, "new.txt"), Some((12, 5)));
    d.rename_new_item();
    assert!(matches!(d.todo.last(), Some(Do::Rename(e)) if e.id == "new.txt"));
}

#[test]
fn everything_draws_in_every_state() {
    let (mut d, g) = with_group();
    let mut c = Canvas::new(d.w, d.h).unwrap();
    let tile = centre(&d, &g);
    let from = centre(&d, "c.txt");
    d.draw(&mut c);
    hold(&mut d, from, tile, false, 0);
    d.draw(&mut c);
    d.mouse_up(tile.0, tile.1);
    click(&mut d, tile, false, false);
    let win = d.panel_geometry().unwrap().window();
    let mut p = Canvas::new(win.w as i32, win.h as i32).unwrap();
    d.draw_panel(&mut p);
    assert!(p.pixels().iter().any(|p| p >> 24 > 200), "the card is there");
    d.draw(&mut c);
    assert!(d.take_dirty().iter().all(|a| a.l >= 0 && a.t >= 0 && a.r <= d.w && a.b <= d.h));
}

// ---------------------------------------------------------------- what moves

fn corner(d: &Desk, id: &str) -> (f64, f64) {
    d.corner_of(id).unwrap()
}

fn near(a: (f64, f64), b: (f64, f64), by: f64) -> bool {
    (a.0 - b.0).hypot(a.1 - b.1) <= by
}

fn rest(d: &Desk, id: &str) -> (f64, f64) {
    let (p, g) = (&d.layout.placements[id], grid::primary_grid(&d.grids).unwrap());
    let (x, y) = grid::cell_xy(g, p.c, p.r);
    (g.left + x, g.top + y)
}

#[test]
fn a_dropped_icon_flies_from_where_it_was_let_go() {
    let mut d = desk();
    let (from, to) = (centre(&d, "a.txt"), cell(&d, 10, 4));
    let grab = (from.0 - corner(&d, "a.txt").0, from.1 - corner(&d, "a.txt").1);
    let to = (to.0 + 14.0, to.1 + 9.0);
    drag(&mut d, from, to);
    assert!(near(corner(&d, "a.txt"), (to.0 - grab.0, to.1 - grab.1), 0.01), "it starts under the pointer");
    wait(&mut d, 100);
    let half = corner(&d, "a.txt");
    assert!(d.moving() && !near(half, rest(&d, "a.txt"), 1.0));
    wait(&mut d, 600);
    assert_eq!(corner(&d, "a.txt"), rest(&d, "a.txt"));
    assert!(!d.moving());
}

#[test]
fn a_cancelled_drag_flies_home() {
    let mut d = desk();
    let (from, to) = (centre(&d, "a.txt"), cell(&d, 12, 5));
    hold(&mut d, from, to, false, 0);
    key(&mut d, "Escape", false, false);
    d.settle();
    assert!(corner(&d, "a.txt").0 > 500.0, "still where it was let go");
    wait(&mut d, 600);
    assert_eq!(corner(&d, "a.txt"), rest(&d, "a.txt"));
}

#[test]
fn an_icon_makes_room_smoothly() {
    let mut d = desk();
    let (from, target) = (centre(&d, "a.txt"), at(&d, "c.txt").unwrap());
    let before = corner(&d, "c.txt");
    let g = grid::primary_grid(&d.grids).unwrap().clone();
    let (x, y) = grid::cell_xy(&g, target.0, target.1);
    hold(&mut d, from, (g.left + x + 2.0, g.top + y + g.cell_h - 3.0), false, 300);
    assert_eq!(corner(&d, "c.txt"), before, "it starts from its own cell");
    wait(&mut d, 80);
    assert_ne!(corner(&d, "c.txt"), before);
}

#[test]
fn hovering_lifts_an_icon_and_lets_it_down_again() {
    let mut d = desk();
    d.settings.animation.hover = HoverEffect::Lift;
    let a = centre(&d, "a.txt");
    d.mouse_move(a.0, a.1, false);
    d.settle();
    assert_eq!(d.pose("a.txt").dy, 0.0);
    wait(&mut d, 200);
    assert_eq!((d.pose("a.txt").dy, d.pose("a.txt").back), (-3.0, 1.0));
    assert!(!d.moving(), "an icon that is just hovered needs no frames");
    d.mouse_leave();
    d.settle();
    wait(&mut d, 600);
    assert!(d.pose("a.txt").is_plain() && d.pose("a.txt").back == 0.0 && !d.moving());
}

#[test]
fn what_is_held_over_an_icon_makes_it_grow() {
    let mut d = desk();
    let (a, b) = (centre(&d, "a.txt"), centre(&d, "b.txt"));
    hold(&mut d, a, b, false, 0);
    wait(&mut d, 500);
    assert!((d.pose("b.txt").scale - 1.14).abs() < 1e-9 && d.pose("b.txt").plate == 1.0);
    key(&mut d, "Escape", false, false);
    d.settle();
    wait(&mut d, 700);
    assert!(d.pose("b.txt").is_plain());
}

#[test]
fn nothing_moves_when_windows_wants_no_animations() {
    let mut d = desk();
    d.fx.calm = true;
    let (a, b, free) = (centre(&d, "a.txt"), centre(&d, "b.txt"), cell(&d, 10, 4));
    drag(&mut d, a, free);
    assert_eq!(corner(&d, "a.txt"), rest(&d, "a.txt"));
    assert!(!d.moving());
    let a = centre(&d, "a.txt");
    drag(&mut d, a, b);
    assert!(d.panel.is_some(), "the new group opens at once");
    d.settle();
    assert!(!d.moving());
    d.close_panel();
    d.settle();
    assert!(!d.moving() && d.panel_frame(true).is_none());
}

#[test]
fn a_group_comes_out_of_its_tile_and_goes_back() {
    let (mut d, g) = with_group();
    for style in [OpenStyle::Zoom, OpenStyle::Spring, OpenStyle::Flip, OpenStyle::Blur, OpenStyle::Fade] {
        d.settings.animation.open_style = style;
        let tile = centre(&d, &g);
        click(&mut d, tile, false, false);
        let mut first = None;
        let mut frames = 0;
        while d.moving() {
            let f = d.panel_frame(false).unwrap();
            first.get_or_insert((f.x + f.canvas.w, f.canvas.w));
            d.skew += 10;
            d.tick();
            d.settle();
            frames += 1;
            assert!(frames < 200, "{style:?} never ends");
        }
        assert!(frames > 15, "{style:?} took {frames} frames");
        // at rest it is exactly the picture drawn without any motion
        let mut f = d.panel_frame(true).unwrap();
        let win = d.panel_geometry().unwrap().window();
        assert_eq!((f.canvas.w, f.canvas.h), (win.w.round() as i32, win.h.round() as i32));
        assert!(f.canvas.pixels().iter().filter(|p| **p >> 24 > 200).count() > 20_000, "{style:?}: the card is there");
        d.close_panel();
        d.settle();
        assert!(d.panel.is_none() && d.panel_frame(false).is_some(), "{style:?}: it is still seen");
        wait(&mut d, 1000);
        assert!(d.panel_frame(false).is_none() && !d.moving(), "{style:?}: gone");
    }
}

#[test]
fn an_inner_group_slides_in() {
    let (mut d, g) = with_group();
    let (c, e, tile) = (centre(&d, "c.txt"), centre(&d, "e.txt"), centre(&d, &g));
    // a second group goes into the first
    drag(&mut d, c, e);
    wait(&mut d, 1500);
    d.close_panel();
    wait(&mut d, 1000);
    let inner = d.layout.folders.keys().find(|k| **k != g).unwrap().clone();
    let from = centre(&d, &inner);
    drag(&mut d, from, tile);
    wait(&mut d, 1000);
    click(&mut d, tile, false, false);
    wait(&mut d, 1000);
    d.panel_enter(&inner);
    d.settle();
    assert!(d.moving());
    wait(&mut d, 100);
    assert!(d.panel_frame(true).is_some());
    wait(&mut d, 1000);
    assert!(!d.moving() && d.panel_folder() == Some(inner.as_str()));
    d.panel_back();
    wait(&mut d, 1000);
    assert!(!d.moving() && d.panel_folder() == Some(g.as_str()));
}

/// The canvas window.rs keeps: only what changed is painted on it. Every frame it must look like a
/// picture painted from scratch.
struct Screen {
    c: Canvas,
    name: &'static str,
}

impl Screen {
    fn new(d: &mut Desk, name: &'static str) -> Screen {
        let mut c = Canvas::new(d.w, d.h).unwrap();
        d.take_dirty();
        d.draw(&mut c);
        Screen { c, name }
    }

    fn frame(&mut self, d: &mut Desk) {
        d.settle();
        for a in d.take_dirty() {
            self.c.set_clip(a);
            d.draw(&mut self.c);
        }
        let mut whole = Canvas::new(d.w, d.h).unwrap();
        d.draw(&mut whole);
        let (a, b) = (self.c.pixels(), whole.pixels());
        if let Some(i) = (0..a.len()).find(|i| a[*i] != b[*i]) {
            panic!("{}: pixel {}, {} is {:08x}, should be {:08x}", self.name, i as i32 % d.w, i as i32 / d.w, a[i], b[i]);
        }
    }

    fn run(&mut self, d: &mut Desk, ms: i64) {
        for _ in 0..ms / 40 {
            d.skew += 40;
            d.tick();
            self.frame(d);
        }
    }
}

#[test]
fn painting_only_what_changed_looks_like_painting_everything() {
    for effect in [HoverEffect::None, HoverEffect::Lift, HoverEffect::Grow, HoverEffect::Tilt, HoverEffect::Glow, HoverEffect::Bounce, HoverEffect::Magnify] {
        let mut d = desk();
        d.settings.animation.hover = effect;
        let mut s = Screen::new(&mut d, "hover");
        for (x, y) in [(20.0, 30.0), (60.0, 40.0), (40.0, 130.0), (45.0, 230.0), (900.0, 700.0)] {
            d.mouse_move(x, y, false);
            s.run(&mut d, 80);
        }
        s.run(&mut d, 600);
    }

    let (mut d, g) = with_group();
    let mut s = Screen::new(&mut d, "drag");
    let (c, e, tile) = (centre(&d, "c.txt"), centre(&d, "e.txt"), centre(&d, &g));
    d.mouse_down(c.0, c.1, false, false);
    for (x, y) in [(c.0 + 9.0, c.1), (300.0, 200.0), e, (e.0 + 30.0, e.1 + 44.0), tile, (700.0, 500.0)] {
        d.mouse_move(x, y, false);
        s.run(&mut d, 240);
    }
    d.mouse_up(700.0, 500.0);
    s.run(&mut d, 600);

    let mut s = Screen::new(&mut d, "marquee");
    d.mouse_down(600.0, 600.0, false, false);
    for (x, y) in [(500.0, 400.0), (20.0, 20.0), (400.0, 300.0)] {
        d.mouse_move(x, y, false);
        s.frame(&mut d);
    }
    d.mouse_up(400.0, 300.0);
    s.frame(&mut d);

    let mut s = Screen::new(&mut d, "group");
    click(&mut d, tile, false, false);
    s.frame(&mut d);
    s.run(&mut d, 600);
    d.close_panel();
    s.run(&mut d, 800);
}

#[test]
fn pages_move_in_every_style() {
    for mode in [PageTransition::Slide, PageTransition::Cube, PageTransition::Cards, PageTransition::Fade] {
        let mut d = desk();
        d.settings.animation.page_transition = mode;
        let mut l = d.layout.clone();
        l.placements.get_mut("l.txt").unwrap().p = 1;
        d.commit(l, None, &[]);
        d.settle();
        let m = grid::primary_grid(&d.grids).unwrap().monitor_id.clone();
        let mut s = Screen::new(&mut d, "pages");
        d.turn_page(&m, 1);
        s.frame(&mut d);
        s.run(&mut d, 120);
        let pos = d.page_pos(&m);
        assert!(pos > 0.05 && pos < 1.2 && d.moving(), "{mode:?}: {pos}");
        s.run(&mut d, 900);
        assert!(d.page_pos(&m) == 1.0 && !d.moving(), "{mode:?}");
        assert!(d.entry_at(30.0, 30.0).is_none(), "the first page is out of the way");
    }
}

#[test]
fn page_dots_show_the_pages_and_take_clicks() {
    for style in [IndicatorStyle::Dots, IndicatorStyle::Line, IndicatorStyle::Numbers] {
        for position in [IndicatorPosition::Bottom, IndicatorPosition::Top, IndicatorPosition::Left, IndicatorPosition::Right] {
            let mut d = desk();
            (d.settings.page_indicator.style, d.settings.page_indicator.position) = (style, position);
            let g = grid::primary_grid(&d.grids).unwrap().clone();
            assert!(d.dots(&g).is_none(), "one page needs no dots");
            let mut l = d.layout.clone();
            l.placements.get_mut("l.txt").unwrap().p = 1;
            d.commit(l, None, &[]);
            let (pill, _) = d.dots(&g).unwrap();
            assert!(pill.x >= 0.0 && pill.y >= 0.0 && pill.x + pill.w <= 1920.0 && pill.y + pill.h <= 1032.0, "{pill:?}");
            click(&mut d, (pill.x + pill.w - 3.0, pill.y + pill.h - 3.0), false, false);
            assert_eq!(d.page(&g.monitor_id), 1, "{style:?} {position:?}");
            wait(&mut d, 900);
            click(&mut d, (pill.x + 3.0, pill.y + 3.0), false, false);
            assert_eq!(d.page(&g.monitor_id), 0);
        }
    }
}

#[test]
fn the_dragged_icon_shrinks_over_what_takes_it() {
    let (mut d, g) = with_group();
    let (c, tile) = (centre(&d, "c.txt"), centre(&d, &g));
    let ink = |d: &mut Desk| {
        let (mut canvas, grip) = d.ghost_frame().unwrap();
        assert!(Area { l: 0, t: 0, r: canvas.w, b: canvas.h }.intersect(Area { l: grip.0, t: grip.1, r: grip.0 + 1, b: grip.1 + 1 }) != Area::default());
        canvas.pixels().iter().filter(|p| **p >> 24 > 20).count()
    };
    hold(&mut d, c, (800.0, 500.0), false, 0);
    wait(&mut d, 400);
    let free = ink(&mut d);
    d.mouse_move(tile.0, tile.1, false);
    wait(&mut d, 400);
    assert!(ink(&mut d) < free);
}

#[test]
fn sounds_only_when_they_are_switched_on() {
    for on in [false, true] {
        let mut d = desk();
        d.settings.animation.sounds = on;
        let (a, b) = (centre(&d, "a.txt"), centre(&d, "b.txt"));
        drag(&mut d, a, b);
        wait(&mut d, 400);
        assert_eq!(d.todo.iter().filter(|t| matches!(t, Do::Sound(_))).count(), if on { 2 } else { 0 }, "merge and open");
    }
}

// ---------------------------------------------------------------- editing, sizes, files from outside

#[test]
fn holding_an_icon_starts_editing_and_escape_ends_it() {
    let (mut d, g) = with_group();
    let tile = centre(&d, &g);
    d.mouse_down(tile.0, tile.1, false, false);
    assert!(d.todo.contains(&Do::LongPress));
    d.long_press();
    d.mouse_up(tile.0, tile.1);
    d.settle();
    assert!(d.editing() && d.panel.is_none(), "letting go doesn't open the group");
    let turns: Vec<f64> = (0..6)
        .map(|_| {
            wait(&mut d, 60);
            d.pose("c.txt").turn
        })
        .collect();
    assert!(turns.iter().any(|t| *t != turns[0]) && turns.iter().all(|t| t.abs() <= 1.8), "{turns:?}");
    assert!(d.moving());
    key(&mut d, "Escape", false, false);
    wait(&mut d, 800);
    assert!(!d.editing() && !d.moving() && d.pose("c.txt").turn == 0.0);
}

#[test]
fn a_press_that_moved_or_ended_is_not_a_long_one() {
    let mut d = desk();
    let a = centre(&d, "a.txt");
    click(&mut d, a, false, false);
    d.long_press();
    assert!(!d.editing());
    d.mouse_down(a.0, a.1, false, false);
    d.mouse_move(a.0 + 40.0, a.1, false);
    d.long_press();
    assert!(!d.editing() && d.dragging());
}

#[test]
fn badges_remove_and_clicks_open_nothing_while_editing() {
    let (mut d, g) = with_group();
    d.enter_editing();
    wait(&mut d, 300);
    let c = centre(&d, "c.txt");
    d.todo.clear();
    d.double_click(c.0, c.1, false);
    assert!(!d.todo.iter().any(|t| matches!(t, Do::Open { .. })));
    let b = d.icon_box("c.txt").unwrap();
    d.mouse_down(b.x + 1.0, b.y + 1.0, false, false);
    assert!(matches!(d.todo.last(), Some(Do::AskRecycle { id, .. }) if id == "c.txt"), "a file asks first");
    let b = d.icon_box(&g).unwrap();
    d.mouse_down(b.x + 1.0, b.y + 1.0, false, false);
    assert!(d.layout.folders.is_empty(), "a group is dissolved");
    assert_eq!(d.layout.placements.len(), 12, "what was in it stays");
    assert!(d.editing());
    click(&mut d, (1500.0, 800.0), false, false);
    assert!(!d.editing(), "a click on the empty desktop ends it");
}

#[test]
fn a_locked_layout_cannot_be_edited() {
    let mut d = desk();
    d.settings.behavior.lock_layout = true;
    d.enter_editing();
    assert!(!d.editing());
}

#[test]
fn editing_and_sizes_repaint_what_they_change() {
    let (mut d, _) = with_group();
    d.settings.labels.show_size = true;
    let mut s = Screen::new(&mut d, "edit");
    d.enter_editing();
    s.frame(&mut d);
    s.run(&mut d, 400);
    d.leave_editing();
    s.run(&mut d, 600);
    let c = centre(&d, "c.txt");
    click(&mut d, c, false, false);
    s.frame(&mut d);
    click(&mut d, (1500.0, 800.0), false, false);
    s.frame(&mut d);
}

#[test]
fn sizes_add_up_groups_and_ask_for_folders_once() {
    let (mut d, g) = with_group();
    let mut items = d.raw_items();
    items.push(item("real", "folder"));
    d.apply_items(items, &[]);
    assert_eq!(d.size_text("c.txt"), None, "switched off");
    d.settings.labels.show_size = true;
    d.settings.language = Language::En;
    assert_eq!(d.size_text("c.txt").as_deref(), Some("10 bytes"));
    assert_eq!(d.size_text(&g).as_deref(), Some("20 bytes"));
    d.todo.clear();
    assert_eq!(d.size_text("real").as_deref(), Some("…"));
    d.size_text("real");
    assert_eq!(d.todo.iter().filter(|t| matches!(t, Do::SumFolder { .. })).count(), 1);
    d.folder_summed("C:\\Desktop\\real", 1, Some(2048));
    assert_eq!(d.size_text("real").as_deref(), Some("2 KB"));
}

const NONE: Keys = Keys { ctrl: false, shift: false };

#[test]
fn files_from_outside_land_where_they_are_dropped() {
    let mut d = desk();
    let (x, y) = cell(&d, 9, 3);
    assert_eq!(d.outside_over(x, y, NONE, true), Dest::Accept);
    d.outside_dropped(x, y, NONE, vec!["D:\\x.txt".into()]);
    let Some(Do::Import { paths, target }) = d.todo.pop() else { panic!("{:?}", d.todo) };
    assert_eq!(paths, ["D:\\x.txt"]);
    // Windows copied it to the desktop: first we hear its name, then it is in the list
    d.place_imported(vec!["C:\\Desktop\\x.txt".into()], target);
    let mut items = d.raw_items();
    items.push(item("c:\\desktop\\x.txt", "file"));
    d.apply_items(items, &[]);
    assert_eq!(at(&d, "c:\\desktop\\x.txt"), Some((9, 3)));
}

#[test]
fn files_from_outside_go_into_groups_and_make_new_ones() {
    let (mut d, g) = with_group();
    let tile = centre(&d, &g);
    d.outside_over(tile.0, tile.1, NONE, true);
    d.settle();
    assert_eq!(d.outside, Some(Target::Into(g.clone())));
    wait(&mut d, 500);
    assert!(d.pose(&g).scale > 1.1, "the group shows it takes them");
    d.outside_dropped(tile.0, tile.1, NONE, vec!["C:\\new.txt".into()]);
    d.place_imported(vec!["C:\\Desktop\\new.txt".into()], Target::Into(g.clone()));
    let mut items = d.raw_items();
    items.push(item("c:\\desktop\\new.txt", "file"));
    items.push(item("c:\\desktop\\other.txt", "file"));
    d.apply_items(items, &[]);
    assert!(d.layout.folders[&g].children.iter().any(|c| c.ends_with("new.txt")));
    // onto a single icon: a group of the two
    let c = centre(&d, "c.txt");
    d.outside_over(c.0, c.1, NONE, true);
    assert_eq!(d.outside, Some(Target::Merge("c.txt".into())));
    d.place_imported(vec!["C:\\Desktop\\other.txt".into()], Target::Merge("c.txt".into()));
    assert_eq!(d.layout.folders.len(), 2);
    d.outside_left();
    d.settle();
    wait(&mut d, 600);
    assert!(!d.moving());
}

#[test]
fn files_out_of_an_archive_go_to_a_folder() {
    let mut d = desk();
    d.env.desktop_dir = "C:\\Desktop".into();
    let (x, y) = cell(&d, 9, 3);
    assert_eq!(d.outside_over(x, y, NONE, false), Dest::Folder { path: "C:\\Desktop".into() });
    // an app can't open what isn't a file yet
    let mut items = d.raw_items();
    items.push(item("tool.exe", "file"));
    d.apply_items(items, &[]);
    let t = centre(&d, "tool.exe");
    assert_eq!(d.outside_over(t.0, t.1, NONE, true), Dest::Accept);
    assert!(matches!(d.outside, Some(Target::App { .. })));
    assert_eq!(d.outside_over(t.0, t.1, NONE, false), Dest::None);
}

#[test]
fn files_on_a_real_folder_move_into_it() {
    let mut d = desk();
    let mut items = d.raw_items();
    items.push(item("real", "folder"));
    d.apply_items(items, &[]);
    d.settle();
    let r = centre(&d, "real");
    d.outside_dropped(r.0, r.1, NONE, vec!["C:\\a.txt".into()]);
    assert!(matches!(d.todo.last(), Some(Do::DropIntoDir { dir, .. }) if dir == "C:\\Desktop\\real"));
    d.outside_moved(vec![("a.txt".into(), "C:\\Desktop\\real\\a.txt".into())], false);
    assert_eq!(at(&d, "a.txt"), None, "it was on our desktop: its icon goes too");
}

/// A 150 % laptop with a 100 % screen on its left, a little lower: the window spans both, in the laptop's scale.
fn two_screens() -> Desk {
    let mut env = grid::test_env((2880, 1800), (2880, 1728), 48);
    env.monitors[0].scale = 1.5;
    let left = crate::env::Rect { x: -1920, y: 200, width: 1920, height: 1080 };
    env.monitors.push(crate::env::MonitorInfo { id: "M2".into(), primary: false, bounds: left, work: left, scale: 1.0 });
    env.window_origin = crate::env::Point { x: -1920, y: 0 };
    env.scale_factor = 1.5;
    let items = ('a'..='f').map(|c| item(&format!("{c}.txt"), "file")).collect();
    let mut d = Desk::new(env, default_settings(), model::empty_layout(), (4800, 1800), 0, true);
    d.apply_items(items, &[]);
    d.settle();
    d.todo.clear();
    d
}

#[test]
fn two_screens_of_different_scale() {
    let mut d = two_screens();
    // the laptop's icons start right of the other screen (1920 px = 1280 CSS px)
    assert!(d.layout.placements.values().all(|p| p.m == "M1"));
    assert!(centre(&d, "a.txt").0 > 1280.0);
    let p = centre(&d, "a.txt");
    click(&mut d, p, false, false);
    assert_eq!(d.selection(), ["a.txt"]);

    // over to the other screen, and into a group there
    drag(&mut d, p, (300.0, 400.0));
    wait(&mut d, 1500);
    assert_eq!(d.layout.placements["a.txt"].m, "M2");
    let (b, a) = (centre(&d, "b.txt"), centre(&d, "a.txt"));
    assert!(a.0 < 1280.0 && a.1 > 200.0 / 1.5);
    drag(&mut d, b, a);
    wait(&mut d, 1500);
    let g = only_group(&d);
    assert_eq!(d.layout.placements[&g].m, "M2");
    if d.panel.is_none() {
        d.open_folder(&g);
        wait(&mut d, 1500);
    }
    let card = d.panel_geometry().unwrap().card;
    assert!(card.x >= 0.0 && card.x + card.w <= 1280.0, "the card stays on its screen: {} {}", card.x, card.w);
    assert!(card.y >= 200.0 / 1.5 && card.y + card.h <= 1280.0 / 1.5);

    // both screens are painted, each where its icons are
    d.close_panel();
    wait(&mut d, 1500);
    let mut c = Canvas::new(d.w, d.h).unwrap();
    c.clear(0);
    d.draw(&mut c);
    let k = 1.5;
    for id in [g.as_str(), "c.txt"] {
        let b = d.icon_box(id).unwrap();
        let w = c.w;
        let px = c.pixels();
        let seen = (0..(b.w * k) as i32).any(|i| px[(((b.y + b.h / 2.0) * k) as i32 * w + (b.x * k) as i32 + i) as usize] != 0);
        assert!(seen || id == "c.txt", "{id} is not painted");
    }
}

#[test]
fn actions_only_the_page_knows_are_passed_on() {
    let mut d = desk();
    for id in ["newsmart", "newlive", "newfrequent", "newheading", "newdivider", "display", "terminal"] {
        assert!(!d.action(id, None), "{id}");
    }
    assert!(d.action("newgroup", None));
}

/// The desktop (with a group, a selected icon, a hovered one, two pages) and the open group, as pixels.
/// `raw` = settings as they are saved.
fn looks_like(raw: serde_json::Value) -> (Vec<u32>, Vec<u32>) {
    let settings = super::settings::normalize_settings(&raw);
    let items = ('a'..='l').map(|c| item(&format!("{c}.txt"), "file")).collect();
    let mut d = Desk::new(grid::test_env((1280, 720), (1280, 680), 48), settings, model::empty_layout(), (1280, 720), 0, true);
    d.apply_items(items, &[]);
    d.fx.calm = true;
    let g = grid::primary_grid(&d.grids).unwrap().monitor_id.clone();
    let (mut l, f) = model::create_folder_at(&d.layout, &d.grids, &Placement::new(&g, 0, 3, 0), "Group", None, &["a.txt".into(), "b.txt".into()], 0);
    l.placements.insert("l.txt".into(), Placement::new(&g, 1, 0, 0));
    d.commit(l, None, &[]);
    d.select(vec!["c.txt".into()]);
    d.hover = Some("d.txt".into());
    let icon = super::paint::Bitmap { w: 8, h: 8, px: vec![super::paint::rgba(230, 120, 40, 1.0); 64] };
    let shoot = |d: &mut Desk, panel: bool| {
        let mut px = Vec::new();
        for _ in 0..2 {
            d.settle();
            if panel {
                px = d.panel_frame(true).map(|mut f| f.canvas.pixels()).unwrap_or_default();
            } else {
                let mut c = Canvas::new(d.w, d.h).unwrap();
                d.draw(&mut c);
                px = c.pixels();
            }
            d.answer_icons(&icon);
        }
        px
    };
    let desktop = shoot(&mut d, false);
    d.open_folder(&f);
    let panel = shoot(&mut d, true);
    (desktop, panel)
}

/// Every setting about looks must be seen here too: one that isn't read makes somebody's desktop change
/// with an update (the icon plates did, in 0.3.8).
#[test]
fn every_setting_about_looks_shows() {
    use serde_json::json;
    let plain = looks_like(json!({}));
    let on_desktop = [
        json!({ "icons": { "shape": "circle" } }),
        json!({ "theme": "light", "icons": { "shape": "circle" } }),
        json!({ "labels": { "font": "Consolas" } }),
        json!({ "labels": { "size": 15 } }),
        json!({ "labels": { "weight": 700 } }),
        json!({ "labels": { "color": "#ff0000" } }),
        json!({ "labels": { "shadow": 0 } }),
        json!({ "labels": { "hoverOnly": true } }),
        json!({ "labels": { "showSize": true } }),
        json!({ "groupBox": { "borderWidth": 3 } }),
        json!({ "groupBox": { "borderWidth": 3, "borderColor": "#00ff00" } }),
        json!({ "groupBox": { "borderWidth": 3, "borderOpacity": 1 } }),
        json!({ "groupBox": { "shadow": 1 } }),
        json!({ "groupBox": { "gradient": true } }),
        json!({ "groupBox": { "glow": 1 } }),
        json!({ "pageIndicator": { "style": "line" } }),
        json!({ "pageIndicator": { "style": "numbers" } }),
        json!({ "pageIndicator": { "position": "top" } }),
        json!({ "selection": { "color": "#00ff00" } }),
        json!({ "selection": { "style": "outline" } }),
        json!({ "selection": { "style": "glow" } }),
        json!({ "grid": { "iconScale": 1.5 } }),
        json!({ "grid": { "autoSize": false, "iconSize": 64 } }),
        json!({ "grid": { "autoSize": false, "cellWidth": 120 } }),
        json!({ "grid": { "autoSize": false, "cellHeight": 130 } }),
        json!({ "grid": { "labels": false } }),
        json!({ "folders": { "preview": 2 } }),
        json!({ "folders": { "radius": 0.5 } }),
        json!({ "folders": { "defaultColor": "#ff0000" } }),
        json!({ "transparency": { "folderTile": 0.9 } }),
        json!({ "transparency": { "labelBg": 0.8 } }),
        json!({ "transparency": { "iconOpacity": 0.5 } }),
        json!({ "accent": "#ff00ff" }),
        json!({ "behavior": { "showIcons": false } }),
    ];
    for s in on_desktop {
        assert!(looks_like(s.clone()).0 != plain.0, "not seen on the desktop: {s}");
    }
    let circle = looks_like(json!({ "icons": { "shape": "circle" } })).0;
    for s in [
        json!({ "icons": { "shape": "square" } }),
        json!({ "icons": { "shape": "squircle" } }),
        json!({ "icons": { "shape": "teardrop" } }),
        json!({ "icons": { "shape": "circle", "plateColor": "#00ff00" } }),
        json!({ "icons": { "shape": "circle", "plateOpacity": 0.3 } }),
        json!({ "icons": { "shape": "circle", "inset": 0.3 } }),
    ] {
        assert!(looks_like(s.clone()).0 != circle, "the plate looks the same: {s}");
    }
    for s in [
        json!({ "folders": { "style": "android" } }),
        json!({ "folders": { "panelColumns": 3 } }),
        json!({ "transparency": { "panel": 1 } }),
        json!({ "theme": "light" }),
        json!({ "groupBox": { "borderWidth": 3 } }),
        json!({ "groupBox": { "shadow": 1 } }),
        json!({ "groupBox": { "gradient": true } }),
        json!({ "groupBox": { "glow": 1 } }),
        json!({ "icons": { "shape": "circle" } }),
    ] {
        assert!(looks_like(s.clone()).1 != plain.1, "not seen in the open group: {s}");
    }
}

#[test]
fn a_plate_has_its_corners_and_a_change_fetches_the_icons_again() {
    use super::paint::{rgba, Bitmap};
    let icon = Bitmap { w: 4, h: 4, px: vec![rgba(255, 0, 0, 1.0); 16] };
    let b = icon.on_plate(40, 6, [0.5, 0.5, 0.14, 0.5], 0.25, rgba(0, 0, 255, 1.0));
    let at = |x: i32, y: i32| b.px[(y * b.w + x) as usize];
    assert_eq!((b.w, b.h), (52, 52));
    assert_eq!((at(26, 26), at(26, 8)), (rgba(255, 0, 0, 1.0), rgba(0, 0, 255, 1.0)));
    assert_eq!((at(7, 7), at(44, 7), at(7, 44)), (0, 0, 0)); // round
    assert!(at(43, 43) == rgba(0, 0, 255, 1.0) && at(50, 26) == 0); // the pointed corner, and the space around it

    let mut d = desk();
    let before = d.icon_bust;
    let mut s = d.settings.clone();
    s.accent = "#112233".into();
    d.set_settings(s.clone());
    assert_eq!(d.icon_bust, before);
    s.icons.shape = IconShape::Circle;
    d.set_settings(s);
    assert_eq!(d.icon_bust, before + 1);
}
