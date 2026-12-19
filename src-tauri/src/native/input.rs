//! Pure helpers behind keyboard and mouse input on the desktop: arrow-key neighbours on the grid
//! (spans count as one target), steps in a linear grid (panels, fences), double-click detection, the
//! Ctrl+wheel zoom step and Explorer's copy / move rule for drops. Mirrors `src/desktop/input.ts`.

use super::settings::js_round;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Dir {
    Left,
    Right,
    Up,
    Down,
}

/// An entry's cells on one monitor page: top-left column / row and span.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct CellRect {
    pub id: String,
    pub c: i32,
    pub r: i32,
    pub w: i32,
    pub h: i32,
}

impl CellRect {
    /// Cells that are no entry, to start a step from: a fence's child row, the edge of a page.
    pub fn cells(c: i32, r: i32, w: i32, h: i32) -> Self {
        CellRect { id: String::new(), c, r, w, h }
    }
}

/// The entry next to `from` in direction `dir`. Only entries wholly on that side count. Entries
/// that share a row (left / right) or column (up / down) with `from` win at any distance, the
/// nearest first; else the nearest by gap + 2 × offset. Ties: closest centre, then position.
pub fn neighbour<'a>(entries: &'a [CellRect], from: &CellRect, dir: Dir) -> Option<&'a CellRect> {
    let horiz = matches!(dir, Dir::Left | Dir::Right);
    // twice the centre, to stay in whole numbers
    let centre = |e: &CellRect| if horiz { 2 * e.r + e.h } else { 2 * e.c + e.w };
    let band = |e: &CellRect| if horiz { (e.r, e.r + e.h) } else { (e.c, e.c + e.w) };
    let (a0, a1) = band(from);
    let mut best: Option<([i32; 5], &CellRect)> = None;
    for e in entries.iter().filter(|e| e.id != from.id) {
        let gap = match dir {
            Dir::Right => e.c - (from.c + from.w),
            Dir::Left => from.c - (e.c + e.w),
            Dir::Down => e.r - (from.r + from.h),
            Dir::Up => from.r - (e.r + e.h),
        };
        if gap < 0 {
            continue;
        }
        let (b0, b1) = band(e);
        let overlap = b0 < a1 && a0 < b1;
        let off = if overlap {
            0
        } else if b0 >= a1 {
            b0 - a1 + 1
        } else {
            a0 - b1 + 1
        };
        let (across, along) = if horiz { (e.r, e.c) } else { (e.c, e.r) };
        let key = [i32::from(!overlap), gap + 2 * off, (centre(e) - centre(from)).abs(), across, along];
        if best.is_none_or(|(k, _)| key < k) {
            best = Some((key, e));
        }
    }
    best.map(|(_, e)| e)
}

/// Windows' desktop order (column by column): the first (else the last) entry of a page.
pub fn first_last(entries: &[CellRect], first: bool) -> Option<&CellRect> {
    if first {
        entries.iter().min_by_key(|e| (e.c, e.r))
    } else {
        entries.iter().max_by_key(|e| (e.c, e.r))
    }
}

/// Ids of the entries touching the box spanned by `a` and `b` (Shift+arrows on the desktop).
pub fn range_ids(entries: &[CellRect], a: &CellRect, b: &CellRect) -> Vec<String> {
    let (c0, r0) = (a.c.min(b.c), a.r.min(b.r));
    let (c1, r1) = ((a.c + a.w).max(b.c + b.w), (a.r + a.h).max(b.r + b.h));
    let touches = |e: &&CellRect| e.c < c1 && e.c + e.w > c0 && e.r < r1 && e.r + e.h > r0;
    entries.iter().filter(touches).map(|e| e.id.clone()).collect()
}

/// One step in a grid filled row by row (`n` items, `cols` per row): the new index, or None at the
/// edge. Down from the row above a shorter last row goes to the last item.
pub fn grid_step(i: usize, n: usize, cols: usize, dir: Dir) -> Option<usize> {
    if n == 0 || cols == 0 {
        return None;
    }
    let (col, row) = (i % cols, i / cols);
    match dir {
        Dir::Left => (col > 0).then(|| i - 1),
        Dir::Right => (col < cols - 1 && i + 1 < n).then_some(i + 1),
        Dir::Up => (row > 0).then(|| i - cols),
        Dir::Down if i + cols < n => Some(i + cols),
        Dir::Down => (row < (n - 1) / cols).then(|| n - 1),
    }
}

