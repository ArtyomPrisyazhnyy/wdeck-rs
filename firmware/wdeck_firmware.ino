// Wdeck DIY firmware.
// Flashed by the desktop app (wdeck.py -> /api/flash); the app patches the BTN_* / GAP /
// OFFSET_* defines below for 52 px panels, so keep those lines exactly in this form.
#include <FS.h>
#include <SPI.h>
#include <SPIFFS.h>    // only to migrate the touch calibration from older firmware
#include <LittleFS.h>
#include <TFT_eSPI.h>
#include <AnimatedGIF.h>
#include <esp_task_wdt.h>
#include <esp_heap_caps.h>
#include <WiFi.h>
#include <WiFiServer.h>
#include <WiFiClient.h>
#include <ESPmDNS.h>
#include <Preferences.h>
#include <new>
#if __has_include(<esp_arduino_version.h>)
#include <esp_arduino_version.h>
#endif

// The backlight uses the LEDC API of the esp32 core 3.x (ledcAttach / ledcWrite by pin); older
// cores only have ledcSetup / ledcAttachPin and would fail further down with a cryptic error.
#if !defined(ESP_ARDUINO_VERSION_MAJOR) || ESP_ARDUINO_VERSION_MAJOR < 3
#error "Wdeck firmware needs the esp32:esp32 board core 3.x or newer (Boards Manager / arduino-cli core upgrade esp32:esp32)"
#endif

#if defined(ARDUINO_USB_MODE) && (ARDUINO_USB_MODE == 0)
#include "USB.h"  // TinyUSB (USB-OTG mode on S2/S3) - lets us set the device name
#endif

// Image storage. LittleFS writes much faster than SPIFFS and has no long garbage-collection
// stalls; the partition (label "spiffs") is reformatted once, keeping the touch calibration.
#define FSYS LittleFS

TFT_eSPI tft = TFT_eSPI();

#ifdef WDECK_TOUCH_SCLK
// Boards whose XPT2046 touch has pins of its own instead of the display's SPI bus (the 2.8" CYD,
// ESP32-2432S028R; the app sets WDECK_TOUCH_* in User_Setup.h and leaves TOUCH_CS out). TFT_eSPI
// only reads a touch on its own bus, so it is read here by bit-banging, with the same raw values,
// calibration layout and getTouch() filtering as TFT_eSPI - the calibration guide works unchanged.
class SeparateTouch {
 public:
  void begin() {
    pinMode(WDECK_TOUCH_CS, OUTPUT);
    digitalWrite(WDECK_TOUCH_CS, HIGH);
    pinMode(WDECK_TOUCH_SCLK, OUTPUT);
    digitalWrite(WDECK_TOUCH_SCLK, LOW);
    pinMode(WDECK_TOUCH_MOSI, OUTPUT);
    pinMode(WDECK_TOUCH_MISO, INPUT);
  }

  void getTouchRaw(uint16_t *x, uint16_t *y) {
    select(true);
    // as TFT_eSPI: four conversions each, the last one kept
    xfer(0xd0); xfer(0); xfer(0xd0); xfer(0); xfer(0xd0); xfer(0); xfer(0xd0);
    uint16_t tmp = xfer(0) << 5;
    tmp |= 0x1f & (xfer(0x90) >> 3);
    *x = tmp;
    xfer(0); xfer(0x90); xfer(0); xfer(0x90); xfer(0); xfer(0x90);
    tmp = xfer(0) << 5;
    tmp |= 0x1f & (xfer(0) >> 3);
    *y = tmp;
    select(false);
  }

  uint16_t getTouchRawZ() {
    select(true);
    int16_t tz = 0xFFF;
    xfer(0xb0);
    tz += xfer16(0xc0) >> 3;
    tz -= xfer16(0x00) >> 3;
    select(false);
    if (tz == 4095) tz = 0;
    return (uint16_t)tz;
  }

  void setTouch(uint16_t *p) {
    x0 = p[0] ? p[0] : 1; x1 = p[1] ? p[1] : 1;
    y0 = p[2] ? p[2] : 1; y1 = p[3] ? p[3] : 1;
    rotate = p[4] & 0x01; invertX = p[4] & 0x02; invertY = p[4] & 0x04;
  }

  uint8_t getTouch(uint16_t *x, uint16_t *y, uint16_t threshold = 600) {
    uint16_t xt, yt;
    if (threshold < 20) threshold = 20;
    if (pressTime > millis()) threshold = 20;
    uint8_t valid = 0;
    for (uint8_t n = 0; n < 5; n++)
      if (validTouch(&xt, &yt, threshold)) valid++;
    if (valid < 1) { pressTime = 0; return false; }
    pressTime = millis() + 50;
    int32_t w = tft.width(), h = tft.height(), xx, yy;
    xx = (int32_t)((rotate ? yt : xt) - x0) * w / x1;
    yy = (int32_t)((rotate ? xt : yt) - y0) * h / y1;
    if (invertX) xx = w - xx;
    if (invertY) yy = h - yy;
    if (xx < 0 || yy < 0 || xx >= w || yy >= h) return false;
    *x = xx;
    *y = yy;
    return valid;
  }

 private:
  uint16_t x0 = 300, x1 = 3600, y0 = 300, y1 = 3600;
  bool rotate = false, invertX = false, invertY = false;
  uint32_t pressTime = 0;

  void select(bool on) { digitalWrite(WDECK_TOUCH_CS, on ? LOW : HIGH); }

  uint8_t xfer(uint8_t out) {  // SPI mode 0, MSB first, well under the XPT2046's 2.5 MHz
    uint8_t in = 0;
    for (int i = 7; i >= 0; i--) {
      digitalWrite(WDECK_TOUCH_MOSI, (out >> i) & 1);
      delayMicroseconds(1);
      digitalWrite(WDECK_TOUCH_SCLK, HIGH);
      in = (in << 1) | digitalRead(WDECK_TOUCH_MISO);
      delayMicroseconds(1);
      digitalWrite(WDECK_TOUCH_SCLK, LOW);
    }
    return in;
  }
  uint16_t xfer16(uint16_t out) { uint16_t hi = xfer(out >> 8); return (hi << 8) | xfer(out & 0xff); }

  bool validTouch(uint16_t *x, uint16_t *y, uint16_t threshold) {
    uint16_t xa, ya, xb, yb, z1 = 1, z2 = 0;
    while (z1 > z2) { z2 = z1; z1 = getTouchRawZ(); delay(1); }  // wait for the pressure to settle
    if (z1 <= threshold) return false;
    getTouchRaw(&xa, &ya);
    delay(1);
    if (getTouchRawZ() <= threshold) return false;
    delay(2);
    getTouchRaw(&xb, &yb);
    if (abs((int)xa - (int)xb) > 20 || abs((int)ya - (int)yb) > 20) return false;
    *x = xa;
    *y = ya;
    return true;
  }
};
SeparateTouch touch;
#else
TFT_eSPI &touch = tft;  // the touch sits on the display's bus and TFT_eSPI reads it
#endif
TFT_eSprite cellSpr = TFT_eSprite(&tft);  // off-screen cell: buttons are pushed in one go, no flicker
bool cellSprReady = false;
#define CALIBRATION_FILE "/TouchCalData"

// --- MODEL / LAYOUT SELECTION ---
// wdeck/__init__.py's flash_firmware() sets these two defines from the target device's stored
// model before compiling (a text patch, the same way it already patches BTN_W/GAP/OFFSET_* for
// smaller panels below) - so keep both lines exactly in this form. Building straight from the
// Arduino IDE without going through the app falls back to the plain 15-key DIY layout.
#ifndef WDECK_MODEL
#define WDECK_MODEL "diy"  // diy | wireless | l | mini - reported over CAPS: and, together with WDECK_L /
#endif                     // WDECK_MINI, over PING (PONG_WDECK_DIY / PONG_WDECK / PONG_WDECK_L / _MINI)
#ifndef WDECK_L
#define WDECK_L 0          // 1 selects the Wdeck L layout below: 30 keys, six columns, five rows
#endif
#ifndef WDECK_MINI
#define WDECK_MINI 0       // 1 selects the Wdeck Mini layout (2.4" display board): 12 keys, 4 x 3
#endif

// --- KONFIGURACE ---
// Wdeck L's 30 keys are wired as two separate 3-column x 5-row panels placed side by side (see
// wdeck/devices.py DEVICE_SPECS["l"]: cols=6, rows=5, displays=2). This firmware lays the 6x5
// grid out as one continuous virtual canvas (below) exactly like the 5x3 one, and draws it on the
// single TFT_eSPI `tft` object and reads touch from the single tft.getTouch() call above - that
// is only correct if Wdeck L is in fact one continuous panel/touch surface behind the bezel.
//
// TODO(Wdeck L hardware): if the real board instead has TWO physically separate display and/or
// touch controller chips, this firmware does not yet route drawing/touch to the right one and
// must not be flashed to real L hardware before that is added. Finishing it needs answers to:
//   1. One ESP32 driving two separate display modules, or two independent boards?
//   2. If one ESP32: what CS pin selects the second display, and does it have its own DC/RST or
//      share the first panel's?
//   3. Do both panels share one SPI bus (only CS differs), or two separate SPI peripherals?
//   4. Is there a second TOUCH_CS for a second touch controller, or is only one panel touch
//      capable?
//   5. Which physical panel (left/right) corresponds to columns 0-2 vs columns 3-5?
// See the accompanying report for how these turn into a second TFT_eSPI instance and a
// col-based routing helper once known.
#if WDECK_L
#define GRID_COLS 6
#define GRID_ROWS 5
#elif WDECK_MINI
#define GRID_COLS 4
#define GRID_ROWS 3
#else
#define GRID_COLS 5
#define GRID_ROWS 3
#endif
#define BTN_W 85
#define BTN_H 85
#define BTN_R 16
#define GAP 10
#define OFFSET_X 10
#define OFFSET_Y 20
#define BTN_COUNT (GRID_COLS * GRID_ROWS)
#define GRID_W (GRID_COLS * (BTN_W + GAP) - GAP)
#define GRID_H (GRID_ROWS * (BTN_H + GAP) - GAP)

// Where the grid starts. The app can nudge it (GRIDOFF:dx,dy) so the keys line up with the
// plastic bezel in front of the display; the firmware keeps the whole grid on the screen.
int gridOffsetX = OFFSET_X;
int gridOffsetY = OFFSET_Y;

#ifndef TFT_BL
  // Normally the app writes the pin into TFT_eSPI's User_Setup.h; this is only a fallback.
  #if CONFIG_IDF_TARGET_ESP32S3
    #define TFT_BL 21
  #else
    #define TFT_BL 32
  #endif
#endif

// --- PROTOCOL ---
// v1: text commands + hex image upload (IMG_BEGIN / IMG_DAT / IMG_END), still supported.
// v2: CAPS handshake, BAUD negotiation, binary image upload (IMG_BIN).
//
// Classic ESP32 UART note: the UART interrupt is not in IRAM, so it cannot run while flash is
// being written, and the 128-byte hardware FIFO overflows within milliseconds. Uploads are
// therefore stop-and-wait: a block is received into RAM (no flash access meanwhile), written,
// and only then acknowledged - the app sends nothing while we write.
#define FW_PROTO 2
#define DEFAULT_BAUD 250000        // the app probes this rate first
#define BIN_BLOCK 16384            // received into RAM, then written in one go (<= RX ring buffer)
#define RX_FIFO_IRQ_BYTES 32       // raise the RX interrupt early: 96 bytes of FIFO headroom
#define MAX_UPLOAD (512 * 1024)
#define BIN_TMP "/upl.tmp"

// Serial buffer
String inputBuffer = "";
#define MAX_SERIAL_BUF 4096

// --- Host transport: USB Serial and Wi-Fi TCP speak the same Serial v2 protocol ---
#ifndef WDECK_WIFI_SSID
#define WDECK_WIFI_SSID ""
#endif
#ifndef WDECK_WIFI_PASS
#define WDECK_WIFI_PASS ""
#endif
#ifndef WDECK_WIFI_PORT
#define WDECK_WIFI_PORT 8765
#endif

enum HostChan { HOST_USB = 0, HOST_TCP = 1 };

WiFiServer wifiServer(WDECK_WIFI_PORT);
WiFiClient wifiClient;
Preferences wifiPrefs;
String wifiSsid;
String wifiPass;
uint16_t wifiPort = WDECK_WIFI_PORT;
bool wifiWanted = false;
bool wifiConnecting = false;
bool wifiServerUp = false;
bool mdnsUp = false;
unsigned long wifiLastAttempt = 0;
HostChan hostRx = HOST_USB;
HostChan hostReply = HOST_USB;
HostChan binChan = HOST_USB;
String tcpInputBuffer = "";
String lastWifiScreen = "";

class HostLink : public Print {
 public:
  size_t write(uint8_t c) override { return write(&c, 1); }
  size_t write(const uint8_t *buffer, size_t size) override {
    if (hostReply == HOST_TCP && wifiClient && wifiClient.connected()) {
      return wifiClient.write(buffer, size);
    }
    return Serial.write(buffer, size);
  }
  int available() {
    if (hostRx == HOST_TCP) return (wifiClient && wifiClient.connected()) ? wifiClient.available() : 0;
    return Serial.available();
  }
  int read() {
    if (hostRx == HOST_TCP) return (wifiClient && wifiClient.connected()) ? wifiClient.read() : -1;
    return Serial.read();
  }
  size_t readBytes(char *buffer, size_t length) {
    if (hostRx == HOST_TCP) {
      return (wifiClient && wifiClient.connected()) ? wifiClient.readBytes(buffer, length) : 0;
    }
    return Serial.readBytes(buffer, length);
  }
  void flush() {
    if (hostReply == HOST_TCP && wifiClient && wifiClient.connected()) wifiClient.flush();
    else Serial.flush();
  }
};
HostLink Host;

// Arduino inserts generated prototypes before the first function. These types are
// used in later signatures, so they must be visible before hostUse().
struct CalParams;
struct KeyImage;

void hostUse(HostChan chan) {
  hostRx = chan;
  hostReply = chan;
}

void hostUseEvents() {
  hostReply = (wifiClient && wifiClient.connected()) ? HOST_TCP : HOST_USB;
}


// Grid State Buffer
struct GridItem {
  String type;
  String text;
  String img_id;
  uint16_t color;
  bool needsDraw = false;
  bool isMissing = false;
  int8_t level = -1;        // volume bar 0..100, -1 = no bar (LVL command)
  bool levelMuted = false;
};

GridItem grid[BTN_COUNT];

// Touch calibration result in the TFT_eSPI layout (see full_calibrate_process)
struct CalParams { uint16_t x0, x1, y0, y1, flags; };
GridItem altItem[BTN_COUNT];  // other look of toggle buttons (ALT command)
bool hasAlt[BTN_COUNT];

