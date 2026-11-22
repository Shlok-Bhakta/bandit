//! Rocks: a ship among drifting rocks, flown with the whole band. Roll the wrist and the ship
//! turns with it, like a knob (a quarter turn each way points it anywhere). Hold the index pinch
//! to thrust (a tap is a puff), feeling the engine, and tap the middle finger to fire. The thumb
//! can't do both at once, but the ship coasts: burn, let go, shoot. Swipe down to jump into
//! hyperspace, up to make where the wrist is now straight up, left or right to swap the turn.

use crate::{banner, ink::*, Align, Canvas, Dir, Finger, Font, Fx, Game, Ink, Input, Rng, H, W};

/// Degrees the ship turns per degree of wrist roll.
const TURN: f32 = 2.0;
/// Without the wrist (the Cardputer's keys): degrees per step of the dial.
const KEY_TURN: f32 = 15.0;
/// px/s².
const THRUST: f32 = 150.0;
const MAX_SPEED: f32 = 150.0;
/// The share of its speed the ship loses each second.
const DRAG: f32 = 0.3;
const SHOT_SPEED: f32 = 230.0;
const SHOT_LIFE: u32 = 650;
const SHOTS: usize = 5;
const FIRE_GAP: u32 = 110;
const SHIP_R: f32 = 5.0;
const LIVES: u8 = 3;
/// After appearing, rocks pass through the ship (it blinks).
const SAFE_MS: u32 = 2200;
/// A tap's thrust.
const PUFF: u32 = 180;
/// The engine's rumble on the wrist, one buzz this often.
const RUMBLE: u32 = 150;
const EXTRA_LIFE: u32 = 5000;

#[derive(Clone, Copy, PartialEq, Debug)]
enum State {
    Ready,
    Flying,
    /// The ship broke up: back then.
    Lost(u32),
    Over(u32),
}

struct Rock { x: f32, y: f32, vx: f32, vy: f32, size: u8, angle: f32, spin: f32, shape: [f32; 9] }

impl Rock {
    fn r(&self) -> f32 { match self.size { 3 => 15.0, 2 => 8.0, _ => 4.0 } }
    fn points(&self) -> u32 { match self.size { 3 => 20, 2 => 50, _ => 100 } }
}

struct Shot { x: f32, y: f32, vx: f32, vy: f32, born: u32 }

struct Spark { x: f32, y: f32, vx: f32, vy: f32, until: u32, ink: Ink }

pub struct Rocks {
    state: State,
    x: f32,
    y: f32,
    vx: f32,
    vy: f32,
    /// Degrees, 0 up, clockwise.
    heading: f32,
    /// The roll that's straight up.
    zero: Option<f32>,
    flipped: bool,
    /// The keys' turn, for play without the wrist.
    keyed: f32,
    pinched: bool,
    puff_until: u32,
    rumble_at: u32,
    fired_at: Option<u32>,
    rocks: Vec<Rock>,
    shots: Vec<Shot>,
    sparks: Vec<Spark>,
    score: u32,
    lives: u8,
    wave: u32,
    /// The next wave comes then.
    next_wave: Option<u32>,
    safe_until: u32,
    best: u32,
    clock: u32,
    has_tilt: bool,
    rng: Rng,
}

fn wrap(degrees: f32) -> f32 { (degrees + 540.0).rem_euclid(360.0) - 180.0 }

/// The unit vector a heading points along (screen y down).
fn along(heading: f32) -> (f32, f32) {
    let a = heading.to_radians();
    (a.sin(), -a.cos())
}

impl Rocks {
    pub fn new(best: u32, rng: &mut Rng) -> Self {
        let mut game = Rocks {
            state: State::Ready, x: W as f32 / 2.0, y: H as f32 / 2.0, vx: 0.0, vy: 0.0, heading: 0.0, zero: None, flipped: false,
            keyed: 0.0, pinched: false, puff_until: 0, rumble_at: 0, fired_at: None, rocks: Vec::new(), shots: Vec::new(),
            sparks: Vec::new(), score: 0, lives: LIVES, wave: 1, next_wave: None, safe_until: 0, best, clock: 0, has_tilt: false,
            rng: Rng::new(rng.next()),
        };
        // Rocks drift behind the title.
        game.spawn_wave();
        game
    }

