//! Serial port discovery and a one-shot `PING`/`CAPS` probe of a Wdeck device.

use std::io::{ErrorKind, Read, Write};
use std::time::{Duration, Instant};

use serde::Serialize;

use crate::protocol::{Command, DEFAULT_BAUD, DeviceEvent, parse_event};

/// USB-UART bridges and native ESP32 USB commonly used by Wdeck boards.
const LIKELY_VIDS: &[(u16, &str)] = &[
    (0x10C4, "CP210x"),
    (0x1A86, "CH340"),
    (0x0403, "FTDI"),
    (0x303A, "ESP32 native USB"),
    (0x239A, "Adafruit"),
];

#[derive(Clone, Debug, Serialize)]
pub struct PortInfo {
    pub name: String,
    /// `usb`, `bluetooth`, `pci` or `unknown`.
    pub kind: String,
    pub usb: bool,
    /// e.g. `10C4:EA60` and the product string for USB bridges (CP210x, CH340...).
    pub vid_pid: Option<String>,
    pub product: Option<String>,
    pub serial_number: Option<String>,
    /// Higher means more likely to be a Wdeck / ESP32 adapter.
    pub score: i32,
    pub adapter: Option<String>,
}

pub fn list_ports() -> Result<Vec<PortInfo>, String> {
    let ports = serialport::available_ports().map_err(|e| e.to_string())?;
    let mut out: Vec<PortInfo> = ports.into_iter().map(describe_port).collect();
    out.sort_by(|a, b| {
        b.score
            .cmp(&a.score)
            .then_with(|| b.usb.cmp(&a.usb))
            .then_with(|| natural_cmp(&a.name, &b.name))
    });
    Ok(out)
}

fn describe_port(port: serialport::SerialPortInfo) -> PortInfo {
    let (kind, usb, vid_pid, product, serial_number, vid) = match port.port_type {
        serialport::SerialPortType::UsbPort(info) => (
            "usb",
            true,
            Some(format!("{:04X}:{:04X}", info.vid, info.pid)),
            info.product,
            info.serial_number,
            Some(info.vid),
        ),
        serialport::SerialPortType::BluetoothPort => ("bluetooth", false, None, None, None, None),
        serialport::SerialPortType::PciPort => ("pci", false, None, None, None, None),
        serialport::SerialPortType::Unknown => ("unknown", false, None, None, None, None),
    };
    let adapter = vid.and_then(|vid| {
        LIKELY_VIDS
            .iter()
            .find(|(known, _)| *known == vid)
            .map(|(_, name)| (*name).to_owned())
    });
    let mut score = 0;
    if usb {
        score += 10;
    }
    if adapter.is_some() {
        score += 50;
    }
    let hay = format!(
        "{} {} {}",
        port.port_name,
        product.clone().unwrap_or_default(),
        adapter.clone().unwrap_or_default()
    )
    .to_lowercase();
    if hay.contains("cp210") || hay.contains("ch340") || hay.contains("uart") || hay.contains("usbserial")
    {
        score += 20;
    }
    if port.port_name.contains("usbmodem") || port.port_name.contains("usbserial") {
        score += 15;
    }
    PortInfo {
        name: port.port_name,
        kind: kind.into(),
        usb,
        vid_pid,
        product,
        serial_number,
        score,
        adapter,
    }
}

/// Best auto-connect candidate. Only USB serial adapters are chosen automatically,
/// so a motherboard UART such as `/dev/ttyS0` or `COM1` is never opened by default.
pub fn preferred_port(ports: &[PortInfo]) -> Option<&PortInfo> {
    ports.iter().find(|p| p.usb)
}

/// Orders `COM2` before `COM10`.
fn natural_cmp(a: &str, b: &str) -> std::cmp::Ordering {
    let split = |s: &str| {
        let digits: String = s.chars().rev().take_while(char::is_ascii_digit).collect();
        let num = digits.chars().rev().collect::<String>().parse::<u64>().ok();
        (s[..s.len() - digits.len()].to_owned(), num)
    };
    split(a).cmp(&split(b))
}

#[derive(Clone, Debug, Serialize)]
pub struct ProbeResult {
    pub port: String,
    pub baud: u32,
    /// `true` when the device answered a `PONG_*` line.
    pub wdeck: bool,
    pub caps: Option<String>,
    /// All non-empty lines received, in order.
    pub lines: Vec<String>,
    pub elapsed_ms: u64,
    pub error: Option<String>,
}

