//! Offline OCR using the OCR engine built into Windows (`Windows.Media.Ocr`).
//!
//! No network service or bundled model is needed: Windows ships the
//! recognizer with the installed OCR language packs. Recognition runs on a
//! worker thread so the editor stays responsive while text is extracted.

use image::RgbaImage;

/// Extract text from an RGBA image using the Windows OCR engine.
pub fn recognize(img: &RgbaImage) -> Result<String, String> {
    recognize_platform(img)
}

/// Copy plain text to the Windows clipboard.
pub fn copy_text_to_clipboard(text: &str) -> Result<(), String> {
    let mut cb = arboard::Clipboard::new().map_err(|e| format!("Clipboard unavailable: {e}"))?;
    cb.set_text(text.to_string()).map_err(|e| format!("Could not copy text: {e}"))
}

fn clean_text(raw: &str) -> String {
    let mut lines: Vec<&str> = raw.lines().map(|l| l.trim_end()).collect();
    while lines.first().map(|l| l.is_empty()).unwrap_or(false) {
        lines.remove(0);
    }
    while lines.last().map(|l| l.is_empty()).unwrap_or(false) {
        lines.pop();
    }
    lines.join("\n")
}

#[cfg(windows)]
fn recognize_platform(img: &RgbaImage) -> Result<String, String> {
    use image::{imageops::FilterType, RgbaImage as Img};
    use windows::Graphics::Imaging::{BitmapDecoder, SoftwareBitmap};
    use windows::Media::Ocr::OcrEngine;
    use windows::Storage::Streams::{DataWriter, InMemoryRandomAccessStream};
    use windows::Win32::System::WinRT::{RoInitialize, RO_INIT_MULTITHREADED};

    // Windows OCR enforces both a maximum and a minimum image dimension. Fit
    // oversized captures inside the limit and enlarge tiny crops so text can
    // still be recognized.
    let (w, h) = (img.width(), img.height());
    if w == 0 || h == 0 {
        return Err("Image is empty".into());
    }
    let max_dim = OcrEngine::MaxImageDimension().unwrap_or(8192).max(1);
    let min_dim = 40u32;
    let resized: Option<Img> = if w > max_dim || h > max_dim {
        let scale = max_dim as f32 / w.max(h) as f32;
        let nw = ((w as f32 * scale).floor() as u32).max(1);
        let nh = ((h as f32 * scale).floor() as u32).max(1);
        Some(image::imageops::resize(img, nw, nh, FilterType::Lanczos3))
    } else if w.min(h) < min_dim {
        let scale = (min_dim as f32 / w.min(h) as f32).min(8.0);
        let nw = ((w as f32 * scale).ceil() as u32).max(1);
        let nh = ((h as f32 * scale).ceil() as u32).max(1);
        Some(image::imageops::resize(img, nw, nh, FilterType::Lanczos3))
    } else {
        None
    };
    let source = resized.as_ref().unwrap_or(img);

    // Encode as PNG and hand the bytes to WinRT through an in-memory stream.
    let mut png = Vec::new();
    let encoder = image::codecs::png::PngEncoder::new(&mut png);
    image::ImageEncoder::write_image(
        encoder,
        source.as_raw(),
        source.width(),
        source.height(),
        image::ExtendedColorType::Rgba8,
    )
    .map_err(|e| format!("Could not prepare image for OCR: {e}"))?;

    // The recognition thread is a fresh OS thread, so initialize WinRT in MTA
    // mode before using the async WinRT APIs (ignoring an already-initialized
    // thread).
    unsafe {
        let _ = RoInitialize(RO_INIT_MULTITHREADED);
    }

    let fail = |e: windows::core::Error| format!("OCR failed: {e}");
    let stream = InMemoryRandomAccessStream::new().map_err(fail)?;
    let writer = DataWriter::CreateDataWriter(&stream).map_err(fail)?;
    writer.WriteBytes(&png).map_err(fail)?;
    writer.StoreAsync().map_err(fail)?.join().map_err(fail)?;
    writer.FlushAsync().map_err(fail)?.join().map_err(fail)?;
    let _ = writer.DetachStream();
    stream.Seek(0).map_err(fail)?;

    let decoder = BitmapDecoder::CreateAsync(&stream).map_err(fail)?.join().map_err(fail)?;
    let bitmap: SoftwareBitmap = decoder.GetSoftwareBitmapAsync().map_err(fail)?.join().map_err(fail)?;
    let engine = OcrEngine::TryCreateFromUserProfileLanguages().map_err(|_| {
        "Windows OCR is not available. Install a language pack with OCR support in Windows Settings.".to_string()
    })?;
    let result = engine.RecognizeAsync(&bitmap).map_err(fail)?.join().map_err(fail)?;
    // Keep the engine's line structure instead of using `result.Text()`, which
    // flattens every recognized line into a single line.
    let mut lines: Vec<String> = Vec::new();
    for line in result.Lines().map_err(fail)? {
        lines.push(line.Text().map_err(fail)?.to_string_lossy());
    }
    Ok(clean_text(&lines.join("\n")))
}

