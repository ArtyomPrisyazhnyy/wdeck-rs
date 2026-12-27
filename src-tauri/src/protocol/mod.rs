//! Wdeck USB Serial protocol, version 2.
//!
//! Transport is a plain serial port (UART bridge on classic ESP32, USB CDC on
//! S2/S3) — not USB HID. Host -> device commands are newline-terminated text
//! lines; device -> host events are newline-terminated text lines too.
//! Image uploads switch to a binary, stop-and-wait transfer after `IMG_BIN`.

pub mod image;
pub mod rle;

use std::collections::BTreeMap;
use std::fmt;

/// Baud rate the firmware starts with (and falls back to after sleep).
pub const DEFAULT_BAUD: u32 = 250_000;
/// Baud rates accepted by the `BAUD:<rate>` command.
pub const SUPPORTED_BAUDS: [u32; 6] = [115_200, 250_000, 500_000, 921_600, 1_000_000, 2_000_000];
/// The firmware sleeps and resets the baud rate after 10 s without host traffic,
/// so the host must send something (e.g. `PING`) more often than that.
pub const KEEPALIVE_SECS: u64 = 5;
/// After `BAUD:<rate>` the host must reopen and `PING` within this window.
pub const BAUD_CONFIRM_SECS: u64 = 3;
/// Keys in the 5x3 grid, ids 0..=14.
pub const KEY_COUNT: usize = 15;
/// Default image upload block size announced by `ACK_IMG_BIN_OPEN`.
pub const DEFAULT_UPLOAD_BLOCK: usize = 16_384;
/// Firmware line buffer (`MAX_SERIAL_BUF`).
pub const MAX_LINE: usize = 4096;
/// Image ids accepted by `IMG_BIN` (`id.length() > 24` is rejected).
pub const MAX_IMG_ID: usize = 24;
/// Longest `IMG_BIN` payload (`MAX_UPLOAD`).
pub const MAX_UPLOAD: usize = 512 * 1024;

/// Host -> device command.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Command {
    /// `PING` -> `PONG_WDECK_DIY`.
    Ping,
    /// `CAPS` -> capability line.
    Caps,
    /// `BRIGHT:<0-255>`.
    Bright(u8),
    /// `CLR`.
    Clr,
    /// `BTN:<id>,<RRGGBB>,<text>`.
    Btn { id: u8, color: Rgb, text: String },
    /// `BTN_IMG:<id>,<RRGGBB>,<img_id>,<text>`.
    BtnImg {
        id: u8,
        color: Rgb,
        img_id: String,
        text: String,
    },
    /// `BTN_GIF:<id>,<RRGGBB>,<img_id>,<text>`.
    BtnGif {
        id: u8,
        color: Rgb,
        img_id: String,
        text: String,
    },
    /// `ALT:<button command>` — alternate state of a toggle key.
    Alt(Box<Command>),
    /// `LVL:<id>,<0..100 | -1>,<muted 0|1>`; `level = None` hides the bar.
    Lvl {
        id: u8,
        level: Option<u8>,
        muted: bool,
    },
    /// `IMG_BIN:<img_id>,<size>,<crc32hex>`, followed by the raw bytes.
    ImgBin {
        img_id: String,
        size: u32,
        crc32: u32,
    },
    /// `BAUD:<rate>`.
    Baud(u32),
    /// `ECHO:<text>` — firmware replies with the same line.
    Echo(String),
    /// `CALIB` starts the on-device touch guide.
    Calib,
    /// `CALIB_CANCEL` leaves the guide (needed on a headless ESP32).
    CalibCancel,
    /// `RESET`.
    Reset,
    /// `TEST`.
    Test,
    /// `HW_INFO`.
    HwInfo,
    /// `GRIDOFF:<dx>,<dy>`.
    GridOff { dx: i16, dy: i16 },
    /// `KEEP_BEGIN:<count>`.
    KeepBegin(usize),
    /// `KEEP:<id>,<id>,...`.
    Keep(Vec<String>),
    /// `KEEP_END`.
    KeepEnd,
    /// Escape hatch for the serial console.
    Raw(String),
}

/// 24-bit color as used by the `RRGGBB` fields.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Rgb(pub u8, pub u8, pub u8);

impl Rgb {
    pub fn from_hex(value: &str) -> Self {
        image::parse_hex_color(value)
            .map(|(r, g, b)| Rgb(r, g, b))
            .unwrap_or(Rgb(0x7f, 0xa3, 0xbb))
    }
}

impl fmt::Display for Rgb {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:02X}{:02X}{:02X}", self.0, self.1, self.2)
    }
}

