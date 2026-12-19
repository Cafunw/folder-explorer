//! Keyboard shortcuts: one table of every key the user can change (id, scope, default keys), their
//! changes in `settings.shortcuts`, and the matcher the key handler asks. A combo is text in a fixed
//! order, "Ctrl+Alt+Shift+Key": the key as browsers name it ("F2", "Enter", "ArrowUp"), letters and
//! digits upper-case, " " as "Space". Keys that are not shortcuts stay fixed: Enter / Esc in a rename
//! box, Esc and Tab in dialogs, Esc and Shift / Ctrl while dragging. Mirrors `src/shortcuts.ts`.

use serde_json::Value;

use super::types::Map;

/// Desktop: the desktop and the open group (one window, one key handler).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Scope {
    Desktop,
    QuickLook,
    Search,
}

/// Acts only with icons selected / with none, so the two kinds may share a key.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum When {
    Selection,
    NoSelection,
}

#[derive(Debug)]
pub struct Shortcut {
    pub id: &'static str,
    pub scope: Scope,
    pub keys: &'static [&'static str],
    pub when: Option<When>,
    /// also matches with Shift added, which extends the selection
    pub shift: bool,
}

const fn def(scope: Scope, id: &'static str, keys: &'static [&'static str]) -> Shortcut {
    Shortcut { id, scope, keys, when: None, shift: false }
}
const fn only(when: When, d: Shortcut) -> Shortcut {
    Shortcut { when: Some(when), ..d }
}
/// A step of the selection, which Shift extends.
const fn walk(id: &'static str, keys: &'static [&'static str]) -> Shortcut {
    Shortcut { id, scope: Scope::Desktop, keys, when: None, shift: true }
}

/// In the order the Settings window lists them.
pub static SHORTCUTS: [Shortcut; 35] = [
    def(Scope::Desktop, "open", &["Enter"]),
    def(Scope::Desktop, "quickLook", &["Space"]),
    def(Scope::Desktop, "rename", &["F2"]),
    def(Scope::Desktop, "customize", &["Ctrl+E"]),
    def(Scope::Desktop, "properties", &["Alt+Enter"]),
    def(Scope::Desktop, "menu", &["Shift+F10", "ContextMenu"]),
    def(Scope::Desktop, "copy", &["Ctrl+C"]),
    def(Scope::Desktop, "cut", &["Ctrl+X"]),
    def(Scope::Desktop, "paste", &["Ctrl+V"]),
    only(When::Selection, def(Scope::Desktop, "copyPath", &["Ctrl+Shift+C", "Ctrl+Shift+P"])),
    def(Scope::Desktop, "delete", &["Delete"]),
    def(Scope::Desktop, "deleteForGood", &["Shift+Delete"]),
    def(Scope::Desktop, "undo", &["Ctrl+Z"]),
    def(Scope::Desktop, "redo", &["Ctrl+Y", "Ctrl+Shift+Z"]),
    def(Scope::Desktop, "selectAll", &["Ctrl+A"]),
    def(Scope::Desktop, "back", &["Escape"]),
    def(Scope::Desktop, "newGroup", &["Ctrl+Shift+N"]),
    def(Scope::Desktop, "refresh", &["F5"]),
    only(When::NoSelection, def(Scope::Desktop, "palette", &["Ctrl+Shift+P"])),
    walk("navUp", &["ArrowUp"]),
    walk("navDown", &["ArrowDown"]),
    walk("navLeft", &["ArrowLeft"]),
    walk("navRight", &["ArrowRight"]),
    walk("navFirst", &["Home"]),
    walk("navLast", &["End"]),
    walk("pagePrev", &["PageUp"]),
    walk("pageNext", &["PageDown"]),
    def(Scope::QuickLook, "qlClose", &["Space", "Escape"]),
    def(Scope::QuickLook, "qlPrev", &["ArrowLeft"]),
    def(Scope::QuickLook, "qlNext", &["ArrowRight"]),
    def(Scope::QuickLook, "qlOpen", &["Enter"]),
    def(Scope::Search, "searchClose", &["Escape"]),
    def(Scope::Search, "searchUp", &["ArrowUp"]),
    def(Scope::Search, "searchDown", &["ArrowDown"]),
    def(Scope::Search, "searchRun", &["Enter"]),
];

/// id → its keys, only for the changed ones; empty = turned off.
pub type ShortcutMap = Map<Vec<String>>;

/// The keys a shortcut answers to now.
pub fn keys_of<'a>(id: &str, user: &'a ShortcutMap) -> Vec<&'a str> {
    match user.get(id) {
        Some(keys) => keys.iter().map(String::as_str).collect(),
        None => SHORTCUTS.iter().find(|d| d.id == id).map_or_else(Vec::new, |d| d.keys.to_vec()),
    }
}

