# AGENTS.md — wdeck-rs

Single source of truth for coding agents working in this repository (Grok Build / Cursor, Gemini in Antigravity, and others). Tool-specific rule files (`.cursor/rules/project.mdc`, `.agent/rules/project.md`) only point here; edit this file, not them.

## Project goal & stack

- **Goal:** a cross-platform (**Windows + macOS**) clone of the official **Wdeck App** (host software for the Wdeck DIY ESP32 touch macropad) that matches its UX and visuals and stays **100% compatible with the stock Wdeck ESP32 firmware**.
- **Stack:** **Tauri v2** + **Rust**.
  - `src-tauri/` — Rust backend: Tauri commands (IPC), `protocol/` (Wdeck Serial v2), `platform/` (OS integration), `device.rs` (port listing / probe), `transport.rs` (USB Serial and Wi-Fi TCP), `state.rs` (profile JSON).
  - `firmware/` — ESP32 sketch (`wdeck_firmware.ino`) with USB Serial v2 plus optional Wi-Fi TCP. Prebuilt ILI9488 images live in `firmware/prebuilt/` and are flashed from the app with the `espflash` crate (`src-tauri/src/firmware.rs`).
  - `ui/` — static front-end (plain HTML/CSS/JS, no bundler). `tauri.conf.json` uses `frontendDist: "../ui"`, so there is no Node build step.
- The previous GPUI skeleton was replaced by Tauri v2; do not reintroduce GPUI.

## ESP32 Serial v2 protocol invariants

Source of truth for the wire format is the stock firmware (`wdeck_firmware.ino`) shipped with the official app. Keep `src-tauri/src/protocol/` consistent with it.

- **USB Serial** (UART bridge such as CP210x/CH340 on classic ESP32, USB CDC on S2/S3) is the stock transport. **Never use `hidapi`** or USB HID. Optional **Wi-Fi TCP** (`wdeck.local:8765`, `WIFI_SET` / `WIFI_STATUS` / `WIFI_CLEAR`) speaks the same Serial v2 lines; USB must stay usable while Wi-Fi connects.
- **Default baud is `250000`.** The device boots at 250000 and falls back to it after sleep.
- `BAUD:<rate>` switches speed (115200, 250000, 500000, 921600, 1000000, 2000000). After sending it the host must reopen at the new rate and send **`PING` within 3 s**, otherwise the firmware reverts.
- **Keepalive < 10 s:** the firmware sleeps and resets to 250000 baud after 10 s without host traffic. Send something (e.g. `PING`) at least every ~5 s while connected.
- Lines are **`\n`-terminated** text in both directions; the firmware line buffer is `MAX_SERIAL_BUF = 4096`, so never send a line longer than that.
- Handshake: `PING` → `PONG_WDECK_DIY`; `CAPS` → capability line. Device events: `TOUCH:<id>`, `HOLD:<id>`, `REL:<id>` (actions fire on release), `REQ_IMG:<id>,<img_id>`.
- Drawing: `BTN:<id>,<RRGGBB>,<text>`, `BTN_IMG:<id>,<RRGGBB>,<img_id>,<text>`, `BTN_GIF:...`, `ALT:<button command>`, `LVL:<id>,<level|-1>,<muted>`, `BRIGHT:<0-255>`, `CLR`. Key ids are `0..=14` (5×3 grid).
- **Image upload is stop-and-wait `IMG_BIN:<img_id>,<size>,<crc32hex>`** followed by raw bytes in blocks (`ACK_IMG_BIN_OPEN:<block>`, `ACK_BIN:<total>`, `ACK_IMG_BIN_DONE`, `ERR_IMG_BIN:<reason>`). CRC-32 is the standard one (**polynomial `0xEDB88320`**, as in `crc32fast`).
- Image formats: **85×85 RGB565 little-endian** raw, **`WDR\x01` RLE** compressed, or GIF (played by the firmware). Keep these constraints when adding converters.
- Without a screen/touch panel the firmware boots into touch calibration; send **`CALIB_CANCEL`** over Serial to leave it (otherwise `IMG_BIN` answers `ERR_IMG_BIN:busy`).
- The official app may hold the COM port; handle "port busy" gracefully.
- Firmware flashing uses the ESP32 ROM bootloader over the same USB serial port. Disconnect any live Serial v2 session first. Default flashes write the program segments only (`0x1000`, `0x8000`, `0xE000`, `0x10000`) in one `write_bins_to_flash` session so NVS and LittleFS survive; a full erase is optional. Default flash baud is `115200`; `460800` is optional.

## Cross-platform rules

- Keep OS-specific logic isolated in `src-tauri/src/platform/windows.rs` and `src-tauri/src/platform/macos.rs`, behind the `PlatformBackend` trait in `platform/mod.rs`. Shared modules (`protocol`, `state`, `device`, Tauri commands) must not call Windows-only APIs.
- **Never break macOS compilation.** Guard platform code with `#[cfg(target_os = "...")]`; prefer cross-platform crates (`serialport` works on both).
- macOS specifics to plan for: global hotkeys / key simulation need **Accessibility** permission, some input capture needs **Input Monitoring**; volume via **CoreAudio**; controlling Spotify / Apple Music via **AppleScript**; launching via `open`/`NSWorkspace`. Windows equivalents: `SendInput`, WASAPI / Core Audio, `ShellExecuteW`, SMTC.
- Serial port names differ: `COM6` on Windows, `/dev/cu.usbserial-*` / `/dev/cu.usbmodem*` on macOS.

## UI parity & legal hygiene

- Match the official Wdeck App's visual tokens and layout (palette, typography Archivo / JetBrains Mono, rail + actions panel + dotted canvas + 5×3 deck + bottom inspector) **in original code**.
- **Never copy proprietary or bundled binaries, fonts, icons, images, or verbatim source files** from the installed Wdeck `_internal` folder into this repository. Use them only as a read-only reference. Fonts bundled in `ui/fonts/` come from the upstream OFL releases.
- Profile compatibility: keep reading/writing the official config shape (`config.json`: pages keyed by name, keys `"0".."14"` with `type`, `color`, `title`, `value`, `_`-prefixed settings). This app stores its own copy under its app config dir and only reads the official `Wdeck/config.json` on first start.

## Verification & git hygiene

- Before finishing any change, run in `src-tauri/`:
  - `cargo test`
  - `cargo check`
  - and `cargo build` when the change affects the app build.
- Frontend changes: open `ui/` logic carefully; there is no bundler, so syntax errors only show at runtime — check the webview console.
- Keep `target/`, `src-tauri/gen/`, logs and local config untracked (see `.gitignore`).
- Make small, focused commits with clear messages. Do not push unless the owner asks.