    fn start(&mut self, fx: &Fx) {
        let (best, flipped) = (self.best, self.flipped);
        *self = Rocks::new(best, &mut self.rng);
        self.flipped = flipped;
        self.zero = fx.tilt;
        self.has_tilt = fx.tilt.is_some();
        self.rocks.clear();
        self.spawn_wave();
        self.state = State::Flying;
        self.safe_until = SAFE_MS;
    }

    fn spawn_wave(&mut self) {
        let count = (2 + self.wave).min(7);
        let speed = (14.0 + self.wave as f32 * 4.0).min(40.0);
        for _ in 0..count {
            // Away from the ship.
            let (mut x, mut y) = (0.0, 0.0);
            for _ in 0..20 {
                x = self.rng.range(0.0, W as f32);
                y = self.rng.range(0.0, H as f32);
                if (x - self.x).hypot(y - self.y) > 60.0 { break; }
            }
            let (heading, speed) = (self.rng.range(0.0, 360.0), self.rng.range(speed, speed * 1.8));
            let rock = self.rock(x, y, 3, heading, speed);
            self.rocks.push(rock);
        }
    }

    fn rock(&mut self, x: f32, y: f32, size: u8, heading: f32, speed: f32) -> Rock {
        let (dx, dy) = along(heading);
        let mut shape = [1.0; 9];
        for s in &mut shape { *s = self.rng.range(0.72, 1.12); }
        Rock { x, y, vx: dx * speed, vy: dy * speed, size, angle: self.rng.range(0.0, std::f32::consts::TAU), spin: self.rng.range(-1.6, 1.6), shape }
    }

    /// The rock breaks: into two smaller ones, faster, or into dust.
    fn smash(&mut self, i: usize, fx: &mut Fx) {
        let rock = self.rocks.swap_remove(i);
        self.score += rock.points();
        if self.score / EXTRA_LIFE != (self.score - rock.points()) / EXTRA_LIFE && self.lives < 5 {
            self.lives += 1;
            fx.at(200, 30, 50);
            fx.at(300, 30, 50);
        }
        match rock.size {
            3 => fx.buzz(90, 70),
            2 => fx.buzz(55, 50),
            _ => fx.buzz(30, 35),
        }
        self.burst(rock.x, rock.y, 4 + rock.size as usize * 3, TEXT);
        if rock.size > 1 {
            let heading = rock.vx.atan2(-rock.vy).to_degrees();
            let speed = rock.vx.hypot(rock.vy) * self.rng.range(1.2, 1.6) + 6.0;
            for side in [-1.0, 1.0] {
                let turn = side * self.rng.range(25.0, 60.0);
                let piece = self.rock(rock.x, rock.y, rock.size - 1, heading + turn, speed);
                self.rocks.push(piece);
            }
        }
    }

    fn burst(&mut self, x: f32, y: f32, n: usize, ink: Ink) {
        for _ in 0..n {
            if self.sparks.len() >= 60 { break; }
            let (dx, dy) = along(self.rng.range(0.0, 360.0));
            let speed = self.rng.range(20.0, 70.0);
            let until = self.clock + self.rng.range(250.0, 550.0) as u32;
            self.sparks.push(Spark { x, y, vx: dx * speed, vy: dy * speed, until, ink });
        }
    }

    fn steer(&self, tilt: Option<f32>) -> Option<f32> {
        let delta = wrap(tilt? - self.zero?);
        Some(if self.flipped { -delta } else { delta })
    }

    fn thrusting(&self) -> bool { self.state == State::Flying && (self.pinched || self.clock < self.puff_until) }

    fn fire(&mut self, fx: &mut Fx) {
        if self.shots.len() >= SHOTS || self.fired_at.is_some_and(|at| self.clock - at < FIRE_GAP) { return; }
        let (dx, dy) = along(self.heading);
        self.shots.push(Shot { x: self.x + dx * 7.0, y: self.y + dy * 7.0, vx: dx * SHOT_SPEED + self.vx, vy: dy * SHOT_SPEED + self.vy, born: self.clock });
        self.fired_at = Some(self.clock);
        fx.buzz(20, 22);
    }

