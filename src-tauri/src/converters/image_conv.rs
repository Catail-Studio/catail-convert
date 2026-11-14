//! PNG, JPG, WebP, AVIF, ICO, BMP, TIFF and SVG, in pure Rust apart from libwebp (built from
//! source). AVIF is written here but read by the window: see `FileMetadata::needs_webview_decode`.

use std::fs;
use std::io::Cursor;
use std::path::Path;
use std::sync::{Arc, OnceLock};

use image::codecs::avif::AvifEncoder;
use image::codecs::ico::{IcoEncoder, IcoFrame};
use image::codecs::jpeg::JpegEncoder;
use image::codecs::png::{CompressionType, FilterType as PngFilter, PngEncoder};
use image::imageops::FilterType;
use image::{DynamicImage, ExtendedColorType, GenericImageView, ImageDecoder, ImageFormat, ImageReader, RgbImage, RgbaImage};
use img_parts::{Bytes, DynImage, ImageEXIF, ImageICC};
use resvg::{tiny_skia, usvg};

use super::{write_output, OutputPlan};
use crate::models::GlobalConversionOptions;

/// The biggest side we rasterize an SVG to.
const SVG_MAX_SIDE: f32 = 8192.0;

fn fonts() -> Arc<usvg::fontdb::Database> {
    static FONTS: OnceLock<Arc<usvg::fontdb::Database>> = OnceLock::new();
    FONTS
        .get_or_init(|| {
            let mut db = usvg::fontdb::Database::new();
            db.load_system_fonts();
            Arc::new(db)
        })
        .clone()
}

/// Draws an SVG at its own size, or at `max_width`/`max_height` when given (vectors scale up
/// as well as down).
pub fn rasterize_svg(path: &Path, opts: &GlobalConversionOptions) -> Result<DynamicImage, String> {
    let data = fs::read(path).map_err(|e| e.to_string())?;
    let options = usvg::Options {
        resources_dir: path.parent().map(Path::to_path_buf),
        fontdb: fonts(),
        ..Default::default()
    };
    let tree = usvg::Tree::from_data(&data, &options).map_err(|e| format!("SVG: {e}"))?;
    let size = tree.size();
    let (w0, h0) = (size.width().max(1.0), size.height().max(1.0));
    let mut scale = 1.0f32;
    match (opts.max_width.filter(|v| *v > 0), opts.max_height.filter(|v| *v > 0)) {
        (Some(w), Some(h)) => scale = (w as f32 / w0).min(h as f32 / h0),
        (Some(w), None) => scale = w as f32 / w0,
        (None, Some(h)) => scale = h as f32 / h0,
        (None, None) => {}
    }
    scale = scale.min(SVG_MAX_SIDE / w0.max(h0));
    let (w, h) = (((w0 * scale).round() as u32).max(1), ((h0 * scale).round() as u32).max(1));
    let mut pixmap = tiny_skia::Pixmap::new(w, h).ok_or("SVG: size")?;
    resvg::render(&tree, tiny_skia::Transform::from_scale(scale, scale), &mut pixmap.as_mut());
    let mut rgba = RgbaImage::new(w, h);
    for (dst, src) in rgba.pixels_mut().zip(pixmap.pixels()) {
        let c = src.demultiply();
        *dst = image::Rgba([c.red(), c.green(), c.blue(), c.alpha()]);
    }
    Ok(DynamicImage::ImageRgba8(rgba))
}

/// Decodes any raster input. `upright` turns the pixels the way the camera's EXIF says.
pub fn decode(path: &Path, upright: bool) -> Result<DynamicImage, String> {
    let reader = ImageReader::open(path)
        .map_err(|e| e.to_string())?
        .with_guessed_format()
        .map_err(|e| e.to_string())?;
    let mut decoder = reader.into_decoder().map_err(|e| e.to_string())?;
    let orientation = decoder.orientation().ok();
    let mut img = DynamicImage::from_decoder(decoder).map_err(|e| e.to_string())?;
    if upright {
        if let Some(orientation) = orientation {
            img.apply_orientation(orientation);
        }
    }
    Ok(img)
}

/// Shrinks to fit the width/height limits, keeping the aspect ratio. Never enlarges.
pub fn fit(img: DynamicImage, opts: &GlobalConversionOptions) -> DynamicImage {
    let (w, h) = img.dimensions();
    let max_w = opts.max_width.filter(|v| *v > 0).unwrap_or(u32::MAX);
    let max_h = opts.max_height.filter(|v| *v > 0).unwrap_or(u32::MAX);
    if w <= max_w && h <= max_h {
        return img;
    }
    img.resize(max_w.min(w), max_h.min(h), FilterType::Lanczos3)
}

