//! Safe: pinch and turn the wrist like a safe's dial. Every number ticks on the wrist, one
//! either side of the combination's number ticks harder, and the number itself clunks. Let go of
//! the pinch on the clunk to keep it. The screen never shows the combination: it's found by feel,
//! eyes shut if you like.

use crate::{banner, ink::*, Align, Canvas, Finger, Font, Fx, Game, Input, Rng, H, W};

/// Numbers round the dial, one per 6° step of the band's dial (240° of wrist turn for all of them).
const N: i32 = 40;
const CX: i32 = 64;
const CY: i32 = 74;
const R: i32 = 52;
/// A tap this long after the dial last moved is the pinch letting go, not a tap.
const TAP_AFTER_TURN: u32 = 400;

pub struct Safe {
    combo: [i32; 3],
    found: usize,
    /// The dial's turn in steps, clockwise positive: the number under the pointer is `-turn`.
    turn: i32,
    /// Turned since the pinch began (letting go then can keep a number).
    turned: bool,
    turned_at: u32,
    started: Option<u32>,
    opened: Option<u32>,
    /// When the last number was kept (the pointer flashes).
    kept_at: Option<u32>,
    clock: u32,
    /// The fastest crack, ms (0: none yet).
    best: u32,
    rng: Rng,
}

impl Safe {
    pub fn new(best: u32, rng: &mut Rng) -> Self {
        let mut rng = Rng::new(rng.next());
        // Each number well away from the last, so turning on is needed.
        let first = rng.below(N as u32) as i32;
        let second = (first + 8 + rng.below(24) as i32).rem_euclid(N);
        let third = (second + 8 + rng.below(24) as i32).rem_euclid(N);
        Safe { combo: [first, second, third], found: 0, turn: 0, turned: false, turned_at: 0, started: None, opened: None, kept_at: None, clock: 0, best, rng }
    }

    fn number(&self) -> i32 { (-self.turn).rem_euclid(N) }

    fn keep(&mut self, fx: &mut Fx) {
        if self.opened.is_some() || self.number() != self.combo[self.found] { return; }
        self.found += 1;
        self.kept_at = Some(self.clock);
        if self.found == 3 {
            self.opened = Some(self.clock);
            let took = self.clock - self.started.unwrap_or(0);
            if self.best == 0 || took < self.best { self.best = took; }
            for (at, ms) in [(0, 60), (130, 60), (260, 260)] { fx.at(at, ms, 100); }
        } else {
            fx.buzz(40, 80);
            fx.at(120, 40, 80);
        }
    }
}

impl Game for Safe {
    fn input(&mut self, input: Input, fx: &mut Fx) {
        match input {
            Input::Dial(steps) if self.opened.is_none() => {
                if self.started.is_none() { self.started = Some(self.clock); }
                for _ in 0..steps.unsigned_abs() {
                    self.turn += steps.signum();
                    let distance = (self.number() - self.combo[self.found]).rem_euclid(N).min((self.combo[self.found] - self.number()).rem_euclid(N));
                    match distance {
                        0 => fx.buzz(70, 100),
                        1 => fx.buzz(25, 45),
                        _ => fx.buzz(20, 18),
                    }
                }
                self.turned = true;
                self.turned_at = self.clock;
            }
            Input::Pinch(true) => self.turned = false,
            Input::Pinch(false) => { if std::mem::take(&mut self.turned) { self.keep(fx); } }
            // A key, or a deliberate tap a while after turning, keeps the number too.
            Input::Tap(Finger::Index) if self.opened.is_none() && self.clock - self.turned_at > TAP_AFTER_TURN && self.started.is_some() => self.keep(fx),
            Input::Tap(Finger::Index) if self.opened.is_some_and(|at| self.clock - at > 800) => {
                let best = self.best;
                *self = Safe::new(best, &mut self.rng);
            }
            _ => {}
        }
    }

    fn step(&mut self, ms: u32, _fx: &mut Fx) -> bool {
        let before = self.clock;
        self.clock += ms;
        let running = self.started.is_some() && self.opened.is_none();
        let animating = self.opened.is_some_and(|at| self.clock - at < 1200) || self.kept_at.is_some_and(|at| self.clock - at < 600);
        animating || (running && before / 100 != self.clock / 100) || self.opened.is_some_and(|at| before - at < 800 && self.clock - at >= 800)
    }

