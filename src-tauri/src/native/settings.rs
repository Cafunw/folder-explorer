//! Settings: the defaults, the merge of unknown persisted JSON with them, and the rules that turn
//! settings into what a painter draws (colours, shadows, radii). Mirrors `src/settings.ts`; where
//! that file writes a CSS string, this one returns its numbers.

use serde::de::value::{Error as DeError, StrDeserializer};
use serde::de::{Deserialize, IntoDeserializer};
use serde_json::Value;

use super::shortcuts::normalize_shortcuts;
use super::types::*;
use super::visual::draws_wallpaper;

fn default_wallpaper() -> WallpaperSpec {
    WallpaperSpec {
        source: WallpaperSource::Windows,
        image: None,
        color: "#1f2937".into(),
        gradient: Gradient { from: "#1e3a8a".into(), to: "#7c3aed".into(), angle: 135.0 },
        blur: 0.0,
        dim: 0.0,
    }
}

pub fn default_settings() -> Settings {
    Settings {
        version: 1,
        language: Language::En,
        theme: ThemeMode::System,
        accent: "#3b82f6".into(),
        wallpaper: WallpaperSettings {
            spec: default_wallpaper(),
            per_page: Map::new(),
            day_night: DayNight {
                enabled: false,
                day_start: "07:00".into(),
                night_start: "19:00".into(),
                night: WallpaperSpec { source: WallpaperSource::Color, color: "#0b1020".into(), ..default_wallpaper() },
            },
            accent_from_wallpaper: false,
        },
        icons: IconSettings { shape: IconShape::None, plate_color: None, plate_opacity: 0.9, inset: 0.18, pack: None },
        labels: LabelSettings {
            font: String::new(),
            size: 12.0,
            weight: 400,
            color: None,
            shadow: 0.6,
            hover_only: false,
            show_size: false,
        },
        group_box: GroupBoxSettings {
            border_width: 0.0,
            border_color: None,
            border_opacity: 0.25,
            shadow: 0.0,
            gradient: false,
            glow: 0.0,
        },
        page_indicator: PageIndicatorSettings { style: IndicatorStyle::Dots, position: IndicatorPosition::Bottom },
        selection: SelectionSettings { color: None, style: SelectionStyle::Fill, marquee_radius: 4.0 },
        search: SearchSettings { calculator: true, recent_files: true, files: true, settings_pages: true, web: true },
        performance: PerformanceSettings { game_mode: true, battery_mode: BatteryMode::Auto },
        grid: GridSettings {
            auto_size: true,
            icon_size: 48.0,
            icon_scale: 1.0,
            cell_width: 84.0,
            cell_height: 96.0,
            labels: true,
            label_lines: 2,
            auto_arrange: false,
        },
        folders: FolderSettings { style: FolderStyle::Ios, preview: 3, radius: 0.26, panel_columns: 5, default_color: None },
        transparency: TransparencySettings {
            folder_tile: 0.32,
            folder_tile_blur: 16.0,
            panel: 0.42,
            panel_blur: 36.0,
            label_bg: 0.0,
            icon_opacity: 1.0,
        },
        animation: AnimationSettings {
            speed: 1.0,
            reduce_motion: false,
            open_style: OpenStyle::Zoom,
            page_transition: PageTransition::Slide,
            parallax: false,
            hover: HoverEffect::None,
            stiffness: 1.0,
            bounce: 1.0,
            sounds: false,
            sound_volume: 0.5,
        },
        behavior: BehaviorSettings {
            lock_layout: false,
            start_with_windows: false,
            show_system_icons: true,
            type_to_search: true,
            show_icons: true,
            double_click_hide: true,
            long_press_edit: true,
            ctrl_wheel_zoom: true,
            quick_look: true,
            drop_on_app: true,
            new_menu_entry: true,
            check_updates: true,
        },
        shortcuts: Map::new(),
        custom_look: None,
    }
}

pub const ACCENTS: [&str; 10] = [
    "#3b82f6", "#6366f1", "#8b5cf6", "#ec4899", "#ef4444", "#f97316", "#eab308", "#22c55e", "#14b8a6", "#64748b",
];

pub const FOLDER_COLORS: [&str; 9] =
    ["#ef4444", "#f97316", "#eab308", "#22c55e", "#14b8a6", "#3b82f6", "#8b5cf6", "#ec4899", "#64748b"];

// ---------------------------------------------------------------- reading unknown JSON

/// A possibly missing JSON value; a key of anything that is not an object is missing too.
#[derive(Clone, Copy)]
struct Raw<'a>(Option<&'a Value>);