/// Loads an image upright and within the size limits, whatever its format.
pub fn load(path: &Path, format: &str, opts: &GlobalConversionOptions, upright: bool) -> Result<DynamicImage, String> {
    if format == "svg" {
        rasterize_svg(path, opts)
    } else {
        decode(path, upright).map(|img| fit(img, opts))
    }
}

/// Transparent pixels over white, for formats without alpha.
pub fn flatten(img: &DynamicImage) -> RgbImage {
    if !img.color().has_alpha() {
        return img.to_rgb8();
    }
    let rgba = img.to_rgba8();
    let mut out = RgbImage::new(rgba.width(), rgba.height());
    for (dst, src) in out.pixels_mut().zip(rgba.pixels()) {
        let a = src[3] as u32;
        let blend = |c: u8| ((c as u32 * a + 255 * (255 - a) + 127) / 255) as u8;
        *dst = image::Rgb([blend(src[0]), blend(src[1]), blend(src[2])]);
    }
    out
}

pub fn encode_jpeg(img: &DynamicImage, quality: u8) -> Result<Vec<u8>, String> {
    let rgb = flatten(img);
    let mut buf = Vec::new();
    JpegEncoder::new_with_quality(&mut buf, quality.clamp(1, 100))
        .encode_image(&rgb)
        .map_err(|e| e.to_string())?;
    Ok(buf)
}

fn encode_png(img: &DynamicImage) -> Result<Vec<u8>, String> {
    let mut buf = Vec::new();
    let encoder = PngEncoder::new_with_quality(&mut buf, CompressionType::Best, PngFilter::Adaptive);
    img.write_with_encoder(encoder).map_err(|e| e.to_string())?;
    Ok(buf)
}

fn encode_webp(img: &DynamicImage, quality: u8) -> Result<Vec<u8>, String> {
    let rgba = img.to_rgba8();
    let encoder = webp::Encoder::from_rgba(rgba.as_raw(), rgba.width(), rgba.height());
    let memory = if quality >= 100 {
        encoder.encode_lossless()
    } else {
        encoder.encode(quality.clamp(1, 99) as f32)
    };
    Ok(memory.to_vec())
}

fn encode_avif(img: &DynamicImage, quality: u8) -> Result<Vec<u8>, String> {
    let mut buf = Vec::new();
    let encoder = AvifEncoder::new_with_speed_quality(&mut buf, 6, quality.clamp(1, 100));
    let img = if img.color().has_alpha() {
        DynamicImage::ImageRgba8(img.to_rgba8())
    } else {
        DynamicImage::ImageRgb8(img.to_rgb8())
    };
    img.write_with_encoder(encoder).map_err(|e| e.to_string())?;
    Ok(buf)
}

/// The image centered on a transparent square of `side` pixels.
fn square(img: &DynamicImage, side: u32) -> RgbaImage {
    let fitted = img.resize(side, side, FilterType::Lanczos3).to_rgba8();
    let mut canvas = RgbaImage::new(side, side);
    let x = (side - fitted.width()) / 2;
    let y = (side - fitted.height()) / 2;
    image::imageops::overlay(&mut canvas, &fitted, x as i64, y as i64);
    canvas
}

fn encode_ico(img: &DynamicImage, sizes: &[u32]) -> Result<Vec<u8>, String> {
    let mut sizes: Vec<u32> = sizes.iter().copied().filter(|s| (1..=256).contains(s)).collect();
    sizes.sort_unstable();
    sizes.dedup();
    if sizes.is_empty() {
        sizes = vec![16, 32, 48, 256];
    }
    let squares: Vec<RgbaImage> = sizes.iter().map(|s| square(img, *s)).collect();
    let frames = squares
        .iter()
        .map(|sq| IcoFrame::as_png(sq.as_raw(), sq.width(), sq.height(), ExtendedColorType::Rgba8))
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| e.to_string())?;
    let mut buf = Vec::new();
    IcoEncoder::new(&mut buf)
        .encode_images(&frames)
        .map_err(|e| e.to_string())?;
    Ok(buf)
}

fn encode_with(img: &DynamicImage, format: ImageFormat) -> Result<Vec<u8>, String> {
    let mut cursor = Cursor::new(Vec::new());
    let img = if img.color().has_alpha() {
        DynamicImage::ImageRgba8(img.to_rgba8())
    } else {
        DynamicImage::ImageRgb8(img.to_rgb8())
    };
    img.write_to(&mut cursor, format).map_err(|e| e.to_string())?;
    Ok(cursor.into_inner())
}

pub fn encode(img: &DynamicImage, target: &str, opts: &GlobalConversionOptions) -> Result<Vec<u8>, String> {
    match target {
        "png" => encode_png(img),
        "jpg" => encode_jpeg(img, opts.quality),
        "webp" => encode_webp(img, opts.quality),
        "avif" => encode_avif(img, opts.quality),
        "ico" => encode_ico(img, &opts.ico_sizes),
        "bmp" => encode_with(img, ImageFormat::Bmp),
        "tiff" => encode_with(img, ImageFormat::Tiff),
        other => Err(format!("{other}: not an image format")),
    }
}

