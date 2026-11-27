// The dongle as a USB device (see include/bandit_usb.h and src/usb.rs).

#include <stdarg.h>
#include <stdio.h>
#include <string.h>

#include "freertos/FreeRTOS.h"
#include "freertos/semphr.h"
#include "freertos/stream_buffer.h"
#include "esp_log.h"
#include "esp_system.h"
#include "soc/rtc_cntl_reg.h"
#include "soc/usb_serial_jtag_reg.h"
#include "tinyusb.h"
#include "tusb_cdc_acm.h"

#include "bandit_usb.h"

static const char *TAG = "bandit_usb";

enum { ITF_CDC = 0, ITF_CDC_DATA, ITF_HID, ITF_COUNT };
#define EP_CDC_NOTIFY 0x81
#define EP_CDC_OUT 0x02
#define EP_CDC_IN 0x82
#define EP_HID_IN 0x83
#define DESC_LEN (TUD_CONFIG_DESC_LEN + TUD_CDC_DESC_LEN + TUD_HID_DESC_LEN)

// Espressif's vendor ID with TinyUSB's product ID for a console and a HID (0x4000, +1 CDC, +4
// HID), as esp_tinyusb's own descriptor would give it: computers that already let you at an ESP32's
// port (kiwi's udev rule) let you at this one. The name is what they show: Bandit.
static const tusb_desc_device_t DEVICE = {
    .bLength = sizeof(tusb_desc_device_t),
    .bDescriptorType = TUSB_DESC_DEVICE,
    .bcdUSB = 0x0200,
    // A console and a HID: interface association descriptors.
    .bDeviceClass = TUSB_CLASS_MISC,
    .bDeviceSubClass = MISC_SUBCLASS_COMMON,
    .bDeviceProtocol = MISC_PROTOCOL_IAD,
    .bMaxPacketSize0 = CFG_TUD_ENDPOINT0_SIZE,
    .idVendor = 0x303A,
    .idProduct = 0x4005,
    .bcdDevice = 0x0100,
    .iManufacturer = 1,
    .iProduct = 2,
    .iSerialNumber = 3,
    .bNumConfigurations = 1,
};

static uint8_t s_config[DESC_LEN];
static const uint8_t *s_report_map;
static char s_serial[24];
static const char *s_strings[] = {
    (const char[]){0x09, 0x04}, // English
    "Bandit",                   // manufacturer
    "Bandit",                   // product
    s_serial,
    "Bandit console",
    "Bandit keyboard",
};

static StreamBufferHandle_t s_input;
static SemaphoreHandle_t s_output;

uint8_t const *tud_hid_descriptor_report_cb(uint8_t instance) {
    (void)instance;
    return s_report_map;
}

uint16_t tud_hid_get_report_cb(uint8_t instance, uint8_t report_id, hid_report_type_t report_type, uint8_t *buffer, uint16_t reqlen) {
    (void)instance; (void)report_id; (void)report_type; (void)buffer; (void)reqlen;
    return 0;
}

// The keyboard's LEDs: not shown.
void tud_hid_set_report_cb(uint8_t instance, uint8_t report_id, hid_report_type_t report_type, uint8_t const *buffer, uint16_t bufsize) {
    (void)instance; (void)report_id; (void)report_type; (void)buffer; (void)bufsize;
}

static void on_rx(int itf, cdcacm_event_t *event) {
    (void)event;
    uint8_t buffer[64];
    size_t n = 0;
    while (tinyusb_cdcacm_read(itf, buffer, sizeof buffer, &n) == ESP_OK && n > 0) {
        xStreamBufferSend(s_input, buffer, n, 0);
    }
}

void bandit_usb_write(const uint8_t *data, size_t len) {
    // Only while a terminal has the port open (DTR): what was written before it opened would
    // reach it before its settings, and Linux's default echo sends it back as commands.
    if (!s_output || !tud_cdc_n_connected(ITF_CDC)) return;
    // A line logged while writing one (by the USB stack itself) is dropped, not deadlocked on.
    if (xSemaphoreGetMutexHolder(s_output) == xTaskGetCurrentTaskHandle()) return;
    if (xSemaphoreTake(s_output, pdMS_TO_TICKS(20)) != pdTRUE) return;
    // A terminal reading slowly gets a few milliseconds to make room before the rest is dropped.
    for (int waited = 0; len > 0 && waited <= 10; waited++) {
        size_t sent = tinyusb_cdcacm_write_queue(ITF_CDC, data, len);
        data += sent;
        len -= sent;
        tinyusb_cdcacm_write_flush(ITF_CDC, 0);
        if (len > 0) vTaskDelay(1);
    }
    xSemaphoreGive(s_output);
}