const MODIFIER_KEYS: [&str; 13] = [
    "Control", "Shift", "Alt", "Meta", "AltGraph", "CapsLock", "NumLock", "ScrollLock", "Fn", "OS", "Dead", "Unidentified",
    "Process",
];

fn join(ctrl: bool, alt: bool, shift: bool, key: &str) -> String {
    let m = |on: bool, name: &'static str| if on { name } else { "" };
    format!("{}{}{}{key}", m(ctrl, "Ctrl+"), m(alt, "Alt+"), m(shift, "Shift+"))
}

/// JS string length.
fn len16(s: &str) -> usize {
    s.encode_utf16().count()
}

/// A key press. AltGr reports Ctrl and Alt as held: when it printed the character, leave both out
/// (browsers do), or "@" on a Turkish keyboard turns into Ctrl+Alt+Q.
#[derive(Clone, Default, Debug)]
pub struct KeyPress {
    /// from `key_name`
    pub key: String,
    /// the physical key when it is a letter or digit key, 'A'..'Z' / '0'..'9', from `code_of_scan`
    pub code: Option<char>,
    pub ctrl: bool,
    pub shift: bool,
    pub alt: bool,
    pub meta: bool,
}

/// The combo a key press makes; None for a modifier on its own.
pub fn combo_of(e: &KeyPress) -> Option<String> {
    if e.key.is_empty() || MODIFIER_KEYS.contains(&e.key.as_str()) {
        return None;
    }
    let key = if e.key == " " {
        "Space".to_string()
    } else if len16(&e.key) == 1 {
        // a letter by what the key prints (Ctrl+C like Explorer; "ı" is I); Shift+1 stays "1", not "!"
        let up = e.key.to_uppercase();
        let plain = up.len() == 1 && up.bytes().all(|b| b.is_ascii_uppercase() || b.is_ascii_digit());
        match e.code {
            Some(c) if !plain => c.to_string(),
            _ => up,
        }
    } else {
        e.key.clone()
    };
    // the Windows key counts as Ctrl, as it always did here
    Some(join(e.ctrl || e.meta, e.alt, e.shift, &key))
}

#[derive(Default)]
struct Mods {
    ctrl: bool,
    alt: bool,
    shift: bool,
}

/// "Shift+Ctrl+P" → Ctrl and Shift, "P" ("Ctrl++" is Ctrl and "+").
fn split(s: &str) -> (Mods, &str) {
    let mut mods = Mods::default();
    let mut key = s;
    loop {
        let (held, rest) = if let Some(rest) = key.strip_prefix("Ctrl+") {
            (&mut mods.ctrl, rest)
        } else if let Some(rest) = key.strip_prefix("Alt+") {
            (&mut mods.alt, rest)
        } else if let Some(rest) = key.strip_prefix("Shift+") {
            (&mut mods.shift, rest)
        } else {
            return (mods, key);
        };
        // a modifier only with something after it
        if rest.is_empty() || rest.starts_with(['\n', '\r', '\u{2028}', '\u{2029}']) {
            return (mods, key);
        }
        *held = true;
        key = rest;
    }
}

/// A combo written in any modifier order, in the fixed one; None when it is not a combo.
pub fn parse_combo(s: &str) -> Option<String> {
    if len16(s) > 40 {
        return None;
    }
    let (mods, key) = split(s);
    let one = len16(key) == 1;
    if key.is_empty()
        || MODIFIER_KEYS.contains(&key)
        || ["Ctrl", "Alt", "Shift"].contains(&key)
        || (!one && key.contains('+'))
    {
        return None;
    }
    let up = if one { key.to_uppercase() } else { key.to_string() };
    Some(join(mods.ctrl, mods.alt, mods.shift, &up))
}

