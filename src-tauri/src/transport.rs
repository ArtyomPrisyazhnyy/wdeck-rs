//! Live Serial v2 session: open, handshake, keepalive, `IMG_BIN`, reconnect.
//! The same state machine talks to USB Serial or a Wi-Fi TCP socket.

use std::collections::HashSet;
use std::io::{ErrorKind, Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use serde::Serialize;

use crate::protocol::{
    self, Caps, Command, DEFAULT_BAUD, DeviceEvent, LineBuf, MAX_UPLOAD, SUPPORTED_BAUDS,
};

const BOOT_WAIT: Duration = Duration::from_millis(1800);
const HANDSHAKE_WAIT: Duration = Duration::from_millis(2500);
const READ_TIMEOUT: Duration = Duration::from_millis(40);
const UPLOAD_WAIT: Duration = Duration::from_millis(2500);

#[derive(Clone, Debug, Serialize)]
pub struct DeviceStatus {
    pub connected: bool,
    pub port: Option<String>,
    pub baud: u32,
    pub caps: Option<String>,
    pub device_id: Option<String>,
    pub model: Option<String>,
    pub calibrating: bool,
    pub last_error: Option<String>,
    pub brightness: u8,
    /// `usb` or `wifi`.
    pub transport: String,
}

impl Default for DeviceStatus {
    fn default() -> Self {
        Self {
            connected: false,
            port: None,
            baud: DEFAULT_BAUD,
            caps: None,
            device_id: None,
            model: None,
            calibrating: false,
            last_error: None,
            brightness: 255,
            transport: "usb".into(),
        }
    }
}

#[derive(Debug)]
pub enum HostToDevice {
    Connect {
        port: String,
        baud: u32,
        cancel_calib: bool,
    },
    ConnectTcp {
        host: String,
        port: u16,
        cancel_calib: bool,
    },
    Disconnect,
    Command(Command),
    /// Send a line and wait for the next matching reply (used by Wi-Fi provisioning).
    Query {
        line: String,
        timeout_ms: u64,
        reply: Sender<Result<String, String>>,
    },
    Upload {
        img_id: String,
        bytes: Vec<u8>,
        crc32: u32,
    },
    SetBrightness(u8),
    Shutdown,
}

#[derive(Clone, Debug)]
pub enum DeviceToHost {
    Status(DeviceStatus),
    Event(DeviceEvent),
    Log(String),
    Uploaded { img_id: String },
    UploadFailed { img_id: String, reason: String },
}

pub struct DeviceHandle {
    tx: Sender<HostToDevice>,
    join: Option<JoinHandle<()>>,
}

impl DeviceHandle {
    pub fn spawn(events: Sender<DeviceToHost>) -> Self {
        let (tx, rx) = mpsc::channel();
        let join = thread::Builder::new()
            .name("wdeck-serial".into())
            .spawn(move || worker(rx, events))
            .expect("serial worker");
        Self {
            tx,
            join: Some(join),
        }
    }

    pub fn send(&self, msg: HostToDevice) -> Result<(), String> {
        self.tx.send(msg).map_err(|e| e.to_string())
    }
}

impl Drop for DeviceHandle {
    fn drop(&mut self) {
        let _ = self.tx.send(HostToDevice::Shutdown);
        if let Some(join) = self.join.take() {
            let _ = join.join();
        }
    }
}

enum Link {
    Serial(Box<dyn serialport::SerialPort>),
    Tcp(TcpStream),
}

impl Link {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        match self {
            Link::Serial(port) => port.read(buf),
            Link::Tcp(stream) => stream.read(buf),
        }
    }

    fn write_all(&mut self, buf: &[u8]) -> std::io::Result<()> {
        match self {
            Link::Serial(port) => port.write_all(buf),
            Link::Tcp(stream) => stream.write_all(buf),
        }
    }

    fn flush(&mut self) -> std::io::Result<()> {
        match self {
            Link::Serial(port) => port.flush(),
            Link::Tcp(stream) => stream.flush(),
        }
    }

    fn set_baud_rate(&mut self, baud: u32) -> Result<(), String> {
        match self {
            Link::Serial(port) => port
                .set_baud_rate(baud)
                .map_err(|e| format!("cannot switch host baud to {baud}: {e}")),
            Link::Tcp(_) => Ok(()),
        }
    }

    fn is_tcp(&self) -> bool {
        matches!(self, Link::Tcp(_))
    }
}

struct Session {
    port_name: String,
    port: Link,
    baud: u32,
    lines: LineBuf,
    caps: Option<Caps>,
    model: Option<String>,
    calibrating: bool,
    uploaded: HashSet<String>,
    last_tx: Instant,
    brightness: u8,
    transport: String,
}

