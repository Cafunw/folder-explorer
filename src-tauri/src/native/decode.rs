//! Image files as pictures: Windows' own decoders (PNG, JPEG, WebP, GIF, BMP, ICO…), and resvg for SVG,
//! which they don't read. Needs a COM apartment; run it on a worker thread.

use std::path::Path;

use windows::core::{w, Interface, Result, HSTRING};
use windows::Win32::Foundation::GENERIC_READ;
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::System::Com::StructuredStorage::PROPVARIANT;
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER};

use super::paint::Bitmap;

fn is_svg(path: &str) -> bool {
    Path::new(path).extension().is_some_and(|e| e.eq_ignore_ascii_case("svg"))
}

/// The sides of a `w` × `h` picture whose longer one is `px`.
fn longest(w: f64, h: f64, px: i32) -> (i32, i32) {
    let k = px as f64 / w.max(h).max(1e-6);
    let side = |v: f64| ((v * k).round() as i32).max(1);
    (side(w), side(h))
}

/// An icon's picture, its longer side `px`.
pub fn icon(path: &str, px: i32) -> Option<Bitmap> {
    if is_svg(path) {
        return svg(&std::fs::read(path).ok()?, px);
    }
    unsafe { decoded(path, Some(px), |w, h| longest(w, h, px)) }.ok()
}

/// A picture at the size `fit` makes of its own (device px).
pub fn picture(path: &str, fit: impl FnOnce(f64, f64) -> (i32, i32)) -> Option<Bitmap> {
    unsafe { decoded(path, None, fit) }.ok()
}

fn svg(data: &[u8], px: i32) -> Option<Bitmap> {
    use resvg::{tiny_skia, usvg};
    let tree = usvg::Tree::from_data(data, &usvg::Options::default(), &usvg::Resolvers::default()).ok()?;
    let size = tree.size();
    let (w, h) = longest(size.width() as f64, size.height() as f64, px);
    let mut map = tiny_skia::Pixmap::new(w as u32, h as u32)?;
    let to = tiny_skia::Transform::from_scale(w as f32 / size.width(), h as f32 / size.height());
    resvg::render(&tree, to, &mut map.as_mut());
    // premultiplied RGBA → the canvas' order
    let px = map.data().as_chunks::<4>().0.iter().map(|p| u32::from_be_bytes([p[3], p[0], p[1], p[2]])).collect();
    Some(Bitmap { w, h, px })
}

/// How a photo has to be turned to stand upright (its EXIF orientation), and whether its sides swap.
unsafe fn turned(frame: &IWICBitmapFrameDecode) -> (WICBitmapTransformOptions, bool) {
    let read = || -> Result<u16> {
        let mut v = PROPVARIANT::default();
        frame.GetMetadataQueryReader()?.GetMetadataByName(w!("/app1/ifd/{ushort=274}"), &mut v)?;
        u16::try_from(&v)
    };
    let both = |a: WICBitmapTransformOptions, b: WICBitmapTransformOptions| WICBitmapTransformOptions(a.0 | b.0);
    match read().unwrap_or(1) {
        2 => (WICBitmapTransformFlipHorizontal, false),
        3 => (WICBitmapTransformRotate180, false),
        4 => (WICBitmapTransformFlipVertical, false),
        5 => (both(WICBitmapTransformRotate270, WICBitmapTransformFlipHorizontal), true),
        6 => (WICBitmapTransformRotate90, true),
        7 => (both(WICBitmapTransformRotate90, WICBitmapTransformFlipHorizontal), true),
        8 => (WICBitmapTransformRotate270, true),
        _ => (WICBitmapTransformRotate0, false),
    }
}

