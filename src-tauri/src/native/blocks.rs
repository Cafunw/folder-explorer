//! Fences (groups shown as an always-open box over w × h cells) and headings / dividers on the
//! desktop grid: geometry, hit testing and placement. Pure; every operation returns a new layout.

use super::grid::*;
use super::model::*;
use super::types::*;

/// The box sits this far inside its cells.
pub const FENCE_INSET: f64 = 4.0;
pub const FENCE_TITLE: f64 = 28.0;
/// Padding of the children grid inside the body.
pub const FENCE_PAD_X: f64 = 4.0;
pub const FENCE_PAD_Y: f64 = 2.0;

/// Sizes (columns, rows) a new fence tries, largest first.
pub const FENCE_SIZES: [(i32, i32); 3] = [DEFAULT_FENCE_SIZE, (2, 2), (2, 1)];
pub const HEADING_WIDTH: i32 = 3;
pub const DIVIDER_MAX_WIDTH: i32 = 6;

/// A group with display "fence" that sits on the desktop.
pub fn is_fence(l: &Layout, id: &str) -> bool {
    is_folder_id(id)
        && l.folders.get(id).is_some_and(|f| f.display == Some(GroupDisplay::Fence))
        && l.placements.contains_key(id)
}

/// Fences and headings: drawn as blocks over their cells, moved / resized by their own handles.
pub fn is_block(l: &Layout, id: &str) -> bool {
    (is_heading_id(id) && l.headings.contains_key(id)) || is_fence(l, id)
}

/// The fence `id` is a direct child of.
pub fn fence_of<'a>(l: &'a Layout, id: &str) -> Option<&'a str> {
    let f = l.folders.values().find(|f| f.children.iter().any(|c| c == id))?;
    is_fence(l, &f.id).then_some(f.id.as_str())
}

// ---------------------------------------------------------------- geometry

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FenceGeometry {
    /// the box, relative to the monitor surface
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
    /// top of the body (below the title bar), relative to the monitor surface
    pub body_y: f64,
    pub body_h: f64,
    /// the children grid
    pub cols: i32,
    pub cell_w: f64,
    pub cell_h: f64,
}

pub fn fence_geometry(g: &GridInfo, pl: &Placement, collapsed: bool) -> FenceGeometry {
    let (x, y) = cell_xy(g, pl.c, pl.r);
    let w = f64::from(pl.cols()) * g.cell_w - FENCE_INSET * 2.0;
    let full = f64::from(pl.rows()) * g.cell_h - FENCE_INSET * 2.0;
    let h = if collapsed { full.min(FENCE_TITLE) } else { full };
    let inner = (w - FENCE_PAD_X * 2.0).max(1.0);
    let cols = round_half_up(inner / g.cell_w).max(1.0);
    FenceGeometry {
        x: x + FENCE_INSET,
        y: y + FENCE_INSET,
        w,
        h,
        body_y: y + FENCE_INSET + FENCE_TITLE,
        body_h: (h - FENCE_TITLE).max(0.0),
        cols: cols as i32,
        cell_w: inner / cols,
        cell_h: g.cell_h,
    }
}

/// Height of a fence's children grid with `count` children.
pub fn fence_content_height(geo: &FenceGeometry, count: usize) -> f64 {
    count.div_ceil(geo.cols as usize) as f64 * geo.cell_h + FENCE_PAD_Y * 2.0
}