fn worker(rx: Receiver<HostToDevice>, events: Sender<DeviceToHost>) {
    let mut session: Option<Session> = None;
    let mut status = DeviceStatus::default();

    loop {
        let timeout = if session.is_some() {
            Duration::from_millis(20)
        } else {
            Duration::from_millis(200)
        };
        match rx.recv_timeout(timeout) {
            Ok(HostToDevice::Shutdown) => break,
            Ok(HostToDevice::Disconnect) => {
                session = None;
                status = DeviceStatus::default();
                let _ = events.send(DeviceToHost::Status(status.clone()));
                let _ = events.send(DeviceToHost::Log("Disconnected".into()));
            }
            Ok(HostToDevice::Connect {
                port,
                baud,
                cancel_calib,
            }) => {
                session = None;
                match connect(&port, baud, cancel_calib, &events) {
                    Ok(s) => {
                        status = status_of(&s, None);
                        let _ = events.send(DeviceToHost::Status(status.clone()));
                        session = Some(s);
                    }
                    Err(error) => {
                        status = DeviceStatus {
                            last_error: Some(error.clone()),
                            port: Some(port),
                            transport: "usb".into(),
                            ..DeviceStatus::default()
                        };
                        let _ = events.send(DeviceToHost::Status(status.clone()));
                        let _ = events.send(DeviceToHost::Log(error));
                    }
                }
            }
            Ok(HostToDevice::ConnectTcp {
                host,
                port,
                cancel_calib,
            }) => {
                session = None;
                let label = format!("{host}:{port}");
                match connect_tcp(&host, port, cancel_calib, &events) {
                    Ok(s) => {
                        status = status_of(&s, None);
                        let _ = events.send(DeviceToHost::Status(status.clone()));
                        session = Some(s);
                    }
                    Err(error) => {
                        status = DeviceStatus {
                            last_error: Some(error.clone()),
                            port: Some(label),
                            transport: "wifi".into(),
                            ..DeviceStatus::default()
                        };
                        let _ = events.send(DeviceToHost::Status(status.clone()));
                        let _ = events.send(DeviceToHost::Log(error));
                    }
                }
            }
            Ok(HostToDevice::Query {
                line,
                timeout_ms,
                reply,
            }) => {
                let result = if let Some(s) = session.as_mut() {
                    query_line(s, &line, Duration::from_millis(timeout_ms), &events)
                } else {
                    Err("device is not connected".into())
                };
                let _ = reply.send(result);
            }
            Ok(HostToDevice::Command(cmd)) => {
                if let Some(s) = session.as_mut() {
                    if let Err(error) = write_command(s, &cmd) {
                        fail_session(&mut session, &mut status, &events, error);
                    }
                }
            }
            Ok(HostToDevice::SetBrightness(value)) => {
                if let Some(s) = session.as_mut() {
                    s.brightness = value;
                    if let Err(error) = write_command(s, &Command::Bright(value)) {
                        fail_session(&mut session, &mut status, &events, error);
                    } else {
                        status.brightness = value;
                        let _ = events.send(DeviceToHost::Status(status.clone()));
                    }
                }
            }
            Ok(HostToDevice::Upload {
                img_id,
                bytes,
                crc32,
            }) => {
                if let Some(s) = session.as_mut() {
                    match upload_image(s, &img_id, &bytes, crc32, &events) {
                        Ok(()) => {
                            s.uploaded.insert(img_id.clone());
                            let _ = events.send(DeviceToHost::Uploaded { img_id });
                        }
                        Err(reason) => {
                            let _ = events.send(DeviceToHost::UploadFailed {
                                img_id,
                                reason: reason.clone(),
                            });
                            let _ = events.send(DeviceToHost::Log(format!("IMG_BIN failed: {reason}")));
                        }
                    }
                }
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break,
        }

        if let Some(s) = session.as_mut() {
            match pump_reads(s, &events) {
                Ok(()) => {
                    if s.last_tx.elapsed() >= Duration::from_secs(protocol::KEEPALIVE_SECS) {
                        if let Err(error) = write_command(s, &Command::Ping) {
                            fail_session(&mut session, &mut status, &events, error);
                            continue;
                        }
                    }
                    let next = status_of(s, None);
                    if next.calibrating != status.calibrating || next.connected != status.connected {
                        status = next;
                        let _ = events.send(DeviceToHost::Status(status.clone()));
                    }
                }
                Err(error) => fail_session(&mut session, &mut status, &events, error),
            }
        }
    }
}

fn fail_session(
    session: &mut Option<Session>,
    status: &mut DeviceStatus,
    events: &Sender<DeviceToHost>,
    error: String,
) {
    *session = None;
    status.connected = false;
    status.last_error = Some(error.clone());
    let _ = events.send(DeviceToHost::Status(status.clone()));
    let _ = events.send(DeviceToHost::Log(error));
}

fn status_of(session: &Session, error: Option<String>) -> DeviceStatus {
    DeviceStatus {
        connected: true,
        port: Some(session.port_name.clone()),
        baud: session.baud,
        caps: session.caps.as_ref().map(|c| c.raw.clone()),
        device_id: session.caps.as_ref().and_then(|c| c.get("id").map(str::to_owned)),
        model: session.model.clone(),
        calibrating: session.calibrating,
        last_error: error,
        brightness: session.brightness,
        transport: session.transport.clone(),
    }
}

fn open_port(name: &str, baud: u32) -> Result<Box<dyn serialport::SerialPort>, String> {
    serialport::new(name, baud)
        .timeout(READ_TIMEOUT)
        .open()
        .map_err(|e| format!("cannot open {name}: {e}"))
}

fn connect(
    port_name: &str,
    preferred_baud: u32,
    cancel_calib: bool,
    events: &Sender<DeviceToHost>,
) -> Result<Session, String> {
    let _ = events.send(DeviceToHost::Log(format!(
        "Opening {port_name} at {DEFAULT_BAUD} baud"
    )));
    let port = open_port(port_name, DEFAULT_BAUD)?;
    // Opening toggles DTR/RTS on most UART bridges and resets a classic ESP32.
    let mut link = Link::Serial(port);
    let boot_until = Instant::now() + BOOT_WAIT;
    let mut lines = LineBuf::default();
    let mut collected = Vec::new();
    while Instant::now() < boot_until {
        collected.extend(read_lines(&mut link, &mut lines)?);
    }
    for line in &collected {
        emit_line(line, events);
    }

    let mut session = Session {
        port_name: port_name.to_owned(),
        port: link,
        baud: DEFAULT_BAUD,
        lines,
        caps: None,
        model: None,
        calibrating: collected.iter().any(|l| l.contains("CALIB_START")
            || l.contains("Touch calibration required")),
        uploaded: HashSet::new(),
        last_tx: Instant::now(),
        brightness: 255,
        transport: "usb".into(),
    };

    write_command(&mut session, &Command::Ping)?;
    wait_for(&mut session, events, HANDSHAKE_WAIT, |s, ev| {
        if matches!(ev, DeviceEvent::CalibStart) {
            s.calibrating = true;
        }
        ev.is_pong()
    })?;

    if session.model.is_none() {
        return Err(format!(
            "{port_name} did not answer PONG; close other serial monitors and retry"
        ));
    }

    if session.calibrating && cancel_calib {
        let _ = events.send(DeviceToHost::Log(
            "Touch calibration is running; sending CALIB_CANCEL so a headless ESP32 can be used"
                .into(),
        ));
        write_command(&mut session, &Command::CalibCancel)?;
        let _ = wait_for(&mut session, events, Duration::from_millis(1500), |s, ev| {
            if matches!(ev, DeviceEvent::CalibCancelled) {
                s.calibrating = false;
                true
            } else {
                false
            }
        });
        session.calibrating = false;
        write_command(&mut session, &Command::Ping)?;
        let _ = wait_for(&mut session, events, HANDSHAKE_WAIT, |_, ev| ev.is_pong());
    }

    write_command(&mut session, &Command::Caps)?;
    let _ = wait_for(&mut session, events, HANDSHAKE_WAIT, |_, ev| {
        matches!(ev, DeviceEvent::Caps(_))
    });

    let native = session.caps.as_ref().map(Caps::native_usb).unwrap_or(false);
    if let Some(caps) = session.caps.as_ref() {
        let _ = events.send(DeviceToHost::Log(format!(
            "CAPS btn={} rle={} chunk={} usb={}",
            caps.btn_size(),
            if caps.rle() { 1 } else { 0 },
            caps.chunk(),
            if native { "native" } else { "uart" }
        )));
    }
    if !session.port.is_tcp()
        && !native
        && preferred_baud != DEFAULT_BAUD
        && SUPPORTED_BAUDS.contains(&preferred_baud)
    {
        upgrade_baud(&mut session, preferred_baud, events)?;
    }

    let brightness = session.brightness;
    write_command(&mut session, &Command::Bright(brightness))?;
    let _ = events.send(DeviceToHost::Log(format!(
        "Connected to {} at {} baud",
        session.port_name, session.baud
    )));
    Ok(session)
}

fn connect_tcp(
    host: &str,
    port: u16,
    cancel_calib: bool,
    events: &Sender<DeviceToHost>,
) -> Result<Session, String> {
    let label = format!("{host}:{port}");
    let _ = events.send(DeviceToHost::Log(format!("Opening TCP {label}")));
    let addr = (host, port)
        .to_socket_addrs()
        .map_err(|e| format!("cannot resolve {label}: {e}"))?
        .next()
        .ok_or_else(|| format!("cannot resolve {label}"))?;
    let stream = TcpStream::connect_timeout(&addr, Duration::from_secs(4))
        .map_err(|e| format!("cannot connect {label}: {e}"))?;
    stream
        .set_nodelay(true)
        .map_err(|e| format!("cannot set TCP_NODELAY on {label}: {e}"))?;
    stream
        .set_read_timeout(Some(READ_TIMEOUT))
        .map_err(|e| format!("cannot set TCP timeout on {label}: {e}"))?;
    stream
        .set_write_timeout(Some(Duration::from_secs(3)))
        .map_err(|e| format!("cannot set TCP write timeout on {label}: {e}"))?;

    let mut session = Session {
        port_name: label,
        port: Link::Tcp(stream),
        baud: DEFAULT_BAUD,
        lines: LineBuf::default(),
        caps: None,
        model: None,
        calibrating: false,
        uploaded: HashSet::new(),
        last_tx: Instant::now(),
        brightness: 255,
        transport: "wifi".into(),
    };

    write_command(&mut session, &Command::Ping)?;
    wait_for(&mut session, events, HANDSHAKE_WAIT, |s, ev| {
        if matches!(ev, DeviceEvent::CalibStart) {
            s.calibrating = true;
        }
        ev.is_pong()
    })?;

    if session.model.is_none() {
        return Err(format!(
            "{} did not answer PONG; check the IP, mDNS name, and that the deck is on Wi-Fi",
            session.port_name
        ));
    }

    if session.calibrating && cancel_calib {
        write_command(&mut session, &Command::CalibCancel)?;
        let _ = wait_for(&mut session, events, Duration::from_millis(1500), |s, ev| {
            if matches!(ev, DeviceEvent::CalibCancelled) {
                s.calibrating = false;
                true
            } else {
                false
            }
        });
        session.calibrating = false;
        write_command(&mut session, &Command::Ping)?;
        let _ = wait_for(&mut session, events, HANDSHAKE_WAIT, |_, ev| ev.is_pong());
    }

    write_command(&mut session, &Command::Caps)?;
    let _ = wait_for(&mut session, events, HANDSHAKE_WAIT, |_, ev| {
        matches!(ev, DeviceEvent::Caps(_))
    });

    let brightness = session.brightness;
    write_command(&mut session, &Command::Bright(brightness))?;
    let _ = events.send(DeviceToHost::Log(format!(
        "Connected to {} over Wi-Fi TCP",
        session.port_name
    )));
    Ok(session)
}

fn query_line(
    session: &mut Session,
    line: &str,
    timeout: Duration,
    events: &Sender<DeviceToHost>,
) -> Result<String, String> {
    session
        .port
        .write_all(format!("{}\n", line.trim()).as_bytes())
        .map_err(|e| format!("write error: {e}"))?;
    let _ = session.port.flush();
    session.last_tx = Instant::now();
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        for received in read_lines(&mut session.port, &mut session.lines)? {
            emit_line(&received, events);
            if received.starts_with("WIFI_") {
                if let Ok(event) = protocol::parse_event(&received) {
                    apply_event(session, &event);
                    let _ = events.send(DeviceToHost::Event(event));
                }
                return Ok(received);
            }
            if let Ok(event) = protocol::parse_event(&received) {
                apply_event(session, &event);
                let _ = events.send(DeviceToHost::Event(event));
            }
        }
    }
    Err(format!("no reply to {line}"))
}

