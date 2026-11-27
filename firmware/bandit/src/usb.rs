//! The USB port as a device of its own (firmware 0.26): plugged into a computer, the dongle is a
//! USB keyboard, mouse and media keys called Bandit (the computer report map, as over Bluetooth),
//! one more host for gestures with no pairing, and its console (the same commands and logs as the
//! chip's USB-serial, which it replaces). The C side is components/bandit_usb (TinyUSB).
//!
//! NVS "usb" says which the port is: 0 the chip's USB-serial (espflash flashes it), 1 the device,
//! 2 the device on trial. `usb device` sets 2 and restarts: the device has 2 minutes to hear a
//! console line, or the port goes back to the USB-serial with a restart, so a device a computer
//! can't talk to can't lock out the console. `usb serial` and `usb download` (the ROM's download
//! mode, for espflash) give it back.

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use esp_idf_svc::nvs::{EspDefaultNvsPartition, EspNvs, NvsDefault};
use log::{info, warn};

use crate::remote::Remote;

/// The USB host's handle among the Bluetooth ones (theirs are small).
pub const HANDLE: u16 = 0x100;
/// Its place in the saved hosts, which are kept by address.
pub const ADDR: [u8; 6] = *b"USB\0\0\0";
const KEY: &str = "usb";
const TRIAL: Duration = Duration::from_secs(120);
/// A computer that has the port this soon after starting is the one the dongle lives on (kiwi:
/// power and the console), not a host, until it's plugged in again: plugging in is asking for it.
const HOT_PLUG: Duration = Duration::from_secs(20);
/// In use or not for this long before it counts (a suspend can be a blip).
const STEADY: Duration = Duration::from_secs(1);

extern "C" {
    fn bandit_usb_start(serial: *const core::ffi::c_char, report_map: *const u8, report_map_len: u16) -> i32;
    fn bandit_usb_mounted() -> bool;
    fn bandit_usb_in_use() -> bool;
    fn bandit_usb_mounts() -> u32;
    fn bandit_usb_report(id: u8, data: *const u8, len: u8) -> bool;
    fn bandit_usb_read(buffer: *mut u8, len: usize, timeout_ms: u32) -> usize;
    fn bandit_usb_write(data: *const u8, len: usize);
    fn bandit_usb_route_to_serial();
    fn bandit_usb_restart(download: bool);
}

static ON: AtomicBool = AtomicBool::new(false);
static TRYING: AtomicBool = AtomicBool::new(false);
static HEARD: AtomicBool = AtomicBool::new(false);

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Mode { Serial, Device, Trial }

pub fn mode(nvs: &EspNvs<NvsDefault>) -> Mode {
    match nvs.get_u8(KEY).ok().flatten() { Some(1) => Mode::Device, Some(2) => Mode::Trial, _ => Mode::Serial }
}

fn save(nvs: &mut EspNvs<NvsDefault>, mode: Mode) {
    let code = match mode { Mode::Serial => 0, Mode::Device => 1, Mode::Trial => 2 };
    if let Err(error) = nvs.set_u8(KEY, code) { warn!("USB: couldn't save the mode: {error}"); }
}

/// The device is running (the console is on USB, not the chip's USB-serial).
pub fn on() -> bool { ON.load(Ordering::Relaxed) }

/// A computer has the device configured.
pub fn mounted() -> bool { on() && unsafe { bandit_usb_mounted() } }

/// Starts the device if NVS asks for it; else makes sure the port is the chip's USB-serial.
pub fn start(partition: &EspDefaultNvsPartition, report_map: &'static [u8]) {
    let Ok(mut nvs) = EspNvs::new(partition.clone(), "np", true) else { return };
    let mode = mode(&nvs);
    if mode == Mode::Serial {
        unsafe { bandit_usb_route_to_serial() };
        return;
    }
    let mut chip = [0u8; 6];
    unsafe { esp_idf_svc::sys::esp_efuse_mac_get_default(chip.as_mut_ptr()) };
    let serial = std::ffi::CString::new(chip.iter().map(|b| format!("{b:02X}")).collect::<String>()).expect("hex");
    let rc = unsafe { bandit_usb_start(serial.as_ptr(), report_map.as_ptr(), report_map.len() as u16) };
    if rc != 0 {
        warn!("USB: the device didn't start ({rc}); the port is the USB-serial again");
        save(&mut nvs, Mode::Serial);
        unsafe { bandit_usb_route_to_serial() };
        return;
    }
    ON.store(true, Ordering::Relaxed);
    if mode != Mode::Trial { return; }
    TRYING.store(true, Ordering::Relaxed);
    info!("USB: on trial: a console line within {} s keeps it", TRIAL.as_secs());
    let spawned = crate::memory::spawn(c"usb trial", 3072, move || {
        std::thread::sleep(TRIAL);
        if HEARD.load(Ordering::Relaxed) { return; }
        warn!("USB: nothing heard on its console in {} s: back to the USB-serial", TRIAL.as_secs());
        save(&mut nvs, Mode::Serial);
        std::thread::sleep(Duration::from_millis(300));
        unsafe { bandit_usb_restart(false) };
    });
    if let Err(error) = spawned { warn!("USB: trial thread: {error}"); }
}