// Compressed key pictures. A static key is BTN_W x BTN_H RGB565 - 14450 bytes at 85 px - and key
// icons are mostly flat colour, so the app may send a run-length coded file instead and fit
// several times as many pictures in the same flash. One control byte carries either a repeat
// (2..129 copies of the pixel that follows) or a literal run (1..128 pixels that follow), so a
// photo-like key barely grows while a flat one shrinks to a twentieth. The app only sends this
// form when it really came out smaller, so a picture that gains nothing still arrives raw.
// (This lives up here because the sketch's generated prototypes are put before the first
// function, and they mention the type.)
#define KEY_RLE_MAGIC0 'W'
#define KEY_RLE_MAGIC1 'D'
#define KEY_RLE_MAGIC2 'R'
#define KEY_RLE_VERSION 1
#define KEY_RLE_HEADER 8   // magic, version, width, height - the size tells a picture made for
                           // another panel apart, the job the raw length check has always done
#define KEY_RLE_BUF 128    // read window over the file, so one flash read serves many tokens

// A key picture being read, raw or compressed. Everything the decoder needs sits here, so it
// runs in one pass over the file with nothing allocated and nothing kept between calls.
struct KeyImage {
  fs::File f;
  bool compressed;
  bool bad;            // ran out of file or the stream is damaged: give up and ask for it again
  uint16_t pending;    // pixels still owed by the token being decoded
  uint16_t value;      // their colour (repeat tokens)
  bool literal;        // the pending pixels each carry their own colour
  uint16_t have, pos;  // bytes waiting in buf
  uint8_t buf[KEY_RLE_BUF];
};

int currentProgress = 0;
unsigned long lastCommTime = 0;
bool isSleeping = false;
bool inDiagnosticMode = false;

// Line rate (UART bridges only; native USB ignores it)
long currentBaud = DEFAULT_BAUD;
long previousBaud = DEFAULT_BAUD;
unsigned long baudProbationStart = 0;  // non-zero until the app confirms the new rate with PING

// Receive errors reported by the UART driver (overflow = the line rate is too fast for this board)
volatile uint16_t uartErrors = 0;

// Touch feedback: the touched cell's border lights up immediately, without waiting for the PC
int pressedId = -1;
unsigned long lastTouchAt = 0;
// Resistive panels lose the touch for a moment while a finger rests on a key (and while the
// screen is redrawn), so a gap shorter than this is not a release - otherwise one long press
// would arrive as a burst of short ones and never turn into HOLD
#define RELEASE_DEBOUNCE_MS 180
// Once a key repeats (volume), even longer gaps are tolerated: the finger is clearly resting
#define HOLD_RELEASE_DEBOUNCE_MS 350
// A reading on another key only moves the press there after this many readings in a row,
// so a finger resting between two keys doesn't jump back and forth
#define KEY_SWITCH_READS 3
int candidateId = -1;
int candidateReads = 0;
// Holding a finger on a key repeats it (HOLD:<id>), e.g. volume keeps changing
unsigned long pressStartAt = 0;
unsigned long lastHoldAt = 0;
#define HOLD_DELAY_MS 400
#define HOLD_REPEAT_MS 120

// Backlight PWM set by the app (BRIGHT:<0-255>); waking from sleep restores it
// Backlight. 12-bit PWM with a curve: the eye sees the dark end far more finely, so a plain
// duty cycle makes the lower half of the slider do everything and the upper half almost nothing.
// Changes slide to their new value instead of jumping (also when going to sleep and waking up).
#define BL_PWM_BITS 12
#define BL_PWM_TOP 4095
#define BL_MIN_DUTY 14           // the darkest setting still lights the panel
#define BL_STEP_MS 4             // one step of the slide
bool touchDebug = false;         // TOUCHDBG:1 makes every touch report its raw position
int backlightLevel = 255;        // what the app asked for, kept while the deck sleeps
int backlightTarget = 255;       // where the slide is heading (0 while asleep)
int backlightShown = -1;         // what the panel is lit with right now
unsigned long blNextStep = 0;

uint16_t blDuty(int level) {
  level = constrain(level, 0, 255);
  if (level <= 0) return 0;
  uint16_t duty = (uint16_t)lroundf(powf(level / 255.0f, 2.0f) * BL_PWM_TOP);
  return duty < BL_MIN_DUTY ? BL_MIN_DUTY : duty;
}

void showBacklight(int level) {
  backlightShown = constrain(level, 0, 255);
  ledcWrite(TFT_BL, blDuty(backlightShown));
}

// Moves the backlight a little closer to its target; called from loop()
void serviceBacklight() {
  if (backlightShown == backlightTarget) return;
  unsigned long now = millis();
  if ((long)(now - blNextStep) < 0) return;
  blNextStep = now + BL_STEP_MS;
  int diff = backlightTarget - backlightShown;
  int step = abs(diff) / 6;                       // fast at first, gentle at the end
  if (step < 1) step = 1;
  showBacklight(backlightShown + (diff > 0 ? step : -step));
}

// Binary upload state (IMG_BIN)
uint8_t *binBuf = NULL;   // one block, allocated for the duration of an upload
size_t binBlock = 0;
size_t binRemaining = 0;  // > 0 while the payload is streaming in
size_t binFill = 0;
size_t binWritten = 0;
uint32_t binCrc = 0;
uint32_t binExpectedCrc = 0;
unsigned long binLastByte = 0;
String binImgId = "";
fs::File binFile;
unsigned long drainLastByte = 0;  // non-zero: discarding leftovers of an aborted upload
bool draining = false;

// Legacy hex upload state
fs::File uploadFile;
String uploadImgId = "";

#define IMG_BLOCK_ROWS 12
static uint16_t imgBlock[BTN_W * IMG_BLOCK_ROWS];

// Animated buttons (BTN_GIF). A decoder costs ~24 KB + a frame buffer, so one is kept only
// while this much RAM stays free for everything else; otherwise the first frame stays static.
#define GIF_INSET 3                   // drawn inside the 3px border
#define GIF_HEAP_RESERVE (60 * 1024)
AnimatedGIF *btnGif[BTN_COUNT];
unsigned long gifNextFrame[BTN_COUNT];
int16_t gifX[BTN_COUNT];
int16_t gifY[BTN_COUNT];
int16_t gifTextTop[BTN_COUNT];  // first cell row of the caption band; GIF frames stop above it (BTN_H = none)
int gifCursor = 0;

// Cell shape per row (filled by initCellShape): the outer rounded outline and the area inside
// the 3px border. The border is drawn as the solid band between them (no gaps in the corners,
// unlike three separate drawRoundRect rings) and GIF frames are clipped to the inside.
#define BORDER_W 3
int16_t outerL[BTN_H], outerR[BTN_H];
int16_t innerL[BTN_H], innerR[BTN_H];

// Volume bar: a vertical slider at the right edge inside the border, clear of the rounded corners
#define LVL_W (BTN_W >= 70 ? 6 : 4)
#define LVL_MARGIN (BTN_W >= 70 ? 4 : 2)
#define LVL_X0 (BTN_W - BORDER_W - LVL_MARGIN - LVL_W)
#define LVL_Y0 (BORDER_W + BTN_R / 2 + 2)
#define LVL_H (BTN_H - 2 * LVL_Y0)

void showLoadingScreen() {
  tft.fillScreen(TFT_BLACK);
  // Phase 1: Ultra-dim grid ghost (barely visible)
  for (int r = 0; r < GRID_ROWS; r++) {
    for (int c = 0; c < GRID_COLS; c++) {
      int bx = gridOffsetX + c * (BTN_W + GAP);
      int by = gridOffsetY + r * (BTN_H + GAP);
      tft.drawRoundRect(bx, by, BTN_W, BTN_H, 12, tft.color565(8, 8, 16));
    }
  }
}

void animateProgress(int targetPercent) {
  while (currentProgress < targetPercent) {
    currentProgress += 3; // Jump 3 steps per frame for speed
    if (currentProgress > targetPercent) currentProgress = targetPercent;
    int activeCount = (currentProgress * BTN_COUNT) / 100;
    if (activeCount > BTN_COUNT - 1) activeCount = BTN_COUNT - 1;

    // Only repaint the leading edge and the two behind it
    // to avoid flickering the whole grid every tick
    for (int i = (activeCount > 3 ? activeCount - 3 : 0); i <= activeCount; i++) {
      if (i >= BTN_COUNT) break;
      int c = i % GRID_COLS;
      int r = i / GRID_COLS;
      int bx = gridOffsetX + c * (BTN_W + GAP);
      int by = gridOffsetY + r * (BTN_H + GAP);

      int age = activeCount - i; // 0=leading, 1=just passed, 2=older...

      if (age == 0) {
        // --- Leading button: bright soft glow ---
        // Layered fills from outside in: dark -> mid -> bright core
        tft.fillRoundRect(bx+2, by+2, BTN_W-4, BTN_H-4, 10, tft.color565(0, 18, 42));
        tft.fillRoundRect(bx+10, by+10, BTN_W-20, BTN_H-20, 8, tft.color565(0, 40, 80));
        tft.fillRoundRect(bx+22, by+22, BTN_W-44, BTN_H-44, 6, tft.color565(0, 65, 120));
        // Borders: white outer, bright blue inner
        tft.drawRoundRect(bx, by, BTN_W, BTN_H, 12, TFT_WHITE);
        tft.drawRoundRect(bx+1, by+1, BTN_W-2, BTN_H-2, 11, tft.color565(80, 160, 255));
        tft.drawRoundRect(bx+2, by+2, BTN_W-4, BTN_H-4, 10, tft.color565(0, 100, 210));
      } else if (age == 1) {
        // --- Cool-down: mid blue ---
        tft.fillRoundRect(bx+2, by+2, BTN_W-4, BTN_H-4, 10, tft.color565(0, 10, 25));
        tft.drawRoundRect(bx, by, BTN_W, BTN_H, 12, tft.color565(0, 100, 200));
        tft.drawRoundRect(bx+1, by+1, BTN_W-2, BTN_H-2, 11, tft.color565(0, 65, 140));
      } else if (age == 2) {
        // --- Nearly settled: softer ---
        tft.fillRoundRect(bx+2, by+2, BTN_W-4, BTN_H-4, 10, tft.color565(0, 6, 15));
        tft.drawRoundRect(bx, by, BTN_W, BTN_H, 12, tft.color565(0, 55, 110));
      } else {
        // --- Settled: dim outline only ---
        tft.drawRoundRect(bx, by, BTN_W, BTN_H, 12, tft.color565(0, 35, 70));
      }
    }
    delay(6);
  }
}

// Helpers
uint16_t hex2rgb565(String hex) {
  long number = strtol(hex.c_str(), NULL, 16);
  return tft.color565((number >> 16) & 0xFF, (number >> 8) & 0xFF,
                      number & 0xFF);
}

// Standard CRC-32 (same as Python's zlib.crc32); chainable: crc = wdeckCrc32(crc, ...)
uint32_t wdeckCrc32(uint32_t crc, const uint8_t *data, size_t len) {
  crc = ~crc;
  while (len--) {
    crc ^= *data++;
    for (int k = 0; k < 8; k++) crc = (crc >> 1) ^ (0xEDB88320UL & (0UL - (crc & 1UL)));
  }
  return ~crc;
}

// --- GIF playback (AnimatedGIF, streamed from SPIFFS) ---

void *gifOpenFile(const char *fname, int32_t *pSize) {
  fs::File *f = new (std::nothrow) fs::File(FSYS.open(fname, "r"));
  if (!f) return NULL;
  if (!*f) {
    delete f;
    return NULL;
  }
  *pSize = (int32_t)f->size();
  return f;
}

void gifCloseFile(void *handle) {
  fs::File *f = (fs::File *)handle;
  if (f) {
    f->close();
    delete f;
  }
}

int32_t gifReadFile(GIFFILE *pFile, uint8_t *pBuf, int32_t iLen) {
  fs::File *f = (fs::File *)pFile->fHandle;
  int32_t n = iLen;
  if (pFile->iSize - pFile->iPos < n) n = pFile->iSize - pFile->iPos;
  if (n <= 0) return 0;
  n = (int32_t)f->read(pBuf, n);
  pFile->iPos = (int32_t)f->position();
  return n;
}

int32_t gifSeekFile(GIFFILE *pFile, int32_t iPosition) {
  fs::File *f = (fs::File *)pFile->fHandle;
  f->seek(iPosition);
  pFile->iPos = (int32_t)f->position();
  return pFile->iPos;
}

void *gifAlloc(uint32_t size) { return malloc(size); }
void gifFree(void *p) { free(p); }

// COOKED mode hands over finished RGB565 (big-endian) lines, transparency/disposal already applied
void gifDrawLine(GIFDRAW *pDraw) {
  int id = (int)(intptr_t)pDraw->pUser;
  int cellX = gridOffsetX + (id % GRID_COLS) * (BTN_W + GAP);
  int cellY = gridOffsetY + (id / GRID_COLS) * (BTN_H + GAP);
  int y = gifY[id] + pDraw->iY + pDraw->y;
  int row = y - cellY;
  if (row < 0 || row >= BTN_H || row >= gifTextTop[id]) return;

  // Clip the line to the inside of the rounded border (leaves its corner arcs untouched)
  int x = gifX[id] + pDraw->iX;
  int w = pDraw->iWidth;
  uint16_t *px = (uint16_t *)pDraw->pPixels;
  int minX = cellX + innerL[row];
  int maxX = cellX + innerR[row];
  // Keep off the volume bar (and its outline)
  if (grid[id].level >= 0 && maxX > cellX + LVL_X0 - 2) maxX = cellX + LVL_X0 - 2;
  if (x < minX) {
    px += minX - x;
    w -= minX - x;
    x = minX;
  }
  if (x + w - 1 > maxX) w = maxX - x + 1;
  if (w > 0) tft.pushImage(x, y, w, 1, px);
}

// Row spans of TFT_eSPI's fillRoundRect(ox, oy, w, h, r) - the same algorithm
// (fillRect + fillCircleHelper), so the frame lines up with the panel pixel for pixel
void addSpan(int16_t *L, int16_t *R, int row, int x, int len) {
  if (row < 0 || row >= BTN_H || len <= 0) return;
  if (x < L[row]) L[row] = x;
  if (x + len - 1 > R[row]) R[row] = x + len - 1;
}

void roundRectSpans(int ox, int oy, int w, int h, int r, int16_t *L, int16_t *R) {
  for (int i = 0; i < BTN_H; i++) {
    L[i] = 32767;
    R[i] = -1;  // L > R = empty row
  }
  for (int row = oy + r; row < oy + h - r; row++) addSpan(L, R, row, ox, w);
  for (int corner = 1; corner <= 2; corner++) {  // 1 = bottom corners, 2 = top corners
    int x0 = ox + r;
    int y0 = (corner == 1) ? oy + h - r - 1 : oy + r;
    int sgn = (corner == 1) ? 1 : -1;
    int rr = r, f = 1 - rr, ddF_x = 1, ddF_y = -rr - rr, y = 0;
    int delta = w - r - r;
    while (y < rr) {
      if (f >= 0) {
        addSpan(L, R, y0 + sgn * rr, x0 - y, y + y + delta);
        rr--;
        ddF_y += 2;
        f += ddF_y;
      }
      y++;
      ddF_x += 2;
      f += ddF_x;
      addSpan(L, R, y0 + sgn * y, x0 - rr, rr + rr + delta);
    }
  }
}

