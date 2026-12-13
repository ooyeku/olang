//! `image` for olang: open, resize, crop and save PNG and JPEG images.
//!
//! A Rust extension on olang-ext's public API, and the worked example of
//! one (docs/extensions.md). An `Image` is RGBA, 8 bits a channel, held
//! in Rust: olang code sees its size as fields (`img.width`) and its
//! operations as methods (`img.resize(64, 64)`). Every operation returns
//! a new image; none changes the one it was given.

use image::imageops::FilterType;
use image::{ImageFormat, RgbaImage};
use olang_ext::prelude::*;
use std::io::Cursor;

/// An image, RGBA 8 bits a channel.
#[olang_ext::object(name = "Image")]
pub struct Image {
    pub pixels: RgbaImage,
}

impl Image {
    fn new(pixels: RgbaImage) -> Image {
        Image { pixels }
    }
}

impl ExtObject for Image {
    fn type_name(&self) -> &'static str {
        Self::NAME
    }
    fn display(&self) -> String {
        format!("Image({}x{})", self.pixels.width(), self.pixels.height())
    }
    /// Two images are equal when they have the same size and pixels.
    fn equals(&self, other: &dyn ExtObject) -> bool {
        other.downcast_ref::<Image>().is_some_and(|o| {
            o.pixels.dimensions() == self.pixels.dimensions()
                && o.pixels.as_raw() == self.pixels.as_raw()
        })
    }
    fn field(&self, name: &str) -> Option<ExtValue> {
        match name {
            "width" => Some(ExtValue::Int(self.pixels.width() as i64)),
            "height" => Some(ExtValue::Int(self.pixels.height() as i64)),
            _ => None,
        }
    }
    fn fields(&self) -> &'static [&'static str] {
        &["width", "height"]
    }
}

/// The largest side an image may have: 2^16 pixels.
const MAX_SIDE: i64 = 1 << 16;

fn side(name: &str, v: i64) -> Result<u32, Raise> {
    if !(1..=MAX_SIDE).contains(&v) {
        return Err(Raise::new(format!(
            "{name} must be 1 to {MAX_SIDE}, got {v}"
        )));
    }
    Ok(v as u32)
}

fn format_of(name: &str) -> Result<ImageFormat, Raise> {
    match name.to_ascii_lowercase().as_str() {
        "png" => Ok(ImageFormat::Png),
        "jpeg" | "jpg" => Ok(ImageFormat::Jpeg),
        other => Err(Raise::new(format!(
            "format must be \"png\" or \"jpeg\", got \"{other}\""
        ))),
    }
}

fn format_of_path(path: &str) -> Result<ImageFormat, Raise> {
    let ext = std::path::Path::new(path)
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("");
    format_of(ext).map_err(|_| {
        Raise::new(format!(
            "cannot tell the format of {path}: name it .png, .jpg or .jpeg, or pass format"
        ))
    })
}

fn encode_to(img: &Image, format: ImageFormat, quality: Option<i64>) -> Result<Vec<u8>, Raise> {
    let mut out = Cursor::new(Vec::new());
    match format {
        ImageFormat::Jpeg => {
            let q = quality.unwrap_or(85);
            if !(1..=100).contains(&q) {
                return Err(Raise::new(format!("quality must be 1 to 100, got {q}")));
            }
            // JPEG has no alpha: drawn over black
            let rgb = image::DynamicImage::ImageRgba8(img.pixels.clone()).to_rgb8();
            image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, q as u8)
                .encode_image(&rgb)
                .map_err(|e| Raise::new(e.to_string()))?;
        }
        _ => {
            if quality.is_some() {
                return Err(Raise::new("quality is for JPEG; PNG is lossless"));
            }
            img.pixels
                .write_to(&mut out, ImageFormat::Png)
                .map_err(|e| Raise::new(e.to_string()))?;
        }
    }
    Ok(out.into_inner())
}

#[olang_ext::module(
    name = "image",
    types = [Image],
    doc = "Open, resize, crop and save PNG and JPEG images."
)]
mod image_module {
    use super::*;

    /// The image in a PNG or JPEG file.
    #[func(caps = ["fs.read"])]
    pub fn open(path: &str) -> Result<Image, String> {
        let img = image::open(path).map_err(|e| format!("{path}: {e}"))?;
        Ok(Image::new(img.to_rgba8()))
    }

    /// The image PNG or JPEG bytes hold.
    pub fn decode(data: Bytes) -> Result<Image, String> {
        let img = image::load_from_memory(&data.0).map_err(|e| e.to_string())?;
        Ok(Image::new(img.to_rgba8()))
    }

    /// A new image of one colour: `[r, g, b, a]`, 0 to 255 each
    /// (transparent black when left out).
    pub fn new(width: i64, height: i64, rgba: Option<Vec<i64>>) -> Result<Image, Raise> {
        let (w, h) = (side("width", width)?, side("height", height)?);
        let c = rgba.unwrap_or_else(|| vec![0, 0, 0, 0]);
        if c.len() != 4 || c.iter().any(|v| !(0..=255).contains(v)) {
            return Err(Raise::new("rgba must be [r, g, b, a], each 0 to 255"));
        }
        let px = image::Rgba([c[0] as u8, c[1] as u8, c[2] as u8, c[3] as u8]);
        Ok(Image::new(RgbaImage::from_pixel(w, h, px)))
    }