    fn hyperspace(&mut self, fx: &mut Fx) {
        self.burst(self.x, self.y, 8, SKY);
        self.x = self.rng.range(10.0, W as f32 - 10.0);
        self.y = self.rng.range(16.0, H as f32 - 10.0);
        self.vx = 0.0;
        self.vy = 0.0;
        self.burst(self.x, self.y, 8, SKY);
        fx.buzz(40, 40);
        fx.at(90, 120, 70);
    }

    fn lose_ship(&mut self, fx: &mut Fx) {
        self.burst(self.x, self.y, 18, ORANGE);
        self.burst(self.x, self.y, 8, AMBER);
        self.lives -= 1;
        self.shots.clear();
        fx.buzz(260, 100);
        fx.at(330, 160, 60);
        fx.at(560, 100, 30);
        self.state = if self.lives == 0 {
            self.best = self.best.max(self.score);
            State::Over(self.clock)
        } else {
            State::Lost(self.clock + 1500)
        };
    }

    /// The copies of a thing near an edge, so it shows on both sides.
    fn copies(x: f32, y: f32, r: f32) -> impl Iterator<Item = (f32, f32)> {
        let xs = [0.0, if x < r { W as f32 } else if x > W as f32 - r { -(W as f32) } else { 0.0 }];
        let ys = [0.0, if y < r { H as f32 } else if y > H as f32 - r { -(H as f32) } else { 0.0 }];
        let mut out = [(0.0, 0.0); 4];
        let mut n = 0;
        for (i, ox) in xs.into_iter().enumerate() {
            for (j, oy) in ys.into_iter().enumerate() {
                if (i == 1 && ox == 0.0) || (j == 1 && oy == 0.0) { continue; }
                out[n] = (x + ox, y + oy);
                n += 1;
            }
        }
        out.into_iter().take(n)
    }

    fn draw_ship(&self, c: &mut dyn Canvas, x: f32, y: f32, heading: f32, flame: bool, ink: Ink) {
        let a = heading.to_radians();
        let (sin, cos) = (a.sin(), a.cos());
        let at = |px: f32, py: f32| ((x + px * cos - py * sin) as i32, (y + px * sin + py * cos) as i32);
        let (nose, left, notch, right) = (at(0.0, -7.0), at(-5.0, 5.0), at(0.0, 2.5), at(5.0, 5.0));
        if flame {
            let tail = at(0.0, 8.0 + (self.clock / 40 % 3) as f32 * 1.5);
            for side in [at(-2.5, 4.0), at(2.5, 4.0)] { c.line(side.0, side.1, tail.0, tail.1, ORANGE); }
        }
        for (p, q) in [(nose, left), (left, notch), (notch, right), (right, nose)] { c.line(p.0, p.1, q.0, q.1, ink); }
    }
}

impl Game for Rocks {
    fn input(&mut self, input: Input, fx: &mut Fx) {
        if let Input::Pinch(down) = input { self.pinched = down; }
        match (self.state, input) {
            (_, Input::Swipe(Dir::Left | Dir::Right)) => { self.flipped = !self.flipped; fx.buzz(25, 30); }
            (_, Input::Swipe(Dir::Up)) => { self.zero = fx.tilt; self.keyed = 0.0; fx.buzz(25, 30); }
            (_, Input::Dial(steps)) if fx.tilt.is_none() => self.keyed += steps as f32 * KEY_TURN * if self.flipped { -1.0 } else { 1.0 },
            (State::Ready, Input::Tap(_)) => self.start(fx),
            (State::Over(at), Input::Tap(_)) if self.clock - at > 900 => self.start(fx),
            (State::Flying, Input::Tap(Finger::Middle)) => self.fire(fx),
            (State::Flying, Input::Tap(Finger::Index)) => self.puff_until = self.clock + PUFF,
            (State::Flying, Input::Swipe(Dir::Down)) => self.hyperspace(fx),
            _ => {}
        }
    }