impl<'a> Raw<'a> {
    fn at(self, key: &str) -> Raw<'a> {
        Raw(self.0.and_then(|v| v.get(key)))
    }
    fn text(self) -> Option<&'a str> {
        self.0.and_then(Value::as_str)
    }
    fn clamp(self, min: f64, max: f64, def: f64) -> f64 {
        let n = self.0.and_then(Value::as_f64).filter(|n| n.is_finite()).unwrap_or(def);
        // `<=` also turns -0 into 0, like Math.max
        if n <= min {
            min
        } else if n >= max {
            max
        } else {
            n
        }
    }
    fn string(self, def: &str) -> String {
        self.text().filter(|s| !s.is_empty()).unwrap_or(def).to_string()
    }
    fn bool(self, def: bool) -> bool {
        self.0.and_then(Value::as_bool).unwrap_or(def)
    }
    fn one_of<T: Deserialize<'a>>(self, def: T) -> T {
        let parse = |s: &'a str| {
            let d: StrDeserializer<'a, DeError> = s.into_deserializer();
            T::deserialize(d).ok()
        };
        self.text().and_then(parse).unwrap_or(def)
    }
    fn one_of_numbers(self, options: &[u32], def: u32) -> u32 {
        let n = self.0.and_then(Value::as_f64);
        options.iter().copied().find(|o| n == Some(f64::from(*o))).unwrap_or(def)
    }
    fn color(self) -> Option<String> {
        self.text().filter(|s| is_hex_color(s)).map(str::to_string)
    }
    fn time(self, def: &str) -> String {
        self.text().filter(|s| is_time(s)).unwrap_or(def).to_string()
    }
}

/// "#" and 3 to 8 hex digits.
fn is_hex_color(s: &str) -> bool {
    s.strip_prefix('#').is_some_and(|h| (3..=8).contains(&h.len()) && h.bytes().all(|b| b.is_ascii_hexdigit()))
}

/// "HH:MM"
fn is_time(s: &str) -> bool {
    let &[h1, h2, b':', m1, m2] = s.as_bytes() else { return false };
    let hour = match h1 {
        b'0' | b'1' => h2.is_ascii_digit(),
        b'2' => (b'0'..=b'3').contains(&h2),
        _ => false,
    };
    hour && (b'0'..=b'5').contains(&m1) && m2.is_ascii_digit()
}

/// `${monitorId}|${page}`
fn is_page_key(k: &str) -> bool {
    k.rsplit_once('|').is_some_and(|(monitor, page)| {
        !monitor.is_empty()
            && !monitor.contains(['\n', '\r', '\u{2028}', '\u{2029}'])
            && !page.is_empty()
            && page.bytes().all(|b| b.is_ascii_digit())
    })
}

fn normalize_wallpaper(wp: Raw, d: &WallpaperSpec) -> WallpaperSpec {
    let gradient = wp.at("gradient");
    WallpaperSpec {
        source: wp.at("source").one_of(d.source),
        image: wp.at("image").text().map(str::to_string),
        color: wp.at("color").string(&d.color),
        gradient: Gradient {
            from: gradient.at("from").string(&d.gradient.from),
            to: gradient.at("to").string(&d.gradient.to),
            angle: gradient.at("angle").clamp(0.0, 360.0, d.gradient.angle),
        },
        blur: wp.at("blur").clamp(0.0, 60.0, d.blur),
        dim: wp.at("dim").clamp(0.0, 0.8, d.dim),
    }
}

fn normalize_pack(pack: Raw, language: Language) -> Option<IconPack> {
    let mut map = Map::new();
    let mut add = |k: &str, v: &Value| {
        let k = k.to_lowercase();
        // assigning a string to a JS object's `__proto__` does nothing
        if let Some(v) = v.as_str().filter(|v| !v.is_empty() && k != "__proto__") {
            map.insert(k, v.to_string());
        }
    };
    match pack.at("map").0 {
        Some(Value::Object(m)) => m.iter().for_each(|(k, v)| add(k, v)),
        Some(Value::Array(a)) => a.iter().enumerate().for_each(|(i, v)| add(&i.to_string(), v)),
        _ => {}
    }
    // i18n: hIconPack
    let unnamed = match language {
        Language::En => "Icon pack",
        Language::Tr => "Simge paketi",
    };
    (!map.is_empty()).then(|| IconPack { name: pack.at("name").string(unnamed), map })
}

