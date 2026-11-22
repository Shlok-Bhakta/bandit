//! Echo: a memory game you feel. The band plays a sequence, one buzz for the index finger and two
//! quick ones for the middle; tap it back with the same fingers. It grows by one each round.
//! Swipe up for eyes shut: the screen stops showing the sequence, only the band plays it.

use crate::{banner, ink::*, Align, Canvas, Dir, Finger, Font, Fx, Game, Input, Rng, H, W};

/// Between the sequence's buzzes (ms).
const BEAT: u32 = 750;
const LIT: u32 = 320;

#[derive(Clone, Copy, PartialEq, Debug)]
enum State {
    Ready,
    /// Playing the sequence: the next one at this time.
    Playing { next: usize, at: u32 },
    /// Your turn: how many tapped back right.
    Answering(usize),
    /// A round done: the next starts then.
    Done(u32),
    Wrong(u32),
}

pub struct Echo {
    sequence: Vec<Finger>,
    state: State,
    /// The pad lit and until when.
    lit: Option<(Finger, u32)>,
    blind: bool,
    clock: u32,
    best: u32,
    rng: Rng,
}

impl Echo {
    pub fn new(best: u32, rng: &mut Rng) -> Self {
        Echo { sequence: Vec::new(), state: State::Ready, lit: None, blind: false, clock: 0, best, rng: Rng::new(rng.next()) }
    }

    fn grow(&mut self) {
        self.sequence.push(if self.rng.below(2) == 0 { Finger::Index } else { Finger::Middle });
        self.state = State::Playing { next: 0, at: self.clock + 500 };
    }

    fn buzz(fx: &mut Fx, finger: Finger) {
        match finger {
            Finger::Index => fx.buzz(90, 75),
            Finger::Middle => { fx.buzz(45, 75); fx.at(130, 45, 75); }
        }
    }

    fn round(&self) -> usize { self.sequence.len() }
}

impl Game for Echo {
    fn input(&mut self, input: Input, fx: &mut Fx) {
        match (self.state, input) {
            (_, Input::Swipe(Dir::Up | Dir::Down)) => self.blind = !self.blind,
            (State::Ready, Input::Tap(_)) => self.grow(),
            (State::Wrong(at), Input::Tap(_)) if self.clock - at > 900 => {
                self.sequence.clear();
                self.grow();
            }
            (State::Answering(done), Input::Tap(finger)) => {
                self.lit = Some((finger, self.clock + 200));
                if self.sequence[done] == finger {
                    if done + 1 == self.sequence.len() {
                        self.best = self.best.max(self.round() as u32);
                        self.state = State::Done(self.clock + 900);
                        fx.at(150, 25, 40);
                        fx.at(260, 25, 40);
                    } else {
                        self.state = State::Answering(done + 1);
                    }
                } else {
                    self.state = State::Wrong(self.clock);
                    fx.buzz(500, 90);
                }
            }
            _ => {}
        }
    }

    fn step(&mut self, ms: u32, fx: &mut Fx) -> bool {
        self.clock += ms;
        let mut changed = false;
        if self.lit.is_some_and(|(_, until)| self.clock >= until) { self.lit = None; changed = true; }
        match self.state {
            State::Playing { next, at } if self.clock >= at => {
                let finger = self.sequence[next];
                Self::buzz(fx, finger);
                if !self.blind { self.lit = Some((finger, self.clock + LIT)); }
                self.state = if next + 1 < self.sequence.len() { State::Playing { next: next + 1, at: at + BEAT } } else { State::Answering(0) };
                changed = true;
            }
            State::Done(at) if self.clock >= at => { self.grow(); changed = true; }
            State::Wrong(at) => changed |= (self.clock - ms).saturating_sub(at) <= 900 && self.clock - at > 900,
            _ => {}
        }
        changed
    }

    fn draw(&self, c: &mut dyn Canvas) {
        c.fill(0, 0, W, H, BG);
        c.text("Echo", 10, 18, Font::Title, Align::Left, WHITE);
        c.text(&format!("Round {}", self.round().max(1)), W - 10, 16, Font::BodyBold, Align::Right, TEXT);
        if self.best > 0 { c.text(&format!("best {}", self.best), W - 10, 28, Font::Small, Align::Right, DIM); }
        for (finger, cx, ink, name, dots) in [(Finger::Index, 70, SKY, "Index", 1), (Finger::Middle, 170, PINK, "Middle", 2)] {
            let lit = self.lit.is_some_and(|(f, _)| f == finger);
            c.disc(cx, 68, 31, if lit { ink } else { LINE });
            c.disc(cx, 68, 28, if lit { ink } else { CARD });
            for i in 0..dots {
                let x = cx + if dots == 1 { 0 } else { -6 + i * 12 };
                c.disc(x, 68, 4, if lit { BG } else { ink });
            }
            c.text(name, cx, 113, Font::BodyBold, Align::Center, if lit { ink } else { TEXT });
        }
        let (hint, ink) = match self.state {
            State::Playing { .. } => ("Feel it...", DIM),
            State::Answering(_) => ("Your turn: tap it back", TEXT),
            State::Done(_) => ("Yes!", GREEN),
            _ => ("", DIM),
        };
        c.text(hint, W / 2, 130, Font::Small, Align::Center, ink);
        if self.blind { c.text("Eyes shut", 10, 30, Font::SmallBold, Align::Left, AMBER); }
        match self.state {
            State::Ready => banner(c, "Echo", "One buzz: index. Two: middle.", "Tap to start, swipe up for eyes shut", PINK),
            State::Wrong(at) => banner(c, "Not quite", &format!("You echoed {} in a row", self.round().saturating_sub(1)),
                                       if self.clock - at > 900 { "Tap to try again" } else { "" }, RED),
            _ => {}
        }
    }

    fn best(&self) -> u32 { self.best }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plays_the_sequence_and_takes_it_back() {
        let mut fx = Fx::new(1);
        let mut echo = Echo::new(0, &mut Rng::new(5));
        echo.input(Input::Tap(Finger::Index), &mut fx);
        for round in 1..=5 {
            while !matches!(echo.state, State::Answering(_)) { echo.step(50, &mut fx); }
            let felt = fx.take();
            let expected: usize = echo.sequence.iter().map(|f| if *f == Finger::Index { 1 } else { 2 }).sum();
            assert!(felt.len() >= expected, "round {round}: every buzz played");
            for finger in echo.sequence.clone() { echo.input(Input::Tap(finger), &mut fx); }
            assert!(matches!(echo.state, State::Done(_)), "round {round} echoed");
            while matches!(echo.state, State::Done(_)) { echo.step(50, &mut fx); }
            fx.take();
        }
        assert_eq!(echo.best, 5);
        while !matches!(echo.state, State::Answering(_)) { echo.step(50, &mut fx); }
        let wrong = if echo.sequence[0] == Finger::Index { Finger::Middle } else { Finger::Index };
        echo.input(Input::Tap(wrong), &mut fx);
        assert!(matches!(echo.state, State::Wrong(_)));
    }
}
