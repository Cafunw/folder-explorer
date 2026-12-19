//! Group kinds: smart rules (auto collection), frequent (usage), temp (arrival times), tabs.
//! Pure like model.rs: operations return a new layout, None = nothing changed.

use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};
use std::sync::OnceLock;

use super::model::{bound_usage, is_folder_id, is_heading_id, parent_map};
use super::types::*;
use super::DesktopItem;

const DAY: f64 = 24.0 * 3600.0 * 1000.0;
pub const DEFAULT_FREQUENT_LIMIT: u32 = 12;
pub const DEFAULT_TEMP_DAYS: f64 = 7.0;
/// id of the tabs view's tab for the loose (non-group) children
pub const GENERAL_TAB: &str = "general";
/// an open counts half as much after three weeks
const USAGE_HALF_LIFE: f64 = 21.0 * DAY;

// ---------------------------------------------------------------- classification

#[rustfmt::skip]
const EXTS: [(SmartType, &[&str]); 5] = [
    (SmartType::Document, &[
        ".pdf", ".doc", ".docx", ".docm", ".odt", ".rtf", ".txt", ".md", ".xls", ".xlsx", ".xlsm", ".ods", ".csv",
        ".ppt", ".pptx", ".odp", ".epub", ".xps", ".oxps", ".pages", ".numbers", ".key", ".one", ".tex",
    ]),
    (SmartType::Image, &[
        ".png", ".jpg", ".jpeg", ".jfif", ".gif", ".bmp", ".webp", ".tif", ".tiff", ".svg", ".ico", ".heic", ".heif",
        ".avif", ".psd", ".raw", ".cr2", ".nef", ".arw", ".dng",
    ]),
    (SmartType::Video, &[
        ".mp4", ".mkv", ".avi", ".mov", ".wmv", ".webm", ".flv", ".m4v", ".mpg", ".mpeg", ".3gp", ".ts", ".m2ts",
    ]),
    (SmartType::Audio, &[
        ".mp3", ".wav", ".flac", ".aac", ".ogg", ".oga", ".m4a", ".wma", ".opus", ".aiff", ".mid", ".midi",
    ]),
    (SmartType::Archive, &[
        ".zip", ".rar", ".7z", ".tar", ".gz", ".tgz", ".bz2", ".xz", ".zst", ".iso", ".cab", ".img",
    ]),
];

/// Game launchers, stores and well-known games. A shortcut whose name contains one of these as
/// whole words (any case) is a "game". Written the way `fold` returns them.
#[rustfmt::skip]
pub const GAME_KEYWORDS: &[&str] = &[
    "steam", "epic games", "epic games launcher", "riot client", "valorant", "league of legends", "legends of runeterra",
    "teamfight tactics", "rockstar games", "rockstar games launcher", "battle.net", "blizzard", "ubisoft connect", "uplay",
    "ea", "ea app", "ea desktop", "origin", "gog galaxy", "gog", "xbox", "minecraft", "minecraft launcher", "tlauncher",
    "lunar client", "badlion client", "feather client", "modrinth", "curseforge", "prism launcher", "multimc", "roblox",
    "roblox player", "counter-strike", "counter-strike 2", "cs2", "cs:go", "dota 2", "team fortress 2", "fortnite",
    "genshin impact", "honkai", "honkai star rail", "zenless zone zero", "hoyoplay", "wuthering waves", "overwatch",
    "call of duty", "warzone", "apex legends", "rocket league", "pubg", "battlegrounds", "gta", "grand theft auto",
    "red dead redemption", "the sims", "sims 4", "world of warcraft", "hearthstone", "diablo", "starcraft",
    "ea sports fc", "fifa", "efootball", "pes", "euro truck simulator", "american truck simulator", "rainbow six",
    "destiny 2", "warframe", "osu!", "elden ring", "cyberpunk 2077", "the witcher", "terraria", "stardew valley",
    "among us", "fall guys", "palworld", "lethal company", "battlefield", "assassin's creed", "far cry", "forza",
    "halo", "sea of thieves", "marvel rivals", "the finals", "path of exile", "lost ark", "new world", "metin2",
    "knight online", "wolfteam", "zula", "point blank", "playnite", "heroic games launcher", "amazon games",
    "itch", "geforce now", "ubisoft", "riot games", "hytale", "brawlhalla", "paladins", "smite", "dead by daylight",
    "dayz", "arma 3", "escape from tarkov", "war thunder", "world of tanks", "world of warships",
];

