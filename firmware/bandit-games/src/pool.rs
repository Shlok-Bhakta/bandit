//! Pool: pinch and turn to aim the cue (thumb swipes nudge it a degree), tap to start the power
//! swinging and tap again to strike. Six balls to sink in as few shots as you can; the band feels
//! every knock.

use crate::{banner, ink::*, Align, Canvas, Dir, Finger, Font, Fx, Game, Input, Rng, W};

const BALL: f32 = 4.0;
/// The felt's edges, where a ball's centre turns back at `BALL` in.
const LEFT: f32 = 10.0;
const RIGHT: f32 = 230.0;
const TOP: f32 = 22.0;
const BOTTOM: f32 = 126.0;
const POCKET: f32 = 7.5;
const POCKETS: [(f32, f32); 6] = [(LEFT, TOP), (120.0, TOP - 2.0), (RIGHT, TOP), (LEFT, BOTTOM), (120.0, BOTTOM + 2.0), (RIGHT, BOTTOM)];
const HEAD: (f32, f32) = (62.0, 74.0);
const SPOT: (f32, f32) = (160.0, 74.0);
const COLORS: [u8; 6] = [AMBER, BLUE, RED, VIOLET, ORANGE, GREEN];
/// Degrees of aim per dial step (6° of wrist turn).
const AIM_STEP: f32 = 2.0;
/// The power meter's swing, there and back (ms).
const SWING: u32 = 1500;
const MAX_SPEED: f32 = 460.0;
/// Taps this soon after the dial moved are the pinch letting go (ms).
const TAP_AFTER_TURN: u32 = 400;

#[derive(Clone, Copy, PartialEq, Debug)]
enum State { Aiming, Power(u32), Rolling, Won }

#[derive(Clone, Copy, Debug)]
struct Ball { x: f32, y: f32, vx: f32, vy: f32, ink: u8, sunk: bool }

pub struct Pool {
    balls: Vec<Ball>,
    state: State,
    /// Radians, 0 to the right, clockwise on the screen.
    aim: f32,
    shots: u32,
    /// Fewest shots to clear the table (0: never yet).
    best: u32,
    clock: u32,
    turned_at: u32,
    knocked_at: u32,
    scratched: bool,
    rng: Rng,
}

impl Pool {
    pub fn new(best: u32, rng: &mut Rng) -> Self {
        let mut balls = vec![Ball { x: HEAD.0, y: HEAD.1, vx: 0.0, vy: 0.0, ink: WHITE, sunk: false }];
        let mut k = 0;
        for row in 0..3 {
            for i in 0..=row {
                let (x, y) = (SPOT.0 + row as f32 * 7.2, SPOT.1 + (i as f32 - row as f32 / 2.0) * 8.4);
                balls.push(Ball { x, y, vx: 0.0, vy: 0.0, ink: COLORS[k], sunk: false });
                k += 1;
            }
        }
        Pool { balls, state: State::Aiming, aim: 0.0, shots: 0, best, clock: 0, turned_at: 0, knocked_at: 0, scratched: false, rng: Rng::new(rng.next()) }
    }

    fn power(&self, since: u32) -> f32 {
        let t = (self.clock - since) % SWING;
        let half = SWING / 2;
        if t < half { t as f32 / half as f32 } else { (SWING - t) as f32 / half as f32 }
    }

    fn strike(&mut self, power: f32, fx: &mut Fx) {
        let speed = 50.0 + power.max(0.05) * (MAX_SPEED - 50.0);
        self.balls[0].vx = self.aim.cos() * speed;
        self.balls[0].vy = self.aim.sin() * speed;
        self.shots += 1;
        self.state = State::Rolling;
        fx.buzz(30 + (power * 40.0) as u16, (40.0 + power * 55.0) as u8);
    }