/// A console line came in over USB: on trial, the device stays.
pub fn heard(nvs: &mut EspNvs<NvsDefault>) {
    if HEARD.swap(true, Ordering::Relaxed) || !TRYING.load(Ordering::Relaxed) { return; }
    save(nvs, Mode::Device);
    info!("USB: kept (the port is the device from now on; `usb serial` gives it back)");
}

/// Console input (blocks up to `timeout`).
pub fn read(buffer: &mut [u8], timeout: Duration) -> usize {
    unsafe { bandit_usb_read(buffer.as_mut_ptr(), buffer.len(), timeout.as_millis() as u32) }
}

/// Console output (a log line).
pub fn write(bytes: &[u8]) { if on() { unsafe { bandit_usb_write(bytes.as_ptr(), bytes.len()) } } }

/// One input report to the computer on the USB port.
pub fn report(id: u8, data: &[u8]) -> bool { on() && unsafe { bandit_usb_report(id, data.as_ptr(), data.len() as u8) } }

/// `usb`, `usb device`, `usb serial`, `usb download`.
pub fn command(nvs: &std::sync::Mutex<EspNvs<NvsDefault>>, arg: &str) {
    match arg {
        "" => info!("USB: {:?} now, {:?} saved, {}", if on() { Mode::Device } else { Mode::Serial },
                    mode(&nvs.lock().unwrap()), if mounted() { "a computer has it" } else { "no computer" }),
        "device" | "serial" | "download" => {
            save(&mut nvs.lock().unwrap(), if arg == "device" { Mode::Trial } else { Mode::Serial });
            info!("USB: {} Restarting.", match arg {
                "device" => "the device from the next boot, on trial: send a console line on its port within 2 minutes",
                "serial" => "the chip's USB-serial from the next boot.",
                _ => "the ROM's download mode on the USB-serial (espflash), then the USB-serial.",
            });
            std::thread::sleep(Duration::from_millis(300));
            unsafe { bandit_usb_restart(arg == "download") };
        }
        _ => warn!("CONTROL: usb [device|serial|download]"),
    }
}

/// Tells `remote` when a computer starts using the device (`in_use`) or stops: unplugged, or
/// asleep. The computer the dongle started on isn't a host (HOT_PLUG) until it's plugged in again.
pub fn watch(remote: Remote) {
    if !on() { return; }
    let started = Instant::now();
    let spawned = crate::memory::spawn(c"usb", 3072, move || {
        let poll = Duration::from_millis(250);
        let (mut reading, mut since) = (false, Instant::now());
        // The host's state as last told, the plug (mount number) it was told for, and the one
        // the dongle started on.
        let (mut host, mut told, mut home) = (false, None, None);
        loop {
            let (now, mount) = unsafe { (bandit_usb_in_use(), bandit_usb_mounts()) };
            if now != reading { (reading, since) = (now, Instant::now()); }
            std::thread::sleep(poll);
            if since.elapsed() < STEADY { continue; }
            if now && home.is_none() && started.elapsed() < HOT_PLUG {
                home = Some(mount);
                info!("USB: the computer the dongle started on has the port (power, the console): not a host until it's plugged in again");
            }
            let wanted = now && home != Some(mount);
            if wanted != host {
                host = wanted;
                remote.usb_changed(wanted, told != Some(mount));
                if wanted { told = Some(mount); }
            }
        }
    });
    if let Err(error) = spawned { warn!("USB: watch thread: {error}"); }
}