// Every ESP-IDF log line (and the Rust logger's, which writes through esp_log) to the console.
static int log_to_usb(const char *format, va_list args) {
    char line[320];
    int n = vsnprintf(line, sizeof line, format, args);
    if (n > 0) bandit_usb_write((const uint8_t *)line, n < (int)sizeof line ? (size_t)n : sizeof line - 1);
    return n;
}

int bandit_usb_start(const char *serial, const uint8_t *report_map, uint16_t report_map_len) {
    strncpy(s_serial, serial, sizeof s_serial - 1);
    s_report_map = report_map;
    const uint8_t config[] = {
        TUD_CONFIG_DESCRIPTOR(1, ITF_COUNT, 0, DESC_LEN, TUSB_DESC_CONFIG_ATT_REMOTE_WAKEUP, 100),
        TUD_CDC_DESCRIPTOR(ITF_CDC, 4, EP_CDC_NOTIFY, 8, EP_CDC_OUT, EP_CDC_IN, 64),
        TUD_HID_DESCRIPTOR(ITF_HID, 5, HID_ITF_PROTOCOL_NONE, report_map_len, EP_HID_IN, 16, 1),
    };
    memcpy(s_config, config, sizeof config);
    s_input = xStreamBufferCreate(2048, 1);
    s_output = xSemaphoreCreateMutex();
    if (!s_input || !s_output) return ESP_ERR_NO_MEM;
    const tinyusb_config_t usb = {
        .device_descriptor = &DEVICE,
        .string_descriptor = s_strings,
        .string_descriptor_count = sizeof s_strings / sizeof s_strings[0],
        .external_phy = false,
        .configuration_descriptor = s_config,
    };
    esp_err_t err = tinyusb_driver_install(&usb);
    if (err != ESP_OK) return err;
    const tinyusb_config_cdcacm_t console = {
        .usb_dev = TINYUSB_USBDEV_0,
        .cdc_port = TINYUSB_CDC_ACM_0,
        .callback_rx = on_rx,
    };
    err = tusb_cdc_acm_init(&console);
    if (err != ESP_OK) return err;
    esp_log_set_vprintf(log_to_usb);
    ESP_LOGI(TAG, "USB: Bandit (keyboard, mouse, media keys, console), serial %s", s_serial);
    return ESP_OK;
}

bool bandit_usb_mounted(void) { return tud_mounted(); }

bool bandit_usb_in_use(void) { return tud_mounted() && !tud_suspended(); }

static volatile uint32_t s_mounts;

void tud_mount_cb(void) { s_mounts++; }

uint32_t bandit_usb_mounts(void) { return s_mounts; }

bool bandit_usb_report(uint8_t id, const uint8_t *data, uint8_t len) {
    if (!tud_mounted()) return false;
    if (tud_suspended()) { tud_remote_wakeup(); return false; }
    for (int waited = 0; !tud_hid_ready(); waited++) {
        if (waited >= 20) return false;
        vTaskDelay(pdMS_TO_TICKS(1));
    }
    return tud_hid_report(id, data, len);
}

size_t bandit_usb_read(uint8_t *buffer, size_t len, uint32_t timeout_ms) {
    if (!s_input) { vTaskDelay(pdMS_TO_TICKS(timeout_ms)); return 0; }
    return xStreamBufferReceive(s_input, buffer, len, pdMS_TO_TICKS(timeout_ms));
}

void bandit_usb_route_to_serial(void) {
    // The PHY's owner is kept in the RTC domain, which a software reset doesn't clear: after the
    // device (or a crash while it ran) the chip's USB-serial would stay unplugged until power-off.
    CLEAR_PERI_REG_MASK(RTC_CNTL_USB_CONF_REG, RTC_CNTL_SW_HW_USB_PHY_SEL | RTC_CNTL_SW_USB_PHY_SEL | RTC_CNTL_USB_PAD_ENABLE);
    CLEAR_PERI_REG_MASK(USB_SERIAL_JTAG_CONF0_REG, USB_SERIAL_JTAG_PHY_SEL);
    SET_PERI_REG_MASK(USB_SERIAL_JTAG_CONF0_REG, USB_SERIAL_JTAG_USB_PAD_ENABLE);
}

void bandit_usb_restart(bool download) {
    if (s_input) {
        tud_disconnect();
        vTaskDelay(pdMS_TO_TICKS(100));
    }
    bandit_usb_route_to_serial();
    // The ROM's download mode on the USB-serial, for espflash.
    if (download) REG_WRITE(RTC_CNTL_OPTION1_REG, RTC_CNTL_FORCE_DOWNLOAD_BOOT);
    esp_restart();
}
