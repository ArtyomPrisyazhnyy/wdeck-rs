//! Convert PNG/JPEG/GIF (and generated key art) into the formats the firmware draws:
//! 85×85 RGB565 little-endian, `WDR\x01` RLE, or a GIF that fits inside the 3 px inset.

use std::io::Cursor;
use std::path::Path;

use image::imageops::FilterType;
use image::{DynamicImage, GenericImageView, ImageFormat, Rgba, RgbaImage};
use sha2::{Digest, Sha256};

use super::rle::{self, KEY_H, KEY_W, RAW_LEN};

/// Firmware `GIF_INSET`: animated frames must fit inside the 3 px border.
pub const GIF_MAX: u32 = (KEY_W as u32) - 6;

#[derive(Clone, Debug)]
pub struct EncodedImage {
    pub img_id: String,
    pub bytes: Vec<u8>,
    pub crc32: u32,
    pub gif: bool,
}

#[derive(Debug, thiserror::Error)]
pub enum ImageError {
    #[error("cannot read image: {0}")]
    Io(#[from] std::io::Error),
    #[error("cannot decode image: {0}")]
    Decode(String),
}

/// Stable LittleFS name: 16 hex chars of SHA-256, plus `.gif` when needed (≤ 24).
pub fn image_id_for(bytes: &[u8], gif: bool) -> String {
    let digest = Sha256::digest(bytes);
    let mut id = hex_prefix(&digest, 16);
    if gif {
        id.push_str(".gif");
    }
    id
}

fn hex_prefix(bytes: &[u8], n: usize) -> String {
    bytes.iter().take(n.div_ceil(2)).fold(String::new(), |mut s, b| {
        use std::fmt::Write;
        let _ = write!(s, "{b:02x}");
        s
    })[..n]
        .to_owned()
}

pub fn rgb565_le(r: u8, g: u8, b: u8) -> u16 {
    let r5 = (r as u16) >> 3;
    let g6 = (g as u16) >> 2;
    let b5 = (b as u16) >> 3;
    (r5 << 11) | (g6 << 5) | b5
}

pub fn rgba_to_rgb565_le(img: &RgbaImage) -> Vec<u8> {
    let mut out = Vec::with_capacity(img.width() as usize * img.height() as usize * 2);
    for pixel in img.pixels() {
        let [r, g, b, a] = pixel.0;
        let (r, g, b) = if a == 0 {
            (8, 8, 8)
        } else if a < 255 {
            // Composite leftover coverage over the firmware cell fill so AA edges stay crisp.
            let a = a as u16;
            let inv = 255 - a;
            (
                ((r as u16 * a + 8 * inv) / 255) as u8,
                ((g as u16 * a + 8 * inv) / 255) as u8,
                ((b as u16 * a + 8 * inv) / 255) as u8,
            )
        } else {
            (r, g, b)
        };
        out.extend_from_slice(&rgb565_le(r, g, b).to_le_bytes());
    }
    out
}

fn fit_square(img: DynamicImage, size: u32) -> RgbaImage {
    let (w, h) = img.dimensions();
    let scale = (size as f32 / w as f32).min(size as f32 / h as f32);
    let nw = ((w as f32 * scale).round() as u32).max(1);
    let nh = ((h as f32 * scale).round() as u32).max(1);
    let resized = img.resize_exact(nw, nh, FilterType::Triangle).to_rgba8();
    let mut canvas = RgbaImage::from_pixel(size, size, Rgba([8, 8, 8, 255]));
    let ox = (size - nw) / 2;
    let oy = (size - nh) / 2;
    image::imageops::overlay(&mut canvas, &resized, ox as i64, oy as i64);
    canvas
}

fn fill_square(img: DynamicImage, size: u32) -> RgbaImage {
    let (w, h) = img.dimensions();
    let scale = (size as f32 / w as f32).max(size as f32 / h as f32);
    let nw = ((w as f32 * scale).round() as u32).max(1);
    let nh = ((h as f32 * scale).round() as u32).max(1);
    let resized = img.resize_exact(nw, nh, FilterType::Triangle);
    let x = nw.saturating_sub(size) / 2;
    let y = nh.saturating_sub(size) / 2;
    let cropped = resized
        .crop_imm(x, y, size.min(nw).max(1), size.min(nh).max(1))
        .to_rgba8();
    if cropped.width() == size && cropped.height() == size {
        cropped
    } else {
        let mut canvas = RgbaImage::from_pixel(size, size, Rgba([8, 8, 8, 255]));
        image::imageops::overlay(&mut canvas, &cropped, 0, 0);
        canvas
    }
}

/// Encodes a still image as RGB565 or RLE, whichever is smaller.
pub fn encode_still(bytes: &[u8]) -> Result<EncodedImage, ImageError> {
    encode_still_with(bytes, false)
}

/// Album art fills the 85×85 key instead of letterboxing.
pub fn encode_artwork(bytes: &[u8]) -> Result<EncodedImage, ImageError> {
    encode_still_with(bytes, true)
}

fn encode_still_with(bytes: &[u8], fill: bool) -> Result<EncodedImage, ImageError> {
    let img = image::load_from_memory(bytes).map_err(|e| ImageError::Decode(e.to_string()))?;
    let square = if fill {
        fill_square(img, KEY_W as u32)
    } else {
        fit_square(img, KEY_W as u32)
    };
    let raw = rgba_to_rgb565_le(&square);
    debug_assert_eq!(raw.len(), RAW_LEN);
    let payload = rle::maybe_compress(&raw, KEY_W, KEY_H);
    let payload = if payload.starts_with(&rle::MAGIC) {
        match rle::decode_rgb565(&payload) {
            Ok((w, h, decoded)) if w == KEY_W && h == KEY_H && decoded == raw => payload,
            _ => raw,
        }
    } else {
        payload
    };
    Ok(finish(payload, false))
}

/// Re-encodes a GIF so every frame fits in `GIF_MAX` and the file stays a GIF.
pub fn encode_gif(bytes: &[u8]) -> Result<EncodedImage, ImageError> {
    let decoder = image::codecs::gif::GifDecoder::new(Cursor::new(bytes))
        .map_err(|e| ImageError::Decode(e.to_string()))?;
    use image::AnimationDecoder;
    let frames = decoder
        .into_frames()
        .collect_frames()
        .map_err(|e| ImageError::Decode(e.to_string()))?;
    if frames.is_empty() {
        return encode_still(bytes);
    }

    let mut out = Vec::new();
    {
        let mut encoder = image::codecs::gif::GifEncoder::new(&mut out);
        encoder
            .set_repeat(image::codecs::gif::Repeat::Infinite)
            .map_err(|e| ImageError::Decode(e.to_string()))?;
        for frame in frames {
            let delay = frame.delay();
            let buffer = frame.into_buffer();
            let fitted = fit_square(DynamicImage::ImageRgba8(buffer), GIF_MAX);
            let gif_frame = image::Frame::from_parts(fitted, 0, 0, delay);
            encoder
                .encode_frame(gif_frame)
                .map_err(|e| ImageError::Decode(e.to_string()))?;
        }
    }
    Ok(finish(out, true))
}

pub fn encode_path(path: &Path) -> Result<EncodedImage, ImageError> {
    let bytes = std::fs::read(path)?;
    encode_bytes(&bytes, path)
}

pub fn encode_bytes(bytes: &[u8], hint: &Path) -> Result<EncodedImage, ImageError> {
    let gif = hint
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.eq_ignore_ascii_case("gif"))
        .unwrap_or(false)
        || image::guess_format(bytes).ok() == Some(ImageFormat::Gif);
    if gif {
        encode_gif(bytes)
    } else {
        encode_still(bytes)
    }
}