// Bar colour: the button's colour, or a light grey when that colour is too dark to read
uint16_t levelFillColor(uint16_t c) {
  int lum = ((c >> 11) & 31) * 2 + ((c >> 5) & 63) + (c & 31) * 2;  // 0..187
  return lum < 60 ? tft.color565(210, 210, 220) : c;
}

// Volume bar of button id drawn at cell origin (x, y). Empty and filled parts are painted
// side by side (no clear first), so level changes redraw without flicker.
void drawLevelBar(TFT_eSPI &g, int x, int y, int id) {
  int lv = grid[id].level;
  if (lv < 0) return;
  if (lv > 100) lv = 100;
  bool muted = grid[id].levelMuted;
  int bx = x + LVL_X0;
  int by = y + LVL_Y0;
  int fill = (LVL_H * lv + 50) / 100;
  // Dark outline keeps the bar readable over any image; red when muted
  g.drawRect(bx - 1, by - 1, LVL_W + 2, LVL_H + 2, muted ? tft.color565(232, 17, 35) : TFT_BLACK);
  if (LVL_H - fill > 0) g.fillRect(bx, by, LVL_W, LVL_H - fill, tft.color565(38, 38, 48));
  if (fill > 0) {
    uint16_t fc = muted ? tft.color565(110, 110, 120) : levelFillColor(grid[id].color);
    g.fillRect(bx, by + LVL_H - fill, LVL_W, fill, fc);
  }
}

void initCellShape() {
  roundRectSpans(0, 0, BTN_W, BTN_H, BTN_R, outerL, outerR);
  roundRectSpans(BORDER_W, BORDER_W, BTN_W - 2 * BORDER_W, BTN_H - 2 * BORDER_W, BTN_R - BORDER_W,
                 innerL, innerR);
}

// Solid 3px border: per row the span(s) between the outer outline and the inside.
// clearOutside also blacks out the corner pixels outside the outline (sprite rendering).
void drawCellFrame(TFT_eSPI &g, int x, int y, uint16_t color, bool clearOutside) {
  for (int row = 0; row < BTN_H; row++) {
    int oL = outerL[row], oR = outerR[row];
    if (oR < oL) {
      if (clearOutside) g.drawFastHLine(x, y + row, BTN_W, TFT_BLACK);
      continue;
    }
    if (clearOutside) {
      if (oL > 0) g.drawFastHLine(x, y + row, oL, TFT_BLACK);
      if (oR < BTN_W - 1) g.drawFastHLine(x + oR + 1, y + row, BTN_W - 1 - oR, TFT_BLACK);
    }
    int iL = innerL[row], iR = innerR[row];
    if (iR < iL) {
      g.drawFastHLine(x + oL, y + row, oR - oL + 1, color);  // top/bottom band
    } else {
      if (iL > oL) g.drawFastHLine(x + oL, y + row, iL - oL, color);
      if (oR > iR) g.drawFastHLine(x + iR + 1, y + row, oR - iR, color);
    }
  }
}

// Browsers show 0/10 ms frame delays as 100 ms; do the same so GIFs look identical
int gifDelay(int ms) { return ms < 20 ? 100 : ms; }

void stopGif(int id) {
  AnimatedGIF *g = btnGif[id];
  if (!g) return;
  btnGif[id] = NULL;
  g->freeFrameBuf(gifFree);
  g->close();
  delete g;
}

void stopAllGifs() {
  for (int i = 0; i < BTN_COUNT; i++) stopGif(i);
}

// Shows the button's GIF inside the cell at (cellX, cellY). Keeps the decoder for animation
// when RAM allows, otherwise leaves the first frame on screen. False = nothing could be shown.
bool startGif(int id, int cellX, int cellY) {
  stopGif(id);
  String fn = "/" + grid[id].img_id;
  if (!FSYS.exists(fn)) {
    Host.println("REQ_IMG:" + String(id) + "," + grid[id].img_id);
    return false;
  }
  AnimatedGIF *g = new (std::nothrow) AnimatedGIF;
  if (!g) return false;
  g->begin(GIF_PALETTE_RGB565_BE);
  if (!g->open(fn.c_str(), gifOpenFile, gifCloseFile, gifReadFile, gifSeekFile, gifDrawLine)) {
    g->close();  // the file is open even when the decoder rejected it - and an open file cannot be replaced
    delete g;
    Host.println("REQ_IMG:" + String(id) + "," + grid[id].img_id);  // unreadable file: ask again
    return false;
  }
  int cw = g->getCanvasWidth();
  int ch = g->getCanvasHeight();
  if (cw > BTN_W - 2 * GIF_INSET || ch > BTN_H - 2 * GIF_INSET ||
      g->setDrawType(GIF_DRAW_COOKED) != GIF_SUCCESS || g->allocFrameBuf(gifAlloc) != GIF_SUCCESS) {
    g->close();
    delete g;
    return false;
  }
  gifX[id] = cellX + (BTN_W - cw) / 2;
  gifY[id] = cellY + (BTN_H - ch) / 2;

  int delayMs = 0;
  g->playFrame(false, &delayMs, (void *)(intptr_t)id);  // first frame right away

  if (heap_caps_get_free_size(MALLOC_CAP_8BIT) < GIF_HEAP_RESERVE) {
    g->freeFrameBuf(gifFree);  // no room to keep animating: the first frame stays
    g->close();
    delete g;
    return true;
  }
  btnGif[id] = g;
  gifNextFrame[id] = millis() + gifDelay(delayMs);
  return true;
}

// Advances at most one GIF frame per loop pass so touch polling stays responsive
void serviceGifs() {
  if (isSleeping || inDiagnosticMode || binRemaining > 0) return;
  unsigned long now = millis();
  for (int k = 0; k < BTN_COUNT; k++) {
    int i = (gifCursor + k) % BTN_COUNT;
    AnimatedGIF *g = btnGif[i];
    if (!g || grid[i].needsDraw || (long)(now - gifNextFrame[i]) < 0) continue;
    int delayMs = 0;
    if (g->playFrame(false, &delayMs, (void *)(intptr_t)i) < 0) {
      stopGif(i);
      continue;
    }
    gifNextFrame[i] = millis() + gifDelay(delayMs);
    gifCursor = i + 1;
    return;
  }
}

void drawGifPlaceholder(int x, int y) {
  int cx = x + BTN_W / 2;
  int cy = y + BTN_H / 2;
  tft.setTextDatum(MC_DATUM);
  tft.setTextColor(tft.color565(90, 90, 110));
  tft.drawString("GIF", cx, cy, 2);
}

void clearScreen() {
  stopAllGifs();
  tft.fillScreen(TFT_BLACK);
  for (int i = 0; i < BTN_COUNT; i++) {
    grid[i] = {"", "", "", 0, true}; // Mark all for redraw
    hasAlt[i] = false;
  }
}

size_t storageFree() {
  size_t total = FSYS.totalBytes();
  size_t used = FSYS.usedBytes();
  return total > used ? total - used : 0;
}

bool isImageInUse(const String &path) {
  for (int i = 0; i < BTN_COUNT; i++) {
    if (grid[i].type != "" && grid[i].type != "BTN" && path == "/" + grid[i].img_id) return true;
    // a toggle key's other picture (ALT) is shown the moment the key is touched
    if (hasAlt[i] && altItem[i].type != "" && altItem[i].type != "BTN" && path == "/" + altItem[i].img_id) return true;
  }
  return false;
}

// Files kept whatever else is going on: the touch calibration would cost the owner a walk to the
// deck, and the upload scratch file belongs to a transfer that is still running
bool isSpared(const String &path) {
  return path == CALIBRATION_FILE || path == "/cal.bin" || path == BIN_TMP;
}

// Deletes the files in the root that `pick` accepts (directories and spared files never), until
// `needed` bytes are free - 0 = every one of them. An open directory cannot be walked and changed
// at the same time, so the names are gathered a batch at a time, the directory closed, the batch
// deleted and the walk started over. Files that stay are skipped on every walk, so there is no
// cap on how many the storage may hold. Returns how many files went.
#define SWEEP_BATCH 32
int sweepStorage(bool (*pick)(const String &), size_t needed) {
  int removed = 0;
  while (needed == 0 || storageFree() < needed) {
    String names[SWEEP_BATCH];
    int count = 0;
    fs::File root = FSYS.open("/");
    fs::File file = root.openNextFile();
    while (file && count < SWEEP_BATCH) {
      String fn = file.name();
      bool isDir = file.isDirectory();
      file.close();
      if (!fn.startsWith("/")) fn = "/" + fn;
      if (!isDir && !isSpared(fn) && pick(fn)) names[count++] = fn;
      file = root.openNextFile();
    }
    if (file) file.close();
    root.close();
    int gone = 0;
    for (int k = 0; k < count && (needed == 0 || storageFree() < needed); k++) {
      if (FSYS.remove(names[k])) gone++;
    }
    removed += gone;
    if (count < SWEEP_BATCH || gone == 0) break;  // the walk saw every file, or none will go
  }
  return removed;
}

bool pickUnused(const String &path) { return !isImageInUse(path); }
bool pickAny(const String &) { return true; }

// Frees at least `needed` bytes: first images no button on screen uses, then the rest
// (the touch calibration is always kept). The app re-sends anything missing (REQ_IMG).
void reclaimStorage(size_t needed) {
  if (storageFree() >= needed) return;
  sweepStorage(pickUnused, needed);
  if (storageFree() < needed) sweepStorage(pickAny, needed);
}

// --- Tidying up the picture storage (KEEP) ---
// Only the app knows which pictures its pages still call for; the deck sees file names and
// nothing else, and so far has thrown pictures away only when it ran out of room. The app sends
// KEEP_BEGIN, the ids in as many KEEP: lines as it takes to stay inside MAX_SERIAL_BUF, then
// KEEP_END - and everything not named goes. A list is acted on only once it has arrived whole:
// if the link drops halfway the ids never sent would look like pictures nobody wants, and the
// sweep would throw away good files. KEEP_BEGIN carries how many ids are coming, so a line lost
// in the middle is caught as well, not only a list that stops.
// The list is allocated for the announced count only (25 bytes an id, 50 KB at the most), and
// only while this much RAM stays free besides it; CAPS reports the limit as keepmax.
#define KEEP_MAX_NAMES 2048
#define KEEP_NAME_MAX 25      // ids run to 24 characters, the limit beginBinaryUpload accepts
#define KEEP_HEAP_RESERVE (32 * 1024)
#define KEEP_TIMEOUT_MS 5000  // a list left unfinished this long is dropped

char (*keepNames)[KEEP_NAME_MAX] = NULL;  // held only while a list is arriving
int keepCount = 0;
int keepExpected = 0;
bool keepOverflow = false;    // an id did not fit, so the list no longer says "these and no others"
unsigned long keepLastLine = 0;

void dropKeepList() {
  if (keepNames) free(keepNames);
  keepNames = NULL;
  keepCount = 0;
  keepExpected = 0;
  keepOverflow = false;
  keepLastLine = 0;
}

// KEEP_BEGIN:<how many ids follow>
void beginKeepList(const String &args) {
  dropKeepList();
  int expected = args.toInt();
  if (expected <= 0 || expected > KEEP_MAX_NAMES) {
    Host.println("ERR_KEEP:toomany");  // also catches a missing count: never sweep on a guess
    return;
  }
  size_t bytes = (size_t)expected * KEEP_NAME_MAX;
  if (heap_caps_get_free_size(MALLOC_CAP_8BIT) >= bytes + KEEP_HEAP_RESERVE) {
    keepNames = (char (*)[KEEP_NAME_MAX])malloc(bytes);
  }
  if (!keepNames) {
    Host.println("ERR_KEEP:mem");
    return;
  }
  keepExpected = expected;
  keepLastLine = millis();
  Host.println("ACK_KEEP_BEGIN");
}

// KEEP:<id>,<id>,... - one piece of the list
void addKeepNames(const String &args) {
  if (!keepNames) return;  // no KEEP_BEGIN, or there was no room for it: the pieces mean nothing
  keepLastLine = millis();
  int from = 0;
  while (from <= (int)args.length()) {
    int comma = args.indexOf(',', from);
    if (comma < 0) comma = args.length();
    String id = args.substring(from, comma);
    id.trim();
    from = comma + 1;
    if (id.length() == 0) continue;
    if (keepCount >= keepExpected || id.length() >= KEEP_NAME_MAX) {  // room for the announced ids only
      keepOverflow = true;
      continue;
    }
    strncpy(keepNames[keepCount], id.c_str(), KEEP_NAME_MAX - 1);
    keepNames[keepCount][KEEP_NAME_MAX - 1] = 0;
    keepCount++;
  }
}

// The list is sorted once it is complete (finishKeepList), so every file is a binary search
int keepCompare(const void *a, const void *b) { return strcmp((const char *)a, (const char *)b); }

bool isKeptName(const char *name) {
  return bsearch(name, keepNames, keepCount, KEEP_NAME_MAX, keepCompare) != NULL;
}

bool pickNotKept(const String &path) {
  return !isImageInUse(path) && !isKeptName(path.c_str() + 1);  // + 1 skips the leading slash
}

// KEEP_END - the list is complete, so everything it does not name can go. The picture of a key
// that is on screen right now stays whatever the list says: it may be playing, and its file is
// open. Answers with how many files went and how much room that gave back.
void finishKeepList() {
  if (!keepNames) {
    Host.println("ERR_KEEP:nolist");
    return;
  }
  if (keepOverflow || keepCount != keepExpected) {
    // fewer ids than announced means a line went missing on the way, and sweeping on what did
    // arrive would delete pictures the layout still wants
    Host.println(keepOverflow ? "ERR_KEEP:toomany" : "ERR_KEEP:short");
    dropKeepList();
    return;
  }
  size_t before = storageFree();
  qsort(keepNames, keepCount, KEEP_NAME_MAX, keepCompare);
  int removed = sweepStorage(pickNotKept, 0);
  size_t after = storageFree();
  dropKeepList();
  Host.print("ACK_KEEP:");
  Host.print(removed);
  Host.print(",");
  Host.println(after > before ? after - before : 0);
}

// A new file arrived for this image id: repaint every button that shows it
void markImageUpdated(const String &imgId) {
  for (int i = 0; i < BTN_COUNT; i++) {
    if ((grid[i].type == "BTN_IMG" || grid[i].type == "BTN_GIF") && grid[i].img_id == imgId) {
      grid[i].isMissing = false;
      grid[i].needsDraw = true;
    }
  }
}

// Calibration
bool load_touch_calibration() {
  uint16_t calData[8];
  bool success = false;

  Host.println("[SYS] Loading calibration from FSYS...");
  if (FSYS.exists(CALIBRATION_FILE)) {
    fs::File f = FSYS.open(CALIBRATION_FILE, "r");
    if (f) {
      if (f.size() == 14 && f.readBytes((char *)calData, 14) == 14) {
        success = true;
        touch.setTouch(calData);
        Host.println("[OK ] Calibration data applied.");
      } else {
        Host.println("[WRN] Calibration file corrupted or wrong size.");
      }
      f.close();
    }
  }

  if (!success) {
    Host.println("[WRN] No valid calibration data found.");
    if (FSYS.exists(CALIBRATION_FILE)) {
        FSYS.remove(CALIBRATION_FILE);
        Host.println("[SYS] Removed corrupted calibration file.");
    }
  }
  return success;
}

