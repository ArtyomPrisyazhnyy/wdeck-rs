// Wdeck DIY 3.5" ILI9488 TFT (480x320) on a classic ESP32 DevKit.
// Pins follow the public Wdeck DIY wiring: shared SPI for the panel and XPT2046 touch.
// Leave the ILI9488 SDO/MISO pin disconnected; that controller does not tristate MISO.

#define USER_SETUP_INFO "Wdeck DIY ILI9488"

#define ILI9488_DRIVER

#define TFT_MISO 19  // Touch T_DO only
#define TFT_MOSI 23
#define TFT_SCLK 18
#define TFT_CS   15
#define TFT_DC    2
#define TFT_RST   4
#define TFT_BL   32
#define TOUCH_CS 21

#define LOAD_GLCD
#define LOAD_FONT2
#define LOAD_FONT4
#define LOAD_FONT6
#define LOAD_FONT7
#define LOAD_FONT8
#define LOAD_GFXFF
#define SMOOTH_FONT

#define SPI_FREQUENCY       27000000
#define SPI_READ_FREQUENCY  16000000
#define SPI_TOUCH_FREQUENCY  2500000