fn upgrade_baud(
    session: &mut Session,
    baud: u32,
    events: &Sender<DeviceToHost>,
) -> Result<(), String> {
    write_command(session, &Command::Baud(baud))?;
    let ack = wait_for(session, events, Duration::from_millis(800), |_, ev| {
        matches!(ev, DeviceEvent::AckBaud { .. } | DeviceEvent::ErrBaud)
    })?;
    if matches!(ack, Some(DeviceEvent::ErrBaud)) {
        let _ = events.send(DeviceToHost::Log("Device rejected BAUD upgrade".into()));
        return Ok(());
    }
    if matches!(ack, Some(DeviceEvent::AckBaud { native: true })) {
        return Ok(());
    }
    session.port.set_baud_rate(baud)?;
    session.baud = baud;
    session.lines = LineBuf::default();
    thread::sleep(Duration::from_millis(30));
    write_command(session, &Command::Ping)?;
    let pong = wait_for(session, events, Duration::from_secs(protocol::BAUD_CONFIRM_SECS), |_, ev| {
        ev.is_pong()
    })?;
    if pong.is_none() {
        // Firmware reverts after 3 s; fall back so we can talk again.
        session.port.set_baud_rate(DEFAULT_BAUD)?;
        session.baud = DEFAULT_BAUD;
        write_command(session, &Command::Ping)?;
        let _ = wait_for(session, events, HANDSHAKE_WAIT, |_, ev| ev.is_pong());
        let _ = events.send(DeviceToHost::Log(
            "BAUD upgrade was not confirmed; staying at 250000".into(),
        ));
        return Ok(());
    }
    write_command(session, &Command::Echo("wdeck-rs".into()))?;
    let _ = wait_for(session, events, Duration::from_millis(600), |_, ev| {
        matches!(ev, DeviceEvent::Unknown(line) if line == "ECHO:wdeck-rs")
    });
    Ok(())
}