// ---------------------------------------------------------------------------------------
// Touch calibration guide
// The display sits behind a plastic bezel, so the screen corners can't be reached. Instead the
// user taps the centres of three keys: top left and bottom right give the offset and scale of
// both axes, top right tells whether the touch panel's axes are swapped (two diagonal points
// can't) and confirms the result. Stored in the TFT_eSPI format (x0, x1, y0, y1, flags).
// The bezel is glued over the panel and only the key holes are see-through, so every pixel the
// guide paints has to land inside a key rectangle - the gaps and the margins are never seen.
// ---------------------------------------------------------------------------------------
#define CAL_SAMPLES 24          // raw readings per tap, the median is used
#define CAL_Z_PRESS 450         // pressure that counts as a finger
#define CAL_Z_RELEASE 150
#define CAL_ACCENT tft.color565(156, 92, 255)
#define CAL_KEY_FILL tft.color565(24, 14, 44)
#define CAL_CARD tft.color565(14, 14, 22)    // fill of the key that carries the instruction
#define CAL_DIM tft.color565(30, 30, 44)
#define CAL_OK tft.color565(34, 197, 94)
#define CAL_BAD tft.color565(239, 68, 68)
#define CAL_OK_FILL tft.color565(10, 44, 24)
#define CAL_BAD_FILL tft.color565(48, 12, 16)

String calLine = "";
bool calCancelled = false;

int calKeyX(int id) { return gridOffsetX + (id % GRID_COLS) * (BTN_W + GAP); }
int calKeyY(int id) { return gridOffsetY + (id / GRID_COLS) * (BTN_H + GAP); }
int calKeyCX(int id) { return calKeyX(id) + BTN_W / 2; }
int calKeyCY(int id) { return calKeyY(id) + BTN_H / 2; }

// Columns / rows of keys that lie wholly on the panel. Wdeck L's 6x5 grid is larger than one
// 480x320 panel (see the TODO near GRID_COLS), so the guide only asks for keys that can be seen -
// a tap on a key off the screen would be waited for forever. The 5x3 grids fit whole.
int calVisibleCols() {
  int n = 0;
  while (n < GRID_COLS && calKeyX(n) + BTN_W <= tft.width()) n++;
  return n < 2 ? min(2, GRID_COLS) : n;   // two are needed to measure an axis
}
int calVisibleRows() {
  int n = 0;
  while (n < GRID_ROWS && calKeyY(n * GRID_COLS) + BTN_H <= tft.height()) n++;
  return n < 2 ? min(2, GRID_ROWS) : n;
}

// Keeps the app connected while the guide waits for a finger. Link and state commands are
// handled as usual (key contents are stored and drawn after the guide); anything that would draw
// on the screen waits, and icon uploads are refused so the app retries them later.
void calHandleLine(const String &line) {
  if (line == "CALIB_CANCEL") {
    calCancelled = true;
  } else if (line.startsWith("IMG_BIN:")) {
    Host.println("ERR_IMG_BIN:busy");
  } else if (line.startsWith("PING") || line.startsWith("CAPS") || line.startsWith("ECHO:") ||
             line.startsWith("BAUD:") || line.startsWith("BRIGHT:") ||
             line.startsWith("BTN:") || line.startsWith("BTN_IMG:") || line.startsWith("BTN_GIF:") ||
             line.startsWith("WIFI_")) {
    processCommand(line);
  }
}

void calPumpChan(HostChan chan, String &buf) {
  hostUse(chan);
  while (Host.available() > 0) {
    char c = Host.read();
    if (c == '\n') {
      buf.trim();
      if (buf.length() > 0) calHandleLine(buf);
      buf = "";
    } else if (c != '\r' && buf.length() < 512) {
      buf += c;
    }
  }
}

void calPump() {
  serviceWifi();
  calPumpChan(HOST_USB, calLine);
  calPumpChan(HOST_TCP, tcpInputBuffer);
  lastCommTime = millis();
  yield();
}

void calDrawGrid() {
  tft.fillScreen(TFT_BLACK);
  for (int i = 0; i < BTN_COUNT; i++) {
    tft.drawRoundRect(calKeyX(i), calKeyY(i), BTN_W, BTN_H, BTN_R, CAL_DIM);
  }
}

void calDrawKey(int id, uint16_t fill, uint16_t border) {
  int x = calKeyX(id), y = calKeyY(id);
  tft.fillRoundRect(x, y, BTN_W, BTN_H, BTN_R, fill);
  for (int k = 0; k < 3; k++) tft.drawRoundRect(x + k, y + k, BTN_W - 2 * k, BTN_H - 2 * k, BTN_R - k, border);
}

// The instruction lives in a key, that is the only place the bezel shows. The same caption
// drawing as the normal keys is used, so the text picks a font that fits the cell on every
// display size ('|' breaks the line). Repainting the key first wipes the previous step's words.
void calDrawHint(int id, uint16_t fill, uint16_t border, const char *text) {
  calDrawKey(id, fill, border);
  drawCaption(tft, calKeyX(id), calKeyY(id), text, false, false);
}

void calDrawCross(int id, uint16_t c) {
  int cx = calKeyCX(id), cy = calKeyCY(id);
  int l = BTN_W / 7;
  tft.fillRect(cx - l, cy - 1, 2 * l + 1, 3, c);
  tft.fillRect(cx - 1, cy - l, 3, 2 * l + 1, c);
  tft.fillCircle(cx, cy, 3, c);
}

// One frame of the "tap here" animation: a ring grows from the centre and fades out while
// the border breathes
void calAnimateTarget(int id, int frame) {
  const int period = 36;
  int maxR = BTN_W / 2 - 8, minR = BTN_W / 7 + 4;
  int p = frame % period, prev = (frame + period - 1) % period;
  int rPrev = minR + (maxR - minR) * prev / period;
  int r = minR + (maxR - minR) * p / period;
  int cx = calKeyCX(id), cy = calKeyCY(id);
  tft.drawCircle(cx, cy, rPrev, CAL_KEY_FILL);
  tft.drawCircle(cx, cy, rPrev + 1, CAL_KEY_FILL);
  int fade = 255 - 230 * p / period;
  uint16_t ring = tft.color565(156 * fade / 255, 92 * fade / 255, 255 * fade / 255);
  tft.drawCircle(cx, cy, r, ring);
  tft.drawCircle(cx, cy, r + 1, ring);
  int t = frame % 40;
  int b = t < 20 ? t : 40 - t;  // triangle wave 0..20
  uint16_t border = tft.color565(110 + b * 5, 60 + b * 3, 200 + b * 2);
  int x = calKeyX(id), y = calKeyY(id);
  for (int k = 0; k < 3; k++) tft.drawRoundRect(x + k, y + k, BTN_W - 2 * k, BTN_H - 2 * k, BTN_R - k, border);
  calDrawCross(id, TFT_WHITE);
}

void calSortU16(uint16_t *v, int n) {
  for (int i = 1; i < n; i++) {
    uint16_t k = v[i];
    int j = i - 1;
    while (j >= 0 && v[j] > k) { v[j + 1] = v[j]; j--; }
    v[j + 1] = k;
  }
}

// Waits for a steady tap on the key and returns its raw position (median of the samples).
// false = cancelled from the app
bool calWaitTap(int id, uint16_t &rx, uint16_t &ry) {
  uint16_t xs[CAL_SAMPLES], ys[CAL_SAMPLES];
  unsigned long up = millis();  // the finger of the previous step must be lifted first
  while (millis() - up < 150) {
    calPump();
    if (touch.getTouchRawZ() > CAL_Z_RELEASE) up = millis();
    delay(10);
  }
  calDrawKey(id, CAL_KEY_FILL, CAL_ACCENT);
  int n = 0, frame = 0;
  unsigned long nextFrame = 0;
  while (n < CAL_SAMPLES) {
    calPump();
    if (calCancelled) return false;
    if (touch.getTouchRawZ() > CAL_Z_PRESS) {
      uint16_t x, y;
      touch.getTouchRaw(&x, &y);
      if (touch.getTouchRawZ() > CAL_Z_PRESS) {  // still pressed, so the reading is valid
        xs[n] = x;
        ys[n] = y;
        n++;
      }
      delay(6);
    } else {
      n = 0;  // the tap has to be held for a moment
      if (millis() >= nextFrame) {
        calAnimateTarget(id, frame++);
        nextFrame = millis() + 28;
      }
      delay(4);
    }
  }
  calSortU16(xs, CAL_SAMPLES);
  calSortU16(ys, CAL_SAMPLES);
  rx = xs[CAL_SAMPLES / 2];
  ry = ys[CAL_SAMPLES / 2];
  return true;
}

// Tick in the key after a good tap
void calMarkDone(int id) {
  calDrawKey(id, CAL_OK_FILL, CAL_OK);
  int cx = calKeyCX(id), cy = calKeyCY(id), s = BTN_W / 6;
  for (int k = -2; k <= 2; k++) {
    tft.drawLine(cx - s, cy + k, cx - s / 3, cy + s * 2 / 3 + k, CAL_OK);
    tft.drawLine(cx - s / 3, cy + s * 2 / 3 + k, cx + s, cy - s / 2 + k, CAL_OK);
  }
}

// Offset and span of one axis from two taps (raw = a + b * screen position)
bool calFitAxis(long r1, long r2, long s1, long s2, long span, uint16_t &origin, uint16_t &length, bool &inverted) {
  if (s1 == s2 || labs(r2 - r1) < 200) return false;
  float b = float(r2 - r1) / float(s2 - s1);
  float a = r1 - b * s1;
  float atZero = a, atSpan = a + b * span;
  float lo = min(atZero, atSpan), hi = max(atZero, atSpan);
  if (lo < 1) lo = 1;
  if (hi > 4095) hi = 4095;
  inverted = b < 0;
  origin = (uint16_t)(lo + 0.5f);
  length = (uint16_t)(hi - lo + 0.5f);
  return length > 100;
}

// Same arithmetic as TFT_eSPI::convertRawXY
void calMap(const CalParams &p, uint16_t rx, uint16_t ry, long &sx, long &sy) {
  long a = (p.flags & 1) ? ry : rx, b = (p.flags & 1) ? rx : ry;
  sx = (a - (long)p.x0) * tft.width() / p.x1;
  sy = (b - (long)p.y0) * tft.height() / p.y1;
  if (p.flags & 2) sx = tft.width() - sx;
  if (p.flags & 4) sy = tft.height() - sy;
}

// The verdict plays on the middle row of keys, the only strip the bezel shows in one piece.
// The two outcomes differ in movement, colour and shape: a green sweep that settles on a tick,
// or a red row blinking twice around a cross, so a retry can't be read as a success.
void calFinish(bool ok) {
  tft.fillScreen(TFT_BLACK);
  const int cols = calVisibleCols();
  const int row = (calVisibleRows() / 2) * GRID_COLS;
  const int mid = row + cols / 2;        // the key that was just checked
  const int word = mid - 1;              // its left neighbour, still in the same row
  if (ok) {
    for (int c = 0; c < cols; c++) {
      calDrawKey(row + c, CAL_OK_FILL, CAL_OK);
      delay(90);
    }
    calDrawHint(word, CAL_OK_FILL, CAL_OK, "Touch|ready");
    calMarkDone(mid);
    delay(900);
    return;
  }
  for (int blink = 0; blink < 2; blink++) {
    for (int c = 0; c < cols; c++) calDrawKey(row + c, CAL_BAD_FILL, CAL_BAD);
    delay(220);
    for (int c = 0; c < cols; c++) calDrawKey(row + c, TFT_BLACK, TFT_BLACK);
    delay(160);
  }
  for (int c = 0; c < cols; c++) calDrawKey(row + c, CAL_BAD_FILL, CAL_BAD);
  calDrawHint(word, CAL_BAD_FILL, CAL_BAD, "Try|again");
  int cx = calKeyCX(mid), cy = calKeyCY(mid), s = BTN_W / 6;
  for (int k = -2; k <= 2; k++) {
    tft.drawLine(cx - s + k, cy - s, cx + s + k, cy + s, CAL_BAD);
    tft.drawLine(cx + s + k, cy - s, cx - s + k, cy + s, CAL_BAD);
  }
  delay(1300);
}

// Builds the touch mapping from the four corner keys. Each axis gets the average of the two
// taps on its side, so one crooked tap no longer tilts the whole screen.
bool calBuildCorners(bool swapped, const uint16_t rx[4], const uint16_t ry[4],
                     const int keys[4], CalParams &p) {
  // taps in the order: top left, top right, bottom left, bottom right
  long ax[4], ay[4];
  for (int i = 0; i < 4; i++) {
    ax[i] = swapped ? ry[i] : rx[i];   // raw value that follows the screen's x
    ay[i] = swapped ? rx[i] : ry[i];
  }
  long left = (ax[0] + ax[2]) / 2, right = (ax[1] + ax[3]) / 2;
  long top = (ay[0] + ay[1]) / 2, bottom = (ay[2] + ay[3]) / 2;
  bool ix = false, iy = false;
  bool ok = calFitAxis(left, right, calKeyCX(keys[0]), calKeyCX(keys[1]), tft.width(), p.x0, p.x1, ix) &&
            calFitAxis(top, bottom, calKeyCY(keys[0]), calKeyCY(keys[2]), tft.height(), p.y0, p.y1, iy);
  p.flags = (swapped ? 1 : 0) | (ix ? 2 : 0) | (iy ? 4 : 0);
  return ok;
}

