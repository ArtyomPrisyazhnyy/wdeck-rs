# Firmware

The firmware runs on the ESP32, draws the keys, reads the touch screen, and talks to the host over **USB Serial v2** or **Wi-Fi TCP**. USB Serial stays available even while Wi-Fi is connecting, so you can always provision or recover the board over the cable.

## Install

You can flash a prebuilt image, or compile this folder yourself.

| Way | How |
|---|---|
| wdeck-rs | Open **Devices** or **Firmware**, pick the USB serial port, press **Flash ESP32**. The app ships a prebuilt ILI9488 image and talks to the ROM bootloader itself, so the PC does not need Python, `esptool` or `arduino-cli`. |
| Web flasher | Chrome, Edge or Opera: https://w-deck.com/flash. Pick your display, connect, install. The stock image has no Wi-Fi TCP server. |
| This repository | Run `firmware/build.sh` to regenerate `firmware/prebuilt/`, or compile `firmware/wdeck_firmware.ino` as described below, then flash over USB. |

If the flasher stops at "Connecting...", hold the BOOT button on the ESP32 while you press Install. If no port appears, try another cable or install the CP210x or CH340 driver.

## Build environment

### Board

| Setting | Value |
|---|---|
| Board package | esp32 by Espressif Systems, version 3.x (2.x cores do not compile) |
| Board | ESP32 Dev Module (`esp32:esp32:esp32`) |
| Partition scheme | No OTA (2MB APP / 2MB SPIFFS), `PartitionScheme=no_ota` |
| Upload speed | 115200 |

The partition scheme matters: another layout moves the picture storage and clears the pictures and the touch calibration on the deck.

Classic ESP32-WROOM-DA boards can also use `esp32:esp32:esp32da`. The protocol and Wi-Fi server are the same.

### Arduino libraries

| Library | Version | Author | Used for | Link |
|---|---|---|---|---|
| TFT_eSPI | 2.5.43 | Bodmer | Display driver and touch (XPT2046) | https://github.com/Bodmer/TFT_eSPI |
| AnimatedGIF | 2.2.0 | Larry Bank | Animated GIF keys | https://github.com/bitbank2/AnimatedGIF |
| WiFi, ESPmDNS, Preferences, SPI, FS, LittleFS | bundled | Espressif | Wi-Fi TCP, mDNS, credential storage, picture storage | part of the esp32 core |

### TFT_eSPI setup

Pins and driver for the DIY build: [User_Setup.h](User_Setup.h)

Copy `User_Setup.h` over the file of the same name in the installed TFT_eSPI library folder (Arduino: `Documents/Arduino/libraries/TFT_eSPI/User_Setup.h`). `User_Setup_Select.h` in that library already includes `User_Setup.h`.

If you replace TFT_eSPI with a newer release, re-apply [WDECK_PATCHES.md](WDECK_PATCHES.md).

### Smaller displays

- 320 x 240 panels (ILI9341, ST7789) use a smaller key grid. Patch `BTN_W` / `GAP` / `OFFSET_*` in `wdeck_firmware.ino` the same way the official app does.
- IPS panels need colour inversion (`TFT_INVERSION_ON` in `User_Setup.h`).

## Compile and flash

### Arduino IDE

1. Install **esp32 by Espressif Systems** 3.x from Boards Manager.
2. Install **TFT_eSPI 2.5.43** and **AnimatedGIF 2.2.0** from Library Manager.
3. Copy `firmware/User_Setup.h` into the TFT_eSPI library folder, replacing the stock file.
4. Open `firmware/wdeck_firmware.ino`.
5. Tools → Board → ESP32 Arduino → **ESP32 Dev Module**.
6. Tools → Partition Scheme → **No OTA (2MB APP/2MB SPIFFS)**.
7. Select the USB serial port and press Upload. Hold BOOT if the chip does not enter the bootloader.

Optional compile-time Wi-Fi defaults (the board still accepts `WIFI_SET` later):

```cpp
#define WDECK_WIFI_SSID "YourNetwork"
#define WDECK_WIFI_PASS "YourPassword"
#define WDECK_WIFI_PORT 8765
```

Put those lines at the top of `wdeck_firmware.ino` before compiling, or leave the empty defaults and provision over USB.

