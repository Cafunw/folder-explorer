//! Text as coverage masks, drawn by DirectWrite with the settings Chromium uses, so names look the same as on the WebView2 desktop. A mask has no colour yet:
//! `Canvas::text` draws it, and makes thin strokes as strong as Chromium's text does.

use std::cell::RefCell;
use std::ffi::c_void;
use std::ops::Range;
use std::sync::OnceLock;

use windows::core::{implement, w, IUnknown, Interface, Ref, BOOL, HSTRING};
use windows::Win32::Graphics::DirectWrite::*;

use super::paint::{text_curve, Mask};

/// Widths are whole 64ths of a pixel, like in a browser.
const UNIT: f64 = 64.0;
const ELLIPSIS: u16 = 0x2026;

fn factory() -> Option<&'static IDWriteFactory2> {
    static FACTORY: OnceLock<Option<IDWriteFactory2>> = OnceLock::new();
    FACTORY.get_or_init(|| unsafe { DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED) }.ok()).as_ref()
}

pub struct Font {
    format: Option<IDWriteTextFormat>,
    /// line height in pixels
    pub line: f64,
    /// height of the letters above and below the baseline, whole pixels
    ascent: f64,
    descent: f64,
    /// CSS `letter-spacing` in pixels
    spacing: f64,
}

/// The first of these families that is installed.
fn installed(families: &[&str]) -> Option<(HSTRING, IDWriteFontFamily)> {
    let mut fonts: Option<IDWriteFontCollection> = None;
    unsafe { factory()?.GetSystemFontCollection(&mut fonts, false) }.ok()?;
    let fonts = fonts?;
    families.iter().find_map(|f| {
        let name = HSTRING::from(*f);
        let (mut index, mut exists) = (0, BOOL(0));
        unsafe {
            fonts.FindFamilyName(&name, &mut index, &mut exists).ok()?;
            exists.as_bool().then(|| fonts.GetFontFamily(index).ok()).flatten().map(|f| (name, f))
        }
    })
}

impl Font {
    /// `px` = font size, `line` = line height, both in final pixels.
    pub fn new(family: &str, px: f64, weight: u32, line: f64) -> Font {
        let mut font = Font { format: None, line, ascent: px, descent: px * 0.25, spacing: 0.0 };
        // styles.css `--font`
        let Some((name, family)) = installed(&[family, "Segoe UI Variable Text", "Segoe UI Variable", "Segoe UI"]) else { return font };
        let weight = DWRITE_FONT_WEIGHT(weight.clamp(1, 999) as i32);
        unsafe {
            font.format = factory().and_then(|f| {
                f.CreateTextFormat(&name, None, weight, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_STRETCH_NORMAL, px.max(1.0) as f32, w!("")).ok()
            });
            if let Ok(face) = family.GetFirstMatchingFont(weight, DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL) {
                let mut m = DWRITE_FONT_METRICS::default();
                face.GetMetrics(&mut m);
                let k = px / (m.designUnitsPerEm as f64).max(1.0);
                (font.ascent, font.descent) = ((m.ascent as f64 * k).round(), (m.descent as f64 * k).round());
            }
        }
        font
    }

    /// CSS `letter-spacing`, in pixels.
    pub fn spaced(mut self, px: f64) -> Font {
        self.spacing = px;
        self
    }

    /// One line of text, laid out.
    fn layout(&self, t: &[u16]) -> Option<IDWriteTextLayout> {
        const ENDLESS: f32 = 1e6;
        unsafe {
            let l = factory()?.CreateTextLayout(t, self.format.as_ref()?, ENDLESS, ENDLESS).ok()?;
            let _ = l.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP);
            if self.spacing != 0.0 {
                if let Ok(l) = l.cast::<IDWriteTextLayout1>() {
                    let _ = l.SetCharacterSpacing(0.0, self.spacing as f32, 0.0, DWRITE_TEXT_RANGE { startPosition: 0, length: t.len() as u32 });
                }
            }
            Some(l)
        }
    }

    /// Width of every prefix of `t` (`UNIT`s): `out[i]` = width of the first i + 1 units. Units that make
    /// one character together all count its whole width.
    fn prefixes(&self, t: &[u16]) -> Vec<i32> {
        let mut dx = vec![0; t.len()];
        let Some(l) = self.layout(t).filter(|_| !t.is_empty()) else { return dx };
        let mut clusters = vec![DWRITE_CLUSTER_METRICS::default(); t.len()];
        let mut count = 0;
        if unsafe { l.GetClusterMetrics(Some(&mut clusters), &mut count) }.is_err() {
            return dx;
        }
        let (mut at, mut x) = (0, 0.0);
        for c in &clusters[..count as usize] {
            x += c.width as f64;
            let end = (at + c.length as usize).min(dx.len());
            dx[at..end].fill((x * UNIT).round() as i32);
            at = end;
        }
        dx
    }
}