fn wait_for(
    session: &mut Session,
    events: &Sender<DeviceToHost>,
    timeout: Duration,
    mut pred: impl FnMut(&mut Session, &DeviceEvent) -> bool,
) -> Result<Option<DeviceEvent>, String> {
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        for line in read_lines(&mut session.port, &mut session.lines)? {
            emit_line(&line, events);
            if let Ok(event) = protocol::parse_event(&line) {
                apply_event(session, &event);
                let matched = pred(session, &event);
                let _ = events.send(DeviceToHost::Event(event.clone()));
                if matched {
                    return Ok(Some(event));
                }
            }
        }
    }
    Ok(None)
}

fn apply_event(session: &mut Session, event: &DeviceEvent) {
    match event {
        DeviceEvent::Pong { model } => session.model = Some(model.clone()),
        DeviceEvent::Caps(caps) => session.caps = Some(caps.clone()),
        DeviceEvent::CalibStart => session.calibrating = true,
        DeviceEvent::CalibCancelled | DeviceEvent::CalibDone => session.calibrating = false,
        _ => {}
    }
}

fn pump_reads(session: &mut Session, events: &Sender<DeviceToHost>) -> Result<(), String> {
    for line in read_lines(&mut session.port, &mut session.lines)? {
        emit_line(&line, events);
        if let Ok(event) = protocol::parse_event(&line) {
            apply_event(session, &event);
            let _ = events.send(DeviceToHost::Event(event));
        }
    }
    Ok(())
}