void full_calibrate_process() {
  Host.println("[SYS] Touch calibration guide started");
  Host.println("CALIB_START");
  calCancelled = false;
  // four corner keys of the grid (of its part on the panel), then the one in the middle to check
  const int cols = calVisibleCols(), rows = calVisibleRows();
  const int corners[4] = {0, cols - 1, (rows - 1) * GRID_COLS, (rows - 1) * GRID_COLS + cols - 1};
  const int check = (rows / 2) * GRID_COLS + cols / 2;
  // the instruction has to fit a key, so the target is left to the glowing ring and the words only
  // carry the step count; the done corners show the same thing from the other side
  const char *asks[4] = {"Tap|1/5", "Tap|2/5", "Tap|3/5", "Tap|4/5"};

  while (true) {
    calDrawGrid();
    uint16_t rx[4], ry[4], r3x, r3y;
    bool cancelled = false;

    for (int i = 0; i < 4; i++) {
      calDrawHint(check, CAL_CARD, CAL_DIM, asks[i]);  // the middle key is free while corners are tapped
      if (!calWaitTap(corners[i], rx[i], ry[i])) { cancelled = true; break; }
      calMarkDone(corners[i]);
    }
    if (cancelled) break;

    // the middle key is the target now, so the last instruction moves to the first corner - its
    // tick is the one the user has had on screen the longest
    calDrawHint(corners[0], CAL_CARD, CAL_DIM, "Tap|5/5");
    if (!calWaitTap(check, r3x, r3y)) break;

    // Pick the axis orientation that puts the check tap on its key
    CalParams best = {0, 0, 0, 0, 0};
    long bestErr = -1;
    for (int swapped = 0; swapped < 2; swapped++) {
      CalParams p;
      if (!calBuildCorners(swapped, rx, ry, corners, p)) continue;
      long sx, sy;
      calMap(p, r3x, r3y, sx, sy);
      long err = labs(sx - calKeyCX(check)) + labs(sy - calKeyCY(check));
      if (bestErr < 0 || err < bestErr) { bestErr = err; best = p; }
    }
    Host.print("[SYS] Calibration check, error px: ");
    Host.println(bestErr);

    if (bestErr >= 0 && bestErr < BTN_W) {
      calMarkDone(check);
      delay(350);
      uint16_t calData[7] = { best.x0, best.x1, best.y0, best.y1, best.flags, 0, 0 };
      fs::File f = FSYS.open(CALIBRATION_FILE, "w");
      if (f) {
        f.write((const uint8_t *)calData, 14);
        f.close();
        Host.println("[OK ] Calibration saved.");
      }
      touch.setTouch(calData);
      calFinish(true);
      Host.println("CALIB_DONE");
      break;
    }
    calDrawKey(check, CAL_BAD_FILL, CAL_BAD);
    delay(400);
    calFinish(false);
  }

  if (calCancelled) {
    Host.println("CALIB_CANCELLED");
    calCancelled = false;
  }
  clearScreen();
  for (int i = 0; i < BTN_COUNT; i++) grid[i].needsDraw = true;
}

// One byte of a compressed picture. Refills the read window; once the file is spent the picture
// is marked bad and every further call answers 0, so a truncated or damaged stream brings the
// decoder to a stop instead of it reading on past what the file holds.
uint8_t keyByte(KeyImage &img) {
  if (img.pos >= img.have) {
    int n = img.f.read(img.buf, KEY_RLE_BUF);
    if (n <= 0) {
      img.bad = true;
      return 0;
    }
    img.have = (uint16_t)n;
    img.pos = 0;
  }
  return img.buf[img.pos++];
}

// Pixels are stored little-endian, the same way round as in a raw picture
uint16_t keyPixel(KeyImage &img) {
  uint16_t lo = keyByte(img);
  return lo | ((uint16_t)keyByte(img) << 8);
}

// Opens a key picture and works out which of the two formats it is in. False means the app has to
// send it again: no file at all, a raw one of the wrong length, or a compressed one made for
// another key size - picture files outlive a firmware rebuilt for a different panel.
bool openKeyImage(const String &filename, KeyImage &img) {
  img.compressed = false;
  img.bad = false;
  img.pending = 0;
  img.literal = false;
  img.value = 0;
  img.have = 0;
  img.pos = 0;
  if (!FSYS.exists(filename)) return false;
  img.f = FSYS.open(filename, "r");
  if (!img.f) return false;

  uint8_t head[KEY_RLE_HEADER];
  if (img.f.size() >= KEY_RLE_HEADER && img.f.read(head, KEY_RLE_HEADER) == KEY_RLE_HEADER &&
      head[0] == KEY_RLE_MAGIC0 && head[1] == KEY_RLE_MAGIC1 && head[2] == KEY_RLE_MAGIC2 &&
      head[3] == KEY_RLE_VERSION) {
    if ((head[4] | (head[5] << 8)) == BTN_W && (head[6] | (head[7] << 8)) == BTN_H) {
      img.compressed = true;
      return true;
    }
    img.f.close();
    return false;
  }
  if (img.f.size() != (BTN_W * BTN_H * 2)) {
    img.f.close();
    return false;
  }
  img.f.seek(0);  // the bytes the header peek took have to go back to the raw reader
  return true;
}

// The next `rows` rows of the picture into imgBlock, ready to be pushed. False when the file ran
// short or the stream is damaged; only whole rows are ever written, and never more than asked for.
bool readKeyRows(KeyImage &img, int rows) {
  size_t want = (size_t)rows * BTN_W;
  if (!img.compressed) {
    return img.f.read((uint8_t *)imgBlock, want * 2) == want * 2;
  }
  uint16_t *out = imgBlock;
  while (want > 0) {
    if (img.pending == 0) {  // a token can span blocks, so what is left of it is carried over
      uint8_t ctrl = keyByte(img);
      if (img.bad) return false;
      img.literal = ctrl < 0x80;
      img.pending = img.literal ? (uint16_t)ctrl + 1 : (uint16_t)(ctrl - 0x80) + 2;
      if (!img.literal) img.value = keyPixel(img);
    }
    size_t take = img.pending < want ? img.pending : want;
    for (size_t k = 0; k < take; k++) *out++ = img.literal ? keyPixel(img) : img.value;
    img.pending -= (uint16_t)take;
    want -= take;
    if (img.bad) return false;
  }
  return true;
}

// Reads a button image (BTN_W x BTN_H, raw or compressed) from storage into the cell sprite.
// Returns false (and asks the app for the file) when it is missing, unreadable or damaged.
bool loadImageIntoSprite(int id) {
  KeyImage img;
  if (!openKeyImage("/" + grid[id].img_id, img)) {
    Host.println("REQ_IMG:" + String(id) + "," + grid[id].img_id);
    return false;
  }
  bool ok = true;
  cellSpr.setSwapBytes(true);
  for (int r = 0; r < BTN_H; r += IMG_BLOCK_ROWS) {
    int rows = BTN_H - r;
    if (rows > IMG_BLOCK_ROWS) rows = IMG_BLOCK_ROWS;
    if (!readKeyRows(img, rows)) {
      ok = false;
      break;
    }
    cellSpr.pushImage(0, r, BTN_W, rows, imgBlock);
  }
  cellSpr.setSwapBytes(false);
  img.f.close();
  if (!ok) Host.println("REQ_IMG:" + String(id) + "," + grid[id].img_id);
  return ok;
}

// ---- Key captions ----
// '|' in the text is an explicit line break (widgets: "CPU 12%|RAM 40%"); otherwise a long text is
// split at the space nearest its middle. The biggest built-in font whose lines fit is used:
// font 4 (26 px) for one short line over an image like a clock, font 2 (16 px), font 1 (8 px) last.
// A UTF-8 degree sign is drawn as a small ring, the built-in fonts have no glyph for it.
#define CAPTION_PAD 12
const char DEG[] = "\xC2\xB0";

int captionWidth(TFT_eSPI &g, const String &s, uint8_t font) {
  int deg = s.indexOf(DEG);
  if (deg < 0) return g.textWidth(s, font);
  String rest = s.substring(0, deg) + s.substring(deg + 2);
  return g.textWidth(rest, font) + (font == 4 ? 8 : 5);
}

uint8_t captionFont(TFT_eSPI &g, const String &a, const String &b, bool allowBig) {
  const int maxW = BTN_W - CAPTION_PAD;
  if (allowBig && b.length() == 0 && BTN_W >= 80 && a.length() <= 6 && captionWidth(g, a, 4) <= maxW) return 4;
  if (captionWidth(g, a, 2) <= maxW && (b.length() == 0 || captionWidth(g, b, 2) <= maxW)) return 2;
  return 1;
}

void splitCaption(TFT_eSPI &g, const String &text, String &a, String &b) {
  int bar = text.indexOf('|');
  if (bar >= 0) {
    a = text.substring(0, bar);
    b = text.substring(bar + 1);
    return;
  }
  a = text;
  b = "";
  if (captionWidth(g, a, 2) <= BTN_W - CAPTION_PAD) return;
  int best = -1, bestD = 1000;
  for (int i = 1; i < (int)text.length() - 1; i++) {
    if (text[i] != ' ') continue;
    int d = abs(i - (int)text.length() / 2);
    if (d < bestD) { bestD = d; best = i; }
  }
  if (best > 0) {
    a = text.substring(0, best);
    b = text.substring(best + 1);
  }
}

void drawCaptionLine(TFT_eSPI &g, const String &s, int cx, int y, uint8_t font, uint16_t color) {
  g.setTextColor(color);
  int deg = s.indexOf(DEG);
  if (deg < 0) {
    g.drawString(s, cx, y, font);
    return;
  }
  String before = s.substring(0, deg), after = s.substring(deg + 2);
  int ring = (font == 4) ? 3 : 2, ringW = (font == 4) ? 8 : 5;
  int wb = g.textWidth(before, font), wa = g.textWidth(after, font);
  int x = cx - (wb + ringW + wa) / 2;
  g.setTextDatum(TL_DATUM);
  g.drawString(before, x, y, font);
  g.drawCircle(x + wb + ringW / 2, y + ring + 1, ring, color);
  if (ring > 2) g.drawCircle(x + wb + ringW / 2, y + ring + 1, ring - 1, color);
  g.drawString(after, x + wb + ringW, y, font);
  g.setTextDatum(TC_DATUM);
}

// Draws the caption into the cell at (ox, oy). Over an image the band behind the text is darkened
// (only in the sprite - reading pixels back from the panel is too slow). Returns the band's top row.
int drawCaption(TFT_eSPI &g, int ox, int oy, const String &text, bool overImage, bool canBlend) {
  if (text.length() == 0 || text == " ") return BTN_H;
  String a, b;
  splitCaption(g, text, a, b);
  uint8_t font = captionFont(g, a, b, overImage);  // keys with a colour dot keep the 16 px font
  int lh = (font == 4) ? 26 : (font == 2 ? 16 : 9);
  int step = (font == 2) ? 14 : lh;  // font 2 has spare rows under the glyphs
  int lines = b.length() ? 2 : 1;
  int blockH = lh + (lines - 1) * step;
  int top;
  if (overImage) {
    top = BTN_H - BORDER_W - (BTN_W >= 80 ? 4 : 2) - blockH;  // sits on the bottom edge
  } else {
    top = BTN_H / 2 + (BTN_W >= 80 ? 18 : 11) - blockH / 2;  // under the colour dot
    if (top + blockH > BTN_H - BORDER_W - 2) top = BTN_H - BORDER_W - 2 - blockH;
  }
  int bandTop = top - (BTN_W >= 80 ? 6 : 3);
  if (overImage && canBlend) {
    // Fade to ~60 % black over the first rows of the band, then stay there
    for (int r = max(bandTop, 0); r < BTN_H; r++) {
      int k = r - bandTop;
      uint8_t dark = k >= 8 ? 150 : (uint8_t)(k * 150 / 8);
      for (int c = innerL[r]; c <= innerR[r]; c++) {
        uint16_t px = g.readPixel(ox + c, oy + r);
        g.drawPixel(ox + c, oy + r, g.alphaBlend(255 - dark, px, TFT_BLACK));
      }
    }
  }
  const int cx = ox + BTN_W / 2;
  const uint16_t textColor = tft.color565(240, 240, 240);  // matches the web preview
  g.setTextDatum(TC_DATUM);
  for (int i = 0; i < lines; i++) {
    const String &s = (i == 0) ? a : b;
    int y = oy + top + i * step;
    drawCaptionLine(g, s, cx + 1, y + 1, font, TFT_BLACK);  // shadow
    drawCaptionLine(g, s, cx, y, font, textColor);
  }
  return bandTop;
}

// Flicker-free render: everything is drawn off-screen, then pushed to the panel at once
void drawButtonSprite(int id) {
  int x = gridOffsetX + (id % GRID_COLS) * (BTN_W + GAP);
  int y = gridOffsetY + (id / GRID_COLS) * (BTN_H + GAP);
  const int cx = BTN_W / 2;
  const int cy = BTN_H / 2;
  uint16_t color = grid[id].color;
  bool isImg = grid[id].type == "BTN_IMG";
  bool isGif = grid[id].type == "BTN_GIF";  // frames are drawn by startGif() after this

  cellSpr.fillSprite(TFT_BLACK);
  if (grid[id].type != "") {
    cellSpr.fillRoundRect(0, 0, BTN_W, BTN_H, BTN_R, tft.color565(8, 8, 8));

    if (isImg) {
      // A missing file is requested from the app (REQ_IMG) inside the loader
      grid[id].isMissing = !loadImageIntoSprite(id);
    }

    // Border - 3px thick, drawn over the image corners
    drawCellFrame(cellSpr, 0, 0, color, true);

    if (isGif) {
      // Frames are clipped above the caption, so the text stays put while the GIF plays
      gifTextTop[id] = drawCaption(cellSpr, 0, 0, grid[id].text, true, true);
      drawLevelBar(cellSpr, 0, 0, id);
      cellSpr.pushSprite(x, y);
      return;
    }
    gifTextTop[id] = BTN_H;
    if (!isImg) {
      cellSpr.fillCircle(cx, cy - 10, 15, color);
    } else if (grid[id].isMissing) {
      // Placeholder until the app sends the image
      cellSpr.drawRoundRect(15, 15, BTN_W - 30, BTN_H - 30, 8, tft.color565(40, 40, 60));
      cellSpr.drawCircle(cx, cy - 5, 12, tft.color565(60, 60, 80));
      cellSpr.fillCircle(cx, cy - 5, 10, tft.color565(30, 30, 40));
      cellSpr.fillRect(cx - 15, cy + 10, 30, 4, tft.color565(40, 40, 50));
    }

    drawCaption(cellSpr, 0, 0, grid[id].text, isImg && !grid[id].isMissing, true);
    drawLevelBar(cellSpr, 0, 0, id);
  }
  cellSpr.pushSprite(x, y);
}

// Fallback when there was no RAM for the sprite: draws straight to the panel
void drawButtonDirect(int id) {
  GridItem item = grid[id];

  int col = id % GRID_COLS;
  int row = id / GRID_COLS;
  int x = gridOffsetX + col * (BTN_W + GAP);
  int y = gridOffsetY + row * (BTN_H + GAP);

  // Clear Cell area safely
  tft.fillRect(x, y, BTN_W, BTN_H, TFT_BLACK);

  // If no type, leave it black (empty)
  if (item.type == "") {
    return;
  }

  int cx = x + BTN_W / 2;
  int cy = y + BTN_H / 2;

  // Background Box (Dark)
  tft.fillRoundRect(x, y, BTN_W, BTN_H, BTN_R, tft.color565(8, 8, 8));

  // If it's an image, draw it now so the border overlays the corners nicely
  if (item.type == "BTN_IMG") {
    KeyImage img;
    if (!openKeyImage("/" + item.img_id, img)) {
      Host.println("REQ_IMG:" + String(id) + "," + item.img_id);
    } else {
      tft.setSwapBytes(true);
      for (int r = 0; r < BTN_H; r += IMG_BLOCK_ROWS) {
        int rows = BTN_H - r;
        if (rows > IMG_BLOCK_ROWS) rows = IMG_BLOCK_ROWS;
        if (!readKeyRows(img, rows)) {
          Host.println("REQ_IMG:" + String(id) + "," + item.img_id);
          break;
        }
        tft.pushImage(x, y + r, BTN_W, rows, imgBlock);
        yield();
      }
      tft.setSwapBytes(false);
      img.f.close();
    }
  }

  // Box Border (Colored) - 3px thick (Draws over image corners!)
  drawCellFrame(tft, x, y, item.color, false);

  if (item.type == "BTN_GIF") {  // frames are drawn by startGif(), above the caption
    gifTextTop[id] = drawCaption(tft, x, y, item.text, true, false);
    drawLevelBar(tft, x, y, id);
    return;
  }
  gifTextTop[id] = BTN_H;

  // Circular Icon placeholder (Hide if custom image)
  if (item.type != "BTN_IMG") {
    tft.fillCircle(cx, cy - 10, 15, item.color);
  } else if (item.isMissing) {
    tft.drawRoundRect(x + 15, y + 15, BTN_W - 30, BTN_H - 30, 8, tft.color565(40, 40, 60));
    tft.drawCircle(cx, cy - 5, 12, tft.color565(60, 60, 80));
    tft.fillCircle(cx, cy - 5, 10, tft.color565(30, 30, 40));
    tft.fillRect(cx - 15, cy + 10, 30, 4, tft.color565(40, 40, 50));
  }

  drawCaption(tft, x, y, item.text, item.type == "BTN_IMG" && !item.isMissing, false);
  drawLevelBar(tft, x, y, id);
}

