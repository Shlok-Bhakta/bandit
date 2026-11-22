//! Slalom: roll the wrist to steer a skier through the gates, like turning a key. Where the
//! wrist is when you start is straight ahead; a middle tap sets it again, and a thumb swipe left
//! or right swaps which way steers which (in case your wrist reads the other way round).

use crate::{banner, ink::*, Align, Canvas, Dir, Finger, Font, Fx, Game, Input, Rng, H, W};

const SKIER_Y: f32 = 30.0;
/// Screen pixels per degree of roll from straight ahead.
const GAIN: f32 = 4.2;
const LIVES: u8 = 3;

#[derive(Clone, Copy, PartialEq, Debug)]
enum State { Ready, Skiing, Over(u32) }

struct Gate { y: f32, centre: f32, width: f32, red: bool, done: bool }

pub struct Slalom {
    state: State,
    x: f32,
    /// The roll that's straight ahead.
    zero: Option<f32>,
    flipped: bool,
    gates: Vec<Gate>,
    /// Snow marks (x, y) drifting up with the slope.
    marks: Vec<(f32, f32)>,
    trail: Vec<(f32, f32)>,
    speed: f32,
    score: u32,
    lives: u8,
    best: u32,
    clock: u32,
    /// A gate missed or passed just now, for the flash.
    flash: Option<(bool, u32)>,
    /// The steer now (degrees), while the band reports the wrist.
    steering: Option<f32>,
    /// The band reports the wrist's roll.
    has_tilt: bool,
    rng: Rng,
}

impl Slalom {
    pub fn new(best: u32, rng: &mut Rng) -> Self {
        let mut rng = Rng::new(rng.next());
        let marks = (0..26).map(|_| (rng.range(0.0, W as f32), rng.range(0.0, H as f32))).collect();
        Slalom { state: State::Ready, x: W as f32 / 2.0, zero: None, flipped: false, gates: Vec::new(), marks, trail: Vec::new(), speed: 52.0,
                 score: 0, lives: LIVES, best, clock: 0, flash: None, steering: None, has_tilt: false, rng }
    }

    fn steer(&self, tilt: Option<f32>) -> Option<f32> {
        let (tilt, zero) = (tilt?, self.zero?);
        let delta = (tilt - zero + 540.0).rem_euclid(360.0) - 180.0;
        Some(if self.flipped { -delta } else { delta })
    }

    fn spawn(&mut self) {
        let last = self.gates.last().map_or(W as f32 / 2.0, |g| g.centre);
        let width = (52.0 - self.score as f32 * 0.6).max(32.0);
        let reach = 70.0;
        let centre = (last + self.rng.range(-reach, reach)).clamp(width / 2.0 + 8.0, W as f32 - width / 2.0 - 8.0);
        let red = self.gates.last().is_none_or(|g| !g.red);
        self.gates.push(Gate { y: H as f32 + 10.0, centre, width, red, done: false });
    }
}

impl Game for Slalom {
    fn input(&mut self, input: Input, fx: &mut Fx) {
        match (self.state, input) {
            (_, Input::Swipe(Dir::Left | Dir::Right)) => self.flipped = !self.flipped,
            (_, Input::Tap(Finger::Middle)) => self.zero = fx.tilt,
            (State::Ready, Input::Tap(Finger::Index)) if fx.tilt.is_some() => {
                self.zero = fx.tilt;
                self.state = State::Skiing;
                self.spawn();
            }
            (State::Over(at), Input::Tap(Finger::Index)) if self.clock - at > 800 => {
                let (best, flipped) = (self.best, self.flipped);
                *self = Slalom::new(best, &mut self.rng);
                self.flipped = flipped;
                self.zero = fx.tilt;
                self.state = State::Skiing;
                self.spawn();
            }
            _ => {}
        }
    }

    fn step(&mut self, ms: u32, fx: &mut Fx) -> bool {
        self.clock += ms;
        let dt = ms as f32 / 1000.0;
        let had = std::mem::replace(&mut self.has_tilt, fx.tilt.is_some());
        self.steering = self.steer(fx.tilt);
        if self.state == State::Ready { return had != self.has_tilt; }
        if let Some(steer) = self.steering {
            let goal = (W as f32 / 2.0 + steer * GAIN).clamp(6.0, W as f32 - 6.0);
            self.x += (goal - self.x) * (dt * 10.0).min(1.0);
        }
        if self.state != State::Skiing { return true; }
        self.speed = (52.0 + self.clock as f32 / 1000.0 * 1.6).min(118.0);
        let rise = self.speed * dt;
        for g in &mut self.gates { g.y -= rise; }
        for m in &mut self.marks { m.1 -= rise; if m.1 < 0.0 { m.1 += H as f32; } }
        for t in &mut self.trail { t.1 -= rise; }
        self.trail.push((self.x, SKIER_Y + 4.0));
        self.trail.retain(|t| t.1 > -2.0);
        if self.trail.len() > 40 { self.trail.remove(0); }
        let mut missed = false;
        for g in &mut self.gates {
            if !g.done && g.y <= SKIER_Y {
                g.done = true;
                if (self.x - g.centre).abs() <= g.width / 2.0 - 2.0 {
                    self.score += 1;
                    self.flash = Some((true, self.clock));
                    fx.buzz(25, 40);
                } else {
                    missed = true;
                    self.flash = Some((false, self.clock));
                    fx.buzz(220, 85);
                }
            }
        }
        if missed {
            self.lives -= 1;
            if self.lives == 0 {
                self.state = State::Over(self.clock);
                self.best = self.best.max(self.score);
            }
        }
        self.gates.retain(|g| g.y > -12.0);
        if self.gates.last().is_none_or(|g| g.y < H as f32 - 56.0) { self.spawn(); }
        true
    }