/// Accented letters (Unicode canonical decompositions), one string per plain letter: the letter,
/// then the forms it replaces. Compatibility ideographs are left out.
#[rustfmt::skip]
const ACCENTED: &[&str] = &[
    "aàáâãäåāăąǎǟǡǻȁȃȧḁạảấầẩẫậắằẳẵặ", "cçćĉċčḉ", "eèéêëēĕėęěȅȇȩḕḗḙḛḝẹẻẽếềểễệ", "iìíîïĩīĭįǐȉȋḭḯỉị",
    "nñńņňǹṅṇṉṋ", "oòóôõöōŏőơǒǫǭȍȏȫȭȯȱṍṏṑṓọỏốồổỗộớờởỡợ", "uùúûüũūŭůűųưǔǖǘǚǜȕȗṳṵṷṹṻụủứừửữự", "yýÿŷȳẏẙỳỵỷỹ",
    "dďḋḍḏḑḓ", "gĝğġģǧǵḡ", "hĥȟḣḥḧḩḫẖ", "jĵǰ", "kķǩḱḳḵ", "lĺļľḷḹḻḽ", "rŕŗřȑȓṙṛṝṟ", "sśŝşšșṡṣṥṧṩ",
    "tţťțṫṭṯṱẗ", "wŵẁẃẅẇẉẘ", "zźżžẑẓẕ", "æǣǽ", "ʒǯ", "øǿ", "ʹ\u{374}", ";\u{37e}", "¨΅῁῭\u{1fee}",
    "·\u{387}", "ιΐίϊἰἱἲἳἴἵἶἷὶ\u{1f77}\u{1fbe}ῐῑῒ\u{1fd3}ῖῗ", "αάἀἁἂἃἄἅἆἇὰ\u{1f71}ᾀᾁᾂᾃᾄᾅᾆᾇᾰᾱᾲᾳᾴᾶᾷ",
    "εέἐἑἒἓἔἕὲ\u{1f73}", "ηήἠἡἢἣἤἥἦἧὴ\u{1f75}ᾐᾑᾒᾓᾔᾕᾖᾗῂῃῄῆῇ", "υΰϋύὐὑὒὓὔὕὖὗὺ\u{1f7b}ῠῡῢ\u{1fe3}ῦῧ",
    "οόὀὁὂὃὄὅὸ\u{1f79}", "ωώὠὡὢὣὤὥὦὧὼ\u{1f7d}ᾠᾡᾢᾣᾤᾥᾦᾧῲῳῴῶῷ", "ϒϓϔ", "ийѝӣӥ", "еѐёӗ", "гѓ", "ії", "кќ",
    "уўӯӱӳ", "ѵѷ", "жӂӝ", "аӑӓ", "әӛ", "зӟ", "оӧ", "өӫ", "эӭ", "чӵ", "ыӹ", "\u{627}\u{622}\u{623}\u{625}",
    "\u{648}\u{624}", "\u{64a}\u{626}", "\u{6d5}\u{6c0}", "\u{6c1}\u{6c2}", "\u{6d2}\u{6d3}",
    "\u{928}\u{929}", "\u{930}\u{931}", "\u{933}\u{934}", "\u{915}\u{958}", "\u{916}\u{959}",
    "\u{917}\u{95a}", "\u{91c}\u{95b}", "\u{921}\u{95c}", "\u{922}\u{95d}", "\u{92b}\u{95e}",
    "\u{92f}\u{95f}", "\u{9a1}\u{9dc}", "\u{9a2}\u{9dd}", "\u{9af}\u{9df}", "\u{a32}\u{a33}",
    "\u{a38}\u{a36}", "\u{a16}\u{a59}", "\u{a17}\u{a5a}", "\u{a1c}\u{a5b}", "\u{a2b}\u{a5e}",
    "\u{b21}\u{b5c}", "\u{b22}\u{b5d}", "\u{b92}\u{b94}", "\u{f42}\u{f43}", "\u{f4c}\u{f4d}",
    "\u{f51}\u{f52}", "\u{f56}\u{f57}", "\u{f5b}\u{f5c}", "\u{f40}\u{f69}", "\u{1025}\u{1026}",
    "\u{1b05}\u{1b06}", "\u{1b07}\u{1b08}", "\u{1b09}\u{1b0a}", "\u{1b0b}\u{1b0c}", "\u{1b0d}\u{1b0e}",
    "\u{1b11}\u{1b12}", "bḃḅḇ", "fḟ", "mḿṁṃ", "pṕṗ", "vṽṿ", "xẋẍ", "ſẛ", "᾿῍῎῏", "῾῝῞῟", "ρῤῥ", "`\u{1fef}",
    "´\u{1ffd}", "\u{2002}\u{2000}", "\u{2003}\u{2001}", "←↚", "→↛", "↔↮", "⇐⇍", "⇔⇎", "⇒⇏", "∃∄", "∈∉",
    "∋∌", "∣∤", "∥∦", "∼≁", "≃≄", "≅≇", "≈≉", "=≠", "≡≢", "≍≭", "<≮", ">≯", "≤≰", "≥≱", "≲≴", "≳≵", "≶≸",
    "≷≹", "≺⊀", "≻⊁", "⊂⊄", "⊃⊅", "⊆⊈", "⊇⊉", "⊢⊬", "⊨⊭", "⊩⊮", "⊫⊯", "≼⋠", "≽⋡", "⊑⋢", "⊒⋣", "⊲⋪", "⊳⋫",
    "⊴⋬", "⊵⋭", "\u{3008}\u{2329}", "\u{3009}\u{232a}", "⫝\u{2adc}", "かが", "きぎ", "くぐ", "けげ", "こご", "さざ",
    "しじ", "すず", "せぜ", "そぞ", "ただ", "ちぢ", "つづ", "てで", "とど", "はばぱ", "ひびぴ", "ふぶぷ", "へべぺ", "ほぼぽ", "うゔ", "ゝゞ",
    "カガ", "キギ", "クグ", "ケゲ", "コゴ", "サザ", "シジ", "スズ", "セゼ", "ソゾ", "タダ", "チヂ", "ツヅ", "テデ", "トド", "ハバパ", "ヒビピ",
    "フブプ", "ヘベペ", "ホボポ", "ウヴ", "ワヷ", "ヰヸ", "ヱヹ", "ヲヺ", "ヽヾ", "\u{5d9}\u{fb1d}\u{fb39}", "\u{5f2}\u{fb1f}",
    "\u{5e9}\u{fb2a}\u{fb2b}\u{fb2c}\u{fb2d}\u{fb49}", "\u{5d0}\u{fb2e}\u{fb2f}\u{fb30}",
    "\u{5d1}\u{fb31}\u{fb4c}", "\u{5d2}\u{fb32}", "\u{5d3}\u{fb33}", "\u{5d4}\u{fb34}",
    "\u{5d5}\u{fb35}\u{fb4b}", "\u{5d6}\u{fb36}", "\u{5d8}\u{fb38}", "\u{5da}\u{fb3a}",
    "\u{5db}\u{fb3b}\u{fb4d}", "\u{5dc}\u{fb3c}", "\u{5de}\u{fb3e}", "\u{5e0}\u{fb40}", "\u{5e1}\u{fb41}",
    "\u{5e3}\u{fb43}", "\u{5e4}\u{fb44}\u{fb4e}", "\u{5e6}\u{fb46}", "\u{5e7}\u{fb47}", "\u{5e8}\u{fb48}",
    "\u{5ea}\u{fb4a}", "\u{105d2}\u{105c9}", "\u{105da}\u{105e4}", "\u{11099}\u{1109a}",
    "\u{1109b}\u{1109c}", "\u{110a5}\u{110ab}", "\u{11382}\u{11383}", "\u{11384}\u{11385}",
    "\u{1138b}\u{1138e}", "\u{11390}\u{11391}", "\u{1d157}\u{1d15e}",
    "\u{1d158}\u{1d15f}\u{1d160}\u{1d161}\u{1d162}\u{1d163}\u{1d164}",
    "\u{1d1b9}\u{1d1bb}\u{1d1bd}\u{1d1bf}", "\u{1d1ba}\u{1d1bc}\u{1d1be}\u{1d1c0}",
];