fn emit_line(line: &str, events: &Sender<DeviceToHost>) {
    let _ = events.send(DeviceToHost::Log(line.to_owned()));
}

fn read_lines(port: &mut Link, lines: &mut LineBuf) -> Result<Vec<String>, String> {
    let mut chunk = [0u8; 512];
    match port.read(&mut chunk) {
        Ok(n) if n > 0 => Ok(lines.push(&chunk[..n])),
        Ok(_) => Ok(Vec::new()),
        Err(e)
            if e.kind() == ErrorKind::TimedOut
                || e.kind() == ErrorKind::WouldBlock
                || e.kind() == ErrorKind::Interrupted =>
        {
            Ok(Vec::new())
        }
        Err(e) => Err(format!("link read error: {e}")),
    }
}

fn write_command(session: &mut Session, command: &Command) -> Result<(), String> {
    let line = command.line().map_err(|e| e.to_string())?;
    session
        .port
        .write_all(format!("{line}\n").as_bytes())
        .map_err(|e| format!("link write error: {e}"))?;
    let _ = session.port.flush();
    session.last_tx = Instant::now();
    Ok(())
}

fn upload_image(
    session: &mut Session,
    img_id: &str,
    bytes: &[u8],
    crc32: u32,
    events: &Sender<DeviceToHost>,
) -> Result<(), String> {
    if img_id.is_empty() || img_id.len() > protocol::MAX_IMG_ID {
        return Err(format!("image id {img_id:?} is invalid"));
    }
    if bytes.is_empty() || bytes.len() > MAX_UPLOAD {
        return Err("image payload is empty or larger than 512 KiB".into());
    }
    if session.calibrating {
        write_command(session, &Command::CalibCancel)?;
        session.calibrating = false;
    }
    write_command(
        session,
        &Command::ImgBin {
            img_id: img_id.to_owned(),
            size: bytes.len() as u32,
            crc32,
        },
    )?;
    let open = wait_for(session, events, UPLOAD_WAIT, |_, ev| {
        matches!(
            ev,
            DeviceEvent::AckImgBinOpen { .. } | DeviceEvent::ErrImgBin(_)
        )
    })?;
    let block = match open {
        Some(DeviceEvent::AckImgBinOpen { block }) => {
            let fallback = session
                .caps
                .as_ref()
                .map(Caps::chunk)
                .unwrap_or(protocol::DEFAULT_UPLOAD_BLOCK);
            block.max(1).min(fallback.max(block))
        }
        Some(DeviceEvent::ErrImgBin(reason)) => return Err(reason),
        _ => return Err("no ACK_IMG_BIN_OPEN".into()),
    };

    let mut offset = 0;
    while offset < bytes.len() {
        let end = (offset + block).min(bytes.len());
        session
            .port
            .write_all(&bytes[offset..end])
            .map_err(|e| format!("IMG_BIN write error: {e}"))?;
        let _ = session.port.flush();
        session.last_tx = Instant::now();
        offset = end;
        if offset < bytes.len() {
            let ack = wait_for(session, events, UPLOAD_WAIT, |_, ev| {
                matches!(ev, DeviceEvent::AckBin { .. } | DeviceEvent::ErrImgBin(_))
            })?;
            match ack {
                Some(DeviceEvent::AckBin { total }) if total == offset => {}
                Some(DeviceEvent::ErrImgBin(reason)) => return Err(reason),
                Some(DeviceEvent::AckBin { total }) => {
                    return Err(format!("ACK_BIN:{total} after {offset} bytes"));
                }
                _ => return Err("no ACK_BIN".into()),
            }
        }
    }
    let done = wait_for(session, events, UPLOAD_WAIT, |_, ev| {
        matches!(
            ev,
            DeviceEvent::AckImgBinDone | DeviceEvent::ErrImgBin(_)
        )
    })?;
    match done {
        Some(DeviceEvent::AckImgBinDone) => Ok(()),
        Some(DeviceEvent::ErrImgBin(reason)) => Err(reason),
        _ => Err("no ACK_IMG_BIN_DONE".into()),
    }
}