    /// The image scaled to exactly `width` by `height` pixels.
    pub fn resize(img: &Image, width: i64, height: i64) -> Result<Image, Raise> {
        let (w, h) = (side("width", width)?, side("height", height)?);
        Ok(Image::new(image::imageops::resize(
            &img.pixels,
            w,
            h,
            FilterType::Triangle,
        )))
    }

    /// The image scaled to fit within `width` by `height`, keeping its
    /// shape; never larger than it was.
    pub fn thumbnail(img: &Image, width: i64, height: i64) -> Result<Image, Raise> {
        let (w, h) = (side("width", width)?, side("height", height)?);
        let (iw, ih) = img.pixels.dimensions();
        let scale = (w as f64 / iw as f64).min(h as f64 / ih as f64).min(1.0);
        let nw = ((iw as f64 * scale).round() as u32).max(1);
        let nh = ((ih as f64 * scale).round() as u32).max(1);
        Ok(Image::new(image::imageops::resize(
            &img.pixels,
            nw,
            nh,
            FilterType::Triangle,
        )))
    }

    /// The `width` by `height` part whose top left is `x`, `y`.
    pub fn crop(img: &Image, x: i64, y: i64, width: i64, height: i64) -> Result<Image, Raise> {
        let (w, h) = (side("width", width)?, side("height", height)?);
        let (iw, ih) = img.pixels.dimensions();
        if x < 0 || y < 0 || x + w as i64 > iw as i64 || y + h as i64 > ih as i64 {
            return Err(Raise::new(format!(
                "{w}x{h} at ({x}, {y}) is outside the {iw}x{ih} image"
            )));
        }
        Ok(Image::new(
            image::imageops::crop_imm(&img.pixels, x as u32, y as u32, w, h).to_image(),
        ))
    }

    /// The image turned a quarter, a half or three quarters clockwise:
    /// `degrees` is 90, 180 or 270.
    pub fn rotate(img: &Image, degrees: i64) -> Result<Image, Raise> {
        Ok(Image::new(match degrees.rem_euclid(360) {
            0 => img.pixels.clone(),
            90 => image::imageops::rotate90(&img.pixels),
            180 => image::imageops::rotate180(&img.pixels),
            270 => image::imageops::rotate270(&img.pixels),
            _ => {
                return Err(Raise::new(format!(
                    "degrees must be 90, 180 or 270, got {degrees}"
                )));
            }
        }))
    }

    /// The image mirrored left to right.
    pub fn flip(img: &Image) -> Image {
        Image::new(image::imageops::flip_horizontal(&img.pixels))
    }

    /// The image in shades of grey (alpha kept).
    pub fn grayscale(img: &Image) -> Image {
        let mut out = img.pixels.clone();
        for p in out.pixels_mut() {
            let [r, g, b, a] = p.0;
            let l = (0.299 * r as f64 + 0.587 * g as f64 + 0.114 * b as f64).round() as u8;
            p.0 = [l, l, l, a];
        }
        Image::new(out)
    }

    /// The pixel at `x`, `y`: `[r, g, b, a]`.
    pub fn pixel(img: &Image, x: i64, y: i64) -> Result<Vec<i64>, Raise> {
        let (iw, ih) = img.pixels.dimensions();
        if x < 0 || y < 0 || x >= iw as i64 || y >= ih as i64 {
            return Err(Raise::new(format!(
                "({x}, {y}) is outside the {iw}x{ih} image"
            )));
        }
        Ok(img
            .pixels
            .get_pixel(x as u32, y as u32)
            .0
            .iter()
            .map(|&c| c as i64)
            .collect())
    }

    /// The image as PNG or JPEG bytes (`quality` 1 to 100 for JPEG, 85
    /// when left out).
    pub fn encode(img: &Image, format: &str, quality: Option<i64>) -> Result<Bytes, Raise> {
        Ok(Bytes(encode_to(img, format_of(format)?, quality)?))
    }

    /// The image written to `path`, as its extension says (.png, .jpg,
    /// .jpeg). A large image takes a while; the call ends if the program
    /// is asked to stop before it writes.
    #[func(caps = ["fs"])]
    pub fn save(
        cx: &Ctx,
        img: &Image,
        path: &str,
        quality: Option<i64>,
    ) -> Result<Result<(), String>, Raise> {
        let bytes = encode_to(img, format_of_path(path)?, quality)?;
        if cx.should_stop() {
            return Err(Raise::stopped());
        }
        Ok(std::fs::write(path, bytes).map_err(|e| format!("{path}: {e}")))
    }
}

/// This module, as a project's olang installs it.
pub fn module() -> Module {
    image_module::module()
}
