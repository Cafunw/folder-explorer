//! The bars at the top of an open group's card: tabs, and a line about a temporary or live group (the
//! `TabBar`, `TempNote`, `LiveNote` and `LockedContent` of FolderPanel.tsx).

use super::content::{Content, Then};
use super::desk::{Desk, Do};
use super::drag::Target;
use super::glyphs::{glyph, Glyph};
use super::paint::{Canvas, Fill, Mask, RectF};
use super::panel::Geometry;
use super::scene;
use super::settings::Rgba;
use super::smart::DEFAULT_TEMP_DAYS;
use super::text::{self, Align, Font};
use crate::lang::t;

pub const TABS_H: f64 = 40.0;
pub const NOTE_H: f64 = 36.0;
const UI_FONT: &str = "Segoe UI Variable Text";

/// Something to click at the top of a card.
#[derive(Clone, Debug, PartialEq)]
pub enum PanelPart {
    /// the tab's id
    Tab(String),
    AddTab,
    Archive,
    /// the real folder's path
    Path,
    Unlock,
}

impl Content {
    /// Height of the bars.
    pub fn bars(&self) -> f64 {
        self.tabs_h() + if self.stale > 0 || self.source.is_some() { NOTE_H } else { 0.0 }
    }

    fn tabs_h(&self) -> f64 {
        if self.tabs.is_empty() { 0.0 } else { TABS_H }
    }
}

impl Desk {
    fn tab_font(&self, bold: bool) -> Font {
        let k = self.look.k;
        Font::new(UI_FONT, 12.5 * k, if bold { 600 } else { 400 }, 17.0 * k)
    }

    /// Top of the bars (desktop CSS px).
    fn bars_top(g: &Geometry, c: &Content) -> f64 {
        g.body().y - c.bars() + 1.0 // inside the card's border
    }

    /// The tabs with their boxes, and the button that makes a new one.
    fn tab_boxes(&self, g: &Geometry, c: &Content) -> (Vec<RectF>, RectF) {
        let k = self.look.k;
        let low = Self::bars_top(g, c) + TABS_H;
        let mut x = g.card.x + 14.0;
        let boxes = c.tabs.iter().map(|tab| {
            let m = text::render(self.tab_name(tab), &self.tab_font(tab.id == c.tab), 150.0 * k, 1, Align::Left);
            let w = (m.w as f64 - 2.0 * text::SIDE) / k + 30.0;
            let r = RectF::new(x, low - 33.0, w, 33.0);
            x += w + 4.0;
            r
        });
        let boxes: Vec<RectF> = boxes.collect();
        (boxes, RectF::new(x + 2.0, low - 32.0, 28.0, 28.0))
    }

    pub fn tab_box(&self, folder: &str) -> Option<RectF> {
        let (g, c) = (self.panel_geometry()?, self.panel_content());
        let i = c.tabs.iter().position(|t| t.folder_id.as_deref() == Some(folder))?;
        self.tab_boxes(&g, &c).0.get(i).copied()
    }

    /// Icon, words and button of the line about a temporary or live group.
    fn note(&self, c: &Content) -> Option<(Glyph, String, Option<&'static str>)> {
        if let Some(s) = &c.source {
            return Some((Glyph::FolderOpen, s.clone(), None));
        }
        let days = self.layout.folders.get(&c.grid).and_then(|f| f.temp_days).unwrap_or(DEFAULT_TEMP_DAYS);
        let n = c.stale;
        let one = |n: f64| if n == 1.0 { "" } else { "s" };
        let said = match t("en", "tr", "zh") {
            "tr" => format!("{n} öğe {days} günden eski"),
            "zh" => format!("{n} 个项目已超过 {days} 天"),
            _ => format!("{n} item{} older than {days} day{}", one(n as f64), one(days)),
        };
        (n > 0).then(|| (Glyph::Hourglass, said, Some(t("Move to archive", "Arşive taşı", "移到归档"))))
    }

    fn archive_button(&self, g: &Geometry, c: &Content) -> Option<RectF> {
        let k = self.look.k;
        let (_, _, label) = self.note(c)?;
        let m = text::render(label?, &Font::new(UI_FONT, 12.0 * k, 600, 16.0 * k), 300.0 * k, 1, Align::Left);
        let w = (m.w as f64 - 2.0 * text::SIDE) / k + 20.0 + 19.0;
        let y = g.body().y - NOTE_H;
        Some(RectF::new(g.card.x + g.card.w - 14.0 - w, y + (NOTE_H - 24.0) / 2.0, w, 24.0))
    }

