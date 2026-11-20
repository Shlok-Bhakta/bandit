//! Smooth scrolling: wheel steps go out a few at a time over the next moments, not all in one
//! report, so a swipe glides like a flicked trackpad and the dial turns like a free-spinning wheel.
//!
//! - A swipe's `mouse:scrollDown:<n>` glides n steps: what's left goes out at a rate that decays
//!   with it (most of it in the first quarter second). Another swipe the same way while it glides
//!   adds its steps to what's left, so it goes faster and further: swipe twice or three times for a
//!   long way. A swipe the other way turns it round, and a pinch catches it.
//! - The dial, bound to a scroll, sends steps as the wrist turns: the binding's n per 6° turned
//!   slowly, more per degree the faster it turns (`accel`), and a fast turn let go keeps gliding
//!   (`throw`).
//!
//! `scroll` on the serial port shows the tuning; `scroll glide|accel|throw <value>` changes it until
//! a reboot, and `scroll <±steps>` glides that far (+ up) on the active host.

use std::sync::atomic::{AtomicI32, AtomicU32, Ordering};

use log::{info, warn};

/// The shortest time between two wheel reports (a host's connection event is 15 ms).
const REPORT_EVERY: f64 = 0.016;
/// The slowest a glide goes (steps a second): a glide's tail doesn't dribble out a step at a time.
const MIN_RATE: f64 = 15.0;
/// Turns slower than this (°/s) don't scroll: tremor and drift.
const DEADZONE: f64 = 4.0;
/// The dial's speed is measured over this long (s): the band's samples come in bursts.
const SPEED_WINDOW: f64 = 0.15;
/// The most the dial multiplies a slow turn's steps by, however fast it turns.
const MAX_GAIN: f64 = 8.0;
/// A turn let go of faster than this (°/s) glides on.
const THROW_SPEED: f64 = 120.0;

/// The tuning, as f32 bits: a glide's time constant (s), the dial's speed (°/s) at which it sends
/// twice the steps per degree, and how much of a let-go turn's speed glides on (0: none).
static GLIDE: AtomicU32 = AtomicU32::new(0x3E80_0000); // 0.25
static ACCEL: AtomicU32 = AtomicU32::new(0x42C8_0000); // 100
static THROW: AtomicU32 = AtomicU32::new(0x3F00_0000); // 0.5
/// A test glide asked for on the serial port, for the controller to start.
static TEST: AtomicI32 = AtomicI32::new(0);

fn get(value: &AtomicU32) -> f64 { f64::from(f32::from_bits(value.load(Ordering::Relaxed))) }

/// `scroll …` on the serial port.
pub fn command(rest: &str) {
    let (what, value) = rest.split_once(' ').unwrap_or((rest, ""));
    let value = value.trim().parse::<f32>();
    match (what, value) {
        ("", _) => {}
        ("glide", Ok(v)) if (0.05..=2.0).contains(&v) => GLIDE.store(v.to_bits(), Ordering::Relaxed),
        ("accel", Ok(v)) if (10.0..=1000.0).contains(&v) => ACCEL.store(v.to_bits(), Ordering::Relaxed),
        ("throw", Ok(v)) if (0.0..=2.0).contains(&v) => THROW.store(v.to_bits(), Ordering::Relaxed),
        (steps, _) if steps.parse::<i32>().is_ok_and(|n| n != 0 && n.abs() <= 1000) => {
            TEST.store(steps.parse().unwrap_or(0), Ordering::Relaxed);
            return;
        }
        _ => return warn!("CONTROL: scroll [glide 0.05-2 | accel 10-1000 | throw 0-2 | <±steps>]"),
    }
    info!("SCROLL: glide {:.2} s, accel {:.0}°/s, throw {:.2}", get(&GLIDE), get(&ACCEL), get(&THROW));
}

#[derive(Default)]
pub struct Scroller {
    /// Steps still to glide (+ up).
    left: f64,
    /// Steps moved but not yet sent as whole ones.
    carry: f64,
    /// When the glide last moved, and when the last report went.
    last: f64,
    sent_at: f64,
    /// The dial's recent turns (when, degrees), for its speed.
    turns: std::collections::VecDeque<(f64, f64)>,
    /// The dial's steps per degree at its last turn (+ up), for a throw.
    per_degree: f64,
}

