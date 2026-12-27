#!/usr/bin/env bash
# Rebuild the bundled Wdeck Wi-Fi firmware for the default 3.5" ILI9488 TFT DIY board.
set -euo pipefail

ROOT="$(cd "$(dirname "$0")" && pwd)"
REPO="$(cd "$ROOT/.." && pwd)"
FQBN="${FQBN:-esp32:esp32:esp32:PartitionScheme=no_ota}"
CORE_VERSION="${ESP32_CORE_VERSION:-3.3.12}"
PREBUILT="$ROOT/prebuilt"
SKETCH_DIR="$(mktemp -d "${TMPDIR:-/tmp}/wdeck-fw-XXXXXX")"
BUILD_DIR="$SKETCH_DIR/build"
trap 'rm -rf "$SKETCH_DIR"' EXIT

need() {
  command -v "$1" >/dev/null 2>&1 || {
    echo "missing required tool: $1" >&2
    exit 1
  }
}

need arduino-cli
need python3

arduino-cli core update-index >/dev/null
if ! arduino-cli core list | grep -q "esp32:esp32[[:space:]]*$CORE_VERSION"; then
  arduino-cli core install "esp32:esp32@${CORE_VERSION}"
fi
arduino-cli lib install "TFT_eSPI@2.5.43" "AnimatedGIF@2.2.0" >/dev/null

LIB_ROOT="$(arduino-cli config get directories.user)/libraries"
if [[ ! -d "$LIB_ROOT/TFT_eSPI" ]]; then
  LIB_ROOT="${HOME}/Arduino/libraries"
fi
TFT_LIB="$LIB_ROOT/TFT_eSPI"
if [[ ! -d "$TFT_LIB" ]]; then
  echo "TFT_eSPI library folder not found" >&2
  exit 1
fi

cp "$ROOT/User_Setup.h" "$TFT_LIB/User_Setup.h"

# arduino-esp32 4.x dropped VSPI_HOST / HSPI_HOST; keep TFT_eSPI compiling if that core appears.
ESP32_H="$TFT_LIB/Processors/TFT_eSPI_ESP32.h"
if [[ -f "$ESP32_H" ]] && ! grep -q "VSPI_HOST" "$ESP32_H"; then
  python3 - "$ESP32_H" <<'PY'
from pathlib import Path
import sys
path = Path(sys.argv[1])
text = path.read_text()
needle = "#include <SPI.h>"
patch = """#include <SPI.h>
#ifndef VSPI_HOST
#define VSPI_HOST SPI3_HOST
#endif
#ifndef HSPI_HOST
#define HSPI_HOST SPI2_HOST
#endif
"""
if needle in text and "VSPI_HOST SPI3_HOST" not in text:
    path.write_text(text.replace(needle, patch, 1))
PY
fi

mkdir -p "$SKETCH_DIR/wdeck_firmware" "$BUILD_DIR" "$PREBUILT"
cp "$ROOT/wdeck_firmware.ino" "$SKETCH_DIR/wdeck_firmware/wdeck_firmware.ino"

echo "Compiling $FQBN ..."
arduino-cli compile \
  --fqbn "$FQBN" \
  --warnings all \
  --build-path "$BUILD_DIR" \
  --output-dir "$BUILD_DIR" \
  "$SKETCH_DIR/wdeck_firmware"

BOOTLOADER="$(find "$BUILD_DIR" -name '*bootloader*.bin' | head -n1)"
PARTITIONS="$(find "$BUILD_DIR" -name '*partitions*.bin' | head -n1)"
APP="$(find "$BUILD_DIR" -name 'wdeck_firmware.ino.bin' | head -n1)"
BOOT_APP0="$(find "${HOME}/.arduino15/packages/esp32/hardware/esp32/${CORE_VERSION}" -name 'boot_app0.bin' | head -n1)"

if [[ -z "$BOOTLOADER" || -z "$PARTITIONS" || -z "$APP" || -z "$BOOT_APP0" ]]; then
  echo "compile succeeded but a flash segment is missing" >&2
  ls -la "$BUILD_DIR" >&2 || true
  exit 1
fi

cp "$BOOTLOADER" "$PREBUILT/bootloader.bin"
cp "$PARTITIONS" "$PREBUILT/partitions.bin"
cp "$BOOT_APP0" "$PREBUILT/boot_app0.bin"
cp "$APP" "$PREBUILT/app.bin"

python3 - "$PREBUILT" "$ROOT/wdeck_firmware.ino" <<'PY'
import hashlib, json, os, sys, time
from pathlib import Path

prebuilt = Path(sys.argv[1])
sketch = Path(sys.argv[2])
segments = [
    ("bootloader.bin", 0x1000),
    ("partitions.bin", 0x8000),
    ("boot_app0.bin", 0xE000),
    ("app.bin", 0x10000),
]

def md5(data: bytes) -> str:
    return hashlib.md5(data).hexdigest()

def sha256(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()

parts = []
origin = 0x1000
merged = bytearray()
for name, addr in segments:
    data = (prebuilt / name).read_bytes()
    current = origin + len(merged)
    if current < addr:
        merged.extend(b"\xff" * (addr - current))
    elif current > addr:
        raise SystemExit(f"{name} overlap at {current:#x}")
    merged.extend(data)
    parts.append({
        "file": name,
        "address": addr,
        "size": len(data),
        "md5": md5(data),
        "sha256": sha256(data),
    })

merged_path = prebuilt / "wdeck-ili9488-tft-wifi.bin"
merged_path.write_bytes(merged)
manifest = {
    "chip": "ESP32",
    "board": "ESP32 DevKit",
    "variant": "ILI9488-TFT",
    "display": "ILI9488 3.5\" TFT 480x320",
    "firmware": "Wdeck Wi-Fi + USB v2",
    "fqbn": "esp32:esp32:esp32:PartitionScheme=no_ota",
    "partition_scheme": "no_ota",
    "built": time.strftime("%Y-%m-%d"),
    "source_md5": md5(sketch.read_bytes()),
    "file": "wdeck-ili9488-tft-wifi.bin",
    "address": 0x1000,
    "size": len(merged),
    "md5": md5(bytes(merged)),
    "sha256": sha256(bytes(merged)),
    "preserve": {
        "nvs_offset": 0x9000,
        "nvs_size": 0x5000,
        "note": "Flash the listed segments, not a 0xFF-padded merged image, to keep NVS, LittleFS pictures and touch calibration.",
    },
    "segments": parts,
}
(prebuilt / "manifest.json").write_text(json.dumps(manifest, indent=2) + "\n")
print(f"Wrote {merged_path} ({len(merged)} bytes, md5 {manifest['md5']})")
PY

echo "Prebuilt firmware is in $PREBUILT"