    fn step(&mut self, ms: u32, fx: &mut Fx) -> bool {
        self.clock += ms;
        let dt = ms as f32 / 1000.0;
        self.has_tilt = fx.tilt.is_some();

        // The ship turns with the wrist, eased (the band's roll is a little rough).
        let goal = wrap(self.steer(fx.tilt).map_or(0.0, |s| s * TURN) + self.keyed);
        self.heading = wrap(self.heading + wrap(goal - self.heading) * (dt * 18.0).min(1.0));

        if self.thrusting() {
            let (dx, dy) = along(self.heading);
            self.vx += dx * THRUST * dt;
            self.vy += dy * THRUST * dt;
            let speed = self.vx.hypot(self.vy);
            if speed > MAX_SPEED { self.vx *= MAX_SPEED / speed; self.vy *= MAX_SPEED / speed; }
            if self.clock >= self.rumble_at {
                fx.buzz(30, 14);
                self.rumble_at = self.clock + RUMBLE;
            }
            if self.clock / 40 != (self.clock - ms) / 40 && self.sparks.len() < 60 {
                let (dx, dy) = along(self.heading);
                let until = self.clock + 180;
                self.sparks.push(Spark { x: self.x - dx * 7.0, y: self.y - dy * 7.0, vx: -dx * 40.0 + self.vx, vy: -dy * 40.0 + self.vy, until, ink: RED });
            }
        }
        let drag = (1.0 - DRAG * dt).max(0.0);
        self.vx *= drag;
        self.vy *= drag;
        if self.state == State::Flying {
            self.x = (self.x + self.vx * dt).rem_euclid(W as f32);
            self.y = (self.y + self.vy * dt).rem_euclid(H as f32);
        }

        for rock in &mut self.rocks {
            rock.x = (rock.x + rock.vx * dt).rem_euclid(W as f32);
            rock.y = (rock.y + rock.vy * dt).rem_euclid(H as f32);
            rock.angle += rock.spin * dt;
        }
        for shot in &mut self.shots {
            shot.x = (shot.x + shot.vx * dt).rem_euclid(W as f32);
            shot.y = (shot.y + shot.vy * dt).rem_euclid(H as f32);
        }
        let clock = self.clock;
        self.shots.retain(|s| clock - s.born < SHOT_LIFE);
        for spark in &mut self.sparks {
            spark.x += spark.vx * dt;
            spark.y += spark.vy * dt;
        }
        self.sparks.retain(|s| clock < s.until);

        if matches!(self.state, State::Ready | State::Over(_)) { return true; }

        // Shots into rocks (the distance the short way round the screen).
        let near = |ax: f32, ay: f32, bx: f32, by: f32, r: f32| {
            let dx = (ax - bx).abs().min(W as f32 - (ax - bx).abs());
            let dy = (ay - by).abs().min(H as f32 - (ay - by).abs());
            dx * dx + dy * dy < r * r
        };
        let mut s = 0;
        while s < self.shots.len() {
            let shot = &self.shots[s];
            match self.rocks.iter().position(|r| near(shot.x, shot.y, r.x, r.y, r.r() + 1.0)) {
                Some(i) => { self.shots.swap_remove(s); self.smash(i, fx); }
                None => s += 1,
            }
        }
        match self.state {
            State::Flying if self.clock >= self.safe_until => {
                if let Some(i) = self.rocks.iter().position(|r| near(self.x, self.y, r.x, r.y, r.r() + SHIP_R * 0.8)) {
                    self.smash(i, fx);
                    self.lose_ship(fx);
                }
            }
            State::Lost(at) if self.clock >= at => {
                (self.x, self.y, self.vx, self.vy) = (W as f32 / 2.0, H as f32 / 2.0, 0.0, 0.0);
                self.safe_until = self.clock + SAFE_MS;
                self.state = State::Flying;
                fx.buzz(30, 30);
            }
            _ => {}
        }
        if self.rocks.is_empty() {
            match self.next_wave {
                None => self.next_wave = Some(self.clock + 1400),
                Some(at) if self.clock >= at => {
                    self.next_wave = None;
                    self.wave += 1;
                    self.spawn_wave();
                    fx.buzz(25, 40);
                    fx.at(120, 25, 40);
                }
                _ => {}
            }
        }
        true
    }