    /// One small step of the table (`dt` seconds).
    fn physics(&mut self, dt: f32, fx: &mut Fx) {
        for b in self.balls.iter_mut().filter(|b| !b.sunk) {
            b.x += b.vx * dt;
            b.y += b.vy * dt;
            let speed = (b.vx * b.vx + b.vy * b.vy).sqrt();
            if speed > 0.0 {
                // Rolling friction, a little more when fast.
                let slower = (speed - (55.0 + 0.45 * speed) * dt).max(0.0) / speed;
                b.vx *= slower;
                b.vy *= slower;
            }
        }
        let mut knock: f32 = 0.0;
        for b in self.balls.iter_mut().filter(|b| !b.sunk) {
            if POCKETS.iter().any(|(px, py)| (b.x - px).powi(2) + (b.y - py).powi(2) < POCKET * POCKET) {
                b.sunk = true;
                b.vx = 0.0;
                b.vy = 0.0;
                knock = knock.max(-1.0);
                continue;
            }
            if b.x < LEFT + BALL { b.x = LEFT + BALL; knock = knock.max(b.vx.abs() * 0.5); b.vx = -b.vx * 0.78; }
            if b.x > RIGHT - BALL { b.x = RIGHT - BALL; knock = knock.max(b.vx.abs() * 0.5); b.vx = -b.vx * 0.78; }
            if b.y < TOP + BALL { b.y = TOP + BALL; knock = knock.max(b.vy.abs() * 0.5); b.vy = -b.vy * 0.78; }
            if b.y > BOTTOM - BALL { b.y = BOTTOM - BALL; knock = knock.max(b.vy.abs() * 0.5); b.vy = -b.vy * 0.78; }
        }
        for i in 0..self.balls.len() {
            for j in i + 1..self.balls.len() {
                let (a, b) = (self.balls[i], self.balls[j]);
                if a.sunk || b.sunk { continue; }
                let (dx, dy) = (b.x - a.x, b.y - a.y);
                let d2 = dx * dx + dy * dy;
                if d2 >= (2.0 * BALL).powi(2) || d2 == 0.0 { continue; }
                let d = d2.sqrt();
                let (nx, ny) = (dx / d, dy / d);
                let overlap = 2.0 * BALL - d;
                let along = (b.vx - a.vx) * nx + (b.vy - a.vy) * ny;
                let (head, tail) = self.balls.split_at_mut(j);
                let (a, b) = (&mut head[i], &mut tail[0]);
                a.x -= nx * overlap / 2.0;
                a.y -= ny * overlap / 2.0;
                b.x += nx * overlap / 2.0;
                b.y += ny * overlap / 2.0;
                if along < 0.0 {
                    let impulse = -along * 0.96;
                    a.vx -= impulse * nx;
                    a.vy -= impulse * ny;
                    b.vx += impulse * nx;
                    b.vy += impulse * ny;
                    knock = knock.max(-along);
                }
            }
        }
        if knock < 0.0 {
            fx.buzz(50, 80);
            fx.at(110, 50, 80);
        } else if knock > 25.0 && self.clock - self.knocked_at > 45 {
            self.knocked_at = self.clock;
            fx.buzz(20 + (knock / 20.0).min(30.0) as u16, (15.0 + knock / 6.0).min(90.0) as u8);
        }
    }

    fn still(&self) -> bool { self.balls.iter().all(|b| b.sunk || b.vx * b.vx + b.vy * b.vy < 9.0) }

    /// Where the aim line meets a ball or the cushion.
    fn sight(&self) -> (f32, f32, bool) {
        let cue = self.balls[0];
        let (dx, dy) = (self.aim.cos(), self.aim.sin());
        let mut t = 0.0;
        while t < 400.0 {
            t += 1.5;
            let (x, y) = (cue.x + dx * t, cue.y + dy * t);
            if self.balls[1..].iter().any(|b| !b.sunk && (b.x - x).powi(2) + (b.y - y).powi(2) < (2.0 * BALL).powi(2)) { return (x, y, true); }
            if !(LEFT + BALL..=RIGHT - BALL).contains(&x) || !(TOP + BALL..=BOTTOM - BALL).contains(&y) { return (x, y, false); }
        }
        (cue.x + dx * t, cue.y + dy * t, false)
    }
}