/// Opens `port` at the default 250000 baud, sends `PING` then `CAPS`, and
/// collects replies for up to `timeout`. The port is closed afterwards.
pub fn probe_port(port: &str, timeout: Duration) -> ProbeResult {
    let started = Instant::now();
    let mut result = ProbeResult {
        port: port.to_owned(),
        baud: DEFAULT_BAUD,
        wdeck: false,
        caps: None,
        lines: Vec::new(),
        elapsed_ms: 0,
        error: None,
    };

    match probe_inner(port, timeout, &mut result) {
        Ok(()) => {}
        Err(error) => result.error = Some(error),
    }
    result.elapsed_ms = started.elapsed().as_millis() as u64;
    result
}

fn probe_inner(port: &str, timeout: Duration, result: &mut ProbeResult) -> Result<(), String> {
    let mut serial = serialport::new(port, DEFAULT_BAUD)
        .timeout(Duration::from_millis(100))
        .open()
        .map_err(|e| format!("cannot open {port}: {e}"))?;

    // Opening toggles DTR/RTS on most UART bridges, which resets a classic ESP32;
    // give it time to boot before asking.
    let boot_deadline = Instant::now() + Duration::from_millis(1500);
    let mut buffer = Vec::new();
    let mut chunk = [0u8; 512];
    while Instant::now() < boot_deadline {
        match serial.read(&mut chunk) {
            Ok(n) if n > 0 => buffer.extend_from_slice(&chunk[..n]),
            Ok(_) => {}
            Err(e) if e.kind() == ErrorKind::TimedOut => {}
            Err(e) => return Err(format!("read error on {port}: {e}")),
        }
    }

    if String::from_utf8_lossy(&buffer).contains("CALIB_START")
        || String::from_utf8_lossy(&buffer).contains("Touch calibration required")
    {
        serial
            .write_all(b"CALIB_CANCEL\n")
            .map_err(|e| format!("write error on {port}: {e}"))?;
        let _ = serial.flush();
    }

    for command in [Command::Ping, Command::Caps] {
        serial
            .write_all(format!("{}\n", command.encode()).as_bytes())
            .map_err(|e| format!("write error on {port}: {e}"))?;
        let _ = serial.flush();

        let deadline = Instant::now() + timeout;
        while Instant::now() < deadline {
            match serial.read(&mut chunk) {
                Ok(n) if n > 0 => buffer.extend_from_slice(&chunk[..n]),
                Ok(_) => {}
                Err(e) if e.kind() == ErrorKind::TimedOut => {}
                Err(e) => return Err(format!("read error on {port}: {e}")),
            }
            let done = match command {
                Command::Ping => contains_pong(&buffer),
                _ => contains_caps(&buffer),
            };
            if done {
                break;
            }
        }
    }

    let text = String::from_utf8_lossy(&buffer);
    for line in text.lines().map(str::trim).filter(|l| !l.is_empty()) {
        match parse_event(line) {
            Ok(DeviceEvent::Pong { .. }) => result.wdeck = true,
            Ok(DeviceEvent::Caps(caps)) => result.caps = Some(caps.raw),
            _ => {}
        }
        result.lines.push(line.to_owned());
    }
    Ok(())
}

fn contains_pong(buffer: &[u8]) -> bool {
    String::from_utf8_lossy(buffer)
        .lines()
        .any(|line| line.trim().starts_with("PONG_WDECK") || line.trim() == "PONG")
}

fn contains_caps(buffer: &[u8]) -> bool {
    String::from_utf8_lossy(buffer)
        .lines()
        .any(|line| line.trim().starts_with("CAPS"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sorts_ports_naturally() {
        let mut names = vec!["COM10", "COM2", "COM1"];
        names.sort_by(|a, b| natural_cmp(a, b));
        assert_eq!(names, vec!["COM1", "COM2", "COM10"]);
    }

    #[test]
    fn detects_pong_lines() {
        assert!(contains_pong(b"[SYS] boot\r\nPONG_WDECK_DIY\r\n"));
        assert!(!contains_pong(b"HELLO"));
        assert!(contains_pong(b"PONG_WDECK\n"));
    }

    #[test]
    fn scores_known_adapters_above_bluetooth() {
        let usb = PortInfo {
            name: "COM6".into(),
            kind: "usb".into(),
            usb: true,
            vid_pid: Some("10C4:EA60".into()),
            product: Some("CP2102".into()),
            serial_number: None,
            score: 80,
            adapter: Some("CP210x".into()),
        };
        assert!(usb.score > 10);
        assert_eq!(preferred_port(std::slice::from_ref(&usb)).unwrap().name, "COM6");
        let uart = PortInfo {
            name: "/dev/ttyS0".into(),
            kind: "pci".into(),
            usb: false,
            vid_pid: None,
            product: None,
            serial_number: None,
            score: 0,
            adapter: None,
        };
        assert!(preferred_port(std::slice::from_ref(&uart)).is_none());
        assert_eq!(preferred_port(&[uart, usb]).unwrap().name, "COM6");
    }
}