/// In-memory stand-in used by unit tests (and available for dry runs).
#[cfg(test)]
pub mod mock {
    use super::*;
    use crate::protocol::image_crc32;
    use std::collections::VecDeque;
    use std::sync::{Arc, Mutex};

    #[derive(Default)]
    pub struct MockFirmware {
        pub calibrating: bool,
        pub baud: u32,
        pub images: HashSet<String>,
        outgoing: VecDeque<u8>,
        line: Vec<u8>,
        bin_remaining: usize,
        bin_block: usize,
        bin_fill: Vec<u8>,
        bin_payload: Vec<u8>,
        bin_written: usize,
        bin_id: String,
        bin_expected: u32,
        pending_baud: Option<u32>,
    }

    impl MockFirmware {
        pub fn new(calibrating: bool) -> Self {
            Self {
                calibrating,
                baud: DEFAULT_BAUD,
                ..Self::default()
            }
        }

        pub fn host_write(&mut self, bytes: &[u8]) {
            if self.bin_remaining > 0 {
                for b in bytes {
                    if self.bin_remaining == 0 {
                        break;
                    }
                    self.bin_fill.push(*b);
                    self.bin_remaining -= 1;
                    if self.bin_fill.len() == self.bin_block || self.bin_remaining == 0 {
                        self.bin_payload.extend_from_slice(&self.bin_fill);
                        self.bin_written += self.bin_fill.len();
                        self.bin_fill.clear();
                        if self.bin_remaining > 0 {
                            self.reply(&format!("ACK_BIN:{}", self.bin_written));
                        } else if image_crc32(&self.bin_payload) == self.bin_expected {
                            self.images.insert(self.bin_id.clone());
                            self.reply("ACK_IMG_BIN_DONE");
                        } else {
                            self.reply("ERR_IMG_BIN:crc");
                        }
                    }
                }
                return;
            }
            for b in bytes {
                if *b == b'\n' {
                    let line = String::from_utf8_lossy(&self.line).trim().to_owned();
                    self.line.clear();
                    if !line.is_empty() {
                        self.handle(&line);
                    }
                } else if *b != b'\r' {
                    self.line.push(*b);
                }
            }
        }

        pub fn host_read(&mut self) -> Vec<u8> {
            self.outgoing.drain(..).collect()
        }

        fn reply(&mut self, line: &str) {
            self.outgoing.extend(line.as_bytes());
            self.outgoing.push_back(b'\n');
        }