impl Command {
    /// Serializes the command as a protocol line without the trailing `\n`.
    pub fn encode(&self) -> String {
        match self {
            Command::Ping => "PING".into(),
            Command::Caps => "CAPS".into(),
            Command::Bright(value) => format!("BRIGHT:{value}"),
            Command::Clr => "CLR".into(),
            Command::Btn { id, color, text } => format!("BTN:{id},{color},{text}"),
            Command::BtnImg {
                id,
                color,
                img_id,
                text,
            } => {
                format!("BTN_IMG:{id},{color},{img_id},{text}")
            }
            Command::BtnGif {
                id,
                color,
                img_id,
                text,
            } => {
                format!("BTN_GIF:{id},{color},{img_id},{text}")
            }
            Command::Alt(inner) => format!("ALT:{}", inner.encode()),
            Command::Lvl { id, level, muted } => {
                let level = level.map_or(-1, i16::from);
                format!("LVL:{id},{level},{}", u8::from(*muted))
            }
            Command::ImgBin {
                img_id,
                size,
                crc32,
            } => {
                format!("IMG_BIN:{img_id},{size},{crc32:08x}")
            }
            Command::Baud(rate) => format!("BAUD:{rate}"),
            Command::Echo(text) => format!("ECHO:{text}"),
            Command::Calib => "CALIB".into(),
            Command::CalibCancel => "CALIB_CANCEL".into(),
            Command::Reset => "RESET".into(),
            Command::Test => "TEST".into(),
            Command::HwInfo => "HW_INFO".into(),
            Command::GridOff { dx, dy } => format!("GRIDOFF:{dx},{dy}"),
            Command::KeepBegin(count) => format!("KEEP_BEGIN:{count}"),
            Command::Keep(ids) => format!("KEEP:{}", ids.join(",")),
            Command::KeepEnd => "KEEP_END".into(),
            Command::Raw(line) => line.clone(),
        }
    }

    pub fn line(&self) -> Result<String, ProtocolError> {
        let encoded = self.encode();
        if encoded.len() + 1 > MAX_LINE {
            return Err(ProtocolError::LineTooLong(encoded.len()));
        }
        Ok(encoded)
    }
}

/// Device -> host event.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DeviceEvent {
    /// `PONG_WDECK_DIY` / `PONG_WDECK` / `PONG_WDECK_L` / `PONG_WDECK_MINI`.
    Pong { model: String },
    /// `TOUCH:<id>` — finger pressed a key.
    Touch(u8),
    /// `HOLD:<id>` — key held (first after 400 ms, then every 120 ms).
    Hold(u8),
    /// `REL:<id>` — key released; the official app triggers actions here.
    Rel(u8),
    /// `REQ_IMG:<id>,<img_id>` — image missing from LittleFS, host must upload it.
    ReqImg { key: u8, img_id: String },
    /// `CAPS ...` capability line.
    Caps(Caps),
    /// `ACK_IMG_BIN_OPEN:<block>`.
    AckImgBinOpen { block: usize },
    /// `ACK_BIN:<total>`.
    AckBin { total: usize },
    /// `ACK_IMG_BIN_DONE`.
    AckImgBinDone,
    /// `ERR_IMG_BIN:<reason>`.
    ErrImgBin(String),
    /// `ACK_BAUD` or `ACK_BAUD:native`.
    AckBaud { native: bool },
    /// `ERR_BAUD`.
    ErrBaud,
    /// `CALIB_START`.
    CalibStart,
    /// `CALIB_DONE`.
    CalibDone,
    /// `CALIB_CANCELLED`.
    CalibCancelled,
    /// `LINK_ERR:<n>,<baud>`.
    LinkErr { count: u16, baud: u32 },
    /// `ACK_KEEP_BEGIN` / `ACK_KEEP:<removed>,<freed>` / `ERR_KEEP:<reason>`.
    Keep(String),
    /// Firmware log line (`[SYS]`, `[OK ]`, `[WRN]`, `[ERR]`, `DEBUG`).
    Log(String),
    /// Anything else.
    Unknown(String),
}

impl DeviceEvent {
    pub fn is_pong(&self) -> bool {
        matches!(self, DeviceEvent::Pong { .. })
    }
}

/// Parsed `CAPS:k=v;k=v` line.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Caps {
    pub raw: String,
    pub fields: BTreeMap<String, String>,
}

impl Caps {
    pub fn parse(line: &str) -> Self {
        let rest = line.strip_prefix("CAPS:").unwrap_or(line);
        let mut fields = BTreeMap::new();
        for part in rest.split(';') {
            if let Some((k, v)) = part.split_once('=') {
                fields.insert(k.trim().to_owned(), v.trim().to_owned());
            } else if !part.is_empty() {
                fields.insert(part.trim().to_owned(), "1".into());
            }
        }
        Self {
            raw: line.to_owned(),
            fields,
        }
    }