/// The ids from index `a` to index `b` of `list`, both included.
pub fn list_range(list: &[String], a: usize, b: usize) -> Vec<String> {
    list.iter().take(a.max(b) + 1).skip(a.min(b)).cloned().collect()
}

// ---------------------------------------------------------------- double-click

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Click {
    pub t: i64,
    pub x: f64,
    pub y: f64,
}

/// Windows' default double-click time and (about) its double-click rectangle.
pub const DOUBLE_CLICK_MS: i64 = 500;
pub const DOUBLE_CLICK_PX: f64 = 4.0;

/// `cur` completes a double-click with `prev` (both plain clicks: no drag in between). `ms`, `px`:
/// `DOUBLE_CLICK_MS` and `DOUBLE_CLICK_PX`, the latter in logical pixels.
pub fn is_double_click(prev: Option<Click>, cur: Click, ms: i64, px: f64) -> bool {
    prev.is_some_and(|p| (0..=ms).contains(&(cur.t - p.t)) && (cur.x - p.x).hypot(cur.y - p.y) <= px)
}

// ---------------------------------------------------------------- Ctrl+wheel zoom

pub const ZOOM_MIN: f64 = 0.5;
pub const ZOOM_MAX: f64 = 3.0;
/// One wheel notch (100 px) zooms by this factor.
pub const ZOOM_STEP: f64 = 1.1;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum WheelUnit {
    Pixels,
    /// ≈ 33 px a line
    Lines,
    /// 8 notches
    Pages,
}

/// A wheel event's vertical delta in pixels, down = positive. WM_MOUSEWHEEL counts the other way: a
/// notch up is +120 there and -100 px here.
pub fn wheel_pixels(delta: f64, unit: WheelUnit) -> f64 {
    let px = match unit {
        WheelUnit::Pixels => delta,
        WheelUnit::Lines => delta * 33.0,
        WheelUnit::Pages => delta * 800.0,
    };
    // a burst of accelerated notches in one event: at most three at a time
    px.clamp(-300.0, 300.0)
}

/// Icon scale after `px` of wheel (up = negative = bigger), clamped; not rounded, so small steps add up.
pub fn zoom_by(scale: f64, px: f64) -> f64 {
    (scale * ZOOM_STEP.powf(-px / 100.0)).clamp(ZOOM_MIN, ZOOM_MAX)
}

pub fn round_scale(s: f64) -> f64 {
    js_round(s * 100.0) / 100.0
}

// ---------------------------------------------------------------- drops