/// Combining marks (Unicode category M) as first, last, first, last, …
#[rustfmt::skip]
const MARKS: &[u32] = &[
    0x300, 0x36f, 0x483, 0x489, 0x591, 0x5bd, 0x5bf, 0x5bf, 0x5c1, 0x5c2, 0x5c4, 0x5c5, 0x5c7, 0x5c7,
    0x610, 0x61a, 0x64b, 0x65f, 0x670, 0x670, 0x6d6, 0x6dc, 0x6df, 0x6e4, 0x6e7, 0x6e8, 0x6ea, 0x6ed,
    0x711, 0x711, 0x730, 0x74a, 0x7a6, 0x7b0, 0x7eb, 0x7f3, 0x7fd, 0x7fd, 0x816, 0x819, 0x81b, 0x823,
    0x825, 0x827, 0x829, 0x82d, 0x859, 0x85b, 0x897, 0x89f, 0x8ca, 0x8e1, 0x8e3, 0x903, 0x93a, 0x93c,
    0x93e, 0x94f, 0x951, 0x957, 0x962, 0x963, 0x981, 0x983, 0x9bc, 0x9bc, 0x9be, 0x9c4, 0x9c7, 0x9c8,
    0x9cb, 0x9cd, 0x9d7, 0x9d7, 0x9e2, 0x9e3, 0x9fe, 0x9fe, 0xa01, 0xa03, 0xa3c, 0xa3c, 0xa3e, 0xa42,
    0xa47, 0xa48, 0xa4b, 0xa4d, 0xa51, 0xa51, 0xa70, 0xa71, 0xa75, 0xa75, 0xa81, 0xa83, 0xabc, 0xabc,
    0xabe, 0xac5, 0xac7, 0xac9, 0xacb, 0xacd, 0xae2, 0xae3, 0xafa, 0xaff, 0xb01, 0xb03, 0xb3c, 0xb3c,
    0xb3e, 0xb44, 0xb47, 0xb48, 0xb4b, 0xb4d, 0xb55, 0xb57, 0xb62, 0xb63, 0xb82, 0xb82, 0xbbe, 0xbc2,
    0xbc6, 0xbc8, 0xbca, 0xbcd, 0xbd7, 0xbd7, 0xc00, 0xc04, 0xc3c, 0xc3c, 0xc3e, 0xc44, 0xc46, 0xc48,
    0xc4a, 0xc4d, 0xc55, 0xc56, 0xc62, 0xc63, 0xc81, 0xc83, 0xcbc, 0xcbc, 0xcbe, 0xcc4, 0xcc6, 0xcc8,
    0xcca, 0xccd, 0xcd5, 0xcd6, 0xce2, 0xce3, 0xcf3, 0xcf3, 0xd00, 0xd03, 0xd3b, 0xd3c, 0xd3e, 0xd44,
    0xd46, 0xd48, 0xd4a, 0xd4d, 0xd57, 0xd57, 0xd62, 0xd63, 0xd81, 0xd83, 0xdca, 0xdca, 0xdcf, 0xdd4,
    0xdd6, 0xdd6, 0xdd8, 0xddf, 0xdf2, 0xdf3, 0xe31, 0xe31, 0xe34, 0xe3a, 0xe47, 0xe4e, 0xeb1, 0xeb1,
    0xeb4, 0xebc, 0xec8, 0xece, 0xf18, 0xf19, 0xf35, 0xf35, 0xf37, 0xf37, 0xf39, 0xf39, 0xf3e, 0xf3f,
    0xf71, 0xf84, 0xf86, 0xf87, 0xf8d, 0xf97, 0xf99, 0xfbc, 0xfc6, 0xfc6, 0x102b, 0x103e, 0x1056, 0x1059,
    0x105e, 0x1060, 0x1062, 0x1064, 0x1067, 0x106d, 0x1071, 0x1074, 0x1082, 0x108d, 0x108f, 0x108f,
    0x109a, 0x109d, 0x135d, 0x135f, 0x1712, 0x1715, 0x1732, 0x1734, 0x1752, 0x1753, 0x1772, 0x1773,
    0x17b4, 0x17d3, 0x17dd, 0x17dd, 0x180b, 0x180d, 0x180f, 0x180f, 0x1885, 0x1886, 0x18a9, 0x18a9,
    0x1920, 0x192b, 0x1930, 0x193b, 0x1a17, 0x1a1b, 0x1a55, 0x1a5e, 0x1a60, 0x1a7c, 0x1a7f, 0x1a7f,
    0x1ab0, 0x1add, 0x1ae0, 0x1aeb, 0x1b00, 0x1b04, 0x1b34, 0x1b44, 0x1b6b, 0x1b73, 0x1b80, 0x1b82,
    0x1ba1, 0x1bad, 0x1be6, 0x1bf3, 0x1c24, 0x1c37, 0x1cd0, 0x1cd2, 0x1cd4, 0x1ce8, 0x1ced, 0x1ced,
    0x1cf4, 0x1cf4, 0x1cf7, 0x1cf9, 0x1dc0, 0x1dff, 0x20d0, 0x20f0, 0x2cef, 0x2cf1, 0x2d7f, 0x2d7f,
    0x2de0, 0x2dff, 0x302a, 0x302f, 0x3099, 0x309a, 0xa66f, 0xa672, 0xa674, 0xa67d, 0xa69e, 0xa69f,
    0xa6f0, 0xa6f1, 0xa802, 0xa802, 0xa806, 0xa806, 0xa80b, 0xa80b, 0xa823, 0xa827, 0xa82c, 0xa82c,
    0xa880, 0xa881, 0xa8b4, 0xa8c5, 0xa8e0, 0xa8f1, 0xa8ff, 0xa8ff, 0xa926, 0xa92d, 0xa947, 0xa953,
    0xa980, 0xa983, 0xa9b3, 0xa9c0, 0xa9e5, 0xa9e5, 0xaa29, 0xaa36, 0xaa43, 0xaa43, 0xaa4c, 0xaa4d,
    0xaa7b, 0xaa7d, 0xaab0, 0xaab0, 0xaab2, 0xaab4, 0xaab7, 0xaab8, 0xaabe, 0xaabf, 0xaac1, 0xaac1,
    0xaaeb, 0xaaef, 0xaaf5, 0xaaf6, 0xabe3, 0xabea, 0xabec, 0xabed, 0xfb1e, 0xfb1e, 0xfe00, 0xfe0f,
    0xfe20, 0xfe2f, 0x101fd, 0x101fd, 0x102e0, 0x102e0, 0x10376, 0x1037a, 0x10a01, 0x10a03,
    0x10a05, 0x10a06, 0x10a0c, 0x10a0f, 0x10a38, 0x10a3a, 0x10a3f, 0x10a3f, 0x10ae5, 0x10ae6,
    0x10d24, 0x10d27, 0x10d69, 0x10d6d, 0x10eab, 0x10eac, 0x10efa, 0x10eff, 0x10f46, 0x10f50,
    0x10f82, 0x10f85, 0x11000, 0x11002, 0x11038, 0x11046, 0x11070, 0x11070, 0x11073, 0x11074,
    0x1107f, 0x11082, 0x110b0, 0x110ba, 0x110c2, 0x110c2, 0x11100, 0x11102, 0x11127, 0x11134,
    0x11145, 0x11146, 0x11173, 0x11173, 0x11180, 0x11182, 0x111b3, 0x111c0, 0x111c9, 0x111cc,
    0x111ce, 0x111cf, 0x1122c, 0x11237, 0x1123e, 0x1123e, 0x11241, 0x11241, 0x112df, 0x112ea,
    0x11300, 0x11303, 0x1133b, 0x1133c, 0x1133e, 0x11344, 0x11347, 0x11348, 0x1134b, 0x1134d,
    0x11357, 0x11357, 0x11362, 0x11363, 0x11366, 0x1136c, 0x11370, 0x11374, 0x113b8, 0x113c0,
    0x113c2, 0x113c2, 0x113c5, 0x113c5, 0x113c7, 0x113ca, 0x113cc, 0x113d0, 0x113d2, 0x113d2,
    0x113e1, 0x113e2, 0x11435, 0x11446, 0x1145e, 0x1145e, 0x114b0, 0x114c3, 0x115af, 0x115b5,
    0x115b8, 0x115c0, 0x115dc, 0x115dd, 0x11630, 0x11640, 0x116ab, 0x116b7, 0x1171d, 0x1172b,
    0x1182c, 0x1183a, 0x11930, 0x11935, 0x11937, 0x11938, 0x1193b, 0x1193e, 0x11940, 0x11940,
    0x11942, 0x11943, 0x119d1, 0x119d7, 0x119da, 0x119e0, 0x119e4, 0x119e4, 0x11a01, 0x11a0a,
    0x11a33, 0x11a39, 0x11a3b, 0x11a3e, 0x11a47, 0x11a47, 0x11a51, 0x11a5b, 0x11a8a, 0x11a99,
    0x11b60, 0x11b67, 0x11c2f, 0x11c36, 0x11c38, 0x11c3f, 0x11c92, 0x11ca7, 0x11ca9, 0x11cb6,
    0x11d31, 0x11d36, 0x11d3a, 0x11d3a, 0x11d3c, 0x11d3d, 0x11d3f, 0x11d45, 0x11d47, 0x11d47,
    0x11d8a, 0x11d8e, 0x11d90, 0x11d91, 0x11d93, 0x11d97, 0x11ef3, 0x11ef6, 0x11f00, 0x11f01,
    0x11f03, 0x11f03, 0x11f34, 0x11f3a, 0x11f3e, 0x11f42, 0x11f5a, 0x11f5a, 0x13440, 0x13440,
    0x13447, 0x13455, 0x1611e, 0x1612f, 0x16af0, 0x16af4, 0x16b30, 0x16b36, 0x16f4f, 0x16f4f,
    0x16f51, 0x16f87, 0x16f8f, 0x16f92, 0x16fe4, 0x16fe4, 0x16ff0, 0x16ff1, 0x1bc9d, 0x1bc9e,
    0x1cf00, 0x1cf2d, 0x1cf30, 0x1cf46, 0x1d165, 0x1d169, 0x1d16d, 0x1d172, 0x1d17b, 0x1d182,
    0x1d185, 0x1d18b, 0x1d1aa, 0x1d1ad, 0x1d242, 0x1d244, 0x1da00, 0x1da36, 0x1da3b, 0x1da6c,
    0x1da75, 0x1da75, 0x1da84, 0x1da84, 0x1da9b, 0x1da9f, 0x1daa1, 0x1daaf, 0x1e000, 0x1e006,
    0x1e008, 0x1e018, 0x1e01b, 0x1e021, 0x1e023, 0x1e024, 0x1e026, 0x1e02a, 0x1e08f, 0x1e08f,
    0x1e130, 0x1e136, 0x1e2ae, 0x1e2ae, 0x1e2ec, 0x1e2ef, 0x1e4ec, 0x1e4ef, 0x1e5ee, 0x1e5ef,
    0x1e6e3, 0x1e6e3, 0x1e6e6, 0x1e6e6, 0x1e6ee, 0x1e6ef, 0x1e6f5, 0x1e6f5, 0x1e8d0, 0x1e8d6,
    0x1e944, 0x1e94a, 0xe0100, 0xe01ef,
];

