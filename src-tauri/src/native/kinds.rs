//! Pure helpers behind the group displays: the stack fan, drops on a tab and the temp archive. Mirrors
//! those parts of `src/desktop/kinds.ts`; the rest of it belongs to the dialogs, which are web pages.

use super::model::is_folder_id;
use super::types::*;

// ---------------------------------------------------------------- tabs

/// A drop slot of a filtered view (`shown`, e.g. the loose items of a tabs group's "General" tab) as
/// an index into the folder's whole child list (`children`), both without the dragged items, which
/// is what `move_into_folder` expects. Past the last shown item = right after it.
pub fn display_to_child_index(children: &[String], shown: &[String], dragged: &[String], index: i32) -> usize {
    let rest: Vec<&String> = children.iter().filter(|c| !dragged.contains(c)).collect();
    let place = |id: &String| rest.iter().position(|c| *c == id);
    let spots: Vec<usize> = shown.iter().filter_map(place).collect();
    match spots.get(index.max(0) as usize) {
        Some(at) => *at,
        None => spots.last().map_or(rest.len(), |last| last + 1),
    }
}

// ---------------------------------------------------------------- stack fan

/// Up to this many items a stack opens as a fan, more as a grid bubble.
pub const FAN_MAX: usize = 9;

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct FanSpot {
    pub x: f64,
    pub y: f64,
    pub rot: f64,
}

/// Spots of a fan of `n` icons rising from a tile (like a Dock stack): offsets of each icon's centre
/// from the tile's centre, the first nearest the tile, each next `step` further along an arc that
/// bends towards `side` (+1 right, -1 left); `up` false fans downwards. `rot` follows the arc
/// (degrees).
pub fn fan_layout(n: usize, step: f64, side: f64, up: bool) -> Vec<FanSpot> {
    let r = step * 14.0;
    let spot = |i: usize| {
        let d = i as f64 * step;
        let angle = (d / r).min(1.0).asin() * 180.0 / std::f64::consts::PI;
        FanSpot {
            x: side * (r - (r * r - d * d).max(0.0).sqrt()),
            y: if up { -d } else { d },
            rot: side * if up { 1.0 } else { -1.0 } * angle * 0.4,
        }
    };
    (1..=n).map(spot).collect()
}

/// Columns of the grid bubble a large stack opens as.
pub fn bubble_cols(n: usize) -> usize {
    ((n as f64).sqrt().ceil() as usize).clamp(3, 6)
}

// ---------------------------------------------------------------- temp

/// The group a temp group's expired children go to: a plain group next to it (same parent folder,
/// or on the desktop). It is remembered by id on the temp group, so a renamed group (a language
/// switch, say) is still the archive; layouts without the id fall back to matching `archive_name`.
/// None = there is none yet. `parent` = the group that holds the temp group, None = the desktop.
pub fn archive_group(l: &Layout, folder_id: &str, parent: Option<&str>, archive_name: &str) -> Option<String> {
    let siblings: Vec<&String> = match parent {
        Some(p) => l.folders.get(p).map_or_else(Vec::new, |f| f.children.iter().collect()),
        None => l.placements.keys().collect(),
    };
    let usable =
        |id: &str| is_folder_id(id) && id != folder_id && l.folders.get(id).is_some_and(|f| f.kind.is_none());
    let remembered = l.folders.get(folder_id).and_then(|f| f.archive_id.as_ref());
    remembered
        .filter(|id| siblings.contains(id) && usable(id))
        .or_else(|| siblings.iter().copied().find(|id| usable(id) && l.folders[*id].name == archive_name))
        .cloned()
}

#[cfg(test)]
mod tests {
    use super::*;

    const DAY: i64 = 24 * 3600 * 1000;

