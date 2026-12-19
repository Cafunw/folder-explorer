//! Pure helpers behind the group kinds and displays: the customize draft, the smart rule editor, PIN
//! hashing, the stack fan, tab drops and the temp archive. Mirrors `src/desktop/kinds.ts`. What needs
//! the layout rules (rule matching, rule clean-up) comes in as a closure.

use serde_json::{json, Value};

use super::input::is_js_space;
use super::types::*;
use super::DesktopItem;

// ---------------------------------------------------------------- PIN

pub const PIN_MIN: usize = 4;
pub const PIN_MAX: usize = 12;

pub fn valid_pin(pin: &str) -> bool {
    (PIN_MIN..=PIN_MAX).contains(&pin.len()) && pin.bytes().all(|b| b.is_ascii_digit())
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// A lock's salt from 16 bytes of the system's random generator.
pub fn salt_of(random: [u8; 16]) -> String {
    hex(&random)
}

/// SHA-256 of salt + pin, lowercase hex.
pub fn hash_pin(pin: &str, salt: &str) -> String {
    hex(&sha256(format!("{salt}{pin}").as_bytes()))
}

pub fn check_pin(lock: Option<&GroupLock>, pin: &str) -> bool {
    let Some(GroupLock { hash: Some(hash), salt: Some(salt), .. }) = lock else { return false };
    !hash.is_empty() && !salt.is_empty() && valid_pin(pin) && hash_pin(pin, salt) == *hash
}

/// A new lock: Windows Hello when it is available (the PIN stays as a fallback), else the PIN.
/// `salt` = a fresh `salt_of` per lock.
pub fn make_lock(pin: &str, hello: bool, salt: String) -> GroupLock {
    let method = if hello { LockMethod::Hello } else { LockMethod::Pin };
    GroupLock { method, hash: Some(hash_pin(pin, &salt)), salt: Some(salt) }
}

const SHA256_K: [u32; 64] = [
    0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5, 0xd807aa98, 0x12835b01,
    0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc,
    0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147,
    0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
    0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116, 0x1e376c08,
    0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3, 0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208,
    0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
];

/// FIPS 180-4
fn sha256(data: &[u8]) -> [u8; 32] {
    let mut state: [u32; 8] =
        [0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19];
    let mut message = data.to_vec();
    message.push(0x80);
    message.resize((data.len() + 9).next_multiple_of(64) - 8, 0);
    message.extend((data.len() as u64 * 8).to_be_bytes());
    for block in message.as_chunks::<64>().0 {
        let mut w = [0u32; 64];
        for (word, bytes) in w.iter_mut().zip(block.as_chunks().0) {
            *word = u32::from_be_bytes(*bytes);
        }
        for i in 16..64 {
            let (a, b) = (w[i - 15], w[i - 2]);
            let s0 = a.rotate_right(7) ^ a.rotate_right(18) ^ (a >> 3);
            let s1 = b.rotate_right(17) ^ b.rotate_right(19) ^ (b >> 10);
            w[i] = w[i - 16].wrapping_add(s0).wrapping_add(w[i - 7]).wrapping_add(s1);
        }
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut h] = state;
        for (k, w) in SHA256_K.iter().zip(w) {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let choice = (e & f) ^ (!e & g);
            let t1 = h.wrapping_add(s1).wrapping_add(choice).wrapping_add(*k).wrapping_add(w);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let majority = (a & b) ^ (a & c) ^ (b & c);
            (h, g, f, e, d, c, b, a) =
                (g, f, e, d.wrapping_add(t1), c, b, a, t1.wrapping_add(s0).wrapping_add(majority));
        }
        for (s, v) in state.iter_mut().zip([a, b, c, d, e, f, g, h]) {
            *s = s.wrapping_add(v);
        }
    }
    let mut out = [0; 32];
    for (bytes, s) in out.as_chunks_mut().0.iter_mut().zip(state) {
        *bytes = s.to_be_bytes();
    }
    out
}

// ---------------------------------------------------------------- smart rule editor

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum RowField {
    Ext,
    Name,
    Type,
    Age,
}

/// One editable condition row; `rule_of` drops the incomplete ones.
#[derive(Clone, PartialEq, Debug)]
pub struct RowDraft {
    pub field: RowField,
    pub name_op: NameOp,
    pub age_op: AgeOp,
    /// ext: comma list, name: the text
    pub text: String,
    pub kind: SmartType,
    pub days: f64,
}