/// The persisted changes: known ids only, valid combos in the fixed order, at most 4 each.
pub fn normalize_shortcuts(raw: &Value) -> ShortcutMap {
    let mut out = ShortcutMap::new();
    for d in &SHORTCUTS {
        let Some(list) = raw.get(d.id).and_then(Value::as_array) else { continue };
        let mut keys: Vec<String> = Vec::new();
        for combo in list.iter().filter_map(Value::as_str).filter_map(parse_combo) {
            if keys.len() < 4 && !keys.contains(&combo) {
                keys.push(combo);
            }
        }
        out.insert(d.id.to_string(), keys);
    }
    out
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Hit {
    pub id: &'static str,
    /// it came with Shift added, to extend the selection
    pub shift: bool,
}

/// The shortcut a key press triggers in `scope`. `selected`: icons are selected (decides between
/// shortcuts that share a key, like Ctrl+Shift+P).
pub fn match_shortcut(e: &KeyPress, scope: Scope, user: &ShortcutMap, selected: bool) -> Option<Hit> {
    let combo = combo_of(e)?;
    let state = if selected { When::Selection } else { When::NoSelection };
    let find = |combo: &str, extended: bool| {
        SHORTCUTS.iter().find(|d| {
            d.scope == scope
                && d.when.unwrap_or(state) == state
                && (d.shift || !extended)
                && keys_of(d.id, user).contains(&combo)
        })
    };
    if let Some(d) = find(&combo, false) {
        return Some(Hit { id: d.id, shift: false });
    }
    if !e.shift {
        return None;
    }
    find(&combo.replacen("Shift+", "", 1), true).map(|d| Hit { id: d.id, shift: true })
}

/// How keys are written for people, in the UI language.
#[derive(Clone, Copy, Debug)]
pub struct KeyTexts<'a> {
    pub ctrl: &'a str,
    pub alt: &'a str,
    pub shift: &'a str,
    pub space: &'a str,
    pub menu_key: &'a str,
}

/// A combo as people read it.
pub fn format_combo(combo: &str, t: &KeyTexts) -> String {
    let (mods, key) = split(combo);
    let shown = match key {
        "Space" => t.space,
        "ContextMenu" => t.menu_key,
        "ArrowUp" => "↑",
        "ArrowDown" => "↓",
        "ArrowLeft" => "←",
        "ArrowRight" => "→",
        "Escape" => "Esc",
        _ => key,
    };
    let held = [(mods.ctrl, t.ctrl), (mods.alt, t.alt), (mods.shift, t.shift)];
    let mut parts: Vec<&str> = held.into_iter().filter(|(on, _)| *on).map(|(_, name)| name).collect();
    parts.push(shown);
    parts.join("+")
}

/// "\tF2" after a native menu entry's text: the shortcut's first key, nothing when it is off. `t`
/// carries Windows' own modifier names.
pub fn menu_hint(id: &str, user: &ShortcutMap, t: &KeyTexts) -> String {
    keys_of(id, user).first().map_or_else(String::new, |k| format!("\t{}", format_combo(k, t)))
}

// ---------------------------------------------------------------- Win32 keys

/// A Win32 virtual key as browsers name it, None for a key without a name (a dead key too).
/// `printed` = the character the key types with Shift but without Ctrl and Alt; a control
/// character, as Ctrl+C gives, is ignored.
pub fn key_name(vk: u16, printed: Option<char>) -> Option<String> {
    let name = match vk {
        0x03 => "Cancel",
        0x08 => "Backspace",
        0x09 => "Tab",
        0x0c | 0xfe => "Clear",
        0x0d => "Enter",
        0x10 | 0xa0 | 0xa1 => "Shift",
        0x11 | 0xa2 | 0xa3 => "Control",
        0x12 | 0xa4 | 0xa5 => "Alt",
        0x13 => "Pause",
        0x14 => "CapsLock",
        0x1b => "Escape",
        0x20 => " ",
        0x21 => "PageUp",
        0x22 => "PageDown",
        0x23 => "End",
        0x24 => "Home",
        0x25 => "ArrowLeft",
        0x26 => "ArrowUp",
        0x27 => "ArrowRight",
        0x28 => "ArrowDown",
        0x29 => "Select",
        0x2a => "Print",
        0x2b => "Execute",
        0x2c => "PrintScreen",
        0x2d => "Insert",
        0x2e => "Delete",
        0x2f => "Help",
        0x5b | 0x5c => "Meta",
        0x5d => "ContextMenu",
        0x5f => "Standby",
        0x70..=0x87 => return Some(format!("F{}", vk - 0x6f)),
        0x90 => "NumLock",
        0x91 => "ScrollLock",
        0xa6 => "BrowserBack",
        0xa7 => "BrowserForward",
        0xa8 => "BrowserRefresh",
        0xa9 => "BrowserStop",
        0xaa => "BrowserSearch",
        0xab => "BrowserFavorites",
        0xac => "BrowserHome",
        0xad => "AudioVolumeMute",
        0xae => "AudioVolumeDown",
        0xaf => "AudioVolumeUp",
        0xb0 => "MediaTrackNext",
        0xb1 => "MediaTrackPrevious",
        0xb2 => "MediaStop",
        0xb3 => "MediaPlayPause",
        0xb4 => "LaunchMail",
        0xb5 => "LaunchMediaPlayer",
        0xb6 => "LaunchApplication1",
        0xb7 => "LaunchApplication2",
        0xe5 => "Process",
        _ => {
            let own = match vk {
                0x30..=0x39 => Some((vk as u8) as char),
                0x41..=0x5a => Some((vk as u8).to_ascii_lowercase() as char),
                0x60..=0x69 => Some((vk as u8 - 0x60 + b'0') as char),
                0x6a => Some('*'),
                0x6b => Some('+'),
                0x6d => Some('-'),
                0x6e => Some('.'),
                0x6f => Some('/'),
                _ => None,
            };
            return printed.filter(|c| !c.is_control()).or(own).map(String::from);
        }
    };
    Some(name.to_string())
}

