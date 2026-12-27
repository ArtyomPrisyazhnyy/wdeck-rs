//! Bundled ESP32 firmware metadata and native USB flashing.
//!
//! The host writes the program-area segments (bootloader, partition table,
//! `boot_app0`, app) and leaves NVS plus the LittleFS picture store alone
//! unless the user asks for a full chip erase.

use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

pub const FLASH_BAUD: u32 = 460_800;
pub const CONNECT_BAUD: u32 = 115_200;
pub const PROGRAM_ORIGIN: u32 = 0x1000;
pub const NVS_OFFSET: u32 = 0x9000;
pub const NVS_SIZE: u32 = 0x5000;
pub const APP_OFFSET: u32 = 0x10000;
pub const LITTLEFS_OFFSET: u32 = 0x210000;

const MANIFEST_JSON: &str = include_str!("../../firmware/prebuilt/manifest.json");
const BOOTLOADER: &[u8] = include_bytes!("../../firmware/prebuilt/bootloader.bin");
const PARTITIONS: &[u8] = include_bytes!("../../firmware/prebuilt/partitions.bin");
const BOOT_APP0: &[u8] = include_bytes!("../../firmware/prebuilt/boot_app0.bin");
const APP: &[u8] = include_bytes!("../../firmware/prebuilt/app.bin");
const MERGED: &[u8] = include_bytes!("../../firmware/prebuilt/wdeck-ili9488-tft-wifi.bin");

