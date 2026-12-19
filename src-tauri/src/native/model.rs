//! Pure layout logic. Every operation returns a new layout and never changes its input.
//! `Option<Layout>` results: None = nothing changed, keep the layout you have.

use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};
use std::hash::{BuildHasher, Hasher};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::grid::*;
use super::types::*;
use super::{DesktopItem, Environment, MonitorInfo};

/// Cell key (see `cell_key`) → id of the entry that covers it.
pub type Occupancy = HashMap<String, String>;

const REMEMBER_MS: i64 = 14 * 24 * 3600 * 1000;
const HOME_MS: i64 = 30 * 24 * 3600 * 1000;
/// usage entries kept (most recently used first)
pub const USAGE_MAX: usize = 500;
/// size (columns, rows) a group gets when it becomes a fence
pub const DEFAULT_FENCE_SIZE: (i32, i32) = (3, 2);
const MAX_SPAN: i32 = 100;
const HEADING_MAX: usize = 200;
/// Highest page / column / row read from a file: far beyond any screen, and sums with it can't overflow.
const MAX_INDEX: f64 = 1_000_000_000.0;
/// Largest whole number JavaScript stores exactly.
const MAX_SAFE: f64 = 9_007_199_254_740_991.0;

pub const SMART_TYPES: [SmartType; 9] = [
    SmartType::Shortcut,
    SmartType::Folder,
    SmartType::File,
    SmartType::Document,
    SmartType::Image,
    SmartType::Video,
    SmartType::Audio,
    SmartType::Archive,
    SmartType::Game,
];