/// "c:" or "\\server\share" (lowercased), like `shell::volume_of`.
pub fn volume_of(path: &str) -> String {
    let n = path.replace('/', "\\").to_lowercase();
    if let Some(unc) = n.strip_prefix("\\\\") {
        let mut parts = unc.split('\\');
        let (server, share) = (parts.next().unwrap_or(""), parts.next().unwrap_or(""));
        return format!("\\\\{server}\\{share}");
    }
    n.chars().take(2).collect()
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum DropEffect {
    Copy,
    Move,
}

/// Explorer's rule for files dropped into a folder: Ctrl copies, Shift moves, else the same volume
/// moves and another copies.
pub fn drop_effect(src: &str, dest_dir: &str, ctrl: bool, shift: bool) -> DropEffect {
    if ctrl != shift {
        return if ctrl { DropEffect::Copy } else { DropEffect::Move };
    }
    if volume_of(src) == volume_of(dest_dir) {
        DropEffect::Move
    } else {
        DropEffect::Copy
    }
}

/// What JS counts as white space (`trim`, `\s`).
pub(super) fn is_js_space(c: char) -> bool {
    c == '\u{feff}' || (c.is_whitespace() && c != '\u{85}')
}

pub fn is_executable_path(p: &str) -> bool {
    let p = p.trim_matches(is_js_space);
    let p = p.strip_prefix('"').unwrap_or(p);
    let p = p.strip_suffix('"').unwrap_or(p).to_ascii_lowercase();
    [".exe", ".bat", ".cmd", ".com"].iter().any(|ext| p.ends_with(ext))
}

/// `decodeURIComponent`; None when it throws.
fn decode_uri(s: &str) -> Option<String> {
    let mut out = Vec::with_capacity(s.len());
    let mut rest = s.as_bytes();
    while let [first, tail @ ..] = rest {
        if *first == b'%' {
            let digits = tail.get(..2).filter(|d| d.iter().all(u8::is_ascii_hexdigit))?;
            out.push(u8::from_str_radix(std::str::from_utf8(digits).ok()?, 16).ok()?);
            rest = &tail[2..];
        } else {
            out.push(*first);
            rest = tail;
        }
    }
    String::from_utf8(out).ok()
}

/// `rest` of a "file:rest" URL.
fn strip_file_scheme(url: &str) -> Option<&str> {
    url.get(..5).filter(|s| s.eq_ignore_ascii_case("file:")).map(|_| &url[5..])
}

/// "file:///C:/x/app.exe" → "C:\x\app.exe", "file://server/share/x" → "\\server\share\x".
pub fn file_url_path(url: &str) -> String {
    let rest = strip_file_scheme(url).unwrap_or(url);
    // a malformed escape: kept as it is
    let path = decode_uri(rest).unwrap_or_else(|| rest.to_string()).replace('/', "\\");
    if let Some(local) = path.strip_prefix("\\\\\\") {
        if matches!(local.as_bytes(), [drive, b':', ..] if drive.is_ascii_alphabetic()) {
            return local.to_string();
        }
    }
    if path.starts_with("\\\\") {
        path
    } else {
        path.trim_start_matches('\\').to_string()
    }
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum DropKind {
    /// dropped files open with it
    App(String),
    /// they move in
    Dir(String),
}

/// What a shortcut is as a drop target, from `shortcut_target`: an app, a folder or neither.
pub fn shortcut_drop_kind(target: &str, is_dir: bool) -> Option<DropKind> {
    let target = target.trim_matches(is_js_space);
    if target.is_empty() {
        return None;
    }
    if is_dir {
        return Some(DropKind::Dir(target.to_string()));
    }
    let file = if strip_file_scheme(target).is_some() { file_url_path(target) } else { target.to_string() };
    is_executable_path(&file).then_some(DropKind::App(file))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cell(id: &str, c: i32, r: i32, w: i32, h: i32) -> CellRect {
        CellRect { id: id.to_string(), ..CellRect::cells(c, r, w, h) }
    }
    fn one(id: &str, c: i32, r: i32) -> CellRect {
        cell(id, c, r, 1, 1)
    }
    fn next<'a>(entries: &'a [CellRect], from: &CellRect, dir: Dir) -> Option<&'a str> {
        neighbour(entries, from, dir).map(|e| e.id.as_str())
    }
    fn grid() -> [CellRect; 5] {
        [one("a", 0, 0), one("b", 1, 0), one("c", 0, 1), one("d", 1, 1), one("e", 4, 0)]
    }

    #[test]
    fn moves_to_the_adjacent_cell_in_each_direction() {
        let g = grid();
        assert_eq!(next(&g, &g[0], Dir::Right), Some("b"));
        assert_eq!(next(&g, &g[0], Dir::Down), Some("c"));
        assert_eq!(next(&g, &g[3], Dir::Left), Some("c"));
        assert_eq!(next(&g, &g[3], Dir::Up), Some("b"));
    }

    #[test]
    fn returns_none_at_the_edge() {
        let g = grid();
        assert_eq!(next(&g, &g[0], Dir::Left), None);
        assert_eq!(next(&g, &g[0], Dir::Up), None);
        assert_eq!(next(&g, &g[4], Dir::Right), None);
    }

    #[test]
    fn prefers_the_same_row_at_any_distance_over_a_nearer_diagonal() {
        let g = [one("from", 0, 0), one("diag", 1, 1), one("far", 9, 0)];
        assert_eq!(next(&g, &g[0], Dir::Right), Some("far"));
    }

    #[test]
    fn falls_back_to_the_nearest_by_gap_and_row_offset() {
        let g = [one("from", 0, 5), one("near", 1, 3), one("other", 1, 2), one("far", 9, 4)];
        assert_eq!(next(&g, &g[0], Dir::Right), Some("near"));
    }

    #[test]
    fn treats_a_spanned_block_as_one_target_and_moves_past_it() {
        // fence over cols 1..3, rows 0..1; a heading over cols 0..2 on row 3
        let g = [one("x", 0, 0), cell("fence", 1, 0, 3, 2), one("y", 4, 1), cell("head", 0, 3, 3, 1), one("z", 2, 4)];
        assert_eq!(next(&g, &g[0], Dir::Right), Some("fence"));
        assert_eq!(next(&g, &g[1], Dir::Right), Some("y"));
        assert_eq!(next(&g, &g[1], Dir::Left), Some("x"));
        assert_eq!(next(&g, &g[1], Dir::Down), Some("head"));
        assert_eq!(next(&g, &g[3], Dir::Down), Some("z"));
        assert_eq!(next(&g, &g[4], Dir::Up), Some("head"));
    }

    #[test]
    fn leaves_a_fence_from_a_childs_row() {
        let g = [cell("fence", 0, 0, 2, 3), one("top", 3, 0), one("bottom", 3, 2)];
        assert_eq!(next(&g, &cell("fence", 0, 2, 2, 1), Dir::Right), Some("bottom"));
        assert_eq!(next(&g, &cell("fence", 0, 0, 2, 1), Dir::Right), Some("top"));
    }

    #[test]
    fn enters_a_page_from_its_edge() {
        let page = [one("p", 0, 2), one("q", 3, 0), one("r", 5, 2)];
        assert_eq!(next(&page, &CellRect::cells(-1, 2, 1, 1), Dir::Right), Some("p"));
        assert_eq!(next(&page, &CellRect::cells(8, 2, 1, 1), Dir::Left), Some("r"));
        assert_eq!(next(&page, &CellRect::cells(-1, 0, 1, 1), Dir::Right), Some("q"));
    }

    #[test]
    fn orders_column_by_column_like_windows() {
        let g = [one("b", 1, 0), one("a", 0, 3), one("c", 1, 4), one("d", 0, 0)];
        assert_eq!(first_last(&g, true).unwrap().id, "d");
        assert_eq!(first_last(&g, false).unwrap().id, "c");
        assert_eq!(first_last(&[], true), None);
    }

    #[test]
    fn selects_the_box_between_two_entries_spans_included() {
        let g =
            [one("a", 0, 0), one("b", 1, 0), one("c", 0, 1), one("d", 1, 1), cell("fence", 2, 0, 2, 2), one("e", 3, 3)];
        assert_eq!(range_ids(&g, &g[0], &g[3]), ["a", "b", "c", "d"]);
        assert_eq!(range_ids(&g, &g[1], &g[4]), ["b", "d", "fence"]);
        assert_eq!(range_ids(&g, &g[0], &g[0]), ["a"]);
    }

    // 7 items, 3 per row:  0 1 2 / 3 4 5 / 6
    #[test]
    fn moves_inside_the_grid_and_stops_at_the_edges() {
        assert_eq!(grid_step(0, 7, 3, Dir::Right), Some(1));
        assert_eq!(grid_step(2, 7, 3, Dir::Right), None);
        assert_eq!(grid_step(3, 7, 3, Dir::Left), None);
        assert_eq!(grid_step(4, 7, 3, Dir::Up), Some(1));
        assert_eq!(grid_step(1, 7, 3, Dir::Up), None);
        assert_eq!(grid_step(6, 7, 3, Dir::Right), None);
    }

    #[test]
    fn goes_down_to_the_last_item_when_the_last_row_is_shorter() {
        assert_eq!(grid_step(1, 7, 3, Dir::Down), Some(4));
        assert_eq!(grid_step(4, 7, 3, Dir::Down), Some(6));
        assert_eq!(grid_step(6, 7, 3, Dir::Down), None);
        assert_eq!(grid_step(0, 0, 3, Dir::Down), None);
    }

    #[test]
    fn ranges_in_either_direction() {
        let list = ["a", "b", "c", "d"].map(String::from);
        assert_eq!(list_range(&list, 3, 1), ["b", "c", "d"]);
        assert_eq!(list_range(&list[..2], 0, 0), ["a"]);
        assert_eq!(list_range(&list, 2, 9), ["c", "d"]);
    }

    #[test]
    fn needs_a_second_click_soon_and_close_by() {
        let click = |t, x, y| Click { t, x, y };
        let a = click(1000, 100.0, 100.0);
        let double = |prev, cur| is_double_click(prev, cur, DOUBLE_CLICK_MS, DOUBLE_CLICK_PX);
        assert!(double(Some(a), click(1300, 102.0, 101.0)));
        assert!(double(Some(a), click(1500, 100.0, 100.0)));
        assert!(!double(Some(a), click(1501, 100.0, 100.0)));
        assert!(!double(Some(a), click(1100, 105.0, 100.0)));
        assert!(!double(None, a));
        assert!(!double(Some(a), click(900, 100.0, 100.0)));
    }

    #[test]
    fn scales_by_1_1_per_notch_and_back_again_exactly() {
        let up = zoom_by(1.0, -100.0);
        assert!((up - 1.1).abs() < 5e-11);
        assert!((zoom_by(up, 100.0) - 1.0).abs() < 5e-11);
        assert_eq!(round_scale(zoom_by(1.0, -200.0)), 1.21);
    }

    #[test]
    fn adds_up_small_pinch_steps_before_rounding() {
        let s = (0..10).fold(1.0, |s, _| zoom_by(s, -10.0));
        assert_eq!(round_scale(s), 1.1);
    }

    #[test]
    fn clamps_to_half_and_three() {
        assert_eq!(zoom_by(2.9, -1000.0), 3.0);
        assert_eq!(zoom_by(0.55, 1000.0), 0.5);
    }

    #[test]
    fn converts_wheel_modes_and_caps_bursts() {
        assert_eq!(wheel_pixels(3.0, WheelUnit::Lines), 99.0);
        assert_eq!(wheel_pixels(-100.0, WheelUnit::Pixels), -100.0);
        assert_eq!(wheel_pixels(1.0, WheelUnit::Pages), 300.0);
        assert_eq!(wheel_pixels(-900.0, WheelUnit::Pixels), -300.0);
    }

    #[test]
    fn knows_volumes() {
        assert_eq!(volume_of("C:\\a\\b.txt"), "c:");
        assert_eq!(volume_of("\\\\Srv\\Share\\x"), "\\\\srv\\share");
        assert_eq!(volume_of("d:/x"), "d:");
    }

    #[test]
    fn follows_explorers_copy_move_rule() {
        let docs = "C:\\Users\\a\\Belgeler";
        assert_eq!(drop_effect("C:\\x.txt", docs, false, false), DropEffect::Move);
        assert_eq!(drop_effect("D:\\x.txt", docs, false, false), DropEffect::Copy);
        assert_eq!(drop_effect("C:\\x.txt", "C:\\dir", true, false), DropEffect::Copy);
        assert_eq!(drop_effect("D:\\x.txt", "C:\\dir", false, true), DropEffect::Move);
        assert_eq!(drop_effect("D:\\x.txt", "C:\\dir", true, true), DropEffect::Copy);
    }

    #[test]
    fn recognises_apps_and_shortcut_targets() {
        assert!(is_executable_path("C:\\Apps\\code.EXE"));
        assert!(is_executable_path("\"C:\\x\\run.bat\""));
        assert!(!is_executable_path("C:\\x\\notes.txt"));
        let app = |p: &str| Some(DropKind::App(p.to_string()));
        assert_eq!(shortcut_drop_kind("C:\\Program Files\\App\\app.exe", false), app("C:\\Program Files\\App\\app.exe"));
        assert_eq!(shortcut_drop_kind("C:\\Projeler", true), Some(DropKind::Dir("C:\\Projeler".into())));
        assert_eq!(shortcut_drop_kind("C:\\x\\doc.pdf", false), None);
        assert_eq!(shortcut_drop_kind("steam://rungameid/1", false), None);
        assert_eq!(shortcut_drop_kind("", false), None);
        assert_eq!(shortcut_drop_kind("file:///C:/Oyun%20lar/oyun.exe", false), app("C:\\Oyun lar\\oyun.exe"));
    }

    #[test]
    fn turns_file_urls_into_paths() {
        assert_eq!(file_url_path("file:///C:/a/b.exe"), "C:\\a\\b.exe");
        assert_eq!(file_url_path("file://server/share/x.exe"), "\\\\server\\share\\x.exe");
        assert_eq!(file_url_path("file:///C:/100%/b.exe"), "C:\\100%\\b.exe");
    }
}