impl Game for Pool {
    fn input(&mut self, input: Input, fx: &mut Fx) {
        let since_turn = self.clock - self.turned_at;
        match (self.state, input) {
            (State::Aiming | State::Power(_), Input::Dial(steps)) => {
                self.aim += (steps as f32 * AIM_STEP).to_radians();
                self.turned_at = self.clock;
                self.state = State::Aiming;
                fx.buzz(20, 15);
            }
            (State::Aiming, Input::Swipe(dir)) => {
                let by = match dir { Dir::Left | Dir::Up => -1.0f32, Dir::Right | Dir::Down => 1.0 };
                self.aim += by.to_radians();
            }
            (State::Aiming, Input::Tap(Finger::Index)) if since_turn > TAP_AFTER_TURN => self.state = State::Power(self.clock),
            (State::Power(since), Input::Tap(Finger::Index)) => { let power = self.power(since); self.strike(power, fx); }
            (State::Power(_), Input::Tap(Finger::Middle)) => self.state = State::Aiming,
            (State::Won, Input::Tap(Finger::Index)) => {
                let best = self.best;
                *self = Pool::new(best, &mut self.rng);
            }
            _ => {}
        }
    }

    fn step(&mut self, ms: u32, fx: &mut Fx) -> bool {
        self.clock += ms;
        match self.state {
            State::Rolling => {
                let steps = ms.div_ceil(3).max(1);
                for _ in 0..steps { self.physics(ms as f32 / 1000.0 / steps as f32, fx); }
                if self.balls[0].sunk { self.scratched = true; }
                if self.still() {
                    for b in &mut self.balls { b.vx = 0.0; b.vy = 0.0; }
                    if self.balls[1..].iter().all(|b| b.sunk) {
                        self.state = State::Won;
                        if self.best == 0 || self.shots < self.best { self.best = self.shots; }
                        for i in 0..3 { fx.at(i * 150, 70, 90); }
                        return true;
                    }
                    if std::mem::take(&mut self.scratched) {
                        // Back on the head spot, or the nearest free place to its left.
                        let mut x = HEAD.0;
                        while self.balls[1..].iter().any(|b| !b.sunk && (b.x - x).powi(2) + (b.y - HEAD.1).powi(2) < 100.0) { x -= 9.0; }
                        let jitter = self.rng.range(-0.5, 0.5);
                        self.balls[0] = Ball { x: x.max(LEFT + BALL), y: HEAD.1 + jitter, vx: 0.0, vy: 0.0, ink: WHITE, sunk: false };
                        fx.buzz(300, 70);
                    }
                    self.state = State::Aiming;
                }
                true
            }
            State::Power(_) => true,
            _ => false,
        }
    }