static FLASHING: AtomicBool = AtomicBool::new(false);

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct FirmwareSegment {
    pub file: String,
    pub address: u32,
    pub size: u64,
    pub md5: String,
    pub sha256: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct FirmwarePreserve {
    pub nvs_offset: u32,
    pub nvs_size: u32,
    pub note: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct FirmwareManifest {
    pub chip: String,
    pub board: String,
    pub variant: String,
    pub display: String,
    pub firmware: String,
    pub fqbn: String,
    pub partition_scheme: String,
    pub built: String,
    pub source_md5: String,
    pub file: String,
    pub address: u32,
    pub size: u64,
    pub md5: String,
    pub sha256: String,
    pub preserve: FirmwarePreserve,
    pub segments: Vec<FirmwareSegment>,
}

#[derive(Clone, Debug, Serialize)]
pub struct FirmwareInfo {
    pub manifest: FirmwareManifest,
    pub bundled: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum FlashStage {
    Idle,
    Disconnecting,
    Connecting,
    Syncing,
    Erasing,
    Writing,
    Verifying,
    Resetting,
    Reconnecting,
    Done,
    Error,
}

impl FlashStage {
    pub fn can_transition(self, next: FlashStage) -> bool {
        use FlashStage::*;
        matches!(
            (self, next),
            (Idle, Disconnecting)
                | (Disconnecting, Connecting)
                | (Connecting, Syncing)
                | (Syncing, Erasing)
                | (Syncing, Writing)
                | (Erasing, Writing)
                | (Writing, Verifying)
                | (Verifying, Resetting)
                | (Resetting, Reconnecting)
                | (Resetting, Done)
                | (Reconnecting, Done)
                | (_, Error)
                | (Error, Idle)
                | (Done, Idle)
        )
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct FlashProgress {
    pub stage: FlashStage,
    pub percent: u8,
    pub message: String,
    pub log: Option<String>,
}

#[derive(Clone, Debug)]
pub struct FlashPlan {
    pub segments: Vec<(u32, Vec<u8>)>,
    pub erase_all: bool,
    pub label: String,
}

pub fn bundled_manifest() -> Result<FirmwareManifest, String> {
    parse_manifest(MANIFEST_JSON)
}

pub fn firmware_info() -> Result<FirmwareInfo, String> {
    let manifest = bundled_manifest()?;
    validate_bundled(&manifest)?;
    Ok(FirmwareInfo {
        manifest,
        bundled: true,
    })
}

pub fn parse_manifest(text: &str) -> Result<FirmwareManifest, String> {
    let manifest: FirmwareManifest =
        serde_json::from_str(text).map_err(|e| format!("firmware manifest is invalid: {e}"))?;
    validate_manifest(&manifest)?;
    Ok(manifest)
}

pub fn validate_manifest(manifest: &FirmwareManifest) -> Result<(), String> {
    if manifest.chip != "ESP32" {
        return Err(format!(
            "firmware is built for {}, this flasher writes classic ESP32 boards",
            manifest.chip
        ));
    }
    if manifest.address != PROGRAM_ORIGIN {
        return Err(format!(
            "merged firmware must start at {PROGRAM_ORIGIN:#x}, got {:#x}",
            manifest.address
        ));
    }
    if manifest.segments.is_empty() {
        return Err("firmware manifest has no flash segments".into());
    }
    let mut cursor = 0u32;
    for (i, segment) in manifest.segments.iter().enumerate() {
        if segment.size == 0 {
            return Err(format!("segment {} is empty", segment.file));
        }
        if i > 0 && segment.address < cursor {
            return Err(format!(
                "segment {} overlaps the previous region at {:#x}",
                segment.file, segment.address
            ));
        }
        if segment.address < PROGRAM_ORIGIN {
            return Err(format!(
                "segment {} starts before the program area",
                segment.file
            ));
        }
        cursor = segment
            .address
            .checked_add(segment.size as u32)
            .ok_or_else(|| format!("segment {} is too large", segment.file))?;
        if cursor > LITTLEFS_OFFSET {
            return Err(format!(
                "segment {} would overwrite the picture store at {LITTLEFS_OFFSET:#x}",
                segment.file
            ));
        }
    }
    Ok(())
}

fn sha256_hex(data: &[u8]) -> String {
    let digest = Sha256::digest(data);
    digest.iter().map(|b| format!("{b:02x}")).collect()
}

fn validate_bundled(manifest: &FirmwareManifest) -> Result<(), String> {
    let expected = [
        ("bootloader.bin", 0x1000, BOOTLOADER),
        ("partitions.bin", 0x8000, PARTITIONS),
        ("boot_app0.bin", 0xE000, BOOT_APP0),
        ("app.bin", APP_OFFSET, APP),
    ];
    if manifest.segments.len() != expected.len() {
        return Err("bundled firmware is missing a flash segment".into());
    }
    for (segment, (file, address, bytes)) in manifest.segments.iter().zip(expected) {
        if segment.file != file || segment.address != address {
            return Err(format!("bundled segment {file} does not match the manifest"));
        }
        if segment.size != bytes.len() as u64 {
            return Err(format!("bundled {file} size does not match the manifest"));
        }
        if sha256_hex(bytes) != segment.sha256 {
            return Err(format!("bundled {file} checksum does not match the manifest"));
        }
    }
    if manifest.size != MERGED.len() as u64 {
        return Err("bundled merged firmware size does not match the manifest".into());
    }
    if sha256_hex(MERGED) != manifest.sha256 {
        return Err("bundled merged firmware checksum does not match the manifest".into());
    }
    Ok(())
}

pub fn bundled_plan(erase_all: bool) -> Result<FlashPlan, String> {
    let manifest = bundled_manifest()?;
    validate_bundled(&manifest)?;
    Ok(FlashPlan {
        segments: vec![
            (0x1000, BOOTLOADER.to_vec()),
            (0x8000, PARTITIONS.to_vec()),
            (0xE000, BOOT_APP0.to_vec()),
            (APP_OFFSET, APP.to_vec()),
        ],
        erase_all,
        label: format!("{} · {}", manifest.firmware, manifest.display),
    })
}

pub fn custom_plan(bytes: Vec<u8>, erase_all: bool) -> Result<FlashPlan, String> {
    if bytes.len() < 16 {
        return Err("the selected firmware file is too small to be an ESP32 image".into());
    }
    if bytes[0] != 0xE9 {
        return Err(
            "the selected file does not look like an ESP32 firmware image (missing 0xE9 magic)"
                .into(),
        );
    }
    if bytes == MERGED {
        return bundled_plan(erase_all);
    }
    Ok(FlashPlan {
        segments: vec![(PROGRAM_ORIGIN, bytes)],
        erase_all,
        label: "Custom firmware image".into(),
    })
}

pub fn friendly_flash_error(raw: &str) -> String {
    let lower = raw.to_lowercase();
    if lower.contains("busy")
        || lower.contains("access is denied")
        || lower.contains("permission denied")
        || lower.contains("resource busy")
        || lower.contains("already open")
    {
        return "The serial port is busy. Disconnect the deck in Wdeck, quit other serial monitors, then try again.".into();
    }
    if lower.contains("timed out")
        || lower.contains("timeout")
        || lower.contains("failed to connect")
        || lower.contains("error while connecting")
        || lower.contains("connecting to device")
        || lower.contains("no serial data")
        || lower.contains("sync")
        || lower.contains("wrong boot mode")
    {
        return "Could not enter bootloader — hold the BOOT button on the ESP32 and try again.".into();
    }
    if lower.contains("no such file")
        || lower.contains("not found")
        || lower.contains("cannot find")
        || lower.contains("the system cannot find")
    {
        return format!("Serial port not found: {raw}");
    }
    raw.to_string()
}

pub struct FlashGuard;

impl FlashGuard {
    pub fn acquire() -> Result<Self, String> {
        if FLASHING
            .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
            .is_err()
        {
            return Err("A firmware flash is already running.".into());
        }
        Ok(Self)
    }
}

impl Drop for FlashGuard {
    fn drop(&mut self) {
        FLASHING.store(false, Ordering::SeqCst);
    }
}

pub fn flash_plan<F>(port: &str, plan: &FlashPlan, mut emit: F) -> Result<(), String>
where
    F: FnMut(FlashProgress),
{
    emit_stage(
        &mut emit,
        FlashStage::Connecting,
        5,
        format!("Opening {port} at {CONNECT_BAUD} baud"),
    );

    let serial = open_native(port)?;
    let port_info = usb_info(port);
    let connection = espflash::connection::Connection::new(
        serial,
        port_info,
        espflash::connection::ResetAfterOperation::HardReset,
        espflash::connection::ResetBeforeOperation::DefaultReset,
        CONNECT_BAUD,
    );

    emit_stage(
        &mut emit,
        FlashStage::Syncing,
        12,
        "Syncing with the ESP32 bootloader".into(),
    );

    let mut flasher = espflash::flasher::Flasher::connect(
        connection,
        true,
        true,
        false,
        Some(espflash::target::Chip::Esp32),
        Some(FLASH_BAUD),
    )
    .map_err(|e| friendly_flash_error(&e.to_string()))?;

    let chip = flasher.chip();
    if chip != espflash::target::Chip::Esp32 {
        return Err(format!(
            "This is an {chip:?}. The Wdeck firmware is built for the classic ESP32 (DevKit V1)."
        ));
    }
    emit(
        FlashProgress {
            stage: FlashStage::Syncing,
            percent: 15,
            message: format!("Connected to {chip:?}"),
            log: Some(format!("Chip: {chip:?}")),
        },
    );

    if plan.erase_all {
        emit_stage(
            &mut emit,
            FlashStage::Erasing,
            18,
            "Erasing the entire flash. Pictures and touch calibration will be cleared.".into(),
        );
        flasher
            .erase_flash()
            .map_err(|e| friendly_flash_error(&e.to_string()))?;
    } else {
        emit(FlashProgress {
            stage: FlashStage::Writing,
            percent: 18,
            message: "Keeping NVS, pictures and touch calibration".into(),
            log: Some(format!(
                "Writing program segments only; NVS {NVS_OFFSET:#x}+{NVS_SIZE:#x} and LittleFS stay intact."
            )),
        });
    }

    let total: usize = plan.segments.iter().map(|(_, data)| data.len()).sum();
    let mut written_before = 0usize;
    for (address, data) in &plan.segments {
        emit(
            FlashProgress {
                stage: FlashStage::Writing,
                percent: write_percent(written_before, total),
                message: format!("Writing {} bytes at {address:#x}", data.len()),
                log: Some(format!("Write {address:#x} ({} bytes)", data.len())),
            },
        );
        let mut progress = SegmentProgress {
            emit: &mut emit,
            written_before,
            total,
        };
        flasher
            .write_bin_to_flash(*address, data, &mut progress)
            .map_err(|e| friendly_flash_error(&e.to_string()))?;
        written_before += data.len();
    }

    emit_stage(
        &mut emit,
        FlashStage::Verifying,
        92,
        "Flash write verified".into(),
    );
    emit_stage(
        &mut emit,
        FlashStage::Resetting,
        96,
        format!("Restarting the ESP32 after flashing {}", plan.label),
    );
    flasher
        .connection()
        .reset()
        .map_err(|e| friendly_flash_error(&e.to_string()))?;
    Ok(())
}

fn write_percent(written: usize, total: usize) -> u8 {
    if total == 0 {
        return 20;
    }
    let frac = written as f32 / total as f32;
    (20.0 + frac * 70.0).round().clamp(20.0, 90.0) as u8
}

fn emit_stage<F>(emit: &mut F, stage: FlashStage, percent: u8, message: String)
where
    F: FnMut(FlashProgress),
{
    emit(FlashProgress {
        stage,
        percent,
        message: message.clone(),
        log: Some(message),
    });
}

struct SegmentProgress<'a, F>
where
    F: FnMut(FlashProgress),
{
    emit: &'a mut F,
    written_before: usize,
    total: usize,
}

impl<F> espflash::target::ProgressCallbacks for SegmentProgress<'_, F>
where
    F: FnMut(FlashProgress),
{
    fn init(&mut self, addr: u32, total: usize) {
        (self.emit)(FlashProgress {
            stage: FlashStage::Writing,
            percent: write_percent(self.written_before, self.total),
            message: format!("Writing {total} bytes at {addr:#x}"),
            log: None,
        });
    }

    fn update(&mut self, current: usize) {
        (self.emit)(FlashProgress {
            stage: FlashStage::Writing,
            percent: write_percent(self.written_before + current, self.total),
            message: format!(
                "Writing {} of {} KB",
                (self.written_before + current) / 1024,
                self.total.div_ceil(1024)
            ),
            log: None,
        });
    }

    fn verifying(&mut self) {
        (self.emit)(FlashProgress {
            stage: FlashStage::Verifying,
            percent: 91,
            message: "Verifying flash checksum".into(),
            log: Some("Verifying flash checksum".into()),
        });
    }

    fn finish(&mut self, skipped: bool) {
        if skipped {
            (self.emit)(FlashProgress {
                stage: FlashStage::Writing,
                percent: write_percent(self.written_before, self.total),
                message: "Segment already matched flash and was skipped".into(),
                log: Some("Segment skipped (already up to date)".into()),
            });
        }
    }
}

fn usb_info(port_name: &str) -> serialport::UsbPortInfo {
    if let Ok(ports) = serialport::available_ports() {
        for port in ports {
            if port.port_name == port_name {
                if let serialport::SerialPortType::UsbPort(info) = port.port_type {
                    return info;
                }
            }
        }
    }
    serialport::UsbPortInfo {
        vid: 0,
        pid: 0,
        serial_number: None,
        manufacturer: None,
        product: None,
    }
}

fn open_native(port: &str) -> Result<espflash::connection::Port, String> {
    let mut last = String::new();
    for attempt in 0..8 {
        match serialport::new(port, CONNECT_BAUD)
            .timeout(Duration::from_secs(3))
            .open_native()
        {
            Ok(serial) => return Ok(serial),
            Err(err) => {
                last = err.to_string();
                if attempt + 1 < 8 {
                    thread::sleep(Duration::from_millis(150));
                }
            }
        }
    }
    Err(friendly_flash_error(&format!(
        "cannot open {port} for flashing: {last}"
    )))
}

/// Decode a user-selected `.bin` sent from the UI as base64.
pub fn decode_custom_bin(data_base64: &str) -> Result<Vec<u8>, String> {
    use base64::Engine;
    base64::engine::general_purpose::STANDARD
        .decode(data_base64.trim())
        .map_err(|e| format!("invalid firmware file data: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bundled_manifest_matches_prebuilt_segments() {
        let info = firmware_info().expect("bundled firmware");
        assert_eq!(info.manifest.variant, "ILI9488-TFT");
        assert_eq!(info.manifest.segments.len(), 4);
        assert_eq!(info.manifest.address, PROGRAM_ORIGIN);
        assert!(info.manifest.size > 500_000);
        assert_eq!(BOOTLOADER[0], 0xE9);
        assert_eq!(APP[0], 0xE9);
        assert_eq!(MERGED[0], 0xE9);
    }

    #[test]
    fn rejects_overlapping_segments() {
        let mut manifest = bundled_manifest().unwrap();
        manifest.segments[1].address = 0x1000;
        let err = validate_manifest(&manifest).unwrap_err();
        assert!(err.contains("overlaps"));
    }

    #[test]
    fn rejects_segment_that_hits_littlefs() {
        let mut manifest = bundled_manifest().unwrap();
        manifest.segments.last_mut().unwrap().size = 0x300000;
        let err = validate_manifest(&manifest).unwrap_err();
        assert!(err.contains("picture store"));
    }

    #[test]
    fn custom_merged_image_reuses_bundled_segments() {
        let plan = custom_plan(MERGED.to_vec(), false).unwrap();
        assert_eq!(plan.segments.len(), 4);
        assert!(!plan.erase_all);
    }

    #[test]
    fn custom_image_requires_esp_magic() {
        let err = custom_plan(vec![0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15], false)
            .unwrap_err();
        assert!(err.contains("0xE9"));
    }

    #[test]
    fn flash_stages_follow_the_happy_path() {
        let path = [
            FlashStage::Idle,
            FlashStage::Disconnecting,
            FlashStage::Connecting,
            FlashStage::Syncing,
            FlashStage::Writing,
            FlashStage::Verifying,
            FlashStage::Resetting,
            FlashStage::Reconnecting,
            FlashStage::Done,
        ];
        for pair in path.windows(2) {
            assert!(
                pair[0].can_transition(pair[1]),
                "{:?} -> {:?}",
                pair[0],
                pair[1]
            );
        }
        assert!(FlashStage::Syncing.can_transition(FlashStage::Erasing));
        assert!(FlashStage::Writing.can_transition(FlashStage::Error));
        assert!(!FlashStage::Idle.can_transition(FlashStage::Writing));
        assert!(!FlashStage::Done.can_transition(FlashStage::Connecting));
    }

    #[test]
    fn friendly_errors_mention_boot_and_busy() {
        assert!(friendly_flash_error("Failed to connect: timed out").contains("BOOT"));
        assert!(friendly_flash_error("Error while connecting to device").contains("BOOT"));
        assert!(friendly_flash_error("Access is denied").contains("busy"));
        assert!(friendly_flash_error("Resource busy").contains("busy"));
    }

    #[test]
    fn nvs_region_is_not_a_program_segment() {
        let plan = bundled_plan(false).unwrap();
        for (address, data) in plan.segments {
            let end = address + data.len() as u32;
            let overlaps_nvs = address < NVS_OFFSET + NVS_SIZE && end > NVS_OFFSET;
            assert!(!overlaps_nvs, "segment {address:#x} overlaps NVS");
            assert!(end <= LITTLEFS_OFFSET);
        }
    }
}
