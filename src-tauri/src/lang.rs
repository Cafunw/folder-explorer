//! The UI language on the Rust side: the tray menu, the New ▸ entry, window titles and the errors
//! the UI shows. Follows `settings.language` ("tr" = Turkish, "zh" = Simplified Chinese, anything
//! else English).

use std::sync::atomic::{AtomicU8, Ordering};

const EN: u8 = 0;
const TR: u8 = 1;
const ZH: u8 = 2;

static LANGUAGE: AtomicU8 = AtomicU8::new(EN);

fn code(settings: &serde_json::Value) -> u8 {
    match settings.get("language").and_then(|v| v.as_str()) {
        Some("tr") => TR,
        Some("zh") => ZH,
        _ => EN,
    }
}

/// Takes the language from settings; true when it changed.
pub fn set_from(settings: &serde_json::Value) -> bool {
    let lang = code(settings);
    LANGUAGE.swap(lang, Ordering::Relaxed) != lang
}

/// `en`, `tr` or `zh`, by the UI language.
pub fn t(en: &'static str, tr: &'static str, zh: &'static str) -> &'static str {
    match LANGUAGE.load(Ordering::Relaxed) {
        TR => tr,
        ZH => zh,
        _ => en,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // the global is left alone: other tests run in parallel and read it
    #[test]
    fn only_tr_and_zh_are_not_english() {
        assert_eq!(code(&serde_json::json!({ "language": "tr" })), TR);
        assert_eq!(code(&serde_json::json!({ "language": "zh" })), ZH);
        assert_eq!(code(&serde_json::json!({ "language": "en" })), EN);
        assert_eq!(code(&serde_json::json!({})), EN);
        assert_eq!(code(&serde_json::json!({ "language": 1 })), EN);
    }
}