/// Merge unknown persisted JSON with defaults and clamp every value.
pub fn normalize_settings(raw: &Value) -> Settings {
    let d = default_settings();
    let r = Raw(Some(raw));
    let language = r.at("language").one_of(d.language);
    let wp = r.at("wallpaper");
    let dn = wp.at("dayNight");
    let mut per_page = Map::new();
    if let Some(pages) = wp.at("perPage").0.and_then(Value::as_object) {
        for (k, v) in pages {
            if is_page_key(k) && (v.is_object() || v.is_array()) {
                per_page.insert(k.clone(), normalize_wallpaper(Raw(Some(v)), &default_wallpaper()));
            }
        }
    }
    let ic = r.at("icons");
    let lb = r.at("labels");
    let gb = r.at("groupBox");
    let pi = r.at("pageIndicator");
    let se = r.at("selection");
    let sr = r.at("search");
    let pf = r.at("performance");
    let g = r.at("grid");
    let f = r.at("folders");
    let tr = r.at("transparency");
    let an = r.at("animation");
    let be = r.at("behavior");
    Settings {
        version: 1,
        language,
        theme: r.at("theme").one_of(d.theme),
        accent: r.at("accent").string(&d.accent),
        wallpaper: WallpaperSettings {
            spec: normalize_wallpaper(wp, &default_wallpaper()),
            per_page,
            day_night: DayNight {
                enabled: dn.at("enabled").bool(d.wallpaper.day_night.enabled),
                day_start: dn.at("dayStart").time(&d.wallpaper.day_night.day_start),
                night_start: dn.at("nightStart").time(&d.wallpaper.day_night.night_start),
                night: normalize_wallpaper(dn.at("night"), &d.wallpaper.day_night.night),
            },
            accent_from_wallpaper: wp.at("accentFromWallpaper").bool(d.wallpaper.accent_from_wallpaper),
        },
        icons: IconSettings {
            shape: ic.at("shape").one_of(d.icons.shape),
            plate_color: ic.at("plateColor").color(),
            plate_opacity: ic.at("plateOpacity").clamp(0.0, 1.0, d.icons.plate_opacity),
            inset: ic.at("inset").clamp(0.0, 0.35, d.icons.inset),
            pack: normalize_pack(ic.at("pack"), language),
        },
        labels: LabelSettings {
            font: lb.at("font").text().unwrap_or(&d.labels.font).to_string(),
            size: lb.at("size").clamp(10.0, 18.0, d.labels.size),
            weight: lb.at("weight").one_of_numbers(&[400, 500, 600, 700], d.labels.weight),
            color: lb.at("color").color(),
            shadow: lb.at("shadow").clamp(0.0, 1.0, d.labels.shadow),
            hover_only: lb.at("hoverOnly").bool(d.labels.hover_only),
            show_size: lb.at("showSize").bool(d.labels.show_size),
        },
        group_box: GroupBoxSettings {
            border_width: gb.at("borderWidth").clamp(0.0, 4.0, d.group_box.border_width),
            border_color: gb.at("borderColor").color(),
            border_opacity: gb.at("borderOpacity").clamp(0.0, 1.0, d.group_box.border_opacity),
            shadow: gb.at("shadow").clamp(0.0, 1.0, d.group_box.shadow),
            gradient: gb.at("gradient").bool(d.group_box.gradient),
            glow: gb.at("glow").clamp(0.0, 1.0, d.group_box.glow),
        },
        page_indicator: PageIndicatorSettings {
            style: pi.at("style").one_of(d.page_indicator.style),
            position: pi.at("position").one_of(d.page_indicator.position),
        },
        selection: SelectionSettings {
            color: se.at("color").color(),
            style: se.at("style").one_of(d.selection.style),
            marquee_radius: se.at("marqueeRadius").clamp(0.0, 12.0, d.selection.marquee_radius),
        },
        search: SearchSettings {
            calculator: sr.at("calculator").bool(d.search.calculator),
            recent_files: sr.at("recentFiles").bool(d.search.recent_files),
            files: sr.at("files").bool(d.search.files),
            settings_pages: sr.at("settingsPages").bool(d.search.settings_pages),
            web: sr.at("web").bool(d.search.web),
        },
        performance: PerformanceSettings {
            game_mode: pf.at("gameMode").bool(d.performance.game_mode),
            battery_mode: pf.at("batteryMode").one_of(d.performance.battery_mode),
        },
        grid: GridSettings {
            auto_size: g.at("autoSize").bool(d.grid.auto_size),
            icon_size: g.at("iconSize").clamp(24.0, 128.0, d.grid.icon_size),
            icon_scale: js_round(g.at("iconScale").clamp(0.5, 3.0, d.grid.icon_scale) * 100.0) / 100.0,
            cell_width: g.at("cellWidth").clamp(56.0, 200.0, d.grid.cell_width),
            cell_height: g.at("cellHeight").clamp(56.0, 220.0, d.grid.cell_height),
            labels: g.at("labels").bool(d.grid.labels),
            label_lines: g.at("labelLines").one_of_numbers(&[1, 2, 3], d.grid.label_lines),
            auto_arrange: g.at("autoArrange").bool(d.grid.auto_arrange),
        },
        folders: FolderSettings {
            style: f.at("style").one_of(d.folders.style),
            preview: f.at("preview").one_of_numbers(&[2, 3], u32::from(d.folders.preview)) as u8,
            radius: f.at("radius").clamp(0.0, 0.5, d.folders.radius),
            panel_columns: js_round(f.at("panelColumns").clamp(3.0, 8.0, f64::from(d.folders.panel_columns))) as u32,
            default_color: f.at("defaultColor").text().map(str::to_string),
        },
        transparency: TransparencySettings {
            folder_tile: tr.at("folderTile").clamp(0.0, 1.0, d.transparency.folder_tile),
            folder_tile_blur: tr.at("folderTileBlur").clamp(0.0, 40.0, d.transparency.folder_tile_blur),
            panel: tr.at("panel").clamp(0.0, 1.0, d.transparency.panel),
            panel_blur: tr.at("panelBlur").clamp(0.0, 80.0, d.transparency.panel_blur),
            label_bg: tr.at("labelBg").clamp(0.0, 1.0, d.transparency.label_bg),
            icon_opacity: tr.at("iconOpacity").clamp(0.2, 1.0, d.transparency.icon_opacity),
        },
        animation: AnimationSettings {
            speed: an.at("speed").clamp(0.25, 3.0, d.animation.speed),
            reduce_motion: an.at("reduceMotion").bool(d.animation.reduce_motion),
            open_style: an.at("openStyle").one_of(d.animation.open_style),
            page_transition: an.at("pageTransition").one_of(d.animation.page_transition),
            parallax: an.at("parallax").bool(d.animation.parallax),
            hover: an.at("hover").one_of(d.animation.hover),
            stiffness: an.at("stiffness").clamp(0.5, 2.0, d.animation.stiffness),
            bounce: an.at("bounce").clamp(0.0, 2.0, d.animation.bounce),
            sounds: an.at("sounds").bool(d.animation.sounds),
            sound_volume: an.at("soundVolume").clamp(0.0, 1.0, d.animation.sound_volume),
        },
        behavior: BehaviorSettings {
            lock_layout: be.at("lockLayout").bool(d.behavior.lock_layout),
            start_with_windows: be.at("startWithWindows").bool(d.behavior.start_with_windows),
            show_system_icons: be.at("showSystemIcons").bool(d.behavior.show_system_icons),
            type_to_search: be.at("typeToSearch").bool(d.behavior.type_to_search),
            show_icons: be.at("showIcons").bool(d.behavior.show_icons),
            double_click_hide: be.at("doubleClickHide").bool(d.behavior.double_click_hide),
            long_press_edit: be.at("longPressEdit").bool(d.behavior.long_press_edit),
            ctrl_wheel_zoom: be.at("ctrlWheelZoom").bool(d.behavior.ctrl_wheel_zoom),
            quick_look: be.at("quickLook").bool(d.behavior.quick_look),
            drop_on_app: be.at("dropOnApp").bool(d.behavior.drop_on_app),
            new_menu_entry: be.at("newMenuEntry").bool(d.behavior.new_menu_entry),
            check_updates: be.at("checkUpdates").bool(d.behavior.check_updates),
        },
        shortcuts: normalize_shortcuts(r.at("shortcuts").0.unwrap_or(&Value::Null)),
        // only the shape is checked here: the settings window drops wrong keys and clamps values when it is restored
        custom_look: r.at("customLook").0.filter(|v| v.is_object()).cloned(),
    }
}