pub fn empty_layout() -> Layout {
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

pub fn is_folder_id(id: &str) -> bool {
    id.starts_with("v:")
}

pub fn is_heading_id(id: &str) -> bool {
    id.starts_with("h:")
}

pub fn new_folder_id() -> String {
    new_id("v:")
}

pub fn new_heading_id() -> String {
    new_id("h:")
}

/// `prefix` + a random uuid (version 4 form). Every `RandomState` is seeded differently by the system.
fn new_id(prefix: &str) -> String {
    let random = || {
        let mut h = std::collections::hash_map::RandomState::new().build_hasher();
        h.write_u128(std::time::SystemTime::UNIX_EPOCH.elapsed().map_or(0, |d| d.as_nanos()));
        h.finish()
    };
    let (a, b) = (random(), random());
    format!(
        "{prefix}{:08x}-{:04x}-4{:03x}-{:04x}-{:012x}",
        a >> 32,
        (a >> 16) & 0xffff,
        a & 0xfff,
        (b >> 48) & 0x3fff | 0x8000,
        b & 0xffff_ffff_ffff
    )
}

// ---------------------------------------------------------------- spans

/// Columns and rows an entry covers.
pub fn span_of(pl: &Placement) -> (i32, i32) {
    (pl.cols(), pl.rows())
}

fn is_spanned(pl: &Placement) -> bool {
    pl.cols() > 1 || pl.rows() > 1
}

/// The placement's top-left cell with a w × h size (w / h are only stored when > 1).
pub fn with_span(pl: &Placement, w: i32, h: i32) -> Placement {
    let size = |n: i32| (n > 1).then_some(n);
    Placement { m: pl.m.clone(), p: pl.p, c: pl.c, r: pl.r, w: size(w), h: size(h) }
}

fn is_free(occ: &Occupancy, pl: &Placement, own: Option<&str>) -> bool {
    let free = |key: &str| occ.get(key).is_none_or(|o| Some(o.as_str()) == own);
    if is_spanned(pl) {
        covered_keys(pl).iter().all(|k| free(k))
    } else {
        free(&placement_key(pl))
    }
}

/// The whole block of `pl` is on an existing grid and free (cells owned by `own` count as free).
pub fn can_place(occ: &Occupancy, grids: &GridMap, pl: &Placement, own: Option<&str>) -> bool {
    grids.get(&pl.m).is_some_and(|g| span_in_bounds(g, pl)) && is_free(occ, pl, own)
}

/// Note `pl`'s cells as taken by `id`.
fn mark(occ: &mut Occupancy, pl: &Placement, id: &str) {
    if is_spanned(pl) {
        for k in covered_keys(pl) {
            occ.insert(k, id.to_string());
        }
    } else {
        occ.insert(placement_key(pl), id.to_string());
    }
}

// ---------------------------------------------------------------- normalization

/// `typeof v === "object"` in JavaScript, without null: the rules below accept what it accepted.
fn is_object(v: &Value) -> bool {
    matches!(v, Value::Object(_) | Value::Array(_))
}

/// Key / value pairs of an object (an array's keys are its indexes); none for anything else.
fn entries(v: &Value) -> Vec<(String, &Value)> {
    match v {
        Value::Object(o) => o.iter().map(|(k, v)| (k.clone(), v)).collect(),
        Value::Array(a) => a.iter().enumerate().map(|(i, v)| (i.to_string(), v)).collect(),
        _ => Vec::new(),
    }
}

/// A number clamped to min..max (`+ 0.0` turns -0 into 0).
fn num(v: &Value, min: f64, max: f64) -> Option<f64> {
    v.as_f64().filter(|n| n.is_finite()).map(|n| n.max(min).min(max) + 0.0)
}

fn int(v: &Value, min: f64, max: f64) -> Option<f64> {
    num(v, min, max).map(round_half_up)
}

/// A whole number ≥ 0.
fn whole(v: &Value) -> Option<f64> {
    v.as_f64().filter(|n| n.fract() == 0.0 && *n >= 0.0)
}

/// A time in ms.
fn millis(v: &Value) -> Option<i64> {
    num(v, -MAX_SAFE, MAX_SAFE).map(|n| n as i64)
}

/// A string that isn't empty.
fn text(v: &Value) -> Option<String> {
    v.as_str().filter(|s| !s.is_empty()).map(str::to_string)
}

/// One of an enum's names; the check keeps out serde's object form of an enum.
fn one_of<'a, T: Deserialize<'a>>(v: &'a Value) -> Option<T> {
    v.as_str().and_then(|_| T::deserialize(v).ok())
}

fn span_size(v: &Value) -> i32 {
    whole(v).map_or(1, |n| n.min(f64::from(MAX_SPAN)) as i32)
}

fn unique(list: impl Iterator<Item = String>) -> Vec<String> {
    let mut seen = HashSet::new();
    list.filter(|s| !s.is_empty() && seen.insert(s.clone())).collect()
}

fn strings(v: &Value) -> Vec<String> {
    unique(v.as_array().into_iter().flatten().filter_map(Value::as_str).map(str::to_string))
}

/// JavaScript's `trim`: a byte order mark counts as a blank, U+0085 doesn't.
fn trim(s: &str) -> &str {
    s.trim_matches(|c: char| c == '\u{feff}' || (c.is_whitespace() && c != '\u{85}'))
}

/// A valid placement (w / h kept only when they are integers > 1), else None.
pub fn clean_placement(raw: &Value) -> Option<Placement> {
    let cell = |key: &str| whole(&raw[key]).map(|n| n.min(MAX_INDEX) as i32);
    let at = Placement::new(raw["m"].as_str()?, cell("p")?, cell("c")?, cell("r")?);
    Some(with_span(&at, span_size(&raw["w"]), span_size(&raw["h"])))
}

/// Clean a saved layout; anything invalid is dropped. `group_name` names groups that have no name.
pub fn normalize_layout(raw: &Value, group_name: &str) -> Layout {
    let mut out = empty_layout();
    for (id, f) in entries(&raw["folders"]) {
        if let Some(folder) = normalize_folder(&id, f, group_name) {
            out.folders.insert(id, folder);
        }
    }
    for (id, h) in entries(&raw["headings"]) {
        if let Some(heading) = normalize_heading(&id, h) {
            out.headings.insert(id, heading);
        }
    }
    for (id, p) in entries(&raw["placements"]) {
        if is_heading_id(&id) && !out.headings.contains_key(&id) {
            continue;
        }
        if let Some(pl) = clean_placement(p) {
            out.placements.insert(id, pl);
        }
    }
    for (id, c) in entries(&raw["custom"]) {
        let e = Custom { name: text(&c["name"]), icon: text(&c["icon"]) };
        if e != Custom::default() {
            out.custom.insert(id, e);
        }
    }
    for (id, m) in entries(&raw["remembered"]) {
        let Some(at) = millis(&m["at"]) else { continue };
        let e = Remembered {
            at,
            placement: clean_placement(&m["placement"]),
            folder: m["folder"].as_str().map(str::to_string),
            index: whole(&m["index"]).map(|n| n.min(MAX_SAFE) as usize),
        };
        out.remembered.insert(id, e);
    }
    for (id, h) in entries(&raw["home"]) {
        if let (Some(at), Some(placement)) = (millis(&h["at"]), clean_placement(&h["placement"])) {
            out.home.insert(id, Home { placement, at });
        }
    }
    let mut usage = Map::new();
    for (id, u) in entries(&raw["usage"]) {
        if let (Some(n), Some(last)) = (u["n"].as_f64().filter(|n| *n >= 1.0), millis(&u["last"])) {
            usage.insert(id, Usage { n: round_half_up(n) as u32, last });
        }
    }
    out.usage = bound_usage(usage);
    out.imported_from_windows = raw["importedFromWindows"] == Value::Bool(true);
    out
}

/// Clean one group; None when it isn't one. Kind / display "group" / "panel" are implicit.
fn normalize_folder(id: &str, f: &Value, group_name: &str) -> Option<VirtualFolder> {
    if !is_folder_id(id) || !is_object(f) {
        return None;
    }
    let mut out = VirtualFolder {
        id: id.to_string(),
        name: f["name"].as_str().unwrap_or(group_name).to_string(),
        color: f["color"].as_str().map(str::to_string),
        look: normalize_look(&f["look"]),
        kind: one_of(&f["kind"]).filter(|k| *k != GroupKind::Group),
        display: one_of(&f["display"]).filter(|d| *d != GroupDisplay::Panel),
        rule: normalize_rule(&f["rule"]),
        exclude: Some(strings(&f["exclude"])).filter(|e| !e.is_empty()),
        source: f["source"].as_str().filter(|s| !trim(s).is_empty()).map(str::to_string),
        limit: int(&f["limit"], 1.0, 50.0).map(|n| n as u32),
        temp_days: int(&f["tempDays"], 1.0, 365.0),
        active_tab: text(&f["activeTab"]),
        lock: normalize_lock(&f["lock"]),
        collapsed: (f["collapsed"] == Value::Bool(true)).then_some(true),
        ..Default::default()
    };
    if holds_children(&out) {
        let kids = f["children"].as_array().into_iter().flatten().filter_map(Value::as_str);
        out.children = kids.filter(|c| *c != id && !is_heading_id(c)).map(str::to_string).collect();
    }
    if out.kind == Some(GroupKind::Temp) {
        let kids: HashSet<&str> = out.children.iter().map(String::as_str).collect();
        let mut added = Map::new();
        for (k, v) in entries(&f["added"]) {
            if let Some(at) = millis(v).filter(|_| kids.contains(k.as_str())) {
                added.insert(k, at);
            }
        }
        out.added = Some(added).filter(|a| !a.is_empty());
        out.archive_id = f["archiveId"].as_str().filter(|a| is_folder_id(a) && *a != id).map(str::to_string);
    }
    Some(out)
}

fn normalize_heading(id: &str, h: &Value) -> Option<Heading> {
    if !is_heading_id(id) || !is_object(h) {
        return None;
    }
    Some(Heading {
        id: id.to_string(),
        text: cut_text(h["text"].as_str().unwrap_or("")),
        style: one_of(&h["style"]).unwrap_or(HeadingStyle::Title),
        align: one_of(&h["align"]).unwrap_or(HeadingAlign::Left),
        underline: (h["underline"] == Value::Bool(true)).then_some(true),
    })
}

/// At most `HEADING_MAX` UTF-16 units (JavaScript's string length), never half a character.
fn cut_text(s: &str) -> String {
    let mut len = 0;
    s.chars()
        .take_while(|c| {
            len += c.len_utf16();
            len <= HEADING_MAX
        })
        .collect()
}

/// Clean a per-folder look; None when nothing is overridden.
pub fn normalize_look(raw: &Value) -> Option<FolderLook> {
    let look = FolderLook {
        opacity: num(&raw["opacity"], 0.0, 1.0),
        blur: num(&raw["blur"], 0.0, 40.0),
        radius: num(&raw["radius"], 0.0, 0.5),
        preview: raw["preview"].as_f64().filter(|n| *n == 2.0 || *n == 3.0).map(|n| n as u8),
        icon: text(&raw["icon"]),
        panel_style: one_of(&raw["panelStyle"]),
        panel_opacity: num(&raw["panelOpacity"], 0.0, 1.0),
        border_width: num(&raw["borderWidth"], 0.0, 4.0),
        border_color: text(&raw["borderColor"]),
        shadow: num(&raw["shadow"], 0.0, 1.0),
        gradient: raw["gradient"].as_bool(),
        glow: num(&raw["glow"], 0.0, 1.0),
        open_style: one_of(&raw["openStyle"]),
    };
    Some(look).filter(|l| *l != FolderLook::default())
}

/// ".png" for "PNG", "*.png" or ".png"; "" when nothing is left.
fn norm_ext(s: &str) -> String {
    let e = trim(s).to_lowercase();
    let e = e.strip_prefix('*').unwrap_or(&e);
    if e.is_empty() || e == "." {
        String::new()
    } else if e.starts_with('.') {
        e.to_string()
    } else {
        format!(".{e}")
    }
}

fn normalize_condition(c: &Value) -> Option<SmartCondition> {
    match c["field"].as_str()? {
        "ext" => {
            let value = unique(strings(&c["value"]).iter().map(|s| norm_ext(s)));
            (!value.is_empty()).then_some(SmartCondition::Ext { value })
        }
        "name" => {
            let value = trim(c["value"].as_str()?).to_string();
            let op = one_of(&c["op"])?;
            (!value.is_empty()).then_some(SmartCondition::Name { op, value })
        }
        "type" => Some(SmartCondition::Type { value: one_of(&c["value"])? }),
        "age" => Some(SmartCondition::Age { op: one_of(&c["op"])?, days: num(&c["days"], 0.0, 36500.0)? }),
        _ => None,
    }
}

/// Clean a smart rule (invalid conditions dropped; `all` defaults to true).
pub fn normalize_rule(raw: &Value) -> Option<SmartRule> {
    is_object(raw).then(|| SmartRule {
        all: raw["all"] != Value::Bool(false),
        conditions: raw["conditions"].as_array().into_iter().flatten().filter_map(normalize_condition).collect(),
    })
}

/// A PIN lock needs both hash and salt; a Hello lock may carry a PIN fallback.
pub fn normalize_lock(raw: &Value) -> Option<GroupLock> {
    let method = one_of(&raw["method"])?;
    match (text(&raw["hash"]), text(&raw["salt"])) {
        (Some(hash), Some(salt)) => Some(GroupLock { method, hash: Some(hash), salt: Some(salt) }),
        _ if method == LockMethod::Pin => None,
        _ => Some(GroupLock { method, hash: None, salt: None }),
    }
}

/// Keep the `USAGE_MAX` most recently used entries.
pub fn bound_usage(u: Map<Usage>) -> Map<Usage> {
    if u.len() <= USAGE_MAX {
        return u;
    }
    let mut all: Vec<(String, Usage)> = u.into_iter().collect();
    all.sort_by_key(|(_, u)| std::cmp::Reverse(u.last));
    all.truncate(USAGE_MAX);
    all.into_iter().collect()
}

// ---------------------------------------------------------------- queries

/// Frequent and live groups show content from elsewhere: they never have children of their own.
pub fn holds_children(f: &VirtualFolder) -> bool {
    !matches!(f.kind, Some(GroupKind::Frequent | GroupKind::Live))
}

/// Whether items may be put into the group. Live groups refuse too: a drop on one is a real file
/// move into its `source`, which the caller does.
pub fn accepts_drops(f: Option<&VirtualFolder>) -> bool {
    f.is_some_and(holds_children)
}

/// Headings and fences (any spanned entry) keep their cells when icons are re-flowed.
pub fn is_anchored(l: &Layout, id: &str) -> bool {
    is_heading_id(id)
        || l.placements.get(id).is_some_and(is_spanned)
        || l.folders.get(id).is_some_and(|f| f.display == Some(GroupDisplay::Fence))
}

/// Child id → id of the group it is in.
pub fn parent_map(l: &Layout) -> HashMap<&str, &str> {
    l.folders.values().flat_map(|f| f.children.iter().map(|c| (c.as_str(), f.id.as_str()))).collect()
}

/// Cell key → id for every cell covered by a desktop entry (spans cover w × h cells), without the
/// entries in `exclude`.
pub fn occupancy(l: &Layout, exclude: &[String]) -> Occupancy {
    let mut occ = Occupancy::new();
    for (id, pl) in &l.placements {
        if !exclude.contains(id) {
            mark(&mut occ, pl, id);
        }
    }
    occ
}

#[derive(Clone, Debug, PartialEq)]
pub enum Location {
    Desktop(Placement),
    Folder { folder_id: String, index: usize },
}

pub fn locate(l: &Layout, id: &str) -> Option<Location> {
    if let Some(pl) = l.placements.get(id) {
        return Some(Location::Desktop(pl.clone()));
    }
    l.folders.values().find_map(|f| {
        let index = f.children.iter().position(|c| c == id)?;
        Some(Location::Folder { folder_id: f.id.clone(), index })
    })
}

/// Folder ids from the top-level folder down to `folder_id` (inclusive).
pub fn folder_path(l: &Layout, folder_id: &str) -> Vec<String> {
    let parents = parent_map(l);
    let mut path: Vec<String> = Vec::new();
    let mut guard = HashSet::new();
    let mut cur = Some(folder_id);
    while let Some(id) = cur.filter(|id| guard.insert(*id)) {
        path.push(id.to_string());
        cur = parents.get(id).copied();
    }
    path.reverse();
    path
}

/// True when `folder_id` equals `ancestor_id` or is nested somewhere inside it.
pub fn is_inside(l: &Layout, folder_id: &str, ancestor_id: &str) -> bool {
    folder_path(l, folder_id).iter().any(|id| id == ancestor_id)
}

/// Everything in a group, its nested groups' content right after each of them.
pub fn descendants(l: &Layout, folder_id: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut guard = HashSet::from([folder_id]);
    let children = |id: &str| l.folders.get(id).into_iter().flat_map(|f| f.children.iter().rev());
    // a stack instead of recursion: a damaged file may nest very deep
    let mut stack: Vec<&String> = children(folder_id).collect();
    while let Some(id) = stack.pop() {
        out.push(id.clone());
        if is_folder_id(id) && guard.insert(id) {
            stack.extend(children(id));
        }
    }
    out
}

pub fn page_count(l: &Layout, monitor_id: &str) -> i32 {
    l.placements.values().filter(|pl| pl.m == monitor_id).map(|pl| pl.p).max().unwrap_or(0).max(0) + 1
}

// ---------------------------------------------------------------- free-cell search

/// First free top-left cell (column-major) where a block of `size` fits, from `start_index` on
/// `start_page`. Without any monitor: the start of `start_page`.
pub fn first_free(
    occ: &Occupancy,
    grids: &GridMap,
    m: &str,
    start_page: i32,
    start_index: i64,
    size: (i32, i32),
) -> Placement {
    let Some(g) = grids.get(m).or_else(|| primary_grid(grids)) else {
        return with_span(&Placement::new(m, start_page, 0, 0), size.0, size.1);
    };
    let w = size.0.min(g.cols).max(1);
    let h = size.1.min(g.rows).max(1);
    let per = i64::from(g.cols) * i64::from(g.rows);
    for p in start_page..start_page + 500 {
        for i in if p == start_page { start_index } else { 0 }..per {
            let (c, r) = from_order_index(g, i);
            if c + w > g.cols || r + h > g.rows {
                continue;
            }
            let pl = with_span(&Placement::new(&g.monitor_id, p, c, r), w, h);
            if is_free(occ, &pl, None) {
                return pl;
            }
        }
    }
    with_span(&Placement::new(&g.monitor_id, start_page + 500, 0, 0), w, h)
}

/// Nearest free spot for `pl`'s block (its own w × h) on its page, else the next pages.
/// Without any monitor: `pl` itself.
pub fn nearest_free(occ: &Occupancy, grids: &GridMap, pl: &Placement) -> Placement {
    let Some(g) = grids.get(&pl.m).or_else(|| primary_grid(grids)) else {
        return with_span(pl, pl.cols(), pl.rows());
    };
    let w = pl.cols().min(g.cols);
    let h = pl.rows().min(g.rows);
    let c0 = pl.c.max(0).min(g.cols - w);
    let r0 = pl.r.max(0).min(g.rows - h);
    for d in 0..=g.cols + g.rows {
        let mut best = None;
        let mut best_score = f64::INFINITY;
        for dc in -d..=d {
            // only the ring at distance d: the nearer ones are done
            let step = if dc.abs() == d { 1 } else { 2 * d };
            for dr in (-d..=d).step_by(step as usize) {
                let (c, r) = (c0 + dc, r0 + dr);
                if c < 0 || r < 0 || c + w > g.cols || r + h > g.rows {
                    continue;
                }
                let cand = with_span(&Placement::new(&g.monitor_id, pl.p, c, r), w, h);
                if !is_free(occ, &cand, None) {
                    continue;
                }
                // prefer straight-line neighbours, then column-major order
                let score = f64::from(dc.abs() + dr.abs()) + order_index(g, c, r) as f64 / 10000.0;
                if score < best_score {
                    best_score = score;
                    best = Some(cand);
                }
            }
        }
        if let Some(best) = best {
            return best;
        }
    }
    first_free(occ, grids, &g.monitor_id, pl.p + 1, 0, (w, h))
}

/// `want` when its block is free there, else the nearest free spot.
fn place_at_or_near(occ: &Occupancy, grids: &GridMap, want: Placement) -> Placement {
    if can_place(occ, grids, &want, None) {
        want
    } else {
        nearest_free(occ, grids, &want)
    }
}

/// First free cell of the primary monitor.
fn first_on_primary(occ: &Occupancy, grids: &GridMap, size: (i32, i32)) -> Placement {
    first_free(occ, grids, primary_grid(grids).map_or("", |g| &g.monitor_id), 0, 0, size)
}

// ---------------------------------------------------------------- mutating helpers (internal, on clones)

fn detach_mut(l: &mut Layout, id: &str) -> Option<Location> {
    let loc = locate(l, id)?;
    match &loc {
        Location::Desktop(_) => {
            l.placements.shift_remove(id);
        }
        Location::Folder { folder_id, index } => {
            if let Some(f) = l.folders.get_mut(folder_id) {
                f.children.remove(*index);
            }
        }
    }
    Some(loc)
}

/// Put `ids` into a group at `index` (default, or past the end: at the end).
fn insert_mut(l: &mut Layout, folder_id: &str, ids: &[String], index: Option<usize>) {
    if let Some(f) = l.folders.get_mut(folder_id) {
        let at = index.unwrap_or(usize::MAX).min(f.children.len());
        f.children.splice(at..at, ids.iter().cloned());
    }
}

/// Put `id` on the desktop at `pl`.
fn put(l: &mut Layout, occ: &mut Occupancy, id: &str, pl: Placement) {
    mark(occ, &pl, id);
    l.placements.insert(id.to_string(), pl);
}

/// Group bookkeeping for items whose parent changed (`from` = parents before the change):
/// leaving a smart group excludes the item from it (never collected again), entering one clears
/// that; temp groups note when an item came in.
fn note_membership(l: &mut Layout, ids: &[String], from: &HashMap<&str, &str>, now: i64) {
    let to: Vec<Option<String>> = {
        let parents = parent_map(l);
        ids.iter().map(|id| parents.get(id.as_str()).map(|p| p.to_string())).collect()
    };
    for (id, b) in ids.iter().zip(to) {
        let a = from.get(id.as_str()).copied();
        if a == b.as_deref() {
            continue;
        }
        if let Some(fa) = a.and_then(|a| l.folders.get_mut(a)) {
            if fa.kind == Some(GroupKind::Smart) && !fa.exclude.as_ref().is_some_and(|e| e.contains(id)) {
                fa.exclude.get_or_insert_with(Vec::new).push(id.clone());
            }
            if let Some(added) = &mut fa.added {
                if added.shift_remove(id).is_some() && added.is_empty() {
                    fa.added = None;
                }
            }
        }
        if let Some(fb) = b.and_then(|b| l.folders.get_mut(&b)) {
            if let Some(exclude) = &mut fb.exclude {
                exclude.retain(|x| x != id);
                if exclude.is_empty() {
                    fb.exclude = None;
                }
            }
            if fb.kind == Some(GroupKind::Temp) {
                fb.added.get_or_insert_with(Map::new).insert(id.clone(), now);
            }
        }
    }
}

// ---------------------------------------------------------------- operations

/// Move `ids` onto the desktop. The primary item lands on `target` (its top-left cell); the others
/// keep their relative offsets when they came from the same desktop page, else take the nearest
/// free cells. Spanned entries keep their size. A cell covered by another entry is never taken: the
/// item goes to the nearest free spot. `displaced` (id, where to) moves the occupant of the target
/// out of the way, but only when its whole block fits there without touching anything (else it stays).
pub fn move_to_cell(
    l0: &Layout,
    grids: &GridMap,
    ids: &[String],
    primary_id: &str,
    target: &Placement,
    displaced: Option<(&str, &Placement)>,
    now: i64,
) -> Layout {
    let mut l = l0.clone();
    let from = parent_map(l0);
    let origin = l0.placements.get(primary_id);
    for id in ids {
        detach_mut(&mut l, id);
    }

    let cell = with_span(target, 1, 1);
    if let Some((other, to)) = displaced.filter(|(other, _)| !ids.iter().any(|id| id == other)) {
        if let Some((w, h)) = l.placements.get(other).map(span_of) {
            let to = with_span(to, w, h);
            let mut occ = occupancy(&l, &[other.to_string()]);
            let (w, h) = origin.map_or((1, 1), span_of);
            mark(&mut occ, &with_span(&cell, w, h), primary_id);
            if can_place(&occ, grids, &to, None) {
                l.placements.insert(other.to_string(), to);
            }
        }
    }

    let mut occ = occupancy(&l, &[]);
    let others = ids.iter().map(String::as_str).filter(|id| *id != primary_id);
    for id in std::iter::once(primary_id).chain(others) {
        let o = l0.placements.get(id).filter(|_| ids.iter().any(|i| i == id));
        let mut want = cell.clone();
        if let (Some(o), Some(origin)) = (o, origin) {
            if id != primary_id && o.m == origin.m && o.p == origin.p {
                want.c += o.c - origin.c;
                want.r += o.r - origin.r;
            }
        }
        let (w, h) = o.map_or((1, 1), span_of);
        let want = with_span(&want, w, h);
        let pl = if can_place(&occ, grids, &want, None) {
            want
        } else {
            nearest_free(&occ, grids, &Placement { c: want.c.max(0), r: want.r.max(0), ..want })
        };
        put(&mut l, &mut occ, id, pl);
    }
    note_membership(&mut l, ids, &from, now);
    l
}

/// Put items into a virtual folder. `index` is a position in the folder's child list AFTER the
/// moved items have been taken out (default: end). Refuses cycles, headings and groups that hold
/// no children (see `accepts_drops`). None when nothing can go in.
pub fn move_into_folder(
    l0: &Layout,
    ids: &[String],
    folder_id: &str,
    index: Option<usize>,
    now: i64,
) -> Option<Layout> {
    if !accepts_drops(l0.folders.get(folder_id)) {
        return None;
    }
    let path = folder_path(l0, folder_id);
    let refused = |id: &String| id == folder_id || is_heading_id(id) || (is_folder_id(id) && path.contains(id));
    let valid: Vec<String> = ids.iter().filter(|id| !refused(id)).cloned().collect();
    if valid.is_empty() {
        return None;
    }
    let mut l = l0.clone();
    for id in &valid {
        detach_mut(&mut l, id);
    }
    insert_mut(&mut l, folder_id, &valid, index);
    note_membership(&mut l, &valid, &parent_map(l0), now);
    Some(l)
}

fn new_folder(id: &str, name: &str, color: Option<&str>, children: Vec<String>) -> VirtualFolder {
    VirtualFolder {
        id: id.to_string(),
        name: name.to_string(),
        color: color.map(str::to_string),
        children,
        ..Default::default()
    }
}

/// Turn `target_id` into a new folder that contains it plus `ids`. Returns the layout and the new
/// folder's id, None when there is nothing to merge.
pub fn merge_into_new_folder(
    l0: &Layout,
    target_id: &str,
    ids: &[String],
    name: &str,
    color: Option<&str>,
    now: i64,
) -> Option<(Layout, String)> {
    if is_heading_id(target_id) {
        return None;
    }
    let valid = ids.iter().filter(|id| *id != target_id && !is_heading_id(id)).cloned();
    let children: Vec<String> = std::iter::once(target_id.to_string()).chain(valid).collect();
    if children.len() == 1 {
        return None;
    }
    let mut l = l0.clone();
    // Items dragged out of the same parent folder shift the target index: take them out first.
    for id in &children[1..] {
        detach_mut(&mut l, id);
    }
    let loc = detach_mut(&mut l, target_id)?;
    let folder_id = new_folder_id();
    l.folders.insert(folder_id.clone(), new_folder(&folder_id, name, color, children.clone()));
    match loc {
        Location::Desktop(pl) => {
            l.placements.insert(folder_id.clone(), with_span(&pl, 1, 1));
        }
        Location::Folder { folder_id: parent, index } => {
            insert_mut(&mut l, &parent, std::slice::from_ref(&folder_id), Some(index));
        }
    }
    note_membership(&mut l, &children, &parent_map(l0), now);
    Some((l, folder_id))
}

/// Where a new group goes.
#[derive(Clone, Copy, Debug)]
pub enum FolderSpot<'a> {
    Cell(&'a Placement),
    Folder { folder_id: &'a str, index: Option<usize> },
}

/// Create an empty folder (or one wrapping `ids`) at a desktop cell or inside a folder. Returns the
/// layout and the new folder's id.
pub fn create_folder_at(
    l0: &Layout,
    grids: &GridMap,
    spot: FolderSpot,
    name: &str,
    color: Option<&str>,
    ids: &[String],
    now: i64,
) -> (Layout, String) {
    let mut l = l0.clone();
    let kids: Vec<String> = ids.iter().filter(|id| !is_heading_id(id)).cloned().collect();
    for id in &kids {
        detach_mut(&mut l, id);
    }
    let folder_id = new_folder_id();
    l.folders.insert(folder_id.clone(), new_folder(&folder_id, name, color, kids.clone()));
    match spot {
        FolderSpot::Folder { folder_id: parent, index } if accepts_drops(l.folders.get(parent)) => {
            insert_mut(&mut l, parent, std::slice::from_ref(&folder_id), index);
        }
        _ => {
            let occ = occupancy(&l, &[]);
            let pl = match spot {
                FolderSpot::Cell(pl) => place_at_or_near(&occ, grids, with_span(pl, 1, 1)),
                FolderSpot::Folder { .. } => first_on_primary(&occ, grids, (1, 1)),
            };
            l.placements.insert(folder_id.clone(), pl);
        }
    }
    note_membership(&mut l, &kids, &parent_map(l0), now);
    (l, folder_id)
}

/// Plain groups that the change from `before` to `after` left empty (their last item left) go too,
/// in the same step; so does a parent emptied that way. A group created empty stays until it has
/// had items; fences (boxes on the desktop) and special kinds always stay. None = `after` stays.
pub fn drop_emptied_groups(before: &Layout, after: &Layout, grids: &GridMap, now: i64) -> Option<Layout> {
    let mut out: Option<Layout> = None;
    loop {
        let cur = out.as_ref().unwrap_or(after);
        let emptied = cur.folders.values().find(|f| {
            f.children.is_empty()
                && before.folders.get(&f.id).is_some_and(|b| !b.children.is_empty())
                && matches!(f.kind, None | Some(GroupKind::Group))
                && f.display != Some(GroupDisplay::Fence)
        });
        match emptied.and_then(|f| dissolve_folder(cur, grids, &f.id, now)) {
            Some(next) => out = Some(next),
            None => return out,
        }
    }
}

/// Remove a virtual folder; its children take its place. None when there is no such folder.
pub fn dissolve_folder(l0: &Layout, grids: &GridMap, folder_id: &str, now: i64) -> Option<Layout> {
    let children = l0.folders.get(folder_id)?.children.clone();
    let mut l = l0.clone();
    let loc = detach_mut(&mut l, folder_id);
    l.folders.shift_remove(folder_id);
    if let Some(Location::Folder { folder_id: parent, index }) = loc {
        insert_mut(&mut l, &parent, &children, Some(index));
        note_membership(&mut l, &children, &parent_map(l0), now);
        return Some(l);
    }
    let mut occ = occupancy(&l, &[]);
    for (i, id) in children.iter().enumerate() {
        let pl = match &loc {
            Some(Location::Desktop(at)) if i == 0 => place_at_or_near(&occ, grids, with_span(at, 1, 1)),
            Some(Location::Desktop(at)) => nearest_free(&occ, grids, &with_span(at, 1, 1)),
            _ => first_on_primary(&occ, grids, (1, 1)),
        };
        put(&mut l, &mut occ, id, pl);
    }
    Some(l)
}

/// Take items out of folders and put them on the desktop near `near` (or first free cells).
pub fn move_to_desktop(l0: &Layout, grids: &GridMap, ids: &[String], near: Option<&Placement>, now: i64) -> Layout {
    let mut l = l0.clone();
    for id in ids {
        detach_mut(&mut l, id);
    }
    let mut occ = occupancy(&l, &[]);
    for id in ids {
        let (w, h) = l0.placements.get(id).map_or((1, 1), span_of);
        let pl = match near {
            Some(near) => nearest_free(&occ, grids, &with_span(near, w, h)),
            None => first_on_primary(&occ, grids, (w, h)),
        };
        put(&mut l, &mut occ, id, pl);
    }
    note_membership(&mut l, ids, &parent_map(l0), now);
    l
}

/// Forget ids everywhere a group or the usage list refers to them.
fn forget_refs(l: &mut Layout, ids: &HashSet<String>) {
    l.usage.retain(|id, _| !ids.contains(id));
    l.home.retain(|id, _| !ids.contains(id));
    for f in l.folders.values_mut() {
        if let Some(exclude) = &mut f.exclude {
            let before = exclude.len();
            exclude.retain(|x| !ids.contains(x));
            if exclude.is_empty() && before > 0 {
                f.exclude = None;
            }
        }
        if let Some(added) = &mut f.added {
            added.retain(|id, _| !ids.contains(id));
            if added.is_empty() {
                f.added = None;
            }
        }
    }
}

/// Delete virtual folders and everything inside them from the layout (files are handled by the caller).
pub fn remove_deep(l0: &Layout, folder_ids: &[String]) -> Layout {
    let mut l = l0.clone();
    let mut gone = HashSet::new();
    for fid in folder_ids {
        if !l.folders.contains_key(fid) {
            continue;
        }
        for d in descendants(&l, fid) {
            if is_folder_id(&d) {
                l.folders.shift_remove(&d);
            }
            l.placements.shift_remove(&d);
            gone.insert(d);
        }
        detach_mut(&mut l, fid);
        l.folders.shift_remove(fid);
        gone.insert(fid.clone());
    }
    forget_refs(&mut l, &gone);
    l
}

/// Remove items (or headings) from the desktop/folders without remembering them (deleted by the user).
pub fn remove_ids(l0: &Layout, ids: &[String]) -> Layout {
    let mut l = l0.clone();
    for id in ids {
        detach_mut(&mut l, id);
        l.remembered.shift_remove(id);
        if is_heading_id(id) {
            l.headings.shift_remove(id);
        }
    }
    forget_refs(&mut l, &ids.iter().cloned().collect());
    l
}

/// The layout with one group changed; None when there is no such group.
fn edit_folder(l0: &Layout, folder_id: &str, edit: impl FnOnce(&mut VirtualFolder)) -> Option<Layout> {
    if !l0.folders.contains_key(folder_id) {
        return None;
    }
    let mut l = l0.clone();
    edit(l.folders.get_mut(folder_id)?);
    Some(l)
}

pub fn rename_folder(l0: &Layout, folder_id: &str, name: &str) -> Option<Layout> {
    edit_folder(l0, folder_id, |f| f.name = name.to_string())
}

pub fn set_folder_look(l0: &Layout, folder_id: &str, look: Option<&FolderLook>) -> Option<Layout> {
    let clean = look.and_then(|look| normalize_look(&serde_json::to_value(look).ok()?));
    edit_folder(l0, folder_id, |f| f.look = clean)
}

pub fn set_folder_color(l0: &Layout, folder_id: &str, color: Option<&str>) -> Option<Layout> {
    edit_folder(l0, folder_id, |f| f.color = color.map(str::to_string))
}

/// Changes to a group's kind / display / options: `Some(None)` clears a field, `None` leaves it.
#[derive(Clone, Debug, Default)]
pub struct FolderPatch {
    pub kind: Option<Option<GroupKind>>,
    pub display: Option<Option<GroupDisplay>>,
    pub rule: Option<Option<SmartRule>>,
    pub exclude: Option<Option<Vec<String>>>,
    pub source: Option<Option<String>>,
    pub limit: Option<Option<u32>>,
    pub temp_days: Option<Option<f64>>,
    pub active_tab: Option<Option<String>>,
    pub lock: Option<Option<GroupLock>>,
}

impl FolderPatch {
    fn apply(&self, raw: &mut serde_json::Map<String, Value>) {
        fn set<T: Serialize>(raw: &mut serde_json::Map<String, Value>, key: &str, v: &Option<Option<T>>) {
            if let Some(v) = v {
                raw.insert(key.to_string(), serde_json::to_value(v).unwrap_or_default());
            }
        }
        set(raw, "kind", &self.kind);
        set(raw, "display", &self.display);
        set(raw, "rule", &self.rule);
        set(raw, "exclude", &self.exclude);
        set(raw, "source", &self.source);
        set(raw, "limit", &self.limit);
        set(raw, "tempDays", &self.temp_days);
        set(raw, "activeTab", &self.active_tab);
        set(raw, "lock", &self.lock);
    }
}

/// Change a group's kind, display and their options (cleaned like on load). Becoming frequent / live
/// hands its children back to where the group is; becoming temp starts the clock for its children;
/// becoming a fence grows a 1 × 1 group to `DEFAULT_FENCE_SIZE` (or smaller) where that fits, leaving
/// fence display shrinks it back to one cell. Smart collection after a rule change is the caller's.
/// None when there is no such group.
pub fn update_folder(
    l0: &Layout,
    grids: &GridMap,
    folder_id: &str,
    patch: &FolderPatch,
    now: i64,
) -> Option<Layout> {
    let f0 = l0.folders.get(folder_id)?;
    let mut raw = serde_json::to_value(f0).ok()?;
    patch.apply(raw.as_object_mut()?);
    let f = normalize_folder(folder_id, &raw, &f0.name)?;
    let (holds, temp, fence) =
        (holds_children(&f), f.kind == Some(GroupKind::Temp), f.display == Some(GroupDisplay::Fence));
    let display_changed = f.display != f0.display;
    let mut l = l0.clone();
    l.folders.insert(folder_id.to_string(), f);

    if !holds && !f0.children.is_empty() {
        let kids = &f0.children;
        match locate(&l, folder_id) {
            Some(Location::Folder { folder_id: parent, index }) => insert_mut(&mut l, &parent, kids, Some(index + 1)),
            loc => {
                let mut occ = occupancy(&l, &[]);
                for id in kids {
                    let pl = match &loc {
                        Some(Location::Desktop(at)) => nearest_free(&occ, grids, &with_span(at, 1, 1)),
                        _ => first_on_primary(&occ, grids, (1, 1)),
                    };
                    put(&mut l, &mut occ, id, pl);
                }
            }
        }
        let from = kids.iter().map(|k| (k.as_str(), folder_id)).collect();
        note_membership(&mut l, kids, &from, now);
    }
    if temp {
        start_clock(l.folders.get_mut(folder_id)?, now);
    }

    if let Some(pl) = l.placements.get(folder_id).filter(|_| display_changed) {
        if fence && !is_spanned(pl) {
            let occ = occupancy(&l, &[folder_id.to_string()]);
            let sizes = [DEFAULT_FENCE_SIZE, (2, 2), (2, 1)];
            let mut fits = sizes.iter().map(|(w, h)| with_span(pl, *w, *h));
            if let Some(fit) = fits.find(|next| can_place(&occ, grids, next, None)) {
                l.placements.insert(folder_id.to_string(), fit);
            }
        } else if !fence && is_spanned(pl) {
            let one = with_span(pl, 1, 1);
            l.placements.insert(folder_id.to_string(), one);
        }
    }
    Some(l)
}

/// A temp group's arrival times: kept for its children, `now` for those without one.
fn start_clock(f: &mut VirtualFolder, now: i64) {
    let old = f.added.take().unwrap_or_default();
    let added: Map<i64> = f.children.iter().map(|c| (c.clone(), old.get(c).copied().unwrap_or(now))).collect();
    f.added = Some(added).filter(|a| !a.is_empty());
}

/// Resize a desktop entry's block (top-left cell stays). None (refused) when the block would leave
/// the grid or cover another entry, or already has that size.
pub fn resize_span(l0: &Layout, grids: &GridMap, id: &str, w: i32, h: i32) -> Option<Layout> {
    let pl = l0.placements.get(id)?;
    if !(1..=MAX_SPAN).contains(&w) || !(1..=MAX_SPAN).contains(&h) || span_of(pl) == (w, h) {
        return None;
    }
    let next = with_span(pl, w, h);
    if !can_place(&occupancy(l0, &[]), grids, &next, Some(id)) {
        return None;
    }
    let mut l = l0.clone();
    l.placements.insert(id.to_string(), next);
    Some(l)
}

// ---------------------------------------------------------------- headings

/// A heading's fields; None = the default on a new heading, unchanged on an existing one.
#[derive(Clone, Debug, Default)]
pub struct HeadingPatch {
    pub text: Option<String>,
    pub style: Option<HeadingStyle>,
    pub align: Option<HeadingAlign>,
    pub underline: Option<bool>,
}

impl HeadingPatch {
    fn apply(&self, h: &mut Heading) {
        if let Some(text) = &self.text {
            h.text = cut_text(text);
        }
        h.style = self.style.unwrap_or(h.style);
        h.align = self.align.unwrap_or(h.align);
        h.underline = self.underline.or(h.underline).filter(|u| *u);
    }
}

/// Put a new heading / divider on the desktop at `placement` (its w × h), or the nearest free spot.
/// Returns the layout and the new heading's id.
pub fn create_heading_at(
    l0: &Layout,
    grids: &GridMap,
    init: &HeadingPatch,
    placement: &Placement,
) -> (Layout, String) {
    let mut l = l0.clone();
    let id = new_heading_id();
    let mut heading = Heading {
        id: id.clone(),
        text: String::new(),
        style: HeadingStyle::Title,
        align: HeadingAlign::Left,
        underline: None,
    };
    init.apply(&mut heading);
    l.headings.insert(id.clone(), heading);
    let (w, h) = span_of(placement);
    let want = match grids.get(&placement.m).or_else(|| primary_grid(grids)) {
        Some(g) => Placement {
            m: g.monitor_id.clone(),
            ..with_span(placement, w.max(1).min(g.cols), h.max(1).min(g.rows))
        },
        None => with_span(placement, w, h),
    };
    let pl = place_at_or_near(&occupancy(&l, &[]), grids, want);
    l.placements.insert(id.clone(), pl);
    (l, id)
}

/// None when there is no such heading.
pub fn remove_heading(l0: &Layout, id: &str) -> Option<Layout> {
    if !l0.headings.contains_key(id) && !l0.placements.contains_key(id) {
        return None;
    }
    let mut l = l0.clone();
    l.headings.shift_remove(id);
    l.placements.shift_remove(id);
    l.home.shift_remove(id);
    Some(l)
}

/// None when there is no such heading.
pub fn set_heading(l0: &Layout, id: &str, patch: &HeadingPatch) -> Option<Layout> {
    if !l0.headings.contains_key(id) {
        return None;
    }
    let mut l = l0.clone();
    patch.apply(l.headings.get_mut(id)?);
    Some(l)
}

pub fn set_heading_text(l0: &Layout, id: &str, text: &str) -> Option<Layout> {
    set_heading(l0, id, &HeadingPatch { text: Some(text.to_string()), ..Default::default() })
}

/// Set an item's own name / icon: None leaves the field, `Some("")` clears it.
pub fn set_custom(l0: &Layout, id: &str, name: Option<&str>, icon: Option<&str>) -> Layout {
    let mut l = l0.clone();
    let mut cur = l.custom.get(id).cloned().unwrap_or_default();
    let filled = |s: &str| Some(s.to_string()).filter(|s| !s.is_empty());
    if let Some(name) = name {
        cur.name = filled(name);
    }
    if let Some(icon) = icon {
        cur.icon = filled(icon);
    }
    if cur == Custom::default() {
        l.custom.shift_remove(id);
    } else {
        l.custom.insert(id.to_string(), cur);
    }
    l
}

fn move_key<T>(rec: &mut Map<T>, from: &str, to: &str) -> bool {
    match rec.shift_remove(from) {
        Some(v) => {
            rec.insert(to.to_string(), v);
            true
        }
        None => false,
    }
}

/// Rename ids (from, to) everywhere (file renamed on disk). None when none of them is in the layout.
pub fn remap_ids(l0: &Layout, renames: &[(String, String)]) -> Option<Layout> {
    let mut touched = false;
    let mut l = l0.clone();
    for (from, to) in renames.iter().filter(|(from, to)| from != to) {
        touched |= move_key(&mut l.placements, from, to);
        touched |= move_key(&mut l.custom, from, to);
        touched |= move_key(&mut l.home, from, to);
        touched |= move_key(&mut l.usage, from, to);
        for f in l.folders.values_mut() {
            if let Some(added) = &mut f.added {
                touched |= move_key(added, from, to);
            }
            for list in [Some(&mut f.children), f.exclude.as_mut()].into_iter().flatten() {
                if let Some(id) = list.iter_mut().find(|id| *id == from) {
                    *id = to.clone();
                    touched = true;
                }
            }
        }
    }
    touched.then_some(l)
}

/// Fill cells in column-major order, page after page, with `ids` (1 × 1 entries), skipping the
/// cells covered by `fixed` entries, which keep theirs.
fn flow_around(l: &mut Layout, g: &GridInfo, ids: &[String], fixed: &[String]) {
    let mut occ = Occupancy::new();
    for id in fixed {
        if let Some(pl) = l.placements.get(id) {
            mark(&mut occ, pl, id);
        }
    }
    let per = i64::from(g.cols) * i64::from(g.rows);
    let cells = (0_i64..).map(|i| {
        let (c, r) = from_order_index(g, i % per);
        Placement::new(&g.monitor_id, (i / per) as i32, c, r)
    });
    for (id, pl) in ids.iter().zip(cells.filter(|pl| is_free(&occ, pl, None))) {
        l.placements.insert(id.clone(), pl);
    }
}

/// The entries of a monitor that are re-flowed and the ones that keep their cells.
fn split_monitor(l: &Layout, monitor_id: &str) -> (Vec<String>, Vec<String>) {
    let ids = l.placements.iter().filter(|(_, pl)| pl.m == monitor_id).map(|(id, _)| id.clone());
    ids.partition(|id| !is_anchored(l, id))
}

/// Re-flow the top-level items of every monitor without gaps (keeps order); fences and headings
/// stay. Of two entries on one cell, the one in `priority` goes first.
pub fn auto_arrange(l0: &Layout, grids: &GridMap, priority: &[String]) -> Layout {
    let mut l = l0.clone();
    for g in grids.values() {
        let (mut flow, fixed) = split_monitor(&l, &g.monitor_id);
        let per = i64::from(g.cols) * i64::from(g.rows);
        flow.sort_by_cached_key(|id| {
            let pl = &l.placements[id];
            (i64::from(pl.p) * per + order_index(g, pl.c, pl.r), !priority.contains(id))
        });
        flow_around(&mut l, g, &flow, &fixed);
    }
    l
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SortKey {
    Name,
    Type,
    Date,
    Size,
}

/// What `sort_monitor` compares; a lower `group` always comes first.
#[derive(Clone, Debug, Default)]
pub struct SortInfo {
    pub name: String,
    pub ext: String,
    pub modified: u64,
    pub size: u64,
    pub group: i32,
}

/// Sort a monitor's icons; fences and headings keep their cells, the icons flow around them.
/// `compare` orders names and extensions. None when the monitor has no grid.
pub fn sort_monitor(
    l0: &Layout,
    grids: &GridMap,
    monitor_id: &str,
    key: SortKey,
    info: &dyn Fn(&str) -> SortInfo,
    compare: &dyn Fn(&str, &str) -> Ordering,
) -> Option<Layout> {
    let g = grids.get(monitor_id)?;
    let mut l = l0.clone();
    let (ids, fixed) = split_monitor(&l, monitor_id);
    // Binary insertion instead of `sort_by`, which may panic when `compare` is not a strict order
    // (Windows' name order isn't always one). Equal entries keep their order.
    let mut sorted: Vec<(String, SortInfo)> = Vec::with_capacity(ids.len());
    for id in ids {
        let b = info(&id);
        let at = sorted.partition_point(|(_, a)| {
            let by_key = match key {
                SortKey::Name => Ordering::Equal,
                SortKey::Type => compare(&a.ext, &b.ext),
                SortKey::Date => b.modified.cmp(&a.modified),
                SortKey::Size => b.size.cmp(&a.size),
            };
            let order = a.group.cmp(&b.group).then(by_key).then_with(|| compare(&a.name, &b.name));
            order != Ordering::Greater
        });
        sorted.insert(at, (id, b));
    }
    let ids: Vec<String> = sorted.into_iter().map(|(id, _)| id).collect();
    flow_around(&mut l, g, &ids, &fixed);
    Some(l)
}

// ---------------------------------------------------------------- reconciliation

/// Bring the layout in line with the real item list and the current monitors:
/// forget vanished items (remembering where they were), place new ones, repair
/// collisions / out-of-grid cells / missing monitors / broken folder trees.
/// Headings are kept while they are in `headings`; fences and headings win collisions.
/// `pending`: the cells new items are wanted at. Without any monitor the layout stays as it is.
pub fn reconcile(
    l0: &Layout,
    items: &[DesktopItem],
    grids: &GridMap,
    pending: Option<&HashMap<String, Placement>>,
    now: i64,
) -> Layout {
    let mut l = l0.clone();
    let Some(pg) = primary_grid(grids) else { return l };
    let item_ids: HashSet<&str> = items.iter().map(|i| i.id.as_str()).collect();
    let exists = |l: &Layout, id: &str| {
        if is_folder_id(id) {
            l.folders.contains_key(id)
        } else if is_heading_id(id) {
            l.headings.contains_key(id)
        } else {
            item_ids.contains(id)
        }
    };

    // 1. vanished items -> remembered (headings only live on the grid; frequent / live groups hold nothing)
    let gone: Vec<String> = l.placements.keys().filter(|id| !exists(&l, id)).cloned().collect();
    for id in gone {
        let placement = l.placements.shift_remove(&id);
        if !is_folder_id(&id) && !is_heading_id(&id) {
            l.remembered.insert(id, Remembered { at: now, placement, ..Default::default() });
        }
    }
    for i in 0..l.folders.len() {
        let children = std::mem::take(&mut l.folders[i].children);
        if !holds_children(&l.folders[i]) {
            continue;
        }
        let mut kept = Vec::with_capacity(children.len());
        for (index, c) in children.into_iter().enumerate() {
            if is_heading_id(&c) {
                continue;
            }
            if exists(&l, &c) {
                kept.push(c);
            } else if !is_folder_id(&c) {
                let folder = Some(l.folders[i].id.clone());
                l.remembered.insert(c, Remembered { at: now, folder, index: Some(index), placement: None });
            }
        }
        l.folders[i].children = kept;
    }

    // 2. single membership + break cycles (walk from the desktop)
    let mut seen: HashSet<String> = l.placements.keys().cloned().collect();
    let top: Vec<String> = l.placements.keys().filter(|id| is_folder_id(id)).cloned().collect();
    for id in &top {
        claim_children(&mut l, id, &mut seen);
    }
    // folders still unreached are orphans; their subtree is walked when placed below
    let orphans: Vec<String> = l.folders.keys().filter(|id| !seen.contains(*id)).cloned().collect();

    // 3a. items the screen pushed away go back home once their cell exists again
    restore_homes(&mut l, grids);

    // 3b. fix monitor / bounds / collisions (fences and headings first: icons make way)
    let mut occ = Occupancy::new();
    let mut fix: Vec<String> = Vec::new();
    let mut sorted: Vec<(&String, &Placement)> = l.placements.iter().collect();
    sorted.sort_by_cached_key(|(id, pl)| (!is_anchored(&l, id), pl.p, pl.c, pl.r));
    for (id, pl) in sorted {
        if !grids.get(&pl.m).is_some_and(|g| span_in_bounds(g, pl)) {
            // the screen can't show this cell right now: remember it, show the item nearby
            if !l.home.contains_key(id) {
                l.home.insert(id.clone(), Home { placement: pl.clone(), at: now });
            }
            fix.push(id.clone());
        } else if !is_free(&occ, pl, None) {
            fix.push(id.clone());
        } else {
            mark(&mut occ, pl, id);
        }
    }
    for id in &fix {
        let pl = &l.placements[id];
        let g = grids.get(&pl.m).unwrap_or(pg);
        let (w, h) = (pl.cols().min(g.cols), pl.rows().min(g.rows));
        let at = Placement::new(&g.monitor_id, pl.p, pl.c.min(g.cols - w), pl.r.min(g.rows - h));
        let np = nearest_free(&occ, grids, &with_span(&at, w, h));
        put(&mut l, &mut occ, id, np);
    }

    // 4. place orphans, new items and headings that lost their place
    let mut placer = Placer { grids, pending, now, occ, seen };
    for id in &orphans {
        if !placer.seen.contains(id) {
            placer.place(&mut l, id);
            claim_children(&mut l, id, &mut placer.seen);
        }
    }
    let headings: Vec<String> = l.headings.keys().cloned().collect();
    for id in items.iter().map(|i| &i.id).chain(&headings) {
        if !placer.seen.contains(id) {
            placer.place(&mut l, id);
        }
    }
    let seen = placer.seen;

    // 5. prune memory
    l.remembered.retain(|id, m| now.saturating_sub(m.at) <= REMEMBER_MS && !seen.contains(id));
    let placements = &l.placements;
    l.home.retain(|id, h| {
        // gone from the desktop (put in a folder), or waited too long
        let in_folder = seen.contains(id) && !placements.contains_key(id);
        !in_folder && now.saturating_sub(h.at) <= HOME_MS
    });
    // 6. group bookkeeping: temp arrival times, smart exclusions and usage of things that still exist
    let folder_ids: HashSet<String> = l.folders.keys().cloned().collect();
    let remembered = &l.remembered;
    let known =
        |id: &String| item_ids.contains(id.as_str()) || remembered.contains_key(id) || folder_ids.contains(id);
    for f in l.folders.values_mut() {
        if f.kind == Some(GroupKind::Temp) {
            start_clock(f, now);
        } else {
            f.added = None;
        }
        if let Some(exclude) = &mut f.exclude {
            exclude.retain(known);
            if exclude.is_empty() {
                f.exclude = None;
            }
        }
    }
    l.usage.retain(|id, _| known(id));
    l
}

/// Walk a group's tree: a child already in `seen` is dropped (it belongs elsewhere, or the tree has
/// a cycle), the others join `seen`. `root` itself is in `seen` already. A stack instead of
/// recursion: a damaged file may nest very deep.
fn claim_children(l: &mut Layout, root: &str, seen: &mut HashSet<String>) {
    let mut stack = vec![root.to_string()];
    while let Some(id) = stack.pop() {
        if let Some(f) = l.folders.get_mut(&id) {
            f.children.retain(|c| seen.insert(c.clone()));
            stack.extend(f.children.iter().rev().filter(|c| is_folder_id(c)).cloned());
        }
    }
}

/// Places the entries that are nowhere in the layout yet.
struct Placer<'a> {
    grids: &'a GridMap,
    pending: Option<&'a HashMap<String, Placement>>,
    now: i64,
    occ: Occupancy,
    seen: HashSet<String>,
}

impl Placer<'_> {
    /// Back to where it was before it vanished, else the wanted cell, else the first free one.
    fn place(&mut self, l: &mut Layout, id: &str) {
        self.seen.insert(id.to_string());
        let mem = l.remembered.shift_remove(id).filter(|m| self.now.saturating_sub(m.at) < REMEMBER_MS);
        if let Some(mem) = mem {
            let folder = mem.folder.filter(|f| f != id && self.seen.contains(f) && accepts_drops(l.folders.get(f)));
            if let Some(folder) = folder {
                insert_mut(l, &folder, &[id.to_string()], mem.index);
                return;
            }
            if let Some(pl) = mem.placement.filter(|pl| can_place(&self.occ, self.grids, pl, None)) {
                put(l, &mut self.occ, id, pl);
                return;
            }
        }
        let want = self.pending.and_then(|p| p.get(id)).filter(|want| self.grids.contains_key(&want.m));
        let pl = match want {
            Some(want) => nearest_free(&self.occ, self.grids, &with_span(want, 1, 1)),
            None => first_on_primary(&self.occ, self.grids, (1, 1)),
        };
        put(l, &mut self.occ, id, pl);
    }
}

/// Move displaced entries back to their home block when it is visible and free.
fn restore_homes(l: &mut Layout, grids: &GridMap) {
    let mut going: Vec<(String, Home)> = l
        .home
        .iter()
        .filter(|(id, _)| l.placements.contains_key(*id))
        .filter(|(_, h)| grids.get(&h.placement.m).is_some_and(|g| span_in_bounds(g, &h.placement)))
        .map(|(id, h)| (id.clone(), h.clone()))
        .collect();
    if going.is_empty() {
        return;
    }
    // cells taken by entries that stay where they are
    let mut taken = {
        let ids: HashSet<&String> = going.iter().map(|(id, _)| id).collect();
        let mut taken = Occupancy::new();
        for (id, pl) in l.placements.iter().filter(|(id, _)| !ids.contains(id)) {
            mark(&mut taken, pl, id);
        }
        taken
    };
    going.sort_by_key(|(_, h)| h.at);
    for (id, home) in going {
        // someone put something there meanwhile: stay displaced
        if is_free(&taken, &home.placement, None) {
            put(l, &mut taken, &id, home.placement);
            l.home.shift_remove(&id);
        }
    }
    // entries that could not go home keep their current cell (step 3b repairs any clash)
}

/// After a user action: items the user moved (or resized) have a new home of their choosing,
/// so forget where the screen had pushed them from. None when there is nothing to forget.
pub fn forget_homes(before: &Layout, after: &Layout) -> Option<Layout> {
    let stayed = |id: &String| {
        let pl = after.placements.get(id);
        pl.is_some() && pl == before.placements.get(id)
    };
    if after.home.keys().all(stayed) {
        return None;
    }
    let mut l = after.clone();
    l.home.retain(|id, _| stayed(id));
    Some(l)
}

/// A monitor's grid got more or fewer cells because the icon size changed. Cells keep their
/// index, so a row's trailing run (the icons after its last empty cell, when that run starts in the
/// right half) slides by the column difference to stay against the right edge; columns do the same
/// for the bottom edge. Full rows / columns never split. A block spanning several rows (columns)
/// slides only when it is in the sliding run of every one of them; otherwise it stays and so do
/// those runs. Overlaps after a shrink go to reconcile. None when nothing moves.
pub fn anchor_to_edges(l: &Layout, from: &GridMap, to: &GridMap) -> Option<Layout> {
    let mut next = l.placements.clone();
    let columns = slide(&mut next, from, to, Axis::Columns);
    let rows = slide(&mut next, from, to, Axis::Rows);
    (columns || rows).then(|| Layout { placements: next, ..l.clone() })
}

#[derive(Clone, Copy, PartialEq)]
enum Axis {
    Columns,
    Rows,
}

impl Axis {
    /// (first cell, cells covered) along this axis.
    fn along(self, pl: &Placement) -> (i32, i32) {
        if self == Axis::Columns {
            (pl.c, pl.cols())
        } else {
            (pl.r, pl.rows())
        }
    }
    fn across(self, pl: &Placement) -> (i32, i32) {
        let other = if self == Axis::Columns { Axis::Rows } else { Axis::Columns };
        other.along(pl)
    }
    fn len(self, g: &GridInfo) -> i32 {
        if self == Axis::Columns {
            g.cols
        } else {
            g.rows
        }
    }
}

/// One row (or column) of a page whose length changes; entries are indexes into the placements.
struct Line {
    entries: Vec<usize>,
    used: HashSet<i32>,
    len: i32,
    /// by how many cells the length changes
    d: i32,
    /// first cell of the trailing run
    start: i32,
    ok: bool,
}

/// One pass of `anchor_to_edges`; true when something moved.
fn slide(next: &mut Map<Placement>, from: &GridMap, to: &GridMap, axis: Axis) -> bool {
    let mut lines: Map<Line> = Map::new();
    // each entry with the lines it is in
    let mut lines_of: Vec<(usize, Vec<usize>)> = Vec::new();
    for (entry, pl) in next.values().enumerate() {
        let (Some(a), Some(b)) = (from.get(&pl.m), to.get(&pl.m)) else { continue };
        let (len, new_len) = (axis.len(a), axis.len(b));
        let (at, size) = axis.along(pl);
        // the column pass may already have moved an icon past the old width: only this axis is checked
        if len == new_len || at < 0 || at + size > len {
            continue;
        }
        let (cross, count) = axis.across(pl);
        let mut mine = Vec::new();
        for k in 0..count {
            let slot = lines.entry(format!("{}|{}|{}", pl.m, pl.p, cross + k));
            mine.push(slot.index());
            let line = slot.or_insert_with(|| Line {
                entries: Vec::new(),
                used: HashSet::new(),
                len,
                d: new_len - len,
                start: 0,
                ok: false,
            });
            line.entries.push(entry);
            line.used.extend(at..at + size);
        }
        lines_of.push((entry, mine));
    }
    for line in lines.values_mut() {
        let gap = (0..line.len).rev().find(|x| !line.used.contains(x)).unwrap_or(-1);
        line.start = gap + 1;
        line.ok = gap >= 0 && line.start < line.len && 2 * line.start > line.len - 1;
        // shrinking: only slide into cells that are free
        if line.d < 0 && (line.start + line.d..line.start).any(|x| x < 0 || line.used.contains(&x)) {
            line.ok = false;
        }
    }
    let in_run = |next: &Map<Placement>, entry: usize, line: &Line| axis.along(&next[entry]).0 >= line.start;
    loop {
        let mut again = false;
        for (entry, mine) in &lines_of {
            let slides = |line: &Line| line.ok && in_run(next, *entry, line);
            if mine.len() < 2 || mine.iter().all(|i| slides(&lines[*i])) {
                continue;
            }
            for i in mine {
                if slides(&lines[*i]) {
                    lines[*i].ok = false;
                    again = true;
                }
            }
        }
        if !again {
            break;
        }
    }
    let mut moved = HashSet::new();
    for line in lines.values().filter(|line| line.ok) {
        for entry in &line.entries {
            if moved.contains(entry) || !in_run(next, *entry, line) {
                continue;
            }
            match axis {
                Axis::Columns => next[*entry].c += line.d,
                Axis::Rows => next[*entry].r += line.d,
            }
            moved.insert(*entry);
        }
    }
    !moved.is_empty()
}

/// An icon's position on the real Windows desktop (screen px).
#[derive(Clone, Debug, PartialEq)]
pub struct WindowsIcon {
    pub id: String,
    pub x: f64,
    pub y: f64,
}

/// First-run import of the Windows desktop icon positions. `spacing` = Windows' icon spacing in px.
pub fn import_windows_layout(
    l0: &Layout,
    spacing: Option<(f64, f64)>,
    icons: &[WindowsIcon],
    env: &Environment,
    grids: &GridMap,
    items: &[DesktopItem],
) -> Layout {
    let mut l = l0.clone();
    let item_ids: HashSet<&str> = items.iter().map(|i| i.id.as_str()).collect();
    let mut occ = occupancy(&l, &[]);
    let scale = if env.scale_factor == 0.0 { 1.0 } else { env.scale_factor };
    let inside = |m: &MonitorInfo, it: &WindowsIcon| {
        let within = |v: f64, from: i32, len: i32| v >= f64::from(from) && v < f64::from(from) + f64::from(len);
        within(it.x, m.bounds.x, m.bounds.width) && within(it.y, m.bounds.y, m.bounds.height)
    };
    let mut late: Vec<(&str, Placement)> = Vec::new();
    let mut sorted: Vec<&WindowsIcon> = icons.iter().collect();
    sorted.sort_by(|a, b| a.x.total_cmp(&b.x).then(a.y.total_cmp(&b.y)));
    for it in sorted {
        if !item_ids.contains(it.id.as_str()) || l.placements.contains_key(&it.id) {
            continue;
        }
        let mon = env
            .monitors
            .iter()
            .find(|m| inside(m, it))
            .or_else(|| env.monitors.iter().find(|m| m.primary))
            .or_else(|| env.monitors.first());
        let Some((mon, g)) = mon.and_then(|mon| Some((mon, grids.get(&mon.id)?))) else { continue };
        let (sx, sy) = spacing.map_or((g.cell_w, g.cell_h), |(x, y)| (x / scale, y / scale));
        let cell = |v: f64, work: i32, size: f64| {
            round_half_up((v - f64::from(work)) / scale / size).clamp(0.0, MAX_INDEX) as i32
        };
        let (c, r) = (cell(it.x, mon.work.x, sx), cell(it.y, mon.work.y, sy));
        // Windows has one page; overflow columns go to following pages.
        let want = Placement::new(&g.monitor_id, c / g.cols, c % g.cols, r.min(g.rows - 1));
        if r < g.rows && is_free(&occ, &want, None) {
            put(&mut l, &mut occ, &it.id, want);
        } else {
            late.push((&it.id, want));
        }
    }
    for (id, want) in late {
        let pl = nearest_free(&occ, grids, &want);
        put(&mut l, &mut occ, id, pl);
    }
    l.imported_from_windows = true;
    l
}

#[cfg(test)]
mod tests {
    use super::super::blocks::create_fence_at;
    use super::*;
    use serde_json::json;

    const A: &str = "c:\\users\\u\\desktop\\a.lnk";
    const B: &str = "c:\\users\\u\\desktop\\b.lnk";
    const C: &str = "c:\\users\\u\\desktop\\c.lnk";
    const D: &str = "c:\\users\\u\\desktop\\d.lnk";
    const ALL: [&str; 4] = [A, B, C, D];
    const FENCE: &str = "v:fence";
    const NOW: i64 = 1_800_000_000_000;

    fn env() -> Environment {
        // 40 px icons: the 13-column grid these tests were written for
        test_env((1000, 640), (1000, 600), 40)
    }
    fn grids() -> GridMap {
        compute_grids(&env(), &default_settings())
    }
    /// The same monitor at a smaller resolution: fewer columns and rows.
    fn small_grids() -> GridMap {
        compute_grids(&test_env((400, 340), (400, 300), 40), &default_settings())
    }
    fn other_grids() -> GridMap {
        let mut env = env();
        env.monitors[0].id = "M2".into();
        compute_grids(&env, &default_settings())
    }
    fn g() -> GridInfo {
        grids()["M1"].clone()
    }
    fn sized(cols: i32, rows: i32) -> GridMap {
        GridMap::from([("M1".to_string(), GridInfo { cols, rows, ..g() })])
    }

    fn item(id: &str) -> DesktopItem {
        DesktopItem {
            id: id.into(),
            kind: "file",
            path: id.into(),
            parsing_name: id.into(),
            name: id.into(),
            ext: ".lnk".into(),
            is_shortcut: true,
            is_public: false,
            modified: 0,
            size: 0,
            icon_version: "1".into(),
            recycle_full: None,
        }
    }
    fn items_of(ids: &[&str]) -> Vec<DesktopItem> {
        ids.iter().map(|id| item(id)).collect()
    }
    fn items() -> Vec<DesktopItem> {
        items_of(&ALL)
    }

    fn at(c: i32, r: i32) -> Placement {
        Placement::new("M1", 0, c, r)
    }
    fn block(c: i32, r: i32, w: i32, h: i32) -> Placement {
        with_span(&at(c, r), w, h)
    }
    fn ids(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| s.to_string()).collect()
    }
    fn group(id: &str, children: &[&str]) -> VirtualFolder {
        VirtualFolder { id: id.into(), name: id.into(), children: ids(children), ..Default::default() }
    }
    fn heading(id: &str, text: &str) -> Heading {
        let (style, align) = (HeadingStyle::Title, HeadingAlign::Left);
        Heading { id: id.into(), text: text.into(), style, align, underline: None }
    }
    fn set_at(l: &mut Layout, id: &str, pl: Placement) {
        l.placements.insert(id.into(), pl);
    }
    fn with_placements(list: &[(&str, Placement)]) -> Layout {
        let placements = list.iter().map(|(id, pl)| (id.to_string(), pl.clone())).collect();
        Layout { placements, ..empty_layout() }
    }
    fn tidy(l: &Layout, grids: &GridMap) -> Layout {
        reconcile(l, &items(), grids, None, NOW)
    }
    fn base() -> Layout {
        tidy(&empty_layout(), &grids())
    }
    fn reload(l: &Layout) -> Layout {
        normalize_layout(&serde_json::to_value(l).unwrap(), "Group")
    }
    fn merge(l: &Layout, target: &str, list: &[&str]) -> (Layout, String) {
        merge_into_new_folder(l, target, &ids(list), "F", None, NOW).unwrap()
    }
    fn into(l: &Layout, list: &[&str], folder: &str, index: Option<usize>) -> Option<Layout> {
        move_into_folder(l, &ids(list), folder, index, NOW)
    }
    fn drop_at(l: &Layout, list: &[&str], target: Placement) -> Layout {
        move_to_cell(l, &grids(), &ids(list), list[0], &target, None, NOW)
    }
    fn to_desktop(l: &Layout, list: &[&str]) -> Layout {
        move_to_desktop(l, &grids(), &ids(list), None, NOW)
    }

    fn all_placed_once(l: &Layout, list: &[&str]) {
        let mut seen: HashMap<&str, u32> = HashMap::new();
        for id in l.placements.keys().chain(l.folders.values().flat_map(|f| &f.children)) {
            *seen.entry(id).or_default() += 1;
        }
        for id in list {
            assert_eq!(seen.get(id), Some(&1), "{id}");
        }
        let cells: HashSet<String> = l.placements.values().map(placement_key).collect();
        assert_eq!(cells.len(), l.placements.len());
    }
    fn disjoint(l: &Layout) {
        let keys: Vec<String> = l.placements.values().flat_map(covered_keys).collect();
        assert_eq!(keys.iter().collect::<HashSet<_>>().len(), keys.len());
    }
    fn no_overlap(l: &Layout, grids: &GridMap) {
        disjoint(l);
        for pl in l.placements.values() {
            assert!(span_in_bounds(&grids[&pl.m], pl), "{pl:?}");
        }
    }
    fn with_all<'a>(more: &[&'a str]) -> Vec<&'a str> {
        ALL.iter().copied().chain(more.iter().copied()).collect()
    }

    // ---------- anchor_to_edges

    #[test]
    fn keeps_icons_against_the_right_and_bottom_edges_when_the_grid_grows() {
        let l = with_placements(&[
            ("left", at(0, 0)),
            ("mid", at(4, 0)),
            ("right", at(9, 0)),
            ("bottom", at(0, 4)),
            ("corner", at(9, 4)),
        ]);
        let out = anchor_to_edges(&l, &sized(10, 5), &sized(12, 6)).unwrap();
        assert_eq!(out.placements["left"], at(0, 0));
        assert_eq!(out.placements["mid"], at(4, 0));
        assert_eq!(out.placements["right"], at(11, 0));
        assert_eq!(out.placements["bottom"], at(0, 5));
        assert_eq!(out.placements["corner"], at(11, 5));
    }

    #[test]
    fn moves_a_right_side_block_together_and_never_splits_a_full_row_or_column() {
        let mut l = empty_layout();
        for c in 0..10 {
            set_at(&mut l, &format!("top{c}"), at(c, 0));
        }
        for r in 1..5 {
            set_at(&mut l, &format!("col{r}"), at(0, r)); // column 0 is full
        }
        set_at(&mut l, "blockA", at(7, 2));
        set_at(&mut l, "blockB", at(8, 2));
        set_at(&mut l, "blockC", at(9, 2));
        let out = anchor_to_edges(&l, &sized(10, 5), &sized(11, 6)).unwrap();
        for c in 0..10 {
            assert_eq!(out.placements[&format!("top{c}")], at(c, 0));
        }
        for r in 1..5 {
            assert_eq!(out.placements[&format!("col{r}")], at(0, r));
        }
        assert_eq!(["blockA", "blockB", "blockC"].map(|id| out.placements[id].c), [8, 9, 10]);
    }

    #[test]
    fn slides_back_into_free_cells_when_the_grid_shrinks_otherwise_leaves_it_to_reconcile() {
        let free = with_placements(&[("a", at(0, 0)), ("b", at(9, 0))]);
        let free = anchor_to_edges(&free, &sized(10, 5), &sized(9, 5)).unwrap();
        assert_eq!(free.placements["b"], at(8, 0));
        let blocked = with_placements(&[("a", at(6, 0)), ("b", at(8, 0)), ("c", at(9, 0))]);
        // run [8, 9] would need cells 6..7 free for a shrink of 2; 6 is taken
        assert!(anchor_to_edges(&blocked, &sized(10, 5), &sized(8, 5)).is_none());
    }

    #[test]
    fn works_per_page_and_returns_none_when_nothing_changes() {
        let l = with_placements(&[("a", Placement::new("M1", 1, 9, 0))]);
        assert!(anchor_to_edges(&l, &sized(10, 5), &sized(10, 5)).is_none());
        let out = anchor_to_edges(&l, &sized(10, 5), &sized(12, 5)).unwrap();
        assert_eq!(out.placements["a"], Placement::new("M1", 1, 11, 0));
    }

    // ---------- reconcile

    #[test]
    fn places_new_items_column_major_from_the_top_left() {
        let l = base();
        assert_eq!(l.placements[A], at(0, 0));
        assert_eq!(l.placements[B], at(0, 1));
        all_placed_once(&l, &ALL);
    }

    #[test]
    fn repairs_collisions_and_out_of_grid_cells() {
        let l0 = with_placements(&[
            (A, at(2, 2)),
            (B, at(2, 2)),
            (C, at(99, 99)),
            (D, Placement::new("GONE", 0, 0, 0)),
        ]);
        let l = tidy(&l0, &grids());
        all_placed_once(&l, &ALL);
        no_overlap(&l, &grids());
        assert!(l.placements.values().all(|pl| pl.m == "M1"));
    }

    #[test]
    fn remembers_where_a_vanished_file_was_and_restores_it() {
        let l = drop_at(&base(), &[C], at(4, 3));
        let gone = reconcile(&l, &items_of(&[A, B, D]), &grids(), None, NOW);
        assert!(!gone.placements.contains_key(C));
        assert_eq!(gone.remembered[C].placement, Some(at(4, 3)));
        let back = tidy(&gone, &grids());
        assert_eq!(back.placements[C], at(4, 3));
        assert!(!back.remembered.contains_key(C));
    }

    #[test]
    fn remembers_folder_membership_too() {
        let (l, f) = merge(&base(), A, &[B, C]);
        let gone = reconcile(&l, &items_of(&[A, C, D]), &grids(), None, NOW);
        assert_eq!(gone.folders[&f].children, [A, C]);
        let back = tidy(&gone, &grids());
        assert_eq!(back.folders[&f].children, [A, B, C]);
    }

    #[test]
    fn breaks_folder_cycles_and_places_orphans() {
        let mut l0 = empty_layout();
        l0.folders.insert("v:1".into(), group("v:1", &["v:2", A]));
        l0.folders.insert("v:2".into(), group("v:2", &["v:1", B]));
        let l = tidy(&l0, &grids());
        all_placed_once(&l, &with_all(&["v:1", "v:2"]));
    }

    #[test]
    fn a_very_deep_folder_tree_is_no_problem() {
        let mut l0 = empty_layout();
        for i in 0..20_000 {
            let id = format!("v:{i}");
            l0.folders.insert(id.clone(), group(&id, &[&format!("v:{}", i + 1)]));
        }
        let l = tidy(&l0, &grids());
        assert_eq!(l.placements["v:0"], at(0, 0));
        assert_eq!(descendants(&l, "v:0").len(), 19_999);
        assert_eq!(folder_path(&l, "v:19999").len(), 20_000);
    }

    #[test]
    fn without_monitors_the_layout_stays_and_nothing_panics() {
        let (l, none) = (base(), GridMap::new());
        assert_eq!(tidy(&l, &none), l);
        assert_eq!(nearest_free(&Occupancy::new(), &none, &block(3, 2, 2, 1)), block(3, 2, 2, 1));
        all_placed_once(&move_to_cell(&l, &none, &ids(&[A]), A, &at(8, 1), None, NOW), &ALL);
        assert_eq!(auto_arrange(&l, &none, &[]), l);
    }

    // ---------- folders

    #[test]
    fn merging_puts_the_new_folder_where_the_target_was() {
        let l = base();
        let (n, f) = merge(&l, B, &[A]);
        assert_eq!(n.placements[&f], l.placements[B]);
        assert_eq!(n.folders[&f].children, [B, A]);
        assert!(!n.placements.contains_key(A));
        all_placed_once(&n, &with_all(&[&f]));
    }

    #[test]
    fn supports_unlimited_nesting_and_refuses_cycles() {
        let (l, outer) = merge(&base(), A, &[B]);
        let (l, inner) = merge(&l, B, &[C]);
        assert!(l.folders[&outer].children.contains(&inner));
        assert!(is_inside(&l, &inner, &outer));
        // outer into inner would be a cycle
        assert!(into(&l, &[&outer], &inner, None).is_none());
        let spot = FolderSpot::Folder { folder_id: &inner, index: None };
        let (l, deep) = create_folder_at(&l, &grids(), spot, "deep", None, &ids(&[D]), NOW);
        assert!(l.folders[&inner].children.contains(&deep));
        all_placed_once(&l, &with_all(&[&outer, &inner, &deep]));
    }

    #[test]
    fn reorders_inside_a_folder_using_the_post_removal_index() {
        let (l, f) = merge(&base(), A, &[B, C, D]);
        let l = into(&l, &[A], &f, Some(2)).unwrap();
        assert_eq!(l.folders[&f].children, [B, C, A, D]);
    }

    #[test]
    fn a_group_goes_once_its_last_item_leaves() {
        let (l, f) = merge(&base(), A, &[B]);
        let one = to_desktop(&l, &[B]);
        assert!(drop_emptied_groups(&l, &one, &grids(), NOW).is_none()); // one item left: stays
        let none = to_desktop(&one, &[A]);
        let out = drop_emptied_groups(&one, &none, &grids(), NOW).unwrap();
        assert!(!out.folders.contains_key(&f));
        assert!(!out.placements.contains_key(&f));
        all_placed_once(&out, &ALL);
    }

    #[test]
    fn keeps_a_new_empty_group_until_it_has_had_items_then_lets_it_go_like_any_other() {
        let spot = at(5, 5);
        let (made, f) = create_folder_at(&base(), &grids(), FolderSpot::Cell(&spot), "Yeni grup", None, &[], NOW);
        assert!(drop_emptied_groups(&base(), &made, &grids(), NOW).is_none()); // created empty: stays
        let filled = into(&made, &[A], &f, None).unwrap();
        let emptied = to_desktop(&filled, &[A]);
        assert!(!drop_emptied_groups(&filled, &emptied, &grids(), NOW).unwrap().folders.contains_key(&f));
    }

    #[test]
    fn keeps_an_emptied_fence() {
        let (l, f) = create_fence_at(&base(), &grids(), &at(4, 2), "Kutu", None);
        let filled = into(&l, &[A], &f, None).unwrap();
        let emptied = to_desktop(&filled, &[A]);
        assert!(emptied.folders.contains_key(&f));
        assert!(drop_emptied_groups(&filled, &emptied, &grids(), NOW).is_none());
    }

    #[test]
    fn removes_a_parent_that_only_held_the_emptied_group() {
        let (l, outer) = merge(&base(), A, &[B]);
        let (l, inner) = merge(&l, B, &[C]);
        let l = to_desktop(&l, &[A]); // outer: [inner], inner: [B, C]
        let after = to_desktop(&l, &[B, C]);
        let out = drop_emptied_groups(&l, &after, &grids(), NOW).unwrap();
        assert!(!out.folders.contains_key(&inner));
        assert!(!out.folders.contains_key(&outer));
        all_placed_once(&out, &ALL);
    }

    #[test]
    fn dissolving_moves_children_to_the_folders_place() {
        let (l, f) = merge(&base(), A, &[B]);
        let l = dissolve_folder(&l, &grids(), &f, NOW).unwrap();
        assert!(!l.folders.contains_key(&f));
        assert_eq!(l.placements[A], at(0, 0));
        all_placed_once(&l, &ALL);
    }

    #[test]
    fn taking_items_out_of_a_folder_puts_them_back_on_the_desktop() {
        let (l, f) = merge(&base(), A, &[B]);
        let l = move_to_desktop(&l, &grids(), &ids(&[B]), Some(&l.placements[&f]), NOW);
        assert_eq!(l.folders[&f].children, [A]);
        all_placed_once(&l, &with_all(&[&f]));
    }

    // ---------- moving on the desktop

    #[test]
    fn swaps_with_a_displaced_occupant() {
        let l = base();
        let (from, to) = (&l.placements[A], &l.placements[B]);
        let n = move_to_cell(&l, &grids(), &ids(&[A]), A, to, Some((B, from)), NOW);
        assert_eq!(&n.placements[A], to);
        assert_eq!(&n.placements[B], from);
    }

    #[test]
    fn keeps_relative_offsets_for_multi_selection() {
        let n = drop_at(&base(), &[A, B], at(5, 2)); // A r0, B r1
        assert_eq!(n.placements[A], at(5, 2));
        assert_eq!(n.placements[B], at(5, 3));
    }

    #[test]
    fn auto_arrange_removes_gaps() {
        let l = drop_at(&base(), &[D], at(6, 4));
        let n = auto_arrange(&l, &grids(), &[]);
        let mut cells: Vec<(i32, i32)> = n.placements.values().map(|pl| (pl.c, pl.r)).collect();
        cells.sort_unstable();
        assert_eq!(cells, [(0, 0), (0, 1), (0, 2), (0, 3)]);
    }

    #[test]
    fn auto_arrange_puts_a_priority_entry_before_the_one_on_its_cell() {
        let l = with_placements(&[(A, at(0, 0)), (B, at(2, 0)), (C, at(2, 0))]);
        let n = auto_arrange(&l, &grids(), &ids(&[C]));
        assert_eq!([A, C, B].map(|id| n.placements[id].r), [0, 1, 2]);
    }

    #[test]
    fn follows_renames() {
        let l = base();
        let z = "c:\\users\\u\\desktop\\z.lnk";
        let n = remap_ids(&l, &[(A.into(), z.into())]).unwrap();
        assert_eq!(n.placements[z], l.placements[A]);
        assert!(!n.placements.contains_key(A));
        assert!(remap_ids(&l, &[("nope".into(), z.into()), (A.into(), A.into())]).is_none());
    }

    // ---------- windows import

    #[test]
    fn maps_windows_icon_positions_to_cells() {
        let g = g();
        let icon = |id: &str, x, y| WindowsIcon { id: id.into(), x, y };
        let icons = [icon(A, 2.0, 2.0), icon(B, 2.0 + g.cell_w * 3.0, 2.0 + g.cell_h * 2.0)];
        let spacing = Some((g.cell_w, g.cell_h));
        let l = import_windows_layout(&empty_layout(), spacing, &icons, &env(), &grids(), &items());
        assert_eq!(l.placements[A], at(0, 0));
        assert_eq!(l.placements[B], at(3, 2));
        assert!(l.imported_from_windows);
    }

    // ---------- temporary screen changes (games changing resolution, monitor off)

    /// A at the far right, B at the bottom, C top-left, D middle
    fn spread() -> Layout {
        let g = g();
        let l = drop_at(&base(), &[A], at(g.cols - 1, 0));
        let l = drop_at(&l, &[B], at(2, g.rows - 1));
        drop_at(&l, &[D], at(6, 3))
    }

    #[test]
    fn puts_every_icon_back_exactly_where_it_was_when_the_screen_returns() {
        let original = spread();
        let shrunk = tidy(&original, &small_grids());
        no_overlap(&shrunk, &small_grids());
        all_placed_once(&shrunk, &ALL);
        let mut home: Vec<&str> = shrunk.home.keys().map(String::as_str).collect();
        home.sort_unstable();
        assert_eq!(home, [A, B, D]);

        let back = tidy(&shrunk, &grids());
        assert_eq!(back.placements, original.placements);
        assert!(back.home.is_empty());
    }

    #[test]
    fn survives_several_changes_in_a_row_and_a_save_load_in_between() {
        let original = spread();
        let l = reload(&tidy(&original, &small_grids()));
        let l = tidy(&l, &small_grids());
        let l = tidy(&l, &other_grids());
        let l = tidy(&l, &grids());
        assert_eq!(l.placements, original.placements);
        assert!(l.home.is_empty());
    }

    #[test]
    fn brings_icons_back_when_a_missing_monitor_returns() {
        let original = spread();
        let moved = tidy(&original, &other_grids());
        assert!(moved.placements.values().all(|pl| pl.m == "M2"));
        assert_eq!(tidy(&moved, &grids()).placements, original.placements);
    }

    #[test]
    fn keeps_the_users_choice_when_they_moved_a_pushed_icon_meanwhile() {
        let original = spread();
        let shrunk = tidy(&original, &small_grids());
        let after = move_to_cell(&shrunk, &small_grids(), &ids(&[A]), A, &at(1, 1), None, NOW);
        let moved = forget_homes(&shrunk, &after).unwrap();
        assert!(!moved.home.contains_key(A));
        assert!(moved.home.contains_key(B));
        assert!(forget_homes(&shrunk, &shrunk).is_none());
        let back = tidy(&moved, &grids());
        assert_eq!(back.placements[A], at(1, 1));
        assert_eq!(back.placements[B], original.placements[B]);
    }

    #[test]
    fn stays_put_without_overlapping_if_its_home_cell_got_taken() {
        let original = spread();
        let mut taken = tidy(&original, &small_grids());
        // something else now sits in A's home cell
        set_at(&mut taken, C, original.placements[A].clone());
        taken.home.shift_remove(C);
        let back = tidy(&taken, &grids());
        all_placed_once(&back, &ALL);
        assert_eq!(back.placements[C], original.placements[A]);
        assert!(back.home.contains_key(A));
    }

    #[test]
    fn forgets_homes_of_icons_put_into_folders_and_follows_renames() {
        let shrunk = tidy(&spread(), &small_grids());
        let (l, _) = merge(&shrunk, C, &[A]);
        let in_folder = tidy(&forget_homes(&shrunk, &l).unwrap(), &small_grids());
        assert!(!in_folder.home.contains_key(A));
        let b2 = "c:\\users\\u\\desktop\\b2.lnk";
        let renamed = remap_ids(&shrunk, &[(B.into(), b2.into())]).unwrap();
        assert_eq!(renamed.home[b2], shrunk.home[B]);
    }

    // ---------- per-folder look

    #[test]
    fn keeps_only_valid_look_overrides_and_clamps_them() {
        let raw = json!({ "opacity": 0, "blur": 99, "radius": -1, "preview": 4, "panelStyle": "android", "junk": 1 });
        let want = FolderLook {
            opacity: Some(0.0),
            blur: Some(40.0),
            radius: Some(0.0),
            panel_style: Some(FolderStyle::Android),
            ..Default::default()
        };
        assert_eq!(normalize_look(&raw), Some(want));
        assert_eq!(normalize_look(&json!({})), None);
        assert_eq!(normalize_look(&json!("x")), None);
    }

    #[test]
    fn a_look_is_stored_per_folder_survives_save_load_and_can_be_cleared() {
        let (l, f) = merge(&base(), A, &[B]);
        let look = FolderLook { opacity: Some(0.0), preview: Some(2), ..Default::default() };
        let loaded = reload(&set_folder_look(&l, &f, Some(&look)).unwrap());
        assert_eq!(loaded.folders[&f].look, Some(look));
        for empty in [None, Some(&FolderLook::default())] {
            assert_eq!(set_folder_look(&loaded, &f, empty).unwrap().folders[&f].look, None);
        }
        assert!(set_folder_look(&loaded, "v:none", None).is_none());
    }

    // ---------- normalizing the new layout fields

    /// A..D in column 0 (rows 0..3), a fence group at `pl`.
    fn fence_at(pl: Placement) -> Layout {
        let mut l = base();
        add_fence(&mut l, pl);
        l
    }
    /// The same with the fence over columns 2..4, rows 0..1.
    fn with_fence() -> Layout {
        fence_at(block(2, 0, 3, 2))
    }
    fn add_fence(l: &mut Layout, pl: Placement) {
        let fence = VirtualFolder { display: Some(GroupDisplay::Fence), ..group(FENCE, &[]) };
        l.folders.insert(FENCE.into(), fence);
        set_at(l, FENCE, pl);
    }

    #[test]
    fn cleans_group_kinds_displays_and_their_options() {
        let raw = json!({ "folders": {
            "v:s": {
                "name": "S", "color": null, "children": ["a", "h:x", "v:s"], "kind": "smart", "display": "fence",
                "rule": { "all": false, "conditions": [
                    { "field": "ext", "value": ["PNG", "*.jpg", ".png", "", 4] },
                    { "field": "name", "op": "contains", "value": "  rapor " },
                    { "field": "type", "value": "game" },
                    { "field": "age", "op": "olderThan", "days": 99999 },
                    { "field": "type", "value": "nope" },
                    { "field": "name", "op": "endsWith", "value": "x" },
                    { "field": "name", "op": "contains", "value": "   " },
                    null
                ] },
                "exclude": ["a", "a", 3, ""], "source": "", "limit": 99, "tempDays": 0, "added": { "a": 1 },
                "activeTab": "", "lock": { "method": "pin", "hash": "h", "salt": "s" }
            },
            "v:f": { "name": "F", "color": null, "children": ["b"], "kind": "frequent", "limit": 0.4, "source": "C:\\x" },
            "v:t": {
                "name": "T", "color": null, "children": ["c", "d"], "kind": "temp", "tempDays": 400,
                "added": { "c": 5, "d": "x", "zz": 3 }
            },
            "v:g": {
                "name": "G", "color": null, "children": [], "kind": "group", "display": "panel",
                "lock": { "method": "pin", "hash": null, "salt": null }
            },
            "v:h": {
                "name": "H", "color": null, "children": [], "lock": { "method": "hello", "hash": "h", "salt": null },
                "activeTab": "v:x"
            },
            "v:x": { "kind": "weird", "display": "weird", "rule": "x" },
            "nope": { "name": "not a group", "children": [] }
        } });
        let l = normalize_layout(&raw, "Group");
        let named = |id: &str, name: &str, children: &[&str]| VirtualFolder { name: name.into(), ..group(id, children) };
        let rule = SmartRule {
            all: false,
            conditions: vec![
                SmartCondition::Ext { value: ids(&[".png", ".jpg"]) },
                SmartCondition::Name { op: NameOp::Contains, value: "rapor".into() },
                SmartCondition::Type { value: SmartType::Game },
                SmartCondition::Age { op: AgeOp::OlderThan, days: 36500.0 },
            ],
        };
        let smart = VirtualFolder {
            kind: Some(GroupKind::Smart),
            display: Some(GroupDisplay::Fence),
            rule: Some(rule),
            exclude: Some(ids(&["a"])),
            limit: Some(50),
            temp_days: Some(1.0),
            lock: Some(GroupLock { method: LockMethod::Pin, hash: Some("h".into()), salt: Some("s".into()) }),
            ..named("v:s", "S", &["a"])
        };
        assert_eq!(l.folders["v:s"], smart);
        let frequent = VirtualFolder {
            kind: Some(GroupKind::Frequent),
            limit: Some(1),
            source: Some("C:\\x".into()),
            ..named("v:f", "F", &[])
        };
        assert_eq!(l.folders["v:f"], frequent);
        assert_eq!(l.folders["v:t"].temp_days, Some(365.0));
        assert_eq!(l.folders["v:t"].added, Some(Map::from([("c".to_string(), 5)])));
        assert_eq!(l.folders["v:g"], named("v:g", "G", &[]));
        let hello = GroupLock { method: LockMethod::Hello, hash: None, salt: None };
        assert_eq!(l.folders["v:h"].lock, Some(hello));
        assert_eq!(l.folders["v:h"].active_tab.as_deref(), Some("v:x"));
        assert_eq!(l.folders["v:x"], named("v:x", "Group", &[]));
        assert!(!l.folders.contains_key("nope"));
    }

    #[test]
    fn cleans_the_new_look_fields() {
        let raw = json!({
            "borderWidth": 9, "borderColor": "#fff", "shadow": -1, "gradient": true, "glow": 0.5, "openStyle": "flip"
        });
        let want = FolderLook {
            border_width: Some(4.0),
            border_color: Some("#fff".into()),
            shadow: Some(0.0),
            gradient: Some(true),
            glow: Some(0.5),
            open_style: Some(OpenStyle::Flip),
            ..Default::default()
        };
        assert_eq!(normalize_look(&raw), Some(want));
        let junk = json!({ "borderColor": "", "gradient": "yes", "openStyle": "explode", "glow": "x" });
        assert_eq!(normalize_look(&junk), None);
    }

    #[test]
    fn keeps_spans_only_when_larger_than_one_cell_headings_and_valid_usage() {
        let raw = json!({
            "placements": {
                "a": { "m": "M1", "p": 0, "c": 0, "r": 0, "w": 1, "h": 1 },
                "b": { "m": "M1", "p": 0, "c": 1, "r": 0, "w": 3, "h": 2 },
                "c": { "m": "M1", "p": 0, "c": 4, "r": 0, "w": 2.5, "h": 0 },
                "h:1": { "m": "M1", "p": 0, "c": 5, "r": 0, "w": 2 },
                "h:gone": { "m": "M1", "p": 0, "c": 6, "r": 0 }
            },
            "headings": {
                "h:1": { "id": "h:other", "text": "Oyunlar", "style": "divider", "align": "center" },
                "h:2": { "text": 5, "style": "x", "align": "x" },
                "bad": { "text": "x" }
            },
            "home": { "b": { "at": 1, "placement": { "m": "M1", "p": 0, "c": 9, "r": 0, "w": 3, "h": 2 } } },
            "usage": {
                "a": { "n": 3, "last": 10 }, "b": { "n": 0, "last": 1 }, "c": { "n": 2 }, "d": "x",
                "e": { "n": 2.6, "last": 4 }
            }
        });
        let l = normalize_layout(&raw, "Group");
        assert_eq!(l.placements["a"], at(0, 0));
        assert_eq!(l.placements["b"], block(1, 0, 3, 2));
        assert_eq!(l.placements["c"], at(4, 0));
        assert_eq!(l.placements["h:1"], block(5, 0, 2, 1));
        assert!(!l.placements.contains_key("h:gone"));
        assert_eq!(l.home["b"].placement, block(9, 0, 3, 2));
        let divider =
            Heading { style: HeadingStyle::Divider, align: HeadingAlign::Center, ..heading("h:1", "Oyunlar") };
        let want = [("h:1".to_string(), divider), ("h:2".to_string(), heading("h:2", ""))];
        assert_eq!(l.headings, Map::from(want));
        let usage = [("a".to_string(), Usage { n: 3, last: 10 }), ("e".to_string(), Usage { n: 3, last: 4 })];
        assert_eq!(l.usage, Map::from(usage));
    }

    #[test]
    fn bounds_usage_to_the_most_recently_used_entries() {
        let usage: serde_json::Map<String, Value> =
            (0..USAGE_MAX + 100).map(|i| (format!("x{i}"), json!({ "n": 1, "last": i }))).collect();
        let l = normalize_layout(&json!({ "usage": usage }), "Group");
        assert_eq!(l.usage.len(), USAGE_MAX);
        assert!(!l.usage.contains_key("x0"));
        assert!(l.usage.contains_key(&format!("x{}", USAGE_MAX + 99)));
    }

    #[test]
    fn survives_a_save_load_round_trip_unchanged() {
        let mut l = with_fence();
        let temp = VirtualFolder {
            color: Some("#f00".into()),
            kind: Some(GroupKind::Temp),
            display: Some(GroupDisplay::Stack),
            temp_days: Some(3.0),
            ..group("v:t", &[])
        };
        l.folders.insert("v:t".into(), temp);
        set_at(&mut l, "v:t", at(9, 0));
        l.headings.insert("h:1".into(), Heading { align: HeadingAlign::Center, ..heading("h:1", "Başlık") });
        set_at(&mut l, "h:1", block(6, 3, 4, 1));
        l.usage.insert(A.into(), Usage { n: 2, last: 5 });
        assert_eq!(reload(&l), l);
    }

    #[test]
    fn strange_values_follow_the_javascript_rules() {
        let long = "ş".repeat(199) + "😀x";
        let raw = json!({
            "folders": { "v:a": [], "v:b": { "source": "\u{feff} ", "children": "x", "kind": { "smart": null } } },
            "headings": { "h:1": { "text": long }, "h:2": null },
            "placements": [{ "m": "M1", "p": 0.0, "c": 1e15, "r": 2, "w": 1e9 }, { "m": "M1", "p": -1, "c": 0, "r": 0 }],
            "remembered": { "x": { "at": 1e300, "folder": "", "index": 2.5 }, "y": { "at": "1" } },
            "importedFromWindows": 1
        });
        let l = normalize_layout(&raw, "Grup");
        assert_eq!(l.folders["v:a"], VirtualFolder { name: "Grup".into(), ..group("v:a", &[]) });
        assert_eq!(l.folders["v:b"], VirtualFolder { name: "Grup".into(), ..group("v:b", &[]) });
        assert_eq!(l.headings["h:1"].text, "ş".repeat(199)); // never half an emoji
        assert_eq!(l.headings.len(), 1);
        assert_eq!(l.placements.len(), 1);
        assert_eq!(l.placements["0"], block(1_000_000_000, 2, 100, 1));
        let x = Remembered { at: 9_007_199_254_740_991, folder: Some("".into()), ..Default::default() };
        assert_eq!(l.remembered, Map::from([("x".to_string(), x)]));
        assert!(!l.imported_from_windows);
        for junk in [json!(null), json!(3), json!("x"), json!([1])] {
            assert_eq!(normalize_layout(&junk, "Grup"), empty_layout());
        }
    }

    // ---------- spans

    #[test]
    fn spans_cover_all_their_cells_in_the_occupancy_and_free_cell_search() {
        let occ = occupancy(&with_placements(&[(FENCE, block(0, 0, 3, 2))]), &[]);
        let gm = grids();
        assert_eq!(occ.len(), 6);
        assert_eq!(occ.get(&placement_key(&at(2, 1))).map(String::as_str), Some(FENCE));
        assert_eq!(first_free(&occ, &gm, "M1", 0, 0, (1, 1)), at(0, 2));
        assert_eq!(first_free(&occ, &gm, "M1", 0, 0, (2, 2)), block(0, 2, 2, 2));
        assert_eq!(nearest_free(&occ, &gm, &block(1, 1, 2, 2)), block(1, 2, 2, 2));
        assert!(can_place(&occ, &gm, &block(3, 0, 2, 2), None));
        assert!(!can_place(&occ, &gm, &block(2, 1, 2, 2), None));
        assert!(can_place(&occ, &gm, &block(2, 1, 2, 2), Some(FENCE)));
        assert!(!can_place(&occ, &gm, &block(g().cols - 1, 0, 2, 1), None));
    }

    #[test]
    fn an_icon_is_never_dropped_onto_the_cells_of_a_fence() {
        let n = drop_at(&with_fence(), &[A], at(3, 1));
        assert_eq!(n.placements[FENCE], block(2, 0, 3, 2));
        assert_eq!(n.placements[A], at(3, 2));
        no_overlap(&n, &grids());
    }

    #[test]
    fn a_fence_moves_as_a_block_and_never_covers_icons() {
        let l = with_fence();
        assert_eq!(drop_at(&l, &[FENCE], at(6, 2)).placements[FENCE], block(6, 2, 3, 2));
        // (0, 0) would cover A and B: the nearest spot where the whole block fits
        let n = drop_at(&l, &[FENCE], at(0, 0));
        assert_eq!(n.placements[FENCE], block(1, 0, 3, 2));
        no_overlap(&n, &grids());
    }

    #[test]
    fn keeps_offsets_for_a_selection_with_a_fence() {
        let n = drop_at(&with_fence(), &[FENCE, A], at(6, 2));
        assert_eq!(n.placements[FENCE], block(6, 2, 3, 2));
        assert_eq!(n.placements[A], at(4, 2));
        no_overlap(&n, &grids());
    }

    #[test]
    fn displaces_a_fence_only_to_a_spot_where_its_whole_block_fits() {
        let l = with_fence();
        let drop_a = |l: &Layout, to: Placement| {
            move_to_cell(l, &grids(), &ids(&[A]), A, &at(2, 0), Some((FENCE, &to)), NOW)
        };
        // the cell of A can't take a 3 x 2 block (B is below it): the fence stays, A goes next to it
        let blocked = drop_a(&l, at(0, 0));
        assert_eq!(blocked.placements[FENCE], block(2, 0, 3, 2));
        assert_eq!(blocked.placements[A], at(1, 0));
        no_overlap(&blocked, &grids());
        let away = drop_at(&l, &[A], at(8, 4));
        let swapped = drop_a(&away, at(8, 4));
        assert_eq!(swapped.placements[FENCE], block(8, 4, 3, 2));
        assert_eq!(swapped.placements[A], at(2, 0));
        no_overlap(&swapped, &grids());
    }

    #[test]
    fn resizes_only_into_free_cells_inside_the_grid() {
        let (l, gm) = (with_fence(), grids());
        assert_eq!(resize_span(&l, &gm, FENCE, 4, 2).unwrap().placements[FENCE], block(2, 0, 4, 2));
        assert_eq!(resize_span(&l, &gm, FENCE, 1, 1).unwrap().placements[FENCE], at(2, 0));
        assert!(resize_span(&l, &gm, FENCE, 3, 2).is_none());
        assert!(resize_span(&l, &gm, FENCE, 99, 2).is_none());
        assert!(resize_span(&l, &gm, FENCE, 0, 2).is_none());
        assert!(resize_span(&l, &gm, "nope", 2, 2).is_none());
        let blocked = drop_at(&l, &[A], at(5, 1));
        assert!(resize_span(&blocked, &gm, FENCE, 4, 2).is_none());
    }

    #[test]
    fn reconcile_keeps_the_cells_of_a_fence_and_moves_icons_out_of_them() {
        let mut l0 = with_placements(&[(A, at(0, 0))]);
        add_fence(&mut l0, block(0, 0, 2, 2));
        set_at(&mut l0, B, at(1, 1));
        let l = tidy(&l0, &grids());
        assert_eq!(l.placements[FENCE], block(0, 0, 2, 2));
        all_placed_once(&l, &with_all(&[FENCE]));
        no_overlap(&l, &grids());
    }

    #[test]
    fn a_fence_pushed_off_a_smaller_screen_comes_back_to_its_exact_block() {
        let original = fence_at(block(8, 2, 4, 3));
        let shrunk = tidy(&original, &small_grids());
        no_overlap(&shrunk, &small_grids());
        assert_eq!(shrunk.home[FENCE].placement, block(8, 2, 4, 3));
        let back = tidy(&shrunk, &grids());
        assert_eq!(back.placements, original.placements);
        assert!(back.home.is_empty());
    }

    #[test]
    fn a_fence_larger_than_the_screen_is_shown_smaller_and_restored_to_its_size() {
        let mut l0 = empty_layout();
        add_fence(&mut l0, block(7, 4, 6, 2));
        let shrunk = reconcile(&l0, &[], &small_grids(), None, NOW);
        assert_eq!(span_of(&shrunk.placements[FENCE]), (small_grids()["M1"].cols, 2));
        no_overlap(&shrunk, &small_grids());
        let back = reconcile(&reload(&shrunk), &[], &grids(), None, NOW);
        assert_eq!(back.placements[FENCE], block(7, 4, 6, 2));
    }

    #[test]
    fn an_icon_whose_home_is_now_covered_by_a_fence_stays_where_it_is() {
        let cols = g().cols;
        let mut original = base();
        set_at(&mut original, A, at(cols - 1, 0));
        let mut taken = tidy(&original, &small_grids());
        assert!(taken.home.contains_key(A));
        add_fence(&mut taken, block(cols - 2, 0, 2, 2));
        let back = tidy(&taken, &grids());
        assert_eq!(back.placements[FENCE], block(cols - 2, 0, 2, 2));
        assert!(back.home.contains_key(A));
        no_overlap(&back, &grids());
    }

    #[test]
    fn auto_arrange_and_sorting_flow_icons_around_fences_and_headings() {
        let mut l = fence_at(block(1, 0, 2, 2));
        l.headings.insert("h:1".into(), Heading { style: HeadingStyle::Divider, ..heading("h:1", "") });
        set_at(&mut l, "h:1", at(0, 3));
        set_at(&mut l, D, at(7, 5));
        set_at(&mut l, C, at(6, 5));
        let info = |id: &str| SortInfo { name: id.into(), ..Default::default() };
        let sorted = sort_monitor(&l, &grids(), "M1", SortKey::Name, &info, &|a, b| a.cmp(b)).unwrap();
        for n in [auto_arrange(&l, &grids(), &[]), sorted] {
            assert_eq!(n.placements[FENCE], block(1, 0, 2, 2));
            assert_eq!(n.placements["h:1"], at(0, 3));
            assert_eq!(ALL.map(|id| n.placements[id].clone()), [at(0, 0), at(0, 1), at(0, 2), at(0, 4)]);
            no_overlap(&n, &grids());
        }
    }

    #[test]
    fn sorts_by_group_then_key_then_name_and_survives_a_bad_comparison() {
        let l = base();
        let info = |id: &str| {
            let (name, ext, modified, size, group) = match id {
                A => ("x", "b", 1, 5, 1),
                B => ("y", "a", 2, 5, 1),
                C => ("z", "a", 3, 9, 1),
                _ => ("w", "c", 0, 0, 0),
            };
            SortInfo { name: name.into(), ext: ext.into(), modified, size, group }
        };
        let order = |key, compare: &dyn Fn(&str, &str) -> Ordering| {
            let n = sort_monitor(&l, &grids(), "M1", key, &info, compare).unwrap();
            let mut by_row: Vec<(i32, &str)> = ALL.iter().map(|id| (n.placements[*id].r, *id)).collect();
            by_row.sort_unstable();
            by_row.into_iter().map(|(_, id)| id).collect::<Vec<_>>()
        };
        let names = |a: &str, b: &str| a.cmp(b);
        assert_eq!(order(SortKey::Name, &names), [D, A, B, C]);
        assert_eq!(order(SortKey::Type, &names), [D, B, C, A]);
        assert_eq!(order(SortKey::Date, &names), [D, C, B, A]);
        assert_eq!(order(SortKey::Size, &names), [D, C, A, B]);
        assert_eq!(order(SortKey::Name, &|_, _| Ordering::Greater).len(), 4);
        assert!(sort_monitor(&l, &grids(), "nope", SortKey::Name, &info, &names).is_none());
    }

    #[test]
    fn headings_spans_and_fence_groups_are_anchored() {
        let mut l = fence_at(at(2, 0));
        l.headings.insert("h:1".into(), heading("h:1", ""));
        assert!(is_anchored(&l, FENCE));
        assert!(is_anchored(&l, "h:1"));
        assert!(!is_anchored(&l, A));
    }

    // ---------- anchor_to_edges with spans

    #[test]
    fn moves_a_fence_at_the_right_edge_as_a_block() {
        let l = with_placements(&[("f", block(8, 0, 2, 2)), ("a", at(0, 0))]);
        let out = anchor_to_edges(&l, &sized(10, 5), &sized(12, 5)).unwrap();
        assert_eq!(out.placements["f"], block(10, 0, 2, 2));
        assert_eq!(out.placements["a"], at(0, 0));
    }

    #[test]
    fn keeps_a_fence_and_the_runs_of_its_rows_when_one_of_its_rows_cannot_slide() {
        let mut l = with_placements(&[("f", block(8, 0, 2, 2)), ("seven", at(7, 0))]);
        for c in 0..8 {
            set_at(&mut l, &format!("full{c}"), at(c, 1)); // row 1 is full
        }
        assert!(anchor_to_edges(&l, &sized(10, 5), &sized(12, 5)).is_none());
    }

    #[test]
    fn slides_a_tall_block_down_with_the_bottom_edge() {
        let l = with_placements(&[("f", block(0, 3, 2, 2))]);
        let out = anchor_to_edges(&l, &sized(10, 5), &sized(10, 6)).unwrap();
        assert_eq!(out.placements["f"], block(0, 4, 2, 2));
    }

    #[test]
    fn slides_a_run_with_a_fence_in_it_together() {
        let l = with_placements(&[
            ("f", block(8, 0, 2, 2)),
            ("six", at(6, 0)),
            ("seven", at(7, 0)),
            ("x", at(5, 2)),
        ]);
        let out = anchor_to_edges(&l, &sized(10, 5), &sized(12, 5)).unwrap();
        no_overlap(&out, &sized(12, 5));
        assert_eq!(out.placements["f"], block(10, 0, 2, 2));
        assert_eq!((out.placements["six"].c, out.placements["seven"].c), (8, 9));
    }

    // ---------- headings

    fn text(text: &str) -> HeadingPatch {
        HeadingPatch { text: Some(text.into()), ..Default::default() }
    }

    #[test]
    fn headings_are_created_at_a_cell_or_the_nearest_spot_where_their_block_fits() {
        let (l, id) = create_heading_at(&base(), &grids(), &text("Oyunlar"), &block(0, 0, 4, 1));
        assert!(is_heading_id(&id));
        assert_eq!(l.headings[&id], heading(&id, "Oyunlar"));
        assert_eq!(l.placements[&id], block(1, 0, 4, 1));
        let divider = HeadingPatch { style: Some(HeadingStyle::Divider), ..Default::default() };
        let (wide, id) = create_heading_at(&base(), &grids(), &divider, &block(0, 0, 50, 1));
        assert_eq!(wide.placements[&id], block(0, 4, g().cols, 1));
        no_overlap(&wide, &grids());
    }

    #[test]
    fn headings_live_on_the_grid_without_a_desktop_item_through_reconcile() {
        let (mut l0, id) = create_heading_at(&empty_layout(), &grids(), &text("x"), &block(5, 5, 2, 1));
        set_at(&mut l0, "h:unknown", at(9, 0));
        l0.headings.insert("h:lost".into(), heading("h:lost", "lost"));
        l0.folders.insert("v:1".into(), group("v:1", &[&id, A]));
        set_at(&mut l0, "v:1", at(3, 3));
        let l = tidy(&l0, &grids());
        assert_eq!(l.placements[&id], block(5, 5, 2, 1));
        assert!(!l.placements.contains_key("h:unknown"));
        assert!(!l.remembered.contains_key("h:unknown"));
        assert!(l.placements.contains_key("h:lost"));
        assert_eq!(l.folders["v:1"].children, [A]);
        no_overlap(&l, &grids());
    }

    #[test]
    fn headings_are_edited_moved_and_removed() {
        let (l, id) = create_heading_at(&empty_layout(), &grids(), &text("a"), &block(0, 0, 3, 1));
        let l = set_heading_text(&l, &id, "Çalışma").unwrap();
        let center = HeadingPatch { align: Some(HeadingAlign::Center), ..Default::default() };
        let l = set_heading(&l, &id, &center).unwrap();
        assert_eq!(l.headings[&id], Heading { align: HeadingAlign::Center, ..heading(&id, "Çalışma") });
        assert!(set_heading_text(&l, "h:nope", "x").is_none());
        let l = drop_at(&l, &[&id], at(4, 2));
        assert_eq!(l.placements[&id], block(4, 2, 3, 1));
        let gone = remove_heading(&l, &id).unwrap();
        assert!(!gone.headings.contains_key(&id));
        assert!(!gone.placements.contains_key(&id));
        assert!(remove_heading(&gone, &id).is_none());
        assert!(!remove_ids(&l, std::slice::from_ref(&id)).headings.contains_key(&id));
    }

    #[test]
    fn headings_cannot_go_into_groups() {
        let (l, h) = create_heading_at(&base(), &grids(), &HeadingPatch::default(), &at(6, 0));
        let (l, f) = merge(&l, A, &[B]);
        assert!(into(&l, &[&h], &f, None).is_none());
        assert!(merge_into_new_folder(&l, &h, &ids(&[C]), "G", None, NOW).is_none());
        let spot = at(8, 0);
        let (l, made) = create_folder_at(&l, &grids(), FolderSpot::Cell(&spot), "H", None, &ids(&[&h, C]), NOW);
        assert_eq!(l.folders[&made].children, [C]);
        assert_eq!(l.placements[&h], at(6, 0));
    }

    // ---------- group options

    fn with_group(children: &[&str]) -> Layout {
        let mut l = base();
        for id in children {
            l.placements.shift_remove(*id);
        }
        l.folders.insert("v:g".into(), group("v:g", children));
        set_at(&mut l, "v:g", at(5, 0));
        l
    }
    fn update(l: &Layout, id: &str, patch: FolderPatch) -> Layout {
        update_folder(l, &grids(), id, &patch, 1000).unwrap()
    }
    fn display(d: Option<GroupDisplay>) -> FolderPatch {
        FolderPatch { display: Some(d), ..Default::default() }
    }
    fn kind(k: Option<GroupKind>) -> FolderPatch {
        FolderPatch { kind: Some(k), ..Default::default() }
    }

    #[test]
    fn a_fence_grows_to_its_default_size_where_it_fits_and_shrinks_back() {
        let fence = update(&with_group(&[]), "v:g", display(Some(GroupDisplay::Fence)));
        assert_eq!(fence.folders["v:g"].display, Some(GroupDisplay::Fence));
        assert_eq!(fence.placements["v:g"], block(5, 0, DEFAULT_FENCE_SIZE.0, DEFAULT_FENCE_SIZE.1));
        let panel = update(&fence, "v:g", display(None));
        assert_eq!(panel.folders["v:g"].display, None);
        assert_eq!(panel.placements["v:g"], at(5, 0));
        let cols = g().cols;
        let mut edge = with_group(&[]);
        set_at(&mut edge, "v:g", at(cols - 2, 0));
        set_at(&mut edge, A, at(cols - 1, 1));
        let edge = update(&edge, "v:g", display(Some(GroupDisplay::Fence)));
        assert_eq!(edge.placements["v:g"], block(cols - 2, 0, 2, 1));
    }

    #[test]
    fn frequent_and_live_groups_hand_their_children_back_and_refuse_drops() {
        let patch = FolderPatch { limit: Some(Some(0)), ..kind(Some(GroupKind::Frequent)) };
        let l = update(&with_group(&[A, B]), "v:g", patch);
        assert!(l.folders["v:g"].children.is_empty());
        assert_eq!(l.folders["v:g"].limit, Some(1));
        assert!(l.placements.contains_key(A) && l.placements.contains_key(B));
        all_placed_once(&l, &with_all(&["v:g"]));
        no_overlap(&l, &grids());
        assert!(!accepts_drops(l.folders.get("v:g")));
        assert!(into(&l, &[C], "v:g", None).is_none());
        let source = "C:\\Users\\u\\Downloads";
        let patch = FolderPatch { source: Some(Some(source.into())), ..kind(Some(GroupKind::Live)) };
        let live = update(&with_group(&[A]), "v:g", patch);
        assert_eq!(live.folders["v:g"].source.as_deref(), Some(source));
        assert!(live.folders["v:g"].children.is_empty());
        assert!(!accepts_drops(live.folders.get("v:g")));
    }

    #[test]
    fn a_nested_group_turning_frequent_puts_its_children_right_after_it() {
        let spot = FolderSpot::Folder { folder_id: "v:g", index: None };
        let (l, inner) = create_folder_at(&with_group(&[A]), &grids(), spot, "inner", None, &ids(&[B]), NOW);
        assert_eq!(l.folders["v:g"].children[1], inner);
        let l = update(&l, &inner, kind(Some(GroupKind::Frequent)));
        assert_eq!(l.folders["v:g"].children, [A, &inner, B]);
    }

    #[test]
    fn a_temp_group_starts_the_clock_for_its_children_and_options_can_be_cleared() {
        let patch = FolderPatch { temp_days: Some(Some(3.0)), ..kind(Some(GroupKind::Temp)) };
        let l = update(&with_group(&[A]), "v:g", patch);
        assert_eq!(l.folders["v:g"].added, Some(Map::from([(A.to_string(), 1000)])));
        assert_eq!(l.folders["v:g"].temp_days, Some(3.0));
        let back = update(&l, "v:g", FolderPatch { temp_days: Some(None), ..kind(None) });
        assert_eq!(back.folders["v:g"], group("v:g", &[A]));
        assert!(update_folder(&l, &grids(), "v:none", &kind(Some(GroupKind::Temp)), NOW).is_none());
    }

    #[test]
    fn dissolving_a_fence_gives_its_first_child_the_top_left_cell_of_the_fence() {
        let l = update(&with_group(&[A, B]), "v:g", display(Some(GroupDisplay::Fence)));
        let n = dissolve_folder(&l, &grids(), "v:g", NOW).unwrap();
        assert_eq!(n.placements[A], at(5, 0));
        no_overlap(&n, &grids());
    }

    // ---------- membership bookkeeping

    fn with_kinds() -> Layout {
        let mut l = base();
        l.placements.shift_remove(A);
        l.placements.shift_remove(B);
        let rule = SmartRule { all: true, conditions: vec![SmartCondition::Type { value: SmartType::Shortcut }] };
        let smart = VirtualFolder { kind: Some(GroupKind::Smart), rule: Some(rule), ..group("v:s", &[A, B]) };
        let temp = VirtualFolder { kind: Some(GroupKind::Temp), ..group("v:t", &[]) };
        for (f, c) in [(smart, 4), (temp, 5), (group("v:o", &[]), 6)] {
            set_at(&mut l, &f.id, at(c, 0));
            l.folders.insert(f.id.clone(), f);
        }
        l
    }
    fn excluded(l: &Layout) -> Option<Vec<String>> {
        l.folders["v:s"].exclude.clone()
    }
    fn arrived(list: &[(&str, i64)]) -> Option<Map<i64>> {
        Some(list.iter().map(|(id, at)| (id.to_string(), *at)).collect())
    }

    #[test]
    fn taking_an_item_out_of_a_smart_group_excludes_it_putting_it_back_clears_that() {
        let out = drop_at(&with_kinds(), &[A], at(8, 0));
        assert_eq!(excluded(&out), Some(ids(&[A])));
        let desk = to_desktop(&out, &[B]);
        assert_eq!(excluded(&desk), Some(ids(&[A, B])));
        let back = into(&desk, &[A], "v:s", None).unwrap();
        assert_eq!(excluded(&back), Some(ids(&[B])));
        let reorder = into(&with_kinds(), &[A], "v:s", Some(1)).unwrap();
        assert_eq!(excluded(&reorder), None);
        let other = into(&with_kinds(), &[A], "v:o", None).unwrap();
        assert_eq!(excluded(&other), Some(ids(&[A])));
    }

    #[test]
    fn temp_groups_note_arrival_and_forget_on_leave() {
        let l = move_into_folder(&with_kinds(), &ids(&[C, A]), "v:t", None, 777).unwrap();
        assert_eq!(l.folders["v:t"].added, arrived(&[(C, 777), (A, 777)]));
        let out = drop_at(&l, &[C], at(9, 0));
        assert_eq!(out.folders["v:t"].added, arrived(&[(A, 777)]));
        let gone = remove_ids(&out, &ids(&[A]));
        assert_eq!(gone.folders["v:t"].added, None);
    }

    #[test]
    fn renames_and_deletions_keep_usage_exclusions_and_arrival_times_consistent() {
        let l = drop_at(&with_kinds(), &[A], at(8, 0));
        let mut l = move_into_folder(&l, &ids(&[C]), "v:t", None, 5).unwrap();
        let (used_a, used_c) = (Usage { n: 2, last: 1 }, Usage { n: 1, last: 2 });
        l.usage = Map::from([(A.to_string(), used_a), (C.to_string(), used_c)]);
        let a2 = "c:\\users\\u\\desktop\\a2.lnk".to_string();
        let c2 = "c:\\users\\u\\desktop\\c2.lnk".to_string();
        let r = remap_ids(&l, &[(A.into(), a2.clone()), (C.into(), c2.clone())]).unwrap();
        assert_eq!(excluded(&r), Some(vec![a2.clone()]));
        assert_eq!(r.folders["v:t"].added, arrived(&[(&c2, 5)]));
        assert_eq!(r.folders["v:t"].children, [c2.as_str()]);
        assert_eq!(r.usage, Map::from([(a2.clone(), used_a), (c2.clone(), used_c)]));
        let d = remove_ids(&r, std::slice::from_ref(&a2));
        assert_eq!(excluded(&d), None);
        assert!(!d.usage.contains_key(&a2));
        let deep = remove_deep(&r, &ids(&["v:t"]));
        assert!(!deep.usage.contains_key(&c2));
    }

    #[test]
    fn reconcile_keeps_arrival_times_and_drops_what_no_longer_exists() {
        let mut l0 = with_kinds();
        l0.folders["v:t"].children = ids(&[C]);
        l0.folders["v:t"].added = arrived(&[("gone", 1)]);
        l0.placements.shift_remove(C);
        l0.folders["v:s"].exclude = Some(ids(&[D, "c:\\nowhere"]));
        let once = Usage { n: 1, last: 1 };
        l0.usage = Map::from([(D.to_string(), once), ("c:\\nowhere".to_string(), once)]);
        let l = reconcile(&l0, &items(), &grids(), None, 42);
        assert_eq!(l.folders["v:t"].added, arrived(&[(C, 42)]));
        assert_eq!(excluded(&l), Some(ids(&[D])));
        assert_eq!(l.usage.keys().collect::<Vec<_>>(), [D]);
        // a vanished item keeps its exclusion and usage while it is remembered
        let gone = reconcile(&l, &items_of(&[A, B, C]), &grids(), None, 43);
        assert_eq!(excluded(&gone), Some(ids(&[D])));
        assert!(gone.usage.contains_key(D));
    }

    #[test]
    fn reconcile_empties_frequent_groups_onto_the_desktop() {
        let mut l0 = with_kinds();
        l0.folders["v:o"].kind = Some(GroupKind::Frequent);
        l0.folders["v:o"].children = ids(&[C]);
        l0.placements.shift_remove(C);
        let l = tidy(&l0, &grids());
        assert!(l.folders["v:o"].children.is_empty());
        assert!(l.placements.contains_key(C));
    }

    // ---------- small pieces

    #[test]
    fn own_names_and_icons_are_set_and_cleared_separately() {
        let l = set_custom(&empty_layout(), A, Some("Adım"), Some("i.png"));
        let l = set_custom(&l, A, None, Some(""));
        assert_eq!(l.custom[A], Custom { name: Some("Adım".into()), icon: None });
        assert!(set_custom(&l, A, Some(""), None).custom.is_empty());
    }

    #[test]
    fn new_ids_are_random_version_4_uuids() {
        let all: HashSet<String> = (0..1000).map(|_| new_folder_id()).collect();
        assert_eq!(all.len(), 1000);
        for id in &all {
            let parts: Vec<&str> = id[2..].split('-').collect();
            assert!(is_folder_id(id));
            assert_eq!(parts.iter().map(|p| p.len()).collect::<Vec<_>>(), [8, 4, 4, 4, 12], "{id}");
            assert!(parts[2].starts_with('4') && parts[3].starts_with(['8', '9', 'a', 'b']), "{id}");
            assert!(parts.concat().chars().all(|c| c.is_ascii_hexdigit()), "{id}");
        }
    }

    // ---------- random layouts

    /// A small linear congruential generator: the same layouts on every run.
    struct Rng(u64);

    impl Rng {
        /// 0..n
        fn below(&mut self, n: i32) -> i32 {
            self.0 = self.0.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
            ((self.0 >> 33) % n as u64) as i32
        }
        fn chance(&mut self, percent: i32) -> bool {
            self.below(100) < percent
        }
        fn pick<'a, T>(&mut self, list: &'a [T]) -> &'a T {
            &list[self.below(list.len() as i32) as usize]
        }
        /// Often outside the grid, sometimes on a monitor that isn't there.
        fn placement(&mut self) -> Placement {
            let m = if self.chance(80) { "M1" } else { "M2" };
            let at = Placement::new(m, self.below(3), self.below(14), self.below(9));
            let (w, h) = if self.chance(20) { (1 + self.below(6), 1 + self.below(4)) } else { (1, 1) };
            with_span(&at, w, h)
        }
        fn grids(&mut self) -> GridMap {
            let mut gm = sized(1 + self.below(12), 1 + self.below(8));
            if self.chance(30) {
                let second = GridInfo { monitor_id: "M2".into(), primary: false, ..g() };
                gm.insert("M2".into(), second);
            }
            gm
        }
        fn kind(&mut self) -> Option<GroupKind> {
            let kinds = [GroupKind::Smart, GroupKind::Live, GroupKind::Frequent, GroupKind::Temp];
            self.chance(40).then(|| *self.pick(&kinds))
        }
    }

    const NAMES: [&str; 24] = [
        "i0", "i1", "i2", "i3", "i4", "i5", "i6", "i7", "i8", "i9", "i10", "i11", "v:0", "v:1", "v:2", "v:3", "v:4",
        "v:gone", "h:0", "h:1", "h:2", "h:gone", "gone0", "gone1",
    ];

    /// A layout with everything that can be wrong: overlaps, cycles, double members, dead ids.
    fn random_layout(rng: &mut Rng) -> Layout {
        let mut l = empty_layout();
        for i in 0..5 {
            let id = format!("v:{i}");
            let children: Vec<&str> = (0..rng.below(6)).map(|_| *rng.pick(&NAMES)).collect();
            let mut f = VirtualFolder { kind: rng.kind(), ..group(&id, &children) };
            f.display = rng.chance(30).then_some(GroupDisplay::Fence);
            f.exclude = rng.chance(30).then(|| ids(&[*rng.pick(&NAMES)]));
            f.added = rng.chance(30).then(|| Map::from([(rng.pick(&NAMES).to_string(), 5)]));
            if rng.chance(80) {
                l.folders.insert(id, f);
            }
        }
        for i in 0..3 {
            if rng.chance(70) {
                let id = format!("h:{i}");
                l.headings.insert(id.clone(), heading(&id, "x"));
            }
        }
        for _ in 0..rng.below(24) {
            let pl = rng.placement();
            set_at(&mut l, rng.pick(&NAMES), pl);
        }
        for _ in 0..rng.below(5) {
            let home = Home { placement: rng.placement(), at: NOW - i64::from(rng.below(40)) * 24 * 3600 * 1000 };
            l.home.insert(rng.pick(&NAMES).to_string(), home);
            let mem = Remembered {
                at: NOW - i64::from(rng.below(20)) * 24 * 3600 * 1000,
                placement: rng.chance(60).then(|| rng.placement()),
                folder: rng.chance(60).then(|| rng.pick(&NAMES).to_string()),
                index: rng.chance(60).then(|| rng.below(4) as usize),
            };
            // headings are never remembered, so no file has one here
            l.remembered.insert(rng.pick(&NAMES[..18]).to_string(), mem);
            l.usage.insert(rng.pick(&NAMES).to_string(), Usage { n: 1, last: 1 });
        }
        l
    }

    /// Every item, group and heading exactly once, inside the grid, nothing on top of each other.
    fn check_tidy(l: &Layout, list: &[DesktopItem], grids: &GridMap) {
        no_overlap(l, grids);
        let want = list.iter().map(|i| i.id.as_str());
        let want: Vec<&str> = want.chain(l.folders.keys().chain(l.headings.keys()).map(String::as_str)).collect();
        all_placed_once(l, &want);
        let held: usize = l.folders.values().map(|f| f.children.len()).sum();
        assert_eq!(held + l.placements.len(), want.len());
    }

    #[test]
    fn random_reconcile_places_everything_once_inside_the_grid() {
        let mut rng = Rng(1);
        for round in 0..3000 {
            let (l0, gm) = (random_layout(&mut rng), rng.grids());
            let list: Vec<DesktopItem> = NAMES[..12].iter().filter(|_| rng.chance(85)).map(|id| item(id)).collect();
            let pending = HashMap::from([("i3".to_string(), rng.placement()), ("i4".to_string(), rng.placement())]);
            let l = reconcile(&l0, &list, &gm, Some(&pending), NOW);
            check_tidy(&l, &list, &gm);
            assert_eq!(reload(&l), l, "round {round}");
            let other = rng.grids();
            check_tidy(&reconcile(&l, &list, &other, None, NOW), &list, &other);
        }
    }

    #[test]
    fn random_anchor_to_edges_never_overlaps() {
        let mut rng = Rng(2);
        for round in 0..3000 {
            let from = rng.grids();
            let l0 = reconcile(&random_layout(&mut rng), &items(), &from, None, NOW);
            let to: GridMap = from
                .iter()
                .map(|(m, g)| {
                    let (cols, rows) = ((g.cols + rng.below(7) - 3).max(1), (g.rows + rng.below(7) - 3).max(1));
                    (m.clone(), GridInfo { cols, rows, ..g.clone() })
                })
                .collect();
            let l = anchor_to_edges(&l0, &from, &to).unwrap_or_else(|| l0.clone());
            assert_eq!(l.placements.len(), l0.placements.len());
            assert!(l.placements.iter().all(|(id, pl)| span_of(pl) == span_of(&l0.placements[id])), "round {round}");
            let grown = to.iter().all(|(m, g)| g.cols >= from[m].cols && g.rows >= from[m].rows);
            disjoint(&l);
            if grown {
                no_overlap(&l, &to);
            }
            check_tidy(&reconcile(&l, &items(), &to, None, NOW), &items(), &to);
        }
    }

    const FIELDS: [&str; 40] = [
        "folders", "headings", "placements", "custom", "remembered", "home", "usage", "children", "name", "color", "look",
        "kind", "display", "rule", "all", "conditions", "field", "value", "op", "days", "exclude", "source", "limit",
        "tempDays", "added", "archiveId", "activeTab", "lock", "method", "hash", "salt", "collapsed", "text", "style",
        "align", "placement", "at", "n", "last", "opacity",
    ];
    const WORDS: [&str; 22] = [
        "", " ", "smart", "temp", "live", "fence", "panel", "ext", "name", "type", "age", "contains", "olderThan", "game",
        "pin", "hello", "divider", "M1", "*.PNG", "\u{feff}", "*", "ş😀",
    ];

    /// Any JSON, mostly with the keys and words a layout has.
    fn random_json(rng: &mut Rng, depth: i32) -> Value {
        match rng.below(if depth > 0 { 14 } else { 8 }) {
            0 => Value::Null,
            1 => json!(rng.chance(50)),
            2 => json!(rng.below(12)),
            3 => json!(f64::from(rng.below(2000) - 1000) / 8.0),
            4 => json!(*rng.pick(&[1e300, -1e300, 5e-324, -0.0, 4_294_967_296.0, 1e19])),
            5 => json!(*rng.pick(&[i64::MIN, i64::MAX, i64::from(i32::MAX), -1])),
            6 => json!(*rng.pick(&WORDS)),
            7 => json!(*rng.pick(&NAMES)),
            8 | 9 => (0..rng.below(5)).map(|_| random_json(rng, depth - 1)).collect(),
            10 => {
                let mut pl = json!({ "m": "M1", "p": rng.below(3), "c": rng.below(9), "r": rng.below(9) });
                pl[*rng.pick(&["p", "c", "r", "w", "h"])] = random_json(rng, 0);
                pl
            }
            _ => {
                let mut o = serde_json::Map::new();
                for _ in 0..rng.below(8) {
                    let key = if rng.chance(50) { *rng.pick(&FIELDS) } else { *rng.pick(&NAMES) };
                    o.insert(key.to_string(), random_json(rng, depth - 1));
                }
                Value::Object(o)
            }
        }
    }

    #[test]
    fn random_json_never_panics_and_normalizing_twice_changes_nothing() {
        let mut rng = Rng(3);
        let (mut folders, mut placements) = (0, 0);
        for round in 0..20_000 {
            let mut raw = json!({});
            for key in ["folders", "headings", "placements", "custom", "remembered", "home", "usage"] {
                raw[key] = random_json(&mut rng, 4);
            }
            for id in ["v:0", "v:1"] {
                if raw["folders"].is_object() {
                    raw["folders"][id] = FIELDS.iter().map(|k| (k.to_string(), random_json(&mut rng, 3))).collect();
                }
            }
            let l = normalize_layout(&raw, "Group");
            folders += l.folders.len();
            placements += l.placements.len();
            assert_eq!(reload(&l), l, "round {round}");
            let text = serde_json::to_string(&l).unwrap();
            assert_eq!(normalize_layout(&serde_json::from_str(&text).unwrap(), "Group"), l, "round {round}");
            if round % 10 == 0 {
                let gm = rng.grids();
                check_tidy(&reconcile(&l, &items(), &gm, None, NOW), &items(), &gm);
                auto_arrange(&l, &gm, &[]);
                anchor_to_edges(&l, &gm, &rng.grids());
            }
        }
        assert!(folders > 10_000 && placements > 500, "{folders} {placements}");
    }
}
