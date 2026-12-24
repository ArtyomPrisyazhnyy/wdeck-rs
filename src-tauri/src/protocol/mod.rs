//! Wdeck USB Serial protocol, version 2.
#![allow(dead_code)] // skeleton: wired up to the transport/UI in later steps
//!
//! Transport is a plain serial port (UART bridge on classic ESP32, USB CDC on
//! S2/S3) — not USB HID. Host -> device commands are newline-terminated text
//! lines; device -> host events are newline-terminated text lines too.
//! Image uploads switch to a binary, stop-and-wait transfer after `IMG_BIN`.

use std::fmt;

/// Baud rate the firmware starts with (and falls back to after sleep).
pub const DEFAULT_BAUD: u32 = 250_000;
/// Baud rates accepted by the `BAUD:<rate>` command.
pub const SUPPORTED_BAUDS: [u32; 6] = [115_200, 250_000, 500_000, 921_600, 1_000_000, 2_000_000];
/// The firmware sleeps and resets the baud rate after 10 s without host traffic,
/// so the host must send something (e.g. `PING`) more often than that.
pub const KEEPALIVE_SECS: u64 = 5;
/// Keys in the 5x3 grid, ids 0..=14.
pub const KEY_COUNT: usize = 15;
/// Default image upload block size announced by `ACK_IMG_BIN_OPEN`.
pub const DEFAULT_UPLOAD_BLOCK: usize = 16_384;

/// Lists serial ports that could be a Wdeck device (USB ports only).
pub fn candidate_ports() -> serialport::Result<Vec<String>> {
    Ok(serialport::available_ports()?
        .into_iter()
        .filter(|port| matches!(port.port_type, serialport::SerialPortType::UsbPort(_)))
        .map(|port| port.port_name)
        .collect())
}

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
}

/// 24-bit color as used by the `RRGGBB` fields.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Rgb(pub u8, pub u8, pub u8);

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
        }
    }
}

/// Device -> host event.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DeviceEvent {
    /// `PONG_WDECK_DIY`.
    Pong,
    /// `TOUCH:<id>` — finger pressed a key.
    Touch(u8),
    /// `HOLD:<id>` — key held (first after 400 ms, then every 120 ms).
    Hold(u8),
    /// `REL:<id>` — key released; the official app triggers actions here.
    Rel(u8),
    /// `REQ_IMG:<id>,<img_id>` — image missing from LittleFS, host must upload it.
    ReqImg { key: u8, img_id: String },
    /// `CAPS ...` capability line, kept raw until the fields are modeled.
    Caps(String),
    /// `ACK_IMG_BIN_OPEN:<block>`.
    AckImgBinOpen { block: usize },
    /// `ACK_BIN:<total>`.
    AckBin { total: usize },
    /// `ACK_IMG_BIN_DONE`.
    AckImgBinDone,
    /// `ERR_IMG_BIN:<reason>`.
    ErrImgBin(String),
    /// Firmware log line (`[SYS]`, `[OK ]`, `[WRN]`, `[ERR]`, `DEBUG`).
    Log(String),
    /// Anything else.
    Unknown(String),
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum ParseError {
    #[error("invalid key id in {0:?}")]
    KeyId(String),
    #[error("malformed event {0:?}")]
    Malformed(String),
}

/// Parses one line received from the device (without the line ending).
pub fn parse_event(line: &str) -> Result<DeviceEvent, ParseError> {
    let line = line.trim_end_matches(['\r', '\n']);

    if line == "PONG_WDECK_DIY" {
        return Ok(DeviceEvent::Pong);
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
        return Ok(DeviceEvent::Caps(line.to_owned()));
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
    if ["[SYS]", "[OK ]", "[WRN]", "[ERR]", "DEBUG"]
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodes_commands() {
        assert_eq!(Command::Ping.encode(), "PING");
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
        assert_eq!(parse_event("PONG_WDECK_DIY\r\n"), Ok(DeviceEvent::Pong));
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
        assert!(parse_event("TOUCH:15").is_err());
    }
}