    fn draw(&self, c: &mut dyn Canvas) {
        c.fill(0, 0, W, H, BG);
        // The dial: a ring, ticks and numbers that turn with the wrist, a pointer at the top.
        c.disc(CX, CY, R, LINE);
        c.disc(CX, CY, R - 3, CARD);
        let open = self.opened.map(|at| ((self.clock - at) as f32 / 900.0).min(1.0));
        let angle = |n: i32| (self.turn + n) as f32 * std::f32::consts::TAU / N as f32 - std::f32::consts::FRAC_PI_2;
        for n in 0..N {
            let a = angle(n);
            let (inner, ink) = if n % 5 == 0 { (R - 14, TEXT) } else { (R - 9, DIM) };
            let (cos, sin) = (a.cos(), a.sin());
            c.line(CX + (cos * inner as f32) as i32, CY + (sin * inner as f32) as i32, CX + (cos * (R - 5) as f32) as i32, CY + (sin * (R - 5) as f32) as i32, ink);
            if n % 10 == 0 {
                let r = (R - 22) as f32;
                c.text(&n.to_string(), CX + (cos * r) as i32, CY + (sin * r) as i32 + 4, Font::SmallBold, Align::Center, TEXT);
            }
        }
        c.disc(CX, CY, 12, LINE);
        let knob = angle(0);
        c.line(CX, CY, CX + (knob.cos() * 10.0) as i32, CY + (knob.sin() * 10.0) as i32, DIM);
        let pointer = if self.kept_at.is_some_and(|at| self.clock - at < 300) { GREEN } else { AMBER };
        for row in 0..6 { c.fill(CX - 5 + row, CY - R - 6 + row, 11 - 2 * row, 1, pointer); }

        // The combination so far, the time, and how.
        let px = 132;
        c.text("Safe", px, 24, Font::Title, Align::Left, WHITE);
        c.text("Three numbers, by feel", px, 38, Font::Small, Align::Left, DIM);
        for i in 0..3 {
            let x = px + i as i32 * 32;
            let ink = if i < self.found { GREEN } else if i == self.found && open.is_none() { AMBER } else { LINE };
            c.rounded(x - 1, 49, 30, 26, 6, ink);
            c.rounded(x, 50, 28, 24, 5, CARD);
            let label = if i < self.found { self.combo[i].to_string() } else { "?".into() };
            c.text(&label, x + 14, 68, Font::Title, Align::Center, if i < self.found { GREEN } else { DIM });
        }
        let took = match (self.started, self.opened) {
            (Some(start), Some(end)) => end - start,
            (Some(start), None) => self.clock - start,
            _ => 0,
        };
        c.text(&format!("{}.{} s", took / 1000, took % 1000 / 100), px, 94, Font::BodyBold, Align::Left, TEXT);
        if self.best > 0 { c.text(&format!("best {}.{} s", self.best / 1000, self.best % 1000 / 100), px + 96, 94, Font::Small, Align::Right, DIM); }
        c.text("Pinch, turn your wrist,", px, 112, Font::Small, Align::Left, DIM);
        c.text("let go on the clunk", px, 124, Font::Small, Align::Left, DIM);
        if let Some(t) = open {
            if t >= 1.0 {
                let again = if self.opened.is_some_and(|at| self.clock - at > 800) { "Tap for another safe" } else { "" };
                banner(c, "Open!", &format!("Cracked in {}.{} s", took / 1000, took % 1000 / 100), again, GREEN);
            }
        }
    }

    fn best(&self) -> u32 { self.best }
    fn motion(&self) -> bool { true }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Turns to `target` the short way, in single steps, then lets go.
    fn turn_to(safe: &mut Safe, fx: &mut Fx, target: i32) {
        safe.input(Input::Pinch(true), fx);
        let mut guard = 0;
        while safe.number() != target && guard < 100 {
            safe.input(Input::Dial(-1), fx);
            safe.step(30, fx);
            guard += 1;
        }
        safe.input(Input::Pinch(false), fx);
    }

    #[test]
    fn opens_by_feel() {
        let mut fx = Fx::new(1);
        let mut safe = Safe::new(0, &mut Rng::new(42));
        let combo = safe.combo;
        // Letting go elsewhere keeps nothing.
        safe.input(Input::Pinch(true), &mut fx);
        safe.input(Input::Dial(1), &mut fx);
        safe.input(Input::Pinch(false), &mut fx);
        assert_eq!(safe.found, (safe.number() == combo[0]) as usize);
        safe.found = 0;
        let pulses = fx.take();
        assert!(!pulses.is_empty(), "the dial ticks");
        for n in combo { turn_to(&mut safe, &mut fx, n); }
        assert_eq!(safe.found, 3);
        assert!(safe.opened.is_some() && safe.best > 0);
        // The clunk is the strongest buzz.
        let mut safe = Safe::new(0, &mut Rng::new(7));
        let target = safe.combo[0];
        let mut fx = Fx::new(1);
        while safe.number() != target { safe.input(Input::Dial(-1), &mut fx); }
        assert_eq!(fx.take().last().map(|p| p.strength), Some(100));
    }

    #[test]
    fn a_tap_without_turning_keeps_nothing() {
        let mut fx = Fx::new(1);
        let mut safe = Safe::new(0, &mut Rng::new(3));
        safe.input(Input::Pinch(true), &mut fx);
        safe.input(Input::Pinch(false), &mut fx);
        assert_eq!(safe.found, 0);
    }
}