    fn draw(&self, c: &mut dyn Canvas) {
        c.fill(0, 0, W, H, BG);
        // A few fixed stars.
        for i in 0..24u32 {
            let h = i.wrapping_mul(2654435761);
            c.pixel((h % W as u32) as i32, (h / 7 % H as u32) as i32, LINE);
        }
        for spark in &self.sparks { c.pixel(spark.x as i32, spark.y as i32, spark.ink); }
        for rock in &self.rocks {
            let r = rock.r();
            let ink = if rock.size == 1 { DIM } else { TEXT };
            for (x, y) in Self::copies(rock.x, rock.y, r) {
                if !c.visible((x - r) as i32 - 1, (y - r) as i32 - 1, 2 * r as i32 + 3, 2 * r as i32 + 3) { continue; }
                let n = rock.shape.len();
                let point = |i: usize| {
                    let a = rock.angle + i as f32 * std::f32::consts::TAU / n as f32;
                    ((x + a.cos() * r * rock.shape[i % n]) as i32, (y + a.sin() * r * rock.shape[i % n]) as i32)
                };
                let mut last = point(0);
                for i in 1..=n {
                    let next = point(i);
                    c.line(last.0, last.1, next.0, next.1, ink);
                    last = next;
                }
            }
        }
        for shot in &self.shots { c.fill(shot.x as i32 - 1, shot.y as i32 - 1, 2, 2, AMBER); }
        let blinking = self.clock < self.safe_until && (self.clock / 120) % 2 == 1;
        if matches!(self.state, State::Flying) && !blinking {
            for (x, y) in Self::copies(self.x, self.y, 9.0) { self.draw_ship(c, x, y, self.heading, self.thrusting(), SKY); }
        }

        // Score, wave, ships left.
        c.text(&self.score.to_string(), 6, 11, Font::SmallBold, Align::Left, TEXT);
        if self.state != State::Ready { c.text(&format!("Wave {}", self.wave), W / 2, 11, Font::Small, Align::Center, DIM); }
        for i in 0..self.lives as i32 { self.draw_ship(c, (W - 9 - i * 13) as f32, 8.0, 0.0, false, TEXT); }
        if let Some(at) = self.next_wave {
            if self.clock + 900 >= at { c.text(&format!("Wave {}", self.wave + 1), W / 2, H / 2 + 6, Font::Title, Align::Center, WHITE); }
        }
        match self.state {
            State::Ready => {
                let line1 = if self.has_tilt { "Roll to turn, pinch to thrust, middle fires" } else { "Waiting for the wrist's motion..." };
                let line2 = if self.flipped { "Turning swapped: swipe sideways to swap back" } else { "Tap to fly, swipe down for hyperspace" };
                banner(c, "Rocks", line1, line2, ORANGE);
            }
            State::Over(at) => banner(c, &format!("{} points", self.score), &format!("Wave {}, best {}", self.wave, self.best),
                                      if self.clock - at > 900 { "Tap to fly again" } else { "" }, RED),
            _ => {}
        }
    }

    fn best(&self) -> u32 { self.best.max(self.score) }
    fn motion(&self) -> bool { true }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn flying(seed: u32, fx: &mut Fx) -> Rocks {
        let mut game = Rocks::new(0, &mut Rng::new(seed));
        fx.tilt = Some(0.0);
        game.input(Input::Tap(Finger::Index), fx);
        assert_eq!(game.state, State::Flying);
        game
    }