fn is_mark(c: char) -> bool {
    let c = u32::from(c);
    // an odd number of bounds below c = past a range's first mark, but not past its last
    let below = MARKS.partition_point(|bound| *bound < c);
    below % 2 == 1 || MARKS.get(below) == Some(&c)
}

fn plain_letter(c: char) -> char {
    static PLAIN: OnceLock<HashMap<char, char>> = OnceLock::new();
    let plain = PLAIN.get_or_init(|| {
        let pairs = |group: &&'static str| {
            let mut chars = group.chars();
            let letter = chars.next();
            chars.filter_map(move |c| Some((c, letter?)))
        };
        ACCENTED.iter().flat_map(pairs).collect()
    });
    plain.get(&c).copied().unwrap_or(c)
}

/// Case- and accent-insensitive form (Turkish aware: I / İ / ı / i, ş → s, ğ → g …). Locale-free on
/// purpose: file names keep their Turkish letters whatever the UI language is.
pub fn fold(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.to_lowercase().chars() {
        match c {
            '\0'..='\x7f' => out.push(c),
            'ı' => out.push('i'),
            // Hangul syllables split into their letters, so an unfinished syllable already matches
            '가'..='힣' => {
                let i = u32::from(c) - 0xac00;
                let (lead, vowel, tail) = (i / 588, i % 588 / 28, i % 28);
                let letters = [Some(0x1100 + lead), Some(0x1161 + vowel), (tail > 0).then_some(0x11a7 + tail)];
                out.extend(letters.into_iter().flatten().filter_map(char::from_u32));
            }
            _ if is_mark(c) => {}
            _ => out.push(plain_letter(c)),
        }
    }
    out
}

/// A letter or digit: what whole words are made of. Circled and squared letters are symbols.
fn in_word(c: char) -> bool {
    let symbol = matches!(c,
        'Ⓐ'..='ⓩ' | '\u{1f130}'..='\u{1f149}' | '\u{1f150}'..='\u{1f169}' | '\u{1f170}'..='\u{1f189}');
    c.is_alphanumeric() && !symbol
}

/// The name without a ".lnk" / ".url" ending (any case).
fn without_link_ext(name: &str) -> &str {
    let cut = name.len().saturating_sub(4);
    match name.get(cut..) {
        Some(end) if end.eq_ignore_ascii_case(".lnk") || end.eq_ignore_ascii_case(".url") => &name[..cut],
        _ => name,
    }
}

pub fn is_game(item: &DesktopItem) -> bool {
    if !item.is_shortcut && item.ext != ".lnk" && item.ext != ".url" {
        return false;
    }
    let name = fold(without_link_ext(&item.name));
    let ends_word = |rest: &str| !rest.chars().next().is_some_and(in_word);
    let mut before: Option<char> = None;
    name.char_indices().any(|(i, c)| {
        let starts_word = !before.replace(c).is_some_and(in_word);
        starts_word && GAME_KEYWORDS.iter().any(|k| name[i..].strip_prefix(k).is_some_and(ends_word))
    })
}

pub fn item_has_type(item: &DesktopItem, kind: SmartType) -> bool {
    match kind {
        SmartType::Shortcut => item.is_shortcut,
        SmartType::Folder => item.kind == "folder",
        SmartType::File => item.kind == "file" && !item.is_shortcut,
        SmartType::Game => is_game(item),
        SmartType::Document | SmartType::Image | SmartType::Video | SmartType::Audio | SmartType::Archive => {
            let ext = item.ext.to_lowercase();
            item.kind == "file" && EXTS.iter().any(|(t, exts)| *t == kind && exts.contains(&ext.as_str()))
        }
    }
}