    fn strings(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| s.to_string()).collect()
    }
    fn folder(id: &str) -> VirtualFolder {
        VirtualFolder { id: id.into(), name: id.into(), ..Default::default() }
    }
    fn empty_layout() -> Layout {
        Layout {
            version: 1,
            folders: Map::new(),
            placements: Map::new(),
            custom: Map::new(),
            remembered: Map::new(),
            home: Map::new(),
            imported_from_windows: false,
            headings: Map::new(),
            usage: Map::new(),
        }
    }

    #[test]
    fn maps_a_slot_of_the_shown_items_to_the_full_child_list() {
        let children = strings(&["v:t1", "a", "v:t2", "b", "c"]);
        let shown = strings(&["a", "b", "c"]);
        let at = |dragged: &[&str], index| display_to_child_index(&children, &shown, &strings(dragged), index);
        assert_eq!([at(&[], 0), at(&[], 1), at(&[], 3)], [1, 3, 5]);
        // the dragged items are left out
        assert_eq!([at(&["a"], 0), at(&["a"], 2)], [2, 4]);
        // nothing is shown: at the end
        assert_eq!(display_to_child_index(&strings(&["v:t1"]), &[], &[], 0), 1);
    }

    #[test]
    fn rises_from_the_tile_bending_towards_the_side() {
        let step = 80.0;
        let right = fan_layout(5, step, 1.0, true);
        assert_eq!(right.len(), 5);
        for (i, s) in right.iter().enumerate() {
            assert!((s.y + (i + 1) as f64 * step).abs() < 0.005);
            assert!(s.x >= 0.0 && s.rot >= 0.0);
            assert!(i == 0 || s.x > right[i - 1].x);
        }
        assert!(fan_layout(3, step, -1.0, false).iter().all(|s| s.y > 0.0 && s.x <= 0.0));
        // a gentle arc: the farthest icon stays within a fraction of a step sideways
        assert!(fan_layout(9, step, 1.0, true)[8].x.abs() < step * 3.5);
        assert_eq!(fan_layout(0, step, 1.0, true), []);
    }

    #[test]
    fn sizes_the_grid_bubble() {
        assert_eq!([10, 2, 100].map(bubble_cols), [4, 3, 6]);
    }

    fn temp_layout() -> Layout {
        let mut l = empty_layout();
        let temp = VirtualFolder {
            kind: Some(GroupKind::Temp),
            temp_days: Some(3.0),
            children: strings(&["old", "new"]),
            added: Some([("old".to_string(), -5 * DAY), ("new".to_string(), -DAY)].into_iter().collect()),
            ..folder("v:t")
        };
        l.folders.insert("v:t".into(), temp);
        l.placements.insert("v:t".into(), Placement::new("M1", 0, 0, 0));
        l
    }

    #[test]
    fn finds_an_existing_archive_group_next_to_the_temp_group() {
        let mut l = temp_layout();
        assert_eq!(archive_group(&l, "v:t", None, "Arşiv"), None);
        l.folders.insert("v:a".into(), VirtualFolder { name: "Arşiv".into(), ..folder("v:a") });
        assert_eq!(archive_group(&l, "v:t", None, "Arşiv"), None); // not on the desktop
        l.placements.insert("v:a".into(), Placement::new("M1", 0, 1, 0));
        assert_eq!(archive_group(&l, "v:t", None, "Arşiv").as_deref(), Some("v:a"));
        l.folders["v:a"].kind = Some(GroupKind::Smart);
        assert_eq!(archive_group(&l, "v:t", None, "Arşiv"), None);
    }

    #[test]
    fn looks_inside_the_parent_group_when_the_temp_group_is_nested() {
        let mut l = temp_layout();
        l.folders.insert("v:a".into(), VirtualFolder { name: "Arşiv".into(), ..folder("v:a") });
        l.folders.insert("v:p".into(), VirtualFolder { children: strings(&["v:t", "v:a"]), ..folder("v:p") });
        assert_eq!(archive_group(&l, "v:t", Some("v:p"), "Arşiv").as_deref(), Some("v:a"));
        assert_eq!(archive_group(&l, "v:t", None, "Arşiv"), None);
    }

    #[test]
    fn keeps_the_same_archive_group_after_a_language_switch() {
        let mut l = temp_layout();
        for (id, name, c) in [("v:b", "Archive", 1), ("v:a", "Arşiv", 2)] {
            l.folders.insert(id.into(), VirtualFolder { name: name.into(), ..folder(id) });
            l.placements.insert(id.into(), Placement::new("M1", 0, c, 0));
        }
        l.folders["v:t"].archive_id = Some("v:a".into());
        // the remembered id wins over the group that has the new name
        assert_eq!(archive_group(&l, "v:t", None, "Archive").as_deref(), Some("v:a"));
        l.placements.shift_remove("v:a");
        assert_eq!(archive_group(&l, "v:t", None, "Archive").as_deref(), Some("v:b"));
    }
}