    #[test]
    fn the_ship_turns_with_the_wrist() {
        let mut fx = Fx::new(1);
        let mut game = flying(3, &mut fx);
        fx.tilt = Some(45.0);
        for _ in 0..30 { game.step(20, &mut fx); }
        assert!((game.heading - 90.0).abs() < 2.0, "a quarter roll right points it right ({})", game.heading);
        // Past half a turn of the ship, across the seam, it keeps going round.
        fx.tilt = Some(-80.0);
        for _ in 0..30 { game.step(20, &mut fx); }
        assert!((wrap(game.heading - 200.0)).abs() < 2.0, "{}", game.heading);
        game.input(Input::Swipe(Dir::Right), &mut fx);
        for _ in 0..30 { game.step(20, &mut fx); }
        assert!((wrap(game.heading - 160.0)).abs() < 2.0, "swapped ({})", game.heading);
        // Swipe up: where the wrist is now is straight up.
        game.input(Input::Swipe(Dir::Up), &mut fx);
        for _ in 0..30 { game.step(20, &mut fx); }
        assert!(game.heading.abs() < 2.0, "{}", game.heading);
    }

    #[test]
    fn the_pinch_thrusts_and_it_coasts() {
        let mut fx = Fx::new(1);
        let mut game = flying(4, &mut fx);
        game.rocks.clear();
        game.next_wave = Some(u32::MAX);
        fx.tilt = Some(45.0);
        for _ in 0..20 { game.step(20, &mut fx); }
        fx.take();
        game.input(Input::Pinch(true), &mut fx);
        for _ in 0..25 { game.step(20, &mut fx); }
        assert!(game.vx > 50.0 && game.vy.abs() < 5.0, "it went right ({}, {})", game.vx, game.vy);
        assert!(fx.take().len() >= 3, "the engine rumbles on the wrist");
        game.input(Input::Pinch(false), &mut fx);
        let speed = game.vx;
        for _ in 0..25 { game.step(20, &mut fx); }
        assert!(game.vx > speed * 0.7 && game.vx < speed, "coasting, slowing a little");
        assert!(fx.take().is_empty(), "quiet without the engine");
    }

    #[test]
    fn a_player_clears_waves() {
        let mut fx = Fx::new(1);
        let mut game = flying(11, &mut fx);
        game.safe_until = u32::MAX;
        for step in 0..9000 {
            // Turn toward the nearest rock and fire once lined up.
            if let Some(rock) = game.rocks.iter().min_by(|a, b| {
                let d = |r: &Rock| (r.x - game.x).hypot(r.y - game.y);
                d(a).total_cmp(&d(b))
            }) {
                let want = (rock.x - game.x).atan2(-(rock.y - game.y)).to_degrees();
                fx.tilt = Some(wrap(want) / TURN);
                if wrap(want - game.heading).abs() < 6.0 && step % 4 == 0 { game.input(Input::Tap(Finger::Middle), &mut fx); }
            }
            game.step(20, &mut fx);
            fx.take();
        }
        assert!(game.wave >= 3, "cleared waves (wave {}, {} points)", game.wave, game.score);
        assert!(game.score > 1000);
    }

    #[test]
    fn rocks_cost_ships_until_its_over() {
        let mut fx = Fx::new(1);
        let mut game = flying(5, &mut fx);
        for _ in 0..LIVES {
            game.safe_until = 0;
            let (x, y) = (game.x, game.y);
            let rock = game.rock(x, y, 3, 0.0, 0.0);
            game.rocks.push(rock);
            game.step(20, &mut fx);
            assert!(matches!(game.state, State::Lost(_) | State::Over(_)));
            for _ in 0..100 { game.step(20, &mut fx); }
        }
        assert!(matches!(game.state, State::Over(_)));
        assert_eq!(game.best, game.score);
        for _ in 0..50 { game.step(20, &mut fx); }
        game.input(Input::Tap(Finger::Middle), &mut fx);
        assert_eq!(game.state, State::Flying, "again");
        assert_eq!(game.lives, LIVES);
    }

    #[test]
    fn copies_at_the_edges() {
        assert_eq!(Rocks::copies(100.0, 60.0, 10.0).count(), 1);
        assert_eq!(Rocks::copies(4.0, 60.0, 10.0).count(), 2);
        assert_eq!(Rocks::copies(4.0, 130.0, 10.0).count(), 4);
    }
}