        fn handle(&mut self, line: &str) {
            if self.calibrating {
                if line == "CALIB_CANCEL" {
                    self.calibrating = false;
                    self.reply("CALIB_CANCELLED");
                    return;
                }
                if line.starts_with("IMG_BIN:") {
                    self.reply("ERR_IMG_BIN:busy");
                    return;
                }
            }
            if line.starts_with("PING") {
                self.pending_baud = None;
                self.reply("PONG_WDECK_DIY");
            } else if line.starts_with("CAPS") {
                self.reply("CAPS:proto=2;id=TESTDEVICE01;model=diy;usb=uart;btn=85;chunk=8;rle=1");
            } else if let Some(rest) = line.strip_prefix("BAUD:") {
                let baud: u32 = rest.parse().unwrap_or(0);
                if SUPPORTED_BAUDS.contains(&baud) {
                    self.reply("ACK_BAUD");
                    self.baud = baud;
                    self.pending_baud = Some(baud);
                } else {
                    self.reply("ERR_BAUD");
                }
            } else if let Some(rest) = line.strip_prefix("ECHO:") {
                self.reply(&format!("ECHO:{rest}"));
            } else if let Some(rest) = line.strip_prefix("IMG_BIN:") {
                let mut parts = rest.split(',');
                let id = parts.next().unwrap_or("").to_owned();
                let size: usize = parts.next().unwrap_or("0").parse().unwrap_or(0);
                let crc = u32::from_str_radix(parts.next().unwrap_or("0"), 16).unwrap_or(0);
                self.bin_id = id;
                self.bin_remaining = size;
                self.bin_block = size.min(8).max(1);
                self.bin_fill.clear();
                self.bin_payload.clear();
                self.bin_written = 0;
                self.bin_expected = crc;
                self.reply(&format!("ACK_IMG_BIN_OPEN:{}", self.bin_block));
            } else if line.starts_with("CALIB") {
                self.calibrating = true;
                self.reply("CALIB_START");
            } else if line == "WIFI_STATUS" {
                self.reply("WIFI_STATE:DISCONNECTED");
            } else if line == "WIFI_CLEAR" {
                self.reply("WIFI_OK:CLEARED");
            } else if let Some(rest) = line.strip_prefix("WIFI_SET:") {
                let ssid = rest.split('\t').next().unwrap_or("");
                if ssid.is_empty() {
                    self.reply("WIFI_ERR:ssid");
                } else {
                    self.reply("WIFI_OK:192.168.1.20:8765");
                }
            }
        }
    }

    /// Byte pipe: host writes land in the firmware, firmware replies are readable.
    pub struct MockPort {
        fw: Arc<Mutex<MockFirmware>>,
    }

    impl MockPort {
        pub fn pair(calibrating: bool) -> (Self, Arc<Mutex<MockFirmware>>) {
            let fw = Arc::new(Mutex::new(MockFirmware::new(calibrating)));
            (Self { fw: fw.clone() }, fw)
        }
    }

    #[test]
    fn mock_handshake_and_calib_cancel() {
        let (mut port, fw) = MockPort::pair(true);
        fw.lock().unwrap().reply("CALIB_START");
        port.write_all_host(b"PING\n");
        let text = String::from_utf8(port.read_host()).unwrap();
        assert!(text.contains("PONG_WDECK_DIY"));
        port.write_all_host(b"IMG_BIN:x,4,00000000\n");
        let text = String::from_utf8(port.read_host()).unwrap();
        assert!(text.contains("ERR_IMG_BIN:busy"));
        port.write_all_host(b"CALIB_CANCEL\n");
        let text = String::from_utf8(port.read_host()).unwrap();
        assert!(text.contains("CALIB_CANCELLED"));
        assert!(!fw.lock().unwrap().calibrating);
    }

    impl MockPort {
        fn write_all_host(&mut self, bytes: &[u8]) {
            self.fw.lock().unwrap().host_write(bytes);
        }
        fn read_host(&mut self) -> Vec<u8> {
            self.fw.lock().unwrap().host_read()
        }
    }

    #[test]
    fn mock_img_bin_crc_and_cache() {
        let (mut port, fw) = MockPort::pair(false);
        let payload = b"ABCDEFGH";
        let crc = image_crc32(payload);
        port.write_all_host(format!("IMG_BIN:icon,{len},{crc:08x}\n", len = payload.len()).as_bytes());
        let text = String::from_utf8(port.read_host()).unwrap();
        assert!(text.contains("ACK_IMG_BIN_OPEN:8"));
        port.write_all_host(payload);
        let text = String::from_utf8(port.read_host()).unwrap();
        assert!(text.contains("ACK_IMG_BIN_DONE"), "{text}");
        assert!(fw.lock().unwrap().images.contains("icon"));
    }

