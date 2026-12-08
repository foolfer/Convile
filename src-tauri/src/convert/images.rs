use std::fs::File;
use std::io::BufWriter;
use std::path::Path;

use image::codecs::jpeg::JpegEncoder;
use image::imageops::FilterType;
use image::{DynamicImage, ImageDecoder, ImageFormat, ImageReader, Rgb, RgbImage};

fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}

fn load(input: &Path) -> Result<DynamicImage, String> {
    let mut decoder = ImageReader::open(input)
        .map_err(err)?
        .with_guessed_format()
        .map_err(err)?
        .into_decoder()
        .map_err(|e| format!("Can't read this image: {e}"))?;
    // Phone photos are often stored sideways with an EXIF "rotate me" flag.
    let orientation = decoder.orientation().ok();
    let mut img = DynamicImage::from_decoder(decoder).map_err(|e| format!("Can't read this image: {e}"))?;
    if let Some(o) = orientation {
        img.apply_orientation(o);
    }
    Ok(img)
}

/// JPEG has no transparency: put transparent pixels on white, not black.
fn flatten_on_white(img: &DynamicImage) -> RgbImage {
    let rgba = img.to_rgba8();
    let mut out = RgbImage::new(rgba.width(), rgba.height());
    for (x, y, p) in rgba.enumerate_pixels() {
        let a = p[3] as u32;
        let blend = |c: u8| ((c as u32 * a + 255 * (255 - a)) / 255) as u8;
        out.put_pixel(x, y, Rgb([blend(p[0]), blend(p[1]), blend(p[2])]));
    }
    out
}

fn jpeg_bytes(img: &DynamicImage) -> Result<(Vec<u8>, u32, u32), String> {
    let rgb = flatten_on_white(img);
    let mut buf = Vec::new();
    JpegEncoder::new_with_quality(&mut buf, 92)
        .encode_image(&rgb)
        .map_err(err)?;
    Ok((buf, rgb.width(), rgb.height()))
}

pub fn convert(input: &Path, output: &Path, target: &str) -> Result<(), String> {
    let img = load(input)?;
    match target {
        "jpg" => {
            let (bytes, _, _) = jpeg_bytes(&img)?;
            std::fs::write(output, bytes).map_err(err)
        }
        "pdf" => {
            let (bytes, w, h) = jpeg_bytes(&img)?;
            std::fs::write(output, super::pdf::image_pdf(&bytes, w, h)).map_err(err)
        }
        "ico" => {
            // Icons are at most 256×256.
            let img = if img.width() > 256 || img.height() > 256 {
                img.resize(256, 256, FilterType::Lanczos3)
            } else {
                img
            };
            save(&DynamicImage::ImageRgba8(img.to_rgba8()), output, ImageFormat::Ico)
        }
        "png" => save(&img, output, ImageFormat::Png),
        "webp" => save(&DynamicImage::ImageRgba8(img.to_rgba8()), output, ImageFormat::WebP),
        "gif" => save(&DynamicImage::ImageRgba8(img.to_rgba8()), output, ImageFormat::Gif),
        "bmp" => save(&DynamicImage::ImageRgba8(img.to_rgba8()), output, ImageFormat::Bmp),
        "tiff" => save(&DynamicImage::ImageRgba8(img.to_rgba8()), output, ImageFormat::Tiff),
        _ => Err(format!("Unknown image format {target}")),
    }
}

fn save(img: &DynamicImage, output: &Path, fmt: ImageFormat) -> Result<(), String> {
    let file = File::create(output).map_err(err)?;
    let mut w = BufWriter::new(file);
    let res = img.write_to(&mut w, fmt).map_err(err);
    if res.is_err() {
        drop(w);
        let _ = std::fs::remove_file(output);
    }
    res
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn png_round_trips_through_every_target() {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("pic.png");
        let mut img = image::RgbaImage::new(300, 200);
        for (x, y, p) in img.enumerate_pixels_mut() {
            *p = image::Rgba([x as u8, y as u8, 128, if x < 20 { 0 } else { 255 }]);
        }
        img.save(&src).unwrap();
        for t in ["jpg", "pdf", "webp", "ico", "gif", "bmp", "tiff"] {
            let out = dir.path().join(format!("pic.{t}"));
            convert(&src, &out, t).unwrap_or_else(|e| panic!("{t}: {e}"));
            assert!(std::fs::metadata(&out).unwrap().len() > 100, "{t} too small");
        }
        let pdf = std::fs::read(dir.path().join("pic.pdf")).unwrap();
        assert!(pdf.starts_with(b"%PDF-1.4"));
        assert!(pdf.ends_with(b"%%EOF\n"));
    }
}
