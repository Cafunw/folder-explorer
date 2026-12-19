//! Pure helpers for the visual settings on the desktop: wallpaper choice, day / night clock, accent
//! from the wallpaper, icon pack lookup. Mirrors `src/visual.ts`.

use std::collections::HashMap;

use super::settings::{hex_value, js_round};
use super::types::*;
use super::DesktopItem;

// ---------------------------------------------------------------- day / night

const DAY_MS: i64 = 24 * 60 * 60_000;

fn ms_of(hm: &str) -> i64 {
    let mut parts = hm.split(':').map(|p| p.trim().parse::<i64>().unwrap_or(0));
    (parts.next().unwrap_or(0) * 60 + parts.next().unwrap_or(0)) * 60_000
}

/// Night = from `night_start` up to `day_start` (local time); equal times = never night.
/// `day_ms` = milliseconds since local midnight, by the clock on the wall.
pub fn is_night(day_ms: i64, day_start: &str, night_start: &str) -> bool {
    let d = ms_of(day_start);
    let n = ms_of(night_start);
    if n > d {
        day_ms >= n || day_ms < d
    } else {
        day_ms >= n && day_ms < d
    }
}

/// Milliseconds until the next day ↔ night switch; None when there is none. Counts on a 24-hour
/// day: check `is_night` again now and then, so a clock change in between is noticed.
pub fn ms_to_next_switch(day_ms: i64, day_start: &str, night_start: &str) -> Option<i64> {
    let (d, n) = (ms_of(day_start), ms_of(night_start));
    let until = |at: i64| if at <= day_ms { at + DAY_MS - day_ms } else { at - day_ms };
    (d != n).then(|| until(d).min(until(n)))
}

// ---------------------------------------------------------------- wallpaper choice

#[derive(Clone, PartialEq, Debug)]
pub struct WallpaperChoice<'a> {
    pub key: String,
    pub spec: &'a WallpaperSpec,
}

/// The wallpaper of a monitor's page: its own (per page) > the night one (at night) > the main one.
pub fn wallpaper_for<'a>(wp: &'a WallpaperSettings, monitor_id: &str, page: i32, night: bool) -> WallpaperChoice<'a> {
    let page_key = format!("{monitor_id}|{page}");
    if let Some(spec) = wp.per_page.get(&page_key) {
        WallpaperChoice { key: format!("page:{page_key}"), spec }
    } else if night && wp.day_night.enabled {
        WallpaperChoice { key: "night".into(), spec: &wp.day_night.night }
    } else {
        WallpaperChoice { key: "main".into(), spec: &wp.spec }
    }
}

/// We paint this wallpaper ourselves (else the transparent window shows Windows' own, no parallax).
/// Windows' own is painted too when it is blurred: the real one behind the window can't be. Not
/// while a live wallpaper app (`live`: Wallpaper Engine…) draws over it: the picture Windows
/// reports is not what is on screen, so it stays unblurred. `over` = the desktop is in front of the
/// apps (a group or dialog is open): Windows' own is painted then too, or the apps would show through.
pub fn draws_wallpaper(spec: &WallpaperSpec, live: bool, over: bool) -> bool {
    spec.source != WallpaperSource::Windows || ((spec.blur > 0.0 || over) && !live)
}