/// `at_least`: of several pictures in a file (ICO) the smallest that is this large.
unsafe fn decoded(path: &str, at_least: Option<i32>, fit: impl FnOnce(f64, f64) -> (i32, i32)) -> Result<Bitmap> {
    let wic: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
    let file = wic.CreateDecoderFromFilename(&HSTRING::from(path), None, GENERIC_READ, WICDecodeMetadataCacheOnDemand)?;
    let size_of = |f: &IWICBitmapFrameDecode| -> Result<(u32, u32)> {
        let (mut w, mut h) = (0, 0);
        f.GetSize(&mut w, &mut h)?;
        Ok((w, h))
    };
    let mut frame = file.GetFrame(0)?;
    let ico = file.GetContainerFormat().is_ok_and(|f| f == GUID_ContainerFormatIco);
    if let Some(px) = at_least.filter(|_| ico) {
        let mut best = size_of(&frame)?.0 as i32;
        for i in 1..file.GetFrameCount()? {
            let f = file.GetFrame(i)?;
            let w = size_of(&f)?.0 as i32;
            if if best >= px { (px..best).contains(&w) } else { w > best } {
                (best, frame) = (w, f);
            }
        }
    }
    let (w, h) = size_of(&frame)?;
    let (turn, swapped) = turned(&frame);
    let (w, h) = if swapped { (h, w) } else { (w, h) };
    let (tw, th) = fit(w as f64, h as f64);
    let (tw, th) = (tw.max(1), th.max(1));
    let mut source: IWICBitmapSource = frame.cast()?;
    // made smaller first: turning keeps the whole picture in memory
    let (sw, sh) = if swapped { (th, tw) } else { (tw, th) };
    let scaler = wic.CreateBitmapScaler()?;
    scaler.Initialize(&source, sw as u32, sh as u32, WICBitmapInterpolationModeHighQualityCubic)?;
    source = scaler.cast()?;
    let format = wic.CreateFormatConverter()?;
    format.Initialize(&source, &GUID_WICPixelFormat32bppPBGRA, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeCustom)?;
    source = format.cast()?;
    if turn != WICBitmapTransformRotate0 {
        let still = wic.CreateBitmapFromSource(&source, WICBitmapCacheOnLoad)?;
        let t = wic.CreateBitmapFlipRotator()?;
        t.Initialize(&still, turn)?;
        source = t.cast()?;
    }
    let mut bytes = vec![0u8; tw as usize * th as usize * 4];
    source.CopyPixels(std::ptr::null(), tw as u32 * 4, &mut bytes)?;
    let px = bytes.as_chunks::<4>().0.iter().map(|p| u32::from_le_bytes(*p)).collect();
    Ok(Bitmap { w: tw, h: th, px })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn svg_and_png_files_become_pictures() {
        let _com = crate::util::ComApartment::sta();
        let dir = std::env::temp_dir().join(format!("fe-decode-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = |name: &str, bytes: &[u8]| {
            let p = dir.join(name);
            std::fs::write(&p, bytes).unwrap();
            p.to_string_lossy().to_string()
        };
        // a style sheet, as icon packs use them; twice as wide as high
        let svg = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 10"><style>.a{fill:#ff0000}</style><rect class="a" width="10" height="10"/></svg>"##;
        let b = icon(&file("a.svg", svg), 64).unwrap();
        assert_eq!((b.w, b.h), (64, 32));
        assert_eq!((b.px[(16 * 64 + 8) as usize], b.px[(16 * 64 + 56) as usize]), (0xffff_0000, 0));

        let rgba: Vec<u8> = (0..8 * 4).flat_map(|i| if i % 8 < 4 { [0, 255, 0, 255] } else { [0, 0, 255, 128] }).collect();
        let png = file("b.PNG", &crate::icons::encode_png(8, 4, &rgba).unwrap());
        let b = picture(&png, |w, h| (w as i32, h as i32)).unwrap();
        assert_eq!((b.w, b.h, b.px[0], b.px[7]), (8, 4, 0xff00_ff00, 0x8000_0080));
        assert_eq!(icon(&png, 32).map(|b| (b.w, b.h)), Some((32, 16)));
        assert!(icon(&file("c.png", b"nothing"), 32).is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