    #[test]
    fn mock_img_bin_multiblock_and_bad_crc() {
        let (mut port, fw) = MockPort::pair(false);
        let payload = b"ABCDEFGHIJKLMNOP"; // 16 bytes, block size 8
        let crc = image_crc32(payload);
        port.write_all_host(format!("IMG_BIN:pic,{len},{crc:08x}\n", len = payload.len()).as_bytes());
        let _ = port.read_host();
        port.write_all_host(&payload[..8]);
        let text = String::from_utf8(port.read_host()).unwrap();
        assert!(text.contains("ACK_BIN:8"), "{text}");
        port.write_all_host(&payload[8..]);
        let text = String::from_utf8(port.read_host()).unwrap();
        assert!(text.contains("ACK_IMG_BIN_DONE"), "{text}");
        assert!(fw.lock().unwrap().images.contains("pic"));

        port.write_all_host(b"IMG_BIN:bad,4,00000000\n");
        let _ = port.read_host();
        port.write_all_host(b"ZZZZ");
        let text = String::from_utf8(port.read_host()).unwrap();
        assert!(text.contains("ERR_IMG_BIN:crc"), "{text}");
    }

    #[test]
    fn mock_wifi_commands_use_the_same_line_framing() {
        let (mut port, _) = MockPort::pair(false);
        port.write_all_host(b"WIFI_STATUS\n");
        let text = String::from_utf8(port.read_host()).unwrap();
        assert!(text.contains("WIFI_STATE:DISCONNECTED"), "{text}");
        port.write_all_host(b"WIFI_SET:Lab\tsecret\n");
        let text = String::from_utf8(port.read_host()).unwrap();
        assert!(text.contains("WIFI_OK:192.168.1.20:8765"), "{text}");
        port.write_all_host(b"WIFI_CLEAR\n");
        let text = String::from_utf8(port.read_host()).unwrap();
        assert!(text.contains("WIFI_OK:CLEARED"), "{text}");
    }

    #[test]
    fn tcp_and_usb_share_newline_framing() {
        let mut buf = crate::protocol::LineBuf::default();
        let lines = buf.push(b"PONG_WDECK_DIY\nCAPS:proto=2;wifi=1;tcp=8765\n");
        assert_eq!(
            lines,
            vec![
                "PONG_WDECK_DIY".to_string(),
                "CAPS:proto=2;wifi=1;tcp=8765".to_string()
            ]
        );
        assert!(crate::protocol::parse_event(&lines[1]).is_ok());
    }

    #[test]
    fn tcp_loopback_handshake_uses_serial_v2_lines() {
        use std::io::{Read, Write};
        use std::net::TcpListener;
        use std::thread;

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let server = thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            stream.set_nodelay(true).unwrap();
            let mut buf = [0u8; 64];
            let mut got = Vec::new();
            stream
                .set_read_timeout(Some(std::time::Duration::from_secs(2)))
                .unwrap();
            while !got.windows(5).any(|w| w == b"PING\n") {
                match stream.read(&mut buf) {
                    Ok(0) => break,
                    Ok(n) => got.extend_from_slice(&buf[..n]),
                    Err(_) => break,
                }
            }
            stream.write_all(b"PONG_WDECK_DIY\n").unwrap();
            got.clear();
            while !got.windows(5).any(|w| w == b"CAPS\n") {
                match stream.read(&mut buf) {
                    Ok(0) => break,
                    Ok(n) => got.extend_from_slice(&buf[..n]),
                    Err(_) => break,
                }
            }
            stream
                .write_all(b"CAPS:proto=2;id=TCPTEST;model=diy;usb=uart;btn=85;chunk=8;rle=1;wifi=1;tcp=8765\n")
                .unwrap();
        });

        let mut stream = std::net::TcpStream::connect(addr).unwrap();
        stream.set_nodelay(true).unwrap();
        stream
            .set_read_timeout(Some(std::time::Duration::from_millis(200)))
            .unwrap();
        stream.write_all(b"PING\n").unwrap();
        let mut lines = crate::protocol::LineBuf::default();
        let mut collected = Vec::new();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
        while std::time::Instant::now() < deadline && collected.is_empty() {
            let mut chunk = [0u8; 128];
            if let Ok(n) = stream.read(&mut chunk) {
                collected.extend(lines.push(&chunk[..n]));
            }
        }
        assert!(collected.iter().any(|l| l.starts_with("PONG_WDECK")), "{collected:?}");
        stream.write_all(b"CAPS\n").unwrap();
        collected.clear();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
        while std::time::Instant::now() < deadline && collected.is_empty() {
            let mut chunk = [0u8; 256];
            if let Ok(n) = stream.read(&mut chunk) {
                collected.extend(lines.push(&chunk[..n]));
            }
        }
        assert!(
            collected.iter().any(|l| l.contains("wifi=1") && l.contains("tcp=8765")),
            "{collected:?}"
        );
        server.join().unwrap();
    }
}