    fn unlock_button(g: &Geometry) -> RectF {
        let b = g.body();
        RectF::new(b.x + b.w / 2.0 - 45.0, b.y + b.h / 2.0 + 22.0, 90.0, 30.0)
    }

    pub fn panel_part_at(&self, x: f64, y: f64) -> Option<PanelPart> {
        if self.fan().is_some() {
            return None;
        }
        let g = self.panel_geometry()?;
        let c = self.panel_content();
        if c.hidden.is_some() && Self::unlock_button(&g).contains(x, y) {
            return Some(PanelPart::Unlock);
        }
        let top = Self::bars_top(&g, &c);
        if c.bars() == 0.0 || y < top || y >= g.body().y || !g.card.contains(x, y) {
            return None;
        }
        if !c.tabs.is_empty() && y < top + TABS_H {
            let (tabs, add) = self.tab_boxes(&g, &c);
            let i = tabs.iter().position(|r| r.contains(x, y));
            return i.map(|i| PanelPart::Tab(c.tabs[i].id.clone())).or(add.contains(x, y).then_some(PanelPart::AddTab));
        }
        if c.source.is_some() {
            return Some(PanelPart::Path);
        }
        self.archive_button(&g, &c).filter(|r| r.contains(x, y)).map(|_| PanelPart::Archive)
    }

    pub fn press_panel_part(&mut self, part: PanelPart) {
        self.todo.push(Do::Release);
        match part {
            PanelPart::Tab(id) => self.open_tab(&id),
            PanelPart::AddTab => self.add_tab(),
            PanelPart::Archive => {
                let id = self.panel_content().grid;
                self.archive_stale(&id);
            }
            PanelPart::Path => {
                if let Some(path) = self.panel_content().source {
                    self.todo.push(Do::Open { id: String::new(), path });
                }
            }
            PanelPart::Unlock => {
                if let Some(id) = self.panel_content().hidden {
                    self.ask_unlock(&id, Then::Show);
                }
            }
        }
    }