#[derive(Clone, PartialEq, Debug)]
pub struct RuleDraft {
    pub all: bool,
    pub rows: Vec<RowDraft>,
}

pub fn new_row(field: RowField) -> RowDraft {
    RowDraft {
        field,
        name_op: NameOp::Contains,
        age_op: AgeOp::NewerThan,
        text: String::new(),
        kind: SmartType::Image,
        days: 7.0,
    }
}

pub fn rule_draft(rule: Option<&SmartRule>) -> RuleDraft {
    let conditions = rule.map_or(&[][..], |r| &r.conditions);
    let mut rows: Vec<RowDraft> = conditions
        .iter()
        .map(|c| match c {
            SmartCondition::Ext { value } => RowDraft { text: value.join(", "), ..new_row(RowField::Ext) },
            SmartCondition::Name { op, value } => {
                RowDraft { text: value.clone(), name_op: *op, ..new_row(RowField::Name) }
            }
            SmartCondition::Type { value } => RowDraft { kind: *value, ..new_row(RowField::Type) },
            SmartCondition::Age { op, days } => RowDraft { days: *days, age_op: *op, ..new_row(RowField::Age) },
        })
        .collect();
    if rows.is_empty() {
        rows.push(new_row(RowField::Ext));
    }
    RuleDraft { all: rule.is_none_or(|r| r.all), rows }
}

/// The rule of a draft; `normalize` = the layout's `normalize_rule`, which cleans the conditions up
/// and drops the incomplete ones.
pub fn rule_of(d: &RuleDraft, normalize: impl FnOnce(&Value) -> Option<SmartRule>) -> SmartRule {
    let condition = |r: &RowDraft| match r.field {
        RowField::Ext => {
            let list = r.text.split(|c| is_js_space(c) || c == ',' || c == ';').filter(|e| !e.is_empty());
            json!({ "field": "ext", "value": list.collect::<Vec<_>>() })
        }
        RowField::Name => json!({ "field": "name", "op": r.name_op, "value": r.text }),
        RowField::Type => json!({ "field": "type", "value": r.kind }),
        RowField::Age => json!({ "field": "age", "op": r.age_op, "days": r.days }),
    };
    let raw = json!({ "all": d.all, "conditions": d.rows.iter().map(condition).collect::<Vec<_>>() });
    normalize(&raw).unwrap_or(SmartRule { all: d.all, conditions: Vec::new() })
}

/// How many loose desktop items the rule would collect into `folder_id` now (top-level, not system,
/// not a group / heading, not in the group's `exclude`), the live count of the rule editor.
/// `matches` = the layout's `matches_rule` at the current time.
pub fn smart_match_count<'a>(
    l: &Layout,
    items: impl IntoIterator<Item = &'a DesktopItem>,
    folder_id: &str,
    rule: &SmartRule,
    matches: impl Fn(&DesktopItem, &SmartRule) -> bool,
) -> usize {
    if rule.conditions.is_empty() {
        return 0;
    }
    let exclude = l.folders.get(folder_id).and_then(|f| f.exclude.as_deref()).unwrap_or_default();
    let loose = |it: &&DesktopItem| {
        it.kind != "system"
            && !is_folder_id(&it.id)
            && !it.id.starts_with("h:")
            && l.placements.contains_key(&it.id)
            && !exclude.contains(&it.id)
    };
    items.into_iter().filter(loose).filter(|it| matches(it, rule)).count()
}

fn is_folder_id(id: &str) -> bool {
    id.starts_with("v:")
}

// ---------------------------------------------------------------- customize draft

/// the same defaults as the layout rules (`src/layout/smart.ts`)
const DEFAULT_FREQUENT_LIMIT: u32 = 12;
const DEFAULT_TEMP_DAYS: f64 = 7.0;

#[derive(Clone, PartialEq, Debug)]
pub struct GroupDraft {
    pub kind: GroupKind,
    pub display: GroupDisplay,
    pub rule: RuleDraft,
    pub source: Option<String>,
    pub limit: u32,
    pub temp_days: f64,
    pub lock: Option<GroupLock>,
}

pub fn draft_of(f: &VirtualFolder) -> GroupDraft {
    GroupDraft {
        kind: f.kind.unwrap_or(GroupKind::Group),
        display: f.display.unwrap_or(GroupDisplay::Panel),
        rule: rule_draft(f.rule.as_ref()),
        source: f.source.clone(),
        limit: f.limit.unwrap_or(DEFAULT_FREQUENT_LIMIT),
        temp_days: f.temp_days.unwrap_or(DEFAULT_TEMP_DAYS),
        lock: f.lock.clone(),
    }
}