// ---------------------------------------------------------------- numbers the way JS rounds them

/// `Math.round`: halves go up, also below zero.
pub(super) fn js_round(x: f64) -> f64 {
    let floor = x.floor();
    if x - floor >= 0.5 {
        floor + 1.0
    } else {
        floor
    }
}

/// `+x.toFixed(digits)`: formatting alone rounds an exact half to even, toFixed away from zero.
fn fixed(x: f64, digits: i32) -> f64 {
    // a half at this digit is exactly representable only as an odd multiple of 2^-(digits + 1)
    if (x * 2f64.powi(digits + 1)).abs() % 2.0 == 1.0 {
        let p = 10f64.powi(digits);
        return ((x * p).abs().ceil() / p).copysign(x);
    }
    format!("{x:.*}", digits as usize).parse().unwrap_or(x)
}

// ---------------------------------------------------------------- colours

/// Not premultiplied, alpha 0..1.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Rgba {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: f64,
}

impl Rgba {
    pub const fn new(r: u8, g: u8, b: u8, a: f64) -> Self {
        Rgba { r, g, b, a }
    }
    /// `color-mix(in srgb, self a%, transparent)`
    pub fn fade(self, a: f64) -> Self {
        Rgba { a: self.a * a, ..self }
    }
}

const fn white(a: f64) -> Rgba {
    Rgba::new(255, 255, 255, a)
}
const fn black(a: f64) -> Rgba {
    Rgba::new(0, 0, 0, a)
}

/// The 24-bit value of a hex colour, read the way `parseInt(…, 16)` does: up to the first character
/// that is no digit; None when there is no digit at all.
pub(super) fn hex_value(hex: &str) -> Option<i32> {
    let h: Vec<char> = hex.replacen('#', "", 1).chars().collect();
    let full: String = if h.len() == 3 {
        h.iter().flat_map(|c| [*c, *c]).collect()
    } else {
        h.into_iter().chain(std::iter::repeat('0')).take(6).collect()
    };
    let s = full.trim_start();
    let (sign, s) = match s.strip_prefix('-') {
        Some(rest) => (-1, rest),
        None => (1, s.strip_prefix('+').unwrap_or(s)),
    };
    let s = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")).unwrap_or(s);
    let end = s.find(|c: char| !c.is_ascii_hexdigit()).unwrap_or(s.len());
    i32::from_str_radix(&s[..end], 16).ok().map(|n| sign * n)
}