    /// Draws the bars; `ox`, `oy` = the canvas' corner (device px).
    pub fn draw_bars(&self, c: &mut Canvas, g: &Geometry, content: &Content, (ox, oy): (f64, f64), fg: Rgba) {
        if content.bars() == 0.0 {
            return;
        }
        let k = self.look.k;
        let at = |r: RectF| RectF::new((r.x * k).round() - ox, (r.y * k).round() - oy, (r.w * k).round(), (r.h * k).round());
        let line = k.round().max(1.0);
        let over = |p: &PanelPart| self.panel_part.as_ref() == Some(p);
        let middle = |r: RectF, n: i32| (r.y + (r.h - n as f64) / 2.0).round() as i32;
        let centre = |r: RectF, n: i32| (r.x + (r.w - n as f64) / 2.0).round() as i32;
        let icon = |c: &mut Canvas, m: &Mask, r: RectF, a: f64| c.mask(m, centre(r, m.w), middle(r, m.h), scene::px(fg.fade(a)));
        let whole = c.clip();
        c.set_clip(at(g.card).bounds().intersect(whole));
        let top = Self::bars_top(g, content);
        if !content.tabs.is_empty() {
            let (tabs, add) = self.tab_boxes(g, content);
            let owner = self.panel_folder().unwrap_or_default();
            for (tab, r) in content.tabs.iter().zip(tabs) {
                let open = tab.id == content.tab;
                let into = tab.folder_id.as_deref().unwrap_or(owner);
                let takes = self.dragging() && self.held_over() == Some(&Target::Into(into.to_string()));
                let hot = over(&PanelPart::Tab(tab.id.clone()));
                // only the upper corners are round: the rest lies under the line
                let b = at(RectF { h: r.h + 12.0, ..r });
                let clip = c.clip();
                c.set_clip(at(r).bounds().intersect(clip));
                let (fill, edge) = if takes {
                    (self.look.theme.accent_soft, self.look.theme.accent)
                } else if open {
                    (fg.fade(0.16), fg.fade(0.16))
                } else {
                    (fg.fade(if hot { 0.08 } else { 0.0 }), fg.fade(0.0))
                };
                c.fill_round(b, 10.0 * k, Fill::Solid(scene::px(fill)));
                c.ring(b, 10.0 * k, line, scene::px(edge));
                let m = text::render(self.tab_name(tab), &self.tab_font(open), 150.0 * k, 1, Align::Left);
                let a = at(r);
                c.text(&m, centre(a, m.w), middle(a, m.h), scene::px(fg.fade(if open || hot || takes { 1.0 } else { 0.72 })));
                c.set_clip(clip);
            }
            let r = at(add);
            let hot = over(&PanelPart::AddTab);
            if hot {
                c.fill_round(r, 8.0 * k, Fill::Solid(scene::px(fg.fade(0.12))));
            }
            icon(c, &glyph(Glyph::Plus, 16.0 * k, 2.0), r, if hot { 1.0 } else { 0.75 });
            let low = at(RectF::new(g.card.x, top + TABS_H - 1.0, g.card.w, 1.0));
            c.fill_round(RectF { h: line, ..low }, 0.0, Fill::Solid(scene::px(fg.fade(0.14))));
        }
        if let Some((sign, said, _)) = self.note(content) {
            let y = g.body().y - NOTE_H;
            let row = at(RectF::new(g.card.x, y, g.card.w, NOTE_H));
            icon(c, &glyph(sign, 14.0 * k, 2.0), at(RectF::new(g.card.x + 18.0, y, 14.0, NOTE_H)), 0.85);
            let button = self.archive_button(g, content);
            let left = g.card.x + 42.0;
            let room = button.map_or(g.card.x + g.card.w - 14.0, |b| b.x - 10.0) - left;
            let m = text::render(&said, &Font::new(UI_FONT, 12.5 * k, 400, 17.0 * k), room.max(1.0) * k, 1, Align::Left);
            let hot = over(&PanelPart::Path);
            let (x, ty) = ((left * k - ox - text::SIDE).round() as i32, middle(row, m.h));
            c.text(&m, x, ty, scene::px(fg.fade(if hot { 1.0 } else { 0.85 })));
            if content.source.is_some() {
                // dotted underline: it opens the folder
                let dot = k.round().max(1.0);
                let mut at = x as f64 + text::SIDE;
                while at < x as f64 + m.w as f64 - text::SIDE {
                    c.fill_round(RectF::new(at.round(), (ty + m.h) as f64 - dot, dot, dot), 0.0, Fill::Solid(scene::px(fg.fade(0.5))));
                    at += 2.0 * dot;
                }
            }
            if let (Some(b), Some((_, _, Some(label)))) = (button, self.note(content)) {
                let r = at(b);
                c.fill_round(r, 8.0 * k, Fill::Solid(scene::px(fg.fade(if over(&PanelPart::Archive) { 0.26 } else { 0.16 }))));
                icon(c, &glyph(Glyph::Archive, 13.0 * k, 2.0), RectF { x: r.x + 10.0 * k, w: 13.0 * k, ..r }, 1.0);
                let m = text::render(label, &Font::new(UI_FONT, 12.0 * k, 600, 16.0 * k), 300.0 * k, 1, Align::Left);
                c.text(&m, (r.x + 29.0 * k - text::SIDE).round() as i32, middle(r, m.h), scene::px(fg));
            }
            let low = at(RectF::new(g.card.x, y + NOTE_H - 1.0, g.card.w, 1.0));
            c.fill_round(RectF { h: line, ..low }, 0.0, Fill::Solid(scene::px(fg.fade(0.1))));
        }
        c.set_clip(whole);
    }

    /// A locked group's tab: what there is instead of its icons.
    pub fn draw_locked(&self, c: &mut Canvas, g: &Geometry, (ox, oy): (f64, f64), fg: Rgba) {
        let k = self.look.k;
        let b = g.body();
        let (cx, cy) = ((b.x + b.w / 2.0) * k - ox, (b.y + b.h / 2.0) * k - oy);
        let sign = glyph(Glyph::Lock, 30.0 * k, 2.0);
        c.mask(&sign, (cx - sign.w as f64 / 2.0).round() as i32, (cy - 46.0 * k).round() as i32, scene::px(fg.fade(0.8)));
        let words = |s: &str, px: f64, weight: u32| text::render(s, &Font::new(UI_FONT, px * k, weight, px * 1.4 * k), b.w * k, 1, Align::Center);
        let m = words(t("This group is locked", "Bu grup kilitli", "这个分组已锁定"), 13.0, 400);
        c.text(&m, (cx - m.w as f64 / 2.0).round() as i32, (cy - 6.0 * k).round() as i32, scene::px(fg.fade(0.8)));
        let u = Self::unlock_button(g);
        let r = RectF::new((u.x * k).round() - ox, (u.y * k).round() - oy, u.w * k, u.h * k);
        let hot = self.panel_part == Some(PanelPart::Unlock);
        c.fill_round(r, 9.0 * k, Fill::Solid(scene::px(fg.fade(if hot { 0.26 } else { 0.16 }))));
        let m = words(t("Open", "Aç", "打开"), 12.5, 600);
        c.text(&m, (r.x + (r.w - m.w as f64) / 2.0).round() as i32, (r.y + (r.h - m.h as f64) / 2.0).round() as i32, scene::px(fg));
    }
}
