# Wdeck changes to TFT_eSPI 2.5.43

This copy ships with the app, and the flasher compiles against it (`arduino-cli compile --library`),
not against whatever TFT_eSPI the user has in `Documents\Arduino\libraries`. Before each build the
flasher copies it to a temporary folder and writes the board's driver and pins into that copy's
`User_Setup.h`. The file here stays as the library ships it.

Source: TFT_eSPI-2.5.43.zip from the Arduino library index
(sha256 277a05b523f839e37309fc4de4dfcf0910d4eb0895b7335d10f4940aaf8e17fc), with examples/, docs/,
Tools/ and README.txt removed.

## Patches

1. `Processors/TFT_eSPI_ESP32.h`: defines `VSPI_HOST` / `HSPI_HOST` as `SPI3_HOST` / `SPI2_HOST`
   when the core lacks them. arduino-esp32 4.0.0 (ESP-IDF 5.5) removed these aliases, so
   `TFT_eSPI_ESP32.c:40` (`spi_host_device_t spi_host = VSPI_HOST;`) no longer compiled.
   This patch is only a safety net: the app pins exactly esp32:esp32 3.3.12 (`ESP32_CORE_VERSION`)
   and replaces any other installed core, 4.x included, before flashing.

## Checked on core 4.0.0 vs 3.3.12 (2026-11-25)

The ESP32 and ESP32-S3 drivers write to SPI and GPIO registers directly. A probe sketch compared
every register address and bit macro they use (`SPI_CMD_REG`, `SPI_USER_REG`, `SPI_W0..W15_REG`,
`SPI_MOSI_DLEN_REG` / `SPI_MS_DLEN_REG`, `SPI_DMA_CONF_REG`, `SPI_USR*`, `SPI_DOUTDIN`,
`SPI_CK_OUT_EDGE`, `SPI_UPDATE`, `gpio_dev_t` `out_w1ts` / `out_w1tc` / `out1_w1ts` offsets, the
`VSPI` / `HSPI` / `FSPI` numbers, and the `GPIO` / `SPI3` linker addresses). All of them are the
same on both cores. The missing aliases were the only difference. This was checked on paper and by
compiling; it has not been run on hardware with core 4.0.0.

## Updating

If you replace the library with a newer TFT_eSPI, apply the patch again (or drop it if upstream
fixed this), rerun the probe, and update `FIRMWARE_LIBRARIES` in `wdeck/__init__.py`.