#[cfg(not(windows))]
fn recognize_platform(_img: &RgbaImage) -> Result<String, String> {
    Err("OCR is only available on Windows".into())
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    use ab_glyph::{Font, FontArc, PxScale, ScaleFont};
    use image::{Rgba, RgbaImage};

    #[test]
    fn clean_text_trims_trailing_whitespace_and_blank_edges() {
        assert_eq!(clean_text("\n\nHello  \r\nworld\t\n\n"), "Hello\nworld");
        assert_eq!(clean_text("  indented\n  lines  "), "  indented\n  lines");
        assert_eq!(clean_text("\n \n\t\n"), "");
    }

    #[test]
    fn recognizes_rendered_text() {
        let font = FontArc::try_from_vec(
            std::fs::read("C:/Windows/Fonts/segoeuib.ttf").expect("Segoe UI Bold"),
        )
        .expect("parse font");
        let mut img = RgbaImage::from_pixel(900, 280, Rgba([255, 255, 255, 255]));
        let scale = PxScale::from(64.0);
        let sf = font.as_scaled(scale);
        let draw_line = |img: &mut RgbaImage, text: &str, baseline: f32| {
            let mut x = 30.0f32;
            for ch in text.chars() {
                let gid = font.glyph_id(ch);
                let glyph = gid.with_scale_and_position(scale, ab_glyph::point(x, baseline));
                if let Some(outlined) = font.outline_glyph(glyph) {
                    let b = outlined.px_bounds();
                    outlined.draw(|dx, dy, cov| {
                        let px = b.min.x as i32 + dx as i32;
                        let py = b.min.y as i32 + dy as i32;
                        if px >= 0 && py >= 0 && (px as u32) < img.width() && (py as u32) < img.height() {
                            let v = (255.0 * (1.0 - cov)).round().clamp(0.0, 255.0) as u8;
                            img.put_pixel(px as u32, py as u32, Rgba([v, v, v, 255]));
                        }
                    });
                }
                x += sf.h_advance(gid);
            }
        };
        draw_line(&mut img, "Hello SnipRust 12345", 100.0);
        draw_line(&mut img, "Second line 2026", 210.0);

        let text = recognize(&img).expect("OCR should succeed");
        eprintln!("OCR result: {text:?}");
        let lines: Vec<&str> = text.lines().collect();
        assert!(lines.len() >= 2, "OCR should preserve line breaks: {text:?}");
        assert!(lines[0].contains("Hello"), "OCR missed 'Hello': {text:?}");
        assert!(lines[0].contains("SnipRust"), "OCR missed 'SnipRust': {text:?}");
        assert!(lines[0].contains("12345"), "OCR missed '12345': {text:?}");
        assert!(text.contains("Second line"), "OCR missed 'Second line': {text:?}");
    }
}