    fn draw(&self, c: &mut dyn Canvas) {
        c.fill(0, 0, W, H, BG);
        for &(x, y) in &self.marks { c.fill(x as i32, y as i32, 2, 1, LINE); }
        for &(x, y) in &self.trail { c.pixel(x as i32, y as i32, DIM); }
        for g in &self.gates {
            let ink = if g.red { RED } else { BLUE };
            for side in [-1.0f32, 1.0] {
                let px = (g.centre + side * g.width / 2.0) as i32;
                let y = g.y as i32;
                c.fill(px, y - 10, 1, 12, DIM);
                c.fill(if side < 0.0 { px - 6 } else { px + 1 }, y - 10, 6, 5, ink);
            }
        }
        // The skier: skis turned with the steer.
        let (sx, sy) = (self.x as i32, SKIER_Y as i32);
        let lean = (self.steering.unwrap_or(0.0) / 10.0) as i32;
        c.line(sx - 4, sy + 5 - lean.clamp(-2, 2), sx + 4, sy + 5 + lean.clamp(-2, 2), SKY);
        c.fill(sx - 2, sy - 2, 5, 6, AMBER);
        c.disc(sx, sy - 5, 2, WHITE);
        if let Some((good, at)) = self.flash {
            if self.clock - at < 300 { c.ring(sx, sy, 9, if good { GREEN } else { RED }); }
        }
        c.text(&format!("Gates {}", self.score), 8, 12, Font::SmallBold, Align::Left, TEXT);
        for i in 0..LIVES {
            c.disc(W - 12 - i as i32 * 10, 8, 3, if i < self.lives { RED } else { LINE });
        }
        // How far the wrist is rolled, on a bar along the bottom.
        let bar = W / 2;
        c.fill(bar - 60, H - 6, 120, 2, LINE);
        c.fill(bar - 1, H - 8, 2, 6, DIM);
        let offset = ((self.x - W as f32 / 2.0) / 2.0) as i32;
        c.fill(bar + offset.clamp(-60, 60) - 2, H - 9, 4, 8, SKY);
        match self.state {
            State::Ready => {
                let line1 = if self.has_tilt { "Roll your wrist to steer" } else { "Waiting for the wrist's motion..." };
                let line2 = if self.flipped { "Steering swapped: swipe to swap back" } else { "Tap to start, middle tap re-centres" };
                banner(c, "Slalom", line1, line2, SKY);
            }
            State::Over(at) => banner(c, &format!("{} gates", self.score), &format!("Best {}", self.best),
                                      if self.clock - at > 800 { "Tap to ski again" } else { "" }, RED),
            _ => {}
        }
    }

    fn best(&self) -> u32 { self.best.max(self.score) }
    fn motion(&self) -> bool { true }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steering_follows_the_tilt_and_gates_count() {
        let mut fx = Fx::new(1);
        let mut game = Slalom::new(0, &mut Rng::new(3));
        game.input(Input::Tap(Finger::Index), &mut fx);
        assert_eq!(game.state, State::Ready, "no tilt yet: it waits");
        fx.tilt = Some(170.0);
        game.input(Input::Tap(Finger::Index), &mut fx);
        assert_eq!(game.state, State::Skiing);
        // Across the ±180° seam: 170 → -170 is 20° right.
        fx.tilt = Some(-170.0);
        for _ in 0..30 { game.step(33, &mut fx); }
        assert!(game.x > W as f32 / 2.0 + 60.0, "rolled right, it went right ({})", game.x);
        game.input(Input::Swipe(Dir::Left), &mut fx);
        for _ in 0..30 { game.step(33, &mut fx); }
        assert!(game.x < W as f32 / 2.0 - 60.0, "swapped, it goes left ({})", game.x);
        // Following the gates keeps every life.
        game.flipped = false;
        let mut game = Slalom::new(0, &mut Rng::new(9));
        fx.tilt = Some(0.0);
        game.input(Input::Tap(Finger::Index), &mut fx);
        for _ in 0..2000 {
            let next = game.gates.iter().find(|g| !g.done).map_or(W as f32 / 2.0, |g| g.centre);
            fx.tilt = Some((next - W as f32 / 2.0) / GAIN);
            game.step(33, &mut fx);
        }
        assert_eq!(game.lives, LIVES, "followed every gate ({} passed)", game.score);
        assert!(game.score > 20);
    }
}