fn matches_condition(item: &DesktopItem, c: &SmartCondition, now: i64) -> bool {
    match c {
        SmartCondition::Ext { value } => item.kind == "file" && value.contains(&item.ext.to_lowercase()),
        SmartCondition::Name { op, value } => {
            let (name, value) = (fold(&item.name), fold(value));
            match op {
                NameOp::StartsWith => name.starts_with(&value),
                NameOp::Contains => name.contains(&value),
            }
        }
        SmartCondition::Type { value } => item_has_type(item, *value),
        // 0 = the time is not known
        SmartCondition::Age { .. } if item.modified == 0 => false,
        SmartCondition::Age { op, days } => {
            let age = now as f64 - item.modified as f64;
            match op {
                AgeOp::NewerThan => age <= days * DAY,
                AgeOp::OlderThan => age > days * DAY,
            }
        }
    }
}

/// All (rule.all) or any of the conditions hold; a rule without conditions matches nothing.
pub fn matches_rule(item: &DesktopItem, rule: &SmartRule, now: i64) -> bool {
    let mut conditions = rule.conditions.iter();
    if rule.all {
        !rule.conditions.is_empty() && conditions.all(|c| matches_condition(item, c, now))
    } else {
        conditions.any(|c| matches_condition(item, c, now))
    }
}

// ---------------------------------------------------------------- smart collection

/// The rule of a smart group that collects something.
fn active_rule(f: &VirtualFolder) -> Option<&SmartRule> {
    f.rule.as_ref().filter(|r| f.kind == Some(GroupKind::Smart) && !r.conditions.is_empty())
}

/// Move loose top-level desktop items (in `placements`) that match a smart group's rule into that
/// group (the first matching group wins). Never touches items inside groups, groups, headings,
/// system items or a group's `exclude`. `only` limits the candidates (e.g. the items that just
/// appeared), `groups` the collecting groups. None when nothing moved.
pub fn collect_smart<'a>(
    l0: &Layout,
    items: impl IntoIterator<Item = &'a DesktopItem>,
    now: i64,
    only: Option<&HashSet<String>>,
    groups: Option<&[String]>,
) -> Option<Layout> {
    let smart: Vec<(&VirtualFolder, &SmartRule)> = l0
        .folders
        .values()
        .filter(|f| groups.is_none_or(|groups| groups.contains(&f.id)))
        .filter_map(|f| Some((f, active_rule(f)?)))
        .collect();
    if smart.is_empty() {
        return None;
    }
    let mut l: Option<Layout> = None;
    for it in items {
        let loose = it.kind != "system"
            && !is_folder_id(&it.id)
            && !is_heading_id(&it.id)
            && l0.placements.contains_key(&it.id);
        if !loose || only.is_some_and(|only| !only.contains(&it.id)) {
            continue;
        }
        let excluded = |f: &VirtualFolder| f.exclude.as_ref().is_some_and(|e| e.contains(&it.id));
        let found = smart.iter().find(|(f, rule)| !excluded(f) && matches_rule(it, rule, now));
        if let Some((f, _)) = found {
            let l = l.get_or_insert_with(|| l0.clone());
            l.placements.shift_remove(&it.id);
            l.home.shift_remove(&it.id);
            if let Some(f) = l.folders.get_mut(&f.id) {
                f.children.push(it.id.clone());
            }
        }
    }
    l
}

/// Smart groups of `after` that are new or whose rule changed since `before` (they collect anew).
pub fn smart_changed(before: &Layout, after: &Layout) -> Vec<String> {
    let same = |f: &VirtualFolder| {
        let old = before.folders.get(&f.id);
        old.is_some_and(|b| b.kind == Some(GroupKind::Smart) && b.rule == f.rule)
    };
    after.folders.values().filter(|f| active_rule(f).is_some() && !same(f)).map(|f| f.id.clone()).collect()
}

/// Items that are nowhere in the layout yet (neither on the desktop nor in a group).
pub fn new_item_ids<'a>(l: &Layout, items: impl IntoIterator<Item = &'a DesktopItem>) -> HashSet<String> {
    let known = parent_map(l);
    let ids = items.into_iter().map(|it| &it.id);
    ids.filter(|id| !l.placements.contains_key(*id) && !known.contains_key(id.as_str())).cloned().collect()
}

// ---------------------------------------------------------------- frequent

/// Count an open of an item (groups / headings are not counted: None). Bounded to `USAGE_MAX` entries.
pub fn record_open(l: &Layout, id: &str, now: i64) -> Option<Layout> {
    if is_folder_id(id) || is_heading_id(id) {
        return None;
    }
    let mut l = l.clone();
    let n = l.usage.get(id).map_or(0, |u| u.n).saturating_add(1);
    l.usage.insert(id.to_string(), Usage { n, last: now });
    l.usage = bound_usage(l.usage);
    Some(l)
}

pub fn usage_score(u: &Usage, now: i64) -> f64 {
    f64::from(u.n) * 0.5_f64.powf((now as f64 - u.last as f64).max(0.0) / USAGE_HALF_LIFE)
}

/// The most used items for which `exists` is true, best first (open count fading with time since
/// the last open). Items inside a locked group are left out.
pub fn frequent_items(l: &Layout, exists: impl Fn(&str) -> bool, limit: u32, now: i64) -> Vec<String> {
    let parents = parent_map(l);
    let locked = |id: &str| {
        let mut guard = HashSet::new();
        let mut cur = parents.get(id).copied();
        while let Some(p) = cur.filter(|p| guard.insert(*p)) {
            if l.folders.get(p).is_some_and(|f| f.lock.is_some()) {
                return true;
            }
            cur = parents.get(p).copied();
        }
        false
    };
    let shown = l.usage.iter().filter(|(id, _)| exists(id) && !locked(id));
    let mut ranked: Vec<(&String, f64, i64)> = shown.map(|(id, u)| (id, usage_score(u, now), u.last)).collect();
    ranked.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(Ordering::Equal).then(b.2.cmp(&a.2)));
    ranked.into_iter().take(limit as usize).map(|(id, ..)| id.clone()).collect()
}

// ---------------------------------------------------------------- temp

/// Children of a temp group that have been in it longer than its `temp_days`.
pub fn stale_items(f: &VirtualFolder, now: i64) -> Vec<String> {
    let Some(added) = f.added.as_ref().filter(|_| f.kind == Some(GroupKind::Temp)) else {
        return Vec::new();
    };
    let ms = f.temp_days.unwrap_or(DEFAULT_TEMP_DAYS) * DAY;
    let stale = |id: &&String| added.get(*id).is_some_and(|at| now as f64 - *at as f64 > ms);
    f.children.iter().filter(stale).cloned().collect()
}

// ---------------------------------------------------------------- tabs

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tab {
    pub id: String,
    /// None = the loose children
    pub folder_id: Option<String>,
    pub items: Vec<String>,
}

