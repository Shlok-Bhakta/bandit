# The dongle as a USB device (src/usb.rs): TinyUSB through Espressif's esp_tinyusb (idf_component.yml).
idf_component_register(SRCS "bandit_usb.c" INCLUDE_DIRS "include")