/// Top-left of child slot `i`, relative to the children grid (scrolling included).
pub fn fence_slot_xy(geo: &FenceGeometry, i: usize) -> (f64, f64) {
    let cols = geo.cols as usize;
    (FENCE_PAD_X + (i % cols) as f64 * geo.cell_w, FENCE_PAD_Y + (i / cols) as f64 * geo.cell_h)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Slot {
    pub col: i32,
    pub row: i32,
    pub slot: usize,
}

/// The slot under a point of a children grid of `count` items plus one free slot; `bx` / `by` are
/// measured from the grid's first cell (scrolling included).
pub fn slot_at(bx: f64, by: f64, cols: i32, cell_w: f64, cell_h: f64, count: usize) -> Slot {
    let col = ((bx / cell_w).floor() as i32).max(0).min(cols - 1);
    let row = ((by / cell_h).floor() as i32).max(0);
    let slot = (i64::from(row) * i64::from(cols) + i64::from(col)).max(0) as usize;
    Slot { col, row, slot: slot.min(count) }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FencePart {
    Title,
    Body,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FenceHit {
    pub part: FencePart,
    /// the point in children-grid coordinates
    pub bx: f64,
    pub by: f64,
}

/// Where a point (relative to the monitor surface) falls in a fence: the title bar (also the margin
/// around the box and a collapsed body) or the body.
pub fn fence_hit(geo: &FenceGeometry, lx: f64, ly: f64, scroll_top: f64) -> FenceHit {
    let body = geo.body_h > 0.0 && ly >= geo.body_y;
    FenceHit {
        part: if body { FencePart::Body } else { FencePart::Title },
        bx: lx - geo.x - FENCE_PAD_X,
        by: ly - geo.body_y - FENCE_PAD_Y + scroll_top,
    }
}

// ---------------------------------------------------------------- placement

/// The nearest whole number within lo..hi (`hi` wins when they cross).
fn snap(v: f64, lo: i32, hi: i32) -> i32 {
    (round_half_up(v) as i32).max(lo).min(hi)
}

/// Where a new block goes for a click on `cell`: the first of `sizes` that fits with the clicked
/// cell inside it (the cell as its top-left corner first, else shifted left / up), else the
/// nearest free spot for the first size.
pub fn block_near(occ: &Occupancy, grids: &GridMap, cell: &Placement, sizes: &[(i32, i32)]) -> Placement {
    let first = sizes.first().copied().unwrap_or((1, 1));
    let Some(g) = grids.get(&cell.m).or_else(|| primary_grid(grids)) else {
        return with_span(cell, first.0, first.1);
    };
    for size in sizes {
        let (w, h) = (size.0.min(g.cols), size.1.min(g.rows));
        for dc in 0..w {
            for dr in 0..h {
                let pl = with_span(&Placement::new(&g.monitor_id, cell.p, cell.c - dc, cell.r - dr), w, h);
                if can_place(occ, grids, &pl, None) {
                    return pl;
                }
            }
        }
    }
    let at = Placement::new(&g.monitor_id, cell.p, cell.c, cell.r);
    nearest_free(occ, grids, &with_span(&at, first.0, first.1))
}

/// Free cells on `pl`'s row from `pl` to the right (0 when `pl` is taken), at most `max`.
pub fn free_run(occ: &Occupancy, g: &GridInfo, pl: &Placement, max: i32) -> i32 {
    let free = |n: &i32| pl.c + n < g.cols && !occ.contains_key(&cell_key(&pl.m, pl.p, pl.c + n, pl.r));
    (0..max).take_while(free).count() as i32
}

/// A new empty group shown as a fence near `cell` (see `block_near`). Returns the layout and the
/// group's id.
pub fn create_fence_at(
    l0: &Layout,
    grids: &GridMap,
    cell: &Placement,
    name: &str,
    color: Option<&str>,
) -> (Layout, String) {
    let pl = block_near(&occupancy(l0, &[]), grids, cell, &FENCE_SIZES);
    // the block is free, so the group's single cell lands on its top-left corner; without items
    // there is no arrival time to note
    let (mut l, id) = create_folder_at(l0, grids, FolderSpot::Cell(&pl), name, color, &[], 0);
    if let Some(f) = l.folders.get_mut(&id) {
        f.display = Some(GroupDisplay::Fence);
    }
    l.placements.insert(id.clone(), pl);
    (l, id)
}

/// A new heading (3 cells wide where that fits) or divider (the free run to the right, up to 6
/// cells) at `cell`; a shorter one when less is free, the nearest free spot when the cell is taken.
/// Returns the layout and the heading's id.
pub fn create_heading_near(
    l0: &Layout,
    grids: &GridMap,
    cell: &Placement,
    style: HeadingStyle,
) -> (Layout, String) {
    let width = if style == HeadingStyle::Divider { DIVIDER_MAX_WIDTH } else { HEADING_WIDTH };
    let at = match grids.get(&cell.m).or_else(|| primary_grid(grids)) {
        Some(g) => {
            let at = Placement::new(&g.monitor_id, cell.p, cell.c, cell.r);
            let max = width.min(g.cols);
            let run = free_run(&occupancy(l0, &[]), g, &at, max);
            with_span(&at, if run == 0 { max } else { run }, 1)
        }
        None => with_span(cell, width, 1),
    };
    create_heading_at(l0, grids, &HeadingPatch { style: Some(style), ..Default::default() }, &at)
}

/// Where a moved block lands when its top-left corner is held at (lx, ly) on monitor `g`'s
/// surface, page `page`: the nearest cell (kept on the grid), else the nearest spot where the whole
/// block fits: what `move_to_cell` will do on the drop.
pub fn snap_move(
    l: &Layout,
    grids: &GridMap,
    id: &str,
    g: &GridInfo,
    page: i32,
    lx: f64,
    ly: f64,
) -> Option<Placement> {
    let (w, h) = span_of(l.placements.get(id)?);
    let c = snap((lx - g.origin_x) / g.cell_w, 0, (g.cols - w).max(0));
    let r = snap((ly - g.origin_y) / g.cell_h, 0, (g.rows - h).max(0));
    let want = with_span(&Placement::new(&g.monitor_id, page, c, r), w, h);
    let occ = occupancy(l, &[id.to_string()]);
    Some(if can_place(&occ, grids, &want, None) { want } else { nearest_free(&occ, grids, &want) })
}

/// Size (columns, rows) of a block whose bottom-right handle is dragged to (lx, ly) on its
/// monitor's surface: whole cells, at least 1 × 1, kept on the grid (`width_only`: the height
/// stays). None when the block would cover another entry.
pub fn snap_resize(
    l: &Layout,
    grids: &GridMap,
    id: &str,
    lx: f64,
    ly: f64,
    width_only: bool,
) -> Option<(i32, i32)> {
    let pl = l.placements.get(id)?;
    let g = grids.get(&pl.m)?;
    let cur = span_of(pl);
    let (x, y) = cell_xy(g, pl.c, pl.r);
    let w = snap((lx - x) / g.cell_w, 1, (g.cols - pl.c).max(1));
    let h = if width_only { cur.1 } else { snap((ly - y) / g.cell_h, 1, (g.rows - pl.r).max(1)) };
    if (w, h) == cur {
        return Some(cur);
    }
    resize_span(l, grids, id, w, h).map(|_| (w, h))
}

/// Fold a fence to its title bar or open it again (its cells stay reserved). None when it already
/// is that way.
pub fn set_collapsed(l0: &Layout, id: &str, collapsed: bool) -> Option<Layout> {
    if l0.folders.get(id)?.collapsed.unwrap_or(false) == collapsed {
        return None;
    }
    let mut l = l0.clone();
    l.folders.get_mut(id)?.collapsed = collapsed.then_some(true);
    Some(l)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn g() -> GridInfo {
        GridInfo {
            monitor_id: "M".into(),
            primary: true,
            left: 0.0,
            top: 0.0,
            width: 1000.0,
            height: 600.0,
            work_left: 0.0,
            work_top: 0.0,
            work_width: 1000.0,
            work_height: 600.0,
            origin_x: 0.0,
            origin_y: 0.0,
            cols: 10,
            rows: 6,
            cell_w: 100.0,
            cell_h: 100.0,
            icon_size: 48.0,
        }
    }

    fn grids() -> GridMap {
        GridMap::from([("M".to_string(), g())])
    }

    fn at(p: i32, c: i32, r: i32, w: i32, h: i32) -> Placement {
        with_span(&Placement::new("M", p, c, r), w, h)
    }

    fn group(id: &str, children: &[&str]) -> VirtualFolder {
        let children = children.iter().map(|c| c.to_string()).collect();
        VirtualFolder { id: id.into(), name: "F".into(), children, ..Default::default() }
    }

    fn with_fence() -> Layout {
        let mut l = empty_layout();
        let fence = VirtualFolder { display: Some(GroupDisplay::Fence), ..group("v:f", &["a", "b"]) };
        l.folders.insert("v:f".into(), fence);
        l.placements.insert("v:f".into(), at(0, 2, 1, 3, 2));
        l.placements.insert("x".into(), at(0, 0, 0, 1, 1));
        l
    }

    // ---------- fence geometry

    #[test]
    fn covers_its_cells_minus_the_inset_one_children_column_per_cell() {
        let geo = fence_geometry(&g(), &at(0, 2, 1, 3, 2), false);
        assert_eq!(geo.x, 200.0 + FENCE_INSET);
        assert_eq!(geo.y, 100.0 + FENCE_INSET);
        assert_eq!(geo.w, 300.0 - FENCE_INSET * 2.0);
        assert_eq!(geo.h, 200.0 - FENCE_INSET * 2.0);
        assert_eq!(geo.body_y, geo.y + FENCE_TITLE);
        assert_eq!(geo.body_h, geo.h - FENCE_TITLE);
        assert_eq!(geo.cols, 3);
        assert!((geo.cell_w * f64::from(geo.cols) - (geo.w - FENCE_PAD_X * 2.0)).abs() < 0.005);
    }

    #[test]
    fn a_collapsed_fence_is_only_its_title_bar() {
        let geo = fence_geometry(&g(), &at(0, 0, 0, 2, 2), true);
        assert_eq!(geo.h, FENCE_TITLE);
        assert_eq!(geo.body_h, 0.0);
    }

    #[test]
    fn lays_children_out_row_by_row_and_sizes_the_scroll_content() {
        let geo = fence_geometry(&g(), &at(0, 0, 0, 3, 2), false);
        assert_eq!(fence_slot_xy(&geo, 0), (FENCE_PAD_X, FENCE_PAD_Y));
        assert_eq!(fence_slot_xy(&geo, 4), (FENCE_PAD_X + geo.cell_w, FENCE_PAD_Y + geo.cell_h));
        assert_eq!(fence_content_height(&geo, 7), 3.0 * geo.cell_h + FENCE_PAD_Y * 2.0);
        assert_eq!(fence_content_height(&geo, 0), FENCE_PAD_Y * 2.0);
    }

    // ---------- hit testing inside a fence

    #[test]
    fn title_bar_vs_body_in_children_grid_coordinates_with_scrolling() {
        let geo = fence_geometry(&g(), &at(0, 2, 1, 3, 2), false);
        assert_eq!(fence_hit(&geo, 250.0, geo.y + 5.0, 0.0).part, FencePart::Title);
        let hit = fence_hit(&geo, geo.x + FENCE_PAD_X + 10.0, geo.body_y + FENCE_PAD_Y + 20.0, 40.0);
        assert_eq!(hit, FenceHit { part: FencePart::Body, bx: 10.0, by: 60.0 });
        let collapsed = fence_geometry(&g(), &at(0, 2, 1, 3, 2), true);
        assert_eq!(fence_hit(&collapsed, 250.0, 250.0, 0.0).part, FencePart::Title);
    }

    #[test]
    fn slots_clamped_to_the_columns_never_past_the_end() {
        let slot = |bx, by, count| slot_at(bx, by, 3, 100.0, 100.0, count);
        assert_eq!(slot(150.0, 20.0, 5), Slot { col: 1, row: 0, slot: 1 });
        assert_eq!(slot(350.0, 120.0, 5), Slot { col: 2, row: 1, slot: 5 });
        assert_eq!(slot(-20.0, -5.0, 5), Slot { col: 0, row: 0, slot: 0 });
        assert_eq!(slot(50.0, 900.0, 5).slot, 5);
        assert_eq!(slot(50.0, 50.0, 0).slot, 0);
    }

    // ---------- fence queries

    #[test]
    fn knows_fences_blocks_and_the_fence_of_a_child() {
        let mut l = with_fence();
        let heading = Heading {
            id: "h:1".into(),
            text: "T".into(),
            style: HeadingStyle::Title,
            align: HeadingAlign::Left,
            underline: None,
        };
        l.headings.insert("h:1".into(), heading);
        l.placements.insert("h:1".into(), at(0, 0, 5, 3, 1));
        l.folders.insert("v:g".into(), group("v:g", &["c"]));
        l.placements.insert("v:g".into(), at(0, 9, 0, 1, 1));
        assert!(is_fence(&l, "v:f"));
        assert!(!is_fence(&l, "v:g"));
        assert!(is_block(&l, "h:1"));
        assert!(!is_block(&l, "x"));
        assert_eq!(fence_of(&l, "a"), Some("v:f"));
        assert_eq!(fence_of(&l, "c"), None);
        assert_eq!(fence_of(&l, "x"), None);
    }

    #[test]
    fn collapsing_is_stored_on_the_group_and_survives_normalizing() {
        let l = set_collapsed(&with_fence(), "v:f", true).unwrap();
        assert_eq!(l.folders["v:f"].collapsed, Some(true));
        let loaded = normalize_layout(&serde_json::to_value(&l).unwrap(), "Group");
        assert_eq!(loaded.folders["v:f"].collapsed, Some(true));
        let open = set_collapsed(&l, "v:f", false).unwrap();
        assert_eq!(open.folders["v:f"].collapsed, None);
        assert!(serde_json::to_value(&open).unwrap()["folders"]["v:f"].get("collapsed").is_none());
        assert!(set_collapsed(&open, "v:f", false).is_none());
    }

    // ---------- creating fences and headings

    #[test]
    fn a_fence_takes_the_default_size_with_the_clicked_cell_as_its_corner() {
        let (l, id) = create_fence_at(&empty_layout(), &grids(), &at(0, 4, 2, 1, 1), "Kutu", None);
        let f = &l.folders[&id];
        assert_eq!((f.display, f.children.len(), f.name.as_str()), (Some(GroupDisplay::Fence), 0, "Kutu"));
        assert_eq!(l.placements[&id], at(0, 4, 2, 3, 2));
    }

    #[test]
    fn shifts_left_up_to_stay_on_the_grid_then_shrinks_then_goes_to_the_nearest_free_spot() {
        let (edge, id) = create_fence_at(&empty_layout(), &grids(), &at(0, 9, 5, 1, 1), "K", None);
        assert_eq!(edge.placements[&id], at(0, 7, 4, 3, 2));

        let mut l = empty_layout();
        // a column of icons at c = 3 leaves only two free columns right of c = 1
        for r in 0..6 {
            l.placements.insert(format!("i{r}"), at(0, 3, r, 1, 1));
            l.placements.insert(format!("j{r}"), at(0, 0, r, 1, 1));
        }
        let occ = occupancy(&l, &[]);
        let small = block_near(&occ, &grids(), &at(0, 1, 0, 1, 1), &[(3, 2), (2, 2)]);
        assert_eq!(small, at(0, 1, 0, 2, 2));

        let taken = block_near(&occ, &grids(), &at(0, 3, 0, 1, 1), &[(3, 2)]);
        assert_eq!(span_of(&taken), (3, 2));
        assert!(!covered_keys(&taken).iter().any(|k| occ.contains_key(k)));
    }

    #[test]
    fn headings_are_3_cells_wide_dividers_take_the_free_run_up_to_6() {
        let mut l = empty_layout();
        l.placements.insert("x".into(), at(0, 6, 0, 1, 1));
        let occ = occupancy(&l, &[]);
        assert_eq!(free_run(&occ, &g(), &at(0, 1, 0, 1, 1), 9), 5);
        assert_eq!(free_run(&occ, &g(), &at(0, 6, 0, 1, 1), 9), 0);

        let near = |c, r, style| {
            let (l, id) = create_heading_near(&l, &grids(), &at(0, c, r, 1, 1), style);
            (l.headings[&id].clone(), l.placements[&id].clone(), id)
        };
        let (h, pl, id) = near(1, 0, HeadingStyle::Title);
        let want =
            Heading { id, text: "".into(), style: HeadingStyle::Title, align: HeadingAlign::Left, underline: None };
        assert_eq!(h, want);
        assert_eq!(pl, at(0, 1, 0, 3, 1));
        assert_eq!(near(0, 1, HeadingStyle::Divider).1, at(0, 0, 1, 6, 1));
        assert_eq!(near(4, 0, HeadingStyle::Divider).1, at(0, 4, 0, 2, 1));

        let moved = near(6, 0, HeadingStyle::Title).1;
        assert_eq!(moved.w, Some(3));
        assert!(moved.c + 3 <= 6 || moved.c > 6 || moved.r != 0);
    }

    #[test]
    fn underline_is_kept_only_when_on() {
        let raw = json!({
            "headings": {
                "h:1": { "text": "A", "style": "title", "align": "center", "underline": true },
                "h:2": { "underline": "yes" }
            },
            "placements": { "h:1": { "m": "M", "p": 0, "c": 0, "r": 0 }, "h:2": { "m": "M", "p": 0, "c": 1, "r": 0 } }
        });
        let l = normalize_layout(&raw, "Group");
        assert_eq!(l.headings["h:1"].underline, Some(true));
        assert_eq!(l.headings["h:2"].underline, None);
    }

    // ---------- moving and resizing blocks

    #[test]
    fn snaps_the_held_corner_to_the_nearest_cell_and_keeps_the_block_on_the_grid() {
        let l = with_fence();
        let snapped = |page, lx, ly| snap_move(&l, &grids(), "v:f", &g(), page, lx, ly).unwrap();
        assert_eq!(snapped(0, 640.0, 260.0), at(0, 6, 3, 3, 2));
        assert_eq!(snapped(0, 990.0, 590.0), at(0, 7, 4, 3, 2));
        assert_eq!(snapped(1, -50.0, -50.0), at(1, 0, 0, 3, 2));
    }

    #[test]
    fn over_taken_cells_it_shows_where_the_drop_will_really_land() {
        let l = with_fence();
        let to = snap_move(&l, &grids(), "v:f", &g(), 0, 0.0, 0.0).unwrap();
        assert_eq!(span_of(&to), (3, 2));
        assert_ne!((to.c, to.r), (0, 0));
        let moved = move_to_cell(&l, &grids(), &["v:f".into()], "v:f", &with_span(&to, 1, 1), None, 0);
        assert_eq!(moved.placements["v:f"], to);
    }

    #[test]
    fn resizes_by_whole_cells_and_refuses_covering_other_entries() {
        let mut l = with_fence();
        l.placements.insert("y".into(), at(0, 6, 1, 1, 1));
        let resized = |id: &str, lx, ly, width_only| snap_resize(&l, &grids(), id, lx, ly, width_only);
        // the handle (bottom-right corner) is dragged
        assert_eq!(resized("v:f", 200.0 + 4.0 * 100.0 - 30.0, 100.0 + 3.0 * 100.0 + 20.0, false), Some((4, 3)));
        assert_eq!(resized("v:f", 200.0 + 5.0 * 100.0, 300.0, false), None);
        assert_eq!(resized("v:f", 150.0, 50.0, false), Some((1, 1)));
        assert_eq!(resized("v:f", 5000.0, 5000.0, false), None);
        assert_eq!(resized("v:f", 500.0, 999.0, true), Some((3, 2)));
        assert_eq!(resized("nope", 0.0, 0.0, false), None);
    }
}
