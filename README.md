# wdeck-rs

Cross-platform (Windows + macOS) host application for the Wdeck DIY ESP32 macropad, built with **Tauri v2** (Rust backend in `src-tauri/`, static web UI in `ui/`).

The app speaks the stock Wdeck Serial v2 protocol: USB serial at 250000 baud, `PING`/`CAPS`, `CALIB_CANCEL` for a headless ESP32, stop-and-wait `IMG_BIN` uploads, and the full key action set (folders, multi-action, toggle, long press, hotkeys, launch, website/webhook, system/media, app mixer, OBS, Home Assistant, Discord, scripts).

## Develop

```sh
cd src-tauri
cargo test
cargo check
cargo run            # or: cargo tauri dev
cargo tauri build    # release bundle
```

Requirements: Rust (stable, MSVC toolchain on Windows), Visual Studio Build Tools with the C++ workload on Windows, WebView2 Runtime (ships with Windows 11), Xcode Command Line Tools on macOS.

## Test with a deck

1. Close the official Wdeck app and any serial monitor so the COM / `cu.*` port is free.
2. Start `wdeck-rs`. Auto-connect prefers CP210x / CH340 / FTDI / ESP32 USB ports (for example `COM6` on Windows or `/dev/cu.usbserial-*` on macOS).
3. If the ESP32 has no display attached it boots into touch calibration. Leave **Cancel calibration on connect** enabled, or press **CALIB_CANCEL** in the device panel.
4. Assign keys in the editor. The deck is redrawn over serial; pictures are uploaded once and reused on page switches.

macOS needs Accessibility permission for hotkey injection.

Agent rules: see [AGENTS.md](AGENTS.md).
