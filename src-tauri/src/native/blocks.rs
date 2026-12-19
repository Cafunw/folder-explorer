//! Fences (groups shown as an always-open box over w × h cells) and headings / dividers on the
//! desktop grid: geometry, hit testing and placement. Pure; every operation returns a new layout.

use super::grid::*;
use super::model::*;
use super::types::*;

/// Sizes (columns, rows) a new fence tries, largest first.
pub const FENCE_SIZES: [(i32, i32); 3] = [DEFAULT_FENCE_SIZE, (2, 2), (2, 1)];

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

// ---------------------------------------------------------------- placement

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
    let (mut l, id) = create_folder_at(l0, grids, &pl, name, color, &[], 0);
    if let Some(f) = l.folders.get_mut(&id) {
        f.display = Some(GroupDisplay::Fence);
    }
    l.placements.insert(id.clone(), pl);
    (l, id)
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
}