/// Built-in key art used when the user has not uploaded a picture.
///
/// The firmware draws the 3 px colour frame and the caption on top of `BTN_IMG`,
/// so this bitmap is only the dark tile plus the same SVG glyph the UI shows.
/// `color` is kept for call-site compatibility; the frame colour travels in the
/// `BTN_IMG` command, not in these pixels.
pub fn encode_generated(kind: &str, color: &str, title: &str) -> EncodedImage {
    let _ = color;
    let img = raster_key_tile(kind, title);
    let raw = rgba_to_rgb565_le(&img);
    let payload = rle::maybe_compress(&raw, KEY_W, KEY_H);
    let payload = if payload.starts_with(&rle::MAGIC) {
        match rle::decode_rgb565(&payload) {
            Ok((w, h, decoded)) if w == KEY_W && h == KEY_H && decoded == raw => payload,
            _ => raw,
        }
    } else {
        payload
    };
    finish(payload, false)
}

/// When the firmware CAPS line says `rle=0`, expand a `WDR` payload back to raw RGB565.
pub fn prefer_raw(encoded: EncodedImage) -> EncodedImage {
    if encoded.gif || !encoded.bytes.starts_with(&rle::MAGIC) {
        return encoded;
    }
    match rle::decode_rgb565(&encoded.bytes) {
        Ok((_, _, raw)) => finish(raw, false),
        Err(_) => encoded,
    }
}