pub fn hex_to_rgb(hex: &str) -> (u8, u8, u8) {
    let n = hex_value(hex).unwrap_or(0);
    ((n >> 16 & 255) as u8, (n >> 8 & 255) as u8, (n & 255) as u8)
}

/// A hex colour at an alpha; alpha digits in the hex are ignored.
pub fn rgba(hex: &str, a: f64) -> Rgba {
    let (r, g, b) = hex_to_rgb(hex);
    Rgba { r, g, b, a }
}

/// A colour CSS uses as it is written (label, selection, wallpaper colours): `#rgba` and
/// `#rrggbbaa` carry their own alpha.
pub fn parse_color(hex: &str) -> Rgba {
    let h = hex.trim_start_matches('#');
    let alpha = match h.len() {
        4 if h.is_ascii() => u8::from_str_radix(&h[3..], 16).ok().map(|a| a * 17),
        8 if h.is_ascii() => u8::from_str_radix(&h[6..], 16).ok(),
        _ => None,
    };
    let a = alpha.map_or(1.0, |a| f64::from(a) / 255.0);
    // the first three digits of `#rgba` are a short colour of their own
    rgba(if h.len() == 4 && h.is_ascii() { &h[..3] } else { h }, a)
}

/// Whether the dark theme applies.
pub fn resolve_theme(mode: ThemeMode, system_dark: bool) -> bool {
    match mode {
        ThemeMode::System => system_dark,
        ThemeMode::Light => false,
        ThemeMode::Dark => true,
    }
}

/// The accent in use; `wallpaper_accent` = the one taken from the wallpaper, None = none yet.
pub fn effective_accent<'a>(s: &'a Settings, wallpaper_accent: Option<&'a str>) -> &'a str {
    wallpaper_accent.filter(|c| s.wallpaper.accent_from_wallpaper && !c.is_empty()).unwrap_or(&s.accent)
}

// ---------------------------------------------------------------- icon plates and labels

/// Corner radii as fractions of the plate's size: top left, top right, bottom right, bottom left.
pub fn plate_radius(shape: IconShape) -> [f64; 4] {
    match shape {
        IconShape::Circle => [0.5; 4],
        IconShape::Squircle => [0.31; 4],
        IconShape::Square => [0.12; 4],
        IconShape::Teardrop => [0.5, 0.5, 0.14, 0.5],
        IconShape::None => [0.0; 4],
    }
}

pub fn plate_color(s: &Settings, dark: bool) -> Rgba {
    rgba(s.icons.plate_color.as_deref().unwrap_or(if dark { "#26262c" } else { "#ffffff" }), s.icons.plate_opacity)
}

/// The font family the user chose for labels; None = the system font.
pub fn label_font(font: &str) -> Option<String> {
    (!font.is_empty()).then(|| font.replace(['"', '\\'], ""))
}

/// One layer of a CSS `box-shadow` / `text-shadow`: offset, blur radius (not the Gaussian's sigma,
/// which is half of it), colour; `inset` = inside the box.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Shadow {
    pub x: f64,
    pub y: f64,
    pub blur: f64,
    pub color: Rgba,
    pub inset: bool,
}

fn is_dark_color(hex: &str) -> bool {
    let (r, g, b) = hex_to_rgb(hex);
    0.2126 * f64::from(r) + 0.7152 * f64::from(g) + 0.0722 * f64::from(b) < 110.0
}

/// Label text shadow for a strength 0..1 (0.6 = the classic desktop look), a tight and a wide
/// layer, the tight one on top; dark text gets a light halo. None = no shadow.
pub fn label_shadow(strength: f64, color: Option<&str>) -> Option<[Shadow; 2]> {
    if strength <= 0.0 {
        return None;
    }
    let halo = color.is_some_and(|c| !c.is_empty() && is_dark_color(c));
    let layer = |y: f64, blur: f64, a: f64| {
        let a = fixed(a, 2);
        Shadow { x: 0.0, y, blur: fixed(blur, 2), color: if halo { white(a) } else { black(a) }, inset: false }
    };
    Some([
        layer(1.0, 1.0 + 2.0 * strength, (1.42 * strength).min(1.0)),
        layer(0.0, 2.0 + 7.0 * strength, 0.75 * strength),
    ])
}

// ---------------------------------------------------------------- group boxes

/// The global group box with a group's own look on top.
pub fn resolve_group_box(g: &GroupBoxSettings, look: Option<&FolderLook>) -> GroupBoxSettings {
    let Some(look) = look else { return g.clone() };
    GroupBoxSettings {
        border_width: look.border_width.unwrap_or(g.border_width),
        border_color: look.border_color.clone().or_else(|| g.border_color.clone()),
        border_opacity: g.border_opacity,
        shadow: look.shadow.unwrap_or(g.shadow),
        gradient: look.gradient.unwrap_or(g.gradient),
        glow: look.glow.unwrap_or(g.glow),
    }
}

