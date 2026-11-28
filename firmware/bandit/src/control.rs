//! The private control service for the Bandit app (CONTROL.md): status, text commands,
//! the log, and firmware updates. Every characteristic needs an encrypted (bonded) link, and
//! commands, updates and the log a host besides (`Remote::accepted`): NimBLE lets anyone connected
//! subscribe, and a device refused for pairing outside a window is encrypted until it's gone.

use std::sync::atomic::{AtomicBool, AtomicU16, AtomicU32, Ordering};
use std::sync::Arc;
use std::time::Duration;

use esp32_nimble::utilities::mutex::Mutex;
use esp32_nimble::utilities::BleUuid;
use esp32_nimble::{uuid128, BLECharacteristic, BLEDevice, NimbleProperties};
use log::{info, warn};

use crate::ota::{self, Updater};
use band_core::events::BatteryDetail;
use crate::profiles;
use crate::remote::{keys, Action, Kind, MediaKey, Remote};

pub const SERVICE: BleUuid = uuid128!("4e500100-3c1a-4e0b-9d1e-6f2b5a7c8d90");
const STATUS: BleUuid = uuid128!("4e500101-3c1a-4e0b-9d1e-6f2b5a7c8d90");
const COMMAND: BleUuid = uuid128!("4e500102-3c1a-4e0b-9d1e-6f2b5a7c8d90");
const LOG: BleUuid = uuid128!("4e500103-3c1a-4e0b-9d1e-6f2b5a7c8d90");
const UPDATE: BleUuid = uuid128!("4e500104-3c1a-4e0b-9d1e-6f2b5a7c8d90");
const CHANGED: BleUuid = uuid128!("4e500105-3c1a-4e0b-9d1e-6f2b5a7c8d90");

/// `band pause` / the G0 button (the XIAO's BOOT): the band is released so the phone app can use it.
pub static PAUSED: AtomicBool = AtomicBool::new(false);
/// The G0 button was pressed (it toggled `PAUSED`), or held 2 s (pair a computer): the control
/// thread logs it and opens the window.
pub static BUTTON_PRESSED: AtomicBool = AtomicBool::new(false);
pub static BUTTON_HELD: AtomicBool = AtomicBool::new(false);

/// For the serial console's `OTA` lines (tests an update over USB without the app).
static UPDATER: std::sync::OnceLock<Updater> = std::sync::OnceLock::new();

/// `OTA <base64 Update-characteristic write> <first 8 hex of its SHA-256>` from serial: the same
/// protocol as the app's. Serial drops bytes when the dongle is busy (Bluetooth writes arrive whole
/// and checked), so each line carries a checksum; a damaged line is dropped and the gap re-requested.
pub fn serial_update(line: &str) {
    use base64::Engine;
    use sha2::Digest;
    let Some(updater) = UPDATER.get() else { return warn!("UPDATE: not ready") };
    let (encoded, check) = line.rsplit_once(' ').unwrap_or((line, ""));
    let Ok(bytes) = base64::engine::general_purpose::STANDARD.decode(encoded) else { return };
    // The check is the digest's first 4 bytes in hex, compared as a number (no allocations). The
    // crash once seen here (0.23.4, 0.23.9-22, some 0.24.4 builds) was `submit` realigning its
    // stack without movsp (queue.rs).
    let digest = sha2::Sha256::digest(&bytes);
    let expected = u32::from_be_bytes([digest[0], digest[1], digest[2], digest[3]]);
    if check.len() == 8 && u32::from_str_radix(check, 16).ok() == Some(expected) { updater.write_blocking(&bytes) }
}
pub fn paused() -> bool { PAUSED.load(Ordering::SeqCst) }

/// The band's connection handle while it's connected (for its signal strength).
static BAND_LINK: AtomicU16 = AtomicU16::new(NO_LINK);
const NO_LINK: u16 = u16::MAX;
/// `SIGNAL on` (serial): the signal strengths are logged every second, for walking a dongle
/// plugged in somewhere through the house (the Cardputer's signal screen logs them too).
pub static SIGNAL_LOG: AtomicBool = AtomicBool::new(false);

/// The band is connected on `handle` until this is dropped.
pub struct BandLink;

impl BandLink {
    pub fn new(handle: u16) -> Self {
        BAND_LINK.store(handle, Ordering::Relaxed);
        BandLink
    }
}

impl Drop for BandLink {
    fn drop(&mut self) { BAND_LINK.store(NO_LINK, Ordering::Relaxed); BAND_LIVE.store(false, Ordering::Relaxed); }
}

/// The band's session is live on `BAND_LINK` (set by the band's task).
pub static BAND_LIVE: AtomicBool = AtomicBool::new(false);

/// How strongly connection `handle`'s last packet arrived, in dBm.
pub fn rssi(handle: u16) -> Option<i8> {
    let mut rssi = 0i8;
    // Not the USB host's (NimBLE logs every unknown handle it's asked about).
    (handle != NO_LINK && handle != crate::usb::HANDLE && unsafe { esp_idf_svc::sys::ble_gap_conn_rssi(handle, &mut rssi) } == 0).then_some(rssi)
}

pub fn band_rssi() -> Option<i8> { rssi(BAND_LINK.load(Ordering::Relaxed)) }

/// How the band's own requests for fewer skipped events than `LINK_LATENCY` are answered
/// (`power hold ours|decline|off`): with `LINK_LATENCY` (the default), declined, or as asked. Coming
/// back from standby the band asks for none after every update of ours, at once.
pub static LINK_HOLD: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(HOLD_OURS);
pub const HOLD_AS_ASKED: u8 = 0;
pub const HOLD_OURS: u8 = 1;
pub const HOLD_DECLINE: u8 = 2;

/// The answer to the band's request for other link parameters (on the Bluetooth host's task:
/// nothing formatted here). False declines it.
pub fn answer_band_link(peer: &esp_idf_svc::sys::ble_gap_upd_params, ours: &mut esp_idf_svc::sys::ble_gap_upd_params) -> bool {
    let want = LINK_LATENCY.load(Ordering::Relaxed);
    // While the session is set up, the band's round trips want every event.
    let mode = if peer.latency < want && BAND_LIVE.load(Ordering::Relaxed) { LINK_HOLD.load(Ordering::Relaxed) } else { HOLD_AS_ASKED };
    if mode == HOLD_OURS {
        ours.latency = want;
        ours.supervision_timeout = ours.supervision_timeout.max(((want + 1) * peer.itvl_max / 8 * 6).min(3200));
    }
    note_link(LinkNote::Asked { itvl_min: peer.itvl_min, itvl_max: peer.itvl_max, latency: peer.latency,
                                timeout: peer.supervision_timeout, answer: mode });
    mode != HOLD_DECLINE
}
static mut LINK_LISTENER: esp_idf_svc::sys::ble_gap_event_listener = unsafe { core::mem::zeroed() };
static LINK_LISTENING: std::sync::Once = std::sync::Once::new();