/// Puts the glyphs DirectWrite lays out into a mask.
#[implement(IDWriteTextRenderer)]
struct Painter(RefCell<Mask>);

impl IDWritePixelSnapping_Impl for Painter_Impl {
    fn IsPixelSnappingDisabled(&self, _: *const c_void) -> windows::core::Result<BOOL> {
        Ok(BOOL(1))
    }
    fn GetCurrentTransform(&self, _: *const c_void, m: *mut DWRITE_MATRIX) -> windows::core::Result<()> {
        // SAFETY: DirectWrite hands in a matrix to fill
        unsafe { *m = DWRITE_MATRIX { m11: 1.0, m12: 0.0, m21: 0.0, m22: 1.0, dx: 0.0, dy: 0.0 } };
        Ok(())
    }
    fn GetPixelsPerDip(&self, _: *const c_void) -> windows::core::Result<f32> {
        Ok(1.0)
    }
}

impl IDWriteTextRenderer_Impl for Painter_Impl {
    fn DrawGlyphRun(
        &self,
        _: *const c_void,
        x: f32,
        y: f32,
        measuring: DWRITE_MEASURING_MODE,
        run: *const DWRITE_GLYPH_RUN,
        _: *const DWRITE_GLYPH_RUN_DESCRIPTION,
        _: Ref<IUnknown>,
    ) -> windows::core::Result<()> {
        let Some(f) = factory() else { return Ok(()) };
        unsafe {
            let glyphs = f.CreateGlyphRunAnalysis(
                run,
                None,
                DWRITE_RENDERING_MODE_NATURAL_SYMMETRIC,
                measuring,
                DWRITE_GRID_FIT_MODE_ENABLED,
                DWRITE_TEXT_ANTIALIAS_MODE_CLEARTYPE,
                x,
                y,
            )?;
            // Chromium's grey is the average of ClearType's three subpixels, which is softer than
            // DirectWrite's own greyscale
            let r = glyphs.GetAlphaTextureBounds(DWRITE_TEXTURE_CLEARTYPE_3x1)?;
            let (w, h) = (r.right - r.left, r.bottom - r.top);
            if w <= 0 || h <= 0 {
                return Ok(());
            }
            let mut rgb = vec![0u8; (w * h * 3) as usize];
            glyphs.CreateAlphaTexture(DWRITE_TEXTURE_CLEARTYPE_3x1, &r, &mut rgb)?;
            let mut out = self.0.borrow_mut();
            let (ow, oh) = (out.w, out.h);
            let grey = rgb.as_chunks::<3>().0.iter().map(|c| ((c[0] as u32 + c[1] as u32 + c[2] as u32) / 3) as u8);
            for (i, v) in grey.enumerate().filter(|(_, v)| *v > 0) {
                let (px, py) = (r.left + i as i32 % w, r.top + i as i32 / w);
                if px >= 0 && py >= 0 && px < ow && py < oh {
                    let d = &mut out.a[(py * ow + px) as usize];
                    *d = d.saturating_add(v);
                }
            }
        }
        Ok(())
    }
    fn DrawUnderline(&self, _: *const c_void, _: f32, _: f32, _: *const DWRITE_UNDERLINE, _: Ref<IUnknown>) -> windows::core::Result<()> {
        Ok(())
    }
    fn DrawStrikethrough(&self, _: *const c_void, _: f32, _: f32, _: *const DWRITE_STRIKETHROUGH, _: Ref<IUnknown>) -> windows::core::Result<()> {
        Ok(())
    }
    fn DrawInlineObject(&self, _: *const c_void, _: f32, _: f32, _: Ref<IDWriteInlineObject>, _: BOOL, _: BOOL, _: Ref<IUnknown>) -> windows::core::Result<()> {
        Ok(())
    }
}

#[derive(Clone, Copy, PartialEq)]
pub enum Align {
    /// so far only `font_sheet` needs it
    #[allow(dead_code)]
    Left,
    Center,
}

fn is_low_surrogate(u: u16) -> bool {
    (0xDC00..0xE000).contains(&u)
}

/// One line of a text: its units, and whether it is cut short (ends with an ellipsis).
type Line = (Range<usize>, bool);

