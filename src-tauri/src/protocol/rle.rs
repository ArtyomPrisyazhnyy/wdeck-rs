//! `WDR\x01` run-length encoding used by the stock firmware for 85×85 RGB565 keys.
//!
//! Header (8 bytes): `W`, `D`, `R`, version `1`, width LE, height LE.
//! Each token is a control byte:
//! - `ctrl < 0x80`: literal run of `ctrl + 1` pixels (1..=128), each a little-endian RGB565
//! - `ctrl >= 0x80`: repeat `(ctrl - 0x80) + 2` copies (2..=129) of the following pixel

use super::image_crc32;

pub const MAGIC: [u8; 4] = [b'W', b'D', b'R', 1];
pub const HEADER_LEN: usize = 8;
pub const KEY_W: u16 = 85;
pub const KEY_H: u16 = 85;
pub const RAW_LEN: usize = (KEY_W as usize) * (KEY_H as usize) * 2;

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum RleError {
    #[error("truncated RLE stream")]
    Truncated,
    #[error("RLE header is not WDR\\x01")]
    BadMagic,
    #[error("RLE size {0}x{1} does not match the key")]
    BadSize(u16, u16),
    #[error("decoded pixel count {0} does not match {RAW_LEN} bytes")]
    BadLength(usize),
}

/// Encodes raw little-endian RGB565 (`width * height * 2` bytes) as `WDR\x01`.
pub fn encode_rgb565(raw: &[u8], width: u16, height: u16) -> Result<Vec<u8>, RleError> {
    let expected = width as usize * height as usize * 2;
    if raw.len() != expected || raw.len() % 2 != 0 {
        return Err(RleError::BadLength(raw.len()));
    }
    let pixels: Vec<u16> = raw
        .chunks_exact(2)
        .map(|c| u16::from_le_bytes([c[0], c[1]]))
        .collect();

    let mut out = Vec::with_capacity(HEADER_LEN + raw.len());
    out.extend_from_slice(&MAGIC);
    out.extend_from_slice(&width.to_le_bytes());
    out.extend_from_slice(&height.to_le_bytes());

    let mut i = 0;
    while i < pixels.len() {
        let mut run = 1;
        while i + run < pixels.len() && pixels[i + run] == pixels[i] && run < 129 {
            run += 1;
        }
        if run >= 2 {
            out.push(0x80 | ((run - 2) as u8));
            out.extend_from_slice(&pixels[i].to_le_bytes());
            i += run;
            continue;
        }
        let start = i;
        i += 1;
        while i < pixels.len() && i - start < 128 {
            let mut ahead = 1;
            while i + ahead < pixels.len() && pixels[i + ahead] == pixels[i] && ahead < 129 {
                ahead += 1;
            }
            if ahead >= 3 {
                break;
            }
            i += 1;
        }
        let count = i - start;
        out.push((count - 1) as u8);
        for px in &pixels[start..i] {
            out.extend_from_slice(&px.to_le_bytes());
        }
    }
    Ok(out)
}

/// Decodes a `WDR\x01` blob back to raw little-endian RGB565.
pub fn decode_rgb565(data: &[u8]) -> Result<(u16, u16, Vec<u8>), RleError> {
    if data.len() < HEADER_LEN {
        return Err(RleError::Truncated);
    }
    if data[0..4] != MAGIC {
        return Err(RleError::BadMagic);
    }
    let width = u16::from_le_bytes([data[4], data[5]]);
    let height = u16::from_le_bytes([data[6], data[7]]);
    if width == 0 || height == 0 || width > 320 || height > 320 {
        return Err(RleError::BadSize(width, height));
    }
    let want = width as usize * height as usize;
    let mut pixels = Vec::with_capacity(want);
    let mut i = HEADER_LEN;
    while pixels.len() < want {
        if i >= data.len() {
            return Err(RleError::Truncated);
        }
        let ctrl = data[i];
        i += 1;
        if ctrl < 0x80 {
            let count = ctrl as usize + 1;
            for _ in 0..count {
                if i + 1 >= data.len() {
                    return Err(RleError::Truncated);
                }
                pixels.push(u16::from_le_bytes([data[i], data[i + 1]]));
                i += 2;
            }
        } else {
            let count = (ctrl - 0x80) as usize + 2;
            if i + 1 >= data.len() {
                return Err(RleError::Truncated);
            }
            let value = u16::from_le_bytes([data[i], data[i + 1]]);
            i += 2;
            pixels.extend(std::iter::repeat(value).take(count));
        }
    }
    if pixels.len() != want {
        return Err(RleError::BadLength(pixels.len() * 2));
    }
    let mut raw = Vec::with_capacity(want * 2);
    for px in pixels {
        raw.extend_from_slice(&px.to_le_bytes());
    }
    Ok((width, height, raw))
}

/// Picks RLE when it is strictly smaller than the raw RGB565 payload.
pub fn maybe_compress(raw: &[u8], width: u16, height: u16) -> Vec<u8> {
    match encode_rgb565(raw, width, height) {
        Ok(encoded) if encoded.len() < raw.len() => encoded,
        _ => raw.to_vec(),
    }
}

pub fn payload_crc32(bytes: &[u8]) -> u32 {
    image_crc32(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn solid(color: u16) -> Vec<u8> {
        let mut raw = Vec::with_capacity(RAW_LEN);
        for _ in 0..(KEY_W as usize * KEY_H as usize) {
            raw.extend_from_slice(&color.to_le_bytes());
        }
        raw
    }

    #[test]
    fn roundtrip_solid_and_noise() {
        let raw = solid(0xF800);
        let encoded = encode_rgb565(&raw, KEY_W, KEY_H).unwrap();
        assert!(encoded.starts_with(&MAGIC));
        assert!(encoded.len() < raw.len());
        let (w, h, decoded) = decode_rgb565(&encoded).unwrap();
        assert_eq!((w, h), (KEY_W, KEY_H));
        assert_eq!(decoded, raw);

        let mut noise = Vec::with_capacity(RAW_LEN);
        for i in 0..(KEY_W as usize * KEY_H as usize) {
            noise.extend_from_slice(&(i as u16).to_le_bytes());
        }
        let encoded = encode_rgb565(&noise, KEY_W, KEY_H).unwrap();
        let (_, _, decoded) = decode_rgb565(&encoded).unwrap();
        assert_eq!(decoded, noise);
        assert_eq!(maybe_compress(&noise, KEY_W, KEY_H), noise);
        assert_eq!(decode_rgb565(b"short"), Err(RleError::Truncated));
        assert_eq!(decode_rgb565(b"XXXX\x55\x00\x55\x00"), Err(RleError::BadMagic));
        let mut bad = MAGIC.to_vec();
        bad.extend_from_slice(&0u16.to_le_bytes());
        bad.extend_from_slice(&KEY_H.to_le_bytes());
        assert_eq!(decode_rgb565(&bad), Err(RleError::BadSize(0, KEY_H)));
    }

    #[test]
    fn crc32_matches_zlib_poly() {
        // zlib.crc32(b"123456789") == 0xCBF43926
        assert_eq!(payload_crc32(b"123456789"), 0xCBF4_3926);
    }
}
