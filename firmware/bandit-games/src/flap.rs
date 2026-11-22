//! Flap: tap index to thumb to fly up through the gaps. Gravity a little gentler than the
//! original's, and the gaps wider, for the band's tap arriving a moment after the fingers meet.

use crate::{banner, ink::*, Align, Canvas, Font, Fx, Game, Input, Rng, H, W};

const BIRD_X: f32 = 64.0;
const R: f32 = 5.0;
const GRAVITY: f32 = 540.0;
const FLAP: f32 = -172.0;
const GAP: f32 = 52.0;
const PIPE_W: f32 = 24.0;
const SPACING: f32 = 98.0;
const GROUND: f32 = 126.0;
/// After a crash, taps start again only after this (ms): the tap that crashed isn't a restart.
const SETTLE: u32 = 700;

#[derive(Clone, Copy, PartialEq, Debug)]
enum State { Ready, Flying, Dead }

struct Pipe { x: f32, gap: f32, scored: bool }

pub struct Flap {
    state: State,
    y: f32,
    vy: f32,
    pipes: Vec<Pipe>,
    score: u32,
    best: u32,
    clock: u32,
    dead_at: u32,
    /// How far the world has moved (px), for the ground and the stars.
    travelled: f32,
    flapped_at: u32,
    rng: Rng,
}

impl Flap {
    pub fn new(best: u32, rng: &mut Rng) -> Self {
        Flap { state: State::Ready, y: 60.0, vy: 0.0, pipes: Vec::new(), score: 0, best, clock: 0, dead_at: 0, travelled: 0.0, flapped_at: 0, rng: Rng::new(rng.next()) }
    }

    fn speed(&self) -> f32 { (72.0 + self.score as f32 * 1.5).min(112.0) }

    fn spawn(&mut self, x: f32) {
        let gap = self.rng.range(22.0 + GAP / 2.0, GROUND - 14.0 - GAP / 2.0);
        self.pipes.push(Pipe { x, gap, scored: false });
    }

    fn crash(&mut self, fx: &mut Fx) {
        self.state = State::Dead;
        self.dead_at = self.clock;
        self.best = self.best.max(self.score);
        fx.buzz(260, 90);
    }
}

impl Game for Flap {
    fn input(&mut self, input: Input, _fx: &mut Fx) {
        let Input::Tap(_) = input else { return };
        match self.state {
            State::Ready => {
                self.state = State::Flying;
                self.vy = FLAP;
                self.flapped_at = self.clock;
                self.spawn(W as f32 + 20.0);
            }
            State::Flying => { self.vy = FLAP; self.flapped_at = self.clock; }
            State::Dead if self.clock - self.dead_at >= SETTLE => {
                let best = self.best;
                *self = Flap::new(best, &mut self.rng);
            }
            State::Dead => {}
        }
    }

    fn step(&mut self, ms: u32, fx: &mut Fx) -> bool {
        self.clock += ms;
        let dt = ms as f32 / 1000.0;
        match self.state {
            State::Ready => {
                self.y = 60.0 + (self.clock as f32 / 260.0).sin() * 4.0;
                self.travelled += 30.0 * dt;
            }
            State::Flying => {
                self.vy = (self.vy + GRAVITY * dt).min(260.0);
                self.y += self.vy * dt;
                if self.y < R { self.y = R; self.vy = 0.0; }
                let speed = self.speed();
                self.travelled += speed * dt;
                for pipe in &mut self.pipes { pipe.x -= speed * dt; }
                self.pipes.retain(|p| p.x > -PIPE_W - 4.0);
                if self.pipes.last().is_none_or(|p| p.x < W as f32 - SPACING) { self.spawn(W as f32 + 4.0); }
                for pipe in &mut self.pipes {
                    if !pipe.scored && pipe.x + PIPE_W < BIRD_X - R {
                        pipe.scored = true;
                        self.score += 1;
                        fx.buzz(20, 35);
                    }
                }
                // A little forgiveness at the edges (the bird is round, the test is a box).
                let r = R - 1.5;
                let hit = self.pipes.iter().any(|p| BIRD_X + r > p.x && BIRD_X - r < p.x + PIPE_W
                    && (self.y - r < p.gap - GAP / 2.0 || self.y + r > p.gap + GAP / 2.0));
                if hit || self.y + R >= GROUND { self.crash(fx); }
            }
            State::Dead => {
                if self.y + R < GROUND {
                    self.vy = (self.vy + GRAVITY * dt).min(300.0);
                    self.y = (self.y + self.vy * dt).min(GROUND - R);
                } else {
                    // Still: only the banner's hint changes, once.
                    let (before, after) = (self.clock - ms - self.dead_at, self.clock - self.dead_at);
                    return before < SETTLE && after >= SETTLE;
                }
            }
        }
        true
    }