void drawButton(int id) {
  if (id < 0 || id >= BTN_COUNT)
    return;
  grid[id].needsDraw = false;
  bool isGif = grid[id].type == "BTN_GIF";
  if (!isGif) stopGif(id);
  if (cellSprReady) drawButtonSprite(id);
  else drawButtonDirect(id);

  if (isGif) {
    int x = gridOffsetX + (id % GRID_COLS) * (BTN_W + GAP);
    int y = gridOffsetY + (id / GRID_COLS) * (BTN_H + GAP);
    grid[id].isMissing = !startGif(id, x, y);
    if (grid[id].isMissing) drawGifPlaceholder(x, y);
  }
}

void diagnoseDisplay() {
  uint32_t rdid = 0;
  uint32_t rdd3 = 0;
  uint32_t rdmode = 0;

  #if defined(TFT_MISO) && (TFT_MISO != -1)
    rdid = tft.readcommand32(0x04);
    rdd3 = tft.readcommand32(0xD3);
    rdmode = tft.readcommand8(0x0A);
  #endif

  Host.print("DIAG_DISP:0x");
  Host.print(rdid, HEX);
  Host.print(",0x");
  Host.print(rdd3, HEX);
  Host.print(",0x");
  Host.println(rdmode, HEX);

  // Send compiled pin assignments for diagnostics
  Host.print("DIAG_PINS:");
  #ifdef TFT_MOSI
    Host.print("MOSI="); Host.print(TFT_MOSI); Host.print(";");
  #else
    Host.print("MOSI=NC;");
  #endif
  #ifdef TFT_MISO
    Host.print("MISO="); Host.print(TFT_MISO); Host.print(";");
  #else
    Host.print("MISO=NC;");
  #endif
  #ifdef TFT_SCLK
    Host.print("SCLK="); Host.print(TFT_SCLK); Host.print(";");
  #else
    Host.print("SCLK=NC;");
  #endif
  #ifdef TFT_CS
    Host.print("CS="); Host.print(TFT_CS); Host.print(";");
  #else
    Host.print("CS=NC;");
  #endif
  #ifdef TFT_DC
    Host.print("DC="); Host.print(TFT_DC); Host.print(";");
  #else
    Host.print("DC=NC;");
  #endif
  #ifdef TFT_RST
    Host.print("RST="); Host.print(TFT_RST); Host.print(";");
  #else
    Host.print("RST=NC;");
  #endif
  #ifdef TOUCH_CS
    Host.print("TOUCHCS="); Host.print(TOUCH_CS); Host.print(";");
  #else
    Host.print("TOUCHCS=NC;");
  #endif
  #ifdef TFT_BL
    Host.print("BL="); Host.print(TFT_BL);
  #else
    Host.print("BL=NC");
  #endif
  Host.println();
}

void runDiagnosticScreen() {
  tft.fillScreen(TFT_BLACK);

  // Draw Grid lines
  for (int c = 0; c <= GRID_COLS; c++) {
    int x = gridOffsetX + c * (BTN_W + GAP) - (GAP / 2);
    if (x < 0) x = 0;
    if (x >= tft.width()) x = tft.width() - 1;
    tft.drawFastVLine(x, 0, tft.height(), tft.color565(60, 60, 60));
  }
  for (int r = 0; r <= GRID_ROWS; r++) {
    int y = gridOffsetY + r * (BTN_H + GAP) - (GAP / 2);
    if (y < 0) y = 0;
    if (y >= tft.height()) y = tft.height() - 1;
    tft.drawFastHLine(0, y, tft.width(), tft.color565(60, 60, 60));
  }

  tft.setTextColor(TFT_WHITE);
  tft.setTextFont(2);
  tft.setCursor(gridOffsetX, 2);
  tft.print("DIAGNOSTIC MODE - Touch to test alignment");

  // Draw exit button in top left
  tft.fillRect(0, 0, 50, 18, TFT_RED);
  tft.setTextColor(TFT_WHITE);
  tft.setCursor(5, 2);
  tft.print("EXIT");

  // Draw some color reference bars at the top right
  int colors_x = tft.width() - 120;
  tft.fillRect(colors_x, 2, 20, 14, TFT_RED);
  tft.fillRect(colors_x + 22, 2, 20, 14, TFT_GREEN);
  tft.fillRect(colors_x + 44, 2, 20, 14, TFT_BLUE);
  tft.fillRect(colors_x + 66, 2, 20, 14, TFT_YELLOW);
  tft.fillRect(colors_x + 88, 2, 20, 14, TFT_WHITE);
}

// --- Protocol v2 ---

// Device identity: the factory MAC in eFuse is unique per chip and survives any flash erase, so the
// app can tell several Wdecks apart without anything being written to the board. WDECK_MODEL
// itself is defined once, near GRID_COLS/GRID_ROWS above (it picks the layout too).

void reportCaps() {
  char devId[13];
  uint64_t mac = ESP.getEfuseMac();
  for (int i = 0; i < 6; i++) sprintf(devId + i * 2, "%02X", (uint8_t)(mac >> (8 * i)));
  Host.print("CAPS:proto=");
  Host.print(FW_PROTO);
  Host.print(";id=");
  Host.print(devId);
  Host.print(";model=");
  Host.print(WDECK_MODEL);
  Host.print(";chip=");
  Host.print(ESP.getChipModel());
#if ARDUINO_USB_CDC_ON_BOOT
  Host.print(";usb=native");
#else
  Host.print(";usb=uart");
#endif
  Host.print(";psram=");
  Host.print(ESP.getPsramSize());
  Host.print(";heap=");
  Host.print(ESP.getFreeHeap());
  Host.print(";fs=");
  Host.print(FSYS.totalBytes());
  Host.print(";fsused=");
  Host.print(FSYS.usedBytes());
  Host.print(";btn=");
  Host.print(BTN_W);
  Host.print(";chunk=");
  Host.print(BIN_BLOCK);
  Host.print(";sprite=");
  Host.print(cellSprReady ? 1 : 0);
  Host.print(";keepmax=");
  Host.print(KEEP_MAX_NAMES);
  Host.print(";gif=1;echo=1;alt=1;lvl=1;hold=1;cap=1;rle=1;keep=1;fsname=littlefs;wifi=1;tcp=");
  Host.println(wifiPort);
}

#if !ARDUINO_USB_CDC_ON_BOOT
// Runs in the UART event task: only count, report from loop()
void onSerialError(hardwareSerial_error_t err) {
  if (err == UART_FIFO_OVF_ERROR || err == UART_BUFFER_FULL_ERROR || err == UART_FRAME_ERROR) {
    uartErrors = uartErrors + 1;
  }
}
#endif

void revertBaud() {
#if !ARDUINO_USB_CDC_ON_BOOT
  if (currentBaud != previousBaud) {
    Serial.updateBaudRate(previousBaud);
    currentBaud = previousBaud;
  }
#endif
  baudProbationStart = 0;
  inputBuffer = "";
}

// BAUD:<rate> - switch the line rate; must be confirmed by a PING at the new rate within 3 s
void handleBaudCommand(String arg) {
  if (hostReply == HOST_TCP) {
    Host.println("ACK_BAUD:native");  // TCP has no UART baud rate
    return;
  }
#if ARDUINO_USB_CDC_ON_BOOT
  Host.println("ACK_BAUD:native");  // USB CDC runs at USB speed, the rate is ignored
#else
  long b = arg.toInt();
  if (b != 115200 && b != 250000 && b != 500000 && b != 921600 && b != 1000000 && b != 2000000) {
    Host.println("ERR_BAUD");
    return;
  }
  Host.println("ACK_BAUD");
  Host.flush();
  delay(10);
  previousBaud = currentBaud;
  Serial.updateBaudRate(b);
  currentBaud = b;
  inputBuffer = "";
  uartErrors = 0;
  baudProbationStart = millis();
  if (baudProbationStart == 0) baudProbationStart = 1;
#endif
}

void releaseBinBuffer() {
  if (binBuf) free(binBuf);
  binBuf = NULL;
  binBlock = 0;
}

void abortBinaryUpload(const char *why) {
  if (binFile) binFile.close();
  FSYS.remove(BIN_TMP);
  binRemaining = 0;
  binFill = 0;
  releaseBinBuffer();
  // Bytes already in flight must not be parsed as commands
  draining = true;
  drainLastByte = millis();
  Host.print("ERR_IMG_BIN:");
  Host.println(why);
}

void finishBinaryUpload() {
  binFile.close();
  releaseBinBuffer();
  if (binCrc != binExpectedCrc) {
    FSYS.remove(BIN_TMP);
    Host.println("ERR_IMG_BIN:crc");
    return;
  }
  String target = "/" + binImgId;
  FSYS.remove(target);
  if (!FSYS.rename(BIN_TMP, target)) {
    FSYS.remove(BIN_TMP);
    Host.println("ERR_IMG_BIN:rename");
    return;
  }
  markImageUpdated(binImgId);
  Host.println("ACK_IMG_BIN_DONE");
}

// IMG_BIN:<img_id>,<size>,<crc32 hex> -> ACK_IMG_BIN_OPEN:<block>. The app then sends one block,
// waits for ACK_BIN:<written>, sends the next... Written to a temp file and renamed only after
// the CRC matches, so a broken transfer never replaces a good image.
void beginBinaryUpload(String args) {
  int c1 = args.indexOf(',');
  int c2 = args.indexOf(',', c1 + 1);
  if (c1 < 0 || c2 < 0) {
    Host.println("ERR_IMG_BIN:args");
    return;
  }
  String id = args.substring(0, c1);
  id.trim();
  long size = args.substring(c1 + 1, c2).toInt();
  String crcHex = args.substring(c2 + 1);
  crcHex.trim();
  if (id.length() == 0 || id.length() > 24 || size <= 0 || size > MAX_UPLOAD) {
    Host.println("ERR_IMG_BIN:args");
    return;
  }

  if (uploadFile) uploadFile.close();  // a legacy hex upload left open
  if (binFile) binFile.close();
  releaseBinBuffer();
  FSYS.remove(BIN_TMP);
  // A playing GIF keeps its file open; release it before the file gets replaced
  for (int i = 0; i < BTN_COUNT; i++) {
    if (btnGif[i] && grid[i].img_id == id) {
      stopGif(i);
      grid[i].needsDraw = true;  // repainted once the upload is done
    }
  }

  size_t needed = (size_t)size + 16384;  // headroom for filesystem metadata
  if (storageFree() < needed) {
    Host.println("DEBUG: Storage low on space. Reclaiming...");
    reclaimStorage(needed);
  }
  if (storageFree() < (size_t)size + 4096) {
    Host.println("ERR_IMG_BIN:full");
    return;
  }

  binBlock = (size_t)size < BIN_BLOCK ? (size_t)size : BIN_BLOCK;
  binBuf = (uint8_t *)malloc(binBlock);
  if (!binBuf) {
    binBlock = (size_t)size < 4096 ? (size_t)size : 4096;
    binBuf = (uint8_t *)malloc(binBlock);
  }
  if (!binBuf) {
    binBlock = 0;
    Host.println("ERR_IMG_BIN:mem");
    return;
  }
  binFile = FSYS.open(BIN_TMP, "w");
  if (!binFile) {
    releaseBinBuffer();
    Host.println("ERR_IMG_BIN:open");
    return;
  }

  binImgId = id;
  binRemaining = (size_t)size;
  binFill = 0;
  binWritten = 0;
  binCrc = 0;
  binExpectedCrc = strtoul(crcHex.c_str(), NULL, 16);
  binLastByte = millis();
  binChan = hostRx;
  Host.print("ACK_IMG_BIN_OPEN:");
  Host.println(binBlock);
}

void pumpBinaryUpload() {
  hostUse(binChan);
  while (binRemaining > 0) {
    int avail = Host.available();
    if (avail <= 0) break;
    size_t n = (size_t)avail;
    if (n > binBlock - binFill) n = binBlock - binFill;
    if (n > binRemaining) n = binRemaining;
    n = Host.readBytes((char *)binBuf + binFill, n);
    if (n == 0) break;
    binFill += n;
    binRemaining -= n;
    binLastByte = millis();
    lastCommTime = binLastByte;

    if (binFill == binBlock || binRemaining == 0) {
      // The app waits for our ACK before sending more, so no byte arrives during this flash write
      binCrc = wdeckCrc32(binCrc, binBuf, binFill);
      if (binFile.write(binBuf, binFill) != binFill) {
        abortBinaryUpload("write");
        return;
      }
      binWritten += binFill;
      binFill = 0;
      if (binRemaining > 0) {
        Host.print("ACK_BIN:");
        Host.println(binWritten);
      } else {
        finishBinaryUpload();
      }
      return;
    }
  }
  if (binRemaining > 0 && millis() - binLastByte > 2000) {
    abortBinaryUpload("timeout");
  }
}

void drainSerial() {
  hostUse(binChan);
  while (Host.available() > 0) {
    Host.read();
    drainLastByte = millis();
  }
  if (millis() - drainLastByte > 300) draining = false;
}

// Parses "BTN:ID,COLOR,TEXT" / "BTN_IMG:ID,COLOR,IMG_ID,TEXT" / "BTN_GIF:..." into its parts
bool parseButtonLine(const String &line, int &id, String &type, String &text, String &img, uint16_t &color) {
  int split = line.indexOf(':');
  if (split == -1) return false;
  type = line.substring(0, split);
  if (type != "BTN" && type != "BTN_IMG" && type != "BTN_GIF") return false;

  String payload = line.substring(split + 1);
  int c1 = payload.indexOf(',');
  int c2 = payload.indexOf(',', c1 + 1);
  if (c1 == -1 || c2 == -1) return false;
  id = payload.substring(0, c1).toInt();
  if (id < 0 || id >= BTN_COUNT) return false;

  String colorHex = payload.substring(c1 + 1, c2);
  colorHex.trim();
  color = hex2rgb565(colorHex);
  img = "";
  if (type == "BTN") {
    text = payload.substring(c2 + 1);
  } else {
    int c3 = payload.indexOf(',', c2 + 1);
    if (c3 == -1) return false;
    img = payload.substring(c2 + 1, c3);
    img.trim();
    text = payload.substring(c3 + 1);
  }
  text.trim();
  return true;
}

