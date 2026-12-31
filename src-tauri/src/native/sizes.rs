//! Sizes under the icons (src/desktop/sizes.ts, `labels.showSize`): a file's own, everything in a folder,
//! what the Recycle Bin holds, and a group's contents added up. Folders are summed in the background
//! and only asked for while the setting is on.

use std::collections::{HashMap, HashSet};

use super::desk::{Desk, Do};
use super::drag::RECYCLE_BIN;
use super::model::is_folder_id;
use super::types::*;
use super::DesktopItem;

/// A known folder size is asked for again after this long, when it is shown (nothing polls).
const TTL_MS: f64 = 10.0 * 60_000.0;

#[derive(Clone, PartialEq, Debug)]
enum Part {
    Bytes(u64),
    /// a folder to sum, and when it last changed
    Dir(String, u64),
}

struct Known {
    /// None = it couldn't be read
    bytes: Option<u64>,
    at: f64,
    stamp: u64,
}

#[derive(Default)]
pub struct Sizes {
    /// by lowercased path
    dirs: HashMap<String, Known>,
    pending: HashSet<String>,
}

fn part_of(i: &DesktopItem) -> Option<Part> {
    match i.kind {
        "file" => Some(Part::Bytes(i.size)),
        "folder" => Some(Part::Dir(i.path.clone(), i.modified)),
        _ => (i.id == RECYCLE_BIN).then_some(Part::Bytes(i.size)),
    }
}

/// "512 bytes", "12.4 MB" (1024-based, like Explorer), with the language's decimal sign.
pub fn format_bytes(n: u64, language: Language) -> String {
    if n < 1024 {
        return match (language, n) {
            (Language::Tr, _) => format!("{n} bayt"),
            (Language::Zh, _) => format!("{n} 字节"),
            (Language::En, 1) => "1 byte".into(),
            (Language::En, _) => format!("{n} bytes"),
        };
    }
    let (mut v, mut i) = (n as f64 / 1024.0, 0);
    while v >= 1024.0 && i < 3 {
        v /= 1024.0;
        i += 1;
    }
    let tenths = (v * 10.0).round() as u64;
    let (whole, rest) = (tenths / 10, tenths % 10);
    let unit = ["KB", "MB", "GB", "TB"][i];
    match (rest, language) {
        (0, _) => format!("{whole} {unit}"),
        (_, Language::Tr) => format!("{whole},{rest} {unit}"),
        _ => format!("{whole}.{rest} {unit}"),
    }
}

impl Desk {
    /// What an entry's size is made of; None = it has none to show (This PC, a locked group…).
    fn size_parts(&self, id: &str) -> Option<Vec<Part>> {
        if !is_folder_id(id) {
            return self.item(id).and_then(part_of).map(|p| vec![p]);
        }
        let (mut out, mut seen) = (Vec::new(), HashSet::new());
        self.group_parts(id, &mut out, &mut seen).then_some(out)
    }

    fn group_parts(&self, id: &str, out: &mut Vec<Part>, seen: &mut HashSet<String>) -> bool {
        if !seen.insert(id.to_string()) {
            return true;
        }
        let Some(f) = self.layout.folders.get(id).filter(|f| f.lock.is_none() && f.kind != Some(GroupKind::Frequent)) else { return false };
        if f.kind == Some(GroupKind::Live) {
            out.extend(f.source.clone().map(|s| Part::Dir(s, 0)));
            return f.source.is_some();
        }
        for c in &f.children {
            if is_folder_id(c) {
                self.group_parts(c, out, seen);
            } else if seen.insert(c.clone()) {
                out.extend(self.item(c).and_then(part_of));
            }
        }
        true
    }

    /// The text under an entry: "…" while a folder is still being summed, its old size meanwhile when
    /// there is one. Asks for what isn't known.
    pub fn size_text(&mut self, id: &str) -> Option<String> {
        if !self.settings.labels.show_size {
            return None;
        }
        let parts = self.size_parts(id)?;
        let now = self.clock();
        let (mut total, mut known, mut waiting) = (0u64, 0, false);
        for p in &parts {
            match p {
                Part::Bytes(n) => {
                    total += n;
                    known += 1;
                }
                Part::Dir(path, stamp) => {
                    let key = path.to_lowercase();
                    let have = self.sizes.dirs.get(&key);
                    if have.is_none_or(|h| h.stamp != *stamp || now - h.at > TTL_MS) && !self.sizes.pending.contains(&key) {
                        self.sizes.pending.insert(key.clone());
                        self.todo.push(Do::SumFolder { path: path.clone(), stamp: *stamp });
                    }
                    match self.sizes.dirs.get(&key) {
                        None => waiting = true,
                        Some(h) => {
                            total += h.bytes.unwrap_or(0);
                            known += h.bytes.is_some() as i32;
                        }
                    }
                }
            }
        }
        if waiting {
            return Some("…".into());
        }
        let language = self.settings.language;
        (known > 0 || parts.is_empty()).then(|| format_bytes(total, language))
    }

    pub fn folder_summed(&mut self, path: &str, stamp: u64, bytes: Option<u64>) {
        let key = path.to_lowercase();
        self.sizes.pending.remove(&key);
        let at = self.clock();
        self.sizes.dirs.insert(key, Known { bytes, at, stamp });
        self.touch_all();
        if self.panel.is_some() {
            self.todo.push(Do::PanelChanged);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bytes_read_like_in_explorer() {
        for (n, tr, en, zh) in [
            (0, "0 bayt", "0 bytes", "0 字节"),
            (1, "1 bayt", "1 byte", "1 字节"),
            (1023, "1023 bayt", "1023 bytes", "1023 字节"),
            (1024, "1 KB", "1 KB", "1 KB"),
            (1536, "1,5 KB", "1.5 KB", "1.5 KB"),
            (13_002_342, "12,4 MB", "12.4 MB", "12.4 MB"),
            (1_610_612_736, "1,5 GB", "1.5 GB", "1.5 GB"),
        ] {
            assert_eq!(
                (
                    format_bytes(n, Language::Tr).as_str(),
                    format_bytes(n, Language::En).as_str(),
                    format_bytes(n, Language::Zh).as_str()
                ),
                (tr, en, zh)
            );
        }
    }
}