### Prebuilt image

`firmware/build.sh` installs the ESP32 core and libraries if needed, copies `User_Setup.h` into TFT_eSPI, compiles the sketch, and writes:

- `firmware/prebuilt/wdeck-ili9488-tft-wifi.bin` — merged program image starting at `0x1000`
- `firmware/prebuilt/{bootloader,partitions,boot_app0,app}.bin` — the segments the app actually writes
- `firmware/prebuilt/manifest.json` — version, size, MD5/SHA-256 and build date

The in-app flasher writes those segments and leaves NVS (`0x9000`) plus LittleFS pictures (`0x210000`) in place unless **Erase entire flash** is ticked.

### arduino-cli

```sh
firmware/build.sh

# or compile the sketch yourself:
arduino-cli core update-index
arduino-cli core install esp32:esp32
arduino-cli lib install "TFT_eSPI@2.5.43" "AnimatedGIF@2.2.0"

# Point TFT_eSPI at the DIY pins (adjust the library path for your OS)
cp firmware/User_Setup.h ~/Arduino/libraries/TFT_eSPI/User_Setup.h

arduino-cli compile --fqbn esp32:esp32:esp32:PartitionScheme=no_ota firmware
arduino-cli upload -p /dev/cu.usbserial-0001 --fqbn esp32:esp32:esp32:PartitionScheme=no_ota firmware
```

On Windows the port looks like `COM6`. On Linux it is usually `/dev/ttyUSB0`.

## USB Serial v2 (unchanged)

The host still talks newline-terminated text at **250000** baud:

- Handshake: `PING` → `PONG_WDECK_DIY`, then `CAPS`
- Drawing: `BTN:`, `BTN_IMG:`, `BTN_GIF:`, `ALT:`, `LVL:`, `BRIGHT:`, `CLR`
- Images: stop-and-wait `IMG_BIN:<id>,<size>,<crc32hex>` with CRC-32 polynomial `0xEDB88320`
- Touch: `TOUCH:<id>`, `HOLD:<id>`, `REL:<id>`
- Headless boards: `CALIB_CANCEL`
- Keepalive at least every ~5 s (`PING`); the firmware sleeps after 10 s without host traffic

`BAUD:<rate>` still switches the UART speed. A TCP client does not use baud; the firmware answers `ACK_BAUD:native`.

## Wi-Fi setup

The ESP32 joins your LAN as a station and listens for the same Serial v2 protocol on TCP port **8765** (`setNoDelay`). USB Serial keeps working at the same time.

1. Flash the firmware and connect the deck over USB.
2. In `wdeck-rs`, open **Devices**, connect the USB port, enter the Wi-Fi SSID and password, and press **Save / Provision**.
3. The deck stores the credentials in NVS and replies with `WIFI_OK:<ip>:<port>` (or `WIFI_ERR:<reason>`).
4. Disconnect USB if you want, then connect over Wi-Fi with `wdeck.local:8765` or `<ip>:8765`.

When Wi-Fi is up, the waiting / sleep screen shows the IP and port. mDNS advertises `wdeck.local` and `_wdeck._tcp`.

### USB / TCP commands

| Command | Reply |
|---|---|
| `WIFI_SET:<ssid>\t<password>` | `WIFI_OK:<ip>:<port>` or `WIFI_ERR:<reason>` |
| `WIFI_STATUS` | `WIFI_STATE:CONNECTED:<ip>:<port>:<ssid>`, `WIFI_STATE:CONNECTING`, or `WIFI_STATE:DISCONNECTED` |
| `WIFI_CLEAR` | `WIFI_OK:CLEARED` |

`WIFI_SET` may also take an optional third tab-separated field for the TCP port. Association is retried in the background and never blocks USB Serial.

## Thanks and licenses

The firmware is built on [TFT_eSPI](https://github.com/Bodmer/TFT_eSPI) by Bodmer (FreeBSD / MIT) and [AnimatedGIF](https://github.com/bitbank2/AnimatedGIF) by Larry Bank (Apache 2.0). Their licenses apply to those libraries. The Wdeck firmware itself is free to use.

`User_Setup.h` in this folder is configuration only.