/// The light from above on a group box: `top` at the upper edge, fading out at `end` of the height.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Sheen {
    pub top: Rgba,
    pub end: f64,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Border {
    pub width: f64,
    pub color: Rgba,
}

/// The pieces of a group box; None = that effect is off (keep the element's own default).
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct GroupBoxParts {
    pub border: Option<Border>,
    pub drop: Option<Shadow>,
    pub glow: Option<Shadow>,
    pub gradient: Option<Sheen>,
}

/// `tint` = the group's colour, else the effective accent (inner glow without a border colour).
pub fn group_box_parts(b: &GroupBoxSettings, tint: &str, dark: bool) -> GroupBoxParts {
    let own = b.border_color.as_deref();
    GroupBoxParts {
        border: (b.border_width > 0.0).then(|| Border {
            width: b.border_width,
            color: rgba(own.unwrap_or(if dark { "#ffffff" } else { "#000000" }), b.border_opacity),
        }),
        drop: (b.shadow > 0.0).then(|| Shadow {
            x: 0.0,
            y: fixed(2.0 + 10.0 * b.shadow, 2),
            blur: fixed(6.0 + 24.0 * b.shadow, 2),
            color: black(fixed(0.18 + 0.4 * b.shadow, 2)),
            inset: false,
        }),
        glow: (b.glow > 0.0).then(|| Shadow {
            x: 0.0,
            y: 0.0,
            blur: fixed(6.0 + 14.0 * b.glow, 2),
            color: rgba(own.unwrap_or(tint), fixed(0.25 + 0.6 * b.glow, 2)),
            inset: true,
        }),
        gradient: b.gradient.then_some(Sheen { top: white(0.32), end: 0.65 }),
    }
}

/// Shadows of a box drawn as a group (fence, open panel), the topmost first. `base` = the element's
/// own shadow, kept when the group box has no drop shadow.
pub fn group_box_shadows(p: &GroupBoxParts, base: &[Shadow]) -> Vec<Shadow> {
    let mut out = p.drop.map_or_else(|| base.to_vec(), |d| vec![d]);
    out.extend(p.glow);
    out
}

#[derive(Clone, PartialEq, Debug)]
pub struct GroupTile {
    pub background: Rgba,
    /// over the background
    pub gradient: Option<Sheen>,
    pub border: Border,
    /// the topmost first
    pub shadows: Vec<Shadow>,
}

/// Fill, border and shadows of a group tile. At 0 % opacity the default fill, edge and shadow
/// vanish; explicit group-box effects stay. `color` = the group's own colour.
pub fn group_tile(color: Option<&str>, opacity: f64, b: &GroupBoxSettings, accent: &str, dark: bool) -> GroupTile {
    let visible = opacity > 0.005;
    let edge = (opacity / 0.25).min(1.0);
    let p = group_box_parts(b, color.unwrap_or(accent), dark);
    let own = color.filter(|c| !c.is_empty());
    let shine = Shadow { x: 0.0, y: 1.0, blur: 0.0, color: white(fixed(0.25 * edge, 3)), inset: true };
    let drop = Shadow { x: 0.0, y: 3.0, blur: 10.0, color: black(fixed(0.22 * edge, 3)), inset: false };
    GroupTile {
        background: own.map_or(white(opacity), |c| rgba(c, (opacity * 1.5).min(1.0))),
        gradient: p.gradient,
        border: p.border.unwrap_or(Border { width: 1.0, color: white(fixed(0.22 * edge, 3)) }),
        shadows: [visible.then_some(shine), p.drop.or(visible.then_some(drop)), p.glow].into_iter().flatten().collect(),
    }
}

// ---------------------------------------------------------------- the theme as a whole

/// What the web pages get as CSS variables on :root, as numbers.
#[derive(Clone, PartialEq, Debug)]
pub struct Theme {
    pub dark: bool,
    pub accent: Rgba,
    pub accent_soft: Rgba,
    pub accent_softer: Rgba,
    /// background of open groups, menus and dialogs, at the panel opacity
    pub glass: Rgba,
    /// None = no plate behind the icons
    pub plate: Option<Rgba>,
    pub plate_radius: [f64; 4],
    /// icon margin inside the plate, a fraction of its size
    pub plate_pad: f64,
    pub label_color: Rgba,
    pub label_bg: Rgba,
    pub label_shadow: Option<[Shadow; 2]>,
    pub selection: Rgba,
}