/// A blurred "windows" wallpaper under a live one is blurred by Windows behind our window (acrylic);
/// in front of the apps (`over`) a live one is too, as nothing else can hide them.
pub fn blurs_behind(spec: &WallpaperSpec, live: bool, over: bool) -> bool {
    live && spec.source == WallpaperSource::Windows && (spec.blur > 0.0 || over)
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Area {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

/// Where a wallpaper image (iw × ih) lands in its box, placed like Windows does (`tile` aside).
/// `position` as in `WallpaperInfo`: "fill", "fit", "stretch", "center", "span".
pub fn wallpaper_rect(position: &str, iw: f64, ih: f64, area: Area) -> Area {
    let (sx, sy) = (area.w / iw, area.h / ih);
    let scale = match position {
        "stretch" => return area,
        "center" => 1.0,
        "fit" => sx.min(sy),
        _ => sx.max(sy), // fill, span: cover
    };
    let (w, h) = (iw * scale, ih * scale);
    Area { x: area.x + (area.w - w) / 2.0, y: area.y + (area.h - h) / 2.0, w, h }
}

/// Parallax shift per page (px): a tenth of the width, less with many pages (overscan ≤ 30 %).
pub fn parallax_step(width: f64, pages: usize) -> f64 {
    if pages > 1 {
        width * (0.3 / (pages - 1) as f64).min(0.1)
    } else {
        0.0
    }
}

// ---------------------------------------------------------------- accent from the wallpaper

/// Hue in degrees; `d` = max - min, not 0.
fn hue_of(r: f64, g: f64, b: f64, max: f64, d: f64) -> f64 {
    let h = if max == r {
        ((g - b) / d) % 6.0
    } else if max == g {
        (b - r) / d + 2.0
    } else {
        (r - g) / d + 4.0
    } * 60.0;
    if h < 0.0 {
        h + 360.0
    } else {
        h
    }
}

fn rgb_to_hsv(r: f64, g: f64, b: f64) -> (f64, f64, f64) {
    let max = r.max(g).max(b);
    let d = max - r.min(g).min(b);
    if d > 0.0 {
        (hue_of(r, g, b, max, d), d / max, max / 255.0)
    } else {
        (0.0, 0.0, max / 255.0)
    }
}

fn rgb_to_hsl(r: f64, g: f64, b: f64) -> (f64, f64, f64) {
    let (r, g, b) = (r / 255.0, g / 255.0, b / 255.0);
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let l = (max + min) / 2.0;
    let d = max - min;
    if d == 0.0 {
        return (0.0, 0.0, l);
    }
    (hue_of(r, g, b, max, d), d / (1.0 - (2.0 * l - 1.0).abs()), l)
}

fn hsl_to_hex(h: f64, s: f64, l: f64) -> String {
    let c = (1.0 - (2.0 * l - 1.0).abs()) * s;
    let x = c * (1.0 - ((h / 60.0) % 2.0 - 1.0).abs());
    let m = l - c / 2.0;
    let (r, g, b) = if h < 60.0 {
        (c, x, 0.0)
    } else if h < 120.0 {
        (x, c, 0.0)
    } else if h < 180.0 {
        (0.0, c, x)
    } else if h < 240.0 {
        (0.0, x, c)
    } else if h < 300.0 {
        (x, 0.0, c)
    } else {
        (c, 0.0, x)
    };
    let byte = |v: f64| js_round((v + m) * 255.0) as u8;
    format!("#{:02x}{:02x}{:02x}", byte(r), byte(g), byte(b))
}

const BUCKETS: usize = 36;

/// A usable accent from RGBA pixel data: the hue that covers the most vivid area wins (saturation ×
/// brightness weighs each pixel), then it is brought into a readable saturation / lightness range.
/// "#rrggbb"; None for a grey / black / white picture.
pub fn dominant_color(px: &[u8]) -> Option<String> {
    let mut weights = [0.0; BUCKETS];
    let mut sums = [[0.0; 3]; BUCKETS];
    let mut count = 0.0;
    let mut vivid = 0.0;
    for [r, g, b, a] in px.as_chunks::<4>().0 {
        if *a < 128 {
            continue;
        }
        count += 1.0;
        let rgb = [r, g, b].map(|c| f64::from(*c));
        let (h, s, v) = rgb_to_hsv(rgb[0], rgb[1], rgb[2]);
        if s < 0.15 || v < 0.15 {
            continue;
        }
        let weight = s * v;
        let k = (h / (360.0 / BUCKETS as f64)).floor() as usize % BUCKETS;
        weights[k] += weight;
        for (sum, c) in sums[k].iter_mut().zip(rgb) {
            *sum += c * weight;
        }
        vivid += weight;
    }
    if count == 0.0 || vivid / count < 0.02 {
        return None;
    }
    let around = |k: usize| [(k + BUCKETS - 1) % BUCKETS, k, (k + 1) % BUCKETS];
    let mut best = 0;
    let mut best_score = -1.0;
    for k in 0..BUCKETS {
        let [before, _, after] = around(k);
        let score = weights[k] + 0.5 * (weights[before] + weights[after]);
        if score > best_score {
            best_score = score;
            best = k;
        }
    }
    let total: f64 = around(best).iter().map(|k| weights[*k]).sum();
    let mean = |c: usize| around(best).iter().map(|k| sums[*k][c]).sum::<f64>() / total;
    let (h, s, l) = rgb_to_hsl(mean(0), mean(1), mean(2));
    Some(hsl_to_hex(h, s.clamp(0.45, 0.85), l.clamp(0.45, 0.6)))
}

/// `dominant_color` of a few solid colours ("#rrggbb"), e.g. a colour or gradient wallpaper.
pub fn accent_from_colors(colors: &[&str]) -> Option<String> {
    let px: Vec<u8> = colors
        .iter()
        .filter_map(|c| hex_value(c))
        .flat_map(|n| [(n >> 16) as u8, (n >> 8) as u8, n as u8, 255])
        .collect();
    dominant_color(&px)
}

// ---------------------------------------------------------------- icon pack

/// Loose key: lowercase letters and digits only ("Google-Chrome" ≡ "google chrome" ≡ "googlechrome").
pub fn loose_key(s: &str) -> String {
    s.to_lowercase().chars().filter(|c| c.is_alphanumeric()).collect()
}

/// An icon pack's names ready for lookups; build it once per pack.
#[derive(Clone, Default, Debug)]
pub struct PackIndex {
    exact: HashMap<String, String>,
    loose: HashMap<String, String>,
}

impl PackIndex {
    pub fn new(map: &Map<String>) -> Self {
        let mut index = PackIndex::default();
        for (k, v) in map {
            index.exact.insert(k.clone(), v.clone());
            let loose = loose_key(k);
            if !loose.is_empty() {
                // the first of two names that only differ in punctuation
                index.loose.entry(loose).or_insert_with(|| v.clone());
            }
        }
        index
    }

    /// First candidate name that the pack has an icon for (exact lowercased key, then loose key).
    pub fn find<S: AsRef<str>>(&self, names: &[S]) -> Option<&str> {
        let icon = |n: &S| {
            let exact = self.exact.get(&n.as_ref().to_lowercase()).filter(|v| !v.is_empty());
            exact.or_else(|| self.loose.get(&loose_key(n.as_ref())).filter(|v| !v.is_empty()))
        };
        names.iter().filter(|n| !n.as_ref().is_empty()).find_map(icon).map(String::as_str)
    }
}

/// File name without folder and extension.
pub fn stem_of(path: &str) -> &str {
    let base = path.trim_end_matches(['\\', '/']).rsplit(['\\', '/']).next().unwrap_or(path);
    match base.rfind('.') {
        Some(dot) if dot > 0 => &base[..dot],
        _ => base,
    }
}

/// Common icon-pack names of the system icons (their shell names are localized).
fn system_names(id: &str) -> Option<&'static [&'static str]> {
    Some(match id {
        "::{20d04fe0-3aea-1069-a2d8-08002b30309d}" => &["this pc", "computer", "my computer"],
        "::{645ff040-5081-101b-9f08-00aa002f954e}" => &["recycle bin", "trash", "user trash"],
        "::{f02c1a0d-be21-4350-88b0-7367fc96ef3c}" => &["network"],
        "::{5399e694-6ce5-4d6c-8fce-1d8870fdcba0}" => &["control panel"],
        "::{26ee0668-a00a-44d7-9371-beb064c98683}" => &["control panel"],
        "::{59031a47-3f72-44a7-89c5-5595fe6b30ee}" => &["user files", "user", "home"],
        _ => return None,
    })
}

/// Names an icon pack may use for an item, best first: shell display name, file stem, system aliases.
pub fn pack_names(item: &DesktopItem) -> Vec<String> {
    let Some(sys) = system_names(&item.id) else {
        return vec![item.name.clone(), stem_of(&item.path).to_string()];
    };
    let mut names = Vec::new();
    if item.recycle_full == Some(true) {
        names.extend(sys.iter().map(|n| format!("{n} full")));
    }
    names.push(item.name.clone());
    names.extend(sys.iter().map(|n| n.to_string()));
    names
}

#[cfg(test)]
mod tests {
    use super::super::settings::{normalize_settings, paints_wallpaper};
    use super::*;
    use serde_json::json;

    const HOUR: i64 = 3_600_000;

    fn at(h: i64, m: i64, s: i64) -> i64 {
        ((h * 60 + m) * 60 + s) * 1000
    }

    #[test]
    fn is_night_between_night_start_and_day_start() {
        assert!(is_night(at(6, 59, 0), "07:00", "19:00"));
        assert!(!is_night(at(7, 0, 0), "07:00", "19:00"));
        assert!(!is_night(at(18, 59, 59), "07:00", "19:00"));
        assert!(is_night(at(19, 0, 0), "07:00", "19:00"));
        assert!(is_night(at(0, 0, 0), "07:00", "19:00"));
    }

    #[test]
    fn handles_a_night_that_starts_after_midnight() {
        assert!(!is_night(at(0, 30, 0), "09:00", "01:00"));
        assert!(is_night(at(1, 0, 0), "09:00", "01:00"));
        assert!(is_night(at(8, 59, 0), "09:00", "01:00"));
        assert!(!is_night(at(12, 0, 0), "09:00", "01:00"));
    }

    #[test]
    fn never_switches_when_both_times_are_equal() {
        assert!(!is_night(at(3, 0, 0), "07:00", "07:00"));
        assert!(!is_night(at(7, 0, 0), "07:00", "07:00"));
        assert_eq!(ms_to_next_switch(at(3, 0, 0), "07:00", "07:00"), None);
    }

    #[test]
    fn finds_the_next_switch_time() {
        let next = |ms| ms_to_next_switch(ms, "07:00", "19:00").unwrap();
        assert_eq!(next(at(6, 0, 0)), HOUR);
        assert_eq!(next(at(7, 0, 0)), 12 * HOUR);
        assert_eq!(next(at(12, 30, 0)), 6 * HOUR + HOUR / 2);
        assert_eq!(next(at(20, 0, 0)), 11 * HOUR);
        assert_eq!(next(at(18, 59, 59)), 1000);
    }

    fn choice_settings(enabled: bool) -> WallpaperSettings {
        normalize_settings(&json!({
            "wallpaper": {
                "source": "color",
                "color": "#112233",
                "perPage": { "\\\\.\\DISPLAY1|1": { "source": "gradient" } },
                "dayNight": { "enabled": enabled, "night": { "source": "color", "color": "#000000" } },
            },
        }))
        .wallpaper
    }

    #[test]
    fn per_page_then_night_then_main() {
        let wp = choice_settings(true);
        let own = wallpaper_for(&wp, "\\\\.\\DISPLAY1", 1, true);
        assert_eq!((own.key.as_str(), own.spec.source), ("page:\\\\.\\DISPLAY1|1", WallpaperSource::Gradient));
        let night = wallpaper_for(&wp, "\\\\.\\DISPLAY1", 0, true);
        assert_eq!((night.key.as_str(), night.spec.color.as_str()), ("night", "#000000"));
        let main = wallpaper_for(&wp, "\\\\.\\DISPLAY1", 0, false);
        assert_eq!((main.key.as_str(), main.spec.color.as_str()), ("main", "#112233"));
        assert_eq!(wallpaper_for(&wp, "\\\\.\\DISPLAY2", 1, false).key, "main");
    }

    #[test]
    fn ignores_night_when_day_night_is_off() {
        assert_eq!(wallpaper_for(&choice_settings(false), "x", 0, true).key, "main");
    }

    #[test]
    fn parallax_overscan_stays_within_30_percent() {
        assert_eq!(parallax_step(1000.0, 1), 0.0);
        assert_eq!(parallax_step(1000.0, 2), 100.0);
        assert!((parallax_step(1000.0, 7) * 6.0 - 300.0).abs() < 0.005);
    }

    fn windows(blur: f64) -> WallpaperSettings {
        let mut wp = normalize_settings(&json!({ "wallpaper": { "source": "windows", "dim": 0.3 } })).wallpaper;
        wp.spec.blur = blur;
        wp
    }

    #[test]
    fn paints_windows_own_wallpaper_only_to_blur_it() {
        let plain = windows(0.0);
        assert!(!draws_wallpaper(&plain.spec, false, false));
        assert!(!paints_wallpaper(&plain));
        let blurred = windows(12.0);
        assert!(draws_wallpaper(&blurred.spec, false, false));
        assert!(paints_wallpaper(&blurred));
        assert!(draws_wallpaper(&choice_settings(true).spec, false, false));
    }

    #[test]
    fn leaves_a_live_wallpaper_alone_instead_of_painting_windows_saved_picture() {
        let blurred = windows(12.0).spec;
        let image = WallpaperSpec { source: WallpaperSource::Image, ..blurred.clone() };
        assert!(!draws_wallpaper(&blurred, true, false));
        assert!(draws_wallpaper(&image, true, false)); // ours is ours
        // ...and has Windows blur it behind the window, live
        assert!(blurs_behind(&blurred, true, false));
        assert!(!blurs_behind(&blurred, false, false)); // a still picture: painted, strength adjustable
        assert!(!blurs_behind(&windows(0.0).spec, true, false));
        assert!(!blurs_behind(&image, true, false));
    }

    #[test]
    fn hides_the_apps_behind_the_desktop_while_it_is_in_front_of_them() {
        let plain = windows(0.0).spec;
        assert!(draws_wallpaper(&plain, false, true)); // Windows' picture, painted by us
        assert!(!draws_wallpaper(&plain, true, true)); // a live one can't be painted...
        assert!(blurs_behind(&plain, true, true)); // ...so Windows blurs what is behind
        assert!(!blurs_behind(&plain, false, true));
        assert!(!draws_wallpaper(&plain, false, false)); // behind the apps: transparent, as before
    }

    #[test]
    fn places_windows_wallpaper_like_windows_does() {
        let area = |x, y, w, h| Area { x, y, w, h };
        let screen = area(0.0, 0.0, 1920.0, 1080.0);
        // a 1000 × 1000 image on a 1920 × 1080 monitor
        let place = |position| wallpaper_rect(position, 1000.0, 1000.0, screen);
        assert_eq!(place("fill"), area(0.0, -420.0, 1920.0, 1920.0));
        assert_eq!(place("fit"), area(420.0, 0.0, 1080.0, 1080.0));
        assert_eq!(place("stretch"), screen);
        assert_eq!(place("center"), area(460.0, 40.0, 1000.0, 1000.0));
        // span: covers the whole box of all monitors, which starts left of this one
        let all = area(-1920.0, 0.0, 3840.0, 1080.0);
        assert_eq!(wallpaper_rect("fill", 3840.0, 1080.0, all), all);
    }

    fn fill(rgba: [u8; 4], n: usize) -> Vec<u8> {
        rgba.repeat(n)
    }
    fn channels(hex: &str) -> [f64; 3] {
        let n = hex_value(hex).unwrap();
        [n >> 16 & 255, n >> 8 & 255, n & 255].map(f64::from)
    }
    fn hue(hex: &str) -> f64 {
        let [r, g, b] = channels(hex);
        rgb_to_hsv(r, g, b).0
    }

    #[test]
    fn picks_the_vivid_hue_over_grey() {
        let px = [fill([220, 30, 30, 255], 100), fill([128, 128, 128, 255], 300)].concat();
        assert!(hue(&dominant_color(&px).unwrap()) < 15.0);
    }

    #[test]
    fn weighs_area_against_vividness() {
        let px = [fill([20, 40, 110, 255], 100), fill([250, 230, 20, 255], 30)].concat();
        let h = hue(&dominant_color(&px).unwrap());
        assert!(h > 200.0 && h < 240.0, "{h}");
    }

    #[test]
    fn returns_none_for_grey_black_or_white_pictures() {
        assert_eq!(dominant_color(&fill([128, 128, 128, 255], 50)), None);
        assert_eq!(dominant_color(&[fill([0, 0, 0, 255], 50), fill([255; 4], 50)].concat()), None);
        assert_eq!(dominant_color(&[]), None);
    }

    #[test]
    fn ignores_transparent_pixels() {
        let px = [fill([0, 200, 0, 0], 500), fill([40, 90, 230, 255], 10)].concat();
        assert!(hue(&dominant_color(&px).unwrap()) > 200.0);
    }

    #[test]
    fn keeps_the_accent_readable() {
        // very light pink
        if let Some(c) = dominant_color(&fill([255, 240, 245, 255], 10)) {
            let [r, g, b] = channels(&c);
            assert!((r.max(g).max(b) + r.min(g).min(b)) / 510.0 <= 0.61);
        }
        let c = accent_from_colors(&["#1e3a8a", "#7c3aed"]).unwrap();
        assert!(c.len() == 7 && c.starts_with('#') && c[1..].bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')));
        assert_eq!(accent_from_colors(&["#808080"]), None);
    }

    fn pack() -> PackIndex {
        let names = [
            ("google chrome", "C:\\p\\google chrome.png"),
            ("visual-studio-code", "C:\\p\\vsc.svg"),
            ("spotify", "C:\\p\\spotify.png"),
            ("trash", "C:\\p\\trash.png"),
            ("user-trash-full", "C:\\p\\trash-full.png"),
        ];
        PackIndex::new(&names.into_iter().map(|(k, v)| (k.to_string(), v.to_string())).collect())
    }
    fn item(name: &str, path: &str) -> DesktopItem {
        DesktopItem {
            id: "x".into(),
            kind: "file",
            path: path.into(),
            parsing_name: String::new(),
            name: name.into(),
            ext: ".lnk".into(),
            is_shortcut: true,
            is_public: false,
            modified: 0,
            size: 0,
            icon_version: "1".into(),
            recycle_full: None,
        }
    }
    const X: &str = "C:\\Users\\a\\Desktop\\x.lnk";

    #[test]
    fn matches_the_display_name_exact_or_loose() {
        let p = pack();
        assert_eq!(p.find(&pack_names(&item("Google Chrome", X))), Some("C:\\p\\google chrome.png"));
        assert_eq!(p.find(&pack_names(&item("Visual Studio Code", X))), Some("C:\\p\\vsc.svg"));
    }

    #[test]
    fn falls_back_to_the_file_stem_then_to_later_names() {
        let p = pack();
        let music = item("Müzik", "C:\\Users\\a\\Desktop\\Spotify.lnk");
        assert_eq!(p.find(&pack_names(&music)), Some("C:\\p\\spotify.png"));
        assert_eq!(p.find(&["", "nothing", "SPOTIFY"]), Some("C:\\p\\spotify.png"));
        assert_eq!(p.find(&pack_names(&item("Belge", X))), None);
        assert_eq!(p.find(&["constructor", "toString", "__proto__"]), None);
    }

    #[test]
    fn knows_the_system_icons_by_their_usual_pack_names() {
        let p = pack();
        let mut bin = item("Geri Dönüşüm Kutusu", "::{645FF040-5081-101B-9F08-00AA002F954E}");
        bin.id = "::{645ff040-5081-101b-9f08-00aa002f954e}".into();
        bin.kind = "system";
        assert_eq!(p.find(&pack_names(&bin)), Some("C:\\p\\trash.png"));
        bin.recycle_full = Some(true);
        assert_eq!(p.find(&pack_names(&bin)), Some("C:\\p\\trash-full.png"));
    }

    #[test]
    fn stems_paths() {
        assert_eq!(stem_of("C:\\Program Files\\Google\\Chrome\\Application\\chrome.exe"), "chrome");
        assert_eq!(stem_of("C:\\a\\.hidden"), ".hidden");
        assert_eq!(stem_of("C:\\a\\Klasör\\"), "Klasör");
    }
}