    pub fn get(&self, key: &str) -> Option<&str> {
        self.fields.get(key).map(String::as_str)
    }

    pub fn btn_size(&self) -> u16 {
        self.get("btn")
            .and_then(|v| v.parse().ok())
            .unwrap_or(rle::KEY_W)
    }

    pub fn chunk(&self) -> usize {
        self.get("chunk")
            .and_then(|v| v.parse().ok())
            .unwrap_or(DEFAULT_UPLOAD_BLOCK)
    }

    pub fn native_usb(&self) -> bool {
        self.get("usb") == Some("native")
    }

    pub fn rle(&self) -> bool {
        self.get("rle") == Some("1")
    }
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum ParseError {
    #[error("invalid key id in {0:?}")]
    KeyId(String),
    #[error("malformed event {0:?}")]
    Malformed(String),
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum ProtocolError {
    #[error("serial line is {0} bytes; firmware accepts at most {MAX_LINE}")]
    LineTooLong(usize),
}

/// Parses one line received from the device (without the line ending).
pub fn parse_event(line: &str) -> Result<DeviceEvent, ParseError> {
    let line = line.trim_end_matches(['\r', '\n']).trim();

    if let Some(model) = line.strip_prefix("PONG_") {
        return Ok(DeviceEvent::Pong {
            model: model.to_owned(),
        });
    }
    if line == "PONG" {
        return Ok(DeviceEvent::Pong {
            model: "WDECK".into(),
        });
    }
    if let Some(rest) = line.strip_prefix("TOUCH:") {
        return Ok(DeviceEvent::Touch(parse_key(rest, line)?));
    }
    if let Some(rest) = line.strip_prefix("HOLD:") {
        return Ok(DeviceEvent::Hold(parse_key(rest, line)?));
    }
    if let Some(rest) = line.strip_prefix("REL:") {
        return Ok(DeviceEvent::Rel(parse_key(rest, line)?));
    }
    if let Some(rest) = line.strip_prefix("REQ_IMG:") {
        let (key, img_id) = rest
            .split_once(',')
            .ok_or_else(|| ParseError::Malformed(line.to_owned()))?;
        return Ok(DeviceEvent::ReqImg {
            key: parse_key(key, line)?,
            img_id: img_id.to_owned(),
        });
    }
    if line.starts_with("CAPS") {
        return Ok(DeviceEvent::Caps(Caps::parse(line)));
    }
    if let Some(rest) = line.strip_prefix("ACK_IMG_BIN_OPEN:") {
        let block = rest
            .trim()
            .parse()
            .map_err(|_| ParseError::Malformed(line.to_owned()))?;
        return Ok(DeviceEvent::AckImgBinOpen { block });
    }
    if let Some(rest) = line.strip_prefix("ACK_BIN:") {
        let total = rest
            .trim()
            .parse()
            .map_err(|_| ParseError::Malformed(line.to_owned()))?;
        return Ok(DeviceEvent::AckBin { total });
    }
    if line == "ACK_IMG_BIN_DONE" {
        return Ok(DeviceEvent::AckImgBinDone);
    }
    if let Some(rest) = line.strip_prefix("ERR_IMG_BIN:") {
        return Ok(DeviceEvent::ErrImgBin(rest.to_owned()));
    }
    if line == "ACK_BAUD" {
        return Ok(DeviceEvent::AckBaud { native: false });
    }
    if line == "ACK_BAUD:native" {
        return Ok(DeviceEvent::AckBaud { native: true });
    }
    if line == "ERR_BAUD" {
        return Ok(DeviceEvent::ErrBaud);
    }
    if line == "CALIB_START" {
        return Ok(DeviceEvent::CalibStart);
    }
    if line == "CALIB_DONE" {
        return Ok(DeviceEvent::CalibDone);
    }
    if line == "CALIB_CANCELLED" {
        return Ok(DeviceEvent::CalibCancelled);
    }
    if let Some(rest) = line.strip_prefix("LINK_ERR:") {
        let (count, baud) = rest
            .split_once(',')
            .ok_or_else(|| ParseError::Malformed(line.to_owned()))?;
        return Ok(DeviceEvent::LinkErr {
            count: count
                .trim()
                .parse()
                .map_err(|_| ParseError::Malformed(line.to_owned()))?,
            baud: baud
                .trim()
                .parse()
                .map_err(|_| ParseError::Malformed(line.to_owned()))?,
        });
    }
    if line.starts_with("ACK_KEEP") || line.starts_with("ERR_KEEP") {
        return Ok(DeviceEvent::Keep(line.to_owned()));
    }
    if ["[SYS]", "[OK ]", "[WRN]", "[WARN]", "[ERR]", "DEBUG"]
        .iter()
        .any(|prefix| line.starts_with(prefix))
    {
        return Ok(DeviceEvent::Log(line.to_owned()));
    }
    Ok(DeviceEvent::Unknown(line.to_owned()))
}

fn parse_key(value: &str, line: &str) -> Result<u8, ParseError> {
    value
        .trim()
        .parse::<u8>()
        .ok()
        .filter(|id| usize::from(*id) < KEY_COUNT)
        .ok_or_else(|| ParseError::KeyId(line.to_owned()))
}

/// Standard CRC-32 (poly 0xEDB88320) used by `IMG_BIN`.
pub fn image_crc32(bytes: &[u8]) -> u32 {
    crc32fast::hash(bytes)
}

/// Incremental line splitter that keeps leftover bytes between reads.
#[derive(Default)]
pub struct LineBuf {
    buf: Vec<u8>,
}

impl LineBuf {
    pub fn push(&mut self, bytes: &[u8]) -> Vec<String> {
        self.buf.extend_from_slice(bytes);
        let mut lines = Vec::new();
        while let Some(pos) = self.buf.iter().position(|b| *b == b'\n') {
            let mut line: Vec<u8> = self.buf.drain(..=pos).collect();
            if line.last() == Some(&b'\n') {
                line.pop();
            }
            if line.last() == Some(&b'\r') {
                line.pop();
            }
            if !line.is_empty() {
                lines.push(String::from_utf8_lossy(&line).into_owned());
            }
        }
        if self.buf.len() > MAX_LINE {
            self.buf.clear();
        }
        lines
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodes_commands() {
        assert_eq!(Command::Ping.encode(), "PING");
        assert_eq!(Command::CalibCancel.encode(), "CALIB_CANCEL");
        assert_eq!(Command::Baud(921_600).encode(), "BAUD:921600");
        assert_eq!(
            Command::Btn {
                id: 3,
                color: Rgb(0x1a, 0x2b, 0x3c),
                text: "Hi".into()
            }
            .encode(),
            "BTN:3,1A2B3C,Hi"
        );
        assert_eq!(
            Command::Lvl {
                id: 1,
                level: None,
                muted: true
            }
            .encode(),
            "LVL:1,-1,1"
        );
        assert_eq!(
            Command::ImgBin {
                img_id: "icon".into(),
                size: 10,
                crc32: 0xabcd
            }
            .encode(),
            "IMG_BIN:icon,10,0000abcd"
        );
    }

    #[test]
    fn parses_events() {
        assert_eq!(
            parse_event("PONG_WDECK_DIY\r\n"),
            Ok(DeviceEvent::Pong {
                model: "WDECK_DIY".into()
            })
        );
        assert_eq!(parse_event("TOUCH:4"), Ok(DeviceEvent::Touch(4)));
        assert_eq!(parse_event("HOLD:14"), Ok(DeviceEvent::Hold(14)));
        assert_eq!(parse_event("REL:0"), Ok(DeviceEvent::Rel(0)));
        assert_eq!(
            parse_event("REQ_IMG:2,logo_1"),
            Ok(DeviceEvent::ReqImg {
                key: 2,
                img_id: "logo_1".into()
            })
        );
        assert_eq!(parse_event("CALIB_START"), Ok(DeviceEvent::CalibStart));
        assert_eq!(
            parse_event("ACK_BAUD:native"),
            Ok(DeviceEvent::AckBaud { native: true })
        );
        assert!(parse_event("TOUCH:15").is_err());
        let caps = match parse_event(
            "CAPS:proto=2;id=AABBCCDDEEFF;model=diy;usb=uart;btn=85;chunk=16384;rle=1",
        )
        .unwrap()
        {
            DeviceEvent::Caps(c) => c,
            other => panic!("{other:?}"),
        };
        assert_eq!(caps.get("id"), Some("AABBCCDDEEFF"));
        assert_eq!(caps.btn_size(), 85);
        assert!(caps.rle());
        assert!(!caps.native_usb());
    }

    #[test]
    fn splits_crlf_lines() {
        let mut buf = LineBuf::default();
        let lines = buf.push(b"PONG_WDECK_DIY\r\nCAPS:proto=2\nTOUCH");
        assert_eq!(lines, vec!["PONG_WDECK_DIY", "CAPS:proto=2"]);
        let lines = buf.push(b":1\n");
        assert_eq!(lines, vec!["TOUCH:1"]);
    }
}
