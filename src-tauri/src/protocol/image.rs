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
            let a = a as u16;
            (
                ((r as u16 * a) / 255) as u8,
                ((g as u16 * a) / 255) as u8,
                ((b as u16 * a) / 255) as u8,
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

/// Encodes a still image as RGB565 or RLE, whichever is smaller.
pub fn encode_still(bytes: &[u8]) -> Result<EncodedImage, ImageError> {
    let img = image::load_from_memory(bytes).map_err(|e| ImageError::Decode(e.to_string()))?;
    let square = fit_square(img, KEY_W as u32);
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

/// Procedural key art used when the user has not uploaded a picture: a filled
/// rounded square in `color` with a short caption, so the deck is never blank.
pub fn encode_generated(color: &str, title: &str) -> EncodedImage {
    let (r, g, b) = parse_hex_color(color).unwrap_or((0x7f, 0xa3, 0xbb));
    let mut img = RgbaImage::from_pixel(KEY_W as u32, KEY_H as u32, Rgba([8, 8, 8, 255]));
    fill_round_rect(&mut img, 2, 2, KEY_W as u32 - 4, KEY_H as u32 - 4, 12, Rgba([r, g, b, 255]));
    if !title.is_empty() {
        draw_caption(&mut img, title);
    }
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

fn fill_round_rect(img: &mut RgbaImage, x: u32, y: u32, w: u32, h: u32, r: u32, color: Rgba<u8>) {
    for py in y..y + h {
        for px in x..x + w {
            let dx = if px < x + r {
                x + r - px
            } else if px >= x + w - r {
                px - (x + w - r - 1)
            } else {
                0
            };
            let dy = if py < y + r {
                y + r - py
            } else if py >= y + h - r {
                py - (y + h - r - 1)
            } else {
                0
            };
            if dx == 0 || dy == 0 || dx * dx + dy * dy <= r * r {
                img.put_pixel(px, py, color);
            }
        }
    }
}

/// Tiny 5×7 caps font so generated keys stay readable on the 85 px cell.
fn draw_caption(img: &mut RgbaImage, title: &str) {
    let lines: Vec<&str> = title.split('|').take(2).collect();
    let scale = 2u32;
    let line_h = 7 * scale + 2;
    let total_h = line_h * lines.len() as u32;
    let mut y = KEY_H as u32 - 10 - total_h;
    for line in lines {
        let text: String = line.chars().take(8).collect::<String>().to_uppercase();
        let width = text.len() as u32 * 6 * scale;
        let mut x = KEY_W as u32 / 2 - width / 2;
        for ch in text.chars() {
            draw_glyph(img, ch, x, y, scale, Rgba([255, 255, 255, 255]));
            x += 6 * scale;
        }
        y += line_h;
    }
}

fn draw_glyph(img: &mut RgbaImage, ch: char, x: u32, y: u32, scale: u32, color: Rgba<u8>) {
    let glyph = glyph5x7(ch);
    for (row, bits) in glyph.iter().enumerate() {
        for col in 0..5 {
            if bits & (1 << (4 - col)) != 0 {
                for dy in 0..scale {
                    for dx in 0..scale {
                        let px = x + col * scale + dx;
                        let py = y + row as u32 * scale + dy;
                        if px < img.width() && py < img.height() {
                            img.put_pixel(px, py, color);
                        }
                    }
                }
            }
        }
    }
}

fn glyph5x7(ch: char) -> [u8; 7] {
    match ch {
        'A' => [0x0E, 0x11, 0x11, 0x1F, 0x11, 0x11, 0x11],
        'B' => [0x1E, 0x11, 0x11, 0x1E, 0x11, 0x11, 0x1E],
        'C' => [0x0E, 0x11, 0x10, 0x10, 0x10, 0x11, 0x0E],
        'D' => [0x1E, 0x11, 0x11, 0x11, 0x11, 0x11, 0x1E],
        'E' => [0x1F, 0x10, 0x10, 0x1E, 0x10, 0x10, 0x1F],
        'F' => [0x1F, 0x10, 0x10, 0x1E, 0x10, 0x10, 0x10],
        'G' => [0x0E, 0x11, 0x10, 0x17, 0x11, 0x11, 0x0E],
        'H' => [0x11, 0x11, 0x11, 0x1F, 0x11, 0x11, 0x11],
        'I' => [0x0E, 0x04, 0x04, 0x04, 0x04, 0x04, 0x0E],
        'J' => [0x01, 0x01, 0x01, 0x01, 0x11, 0x11, 0x0E],
        'K' => [0x11, 0x12, 0x14, 0x18, 0x14, 0x12, 0x11],
        'L' => [0x10, 0x10, 0x10, 0x10, 0x10, 0x10, 0x1F],
        'M' => [0x11, 0x1B, 0x15, 0x15, 0x11, 0x11, 0x11],
        'N' => [0x11, 0x19, 0x15, 0x13, 0x11, 0x11, 0x11],
        'O' => [0x0E, 0x11, 0x11, 0x11, 0x11, 0x11, 0x0E],
        'P' => [0x1E, 0x11, 0x11, 0x1E, 0x10, 0x10, 0x10],
        'Q' => [0x0E, 0x11, 0x11, 0x11, 0x15, 0x12, 0x0D],
        'R' => [0x1E, 0x11, 0x11, 0x1E, 0x14, 0x12, 0x11],
        'S' => [0x0F, 0x10, 0x10, 0x0E, 0x01, 0x01, 0x1E],
        'T' => [0x1F, 0x04, 0x04, 0x04, 0x04, 0x04, 0x04],
        'U' => [0x11, 0x11, 0x11, 0x11, 0x11, 0x11, 0x0E],
        'V' => [0x11, 0x11, 0x11, 0x11, 0x11, 0x0A, 0x04],
        'W' => [0x11, 0x11, 0x11, 0x15, 0x15, 0x1B, 0x11],
        'X' => [0x11, 0x11, 0x0A, 0x04, 0x0A, 0x11, 0x11],
        'Y' => [0x11, 0x11, 0x0A, 0x04, 0x04, 0x04, 0x04],
        'Z' => [0x1F, 0x01, 0x02, 0x04, 0x08, 0x10, 0x1F],
        '0' => [0x0E, 0x11, 0x13, 0x15, 0x19, 0x11, 0x0E],
        '1' => [0x04, 0x0C, 0x04, 0x04, 0x04, 0x04, 0x0E],
        '2' => [0x0E, 0x11, 0x01, 0x06, 0x08, 0x10, 0x1F],
        '3' => [0x1E, 0x01, 0x01, 0x0E, 0x01, 0x01, 0x1E],
        '4' => [0x02, 0x06, 0x0A, 0x12, 0x1F, 0x02, 0x02],
        '5' => [0x1F, 0x10, 0x1E, 0x01, 0x01, 0x11, 0x0E],
        '6' => [0x0E, 0x10, 0x10, 0x1E, 0x11, 0x11, 0x0E],
        '7' => [0x1F, 0x01, 0x02, 0x04, 0x08, 0x08, 0x08],
        '8' => [0x0E, 0x11, 0x11, 0x0E, 0x11, 0x11, 0x0E],
        '9' => [0x0E, 0x11, 0x11, 0x0F, 0x01, 0x01, 0x0E],
        '+' => [0x00, 0x04, 0x04, 0x1F, 0x04, 0x04, 0x00],
        '-' => [0x00, 0x00, 0x00, 0x1F, 0x00, 0x00, 0x00],
        _ => [0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00],
    }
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
        let encoded = encode_generated("#f59e0b", "VOL+");
        assert!(encoded.bytes.len() < RAW_LEN);
        assert!(encoded.img_id.len() <= 24);
    }

    #[test]
    fn rgb565_primary_red() {
        assert_eq!(rgb565_le(255, 0, 0), 0xF800);
    }
}