/// A tabs group's tabs: `GENERAL_TAB` with the loose children first when there are any (or no child
/// groups at all), then one tab per child group with its children.
pub fn tabs_of(l: &Layout, folder_id: &str) -> Vec<Tab> {
    let Some(f) = l.folders.get(folder_id) else { return Vec::new() };
    let is_group = |c: &&String| is_folder_id(c) && l.folders.contains_key(*c);
    let (groups, loose): (Vec<&String>, Vec<&String>) = f.children.iter().partition(is_group);
    let mut tabs = Vec::new();
    if !loose.is_empty() || groups.is_empty() {
        let items = loose.into_iter().cloned().collect();
        tabs.push(Tab { id: GENERAL_TAB.to_string(), folder_id: None, items });
    }
    for g in groups {
        tabs.push(Tab { id: g.clone(), folder_id: Some(g.clone()), items: l.folders[g].children.clone() });
    }
    tabs
}

/// The open tab: the stored one while it still exists, else the first.
pub fn active_tab_of(l: &Layout, folder_id: &str) -> String {
    let tabs = tabs_of(l, folder_id);
    let want = l.folders.get(folder_id).and_then(|f| f.active_tab.as_ref());
    let open = tabs.iter().find(|t| Some(&t.id) == want).or(tabs.first());
    open.map_or(GENERAL_TAB, |t| &t.id).to_string()
}

/// None when there is no such group or the tab is the stored one already.
pub fn set_active_tab(l: &Layout, folder_id: &str, tab_id: &str) -> Option<Layout> {
    if l.folders.get(folder_id)?.active_tab.as_deref() == Some(tab_id) {
        return None;
    }
    let mut l = l.clone();
    l.folders.get_mut(folder_id)?.active_tab = Some(tab_id.to_string());
    Some(l)
}

#[cfg(test)]
mod tests {
    use super::super::grid::*;
    use super::super::model::*;
    use super::*;

    const DAY_MS: i64 = 24 * 3600 * 1000;
    /// 24 October 2026, UTC
    const NOW: i64 = 1_792_800_000_000;

    fn grids() -> GridMap {
        compute_grids(&test_env((1000, 640), (1000, 600), 48), &default_settings())
    }

    fn item(file: &str) -> DesktopItem {
        let dot = file.rfind('.').filter(|dot| *dot > 0);
        let ext = dot.map_or(String::new(), |dot| file[dot..].to_lowercase());
        let is_shortcut = ext == ".lnk" || ext == ".url";
        let path = format!("C:\\Users\\u\\Desktop\\{file}");
        DesktopItem {
            id: path.to_lowercase(),
            kind: "file",
            path: path.clone(),
            parsing_name: path,
            name: file[..dot.filter(|_| is_shortcut).unwrap_or(file.len())].to_string(),
            ext,
            is_shortcut,
            is_public: false,
            modified: (NOW - DAY_MS) as u64,
            size: 1,
            icon_version: "1".into(),
            recycle_full: None,
        }
    }

    fn of_kind(file: &str, kind: &'static str) -> DesktopItem {
        DesktopItem { kind, ext: String::new(), ..item(file) }
    }

    fn modified(file: &str, modified: i64) -> DesktopItem {
        DesktopItem { modified: modified as u64, ..item(file) }
    }

    fn rule(conditions: Vec<SmartCondition>) -> SmartRule {
        SmartRule { all: true, conditions }
    }

    fn ext(e: &str) -> SmartCondition {
        SmartCondition::Ext { value: vec![e.into()] }
    }

    fn name(op: NameOp, value: &str) -> SmartCondition {
        SmartCondition::Name { op, value: value.into() }
    }

    fn of_type(value: SmartType) -> SmartCondition {
        SmartCondition::Type { value }
    }

    fn cell(c: i32, r: i32) -> Placement {
        Placement::new("M1", 0, c, r)
    }