/// Formats whose EXIF and color profile we can carry over.
fn carries_metadata(format: &str) -> bool {
    matches!(format, "jpg" | "png" | "webp")
}

/// Copies the color profile, and the EXIF unless the user strips it, from `source` into the
/// encoded `out`. Best effort: the conversion stands even if this part fails.
fn carry_metadata(source: &Path, out: Vec<u8>, keep_exif: bool) -> Vec<u8> {
    let Ok(data) = fs::read(source) else {
        return out;
    };
    let Ok(Some(src)) = DynImage::from_bytes(Bytes::from(data)) else {
        return out;
    };
    let Ok(Some(mut dst)) = DynImage::from_bytes(Bytes::from(out.clone())) else {
        return out;
    };
    dst.set_icc_profile(src.icc_profile());
    if keep_exif {
        dst.set_exif(src.exif());
    }
    let mut buf = Vec::new();
    match dst.encoder().write_to(&mut buf) {
        Ok(_) => buf,
        Err(_) => out,
    }
}

pub fn convert_file(
    input: &Path,
    format: &str,
    target: &str,
    opts: &GlobalConversionOptions,
    plan: &OutputPlan,
    report: &(dyn Fn(u8) + Sync),
) -> Result<std::path::PathBuf, String> {
    let carries = carries_metadata(format) && carries_metadata(target);
    let keep_exif = carries && !opts.strip_metadata;
    // With the EXIF kept, its orientation tag still turns the picture; don't turn it twice.
    let img = load(input, format, opts, !keep_exif)?;
    report(45);
    let mut bytes = encode(&img, target, opts)?;
    drop(img);
    report(85);
    if carries {
        bytes = carry_metadata(input, bytes, keep_exif);
    }
    let out = plan.reserve(target)?;
    write_output(&out, &bytes)?;
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn plan(dir: &Path) -> OutputPlan {
        OutputPlan {
            dir: dir.to_path_buf(),
            stem: "out".into(),
        }
    }

    fn sample(dir: &Path) -> PathBuf {
        let mut img = RgbaImage::new(64, 40);
        for (x, y, p) in img.enumerate_pixels_mut() {
            *p = image::Rgba([(x * 4) as u8, (y * 6) as u8, 128, if x < 8 { 0 } else { 255 }]);
        }
        let path = dir.join("in.png");
        img.save(&path).unwrap();
        path
    }

    #[test]
    fn converts_to_every_raster_target() {
        let dir = tempfile::tempdir().unwrap();
        let input = sample(dir.path());
        let opts = GlobalConversionOptions::default();
        for target in ["png", "jpg", "webp", "avif", "ico", "bmp", "tiff"] {
            let out = convert_file(&input, "png", target, &opts, &plan(dir.path()), &|_| {}).unwrap();
            let len = fs::metadata(&out).unwrap().len();
            assert!(len > 0, "{target} is empty");
            if target != "avif" {
                image::open(&out).unwrap_or_else(|e| panic!("{target}: {e}"));
            }
        }
    }

    #[test]
    fn resizes_keeping_the_ratio() {
        let dir = tempfile::tempdir().unwrap();
        let input = sample(dir.path());
        let opts = GlobalConversionOptions {
            max_width: Some(32),
            ..Default::default()
        };
        let out = convert_file(&input, "png", "png", &opts, &plan(dir.path()), &|_| {}).unwrap();
        assert_eq!(image::open(out).unwrap().dimensions(), (32, 20));
    }

    #[test]
    fn rasterizes_svg() {
        let dir = tempfile::tempdir().unwrap();
        let svg = dir.path().join("a.svg");
        fs::write(&svg, r##"<svg xmlns="http://www.w3.org/2000/svg" width="20" height="10"><rect width="20" height="10" fill="#f7b3cf"/></svg>"##).unwrap();
        let out = convert_file(&svg, "svg", "png", &GlobalConversionOptions::default(), &plan(dir.path()), &|_| {}).unwrap();
        let img = image::open(out).unwrap().to_rgba8();
        assert_eq!(img.dimensions(), (20, 10));
        assert_eq!(img.get_pixel(5, 5).0, [0xf7, 0xb3, 0xcf, 255]);
    }

    #[test]
    fn broken_file_is_an_error_not_a_crash() {
        let dir = tempfile::tempdir().unwrap();
        let bad = dir.path().join("bad.png");
        fs::write(&bad, b"not a picture").unwrap();
        assert!(convert_file(&bad, "png", "jpg", &GlobalConversionOptions::default(), &plan(dir.path()), &|_| {}).is_err());
        // Nothing half-written is left behind.
        assert!(!dir.path().join("out.jpg").exists());
    }
}
