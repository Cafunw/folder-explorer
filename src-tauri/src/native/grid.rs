//! Per-monitor grid geometry: icon and cell sizes, and which cell is where. All pixel values are
//! logical px of the desktop window.

use super::types::*;
use super::{Environment, MonitorInfo};

#[derive(Clone, Debug, PartialEq)]
pub struct GridInfo {
    pub monitor_id: String,
    pub primary: bool,
    /// monitor surface position/size inside the desktop window
    pub left: f64,
    pub top: f64,
    pub width: f64,
    pub height: f64,
    /// work area relative to the monitor surface
    pub work_left: f64,
    pub work_top: f64,
    pub work_width: f64,
    pub work_height: f64,
    /// first cell top-left relative to the monitor surface
    pub origin_x: f64,
    pub origin_y: f64,
    pub cols: i32,
    pub rows: i32,
    pub cell_w: f64,
    pub cell_h: f64,
    pub icon_size: f64,
}

/// Monitor id → its grid, in the order Windows lists the monitors.
pub type GridMap = Map<GridInfo>;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CellMetrics {
    pub icon_size: f64,
    pub cell_w: f64,
    pub cell_h: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RectF {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

pub const GRID_PAD: f64 = 3.0;
pub const ICON_TOP: f64 = 5.0;

/// label line height (font size = settings.labels.size)
const LINE_HEIGHT: f64 = 1.28;
/// font size of the size line relative to the label's
const SIZE_FONT: f64 = 0.85;
/// Narrower cells break labels mid-word (Windows' own spacing is ~75 px).
const MIN_CELL_W: f64 = 76.0;

/// Halves go up (-2.5 → -2), like `Math.round`; `f64::round` takes them away from zero.
pub(super) fn round_half_up(x: f64) -> f64 {
    let f = x.floor();
    if x - f >= 0.5 {
        f + 1.0
    } else {
        f
    }
}

/// `v`, or `fallback` when `v` is not set (0).
fn or(v: f64, fallback: f64) -> f64 {
    if v == 0.0 || v.is_nan() {
        fallback
    } else {
        v
    }
}

/// Icon and cell size on one monitor. `win_icon` = `Environment.windows_icon_size`.
pub fn cell_metrics(m: &MonitorInfo, scale: f64, s: &Settings, win_icon: u32) -> CellMetrics {
    let k = or(s.grid.icon_scale, 1.0);
    // the size line (labels.show_size) is added to the user's own spacing as well
    let size_line = if s.labels.show_size {
        (if s.grid.labels { 2.0 } else { 7.0 }) + (s.labels.size * SIZE_FONT * LINE_HEIGHT).ceil()
    } else {
        0.0
    };
    let lines = f64::from(s.grid.label_lines);
    let label = (if s.grid.labels { 7.0 + lines * s.labels.size * LINE_HEIGHT } else { 0.0 }) + size_line;
    if !s.grid.auto_size {
        if k == 1.0 {
            return CellMetrics {
                icon_size: s.grid.icon_size,
                cell_w: s.grid.cell_width,
                cell_h: s.grid.cell_height + size_line,
            };
        }
        let icon_size = round_half_up((s.grid.icon_size * k).clamp(16.0, 256.0));
        return CellMetrics {
            icon_size,
            cell_w: s.grid.cell_width.max(icon_size + 30.0),
            cell_h: (s.grid.cell_height + size_line).max(round_half_up(ICON_TOP * 2.0 + icon_size + label)),
        };
    }
    // automatic = the size Windows' own desktop shows, at this monitor's scaling
    let shown = ((f64::from(win_icon) * or(m.scale, scale)) / scale) * k;
    let icon_size = round_half_up(shown.clamp(16.0, 256.0));
    // bigger label text needs proportionally wider cells, else every word breaks
    let min_w = if s.grid.labels { round_half_up((MIN_CELL_W * s.labels.size) / 12.0) } else { MIN_CELL_W };
    CellMetrics {
        icon_size,
        cell_w: (icon_size + 30.0).max(MIN_CELL_W).max(min_w),
        cell_h: round_half_up(ICON_TOP * 2.0 + icon_size + label),
    }
}

pub fn compute_grids(env: &Environment, s: &Settings) -> GridMap {
    let scale = or(env.scale_factor, 1.0);
    let px = |v: i32| f64::from(v) / scale;
    let mut out = GridMap::new();
    for m in &env.monitors {
        let (work_left, work_top) = (px(m.work.x - m.bounds.x), px(m.work.y - m.bounds.y));
        let (work_width, work_height) = (px(m.work.width), px(m.work.height));
        let min = cell_metrics(m, scale, s, env.windows_icon_size);
        let cols = ((work_width - GRID_PAD * 2.0) / min.cell_w).floor().max(1.0);
        let rows = ((work_height - GRID_PAD * 2.0) / min.cell_h).floor().max(1.0);
        out.insert(
            m.id.clone(),
            GridInfo {
                monitor_id: m.id.clone(),
                primary: m.primary,
                left: px(m.bounds.x - env.window_origin.x),
                top: px(m.bounds.y - env.window_origin.y),
                width: px(m.bounds.width),
                height: px(m.bounds.height),
                work_left,
                work_top,
                work_width,
                work_height,
                origin_x: work_left + GRID_PAD,
                origin_y: work_top + GRID_PAD,
                cols: cols as i32,
                rows: rows as i32,
                // the leftover width is spread over the columns, so the last column reaches the right edge
                cell_w: min.cell_w.max((work_width - GRID_PAD * 2.0) / cols),
                cell_h: min.cell_h,
                icon_size: min.icon_size,
            },
        );
    }
    out
}

/// The primary monitor's grid, else the first one; None without any monitor.
pub fn primary_grid(grids: &GridMap) -> Option<&GridInfo> {
    grids.values().find(|g| g.primary).or_else(|| grids.values().next())
}

/// The primary monitor first, the others from left to right (then top to bottom).
pub fn ordered_grids(grids: &GridMap) -> Vec<&GridInfo> {
    let mut all: Vec<&GridInfo> = grids.values().collect();
    all.sort_by(|a, b| {
        b.primary.cmp(&a.primary).then_with(|| {
            let by = |x: f64, y: f64| x.partial_cmp(&y).unwrap_or(std::cmp::Ordering::Equal);
            by(a.left, b.left).then(by(a.top, b.top))
        })
    });
    all
}

pub fn cell_xy(g: &GridInfo, c: i32, r: i32) -> (f64, f64) {
    (g.origin_x + f64::from(c) * g.cell_w, g.origin_y + f64::from(r) * g.cell_h)
}

/// The icon image rectangle inside a cell, relative to the monitor surface.
pub fn icon_box(g: &GridInfo, c: i32, r: i32) -> RectF {
    let (x, y) = cell_xy(g, c, r);
    RectF { x: x + (g.cell_w - g.icon_size) / 2.0, y: y + ICON_TOP, w: g.icon_size, h: g.icon_size }
}

/// Grid that contains a window-space point (or the nearest one).
pub fn grid_at(grids: &GridMap, x: f64, y: f64) -> Option<&GridInfo> {
    let outside = |v: f64, from: f64, len: f64| {
        if v < from {
            from - v
        } else if v > from + len {
            v - (from + len)
        } else {
            0.0
        }
    };
    let mut best = None;
    let mut best_d = f64::INFINITY;
    for g in grids.values() {
        let d = outside(x, g.left, g.width) + outside(y, g.top, g.height);
        if d == 0.0 {
            return Some(g);
        }
        if d < best_d {
            best_d = d;
            best = Some(g);
        }
    }
    best
}

/// Cell (column, row) under a point given relative to the monitor surface (clamped into the grid).
pub fn cell_at(g: &GridInfo, lx: f64, ly: f64) -> (i32, i32) {
    let c = ((lx - g.origin_x) / g.cell_w).floor() as i32;
    let r = ((ly - g.origin_y) / g.cell_h).floor() as i32;
    (c.max(0).min(g.cols - 1), r.max(0).min(g.rows - 1))
}

pub fn cell_key(m: &str, p: i32, c: i32, r: i32) -> String {
    format!("{m}|{p}|{c}|{r}")
}

pub fn placement_key(pl: &Placement) -> String {
    cell_key(&pl.m, pl.p, pl.c, pl.r)
}

pub fn in_bounds(g: &GridInfo, c: i32, r: i32) -> bool {
    c >= 0 && r >= 0 && c < g.cols && r < g.rows
}

/// Keys of every cell an entry covers: w × h cells from its top-left cell.
pub fn covered_keys(pl: &Placement) -> Vec<String> {
    let mut out = Vec::new();
    for dc in 0..pl.cols() {
        for dr in 0..pl.rows() {
            out.push(cell_key(&pl.m, pl.p, pl.c + dc, pl.r + dr));
        }
    }
    out
}

/// The whole w × h block lies inside the grid.
pub fn span_in_bounds(g: &GridInfo, pl: &Placement) -> bool {
    pl.c >= 0 && pl.r >= 0 && pl.c + pl.cols() <= g.cols && pl.r + pl.rows() <= g.rows
}

/// Column-major (Windows) order index.
pub fn order_index(g: &GridInfo, c: i32, r: i32) -> i64 {
    i64::from(c) * i64::from(g.rows) + i64::from(r)
}

/// The cell (column, row) with that order index.
pub fn from_order_index(g: &GridInfo, i: i64) -> (i32, i32) {
    let rows = i64::from(g.rows);
    ((i / rows) as i32, (i % rows) as i32)
}

/// The default settings of `src/settings.ts`, for the tests of the layout modules.
#[cfg(test)]
pub(super) fn default_settings() -> Settings {
    let wallpaper = |source: &str, color: &str| {
        serde_json::json!({
            "source": source, "image": null, "color": color,
            "gradient": { "from": "#1e3a8a", "to": "#7c3aed", "angle": 135 }, "blur": 0, "dim": 0
        })
    };
    let mut main = wallpaper("windows", "#1f2937");
    main["perPage"] = serde_json::json!({});
    main["dayNight"] = serde_json::json!({
        "enabled": false, "dayStart": "07:00", "nightStart": "19:00", "night": wallpaper("color", "#0b1020")
    });
    main["accentFromWallpaper"] = false.into();
    serde_json::from_value(serde_json::json!({
        "version": 1, "language": "en", "theme": "system", "accent": "#3b82f6",
        "wallpaper": main,
        "icons": { "shape": "none", "plateColor": null, "plateOpacity": 0.9, "inset": 0.18, "pack": null },
        "labels": {
            "font": "", "size": 12, "weight": 400, "color": null, "shadow": 0.6, "hoverOnly": false, "showSize": false
        },
        "groupBox": {
            "borderWidth": 0, "borderColor": null, "borderOpacity": 0.25, "shadow": 0, "gradient": false, "glow": 0
        },
        "pageIndicator": { "style": "dots", "position": "bottom" },
        "selection": { "color": null, "style": "fill", "marqueeRadius": 4 },
        "search": { "calculator": true, "recentFiles": true, "files": true, "settingsPages": true, "web": true },
        "performance": { "gameMode": true, "batteryMode": "auto" },
        "grid": {
            "autoSize": true, "iconSize": 48, "iconScale": 1, "cellWidth": 84, "cellHeight": 96,
            "labels": true, "labelLines": 2, "autoArrange": false
        },
        "folders": { "style": "ios", "preview": 3, "radius": 0.26, "panelColumns": 5, "defaultColor": null },
        "transparency": {
            "folderTile": 0.32, "folderTileBlur": 16, "panel": 0.42, "panelBlur": 36, "labelBg": 0, "iconOpacity": 1
        },
        "animation": {
            "speed": 1, "reduceMotion": false, "openStyle": "zoom", "pageTransition": "slide", "parallax": false,
            "hover": "none", "stiffness": 1, "bounce": 1, "sounds": false, "soundVolume": 0.5
        },
        "behavior": {
            "lockLayout": false, "startWithWindows": false, "showSystemIcons": true, "typeToSearch": true,
            "showIcons": true, "doubleClickHide": true, "longPressEdit": true, "ctrlWheelZoom": true,
            "quickLook": true, "dropOnApp": true, "newMenuEntry": true, "checkUpdates": true
        },
        "shortcuts": {}, "customLook": null
    }))
    .expect("the default settings match the Settings type")
}

/// One monitor `M1` of the given size, 100 % scaling, for the tests of the layout modules.
#[cfg(test)]
pub(super) fn test_env(bounds: (i32, i32), work: (i32, i32), windows_icon_size: u32) -> Environment {
    let rect = |(width, height)| super::Rect { x: 0, y: 0, width, height };
    Environment {
        monitors: vec![MonitorInfo {
            id: "M1".into(),
            primary: true,
            bounds: rect(bounds),
            work: rect(work),
            scale: 1.0,
        }],
        window_origin: super::Point { x: 0, y: 0 },
        scale_factor: 1.0,
        desktop_dir: "C:\\Users\\u\\Desktop".into(),
        public_desktop_dir: "C:\\Users\\Public\\Desktop".into(),
        windows_icon_size,
    }
}

#[cfg(test)]
mod tests {
    use super::super::Rect;
    use super::*;

    // 40 px icons: the 13-column grid the layout tests were written for
    fn env() -> Environment {
        test_env((1000, 640), (1000, 600), 40)
    }

    // 15.9" 1920x1200 laptop at 125 %
    fn laptop() -> MonitorInfo {
        MonitorInfo {
            id: "L".into(),
            primary: true,
            bounds: Rect { x: 0, y: 0, width: 1920, height: 1200 },
            work: Rect { x: 0, y: 0, width: 1920, height: 1140 },
            scale: 1.25,
        }
    }

    fn metrics(icon_size: f64, cell_w: f64, cell_h: f64) -> CellMetrics {
        CellMetrics { icon_size, cell_w, cell_h }
    }

    #[test]
    fn fits_cells_into_the_work_area() {
        let (env, s) = (env(), default_settings());
        let g = &compute_grids(&env, &s)["M1"];
        let min = cell_metrics(&env.monitors[0], 1.0, &s, env.windows_icon_size).cell_w;
        assert_eq!(g.cols, ((1000.0 - 6.0) / min).floor() as i32);
        assert_eq!(g.cols, 13);
        assert!(g.rows > 3);
    }

    #[test]
    fn stretches_the_columns_so_the_last_one_reaches_the_right_edge() {
        let (env, s) = (env(), default_settings());
        let g = &compute_grids(&env, &s)["M1"];
        assert!(g.cell_w >= cell_metrics(&env.monitors[0], 1.0, &s, env.windows_icon_size).cell_w);
        let right = g.origin_x + f64::from(g.cols) * g.cell_w;
        assert!((right - (g.work_left + g.work_width - 3.0)).abs() < 0.005);
    }

    #[test]
    fn uses_the_manual_sizes_when_automatic_size_is_off() {
        let mut s = default_settings();
        s.grid.auto_size = false;
        assert_eq!(cell_metrics(&laptop(), 1.25, &s, 96), metrics(48.0, 84.0, 96.0));
    }

    #[test]
    fn uses_windows_own_desktop_icon_size() {
        let s = default_settings();
        // View ▸ Medium on a 125 % laptop: 48 logical px, as on Windows' desktop
        assert_eq!(cell_metrics(&laptop(), 1.25, &s, 48), metrics(48.0, 78.0, 96.0));
        assert_eq!(cell_metrics(&laptop(), 1.25, &s, 96).icon_size, 96.0);
        assert_eq!(cell_metrics(&laptop(), 1.25, &s, 0).icon_size, 16.0);
    }

    #[test]
    fn scales_windows_icon_size_per_monitor() {
        // a 150 % monitor next to a 125 % window: 48 logical px there = 58 px of our window
        let m = MonitorInfo { scale: 1.5, ..laptop() };
        assert_eq!(cell_metrics(&m, 1.25, &default_settings(), 48).icon_size, 58.0);
    }

    #[test]
    fn leaves_room_for_the_chosen_label_lines() {
        let mut three = default_settings();
        three.grid.label_lines = 3;
        let mut none = default_settings();
        none.grid.labels = false;
        assert!(cell_metrics(&laptop(), 1.25, &three, 48).cell_h > 96.0);
        assert_eq!(cell_metrics(&laptop(), 1.25, &none, 48).cell_h, 58.0);
    }

    #[test]
    fn scales_icons_for_view_large_and_small_icons() {
        let at = |icon_scale: f64, auto_size: bool| {
            let mut s = default_settings();
            s.grid.icon_scale = icon_scale;
            s.grid.auto_size = auto_size;
            cell_metrics(&laptop(), 1.25, &s, 48)
        };
        assert_eq!(at(2.0, true).icon_size, 96.0);
        assert_eq!(at(0.67, true).icon_size, 32.0);
        assert_eq!(at(0.67, true).cell_w, 76.0);
        let big = at(2.0, false);
        assert_eq!(big.icon_size, 96.0);
        assert!(big.cell_w >= 126.0);
        assert!(big.cell_h > 96.0);
        assert_eq!(at(0.67, false), metrics(32.0, 84.0, 96.0));
    }

    #[test]
    fn rounds_halves_up() {
        let cases = [(2.5, 3.0), (-2.5, -2.0), (-0.5, 0.0), (0.499_999_999_999_999_94, 0.0), (2.4, 2.0), (-2.6, -3.0)];
        for (x, want) in cases {
            assert_eq!(round_half_up(x), want, "{x}");
        }
    }

    #[test]
    fn finds_the_grid_and_cell_under_a_point() {
        let mut env = env();
        let second = Rect { x: 1000, y: 0, width: 800, height: 600 };
        env.monitors.push(MonitorInfo { id: "M2".into(), primary: false, bounds: second, work: second, scale: 1.0 });
        let grids = compute_grids(&env, &default_settings());
        assert_eq!(grid_at(&grids, 1200.0, 10.0).map(|g| g.monitor_id.as_str()), Some("M2"));
        assert_eq!(grid_at(&grids, -50.0, 900.0).map(|g| g.monitor_id.as_str()), Some("M1"));
        assert!(grid_at(&GridMap::new(), 0.0, 0.0).is_none());
        assert_eq!(primary_grid(&grids).map(|g| g.monitor_id.as_str()), Some("M1"));
        assert_eq!(ordered_grids(&grids).iter().map(|g| g.monitor_id.as_str()).collect::<Vec<_>>(), ["M1", "M2"]);

        let g = &grids["M1"];
        let (x, y) = cell_xy(g, 2, 3);
        assert_eq!(cell_at(g, x + 1.0, y + 1.0), (2, 3));
        assert_eq!(cell_at(g, -10.0, 1e9), (0, g.rows - 1));
        assert_eq!(from_order_index(g, order_index(g, 2, 3)), (2, 3));
        assert!(in_bounds(g, 0, 0) && !in_bounds(g, g.cols, 0) && !in_bounds(g, 0, -1));
    }
}
