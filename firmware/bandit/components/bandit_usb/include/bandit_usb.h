// The dongle as a USB device: a keyboard, mouse and media keys (the computer report map, the same
// reports as over Bluetooth) and a serial console, all called Bandit. Declared again in src/usb.rs.
#pragma once

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

// Takes the USB port from the chip's USB-serial (its console until a reboot) and starts TinyUSB.
// `report_map` must outlive the device. Logs go to the console from then on.
int bandit_usb_start(const char *serial, const uint8_t *report_map, uint16_t report_map_len);
// Configured by a host (asleep or not: a report wakes it).
bool bandit_usb_mounted(void);
// Configured and not suspended: a computer is using it (unplugged reads as suspended: the port
// can't see VBUS; so does a computer asleep).
bool bandit_usb_in_use(void);
// How many times a host has configured it since boot: a new number is a new plug (or a host that
// started again).
uint32_t bandit_usb_mounts(void);
// One input report (`data` without its id); waits up to 20 ms for the endpoint.
bool bandit_usb_report(uint8_t id, const uint8_t *data, uint8_t len);
// Console input: waits up to `timeout_ms` for bytes.
size_t bandit_usb_read(uint8_t *buffer, size_t len, uint32_t timeout_ms);
// Console output; dropped while no terminal has the port open (DTR off: the tools in tools/ turn it
// on for this port, never for the chip's USB-serial, which resets on it).
void bandit_usb_write(const uint8_t *data, size_t len);
// The USB port back to the chip's USB-serial (at boot, unless the device is wanted).
void bandit_usb_route_to_serial(void);
// Restarts with the port given back to the chip's USB-serial (`download`: in the ROM's download mode).
void bandit_usb_restart(bool download);