    fn draw(&self, c: &mut dyn Canvas) {
        c.fill(0, 0, W, H, BG);
        // Stars, drifting slowly.
        for i in 0..22u32 {
            let seed = i.wrapping_mul(2_654_435_761);
            let x = ((seed % 997) as f32 * 0.37 - self.travelled * 0.12).rem_euclid(W as f32) as i32;
            let y = 6 + (seed / 997 % 100) as i32;
            c.pixel(x, y, if i % 3 == 0 { DIM } else { LINE });
        }
        for pipe in &self.pipes {
            let (x, top, bottom) = (pipe.x as i32, (pipe.gap - GAP / 2.0) as i32, (pipe.gap + GAP / 2.0) as i32);
            c.fill(x, 0, PIPE_W as i32, top, GREEN);
            c.fill(x + 3, 0, 3, top - 6, LIME);
            c.fill(x - 2, top - 7, PIPE_W as i32 + 4, 7, GREEN);
            c.fill(x - 2, top - 7, PIPE_W as i32 + 4, 1, LIME);
            c.fill(x, bottom, PIPE_W as i32, GROUND as i32 - bottom, GREEN);
            c.fill(x + 3, bottom + 7, 3, GROUND as i32 - bottom - 7, LIME);
            c.fill(x - 2, bottom, PIPE_W as i32 + 4, 7, GREEN);
            c.fill(x - 2, bottom + 6, PIPE_W as i32 + 4, 1, LIME);
        }
        let ground = GROUND as i32;
        c.fill(0, ground, W, H - ground, LINE);
        c.fill(0, ground, W, 1, DIM);
        let shift = (self.travelled as i32).rem_euclid(12);
        for x in (0..W + 12).step_by(12) { c.fill(x - shift, ground + 4, 6, 2, CARD); }
        // The bird, its wing up just after a flap.
        let (bx, by) = (BIRD_X as i32, self.y as i32);
        c.disc(bx, by, R as i32, AMBER);
        let wing_up = self.state == State::Flying && self.clock - self.flapped_at < 140;
        c.fill(bx - 5, by + if wing_up { -3 } else { 0 }, 5, 3, ORANGE);
        c.fill(bx + 4, by, 4, 2, ORANGE);
        c.fill(bx + 1, by - 3, 2, 2, WHITE);
        c.pixel(bx + 2, by - 2, BG);
        match self.state {
            State::Ready => banner(c, "Flap", "Tap index to thumb to fly", "Hold middle finger to leave", AMBER),
            State::Flying => { c.text(&self.score.to_string(), W / 2, 30, Font::Huge, Align::Center, WHITE); }
            State::Dead => {
                let again = if self.clock - self.dead_at >= SETTLE { "Tap to fly again" } else { "" };
                banner(c, &format!("Score {}", self.score), &format!("Best {}", self.best), again, RED);
            }
        }
    }

    fn best(&self) -> u32 { self.best.max(self.score) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn falls_without_taps_and_flies_with_them() {
        let mut fx = Fx::new(3);
        let mut flap = Flap::new(0, &mut Rng::new(5));
        flap.input(Input::Tap(crate::Finger::Index), &mut fx);
        for _ in 0..120 { flap.step(33, &mut fx); }
        assert_eq!(flap.state, State::Dead, "no taps: it falls");
        assert!(fx.take().iter().any(|p| p.ms >= 200), "a crash buzzes");

        // Tapping whenever it sinks below the middle of the next gap keeps it flying a while.
        let mut flap = Flap::new(0, &mut Rng::new(9));
        flap.input(Input::Tap(crate::Finger::Index), &mut fx);
        for _ in 0..900 {
            let target = flap.pipes.iter().find(|p| p.x + PIPE_W > BIRD_X - R).map_or(70.0, |p| p.gap + 8.0);
            if flap.y > target && flap.vy > 0.0 { flap.input(Input::Tap(crate::Finger::Index), &mut fx); }
            flap.step(33, &mut fx);
            if flap.state == State::Dead { break; }
        }
        assert!(flap.score >= 5, "a steady player passes gaps (scored {})", flap.score);
    }
}