fn finish(bytes: Vec<u8>, gif: bool) -> EncodedImage {
    let img_id = image_id_for(&bytes, gif);
    debug_assert!(img_id.len() <= super::MAX_IMG_ID, "{img_id}");
    let crc32 = rle::payload_crc32(&bytes);
    EncodedImage {
        img_id,
        bytes,
        crc32,
        gif,
    }
}

pub fn parse_hex_color(value: &str) -> Option<(u8, u8, u8)> {
    let hex = value.trim().trim_start_matches('#');
    if hex.len() != 6 {
        return None;
    }
    let n = u32::from_str_radix(hex, 16).ok()?;
    Some((((n >> 16) & 0xff) as u8, ((n >> 8) & 0xff) as u8, (n & 0xff) as u8))
}

fn icon_svg(kind: &str) -> &'static str {
    match kind {
        "folder" => include_str!("../../../ui/icons/folder.svg"),
        "back" => include_str!("../../../ui/icons/back.svg"),
        "multi" => include_str!("../../../ui/icons/multi.svg"),
        "hotkey" => include_str!("../../../ui/icons/keyboard.svg"),
        "open" => include_str!("../../../ui/icons/rocket.svg"),
        "url" => include_str!("../../../ui/icons/globe.svg"),
        "sys_vol_up" | "app_vol_up" => include_str!("../../../ui/icons/volup.svg"),
        "sys_vol_down" | "app_vol_down" => include_str!("../../../ui/icons/voldown.svg"),
        "sys_mute" | "app_vol_mute" | "obs_mute" => include_str!("../../../ui/icons/mute.svg"),
        "sys_sleep" => include_str!("../../../ui/icons/moon.svg"),
        "sys_shutdown" => include_str!("../../../ui/icons/power.svg"),
        "sys_audio_switch" => include_str!("../../../ui/icons/speaker.svg"),
        "toggle" => include_str!("../../../ui/icons/toggle.svg"),
        "obs_scene" => include_str!("../../../ui/icons/film.svg"),
        "obs_record" => include_str!("../../../ui/icons/record.svg"),
        "obs_stream" => include_str!("../../../ui/icons/stream.svg"),
        "ha_toggle" => include_str!("../../../ui/icons/bulb.svg"),
        "ha_state" => include_str!("../../../ui/icons/eye.svg"),
        "ha_temp_up" => include_str!("../../../ui/icons/tempup.svg"),
        "ha_temp_down" => include_str!("../../../ui/icons/tempdown.svg"),
        "sys_discord_mute" => include_str!("../../../ui/icons/mic.svg"),
        "sys_discord_deaf" => include_str!("../../../ui/icons/headphones.svg"),
        "sys_discord_voice" => include_str!("../../../ui/icons/chat.svg"),
        "sys_discord_leave" => include_str!("../../../ui/icons/phoneoff.svg"),
        "spot_prev" => include_str!("../../../ui/icons/prev.svg"),
        "spot_play" => include_str!("../../../ui/icons/play.svg"),
        "spot_next" => include_str!("../../../ui/icons/next.svg"),
        "app_vol_status" => include_str!("../../../ui/icons/appvol.svg"),
        "script" | "plugin" => include_str!("../../../ui/icons/script.svg"),
        other if other.starts_with("plugin:") || other.starts_with("script:") => {
            include_str!("../../../ui/icons/script.svg")
        }
        _ => include_str!("../../../ui/icons/keyboard.svg"),
    }
}