impl Scroller {
    /// Glides `steps` (+ up): onto what's gliding the same way, instead of what's gliding the other.
    pub fn glide(&mut self, steps: f64, now: f64) {
        if self.left * steps < 0.0 || self.carry * steps < 0.0 { self.stop(); }
        if self.left == 0.0 {
            // Its first step goes at once (the next report), not after the glide's first moments.
            self.last = now;
            let first = steps.clamp(-1.0, 1.0);
            self.carry += first;
            self.left += steps - first;
            return;
        }
        self.left += steps;
    }

    /// Stops a glide (the steps not sent yet too).
    pub fn stop(&mut self) {
        self.left = 0.0;
        self.carry = 0.0;
    }

    pub fn gliding(&self) -> bool { self.left != 0.0 }

    /// The dial turned `degrees`, `per_degree` steps each when slow (+ up): the steps for it
    /// (none for a turn too slow), for `add`.
    pub fn turn(&mut self, degrees: f64, per_degree: f64, now: f64) -> f64 {
        self.turns.push_back((now, degrees.abs()));
        while self.turns.front().is_some_and(|(at, _)| now - at > SPEED_WINDOW) { self.turns.pop_front(); }
        let speed = self.speed(now);
        if speed < DEADZONE { return 0.0; }
        // Quadratic: a slow turn is fine, a fast one goes a long way.
        let gain = (1.0 + (speed / get(&ACCEL)).powi(2)).min(MAX_GAIN);
        self.per_degree = per_degree * gain;
        degrees.abs() * self.per_degree
    }

    /// Steps (+ up) out at the next report: a turn of the dial, which takes over from a glide.
    pub fn add(&mut self, steps: f64) {
        if self.carry * steps < 0.0 { self.carry = 0.0; }
        self.left = 0.0;
        self.carry += steps;
    }

    /// The dial let go: a fast turn glides on.
    pub fn let_go(&mut self, now: f64) {
        let speed = self.speed(now);
        let recent = self.turns.back().is_some_and(|(at, _)| now - at < 0.1);
        self.turns.clear();
        if !recent || speed < THROW_SPEED || get(&THROW) == 0.0 { return; }
        let steps = speed * self.per_degree * get(&GLIDE) * get(&THROW);
        info!("SCROLL: thrown at {speed:.0}°/s: gliding {steps:+.0} steps");
        self.glide(steps, now);
    }

    /// The dial's speed (°/s) over the last `SPEED_WINDOW`.
    fn speed(&self, now: f64) -> f64 {
        let Some((first, _)) = self.turns.front() else { return 0.0 };
        let degrees: f64 = self.turns.iter().map(|(_, d)| d).sum();
        degrees / (now - first).max(0.04)
    }

    /// A glide asked for on the serial port.
    pub fn take_test(&mut self, now: f64) {
        let steps = TEST.swap(0, Ordering::Relaxed);
        if steps != 0 {
            info!("SCROLL: test glide {steps:+}");
            self.glide(f64::from(steps), now);
        }
    }

    /// The wheel steps to report now (+ up), if any.
    pub fn poll(&mut self, now: f64) -> Option<i8> {
        let dt = (now - self.last).clamp(0.0, 0.1);
        self.last = now;
        if self.left != 0.0 {
            let decayed = self.left.abs() * (1.0 - (-dt / get(&GLIDE)).exp());
            let moved = decayed.max(MIN_RATE * dt).min(self.left.abs()).copysign(self.left);
            self.left -= moved;
            if self.left.abs() < 1e-6 { self.left = 0.0; }
            self.carry += moved;
        }
        if now - self.sent_at < REPORT_EVERY { return None; }
        // Whole steps; when nothing more is coming (no glide, the dial still), a half step or
        // more rounds up and less is dropped.
        let settled = self.left == 0.0 && self.turns.back().is_none_or(|(at, _)| now - at > 0.2);
        let whole = if settled { self.carry.round() } else { self.carry.trunc() }.clamp(-127.0, 127.0);
        if settled && self.carry.abs() < 0.5 { self.carry = 0.0; }
        if whole == 0.0 { return None; }
        self.carry -= whole;
        self.sent_at = now;
        Some(whole as i8)
    }
}