/// Breaks `t` into at most `max_lines` lines no wider than `width`, after spaces and hyphens where
/// possible, inside a word only when the word alone is wider than the line.
fn break_lines(t: &[u16], dx: &[i32], width: i32, ellipsis: i32, max_lines: usize) -> Vec<Line> {
    let space = |u: u16| u == 0x20 || u == 0x09 || u == 0x0A;
    let trim = |start: usize, mut end: usize| {
        while end > start && space(t[end - 1]) {
            end -= 1;
        }
        end
    };
    let mut out: Vec<Line> = Vec::new();
    let mut start = 0;
    while out.len() < max_lines {
        while start < t.len() && space(t[start]) {
            start += 1;
        }
        if start >= t.len() {
            break;
        }
        let base = if start == 0 { 0 } else { dx[start - 1] };
        // end of the units from `start` that fit; a space at the end may hang over
        let fit = |limit: i32| (start..t.len()).take_while(|&i| dx[i] - base <= limit || space(t[i])).last().map_or(start, |i| i + 1);
        let mut end = fit(width);
        if end < t.len() && out.len() + 1 == max_lines {
            let mut e = fit(width - ellipsis);
            if e < t.len() && e > start && is_low_surrogate(t[e]) {
                e -= 1;
            }
            out.push((start..trim(start, e), true));
            break;
        }
        if end < t.len() {
            let after = |i: &usize| space(t[i - 1]) || t[i - 1] == b'-' as u16;
            if let Some(b) = (start + 1..=end).rev().find(after) {
                end = b;
            } else {
                // at least one whole character
                end = end.max(start + 1);
                if end < t.len() && is_low_surrogate(t[end]) {
                    end = if end - 1 > start { end - 1 } else { end + 1 };
                }
            }
        }
        out.push((start..trim(start, end), false));
        start = end;
    }
    out
}

/// Lays `text` out in a box `max_w` wide and returns its coverage, as large as the text.
pub fn render(text: &str, font: &Font, max_w: f64, max_lines: usize, align: Align) -> Mask {
    let t: Vec<u16> = text.encode_utf16().collect();
    let dx = font.prefixes(&t);
    let dots = font.prefixes(&[ELLIPSIS])[0];
    let lines = break_lines(&t, &dx, (max_w * UNIT) as i32, dots, max_lines.max(1));
    let line_w = |(r, cut): &Line| {
        let w = if r.is_empty() { 0 } else { dx[r.end - 1] - if r.start == 0 { 0 } else { dx[r.start - 1] } };
        w + if *cut { dots } else { 0 }
    };
    let widest = lines.iter().map(line_w).max().unwrap_or(0) as f64 / UNIT;
    if widest <= 0.0 {
        return Mask::default();
    }
    // room on both sides: italics and some letters reach past their width
    let w = widest.ceil() + SIDE * 2.0;
    let h = (font.line * lines.len() as f64).ceil();
    let painter = Painter(RefCell::new(Mask { w: w as i32, h: h as i32, a: vec![0; (w * h) as usize] }));
    let target: windows::core::ComObject<Painter> = painter.into();
    let renderer: IDWriteTextRenderer = target.to_interface();
    // half of what the line is higher than the letters goes above them, in whole pixels
    let above = ((font.line - font.ascent - font.descent) / 2.0).floor() + font.ascent;
    for (i, line) in lines.iter().enumerate() {
        let mut s = t[line.0.clone()].to_vec();
        if line.1 {
            s.push(ELLIPSIS);
        }
        let x = SIDE + if align == Align::Center { (w - SIDE * 2.0 - line_w(line) as f64 / UNIT) / 2.0 } else { 0.0 };
        let baseline = (font.line * i as f64 + above).round();
        if let Some(l) = font.layout(&s) {
            let mut m = [DWRITE_LINE_METRICS::default(); 1];
            let mut count = 0;
            unsafe {
                let _ = l.GetLineMetrics(Some(&mut m), &mut count);
                let _ = l.Draw(None, &renderer, x as f32, baseline as f32 - m[0].baseline);
            }
        }
    }
    let out = std::mem::take(&mut *target.0.borrow_mut());
    out
}

/// Empty pixels left and right of a rendered text.
pub const SIDE: f64 = 2.0;

/// `m` with room around it, blurred: what a text shadow of this colour is drawn from.
pub fn shadow(m: &Mask, pad: i32, sigma: f64, color: u32) -> Mask {
    let curve = text_curve(color);
    let (w, h) = (m.w + pad * 2, m.h + pad * 2);
    let mut out = Mask { w, h, a: vec![0; (w * h) as usize] };
    for y in 0..m.h {
        let from = (y * m.w) as usize;
        let to = ((y + pad) * w + pad) as usize;
        for (d, c) in out.a[to..to + m.w as usize].iter_mut().zip(&m.a[from..from + m.w as usize]) {
            *d = curve[*c as usize];
        }
    }
    out.blur(sigma);
    out
}

#[cfg(test)]
mod tests {
    use super::super::paint::Canvas;
    use super::*;

