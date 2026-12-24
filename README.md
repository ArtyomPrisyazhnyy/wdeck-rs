# wdeck-rs

Cross-platform (Windows + macOS) host application for the Wdeck DIY ESP32 macropad, built with **Tauri v2** (Rust backend in `src-tauri/`, static web UI in `ui/`).

## Develop

```sh
cd src-tauri
cargo test
cargo run            # or: cargo tauri dev
cargo tauri build    # release bundle
```

Requirements: Rust (stable, MSVC toolchain on Windows), Visual Studio Build Tools with the C++ workload on Windows, WebView2 Runtime (ships with Windows 11), Xcode Command Line Tools on macOS.

Agent rules: see [AGENTS.md](AGENTS.md).