/// Logs what came of each update of the band's link.
pub fn watch_band_link() {
    LINK_LISTENING.call_once(|| unsafe {
        let rc = esp_idf_svc::sys::ble_gap_event_listener_register(core::ptr::addr_of_mut!(LINK_LISTENER), Some(on_link_event), core::ptr::null_mut());
        if rc != 0 { warn!("band link: couldn't listen for its updates (rc {rc})"); }
    });
}

/// What the listener saw, for the band's task to log: it runs on the Bluetooth host's task, whose
/// stack (~1 KB spare) can't format a line.
#[derive(Clone, Copy)]
pub enum LinkNote {
    /// `answer`: `HOLD_AS_ASKED`, `HOLD_OURS` or `HOLD_DECLINE`.
    Asked { itvl_min: u16, itvl_max: u16, latency: u16, timeout: u16, answer: u8 },
    Updated { status: i32 },
}
static LINK_NOTES: std::sync::Mutex<[Option<LinkNote>; 4]> = std::sync::Mutex::new([None; 4]);
fn note_link(note: LinkNote) {
    if let Ok(mut notes) = LINK_NOTES.try_lock() {
        if let Some(slot) = notes.iter_mut().find(|slot| slot.is_none()) { *slot = Some(note); }
    }
}
/// The listener's notes since the last call, oldest first.
pub fn take_link_notes() -> Vec<LinkNote> {
    LINK_NOTES.lock().unwrap().iter_mut().filter_map(Option::take).collect()
}

unsafe extern "C" fn on_link_event(event: *mut esp_idf_svc::sys::ble_gap_event, _: *mut core::ffi::c_void) -> i32 {
    use esp_idf_svc::sys::BLE_GAP_EVENT_CONN_UPDATE;
    let event = unsafe { &mut *event };
    let band = BAND_LINK.load(Ordering::Relaxed);
    match event.type_ as u32 {
        BLE_GAP_EVENT_CONN_UPDATE => {
            let update = unsafe { &event.__bindgen_anon_1.conn_update };
            if update.conn_handle == band { note_link(LinkNote::Updated { status: update.status }); }
        }
        _ => {}
    }
    0
}

/// Power experiments (`power motion|writing on|auto`): keep the band's wrist motion or its
/// handwriting model on regardless of gestures, to measure what they cost. Not saved.
pub static FORCE_MOTION: AtomicBool = AtomicBool::new(false);
/// The gesture lab logs every band message in full until this uptime (s): `lab on` sets it 10
/// minutes ahead (the app says it again while its lab is open), `lab off` clears it.
static LAB_UNTIL: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
const LAB_SECONDS: u32 = 600;

fn uptime_seconds() -> u32 { (unsafe { esp_idf_svc::sys::esp_timer_get_time() } / 1_000_000) as u32 }

/// Whether the gesture lab is on (`lab on`): full gesture messages and flick peaks in the log.
pub fn lab_on() -> bool { uptime_seconds() < LAB_UNTIL.load(Ordering::Relaxed) }
/// Palm direction (`palmUp.index.tap`): the roll the band reported last and when (uptime, s), and
/// the rolls of palm down and palm up on this wrist, recorded by `palm down` / `palm up` (or the
/// Cardputer's P) and kept in NVS. Until then, the owner's right wrist's.
pub struct Palm { pub roll: Option<(f64, f64)>, pub down: f64, pub up: f64 }

static PALM: std::sync::Mutex<Palm> = std::sync::Mutex::new(Palm {
    roll: None, down: band_core::controls::palm::RIGHT_PALM_DOWN_ROLL, up: band_core::controls::palm::RIGHT_PALM_UP_ROLL,
});
static PALM_NVS: std::sync::Mutex<Option<esp_idf_svc::nvs::EspNvs<esp_idf_svc::nvs::NvsDefault>>> = std::sync::Mutex::new(None);
/// A roll older than this (s) is no use for a calibration.
const PALM_FRESH: f64 = 1.0;
/// While calibrating: wrist motion on, so the roll is there to record.
pub static PALM_CALIBRATING: AtomicBool = AtomicBool::new(false);

pub fn palm() -> std::sync::MutexGuard<'static, Palm> { PALM.lock().unwrap() }
pub fn set_palm_roll(roll: f64) { PALM.lock().unwrap().roll = Some((roll, uptime())); }
/// Seconds since boot, finely.
pub fn uptime() -> f64 { (unsafe { esp_idf_svc::sys::esp_timer_get_time() }) as f64 / 1e6 }

/// Loads the calibration (namespace `palm`, apart from the owner's) and keeps the handle to save it.
pub fn palm_init(nvs: esp_idf_svc::nvs::EspNvs<esp_idf_svc::nvs::NvsDefault>) {
    let mut bytes = [0u8; 16];
    if let Ok(Some(saved)) = nvs.get_blob("calibration", &mut bytes) {
        if saved.len() == 16 {
            let mut palm = PALM.lock().unwrap();
            palm.down = f64::from_le_bytes(saved[..8].try_into().unwrap());
            palm.up = f64::from_le_bytes(saved[8..].try_into().unwrap());
            info!("PALM: calibrated: down {:.0}°, up {:.0}°", palm.down, palm.up);
        }
    }
    *PALM_NVS.lock().unwrap() = Some(nvs);
}

/// Records the roll now as palm down (or up) and saves both: what happened, for a log or a toast.
pub fn calibrate_palm(up: bool) -> String {
    let now = uptime();
    let mut palm = PALM.lock().unwrap();
    let Some((roll, _)) = palm.roll.filter(|(_, at)| now - at <= PALM_FRESH) else {
        return "no wrist motion from the band: is it on the wrist, off its charger?".into();
    };
    if up { palm.up = roll; } else { palm.down = roll; }
    let bytes = [palm.down.to_le_bytes(), palm.up.to_le_bytes()].concat();
    let saved = PALM_NVS.lock().unwrap().as_mut().map(|nvs| nvs.set_blob("calibration", &bytes));
    let what = format!("palm {} at {roll:.0}° (down {:.0}°, up {:.0}°)", if up { "up" } else { "down" }, palm.down, palm.up);
    match saved {
        Some(Ok(())) => what,
        _ => format!("{what}, not saved"),
    }
}