    fn draw(&self, c: &mut dyn Canvas) {
        c.fill(0, 0, W, crate::H, BG);
        // Rails, felt, pockets.
        c.rounded(2, 14, 236, 120, 8, LINE);
        c.fill(LEFT as i32 - 4, TOP as i32 - 4, (RIGHT - LEFT) as i32 + 8, (BOTTOM - TOP) as i32 + 8, FELT);
        for (px, py) in POCKETS { c.disc(px as i32, py as i32, POCKET as i32, BG); }
        let cue = self.balls[0];
        if matches!(self.state, State::Aiming | State::Power(_)) {
            let (sx, sy, ball) = self.sight();
            let (dx, dy) = (self.aim.cos(), self.aim.sin());
            let length = ((sx - cue.x).powi(2) + (sy - cue.y).powi(2)).sqrt();
            let mut t = 8.0;
            while t < length {
                c.pixel((cue.x + dx * t) as i32, (cue.y + dy * t) as i32, TEXT);
                t += 4.0;
            }
            if ball { c.ring(sx as i32, sy as i32, BALL as i32, TEXT); }
            // The cue, drawn back as the power grows.
            let pull = match self.state { State::Power(since) => 3.0 + self.power(since) * 14.0, _ => 3.0 };
            let (from, to) = (BALL + pull, BALL + pull + 70.0);
            for side in [-0.5f32, 0.5] {
                let (ox, oy) = (-dy * side, dx * side);
                c.line((cue.x - dx * from + ox) as i32, (cue.y - dy * from + oy) as i32, (cue.x - dx * to + ox) as i32, (cue.y - dy * to + oy) as i32, AMBER);
            }
            c.line((cue.x - dx * from) as i32, (cue.y - dy * from) as i32, (cue.x - dx * (from + 4.0)) as i32, (cue.y - dy * (from + 4.0)) as i32, SKY);
        }
        for b in self.balls.iter().filter(|b| !b.sunk) {
            c.disc(b.x as i32, b.y as i32, BALL as i32, b.ink);
            c.pixel(b.x as i32 - 1, b.y as i32 - 2, WHITE);
        }
        // The heads-up line: shots, balls left, what to do now.
        c.text(&format!("Shots {}", self.shots), 6, 10, Font::SmallBold, Align::Left, TEXT);
        let left: Vec<u8> = self.balls[1..].iter().filter(|b| !b.sunk).map(|b| b.ink).collect();
        for (i, ink) in left.iter().enumerate() { c.disc(58 + i as i32 * 8, 6, 3, *ink); }
        let hint = match self.state {
            State::Aiming => "Pinch and turn to aim, tap",
            State::Power(_) => "Tap to strike",
            _ => "",
        };
        c.text(hint, W - 6, 10, Font::Small, Align::Right, DIM);
        if let State::Power(since) = self.state {
            let p = self.power(since);
            c.rounded(W / 2 - 40, 117, 80, 6, 3, BG);
            c.rounded(W / 2 - 40, 117, (80.0 * p) as i32 + 2, 6, 3, if p > 0.8 { RED } else if p > 0.5 { AMBER } else { GREEN });
        }
        if self.state == State::Won {
            banner(c, "Table cleared", &format!("{} shots, best {}", self.shots, self.best), "Tap to rack again", LIME);
        }
    }

    fn best(&self) -> u32 { self.best }
    fn motion(&self) -> bool { true }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_hard_break_scatters_and_stops() {
        let mut fx = Fx::new(1);
        let mut pool = Pool::new(0, &mut Rng::new(2));
        pool.clock = 1000;
        pool.input(Input::Tap(Finger::Index), &mut fx);
        pool.clock += SWING / 2;
        pool.input(Input::Tap(Finger::Index), &mut fx);
        assert_eq!(pool.state, State::Rolling);
        for _ in 0..600 { pool.step(33, &mut fx); if pool.state != State::Rolling { break; } }
        assert_ne!(pool.state, State::Rolling, "the balls stop");
        assert!(pool.balls[1..].iter().any(|b| (b.x - SPOT.0).abs() > 20.0 || b.sunk), "the rack broke");
        assert!(!fx.take().is_empty(), "knocks buzz");
        for b in &pool.balls { if !b.sunk { assert!((LEFT..=RIGHT).contains(&b.x) && (TOP..=BOTTOM).contains(&b.y)); } }
    }

    #[test]
    fn clears_the_table_eventually() {
        let mut fx = Fx::new(1);
        let mut pool = Pool::new(0, &mut Rng::new(8));
        for _shot in 0..400 {
            if pool.state == State::Won { break; }
            // Aim straight at the first ball left.
            let cue = pool.balls[0];
            if let Some(target) = pool.balls[1..].iter().find(|b| !b.sunk) { pool.aim = (target.y - cue.y).atan2(target.x - cue.x); }
            pool.clock += 1000;
            pool.input(Input::Tap(Finger::Index), &mut fx);
            pool.clock += SWING / 3;
            pool.input(Input::Tap(Finger::Index), &mut fx);
            for _ in 0..900 { pool.step(33, &mut fx); if pool.state != State::Rolling { break; } }
            fx.take();
        }
        assert_eq!(pool.state, State::Won, "won in {} shots", pool.shots);
    }
}