// Touch on a toggle button: show its other look right now
void swapToAlt(int id) {
  GridItem current = grid[id];
  grid[id].type = altItem[id].type;
  grid[id].text = altItem[id].text;
  grid[id].img_id = altItem[id].img_id;
  grid[id].color = altItem[id].color;
  altItem[id] = current;  // touching again flips back
  grid[id].isMissing = false;
  if (binRemaining > 0) {
    grid[id].needsDraw = true;  // no flash reads while an upload streams in
  } else {
    drawButton(id);
  }
}

void processCommand(String line) {
  lastCommTime = millis();
  if (isSleeping) {
    backlightTarget = backlightLevel;
    isSleeping = false;
    for (int i = 0; i < BTN_COUNT; i++) {
      grid[i].needsDraw = true;
    }
  }

  // Auto-exit diagnostic mode on deck commands (keep-alive and info queries don't count)
  if (inDiagnosticMode && !line.startsWith("TEST") && !line.startsWith("RESET") &&
      !line.startsWith("PING") && !line.startsWith("HW_INFO") && !line.startsWith("CAPS") &&
      !line.startsWith("KEEP") && !line.startsWith("ECHO")) {
    inDiagnosticMode = false;
    Host.println("EXIT_TEST");
    clearScreen();
  }

  if (line.startsWith("PING")) {
    baudProbationStart = 0;  // the app reached us at the current rate
    // Reports the model this build was actually made for (see wdeck/devices.py
    // device_type_from_pong: PONG_WDECK_DIY -> wdeck_diy, PONG_WDECK_L -> wdeck_l, anything
    // else, i.e. a bare PONG_WDECK -> wireless). Used to be hardcoded to PONG_WDECK_DIY
    // regardless of what the firmware was built for, so the app could never tell a Wireless or
    // an L deck apart from a DIY one over the wire.
#if WDECK_L
    Host.println("PONG_WDECK_L");
#elif WDECK_MINI
    Host.println("PONG_WDECK_MINI");
#else
    if (strcmp(WDECK_MODEL, "diy") == 0) Host.println("PONG_WDECK_DIY");
    else Host.println("PONG_WDECK");  // wireless (also legacy PONG_WDECK_PRO devices)
#endif
    return;
  }

  if (line.startsWith("CAPS")) {
    reportCaps();
    return;
  }

  if (line.startsWith("WIFI_")) {
    handleWifiCommand(line);
    return;
  }

  // ECHO:<text> - the app sends a test pattern after switching the line rate and compares
  if (line.startsWith("ECHO:")) {
    Host.println(line);
    return;
  }

  if (line.startsWith("BAUD:")) {
    handleBaudCommand(line.substring(5));
    return;
  }

  if (line.startsWith("IMG_BIN:")) {
    beginBinaryUpload(line.substring(8));
    return;
  }

  // The app lists the pictures its layout still needs; everything else on the storage can go
  if (line.startsWith("KEEP_BEGIN:")) {
    beginKeepList(line.substring(11));
    return;
  }

  if (line.startsWith("KEEP_END")) {
    finishKeepList();
    return;
  }

  if (line.startsWith("KEEP:")) {
    addKeepNames(line.substring(5));
    return;
  }

  if (line.startsWith("HW_INFO")) {
    diagnoseDisplay();
    return;
  }

  if (line.startsWith("RESET")) {
    Host.println("DEBUG: Rebooting controller...");
    ESP.restart();
    return;
  }

  if (line.startsWith("TEST")) {
    inDiagnosticMode = true;
    runDiagnosticScreen();
    return;
  }

  if (line.startsWith("CLR")) {
    clearScreen();
    return;
  }

  // GRIDOFF:dx,dy - move the whole grid by dx/dy pixels from where it normally starts
  if (line.startsWith("GRIDOFF:")) {
    int comma = line.indexOf(',', 8);
    if (comma > 0) {
      int dx = line.substring(8, comma).toInt();
      int dy = line.substring(comma + 1).toInt();
      // a grid larger than the panel (Wdeck L, see the TODO near GRID_COLS) stays at the edge;
      // a negative upper bound would push it off the screen to the left/top
      int maxX = tft.width() - GRID_W, maxY = tft.height() - GRID_H;
      if (maxX < 0) maxX = 0;
      if (maxY < 0) maxY = 0;
      gridOffsetX = constrain(OFFSET_X + dx, 0, maxX);
      gridOffsetY = constrain(OFFSET_Y + dy, 0, maxY);
      stopAllGifs();  // their frames are drawn at the old place
      tft.fillScreen(TFT_BLACK);
      for (int i = 0; i < BTN_COUNT; i++) grid[i].needsDraw = true;
    }
    Host.print("GRIDOFF:");                      // what really got applied
    Host.print(gridOffsetX - OFFSET_X);
    Host.print(",");
    Host.println(gridOffsetY - OFFSET_Y);
    return;
  }

  if (line.startsWith("TOUCHDBG:")) {
    touchDebug = line.substring(9).toInt() != 0;
    Host.println(touchDebug ? "TDBG:on" : "TDBG:off");
    return;
  }

  if (line.startsWith("BRIGHT:")) {
    backlightLevel = constrain(line.substring(7).toInt(), 0, 255);
    if (!isSleeping) backlightTarget = backlightLevel;
    return;
  }

  if (line.startsWith("WIPE")) {
    Host.println("DEBUG: Formatting FSYS...");
    // Configure task watchdog with high timeout and add current task to prevent TWDT reboot/spam during slow format
    #if defined(ESP_ARDUINO_VERSION_MAJOR) && ESP_ARDUINO_VERSION_MAJOR >= 3
      esp_task_wdt_config_t wdt_config = {
        .timeout_ms = 60000,
        .idle_core_mask = 0,
        .trigger_panic = true
      };
      esp_task_wdt_reconfigure(&wdt_config);
    #else
      esp_task_wdt_init(60, true);
    #endif
    esp_task_wdt_add(NULL);

    FSYS.format();
    Host.println("ACK_WIPE");
    ESP.restart(); // Restart after format for clean state
    return;
  }

  // Exact matches: a CALIB_CANCEL that arrives after the guide has already ended must not start
  // a new one (startsWith("CALIB") used to take it for a CALIB)
  if (line == "CALIB_CANCEL") return;  // no guide running, nothing to cancel

  if (line == "CALIB") {
    Host.println("DEBUG: Starting Manual Calibration...");
    full_calibrate_process();
    return;
  }

  // --- Legacy hex upload (protocol v1 apps) ---
  if (line.startsWith("IMG_BEGIN:")) {
    String img_id = line.substring(10);
    img_id.trim();
    String filename = "/" + img_id;
    if (uploadFile) {
      uploadFile.close();
    }
    if (FSYS.exists(filename)) {
      FSYS.remove(filename);
    }
    uploadFile = FSYS.open(filename, "w");
    if (!uploadFile) {
      Host.print("DEBUG Error: Storage full. Reclaiming memory...");
      reclaimStorage((size_t)BTN_W * BTN_H * 2 + 16384);
      Host.println("OK");
      uploadFile = FSYS.open(filename, "w");
    }

    if (!uploadFile) {
      Host.println("DEBUG Error: STILL FAILED.");
      Host.println("ERR_IMG_BEGIN:full");  // no ACK: the app must not stream rows into nothing
      return;
    }
    uploadImgId = img_id;
    Host.print("DEBUG: Opened for Write: ");
    Host.println(filename);
    Host.println("ACK_IMG_BEGIN");
    return;
  }

  if (line.startsWith("IMG_DAT:")) {
    if (uploadFile) {
      const char *p = line.c_str() + 8; // Pointer after "IMG_DAT:"
      uint16_t val;
      uint8_t writeBuf[2048];
      int writeLen = 0;
      while (*p && *(p + 1) && *(p + 2) && *(p + 3) && (writeLen < 2046)) {
        char buf[5] = {p[0], p[1], p[2], p[3], 0};
        val = (uint16_t)strtol(buf, NULL, 16);
        writeBuf[writeLen++] = (uint8_t)(val & 0xFF);
        writeBuf[writeLen++] = (uint8_t)((val >> 8) & 0xFF);
        p += 4;
      }
      if (writeLen > 0) {
        uploadFile.write(writeBuf, writeLen);
      }
      Host.println("ACK_IMG_DAT");
    }
    return;
  }

  if (line.startsWith("IMG_END")) {
    if (uploadFile) {
      uploadFile.close();
      markImageUpdated(uploadImgId);
      Host.println("DEBUG: SPIFFS File Saved");
    }
    Host.println("ACK_IMG_END");
    return;
  }

  // ALT:<button command> - what a toggle button (play/pause, mute...) turns into when touched;
  // swapped in locally the moment the finger lands, the PC confirms afterwards
  if (line.startsWith("ALT:")) {
    int id;
    String type, text, img;
    uint16_t color;
    if (!parseButtonLine(line.substring(4), id, type, text, img, color)) return;
    altItem[id].type = type;
    altItem[id].text = text;
    altItem[id].img_id = img;
    altItem[id].color = color;
    hasAlt[id] = true;
    // Make sure its image is already here when the touch comes
    if (type != "BTN" && !FSYS.exists("/" + img)) {
      Host.println("REQ_IMG:" + String(id) + "," + img);
    }
    return;
  }

  // LVL:<id>,<0..100 or -1>,<muted 0/1> - volume bar; only the bar is repainted
  if (line.startsWith("LVL:")) {
    String p = line.substring(4);
    int c1 = p.indexOf(',');
    int c2 = p.indexOf(',', c1 + 1);
    if (c1 < 0) return;
    int lid = p.substring(0, c1).toInt();
    if (lid < 0 || lid >= BTN_COUNT) return;
    int lv = (c2 < 0 ? p.substring(c1 + 1) : p.substring(c1 + 1, c2)).toInt();
    if (lv > 100) lv = 100;
    if (lv < -1) lv = -1;
    bool muted = c2 >= 0 && p.substring(c2 + 1).toInt() != 0;
    if (grid[lid].level == lv && grid[lid].levelMuted == muted) return;
    bool hide = lv < 0 && grid[lid].level >= 0;
    grid[lid].level = lv;
    grid[lid].levelMuted = muted;
    if (hide || grid[lid].needsDraw || binRemaining > 0 || isSleeping || inDiagnosticMode) {
      grid[lid].needsDraw = true;  // whole cell (removing a bar needs the picture behind it)
    } else {
      drawLevelBar(tft, gridOffsetX + (lid % GRID_COLS) * (BTN_W + GAP),
                   gridOffsetY + (lid / GRID_COLS) * (BTN_H + GAP), lid);
    }
    return;
  }

  // BTN:ID,COLOR,TEXT  or  BTN_IMG / BTN_GIF:ID,COLOR,IMG_ID,TEXT
  int id;
  String type, text, img_id;
  uint16_t color;
  if (!parseButtonLine(line, id, type, text, img_id, color)) return;

  // Same content as on screen: nothing to repaint (new files trigger markImageUpdated instead)
  if (grid[id].type == type && grid[id].text == text && grid[id].img_id == img_id &&
      grid[id].color == color && !grid[id].needsDraw) {
    return;
  }

  grid[id].type = type;
  grid[id].text = text;
  grid[id].img_id = img_id;
  grid[id].color = color;
  // Cache file status to avoid slow SPIFFS checks in draw loop
  grid[id].isMissing = (type != "BTN") && !FSYS.exists("/" + img_id);
  grid[id].needsDraw = true;
  hasAlt[id] = false;    // the ALT and the volume bar belonged to the previous content;
  grid[id].level = -1;   // the app re-sends them right after
}

// Mounts LittleFS. The first boot after the switch from SPIFFS reformats the partition and
// carries the touch calibration over, so it doesn't have to be done again.
bool mountStorage() {
  // Every playing GIF keeps a file open, so allow more than the default 10 handles
  if (FSYS.begin(false, "/littlefs", 20)) return true;

  uint8_t cal[14];
  bool haveCal = false;
  if (SPIFFS.begin(false)) {
    Host.println("[SYS] Migrating storage SPIFFS -> LittleFS (images will be re-sent)");
    fs::File f = SPIFFS.open(CALIBRATION_FILE, "r");
    if (f) {
      haveCal = f.size() == 14 && f.read(cal, 14) == 14;
      f.close();
    }
    SPIFFS.end();
  }
  if (!FSYS.begin(true, "/littlefs", 20)) return false;  // formats the partition
  if (haveCal) {
    fs::File f = FSYS.open(CALIBRATION_FILE, "w");
    if (f) {
      f.write(cal, 14);
      f.close();
    }
  }
  return true;
}

String wifiIpText() {
  return WiFi.localIP().toString();
}

void showWaitingScreen() {
  tft.fillScreen(TFT_BLACK);
  tft.setTextDatum(MC_DATUM);
  tft.setTextColor(tft.color565(127, 163, 187));
  tft.drawString("WDECK", tft.width() / 2, tft.height() / 2 - 28, 4);
  tft.setTextColor(TFT_WHITE);
  if (WiFi.status() == WL_CONNECTED) {
    String line = wifiIpText() + ":" + String(wifiPort);
    tft.drawString(line, tft.width() / 2, tft.height() / 2 + 6, 2);
    tft.setTextColor(tft.color565(138, 159, 174));
    tft.drawString("wdeck.local", tft.width() / 2, tft.height() / 2 + 26, 2);
    lastWifiScreen = line;
  } else if (wifiWanted) {
    tft.drawString(wifiConnecting ? "Wi-Fi connecting" : "Wi-Fi disconnected",
                   tft.width() / 2, tft.height() / 2 + 8, 2);
    lastWifiScreen = wifiConnecting ? "connecting" : "disconnected";
  } else {
    tft.drawString("USB Serial 250000", tft.width() / 2, tft.height() / 2 + 8, 2);
    lastWifiScreen = "usb";
  }
}

void stopMdns() {
  if (mdnsUp) {
    MDNS.end();
    mdnsUp = false;
  }
}

void startTcpServer() {
  if (wifiServerUp) {
    wifiServer.stop();
    wifiServerUp = false;
  }
  wifiServer.begin(wifiPort);
  wifiServer.setNoDelay(true);
  wifiServerUp = true;
}

void startMdns() {
  stopMdns();
  if (MDNS.begin("wdeck")) {
    MDNS.addService("wdeck", "tcp", wifiPort);
    mdnsUp = true;
  }
}

void loadWifiPrefs() {
  wifiPrefs.begin("wdeck", true);
  wifiSsid = wifiPrefs.getString("ssid", WDECK_WIFI_SSID);
  wifiPass = wifiPrefs.getString("pass", WDECK_WIFI_PASS);
  wifiPort = wifiPrefs.getUShort("port", WDECK_WIFI_PORT);
  wifiPrefs.end();
  if (wifiPort == 0) wifiPort = WDECK_WIFI_PORT;
  wifiWanted = wifiSsid.length() > 0;
}