/// The experiment's choice of motion stream (`power fields 6|8|all`): 0 both, else that field.
pub static MOTION_FIELD: AtomicU32 = AtomicU32::new(0);
pub static FORCE_WRITING: AtomicBool = AtomicBool::new(false);
/// A forced state goes back to auto at this uptime (s): one left on drained the band from 56% to
/// empty overnight (motion, 15 mA against 9). `power motion on <minutes>`, 15 by default.
pub static FORCE_UNTIL: AtomicU32 = AtomicU32::new(0);
const FORCE_MINUTES: u32 = 15;
/// Call often: puts forced states back to auto once their time is up.
pub fn expire_forced() {
    let until = FORCE_UNTIL.load(Ordering::Relaxed);
    if until == 0 || uptime_seconds() < until { return; }
    FORCE_UNTIL.store(0, Ordering::Relaxed);
    if FORCE_MOTION.swap(false, Ordering::SeqCst) | FORCE_WRITING.swap(false, Ordering::SeqCst) {
        info!("POWER: forced state over, back to auto");
    }
}

/// The connection events the band may skip while it has nothing to send (`power latency <n>`):
/// it still sends a gesture at the next event, but the dongle's messages (buzzes) wait up to
/// n + 1 events of 15 ms for it. Not saved.
pub static LINK_LATENCY: AtomicU16 = AtomicU16::new(4);
/// The interval asked for with it (`power interval <min> <max>`, 1.25 ms units; 0 0: the default).
pub static LINK_INTERVAL: AtomicU32 = AtomicU32::new(0);

/// `band config [hex]`: a `ConfigReq` body written as is (none: just read), then the band's whole
/// config read back into the log. The band keeps some settings over reconnects: put them back.
static PROBE_CONFIG: std::sync::Mutex<Option<Vec<u8>>> = std::sync::Mutex::new(None);
pub fn take_probe_config() -> Option<Vec<u8>> { PROBE_CONFIG.lock().unwrap().take() }
/// `band nap` / `band wake`: standby now, or active again (for the next poll).
static NAP_REQUEST: std::sync::Mutex<Option<bool>> = std::sync::Mutex::new(None);
pub fn take_nap_request() -> Option<bool> { NAP_REQUEST.lock().unwrap().take() }
/// `power nap <minutes>`: standby after that long with nothing used (0: never). Not saved yet.
static NAP_MINUTES: AtomicU32 = AtomicU32::new(0);
pub fn nap_minutes() -> u32 { NAP_MINUTES.load(Ordering::Relaxed) }
/// `band probe <flag,flag…>` (none: off): extra stream flags the next connection asks for, with
/// everything unknown the band sends logged (its own log lines, with some). `band pause` and
/// `band resume` reconnect. Not saved.
static PROBE_FLAGS: std::sync::Mutex<Vec<u32>> = std::sync::Mutex::new(Vec::new());
pub fn probe_flags() -> Vec<u32> { PROBE_FLAGS.lock().unwrap().clone() }

fn parse_hex(text: &str) -> Option<Vec<u8>> {
    let digits: String = text.chars().filter(|c| !c.is_whitespace()).collect();
    if digits.len() % 2 != 0 { return None; }
    (0..digits.len()).step_by(2).map(|i| u8::from_str_radix(&digits[i..i + 2], 16).ok()).collect()
}

// ---- the band, as the status reports it ----

#[derive(Clone)]
pub struct Band {
    pub state: &'static str,
    pub battery: Option<u8>,
    pub charging: Option<bool>,
    pub hand: Option<&'static str>,
    /// The band's own battery voltage and current (negative while charging), when it reports them.
    pub millivolts: Option<u32>,
    pub milliamps: Option<i32>,
}

static BAND: std::sync::Mutex<Band> = std::sync::Mutex::new(Band {
    state: "searching", battery: None, charging: None, hand: None, millivolts: None, milliamps: None,
});

