//! The Cardputer's games (bandit-games), played with the band: a demo of what it senses. While
//! they're open the controller sends nothing to any host: taps, swipes, the dial and the middle
//! finger's hold come here instead (`input`), and the games' buzzes go back to the band (`pulses`).
//!
//! The screen's thread runs the games (cardputer.rs): it takes the input each round, moves them on
//! and draws them. The controller's side is a few atomics and short locks, never the game itself,
//! so drawing never holds the band's thread up.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

use log::info;

pub use bandit_games::{Dir, Finger, Input};

/// There's a screen to play on (a Cardputer; a XIAO has none).
static AVAILABLE: AtomicBool = AtomicBool::new(false);
static OPEN: AtomicBool = AtomicBool::new(false);
/// The game being played wants the band's motion all along (the dial, the tilt).
static MOTION: AtomicBool = AtomicBool::new(false);
/// Input waiting for the screen's thread.
static INPUT: Mutex<Vec<Input>> = Mutex::new(Vec::new());
/// Buzzes waiting for the controller.
static PULSES: Mutex<Vec<bandit_games::Pulse>> = Mutex::new(Vec::new());

/// The screen started (cardputer.rs).
pub fn set_available() { AVAILABLE.store(true, Ordering::Relaxed); }
pub fn available() -> bool { AVAILABLE.load(Ordering::Relaxed) }

/// Opens the games (the `games` action, or the Cardputer's J). False without a screen.
pub fn open() -> bool {
    if !available() { return false; }
    if !OPEN.swap(true, Ordering::SeqCst) { info!("GAMES: open: the band plays, hosts get nothing"); }
    true
}

/// The games closed (the screen's thread, when the picker's back is used).
pub fn close() {
    if OPEN.swap(false, Ordering::SeqCst) { info!("GAMES: closed"); }
    MOTION.store(false, Ordering::Relaxed);
    INPUT.lock().unwrap().clear();
}

pub fn playing() -> bool { OPEN.load(Ordering::Relaxed) }

/// The band did something, for the games.
pub fn input(input: Input) {
    if !playing() { return; }
    let mut queue = INPUT.lock().unwrap();
    if queue.len() < 32 { queue.push(input); }
}

pub fn take_input() -> Vec<Input> { std::mem::take(&mut *INPUT.lock().unwrap()) }

pub fn set_motion(on: bool) { MOTION.store(on, Ordering::Relaxed); }
pub fn wants_motion() -> bool { playing() && MOTION.load(Ordering::Relaxed) }

/// Buzzes the games asked for (the screen's thread).
pub fn buzz(pulses: Vec<bandit_games::Pulse>) {
    if pulses.is_empty() { return; }
    let mut queue = PULSES.lock().unwrap();
    for pulse in pulses { if queue.len() < 32 { queue.push(pulse); } }
}

/// The buzzes waiting, as the band's pulses (the controller plays them).
pub fn pulses() -> Vec<bandit_profiles::Pulse> {
    std::mem::take(&mut *PULSES.lock().unwrap()).into_iter()
        .map(|p| bandit_profiles::Pulse { at_ms: p.at_ms, ms: p.ms, strength: p.strength }).collect()
}