    fn strings(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| s.to_string()).collect()
    }

    fn group(id: &str, children: &[&str]) -> VirtualFolder {
        VirtualFolder { id: id.into(), name: id.into(), children: strings(children), ..Default::default() }
    }

    // ---------- classification

    #[test]
    fn knows_types_by_extension_kind_and_shortcut() {
        let has = |it: DesktopItem, t| item_has_type(&it, t);
        assert!(has(item("rapor.PDF"), SmartType::Document));
        assert!(has(item("foto.jpeg"), SmartType::Image));
        assert!(has(item("film.mkv"), SmartType::Video));
        assert!(has(item("şarkı.mp3"), SmartType::Audio));
        assert!(has(item("yedek.7z"), SmartType::Archive));
        assert!(has(item("Chrome.lnk"), SmartType::Shortcut));
        assert!(!has(item("Chrome.lnk"), SmartType::File));
        assert!(has(item("notlar.txt"), SmartType::File));
        assert!(has(of_kind("Projeler", "folder"), SmartType::Folder));
        assert!(!has(of_kind("Projeler", "folder"), SmartType::File));
        assert!(!has(of_kind("Bu Bilgisayar", "system"), SmartType::Document));
    }

    #[test]
    fn recognizes_game_launchers_and_games_by_shortcut_name_only() {
        let games = [
            "Steam.lnk",
            "VALORANT.lnk",
            "League of Legends.lnk",
            "Riot Client.lnk",
            "Battle.net.lnk",
            "Epic Games Launcher.lnk",
            "TLauncher.lnk",
            "Lunar Client.lnk",
            "Counter-Strike 2.url",
            "osu!.lnk",
            "Grand Theft Auto V.url",
            "Minecraft Launcher.lnk",
            "Roblox Player.lnk",
            "EA.lnk",
            "Ubisoft Connect.lnk",
            "GOG GALAXY.lnk",
        ];
        for name in games {
            assert!(is_game(&item(name)), "{name}");
        }
        let others =
            ["Visual Studio Code.lnk", "RustRover.lnk", "Discord.lnk", "Google Chrome.lnk", "OriginLab.lnk", "Idea.lnk"];
        for name in others {
            assert!(!is_game(&item(name)), "{name}");
        }
        assert!(!is_game(&item("steam.txt")));
        assert!(item_has_type(&item("Steam.lnk"), SmartType::Game));
    }

    #[test]
    fn game_keywords_are_written_folded() {
        for k in GAME_KEYWORDS {
            assert_eq!(fold(k), *k);
        }
    }

    #[test]
    fn folds_case_accents_and_marks() {
        let cases = [
            ("ŞARKI Iİıi ğüöç", "sarki iiii guoc"),
            ("Crème Brûlée ÅØ", "creme brulee aø"),
            ("e\u{301}", "e"),
            ("Ёлка Йод", "елка иод"),
            ("がぱ", "かは"),
            ("각", "\u{1100}\u{1161}\u{11a8}"),
            ("कि", "क"),
        ];
        for (s, want) in cases {
            assert_eq!(fold(s), want, "{s}");
        }
    }

    // ---------- matches_rule

    #[test]
    fn combines_conditions_with_all_or_any() {
        let png = item("Ekran Görüntüsü.png");
        let r = rule(vec![ext(".png"), name(NameOp::StartsWith, "ekran")]);
        assert!(matches_rule(&png, &r, NOW));
        assert!(!matches_rule(&item("Ekran.jpg"), &r, NOW));
        assert!(matches_rule(&item("Ekran.jpg"), &SmartRule { all: false, ..r }, NOW));
        assert!(!matches_rule(&png, &rule(vec![]), NOW));
        assert!(!matches_rule(&png, &SmartRule { all: false, conditions: vec![] }, NOW));
    }

    #[test]
    fn matches_names_regardless_of_case_turkish_dotted_dotless_i_included() {
        let matches = |file: &str, op, value: &str| matches_rule(&item(file), &rule(vec![name(op, value)]), NOW);
        assert!(matches("ışık ayarları.txt", NameOp::Contains, "IŞIK"));
        assert!(matches("Işık.txt", NameOp::StartsWith, "isik"));
        assert!(matches("İndirilenler.txt", NameOp::StartsWith, "indir"));
    }

    #[test]
    fn checks_the_age_from_the_modification_time() {
        let fresh = modified("yeni.txt", NOW - 2 * DAY_MS);
        let old = modified("eski.txt", NOW - 40 * DAY_MS);
        let newer = rule(vec![SmartCondition::Age { op: AgeOp::NewerThan, days: 7.0 }]);
        let older = rule(vec![SmartCondition::Age { op: AgeOp::OlderThan, days: 30.0 }]);
        assert!(matches_rule(&fresh, &newer, NOW));
        assert!(!matches_rule(&old, &newer, NOW));
        assert!(matches_rule(&old, &older, NOW));
        assert!(!matches_rule(&modified("x.txt", 0), &older, NOW));
    }

    #[test]
    fn only_files_match_an_extension_condition() {
        let folder = DesktopItem { kind: "folder", ..item("klasör.png") };
        assert!(!matches_rule(&folder, &rule(vec![ext(".png")]), NOW));
    }

    // ---------- smart groups

    struct Items {
        png: DesktopItem,
        jpg: DesktopItem,
        txt: DesktopItem,
        steam: DesktopItem,
        sys: DesktopItem,
    }

    impl Items {
        fn new() -> Self {
            let sys = DesktopItem { id: "::{pc}".into(), name: "Bu Bilgisayar.png".into(), ..of_kind("pc", "system") };
            Items { png: item("a.png"), jpg: item("b.jpg"), txt: item("c.txt"), steam: item("Steam.lnk"), sys }
        }
        fn all(&self) -> Vec<DesktopItem> {
            [&self.png, &self.jpg, &self.txt, &self.steam, &self.sys].into_iter().cloned().collect()
        }
    }

    fn smart(id: &str, r: SmartRule) -> VirtualFolder {
        VirtualFolder { kind: Some(GroupKind::Smart), rule: Some(r), ..group(id, &[]) }
    }

    fn add(l: &mut Layout, f: VirtualFolder, at: Placement) {
        l.placements.insert(f.id.clone(), at);
        l.folders.insert(f.id.clone(), f);
    }

    fn setup(i: &Items) -> Layout {
        let mut l = reconcile(&empty_layout(), &i.all(), &grids(), None, NOW);
        add(&mut l, smart("v:img", rule(vec![of_type(SmartType::Image)])), cell(5, 0));
        add(&mut l, smart("v:games", rule(vec![of_type(SmartType::Game)])), cell(6, 0));
        l
    }

    #[test]
    fn collect_the_loose_matching_items_nothing_else() {
        let i = Items::new();
        let mut l0 = setup(&i);
        l0.placements.shift_remove(&i.jpg.id);
        add(&mut l0, group("v:mine", &[&i.jpg.id]), cell(7, 0));
        l0.home.insert(i.png.id.clone(), Home { at: 1, placement: cell(20, 0) });
        let l = collect_smart(&l0, &i.all(), NOW, None, None).unwrap();
        assert_eq!(l.folders["v:img"].children, [i.png.id.as_str()]);
        assert_eq!(l.folders["v:games"].children, [i.steam.id.as_str()]);
        assert_eq!(l.folders["v:mine"].children, [i.jpg.id.as_str()]);
        assert!(!l.placements.contains_key(&i.png.id));
        assert!(!l.home.contains_key(&i.png.id));
        assert!(l.placements.contains_key(&i.txt.id));
        assert!(l.placements.contains_key(&i.sys.id));
        assert!(l0.placements.contains_key(&i.png.id));
    }

    #[test]
    fn respect_exclusions_candidates_and_the_chosen_groups_none_when_nothing_moves() {
        let i = Items::new();
        let all = i.all();
        let mut l0 = setup(&i);
        l0.folders["v:img"].exclude = Some(vec![i.png.id.clone()]);
        let l = collect_smart(&l0, &all, NOW, None, None).unwrap();
        assert_eq!(l.folders["v:img"].children, [i.jpg.id.as_str()]);
        let only = HashSet::from([i.jpg.id.clone()]);
        let l = collect_smart(&setup(&i), &all, NOW, Some(&only), None).unwrap();
        assert!(l.placements.contains_key(&i.png.id));
        let games = collect_smart(&setup(&i), &all, NOW, None, Some(&strings(&["v:games"]))).unwrap();
        assert!(games.folders["v:img"].children.is_empty());
        assert_eq!(games.folders["v:games"].children, [i.steam.id.as_str()]);
        assert!(collect_smart(&empty_layout(), &all, NOW, None, None).is_none());
        let collected = collect_smart(&setup(&i), &all, NOW, None, None).unwrap();
        assert!(collect_smart(&collected, &all, NOW, None, None).is_none());
    }

    #[test]
    fn the_first_matching_group_wins() {
        let i = Items::new();
        let mut l0 = setup(&i);
        add(&mut l0, smart("v:png", rule(vec![ext(".png")])), cell(8, 0));
        let l = collect_smart(&l0, &i.all(), NOW, None, None).unwrap();
        assert!(l.folders["v:img"].children.contains(&i.png.id));
        assert!(l.folders["v:png"].children.is_empty());
    }

    #[test]
    fn an_item_dragged_out_stays_out() {
        let i = Items::new();
        let (png, steam) = (&i.png.id, &i.steam.id);
        let l = collect_smart(&setup(&i), &i.all(), NOW, None, None).unwrap();
        let l = move_to_cell(&l, &grids(), std::slice::from_ref(png), png, &cell(9, 3), None, NOW);
        assert_eq!(l.folders["v:img"].exclude, Some(vec![png.clone()]));
        assert!(collect_smart(&l, &i.all(), NOW, None, None).is_none());
        assert_eq!(l.placements[png], cell(9, 3));
        let l = move_to_desktop(&l, &grids(), std::slice::from_ref(steam), None, NOW);
        assert!(collect_smart(&l, &i.all(), NOW, None, None).is_none());
        assert!(l.placements.contains_key(steam));
    }

    #[test]
    fn new_or_changed_rules_are_detected_for_collection() {
        let before = setup(&Items::new());
        let mut after = before.clone();
        assert!(smart_changed(&before, &after).is_empty());
        after.folders["v:img"].rule = Some(rule(vec![ext(".png")]));
        after.folders.insert("v:new".into(), smart("v:new", rule(vec![of_type(SmartType::Document)])));
        after.folders.insert("v:empty".into(), smart("v:empty", rule(vec![])));
        let mut changed = smart_changed(&before, &after);
        changed.sort();
        assert_eq!(changed, ["v:img", "v:new"]);
        let mut turned = before.clone();
        turned.folders.insert("v:plain".into(), group("v:plain", &[]));
        let mut to_smart = turned.clone();
        to_smart.folders.insert("v:plain".into(), smart("v:plain", rule(vec![of_type(SmartType::Image)])));
        assert_eq!(smart_changed(&turned, &to_smart), ["v:plain"]);
    }

    #[test]
    fn new_item_ids_lists_the_items_the_layout_does_not_know_yet() {
        let i = Items::new();
        let mut l = setup(&i);
        let extra = item("yeni.png");
        l.folders["v:img"].children = vec![i.png.id.clone()];
        l.placements.shift_remove(&i.png.id);
        let all: Vec<DesktopItem> = i.all().into_iter().chain([extra.clone()]).collect();
        assert_eq!(new_item_ids(&l, &all), HashSet::from([extra.id]));
    }

    // ---------- frequent

    #[test]
    fn counts_opens_bounded_to_the_most_recent_entries() {
        let a = item("a.txt").id;
        let l0 = empty_layout();
        let l1 = record_open(&l0, &a, 10).unwrap();
        let l2 = record_open(&l1, &a, 20).unwrap();
        assert_eq!(l2.usage[&a], Usage { n: 2, last: 20 });
        assert!(l0.usage.is_empty());
        assert!(record_open(&l2, "v:group", 30).is_none());
        assert!(record_open(&l2, "h:heading", 30).is_none());
        let mut big = empty_layout();
        for i in 0..USAGE_MAX {
            big.usage.insert(format!("x{i}"), Usage { n: 5, last: i as i64 });
        }
        let last = USAGE_MAX as i64 + 1;
        let big = record_open(&big, &a, last).unwrap();
        assert_eq!(big.usage.len(), USAGE_MAX);
        assert!(!big.usage.contains_key("x0"));
        assert_eq!(big.usage[&a], Usage { n: 1, last });
    }

    #[test]
    fn ranks_by_count_fading_with_time_only_existing_items_never_from_locked_groups() {
        let mut l = empty_layout();
        l.usage = Map::from([
            ("a".into(), Usage { n: 10, last: NOW - 120 * DAY_MS }), // much used long ago
            ("b".into(), Usage { n: 3, last: NOW - DAY_MS }),
            ("c".into(), Usage { n: 4, last: NOW - 2 * DAY_MS }),
            ("c:\\gone.txt".into(), Usage { n: 99, last: NOW }),
        ]);
        let exists = |id: &str| ["a", "b", "c"].contains(&id);
        assert_eq!(frequent_items(&l, exists, 10, NOW), ["c", "b", "a"]);
        assert_eq!(frequent_items(&l, |id| id == "b", 10, NOW), ["b"]);
        assert_eq!(frequent_items(&l, exists, 1, NOW), ["c"]);
        let lock = Some(GroupLock { method: LockMethod::Hello, hash: None, salt: None });
        l.folders.insert("v:secret".into(), VirtualFolder { lock, ..group("v:secret", &["v:inner"]) });
        l.folders.insert("v:inner".into(), group("v:inner", &["c"]));
        assert_eq!(frequent_items(&l, exists, 10, NOW), ["b", "a"]);
    }

    // ---------- temp

    #[test]
    fn finds_the_items_older_than_the_groups_days() {
        let f = VirtualFolder {
            kind: Some(GroupKind::Temp),
            temp_days: Some(3.0),
            added: Some(Map::from([("old".into(), NOW - 4 * DAY_MS), ("new".into(), NOW - DAY_MS)])),
            ..group("v:t", &["old", "new", "unknown"])
        };
        assert_eq!(stale_items(&f, NOW), ["old"]);
        let default_days = VirtualFolder { temp_days: None, ..f.clone() };
        assert!(stale_items(&default_days, NOW).is_empty());
        assert_eq!(stale_items(&default_days, NOW + DEFAULT_TEMP_DAYS as i64 * DAY_MS), ["old", "new"]);
        assert!(stale_items(&VirtualFolder { kind: None, ..default_days }, NOW).is_empty());
    }

    // ---------- tabs

    fn with_tabs() -> Layout {
        let mut l = empty_layout();
        let tabs = VirtualFolder { display: Some(GroupDisplay::Tabs), ..group("v:tabs", &["x", "v:a", "y", "v:b"]) };
        let others = [group("v:a", &["a1"]), group("v:b", &[]), group("v:only", &["v:a"]), group("v:empty", &[])];
        for f in std::iter::once(tabs).chain(others) {
            l.folders.insert(f.id.clone(), f);
        }
        l
    }

    #[test]
    fn are_the_loose_children_then_one_per_child_group() {
        let l = with_tabs();
        let tab = |id: &str, folder_id: Option<&str>, items: &[&str]| Tab {
            id: id.into(),
            folder_id: folder_id.map(str::to_string),
            items: strings(items),
        };
        let want =
            [tab(GENERAL_TAB, None, &["x", "y"]), tab("v:a", Some("v:a"), &["a1"]), tab("v:b", Some("v:b"), &[])];
        assert_eq!(tabs_of(&l, "v:tabs"), want);
        assert_eq!(tabs_of(&l, "v:only").iter().map(|t| t.id.as_str()).collect::<Vec<_>>(), ["v:a"]);
        assert_eq!(tabs_of(&l, "v:empty"), [tab(GENERAL_TAB, None, &[])]);
        assert!(tabs_of(&l, "v:missing").is_empty());
    }

    #[test]
    fn remember_the_open_tab_while_it_exists() {
        let l = with_tabs();
        assert_eq!(active_tab_of(&l, "v:tabs"), GENERAL_TAB);
        let opened = set_active_tab(&l, "v:tabs", "v:b").unwrap();
        assert_eq!(active_tab_of(&opened, "v:tabs"), "v:b");
        assert_eq!(l.folders["v:tabs"].active_tab, None);
        assert!(set_active_tab(&opened, "v:tabs", "v:b").is_none());
        assert_eq!(active_tab_of(&set_active_tab(&l, "v:tabs", "v:gone").unwrap(), "v:tabs"), GENERAL_TAB);
        assert_eq!(active_tab_of(&l, "v:only"), "v:a");
    }
}