pub fn set_band_state(state: &'static str) { BAND.lock().unwrap().state = state; }
pub fn set_band_battery(level: u8, charging: Option<bool>, detail: Option<BatteryDetail>) {
    let mut band = BAND.lock().unwrap();
    band.battery = Some(level);
    band.charging = charging;
    band.millivolts = detail.and_then(|detail| detail.millivolts);
    band.milliamps = detail.and_then(|detail| detail.milliamps);
}

/// How often the band's battery is read: every 2 minutes (each read wakes its radio), or faster
/// during a power measurement (`power sample <seconds>`).
static BATTERY_EVERY: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(120);
pub fn battery_every() -> f64 { f64::from(BATTERY_EVERY.load(Ordering::Relaxed)) }
pub fn set_band_hand(hand: Option<&'static str>) { BAND.lock().unwrap().hand = hand; }
/// The band as the status reports it (the Cardputer's screen shows it too).
pub fn band() -> Band { BAND.lock().unwrap().clone() }

// ---- the log: everything logged through `log` also lands in a ring for the app ----

/// The backlog the app can ask for (`logs`), in bytes: 200 long lines took ~60 KB of a heap that
/// has ~115 KB free, and the band's receive buffer then couldn't grow (0.12.3 crashed so).
const RING_BYTES: usize = 12 * 1024;
/// Of those, this many are in RTC slow memory (8 KB nothing else uses: no ULP, no deep sleep), so
/// only the rest come out of the heap.
const RING_RTC: usize = 8 * 1024 - 256;

#[link_section = ".rtc_noinit.bandit_ring"]
static mut RING_RTC_BYTES: std::mem::MaybeUninit<[u8; RING_RTC]> = std::mem::MaybeUninit::uninit();
/// The most log text notified per 250 ms.
const PENDING_BYTES: usize = 4096;
/// 180 bytes fits every iPhone's MTU (185+).
const PIECE_BYTES: usize = 180;

/// The last `RING_BYTES` of log lines, each ending in `\n`, in one buffer set up at boot (RTC
/// memory, then the heap): a `String` per line, all over the heap, left it in pieces. Subscribers
/// are sent pieces of it straight from here (positions count every byte ever logged).
struct Ring {
    rtc: Option<&'static mut [u8; RING_RTC]>,
    heap: Vec<u8>,
    /// Where the oldest byte is, and how many there are.
    head: usize,
    len: usize,
    /// Bytes ever dropped from the front: positions below are gone.
    dropped: u64,
    /// The next position to notify live.
    live: u64,
    /// The backlog being sent: the next position and where it ends (what was logged before `logs`).
    backlog: Option<(u64, u64)>,
    /// A marker to send before anything else (the backlog's start and end).
    marker: Option<&'static str>,
}

impl Ring {
    /// The byte at `at` (wrapping): the first `RING_RTC` in RTC memory, the rest on the heap.
    fn byte(&self, at: usize) -> u8 {
        let at = at % RING_BYTES;
        match &self.rtc { Some(rtc) if at < RING_RTC => rtc[at], _ => self.heap[at - RING_RTC] }
    }

    fn set(&mut self, at: usize, byte: u8) {
        let at = at % RING_BYTES;
        match &mut self.rtc { Some(rtc) if at < RING_RTC => rtc[at] = byte, _ => self.heap[at - RING_RTC] = byte }
    }

    fn push(&mut self, line: &str) {
        let size = line.len() + 1;
        if self.rtc.is_none() || self.heap.len() < RING_BYTES - RING_RTC || size > RING_BYTES { return; }
        while self.len + size > RING_BYTES {
            // The oldest line goes, newline and all.
            let mut gone = 0;
            while gone < self.len {
                let byte = self.byte(self.head + gone);
                gone += 1;
                if byte == b'\n' { break; }
            }
            self.head = (self.head + gone) % RING_BYTES;
            self.len -= gone;
            self.dropped += gone as u64;
        }
        for &byte in line.as_bytes().iter().chain(b"\n") {
            self.set(self.head + self.len, byte);
            self.len += 1;
        }
    }

    fn end(&self) -> u64 { self.dropped + self.len as u64 }

    /// Bytes from position `from` (or the oldest kept, if it's gone) up to `to`, as many as fit
    /// `out` without splitting a character: where they started, and how many.
    fn copy(&self, from: u64, to: u64, out: &mut [u8]) -> (u64, usize) {
        let from = from.max(self.dropped);
        let available = to.min(self.end()).saturating_sub(from) as usize;
        let start = (from - self.dropped) as usize;
        let byte = |i: usize| self.byte(self.head + start + i);
        let mut n = available.min(out.len());
        while n < available && n > 0 && byte(n) & 0xC0 == 0x80 { n -= 1; }
        for (i, slot) in out[..n].iter_mut().enumerate() { *slot = byte(i); }
        (from, n)
    }

    /// The next piece for subscribers: a marker, the backlog (after `logs`), else what was logged
    /// since the last piece. Its length (0: nothing to send).
    fn next_piece(&mut self, out: &mut [u8]) -> usize {
        if let Some(marker) = self.marker {
            if marker.len() > out.len() { return 0; }
            out[..marker.len()].copy_from_slice(marker.as_bytes());
            self.marker = None;
            return marker.len();
        }
        if let Some((from, to)) = self.backlog {
            let (start, n) = self.copy(from, to, out);
            if n > 0 {
                self.backlog = Some((start + n as u64, to));
                return n;
            }
            self.backlog = None;
            self.marker = Some("--- live ---\n");
            return self.next_piece(out);
        }
        let (start, n) = self.copy(self.live, u64::MAX, out);
        self.live = start + n as u64;
        n
    }

    /// `logs`: the backlog, then what's logged from now on.
    fn send_backlog(&mut self) {
        self.backlog = Some((0, self.end()));
        self.live = self.end();
        self.marker = Some("--- backlog ---\n");
    }

    /// No subscribers: nothing waits for them.
    fn skip(&mut self) {
        self.live = self.end();
        self.backlog = None;
        self.marker = None;
    }
}

static RING: std::sync::Mutex<Ring> = std::sync::Mutex::new(Ring {
    rtc: None, heap: Vec::new(), head: 0, len: 0, dropped: 0, live: 0, backlog: None, marker: None,
});

struct Tee;


impl log::Log for Tee {
    fn enabled(&self, metadata: &log::Metadata) -> bool { metadata.level() <= log::Level::Info }

    fn log(&self, record: &log::Record) {
        if !self.enabled(record.metadata()) { return; }
        let line = esp_line(record);
        // The band's task, while it handles what the band sent: its lines reach the consoles once
        // the keys are out (`DeferLog`). A warning goes at once, after what waited.
        let band = BAND_TASK.load(Ordering::Relaxed);
        if band != 0 && band == unsafe { esp_idf_svc::sys::xTaskGetCurrentTaskHandle() } as usize {
            let mut waiting = DEFERRED.lock().unwrap();
            waiting.push(line);
            if record.level() <= log::Level::Warn || waiting.len() >= DEFER_LINES { console_lines(&mut waiting); }
        } else {
            console(&line);
        }
        let level = match record.level() { log::Level::Error => "E", log::Level::Warn => "W", _ => "I" };
        let uptime = unsafe { esp_idf_svc::sys::esp_timer_get_time() } / 1000;
        let mut line = format!("{}.{:03} {level} {}", uptime / 1000, uptime % 1000, record.args());
        if line.len() > 300 {
            let mut end = 300;
            while !line.is_char_boundary(end) { end -= 1; }
            line.truncate(end);
        }
        if let Ok(mut ring) = RING.try_lock() { ring.push(&line); }
    }

    fn flush(&self) {}
}

static TEE: Tee = Tee;

// ---- the EXT header's serial port ----

/// A USB-serial adapter on the back header (G15 out, G13 in, 921600 8N1): the same log lines as
/// the USB port, and the same commands, for when the USB-C port is busy or wedged.
static UART: std::sync::OnceLock<esp_idf_svc::hal::uart::UartDriver<'static>> = std::sync::OnceLock::new();
/// Lines that didn't fit the port's buffer (nothing waits for an adapter that may not be there).
static UART_DROPPED: AtomicU32 = AtomicU32::new(0);
const UART_BAUD: u32 = 921_600;
const UART_TX_BUFFER: usize = 2048;

pub fn init_uart() {
    use esp_idf_svc::hal::{gpio::{AnyIOPin, Gpio13, Gpio15}, uart::{config::Config, UartDriver, UART1}, units::Hertz};
    let config = Config::default().baudrate(Hertz(UART_BAUD)).tx_fifo_size(UART_TX_BUFFER).rx_fifo_size(1024);
    // SAFETY: nothing else drives UART1, G13 or G15 (the Cardputer's peripherals use other pins).
    let driver = unsafe { UartDriver::new(UART1::steal(), Gpio15::steal(), Gpio13::steal(), None::<AnyIOPin>, None::<AnyIOPin>, &config) };
    match driver {
        Ok(driver) => {
            let _ = UART.set(driver);
            info!("UART: logs out of G15, commands into G13, {UART_BAUD} baud");
        }
        Err(error) => warn!("UART: not started ({error})"),
    }
}

pub fn uart() -> Option<&'static esp_idf_svc::hal::uart::UartDriver<'static>> { UART.get() }

/// The band's task (its handle) while its lines wait, else 0.
static BAND_TASK: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
static DEFERRED: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());
/// More lines than this waiting go out at once (the gesture lab logs every band message).
const DEFER_LINES: usize = 24;

/// While it lives, what the calling task logs reaches the consoles (USB, the EXT header) when it's
/// dropped, not line by line: a line took 0.45 ms (0.26.9's `bench`), and a gesture logs three or
/// four before its key is sent. The app's log (the ring) gets each line as it's logged, stamped then.
pub struct DeferLog;

impl DeferLog {
    pub fn start() -> Self {
        BAND_TASK.store(unsafe { esp_idf_svc::sys::xTaskGetCurrentTaskHandle() } as usize, Ordering::Relaxed);
        DeferLog
    }
}

impl Drop for DeferLog {
    fn drop(&mut self) {
        BAND_TASK.store(0, Ordering::Relaxed);
        console_lines(&mut DEFERRED.lock().unwrap());
    }
}

fn console_lines(lines: &mut Vec<String>) {
    for line in lines.drain(..) { console(&line); }
}

/// One line (as `esp_line` makes it) to the USB console, or the chip's USB-serial when the port is
/// that, and to the EXT header's port.
fn console(line: &str) {
    use std::io::Write;
    // The USB device's console has the port the chip's USB-serial (stdout) had.
    if crate::usb::on() { crate::usb::write(line.as_bytes()) } else { let _ = std::io::stdout().write_all(line.as_bytes()); }
    if let Some(uart) = UART.get() { uart_line(uart, line); }
}

/// A log line out of the back header's port, or dropped (and counted) if its buffer hasn't room.
fn uart_line(uart: &esp_idf_svc::hal::uart::UartDriver<'static>, line: &str) {
    let mut free = 0usize;
    unsafe { esp_idf_svc::sys::uart_get_tx_buffer_free_size(uart.port(), &mut free) };
    if free < line.len() {
        UART_DROPPED.fetch_add(1, Ordering::Relaxed);
        return;
    }
    let dropped = UART_DROPPED.swap(0, Ordering::Relaxed);
    if dropped > 0 { let _ = uart.write(format!("W ({}) bandit: UART: {dropped} lines dropped\r\n", unsafe { esp_idf_svc::sys::esp_log_timestamp() }).as_bytes()); }
    let _ = uart.write(line.as_bytes());
}

/// One log line as ESP-IDF writes it (`I (1234) bandit::ota: …`), so the serial tools read it the same.
fn esp_line(record: &log::Record) -> String {
    let marker = match record.level() { log::Level::Error => "E", log::Level::Warn => "W", _ => "I" };
    format!("{marker} ({}) {}: {}\r\n", unsafe { esp_idf_svc::sys::esp_log_timestamp() }, record.target(), record.args())
}

pub fn init_logging() {
    // First thing at boot; the heap's part outside the main region (it keeps one block that much bigger).
    let mut ring = RING.lock().unwrap();
    // SAFETY: the only reference to it ever made, here, once (written whole before it's read).
    ring.rtc = Some(unsafe {
        let bytes = &mut *std::ptr::addr_of_mut!(RING_RTC_BYTES);
        bytes.as_mut_ptr().write_bytes(0, 1);
        bytes.assume_init_mut()
    });
    ring.heap = crate::memory::in_spare_regions(0, || vec![0; RING_BYTES - RING_RTC]);
    drop(ring);
    let _ = log::set_logger(&TEE);
    log::set_max_level(log::LevelFilter::Info);
}

// ---- the service ----

pub struct Control {
    status: Arc<Mutex<BLECharacteristic>>,
    changed: Arc<Mutex<BLECharacteristic>>,
    log: Arc<Mutex<BLECharacteristic>>,
    remote: Remote,
}

/// The connection of the app that last said `hello`: the status's `you`.
static APP_HANDLE: std::sync::atomic::AtomicU16 = std::sync::atomic::AtomicU16::new(0);
/// The connections subscribed to the log. Subscribing needs no encryption (NimBLE takes the
/// write from anyone connected), so each piece goes only to those of them that are hosts.
static LOG_READERS: std::sync::Mutex<Vec<u16>> = std::sync::Mutex::new(Vec::new());

impl Control {
    /// Registers the service; call before advertising starts (the GATT table is built then).
    pub fn new(remote: &Remote) -> Self {
        let server = BLEDevice::take().get_server();
        let service = server.create_service(SERVICE);
        // Only ever add characteristics at the end (this is the last service): hosts cache the
        // handles, and a characteristic that gains a descriptor shifts every one after it. iOS kept
        // writing commands to the old handles when 0.11.0 gave Status a notify descriptor.
        let status = service.lock().create_characteristic(STATUS, NimbleProperties::READ | NimbleProperties::READ_ENC);
        let command = service.lock().create_characteristic(COMMAND, NimbleProperties::WRITE | NimbleProperties::WRITE_ENC);
        let log = service.lock().create_characteristic(LOG, NimbleProperties::NOTIFY | NimbleProperties::READ | NimbleProperties::READ_ENC);
        let update = service.lock().create_characteristic(
            UPDATE,
            NimbleProperties::WRITE | NimbleProperties::WRITE_NO_RSP | NimbleProperties::WRITE_ENC | NimbleProperties::NOTIFY,
        );
        let changed = service.lock().create_characteristic(CHANGED, NimbleProperties::NOTIFY);

        // The status is longer than one packet, so it's read in pieces, and esp32-nimble only calls
        // `on_read` for some of them (in practice: the first read only, which froze the app's
        // status). The control thread refreshes the value instead (`spawn`).
        status.lock().set_value(status_json(remote, 0).as_bytes());
        let commander = remote.clone();
        profiles::start(remote.clone());
        command.lock().on_write(move |args| {
            let text = String::from_utf8_lossy(args.recv_data()).trim().to_string();
            let handle = args.desc().conn_handle();
            if !commander.accepted(handle) { return warn!("CONTROL: a command from {handle}, which isn't a host: ignored"); }
            // A profile upload's steps must run in the order they were written: one worker.
            if let Some(rest) = text.strip_prefix("profiles ") { return profiles::enqueue(rest.trim()); }
            // Commands can block briefly (NVS, a key press): run them off the Bluetooth host task,
            // each on a task of its own (a std thread each kept ~170 B for good: the app's `hello`
            // after every status nudge was the heap's slow leak).
            let remote = commander.clone();
            if !crate::memory::spawn_task(c"command", 6144, 5, move || run(&remote, &text, Some(handle))) {
                warn!("CONTROL: no room for a command's task");
            }
        });
        let updater = Updater::start(update.clone());
        let _ = UPDATER.set(updater.clone());
        let accepts = remote.clone();
        update.lock().on_write(move |args| {
            let handle = args.desc().conn_handle();
            if accepts.accepted(handle) { updater.write(args.recv_data(), handle) }
        });
        log.lock().on_subscribe(|_, desc, subscribed| {
            let mut readers = LOG_READERS.lock().unwrap();
            readers.retain(|handle| *handle != desc.conn_handle());
            if !subscribed.is_empty() { readers.push(desc.conn_handle()); }
        });
        Self { status, changed, log, remote: remote.clone() }
    }

    /// Notifies new log text, keeps the dongle discoverable, and calls `at_30s` once, half a
    /// minute after it starts. Runs forever on its own thread.
    pub fn spawn(self, at_30s: fn()) {
        // It used 2.8 KB of 6 (0.15.1, the app connected), and since then up to 4.5 KB of 4.5
        // (kiwi's logs, 0.19-0.23: 100 B left once, a few seconds after boot).
        crate::memory::spawn(c"control", 6144, move || {
                let mut ticks = 0u32;
                let (mut last, mut nudged) = (String::new(), 0u32);
                let mut piece = [0u8; PIECE_BYTES];
                loop {
                    std::thread::sleep(Duration::from_millis(250));
                    ticks += 1;
                    if ticks == 120 { at_30s(); }
                    if BUTTON_PRESSED.swap(false, Ordering::SeqCst) {
                        info!("BOOT button: band link {}", if paused() { "PAUSED (band released for the phone app)" } else { "resumed" });
                    }
                    if BUTTON_HELD.swap(false, Ordering::SeqCst) {
                        info!("BOOT button held: pairing a computer");
                        self.remote.open_pairing(Some(Kind::Mac));
                    }
                    if ticks % 8 == 0 { self.remote.keep_discoverable(); self.remote.tune_links(); self.remote.drop_strangers(); }
                    if ticks % 4 == 0 {
                        let json = status_json(&self.remote, APP_HANDLE.load(Ordering::SeqCst));
                        self.status.lock().set_value(json.as_bytes());
                        // Subscribers get a one-byte nudge ("?") when something in it changed (not
                        // the uptime or heap), and once a minute: a whole status doesn't fit in a
                        // notification, so they read it. It keeps the app's Live Activity current
                        // while the app is in the background.
                        let key = without_counters(&json);
                        if key != last || ticks - nudged >= 240 {
                            last = key;
                            nudged = ticks;
                            let changed = self.changed.lock();
                            for (handle, ..) in self.remote.hosts() { let _ = changed.notify_with(b"?", handle); }
                        }
                    }
                    // Up to 4 KB a tick, a piece at a time out of the ring: the backlog, then what
                    // was logged meanwhile.
                    let readers: Vec<u16> = LOG_READERS.lock().unwrap().iter().copied().filter(|handle| self.remote.accepted(*handle)).collect();
                    if readers.is_empty() {
                        RING.lock().unwrap().skip();
                        continue;
                    }
                    let mut sent = 0;
                    while sent < PENDING_BYTES {
                        let n = RING.lock().unwrap().next_piece(&mut piece);
                        if n == 0 { break; }
                        let log = self.log.lock();
                        for handle in &readers { let _ = log.notify_with(&piece[..n], *handle); }
                        drop(log);
                        sent += n;
                        std::thread::sleep(Duration::from_millis(8));
                    }
                }
            })
            .expect("control thread");
    }
}

/// The status without `up` and `heap`, which change every second.
fn without_counters(json: &str) -> String {
    match (json.find(",\"up\":"), json.find(",\"band\":")) {
        (Some(start), Some(end)) if start < end => format!("{}{}", &json[..start], &json[end..]),
        _ => json.to_string(),
    }
}

fn json_string(text: &str) -> String {
    let mut out = String::from("\"");
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            c if (c as u32) < 0x20 => {}
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn json_option<T: std::fmt::Display>(value: Option<T>) -> String { value.map(|v| v.to_string()).unwrap_or_else(|| "null".into()) }

/// The most a GATT attribute holds: the status must fit, whole, or the app can't decode it.
const STATUS_MAX: usize = 512;

/// How much of the status fits: what's left out, step by step, when there are many hosts.
#[derive(Clone, Copy)]
struct Budget {
    name_chars: usize,
    error_chars: usize,
    host_profiles: bool,
    /// Leave out what the app can do without: heap, the air mouse, an idle update, `pe`.
    lean: bool,
    /// At most this many hosts (the active one first).
    hosts: usize,
}

/// The status (CONTROL.md). With many hosts, their names are cut short, then an error's text,
/// then their profiles, then the optional fields, then hosts other than the active one, so it is
/// always whole (at most `STATUS_MAX` bytes).
pub fn status_json(remote: &Remote, you: u16) -> String {
    let full = Budget { name_chars: 20, error_chars: 60, host_profiles: true, lean: false, hosts: usize::MAX };
    let mut budgets = vec![
        full,
        Budget { name_chars: 8, ..full },
        Budget { name_chars: 0, ..full },
        Budget { name_chars: 0, error_chars: 0, ..full },
        Budget { name_chars: 0, error_chars: 0, host_profiles: false, ..full },
        Budget { name_chars: 0, error_chars: 0, host_profiles: false, lean: true, ..full },
    ];
    budgets.extend((1..=4).rev().map(|hosts| Budget { name_chars: 0, error_chars: 0, host_profiles: false, lean: true, hosts }));
    budgets.into_iter().map(|budget| status_with(remote, you, budget))
        .find(|json| json.len() <= STATUS_MAX)
        .unwrap_or_else(|| status_with(remote, you, Budget { name_chars: 0, error_chars: 0, host_profiles: false, lean: true, hosts: 0 }))
}

fn status_with(remote: &Remote, you: u16, budget: Budget) -> String {
    let Budget { name_chars, error_chars, host_profiles, lean, hosts: max_hosts } = budget;
    let band = BAND.lock().unwrap().clone();
    let (slot, verify) = ota::running();
    let update = ota::progress();
    let uptime = unsafe { esp_idf_svc::sys::esp_timer_get_time() } / 1_000_000;
    let heap = unsafe { esp_idf_svc::sys::esp_get_free_heap_size() };
    let state = if paused() { "paused" } else { band.state };
    let mut hosts = remote.hosts();
    let mode = hosts.iter().find(|host| host.3).map(|host| host.4.clone()).unwrap_or_default();
    if hosts.len() > max_hosts {
        hosts.sort_by_key(|host| !host.3);
        hosts.truncate(max_hosts);
    }
    let hosts: Vec<String> = hosts.into_iter().map(|(handle, kind, name, active, profile)| {
        let name: String = name.chars().take(name_chars).collect();
        // Defaults are left out to save room: os `mac`, name "", act false.
        let os = kind.os().filter(|os| *os != "mac").map(|os| format!(",\"os\":\"{os}\"")).unwrap_or_default();
        let name = if name.is_empty() { String::new() } else { format!(",\"n\":{}", json_string(&name)) };
        let active = if active { ",\"act\":true" } else { "" };
        let profile = if host_profiles { format!(",\"p\":\"{profile}\"") } else { String::new() };
        format!("{{\"h\":{handle},\"k\":\"{}\"{os}{name}{active}{profile}}}", kind.name())
    }).collect();
    let profile_error = profiles::error().filter(|_| !lean)
        .map(|e| format!(",\"pe\":{}", json_string(&e.chars().take(error_chars).collect::<String>()))).unwrap_or_default();
    let error: String = update.error.chars().take(error_chars).collect();
    let mouse = remote.mouse_settings();
    let heap = if lean { String::new() } else { format!(",\"heap\":{heap}") };
    let mouse = if lean { String::new() } else {
        format!(",\"mouse\":{{\"sp\":{},\"fx\":{},\"fy\":{},\"ty\":{}}}", mouse.speed, mouse.flip_x, mouse.flip_y, mouse.typing)
    };
    let update = if lean && update.state == "idle" { String::new() } else {
        format!(",\"upd\":{{\"s\":\"{}\",\"got\":{},\"of\":{},\"e\":{}}}", update.state, update.got, update.of, json_string(&error))
    };
    format!(
        "{{\"fw\":\"{}\",\"id\":\"{}\",\"slot\":\"{slot}\",\"verify\":{verify},\"up\":{uptime}{heap},\
         \"band\":{{\"s\":\"{state}\",\"bat\":{},\"chg\":{},\"hand\":{},\"mv\":{},\"ma\":{}}},\
         \"mode\":\"{mode}\",\"ph\":\"{}\"{profile_error}{mouse},\"pair\":{},\"you\":{you},\"hosts\":[{}]{update}}}",
        env!("CARGO_PKG_VERSION"), ota::build_id(),
        json_option(band.battery), json_option(band.charging), json_option(band.hand.map(|hand| format!("\"{hand}\""))),
        json_option(band.millivolts), json_option(band.milliamps),
        profiles::hash(), remote.pairing_seconds(), hosts.join(","),
    )
}

/// A control command (CONTROL.md), from the app (`from` = its connection handle) or serial.
pub fn run(remote: &Remote, line: &str, from: Option<u16>) {
    let (verb, rest) = line.split_once(' ').map(|(verb, rest)| (verb, rest.trim())).unwrap_or((line, ""));
    let handle_arg = |text: &str| text.split_whitespace().next().and_then(|h| h.parse::<u16>().ok());
    match verb {
        "hello" => if let Some(handle) = from {
            APP_HANDLE.store(handle, Ordering::SeqCst);
            remote.hello(handle, if rest.is_empty() { "iPhone" } else { rest });
            info!("CONTROL: the app on host {handle} says hello ({rest})");
        },
        "target" => {
            let ok = if rest == "next" { remote.target(None) } else { handle_arg(rest).is_some_and(|h| remote.target(Some(h))) };
            if !ok { warn!("CONTROL: no connected host {rest}"); }
        }
        // Before 0.11, `mode` set every computer's mode: now it's the active host's profile.
        // 0.9's mouse mode is part of write.
        "mode" => if let Err(error) = remote.set_profile_id(None, if rest == "mouse" { "write" } else { rest }) { warn!("CONTROL: {error}") },
        "profile" => {
            let (host, target) = match rest.split_once(' ') {
                Some((handle, id)) if handle.parse::<u16>().is_ok() => (handle.parse().ok(), id.trim()),
                _ => (None, rest),
            };
            let result = match target {
                "next" => remote.set_profile(host, bandit_profiles::ProfileTarget::Next),
                "previous" => remote.set_profile(host, bandit_profiles::ProfileTarget::Previous),
                id => remote.set_profile_id(host, id),
            };
            if let Err(error) = result { warn!("CONTROL: {error}"); }
        }
        // A computer's helper (bandit-mac): an agent finished, asks something, or failed.
        // Also any pattern of the dongle's set by name, or one being designed (`buzz try <pattern>`).
        "buzz" => match crate::remote::Alert::from_word(rest) {
            Some(alert) => remote.alert(alert),
            None => match rest.strip_prefix("try ") {
                Some(text) => match bandit_profiles::parse_pattern(text.trim()) {
                    Ok(pattern) => remote.play(pattern),
                    Err(error) => warn!("CONTROL: buzz try: {error}"),
                },
                None => match profiles::current().pattern(rest) {
                    Some(pattern) => remote.play(pattern),
                    None => warn!("CONTROL: buzz done|question|error|<pattern name>|try <pattern>"),
                },
            },
        },
        "lab" => match rest {
            "on" => {
                let was = lab_on();
                LAB_UNTIL.store(uptime_seconds() + LAB_SECONDS, Ordering::Relaxed);
                if !was { info!("LAB on: every band message in full, and flick peaks, for {} min", LAB_SECONDS / 60); }
            }
            "off" => { LAB_UNTIL.store(0, Ordering::Relaxed); info!("LAB off"); }
            _ => warn!("CONTROL: lab on|off"),
        },
        // A computer's helper (bandit-mac): the bundle id of the app now in front (none: it
        // paused or quit, so the computer goes back to its own profile).
        "app" => match from {
            Some(handle) => if let Err(error) = remote.app_changed(handle, rest) { warn!("CONTROL: {error}") },
            None => warn!("CONTROL: app [bundle id] comes from a connected computer"),
        },
        // From serial (the app's arrive in `Control::new`'s write handler, in order).
        "profiles" => profiles::enqueue(rest),
        "mouse" => {
            let mut settings = remote.mouse_settings();
            match rest.split_once(' ').unwrap_or((rest, "")) {
                ("speed", n) if n.parse::<u8>().is_ok_and(|n| (1..=10).contains(&n)) => settings.speed = n.parse().unwrap(),
                ("flipx", on) => settings.flip_x = on != "off" && (on == "on" || !settings.flip_x),
                ("flipy", on) => settings.flip_y = on != "off" && (on == "on" || !settings.flip_y),
                ("type", on) => settings.typing = on != "off" && (on == "on" || !settings.typing),
                _ => { warn!("CONTROL: mouse speed <1-10> | mouse flipx|flipy|type [on|off]"); return; }
            }
            remote.set_mouse_settings(settings);
        }
        "scroll" => crate::scroll::command(rest),
        "pair" => match (rest, Kind::from_word(rest)) {
            ("close", _) => remote.open_pairing(None),
            (_, Some(kind)) => remote.open_pairing(Some(kind)),
            _ => warn!("CONTROL: pair phone|mac|windows|linux|tv|computer | pair close"),
        },
        "kind" => match rest.split_once(' ').map(|(handle, kind)| (handle.parse::<u16>(), Kind::from_word(kind.trim()))) {
            Some((Ok(handle), Some(kind))) => if let Err(error) = remote.set_kind(handle, kind) { warn!("CONTROL: {error}") },
            _ => warn!("CONTROL: kind <h> phone|mac|windows|linux|tv"),
        },
        "name" => match rest.split_once(' ') {
            Some((handle, name)) if handle.parse::<u16>().is_ok() => remote.rename(handle.parse().unwrap(), name.trim()),
            _ => warn!("CONTROL: name <h> <text>"),
        },
        "forget" => if !handle_arg(rest).is_some_and(|h| remote.forget(h)) { warn!("CONTROL: no connected host {rest}") },
        "band" => match rest {
            "pause" => { PAUSED.store(true, Ordering::SeqCst); info!("CONTROL: band link paused (released for the phone app)"); }
            "resume" => { PAUSED.store(false, Ordering::SeqCst); info!("CONTROL: band link resumed"); }
            "nap" | "wake" => *NAP_REQUEST.lock().unwrap() = Some(rest == "nap"),
            _ if rest == "probe" || rest.starts_with("probe ") => {
                let flags: Vec<u32> = rest["probe".len()..].split([',', ' ']).filter_map(|f| f.trim().parse().ok()).collect();
                info!("CONTROL: the next band connection asks for stream flags {flags:?} too");
                *PROBE_FLAGS.lock().unwrap() = flags;
            }
            _ if rest == "config" || rest.starts_with("config ") => match parse_hex(&rest["config".len()..]) {
                Some(body) => { info!("CONTROL: band config {}", if body.is_empty() { "read".to_string() } else { format!("write {} B", body.len()) }); *PROBE_CONFIG.lock().unwrap() = Some(body); }
                None => warn!("CONTROL: band config [hex]"),
            },
            _ => warn!("CONTROL: band pause | band resume | band nap | band wake | band config [hex] | band probe [flags]"),
        },
        "key" => {
            let action = match rest {
                "playpause" => Action::Media(MediaKey::PlayPause),
                "next" => Action::Media(MediaKey::Next),
                "previous" => Action::Media(MediaKey::Previous),
                "volup" => Action::Media(MediaKey::VolumeUp),
                "voldown" => Action::Media(MediaKey::VolumeDown),
                "voice" => Action::Media(MediaKey::Voice),
                "phonemute" => Action::PhoneMute,
                "teamsmute" => Action::TEAMS_MUTE,
                "right" => Action::Key { modifiers: 0, usage: keys::RIGHT },
                "left" => Action::Key { modifiers: 0, usage: keys::LEFT },
                "blank" => Action::Key { modifiers: 0, usage: keys::B },
                _ => { warn!("CONTROL: unknown key {rest}"); return; }
            };
            remote.send(action);
        }
        "power" if rest.starts_with("sample") => {
            let seconds = rest["sample".len()..].trim().parse::<u32>().unwrap_or(120).clamp(5, 600);
            BATTERY_EVERY.store(seconds, Ordering::Relaxed);
            info!("POWER: battery read every {seconds} s");
        }
        "palm" => {
            match rest {
                "down" | "up" => info!("PALM: {}", calibrate_palm(rest == "up")),
                "calibrate on" | "calibrate off" => {
                    PALM_CALIBRATING.store(rest == "calibrate on", Ordering::Relaxed);
                    info!("PALM: wrist motion {} for calibrating", if rest == "calibrate on" { "on" } else { "back to normal" });
                }
                _ => {
                    let palm = palm();
                    info!("PALM: down {:.0}°, up {:.0}°, roll now {:?} (palm calibrate on|off, palm down|up)", palm.down, palm.up, palm.roll.map(|(roll, _)| roll.round()));
                }
            }
        }
        "power" if rest.starts_with("fields") => {
            let field = rest["fields".len()..].trim().parse::<u32>().unwrap_or(0);
            MOTION_FIELD.store(field, Ordering::Relaxed);
            info!("POWER: motion asks for {}", if field == 0 { "both fields".to_string() } else { format!("field {field} only") });
        }
        "power" if rest.starts_with("interval") => {
            let mut units = rest["interval".len()..].split_whitespace().filter_map(|u| u.parse::<u16>().ok());
            let (min, max) = (units.next().unwrap_or(0), units.next().unwrap_or(0));
            LINK_INTERVAL.store(u32::from(min) << 16 | u32::from(max.max(min)), Ordering::Relaxed);
            info!("POWER: link interval asked for: {}", if min == 0 { "the default".to_string() } else { format!("{:.2}-{:.2} ms", f32::from(min) * 1.25, f32::from(max.max(min)) * 1.25) });
        }
        "power" if rest.starts_with("nap") => {
            let minutes = rest["nap".len()..].trim().parse::<u32>().unwrap_or(0).min(240);
            NAP_MINUTES.store(minutes, Ordering::Relaxed);
            info!("POWER: {}", if minutes == 0 { "the band never naps".to_string() } else { format!("the band naps after {minutes} min unused") });
        }
        "power" if rest.starts_with("hold") => {
            let (mode, what) = match rest["hold".len()..].trim() {
                "decline" => (HOLD_DECLINE, "declined"),
                "off" => (HOLD_AS_ASKED, "taken as asked"),
                _ => (HOLD_OURS, "answered with ours"),
            };
            LINK_HOLD.store(mode, Ordering::Relaxed);
            info!("POWER: the band's requests for fewer skipped events are {what}");
        }
        "power" if rest.starts_with("latency") => {
            let latency = rest["latency".len()..].trim().parse::<u16>().unwrap_or(4).min(30);
            LINK_LATENCY.store(latency, Ordering::Relaxed);
            info!("POWER: the band may skip up to {latency} connection events");
        }
        "power" => {
            let mut words = rest.split_whitespace();
            let flag = match words.next() { Some("motion") => &FORCE_MOTION, Some("writing") => &FORCE_WRITING, _ => {
                warn!("CONTROL: power motion|writing on [minutes]|auto"); return;
            } };
            let on = words.next() == Some("on");
            let minutes = words.next().and_then(|m| m.parse::<u32>().ok()).unwrap_or(FORCE_MINUTES).clamp(1, 240);
            flag.store(on, Ordering::SeqCst);
            if on { FORCE_UNTIL.store(uptime_seconds() + minutes * 60, Ordering::Relaxed); }
            info!("POWER: {rest} ({})", if on { format!("forced on for a measurement, {minutes} min") } else { "as gestures need it".to_string() });
        }
        "logs" => RING.lock().unwrap().send_backlog(),
        "status" => info!("STATUS {}", status_json(remote, from.unwrap_or(0))),
        "bench" => crate::spawn_bench(remote.clone()),
        "memory" if rest == "regions" => crate::memory::print_regions(),
        "memory" if rest.starts_with("threads") => crate::memory::thread_test(rest[7..].trim().parse().unwrap_or(10)),
        "memory" if rest.starts_with("test") => remote.memtest(rest[4..].trim().parse().unwrap_or(20)),
        "usb" => crate::usb::command(remote.nvs(), rest),
        "reboot" => {
            info!("CONTROL: rebooting");
            std::thread::sleep(Duration::from_millis(300));
            unsafe { esp_idf_svc::sys::esp_restart() };
        }
        _ => warn!("CONTROL: unknown command {:?}", line.chars().take(60).collect::<String>()),
    }
}