pub fn theme_of(s: &Settings, system_dark: bool, wallpaper_accent: Option<&str>) -> Theme {
    let dark = resolve_theme(s.theme, system_dark);
    let accent = effective_accent(s, wallpaper_accent);
    let panel = s.transparency.panel;
    Theme {
        dark,
        accent: parse_color(accent),
        accent_soft: rgba(accent, 0.28),
        accent_softer: rgba(accent, 0.16),
        glass: if dark { Rgba::new(24, 24, 28, panel) } else { Rgba::new(250, 250, 252, panel) },
        plate: (s.icons.shape != IconShape::None).then(|| plate_color(s, dark)),
        plate_radius: plate_radius(s.icons.shape),
        plate_pad: fixed(s.icons.inset * 100.0, 2) / 100.0,
        label_color: parse_color(s.labels.color.as_deref().unwrap_or("#ffffff")),
        label_bg: black(s.transparency.label_bg * 0.6),
        label_shadow: label_shadow(s.labels.shadow, s.labels.color.as_deref()),
        selection: parse_color(s.selection.color.as_deref().unwrap_or(accent)),
    }
}

/// Some wallpaper (main, night or a page's own) is painted by us, not Windows' own shown through.
pub fn paints_wallpaper(wp: &WallpaperSettings) -> bool {
    let draws = |x: &WallpaperSpec| draws_wallpaper(x, false, false);
    draws(&wp.spec) || (wp.day_night.enabled && draws(&wp.day_night.night)) || wp.per_page.values().any(draws)
}

// ---------------------------------------------------------------- motion

/// Seconds; `bounce` 0..1 as framer-motion's duration-based springs take it. Duration 0 = jump.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Spring {
    pub duration: f64,
    pub bounce: f64,
}

pub const SPRING_DURATION: f64 = 0.42;
pub const SPRING_BOUNCE: f64 = 0.18;

/// Spring transition honouring the animation speed, stiffness and bounce settings; `duration` and
/// `bounce` are the effect's own, usually `SPRING_DURATION` and `SPRING_BOUNCE`.
pub fn spring(a: &AnimationSettings, duration: f64, bounce: f64) -> Spring {
    if a.reduce_motion {
        return Spring { duration: 0.0, bounce: 0.0 };
    }
    Spring { duration: duration / (a.speed * a.stiffness), bounce: (bounce * a.bounce).min(0.9) }
}

pub const TWEEN_DURATION: f64 = 0.2;
/// cubic-bezier control points of every tween
pub const TWEEN_EASE: [f64; 4] = [0.2, 0.8, 0.2, 1.0];