/// The letter or digit printed on a physical key of a US keyboard (browsers' `code`), from a key
/// message's scan code (lParam bits 16-23); `extended` = bit 24.
pub fn code_of_scan(scan: u8, extended: bool) -> Option<char> {
    let (row, first) = match scan {
        0x02..=0x0b => ("1234567890", 0x02),
        0x10..=0x19 => ("QWERTYUIOP", 0x10),
        0x1e..=0x26 => ("ASDFGHJKL", 0x1e),
        0x2c..=0x32 => ("ZXCVBNM", 0x2c),
        _ => return None,
    };
    (!extended).then(|| row.as_bytes()[usize::from(scan - first)] as char)
}

#[cfg(test)]
mod tests {
    use super::super::settings::{default_settings, normalize_settings};
    use super::*;
    use serde_json::json;

    const PLAIN: KeyTexts = KeyTexts { ctrl: "Ctrl", alt: "Alt", shift: "Shift", space: "Space", menu_key: "Menu key" };

    /// "ctrl+shift p" → a press of "p" with Ctrl and Shift; the code of a letter follows the key.
    fn ev(mods: &str, key: &str) -> KeyPress {
        let code = key.chars().next().filter(|c| key.len() == 1 && c.is_ascii_alphabetic());
        KeyPress {
            key: key.to_string(),
            code: code.map(|c| c.to_ascii_uppercase()),
            ctrl: mods.contains("ctrl"),
            shift: mods.contains("shift"),
            alt: mods.contains("alt"),
            meta: mods.contains("meta"),
        }
    }
    fn coded(mods: &str, key: &str, code: Option<char>) -> KeyPress {
        KeyPress { code, ..ev(mods, key) }
    }
    fn user(raw: Value) -> ShortcutMap {
        serde_json::from_value(raw).unwrap()
    }
    fn hit_with(mods: &str, key: &str, selected: bool, changes: Value) -> Option<Hit> {
        match_shortcut(&ev(mods, key), Scope::Desktop, &user(changes), selected)
    }
    fn hit(mods: &str, key: &str) -> Option<&'static str> {
        hit_with(mods, key, false, json!({})).map(|h| h.id)
    }

    #[test]
    fn names_a_press_in_the_fixed_order() {
        assert_eq!(combo_of(&ev("ctrl shift", "p")).unwrap(), "Ctrl+Shift+P");
        assert_eq!(combo_of(&ev("alt", "Enter")).unwrap(), "Alt+Enter");
        assert_eq!(combo_of(&ev("", " ")).unwrap(), "Space");
        assert_eq!(combo_of(&ev("", "F2")).unwrap(), "F2");
        assert_eq!(combo_of(&ev("meta", "c")).unwrap(), "Ctrl+C");
    }

    #[test]
    fn waits_for_the_key_after_a_modifier() {
        assert_eq!(combo_of(&ev("ctrl", "Control")), None);
        assert_eq!(combo_of(&ev("shift", "Shift")), None);
    }

    #[test]
    fn reads_letters_and_digits_the_same_on_any_layout() {
        assert_eq!(combo_of(&coded("shift", "!", Some('1'))).unwrap(), "Shift+1");
        assert_eq!(combo_of(&coded("ctrl", "ı", Some('I'))).unwrap(), "Ctrl+I"); // Turkish Q
        assert_eq!(combo_of(&coded("ctrl", "с", Some('C'))).unwrap(), "Ctrl+C"); // Cyrillic
        assert_eq!(combo_of(&coded("", "ş", None)).unwrap(), "Ş");
    }

    #[test]
    fn puts_modifiers_in_order_and_drops_what_is_not_a_combo() {
        assert_eq!(parse_combo("Shift+Ctrl+p").unwrap(), "Ctrl+Shift+P");
        assert_eq!(parse_combo("Ctrl++").unwrap(), "Ctrl++");
        assert_eq!(parse_combo("Ctrl"), None);
        assert_eq!(parse_combo("Ctrl+Shift"), None);
        assert_eq!(parse_combo("ctrl+z"), None);
        assert_eq!(parse_combo(""), None);
        assert!(normalize_shortcuts(&json!({ "copy": [5] }))["copy"].is_empty());
    }

    #[test]
    fn finds_every_default_already_in_its_fixed_form() {
        for d in &SHORTCUTS {
            for k in d.keys {
                assert_eq!(parse_combo(k).as_deref(), Some(*k), "{} {k}", d.id);
            }
        }
    }

    #[test]
    fn keeps_the_keys_of_0_3_7() {
        assert_eq!(hit("ctrl", "z"), Some("undo"));
        assert_eq!(hit("ctrl", "y"), Some("redo"));
        assert_eq!(hit("ctrl shift", "Z"), Some("redo"));
        assert_eq!(hit("ctrl", "a"), Some("selectAll"));
        assert_eq!(hit("shift", "F10"), Some("menu"));
        assert_eq!(hit("", "ContextMenu"), Some("menu"));
        assert_eq!(hit("alt", "Enter"), Some("properties"));
        assert_eq!(hit("", "Enter"), Some("open"));
        assert_eq!(hit("ctrl", "c"), Some("copy"));
        assert_eq!(hit("ctrl", "x"), Some("cut"));
        assert_eq!(hit("ctrl", "v"), Some("paste"));
        assert_eq!(hit_with("ctrl shift", "C", true, json!({})).unwrap().id, "copyPath");
        assert_eq!(hit("", "Delete"), Some("delete"));
        assert_eq!(hit("shift", "Delete"), Some("deleteForGood"));
        assert_eq!(hit("ctrl shift", "N"), Some("newGroup"));
        assert_eq!(hit("ctrl", "e"), Some("customize"));
        assert_eq!(hit("", "F2"), Some("rename"));
        assert_eq!(hit("", "F5"), Some("refresh"));
        assert_eq!(hit("", " "), Some("quickLook"));
        assert_eq!(hit("", "Escape"), Some("back"));
    }

    #[test]
    fn opens_the_palette_unless_icons_are_selected() {
        assert_eq!(hit("ctrl shift", "P"), Some("palette"));
        assert_eq!(hit_with("ctrl shift", "P", true, json!({})).unwrap().id, "copyPath");
        assert_eq!(hit("ctrl shift", "C"), None);
    }

    #[test]
    fn walks_with_the_arrows_shift_extending_the_selection() {
        assert_eq!(hit_with("", "ArrowDown", false, json!({})), Some(Hit { id: "navDown", shift: false }));
        assert_eq!(hit_with("shift", "ArrowDown", false, json!({})), Some(Hit { id: "navDown", shift: true }));
        assert_eq!(hit("", "PageDown"), Some("pageNext"));
        assert_eq!(hit("", "Home"), Some("navFirst"));
        assert_eq!(hit("ctrl", "ArrowDown"), None);
    }

    #[test]
    fn leaves_plain_typing_to_search() {
        assert_eq!(hit("", "a"), None);
        assert_eq!(hit("shift", "Shift"), None);
    }

    #[test]
    fn keeps_the_other_scopes_apart() {
        let none = ShortcutMap::new();
        let id = |key: &str, scope| match_shortcut(&ev("", key), scope, &none, false).map(|h| h.id);
        assert_eq!(id("Escape", Scope::Search), Some("searchClose"));
        assert_eq!(id(" ", Scope::QuickLook), Some("qlClose"));
        assert_eq!(id("ArrowRight", Scope::QuickLook), Some("qlNext"));
        assert_eq!(id("F2", Scope::Search), None);
    }

    #[test]
    fn moves_and_turns_off_a_shortcut() {
        let changes = json!({ "rename": ["F3"], "refresh": [] });
        assert_eq!(hit_with("", "F2", false, changes.clone()), None);
        assert_eq!(hit_with("", "F3", false, changes.clone()).unwrap().id, "rename");
        assert_eq!(hit_with("", "F5", false, changes), None);
    }

    #[test]
    fn prefers_a_key_bound_with_shift_over_a_shift_extended_walk() {
        assert_eq!(hit_with("shift", "ArrowUp", false, json!({ "newGroup": ["Shift+ArrowUp"] })).unwrap().id, "newGroup");
    }

    #[test]
    fn keeps_known_ids_with_valid_combos_only() {
        let raw = json!({
            "rename": ["Shift+Ctrl+r", "Ctrl+Shift+R", "Ctrl+R", "bogus+", 3],
            "refresh": [],
            "nope": ["F1"],
            "undo": "Ctrl+Z",
        });
        assert_eq!(normalize_shortcuts(&raw), user(json!({ "rename": ["Ctrl+Shift+R", "Ctrl+R"], "refresh": [] })));
        assert_eq!(normalize_shortcuts(&json!({ "copy": ["A", "B", "C", "D", "E"] }))["copy"].len(), 4);
    }

    #[test]
    fn takes_anything_as_input() {
        for raw in [json!(null), json!("x"), json!([]), json!(1)] {
            assert!(normalize_shortcuts(&raw).is_empty());
        }
    }

    #[test]
    fn is_part_of_the_settings() {
        assert!(default_settings().shortcuts.is_empty());
        assert!(normalize_settings(&json!({})).shortcuts.is_empty());
        let s = normalize_settings(&json!({ "shortcuts": { "undo": ["Ctrl+U"] } }));
        assert_eq!(s.shortcuts, user(json!({ "undo": ["Ctrl+U"] })));
    }

    #[test]
    fn shows_arrows_esc_and_space_the_readable_way() {
        assert_eq!(format_combo("Shift+ArrowUp", &PLAIN), "Shift+↑");
        assert_eq!(format_combo("Escape", &PLAIN), "Esc");
        assert_eq!(format_combo("Ctrl+Shift+P", &PLAIN), "Ctrl+Shift+P");
    }

    #[test]
    fn puts_the_shortcut_after_a_native_menu_entry() {
        assert_eq!(menu_hint("rename", &ShortcutMap::new(), &PLAIN), "\tF2");
        assert_eq!(menu_hint("rename", &user(json!({ "rename": [] })), &PLAIN), "");
        let turkish = KeyTexts { ctrl: "Kontrol", ..PLAIN };
        assert_eq!(menu_hint("customize", &ShortcutMap::new(), &turkish), "\tKontrol+E");
    }

    #[test]
    fn names_win32_keys_like_browsers() {
        let name = |vk, printed| key_name(vk, printed).unwrap_or_default();
        assert_eq!(name(0x2e, None), "Delete");
        assert_eq!(name(0x71, None), "F2");
        assert_eq!(name(0x87, None), "F24");
        assert_eq!(name(0x0d, Some('\r')), "Enter");
        assert_eq!(name(0x20, Some(' ')), " ");
        assert_eq!(name(0x43, Some('\u{3}')), "c"); // Ctrl+C prints a control character
        assert_eq!(name(0xba, Some('ş')), "ş");
        assert_eq!(name(0x61, None), "1");
        assert_eq!(key_name(0xba, None), None); // a dead key
        for d in &SHORTCUTS {
            for k in d.keys {
                let key = split(k).1;
                let named = (1..=0xfe).filter_map(|vk| key_name(vk, None));
                let seen = named.map(|key| combo_of(&KeyPress { key, ..Default::default() })).any(|c| c.as_deref() == Some(key));
                assert!(seen, "no virtual key gives {key}");
            }
        }
    }

    #[test]
    fn knows_the_physical_letter_and_digit_keys() {
        assert_eq!(code_of_scan(0x02, false), Some('1'));
        assert_eq!(code_of_scan(0x0b, false), Some('0'));
        assert_eq!(code_of_scan(0x17, false), Some('I'));
        assert_eq!(code_of_scan(0x2e, false), Some('C'));
        assert_eq!(code_of_scan(0x27, false), None);
        assert_eq!(code_of_scan(0x10, true), None); // a media key
    }
}