/// Same 48 px glyph the deck keys show, painted on the firmware's `#080808` tile.
const GLYPH_PX: f32 = 48.0;
/// Firmware caption band starts near row 56 on titled `BTN_IMG` keys.
const TITLED_GLYPH_Y: f32 = 6.0;

fn raster_key_tile(kind: &str, title: &str) -> RgbaImage {
    let w = KEY_W as u32;
    let h = KEY_H as u32;
    let fallback = || RgbaImage::from_pixel(w, h, Rgba([8, 8, 8, 255]));
    let svg = icon_svg(kind);
    let opt = resvg::usvg::Options::default();
    let Ok(tree) = resvg::usvg::Tree::from_str(svg, &opt) else {
        return fallback();
    };
    // 3× supersample, then Lanczos down to 85 so the TFT keeps the UI's anti-aliased edges.
    const SS: u32 = 3;
    let hi_w = w * SS;
    let hi_h = h * SS;
    let Some(mut pixmap) = resvg::tiny_skia::Pixmap::new(hi_w, hi_h) else {
        return fallback();
    };
    pixmap.fill(resvg::tiny_skia::Color::from_rgba8(8, 8, 8, 255));
    let src_w = tree.size().width().max(1.0);
    let src_h = tree.size().height().max(1.0);
    let glyph = GLYPH_PX * SS as f32;
    let scale = (glyph / src_w).min(glyph / src_h);
    let drawn_w = src_w * scale;
    let drawn_h = src_h * scale;
    let ox = (hi_w as f32 - drawn_w) / 2.0;
    let oy = if title.trim().is_empty() {
        (hi_h as f32 - drawn_h) / 2.0
    } else {
        TITLED_GLYPH_Y * SS as f32
    };
    let transform = resvg::tiny_skia::Transform::from_row(scale, 0.0, 0.0, scale, ox, oy);
    resvg::render(&tree, transform, &mut pixmap.as_mut());

    let mut straight = RgbaImage::new(hi_w, hi_h);
    for y in 0..hi_h {
        for x in 0..hi_w {
            let Some(px) = pixmap.pixel(x, y) else {
                continue;
            };
            let c = px.demultiply();
            straight.put_pixel(x, y, Rgba([c.red(), c.green(), c.blue(), c.alpha()]));
        }
    }
    image::imageops::resize(&straight, w, h, FilterType::Lanczos3)
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{ImageBuffer, Rgba};

    fn png_bytes() -> Vec<u8> {
        let img: ImageBuffer<Rgba<u8>, Vec<u8>> =
            ImageBuffer::from_pixel(32, 16, Rgba([255, 0, 0, 255]));
        let mut buf = Vec::new();
        DynamicImage::ImageRgba8(img)
            .write_to(&mut Cursor::new(&mut buf), ImageFormat::Png)
            .unwrap();
        buf
    }

    #[test]
    fn still_image_is_raw_or_rle_and_crc_matches() {
        let encoded = encode_still(&png_bytes()).unwrap();
        assert!(!encoded.gif);
        assert!(encoded.img_id.len() <= 24);
        assert_eq!(encoded.crc32, crate::protocol::image_crc32(&encoded.bytes));
        if encoded.bytes.starts_with(&rle::MAGIC) {
            let (w, h, raw) = rle::decode_rgb565(&encoded.bytes).unwrap();
            assert_eq!((w, h, raw.len()), (KEY_W, KEY_H, RAW_LEN));
        } else {
            assert_eq!(encoded.bytes.len(), RAW_LEN);
        }
    }

    #[test]
    fn generated_icon_compresses() {
        let encoded = encode_generated("sys_vol_down", "#f59e0b", "VOL+");
        assert!(encoded.bytes.len() < RAW_LEN);
        assert!(encoded.img_id.len() <= 24);
    }

    #[test]
    fn rgb565_primary_red() {
        assert_eq!(rgb565_le(255, 0, 0), 0xF800);
    }

    #[test]
    fn generated_key_draws_action_glyph() {
        let encoded = encode_generated("folder", "#1e1e24", "FOLDER");
        let raw = if encoded.bytes.starts_with(&rle::MAGIC) {
            rle::decode_rgb565(&encoded.bytes).unwrap().2
        } else {
            encoded.bytes.clone()
        };
        assert_eq!(raw.len(), RAW_LEN);
        let mut yellow = 0usize;
        let mut swapped_blue = 0usize;
        for px in raw.chunks_exact(2) {
            // Firmware reads little-endian: lo | (hi << 8), then TFT_eSPI swaps on push.
            let v = u16::from_le_bytes([px[0], px[1]]);
            let r = ((v >> 11) & 0x1f) << 3;
            let g = ((v >> 5) & 0x3f) << 2;
            let b = (v & 0x1f) << 3;
            if r > 180 && g > 140 && b < 120 {
                yellow += 1;
            }
            if b > 180 && r < 80 {
                swapped_blue += 1;
            }
        }
        assert!(yellow > 40, "folder glyph should paint yellow pixels, got {yellow}");
        assert!(
            swapped_blue < yellow,
            "RGB565 channels look swapped: blue={swapped_blue} yellow={yellow}"
        );
        // Corners stay the dark tile; the firmware paints the colour frame itself.
        let corner = u16::from_le_bytes([raw[0], raw[1]]);
        assert_eq!(corner, rgb565_le(8, 8, 8));
        // Titled keys keep the firmware caption band (rows ~56–84) free of the glyph.
        let mut band_ink = 0usize;
        for y in 62..85 {
            for x in 0..85 {
                let i = (y * 85 + x) * 2;
                let v = u16::from_le_bytes([raw[i], raw[i + 1]]);
                if v != rgb565_le(8, 8, 8) {
                    band_ink += 1;
                }
            }
        }
        assert!(band_ink < 8, "caption band should stay the dark tile, ink={band_ink}");
    }

    #[test]
    fn rgb565_red_is_little_endian_bytes() {
        let bytes = rgb565_le(255, 0, 0).to_le_bytes();
        assert_eq!(bytes, [0x00, 0xF8]);
    }

    #[test]
    fn artwork_fills_the_key_tile() {
        let img: ImageBuffer<Rgba<u8>, Vec<u8>> =
            ImageBuffer::from_pixel(40, 20, Rgba([20, 180, 40, 255]));
        let mut buf = Vec::new();
        DynamicImage::ImageRgba8(img)
            .write_to(&mut Cursor::new(&mut buf), ImageFormat::Png)
            .unwrap();
        let encoded = encode_artwork(&buf).unwrap();
        let raw = if encoded.bytes.starts_with(&rle::MAGIC) {
            rle::decode_rgb565(&encoded.bytes).unwrap().2
        } else {
            encoded.bytes.clone()
        };
        let corner = u16::from_le_bytes([raw[0], raw[1]]);
        assert_ne!(corner, rgb565_le(8, 8, 8), "album art should crop to fill the key");
    }
}