/// Seconds a tween takes (usually `TWEEN_DURATION` at normal speed); 0 = jump.
pub fn tween(a: &AnimationSettings, duration: f64) -> f64 {
    if a.reduce_motion {
        0.0
    } else {
        duration / a.speed
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn empty_input_gives_the_defaults() {
        for raw in [json!(null), json!({}), json!([]), json!("x"), json!(3)] {
            assert_eq!(normalize_settings(&raw), default_settings(), "{raw}");
        }
        let saved = serde_json::to_value(default_settings()).unwrap();
        assert_eq!(normalize_settings(&saved), default_settings());
    }

    #[test]
    fn clamps_rounds_and_drops_wrong_types() {
        let s = normalize_settings(&json!({
            "grid": { "iconScale": 1.005, "iconSize": 1e9, "labelLines": 3.0, "cellWidth": "90" },
            "folders": { "panelColumns": 4.5, "preview": 4 },
            "labels": { "weight": "700", "color": "#12", "font": "" },
            "theme": { "dark": null },
            "icons": { "pack": { "map": { "Chrome": "a.png", "x": "", "y": 2 } } },
            "wallpaper": {
                "perPage": { "M|1": [], "M|1 ": {}, "|1": {}, "a|b|20": {} },
                "dayNight": { "dayStart": "24:00", "nightStart": "23:59" },
            },
            "customLook": [1],
        }));
        assert_eq!(s.grid.icon_scale, 1.0);
        assert_eq!((s.grid.icon_size, s.grid.label_lines, s.grid.cell_width), (128.0, 3, 84.0));
        assert_eq!((s.folders.panel_columns, s.folders.preview), (5, 3));
        assert_eq!((s.labels.weight, s.labels.color), (400, None));
        assert_eq!(s.theme, ThemeMode::System);
        let pack = s.icons.pack.unwrap();
        assert_eq!((pack.name.as_str(), pack.map.len(), pack.map["chrome"].as_str()), ("Icon pack", 1, "a.png"));
        assert_eq!(s.wallpaper.per_page.keys().collect::<Vec<_>>(), ["M|1", "a|b|20"]);
        assert_eq!((&*s.wallpaper.day_night.day_start, &*s.wallpaper.day_night.night_start), ("07:00", "23:59"));
        assert_eq!(s.custom_look, None);
    }

    #[test]
    fn rounds_like_js() {
        assert_eq!([2.5, -2.5, 0.49999999999999994, 1.4].map(js_round), [3.0, -2.0, 0.0, 1.0]);
        // 0.125 is an exact half, 1.005 lies just below one
        assert_eq!([0.125, -0.125, 1.005, 2.2].map(|x| fixed(x, 2)), [0.13, -0.13, 1.0, 2.2]);
    }

    #[test]
    fn reads_colours() {
        assert_eq!(hex_to_rgb("#1e3a8a"), (0x1e, 0x3a, 0x8a));
        assert_eq!(hex_to_rgb("#abc"), (0xaa, 0xbb, 0xcc));
        assert_eq!(hex_to_rgb("red"), (0, 0, 0));
        assert_eq!(parse_color("#ff000080"), Rgba::new(255, 0, 0, 128.0 / 255.0));
        assert_eq!(parse_color("#f008"), Rgba::new(255, 0, 0, 136.0 / 255.0));
        assert_eq!(parse_color("#ffffff"), Rgba::new(255, 255, 255, 1.0));
    }

    #[test]
    fn the_wallpaper_accent_needs_the_setting() {
        let mut s = default_settings();
        assert_eq!(effective_accent(&s, Some("#111111")), "#3b82f6");
        s.wallpaper.accent_from_wallpaper = true;
        assert_eq!(effective_accent(&s, Some("#111111")), "#111111");
        assert_eq!(effective_accent(&s, None), "#3b82f6");
    }

    #[test]
    fn plate_radius_per_shape() {
        assert_eq!(plate_radius(IconShape::None), [0.0; 4]);
        assert_eq!(plate_radius(IconShape::Circle), [0.5; 4]);
        assert_eq!(plate_radius(IconShape::Teardrop)[2], 0.14);
    }

    #[test]
    fn label_shadow_none_at_0_classic_at_06_light_halo_for_dark_text() {
        assert_eq!(label_shadow(0.0, None), None);
        let layer = |y, blur, a| Shadow { x: 0.0, y, blur, color: Rgba::new(0, 0, 0, a), inset: false };
        assert_eq!(label_shadow(0.6, None), Some([layer(1.0, 2.2, 0.85), layer(0.0, 6.2, 0.45)]));
        let halo = label_shadow(0.6, Some("#111111")).unwrap();
        assert!(halo.iter().all(|s| (s.color.r, s.color.g, s.color.b) == (255, 255, 255)));
    }

    #[test]
    fn group_box_defaults_change_nothing_per_group_look_wins() {
        let d = default_settings();
        let large = [Shadow { x: 0.0, y: 12.0, blur: 40.0, color: Rgba::new(0, 0, 0, 0.35), inset: false }];
        let off = group_box_parts(&d.group_box, "#ff0000", true);
        assert_eq!(off, GroupBoxParts { border: None, drop: None, glow: None, gradient: None });
        assert_eq!(group_box_shadows(&off, &large), large);
        let look = FolderLook { border_width: Some(2.0), glow: Some(0.5), gradient: Some(true), ..Default::default() };
        let p = group_box_parts(&resolve_group_box(&d.group_box, Some(&look)), &d.accent, false);
        assert_eq!(p.border, Some(Border { width: 2.0, color: Rgba::new(0, 0, 0, 0.25) }));
        let glow = p.glow.unwrap();
        assert_eq!(glow.color, rgba(&d.accent, 0.55));
        assert!(glow.inset && p.gradient.is_some());
        assert_eq!(group_box_shadows(&p, &large), [large[0], glow]);
    }

    #[test]
    fn group_tile_keeps_the_default_look_and_drops_it_at_0_opacity() {
        let d = default_settings();
        let def = group_tile(None, 0.32, &d.group_box, &d.accent, true);
        assert_eq!(def.border.width, 1.0);
        assert_eq!(def.background, Rgba::new(255, 255, 255, 0.32));
        assert!(def.shadows.iter().any(|s| (s.y, s.blur) == (3.0, 10.0)));
        let gone = group_tile(Some("#ff0000"), 0.0, &d.group_box, &d.accent, true);
        assert!(gone.shadows.is_empty());
        let framed = GroupBoxSettings { border_width: 3.0, shadow: 1.0, ..d.group_box };
        let framed = group_tile(None, 0.0, &framed, &d.accent, true);
        assert_eq!(framed.border.width, 3.0);
        assert!(framed.shadows.iter().any(|s| s.color == Rgba::new(0, 0, 0, 0.58)));
    }

    #[test]
    fn motion_follows_the_animation_settings() {
        let mut a = default_settings().animation;
        (a.speed, a.stiffness, a.bounce) = (2.0, 0.5, 2.0);
        assert_eq!(spring(&a, SPRING_DURATION, SPRING_BOUNCE), Spring { duration: 0.42, bounce: 0.36 });
        assert_eq!(spring(&a, 0.42, 0.6).bounce, 0.9);
        assert_eq!(tween(&a, TWEEN_DURATION), 0.1);
        a.reduce_motion = true;
        assert_eq!(spring(&a, 0.42, 0.18).duration, 0.0);
        assert_eq!(tween(&a, 0.2), 0.0);
    }
}
