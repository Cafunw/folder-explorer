//! The layout and settings as the UI saves them (`src/types.ts`), for the native desktop. Raw JSON
//! goes through `normalize_layout` / `normalize_settings`; serializing gives the same JSON back, so
//! the web pages (settings, search) and the native desktop share one state.json.
//! Maps keep their insertion order, like the JS objects the layout rules were written for.

use indexmap::IndexMap;
use serde::{Deserialize, Serialize};
use serde_json::Value;

pub type Map<V> = IndexMap<String, V>;

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct Placement {
    pub m: String,
    pub p: i32,
    pub c: i32,
    pub r: i32,
    /// cells covered (fences, headings); None = 1
    #[serde(skip_serializing_if = "Option::is_none")]
    pub w: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub h: Option<i32>,
}

impl Placement {
    pub fn new(m: &str, p: i32, c: i32, r: i32) -> Self {
        Placement { m: m.to_string(), p, c, r, w: None, h: None }
    }
    pub fn cols(&self) -> i32 {
        self.w.unwrap_or(1)
    }
    pub fn rows(&self) -> i32 {
        self.h.unwrap_or(1)
    }
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum FolderStyle {
    Ios,
    Android,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum OpenStyle {
    Zoom,
    Spring,
    Flip,
    Blur,
    Fade,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct FolderLook {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub opacity: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub blur: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub radius: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub preview: Option<u8>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub panel_style: Option<FolderStyle>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub panel_opacity: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub border_width: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub border_color: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub shadow: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub gradient: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub glow: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub open_style: Option<OpenStyle>,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum GroupKind {
    Group,
    Smart,
    Live,
    Frequent,
    Temp,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum GroupDisplay {
    Panel,
    Fence,
    Stack,
    Tabs,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum SmartType {
    Shortcut,
    Folder,
    File,
    Document,
    Image,
    Video,
    Audio,
    Archive,
    Game,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum NameOp {
    Contains,
    StartsWith,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum AgeOp {
    NewerThan,
    OlderThan,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(tag = "field", rename_all = "lowercase")]
pub enum SmartCondition {
    Ext { value: Vec<String> },
    Name { op: NameOp, value: String },
    Type { value: SmartType },
    Age { op: AgeOp, days: f64 },
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct SmartRule {
    pub all: bool,
    pub conditions: Vec<SmartCondition>,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum LockMethod {
    Pin,
    Hello,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct GroupLock {
    pub method: LockMethod,
    pub hash: Option<String>,
    pub salt: Option<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct VirtualFolder {
    pub id: String,
    pub name: String,
    pub color: Option<String>,
    pub children: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub look: Option<FolderLook>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub kind: Option<GroupKind>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub display: Option<GroupDisplay>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rule: Option<SmartRule>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub exclude: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub limit: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub temp_days: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub added: Option<Map<i64>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub archive_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub active_tab: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lock: Option<GroupLock>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub collapsed: Option<bool>,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum HeadingStyle {
    Title,
    Divider,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum HeadingAlign {
    Left,
    Center,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct Heading {
    pub id: String,
    pub text: String,
    pub style: HeadingStyle,
    pub align: HeadingAlign,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub underline: Option<bool>,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
#[serde(default)]
pub struct Remembered {
    pub at: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub placement: Option<Placement>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub folder: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub index: Option<usize>,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
#[serde(default)]
pub struct Custom {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct Home {
    pub placement: Placement,
    pub at: i64,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub struct Usage {
    pub n: u32,
    pub last: i64,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Layout {
    pub version: u32,
    pub folders: Map<VirtualFolder>,
    pub placements: Map<Placement>,
    pub custom: Map<Custom>,
    pub remembered: Map<Remembered>,
    pub home: Map<Home>,
    pub imported_from_windows: bool,
    pub headings: Map<Heading>,
    pub usage: Map<Usage>,
}

// ---------------------------------------------------------------- settings

macro_rules! lowercase_enum {
    ($($name:ident { $($v:ident),* })*) => { $(
        #[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
        #[serde(rename_all = "lowercase")]
        pub enum $name { $($v),* }
    )* };
}
lowercase_enum! {
    ThemeMode { System, Light, Dark }
    WallpaperSource { Windows, Image, Color, Gradient }
    IconShape { None, Circle, Squircle, Square, Teardrop }
    PageTransition { Slide, Cube, Cards, Fade }
    HoverEffect { None, Lift, Grow, Tilt, Glow, Bounce, Magnify }
    IndicatorStyle { Dots, Line, Numbers, Hidden }
    IndicatorPosition { Bottom, Top, Left, Right }
    SelectionStyle { Fill, Outline, Glow }
    BatteryMode { Auto, Always, Off }
    Language { En, Tr, Zh }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Gradient {
    pub from: String,
    pub to: String,
    pub angle: f64,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct WallpaperSpec {
    pub source: WallpaperSource,
    pub image: Option<String>,
    pub color: String,
    pub gradient: Gradient,
    pub blur: f64,
    pub dim: f64,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct DayNight {
    pub enabled: bool,
    pub day_start: String,
    pub night_start: String,
    pub night: WallpaperSpec,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct WallpaperSettings {
    #[serde(flatten)]
    pub spec: WallpaperSpec,
    pub per_page: Map<WallpaperSpec>,
    pub day_night: DayNight,
    pub accent_from_wallpaper: bool,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct IconPack {
    pub name: String,
    pub map: Map<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct IconSettings {
    pub shape: IconShape,
    pub plate_color: Option<String>,
    pub plate_opacity: f64,
    pub inset: f64,
    pub pack: Option<IconPack>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct LabelSettings {
    pub font: String,
    pub size: f64,
    pub weight: u32,
    pub color: Option<String>,
    pub shadow: f64,
    pub hover_only: bool,
    pub show_size: bool,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct GroupBoxSettings {
    pub border_width: f64,
    pub border_color: Option<String>,
    pub border_opacity: f64,
    pub shadow: f64,
    pub gradient: bool,
    pub glow: f64,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct PageIndicatorSettings {
    pub style: IndicatorStyle,
    pub position: IndicatorPosition,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct SelectionSettings {
    pub color: Option<String>,
    pub style: SelectionStyle,
    pub marquee_radius: f64,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct SearchSettings {
    pub calculator: bool,
    pub recent_files: bool,
    pub files: bool,
    pub settings_pages: bool,
    pub web: bool,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct PerformanceSettings {
    /// paint the desktop without WebView2 when that is possible (pick.rs)
    pub low_ram: bool,
    pub game_mode: bool,
    pub battery_mode: BatteryMode,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct GridSettings {
    pub auto_size: bool,
    pub icon_size: f64,
    pub icon_scale: f64,
    pub cell_width: f64,
    pub cell_height: f64,
    pub labels: bool,
    pub label_lines: u32,
    pub auto_arrange: bool,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct FolderSettings {
    pub style: FolderStyle,
    pub preview: u8,
    pub radius: f64,
    pub panel_columns: u32,
    pub default_color: Option<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct TransparencySettings {
    pub folder_tile: f64,
    pub folder_tile_blur: f64,
    pub panel: f64,
    pub panel_blur: f64,
    pub label_bg: f64,
    pub icon_opacity: f64,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct AnimationSettings {
    pub speed: f64,
    pub reduce_motion: bool,
    pub open_style: OpenStyle,
    pub page_transition: PageTransition,
    pub parallax: bool,
    pub hover: HoverEffect,
    pub stiffness: f64,
    pub bounce: f64,
    pub sounds: bool,
    pub sound_volume: f64,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct BehaviorSettings {
    pub lock_layout: bool,
    pub start_with_windows: bool,
    pub show_system_icons: bool,
    pub type_to_search: bool,
    pub show_icons: bool,
    pub double_click_hide: bool,
    pub long_press_edit: bool,
    pub ctrl_wheel_zoom: bool,
    pub quick_look: bool,
    pub drop_on_app: bool,
    pub new_menu_entry: bool,
    pub check_updates: bool,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Settings {
    pub version: u32,
    pub language: Language,
    pub theme: ThemeMode,
    pub accent: String,
    pub wallpaper: WallpaperSettings,
    pub icons: IconSettings,
    pub labels: LabelSettings,
    pub group_box: GroupBoxSettings,
    pub page_indicator: PageIndicatorSettings,
    pub selection: SelectionSettings,
    pub search: SearchSettings,
    pub performance: PerformanceSettings,
    pub grid: GridSettings,
    pub folders: FolderSettings,
    pub transparency: TransparencySettings,
    pub animation: AnimationSettings,
    pub behavior: BehaviorSettings,
    /// changed keyboard shortcuts only: id → combos like "Ctrl+Shift+P", [] = off
    pub shortcuts: Map<Vec<String>>,
    pub custom_look: Option<Value>,
}