    fn lines(text: &str, width: i32, max: usize) -> Vec<String> {
        let t: Vec<u16> = text.encode_utf16().collect();
        let dx: Vec<i32> = (1..=t.len() as i32).map(|i| i * 10).collect(); // every unit 10 wide
        break_lines(&t, &dx, width, 10, max)
            .into_iter()
            .map(|(r, cut)| String::from_utf16_lossy(&t[r]) + if cut { "…" } else { "" })
            .collect()
    }

    #[test]
    fn breaks_after_spaces_and_hyphens_and_cuts_the_last_line() {
        assert_eq!(lines("Google Chrome", 80, 2), ["Google", "Chrome"]);
        assert_eq!(lines("Steam", 80, 2), ["Steam"]);
        assert_eq!(lines("mywebsite-new-page", 110, 2), ["mywebsite-", "new-page"]);
        assert_eq!(lines("Visual Studio Code", 80, 2), ["Visual", "Studio…"]);
        assert_eq!(lines("abcdefghijklmnop", 50, 2), ["abcde", "fghi…"]);
        assert_eq!(lines("a b", 10, 3), ["a", "b"]);
        assert_eq!(lines("", 50, 2), Vec::<String>::new());
        assert_eq!(lines("   ", 50, 2), Vec::<String>::new());
    }

    #[test]
    fn never_splits_a_surrogate_pair_or_loops() {
        for w in [1, 5, 10, 15, 25, 35] {
            for max in 1..6 {
                let l = lines("🏆🏆🏆 🏆a🏆", w, max);
                assert!(l.len() <= max);
                assert!(!l.concat().contains('\u{FFFD}'), "{w} {max} {l:?}");
            }
        }
    }

    #[test]
    fn renders_smooth_text_inside_its_box() {
        let f = Font::new("Segoe UI", 12.0, 400, 15.36);
        let m = render("Geri Dönüşüm Kutusu", &f, 69.0, 2, Align::Center);
        assert!(m.w <= 69 + 5 && m.h == 31, "{} {}", m.w, m.h);
        assert!(m.a.iter().any(|&a| a > 180) && m.a.iter().any(|&a| a > 20 && a < 180));
        assert!(render("Geri", &f, 69.0, 1, Align::Left).w > 18);
        assert!(render("", &f, 69.0, 2, Align::Center).a.is_empty());
    }

    /// The texts of a page that a browser draws too, to compare both: into the PNG FE_FONT_SHEET.
    /// `cargo test --lib font_sheet -- --ignored`
    #[test]
    #[ignore]
    fn font_sheet() {
        const UI: &str = "Segoe UI Variable Text";
        let names = [
            "Geri Dönüşüm Kutusu", "Google Chrome", "Visual Studio Code", "eski şeyler filan", "notlar", "Counter-Strike 2",
            "Battle.net", "rapor-2026.12.19.1234567", "Hesap Makinesi", "Not Defteri", "OpenVPN Connect", "README",
        ];
        let mut c = Canvas::new(980, 130).unwrap();
        c.clear(0);
        let label = Font::new(UI, 12.0, 400, 15.36);
        for (i, n) in names.iter().enumerate() {
            let m = render(n, &label, 65.0, 2, Align::Center);
            c.text(&m, (i as f64 * 81.0 + 40.5 - m.w as f64 / 2.0).round() as i32, 1, 0xffff_ffff);
        }
        let one: [(&str, f64, u32, f64, i32, i32); 7] = [
            ("Resim Grubu Çalışma", 26.0, 600, 34.0, 0, 84),
            ("Belgeler Grubu Şğıİ", 15.0, 600, 20.0, 330, 88),
            ("Silindi. Ctrl+Z geri getirir.", 13.0, 400, 19.0, 520, 88),
            ("Bitti", 13.0, 600, 18.0, 720, 88),
            ("12", 12.0, 700, 16.0, 780, 88),
            ("12,4 MB", 10.2, 400, 13.0, 820, 88),
            ("2 / 3", 12.0, 400, 18.0, 900, 88),
        ];
        for (t, px, weight, line, x, y) in one {
            let font = Font::new(UI, px, weight, line).spaced(if px > 20.0 { -0.01 * px } else { 0.0 });
            let m = render(t, &font, 600.0, 1, Align::Left);
            c.text(&m, x - 2, y, 0xffff_ffff);
        }
        let rgba: Vec<u8> = c.pixels().iter().flat_map(|p| [255, 255, 255, (p >> 24) as u8]).collect();
        std::fs::write(std::env::var("FE_FONT_SHEET").unwrap(), crate::icons::encode_png(980, 130, &rgba).unwrap()).unwrap();
    }
}