/// What saving a draft changes on its group.
#[derive(Clone, PartialEq, Debug)]
pub struct GroupPatch {
    /// None = a plain group
    pub kind: Option<GroupKind>,
    /// None = a panel
    pub display: Option<GroupDisplay>,
    /// None = no lock
    pub lock: Option<GroupLock>,
    pub options: KindOptions,
}

/// The options of the chosen kind; those of other kinds are left as they are.
#[derive(Clone, PartialEq, Debug)]
pub enum KindOptions {
    Unchanged,
    Rule(SmartRule),
    Source(Option<String>),
    Limit(u32),
    TempDays(f64),
}

/// The patch for a saved draft; `normalize` as in `rule_of`.
pub fn patch_of(d: &GroupDraft, normalize: impl FnOnce(&Value) -> Option<SmartRule>) -> GroupPatch {
    GroupPatch {
        kind: Some(d.kind).filter(|k| *k != GroupKind::Group),
        display: Some(d.display).filter(|x| *x != GroupDisplay::Panel),
        lock: d.lock.clone(),
        options: match d.kind {
            GroupKind::Group => KindOptions::Unchanged,
            GroupKind::Smart => KindOptions::Rule(rule_of(&d.rule, normalize)),
            GroupKind::Live => KindOptions::Source(d.source.clone()),
            GroupKind::Frequent => KindOptions::Limit(d.limit),
            GroupKind::Temp => KindOptions::TempDays(d.temp_days),
        },
    }
}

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
    fn accepts_4_to_12_digits_only() {
        assert!(valid_pin("1234"));
        assert!(valid_pin("123456789012"));
        assert!(!valid_pin("123"));
        assert!(!valid_pin("1234567890123"));
        assert!(!valid_pin("12a4"));
        assert!(!valid_pin(" 1234"));
    }

    #[test]
    fn hashes_salt_and_pin_with_sha_256_as_hex() {
        let want = "accbc08e9277700880cd444acb5e0ba92279bd9d2696120b1b5ee8913c13a3f5";
        assert_eq!(hash_pin("2468", "00112233445566778899aabbccddeeff"), want);
        // NIST's two-block message: the padding does not fit into the first block
        let two = "abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq";
        assert_eq!(hash_pin("", two), "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1");
    }

    #[test]
    fn checks_a_pin_against_a_lock() {
        let lock = make_lock("9090", false, "abcd".into());
        assert_eq!((lock.method, lock.salt.as_deref()), (LockMethod::Pin, Some("abcd")));
        assert!(check_pin(Some(&lock), "9090"));
        assert!(!check_pin(Some(&lock), "9091"));
        assert!(!check_pin(Some(&lock), "90"));
        assert!(!check_pin(None, "9090"));
        assert!(!check_pin(Some(&GroupLock { salt: None, ..lock }), "9090"));
        assert_eq!(make_lock("9090", true, "abcd".into()).method, LockMethod::Hello);
    }

    #[test]
    fn a_fresh_salt_gives_a_fresh_hash() {
        let a = make_lock("1111", false, salt_of([0x0f; 16]));
        let b = make_lock("1111", false, salt_of([0xf0; 16]));
        assert_eq!(a.salt.as_deref(), Some("0f0f0f0f0f0f0f0f0f0f0f0f0f0f0f0f"));
        assert_ne!(a.salt, b.salt);
        assert_ne!(a.hash, b.hash);
    }

    /// `normalizeRule` of `src/layout/model.ts`, as far as drafts reach it.
    fn normalize(raw: &Value) -> Option<SmartRule> {
        let ext = |v: &Value| {
            let e = v.as_str().unwrap().trim().to_lowercase();
            if e.starts_with('.') { e } else { format!(".{e}") }
        };
        let clean = |c: &Value| -> Option<SmartCondition> {
            let mut c = c.clone();
            if let Some(list) = c["value"].as_array() {
                c["value"] = list.iter().map(ext).collect();
            }
            let empty = c["value"].as_array().is_some_and(Vec::is_empty) || c["value"] == "";
            (!empty).then(|| serde_json::from_value(c).unwrap())
        };
        let conditions = raw["conditions"].as_array()?.iter().filter_map(clean).collect();
        Some(SmartRule { all: raw["all"] != false, conditions })
    }

    #[test]
    fn round_trips_a_rule_through_the_draft() {
        let rule = SmartRule {
            all: false,
            conditions: vec![
                SmartCondition::Ext { value: strings(&[".png", ".jpg"]) },
                SmartCondition::Name { op: NameOp::StartsWith, value: "Ekran".into() },
                SmartCondition::Type { value: SmartType::Game },
                SmartCondition::Age { op: AgeOp::OlderThan, days: 30.0 },
            ],
        };
        assert_eq!(rule_of(&rule_draft(Some(&rule)), normalize), rule);
    }

    #[test]
    fn starts_with_one_empty_row_and_drops_incomplete_rows() {
        let d = rule_draft(None);
        assert!(d.all);
        assert_eq!(d.rows.len(), 1);
        assert_eq!(rule_of(&d, normalize).conditions, []);
        let ext = RowDraft { text: "png, .JPG;  gif".into(), ..new_row(RowField::Ext) };
        let r = rule_of(&RuleDraft { all: true, rows: vec![ext, new_row(RowField::Name)] }, normalize);
        assert_eq!(r.conditions, [SmartCondition::Ext { value: strings(&[".png", ".jpg", ".gif"]) }]);
    }

    #[test]
    fn counts_the_loose_desktop_items_a_rule_would_collect() {
        let item = |file: &str, kind| DesktopItem {
            id: file.into(),
            kind,
            path: format!("C:\\Users\\u\\Desktop\\{file}"),
            parsing_name: String::new(),
            name: file.into(),
            ext: file[file.len() - 4..].into(),
            is_shortcut: false,
            is_public: false,
            modified: 0,
            size: 1,
            icon_version: "1".into(),
            recycle_full: None,
        };
        let items = [
            item("a.png", "file"),
            item("b.png", "file"),
            item("c.txt", "file"),
            item("d.png", "file"),
            item("e.png", "system"),
        ];
        let mut l = empty_layout();
        for (r, id) in ["a.png", "b.png", "c.txt", "e.png"].into_iter().enumerate() {
            l.placements.insert(id.into(), Placement::new("M1", 0, 0, r as i32));
        }
        let smart = VirtualFolder {
            kind: Some(GroupKind::Smart),
            children: strings(&["d.png"]),
            exclude: Some(strings(&["b.png"])),
            ..folder("v:s")
        };
        l.folders.insert("v:s".into(), smart);
        let matches = |it: &DesktopItem, rule: &SmartRule| {
            rule.conditions.iter().all(|c| matches!(c, SmartCondition::Ext { value } if value.contains(&it.ext)))
        };
        let rule = SmartRule { all: true, conditions: vec![SmartCondition::Ext { value: strings(&[".png"]) }] };
        assert_eq!(smart_match_count(&l, &items, "v:s", &rule, matches), 1);
        let none = SmartRule { all: true, conditions: vec![] };
        assert_eq!(smart_match_count(&l, &items, "v:s", &none, matches), 0);
    }

    #[test]
    fn only_patches_the_options_of_the_chosen_kind() {
        let f = VirtualFolder {
            kind: Some(GroupKind::Live),
            source: Some("C:\\Data".into()),
            limit: Some(20),
            ..folder("v:f")
        };
        let d = draft_of(&f);
        assert_eq!((d.kind, d.display, d.limit, &d.lock), (GroupKind::Live, GroupDisplay::Panel, 20, &None));
        assert_eq!(d.source.as_deref(), Some("C:\\Data"));
        let patch = |kind, display, options| GroupPatch { kind, display, lock: None, options };
        let save = |d: &GroupDraft| patch_of(d, normalize);
        assert_eq!(save(&d), patch(Some(GroupKind::Live), None, KindOptions::Source(Some("C:\\Data".into()))));
        let frequent = GroupDraft { kind: GroupKind::Frequent, display: GroupDisplay::Stack, ..d.clone() };
        assert_eq!(save(&frequent), patch(Some(GroupKind::Frequent), Some(GroupDisplay::Stack), KindOptions::Limit(20)));
        assert_eq!(save(&GroupDraft { kind: GroupKind::Group, ..d.clone() }), patch(None, None, KindOptions::Unchanged));
        let temp = GroupDraft { kind: GroupKind::Temp, temp_days: 14.0, ..d };
        assert_eq!(save(&temp), patch(Some(GroupKind::Temp), None, KindOptions::TempDays(14.0)));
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