void saveWifiPrefs() {
  wifiPrefs.begin("wdeck", false);
  wifiPrefs.putString("ssid", wifiSsid);
  wifiPrefs.putString("pass", wifiPass);
  wifiPrefs.putUShort("port", wifiPort);
  wifiPrefs.end();
}

void beginWifiConnect() {
  if (!wifiWanted || wifiSsid.length() == 0) return;
  wifiConnecting = true;
  wifiLastAttempt = millis();
  WiFi.mode(WIFI_STA);
  WiFi.setSleep(false);
  WiFi.begin(wifiSsid.c_str(), wifiPass.c_str());
}

void serviceWifi() {
  if (wifiClient && !wifiClient.connected()) {
    wifiClient.stop();
    tcpInputBuffer = "";
  }

  if (!wifiWanted) {
    wifiConnecting = false;
    return;
  }

  wl_status_t st = WiFi.status();
  if (st == WL_CONNECTED) {
    wifiConnecting = false;
    if (!wifiServerUp) startTcpServer();
    if (!mdnsUp) startMdns();
    if (wifiServerUp) {
      WiFiClient incoming = wifiServer.accept();
      if (incoming) {
        if (wifiClient && wifiClient.connected()) wifiClient.stop();
        wifiClient = incoming;
        wifiClient.setNoDelay(true);
        tcpInputBuffer = "";
      }
    }
    if (isSleeping) {
      String now = wifiIpText() + ":" + String(wifiPort);
      if (now != lastWifiScreen) showWaitingScreen();
    }
    return;
  }

  wifiConnecting = true;
  if (wifiServerUp) {
    if (wifiClient) wifiClient.stop();
    wifiServer.stop();
    wifiServerUp = false;
  }
  stopMdns();
  // Non-blocking retry: USB Serial stays readable while the radio associates.
  if (millis() - wifiLastAttempt > 8000) {
    beginWifiConnect();
  }
}

void replyWifiStatus() {
  if (WiFi.status() == WL_CONNECTED) {
    Host.print("WIFI_STATE:CONNECTED:");
    Host.print(wifiIpText());
    Host.print(":");
    Host.print(wifiPort);
    Host.print(":");
    Host.println(wifiSsid);
  } else if (wifiConnecting || wifiWanted) {
    Host.println("WIFI_STATE:CONNECTING");
  } else {
    Host.println("WIFI_STATE:DISCONNECTED");
  }
}

void waitWifiResult(unsigned long timeoutMs) {
  unsigned long start = millis();
  while (millis() - start < timeoutMs) {
    serviceWifi();
    // Keep USB Serial alive while the radio associates.
    HostChan savedRx = hostRx;
    HostChan savedReply = hostReply;
    hostUse(HOST_USB);
    while (Host.available() > 0) {
      char c = Host.read();
      if (c == '\n') {
        inputBuffer.trim();
        if (inputBuffer.length() > 0 && !inputBuffer.startsWith("WIFI_SET") &&
            inputBuffer != "WIFI_CLEAR") {
          processCommand(inputBuffer);
        }
        inputBuffer = "";
      } else if (c != '\r' && inputBuffer.length() < MAX_SERIAL_BUF) {
        inputBuffer += c;
      }
    }
    hostRx = savedRx;
    hostReply = savedReply;
    if (WiFi.status() == WL_CONNECTED) return;
    delay(20);
    yield();
  }
}

void handleWifiCommand(const String &line) {
  if (line == "WIFI_STATUS") {
    replyWifiStatus();
    return;
  }
  if (line == "WIFI_CLEAR") {
    wifiSsid = "";
    wifiPass = "";
    wifiWanted = false;
    wifiConnecting = false;
    saveWifiPrefs();
    if (wifiClient) wifiClient.stop();
    if (wifiServerUp) {
      wifiServer.stop();
      wifiServerUp = false;
    }
    stopMdns();
    WiFi.disconnect(true, true);
    Host.println("WIFI_OK:CLEARED");
    if (isSleeping) showWaitingScreen();
    return;
  }
  if (line.startsWith("WIFI_SET:")) {
    String rest = line.substring(9);
    int tab = rest.indexOf('\t');
    String ssid = tab < 0 ? rest : rest.substring(0, tab);
    String pass = tab < 0 ? "" : rest.substring(tab + 1);
    int tab2 = pass.indexOf('\t');
    if (tab2 >= 0) {
      int p = pass.substring(tab2 + 1).toInt();
      pass = pass.substring(0, tab2);
      if (p > 0 && p < 65536) wifiPort = (uint16_t)p;
    }
    ssid.trim();
    if (ssid.length() == 0) {
      Host.println("WIFI_ERR:ssid");
      return;
    }
    wifiSsid = ssid;
    wifiPass = pass;
    wifiWanted = true;
    saveWifiPrefs();
    if (wifiClient) wifiClient.stop();
    stopMdns();
    if (wifiServerUp) {
      wifiServer.stop();
      wifiServerUp = false;
    }
    WiFi.disconnect(true, false);
    beginWifiConnect();
    waitWifiResult(15000);
    if (WiFi.status() == WL_CONNECTED) {
      startTcpServer();
      startMdns();
      Host.print("WIFI_OK:");
      Host.print(wifiIpText());
      Host.print(":");
      Host.println(wifiPort);
    } else {
      Host.println("WIFI_ERR:timeout");
    }
    return;
  }
  Host.println("WIFI_ERR:unknown");
}

void pumpHostChan(HostChan chan, String &buf) {
  hostUse(chan);
  while (binRemaining == 0 && Host.available() > 0) {
    char c = Host.read();
    if (c == '\n') {
      buf.trim();
      if (buf.length() > 0) processCommand(buf);
      buf = "";
    } else if (c != '\r' && buf.length() < MAX_SERIAL_BUF) {
      buf += c;
    }
  }
}

void setup() {
#if defined(ARDUINO_USB_MODE) && (ARDUINO_USB_MODE == 0)
  USB.productName("DIY Wdeck");
  USB.manufacturerName("Wdeck Team");
  USB.begin();
#endif
  Serial.setRxBufferSize(16384);
  Serial.begin(DEFAULT_BAUD); // UART bridges start here; the app negotiates a faster rate
#if !ARDUINO_USB_CDC_ON_BOOT
  Serial.setRxFIFOFull(RX_FIFO_IRQ_BYTES);
  Serial.onReceiveError(onSerialError);
#endif
  loadWifiPrefs();
  if (wifiWanted) beginWifiConnect();

  tft.init();
  tft.setRotation(1);
#ifdef WDECK_TOUCH_SCLK
  touch.begin();
#endif

#ifdef WDECK_RGB_LED
  // Boards with an RGB LED on board (the 3.5" CYD; the app sets WDECK_RGB_LED in User_Setup.h):
  // it is active low, so drive it high to keep it dark
  const int rgbLed[] = {WDECK_RGB_LED};
  for (int pin : rgbLed) { pinMode(pin, OUTPUT); digitalWrite(pin, HIGH); }
#endif

#if WDECK_L
  // See the TODO above GRID_COLS near the top of this file: until the second panel's/touch
  // controller's wiring is known, this build still only drives the one `tft` object configured
  // in TFT_eSPI's User_Setup.h, so the 6x5 grid lands on a single physical panel.
  Host.println("[WARN] WDECK_L build: dual-panel routing not implemented (see TODO near "
                  "GRID_COLS in wdeck_firmware.ino) - do not rely on this for real L hardware yet.");
#endif

  // Only now: tft.init() makes TFT_BL a plain output and drives it high, which would take the
  // pin away from the PWM unit again - the backlight would be stuck at full brightness.
  ledcAttach(TFT_BL, 5000, BL_PWM_BITS);
  showBacklight(backlightLevel);

  showLoadingScreen();
  animateProgress(15);  // booting

  delay(100);
  Host.println("\n[SYS] WDECK BOOTING 250K...");
  diagnoseDisplay();

  animateProgress(40);  // mounting storage
  if (!mountStorage()) {
    Host.println("[ERR] Storage Mount FAILED");
  } else {
    Host.println("[OK ] Storage Mount OK");
    FSYS.remove(BIN_TMP);  // leftover of an upload interrupted by a reset
    animateProgress(80);  // loading the touch calibration
    bool calLoaded = load_touch_calibration();

    // Auto-trigger calibration if missing or invalid, with safety delay
    if (!calLoaded) {
      Host.println("[SYS] Touch calibration required.");
      full_calibrate_process();
    }
  }

  initCellShape();
  for (int i = 0; i < BTN_COUNT; i++) gifTextTop[i] = BTN_H;
  cellSprReady = cellSpr.createSprite(BTN_W, BTN_H) != nullptr;
  Host.print("[SYS] Cell sprite: ");
  Host.println(cellSprReady ? "OK" : "no RAM, direct drawing");

  animateProgress(100);  // ready
  delay(300);
  serviceWifi();
  showWaitingScreen();

  for (int i = 0; i < BTN_COUNT; i++) {
    grid[i].needsDraw = false;
  }
  lastCommTime = millis();
}

// Instant touch feedback: recolors only the 3px border, so the image/GIF inside is untouched
// and restoring it is just as cheap
void drawPressBorder(int id, bool pressed) {
  if (id < 0 || id >= BTN_COUNT || grid[id].type == "") return;
  if (grid[id].type == "BTN" && grid[id].text.length() == 0 && grid[id].color == 0) return;  // empty slot
  int x = gridOffsetX + (id % GRID_COLS) * (BTN_W + GAP);
  int y = gridOffsetY + (id / GRID_COLS) * (BTN_H + GAP);
  uint16_t c = pressed ? TFT_WHITE : grid[id].color;
  drawCellFrame(tft, x, y, c, false);
}

void loop() {
  serviceWifi();

  // 1. NON-BLOCKING HOST I/O (USB Serial and Wi-Fi TCP, highest priority)
  if (binRemaining > 0) {
    pumpBinaryUpload();
  } else if (draining) {
    drainSerial();
  } else {
    pumpHostChan(HOST_USB, inputBuffer);
    pumpHostChan(HOST_TCP, tcpInputBuffer);
  }

#if !ARDUINO_USB_CDC_ON_BOOT
  // Lost bytes: the app lowers the line rate when this happens above the default rate
  if (uartErrors) {
    uint16_t n = uartErrors;
    uartErrors = 0;
    hostUse(HOST_USB);
    Host.print("LINK_ERR:");
    Host.print(n);
    Host.print(",");
    Host.println(currentBaud);
  }
#endif

  // New line rate not confirmed by the app: fall back so it can reach us again
  if (baudProbationStart && millis() - baudProbationStart > 3000) {
    revertBaud();
  }

  // A list of pictures to keep that stopped halfway (the app quit, the cable came out) is thrown
  // away - sweeping on it would delete everything whose id had not arrived yet
  if (keepNames && millis() - keepLastLine > KEEP_TIMEOUT_MS) {
    dropKeepList();
    hostUseEvents();
    Host.println("ERR_KEEP:timeout");
  }

  // Watchdog check for Sleep Mode (10 seconds timeout)
  if (!isSleeping && (millis() - lastCommTime > 10000)) {
    backlightTarget = 0;
    isSleeping = true;
    showWaitingScreen();
#if !ARDUINO_USB_CDC_ON_BOOT
    // The app is gone; it will reconnect by probing the default rate first
    if (currentBaud != DEFAULT_BAUD) {
      previousBaud = DEFAULT_BAUD;
      revertBaud();
    }
#endif
  }

  serviceBacklight();

  // 2. ULTRA-FAST TOUCH POLLING
  hostUseEvents();
  if (!isSleeping) {
    uint16_t tx, ty;
    if (touch.getTouch(&tx, &ty)) {
      lastTouchAt = millis();
      if (inDiagnosticMode) {
        // Touch near top-left "EXIT" box
        if (tx < 60 && ty < 40) {
          inDiagnosticMode = false;
          Host.println("EXIT_TEST");
          clearScreen();
          for (int i = 0; i < BTN_COUNT; i++) {
            grid[i].needsDraw = true;
          }
        }
      } else {
        // The gap between two keys belongs to the nearer one (+ GAP / 2), so a finger on the
        // edge of a key lands on that key and not on its neighbour
        int col = ((int)tx - gridOffsetX + GAP / 2) / (BTN_W + GAP);
        int row = ((int)ty - gridOffsetY + GAP / 2) / (BTN_H + GAP);
        int id = ((int)tx + GAP / 2 >= gridOffsetX && (int)ty + GAP / 2 >= gridOffsetY &&
                  col < GRID_COLS && row < GRID_ROWS)
                     ? row * GRID_COLS + col : -1;
        if (touchDebug && id >= 0) {
            Host.print("TDBG:");
            Host.print(tx); Host.print(","); Host.print(ty); Host.print(","); Host.println(id);
        }
        // A finger resting near a gap reads as the neighbouring key now and then: only a
        // reading repeated KEY_SWITCH_READS times really moves the press to that key
        if (id != pressedId && pressedId >= 0) {
          candidateReads = (id == candidateId) ? candidateReads + 1 : 1;
          candidateId = id;
          if (candidateReads < KEY_SWITCH_READS) id = pressedId;
        } else {
          candidateId = -1;
          candidateReads = 0;
        }

        if (id != pressedId) {
          if (pressedId >= 0) {
            Host.print("REL:");  // finger slid off the key
            Host.println(pressedId);
            drawPressBorder(pressedId, false);
          }
          pressedId = id;
          pressStartAt = lastTouchAt;
          lastHoldAt = 0;
          if (id >= 0) {
            Host.print("TOUCH:");      // first, so the PC starts working right away
            Host.println(id);
            if (hasAlt[id]) swapToAlt(id);  // e.g. play -> pause icon, without waiting for the PC
            drawPressBorder(id, true);
          }
        } else if (id >= 0 && lastTouchAt - pressStartAt >= HOLD_DELAY_MS &&
                   lastTouchAt - lastHoldAt >= HOLD_REPEAT_MS) {
          // Finger still down on the same key: repeat (the app decides which keys use it)
          lastHoldAt = lastTouchAt;
          Host.print("HOLD:");
          Host.println(id);
        }
      }
    } else if (pressedId >= 0 && millis() - lastTouchAt >
               (lastHoldAt ? HOLD_RELEASE_DEBOUNCE_MS : RELEASE_DEBOUNCE_MS)) {
      // Short gaps in the touch reading are not a release (no double triggers).
      // REL lets the app tell a short press from a long one (HOLD) on keys with a long-press action
      Host.print("REL:");
      Host.println(pressedId);
      drawPressBorder(pressedId, false);
      pressedId = -1;
      candidateId = -1;
      candidateReads = 0;
    }
  } else {
    pressedId = -1;
    candidateId = -1;
    candidateReads = 0;
  }

  // 3. EFFICIENT REDRAWING
  // Not while an upload streams in: reading images/GIFs from flash blocks the UART interrupt
  if (!inDiagnosticMode && binRemaining == 0 && !isSleeping) {
    for (int i = 0; i < BTN_COUNT; i++) {
      if (!grid[i].needsDraw) continue;
      drawButton(i);
      if (i == pressedId) drawPressBorder(i, true);  // an update arrived while the finger is down
    }
    serviceGifs();
  }
}
