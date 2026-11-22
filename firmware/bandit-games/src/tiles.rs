//! 2048: thumb swipes slide the tiles; equal ones merge. The band ticks for a merge, harder for
//! bigger ones.

use crate::{banner, ink::*, Align, Canvas, Dir, Finger, Font, Fx, Game, Input, Rng, H, W};

const TILE: i32 = 27;
const GAP: i32 = 3;
const LEFT: i32 = 10;
const TOP: i32 = 6;
/// How long a merged or new tile stands out (ms).
const POP: u16 = 130;

pub struct Tiles {
    /// Exponents: 1 is a 2, 0 empty.
    grid: [[u8; 4]; 4],
    pop: [[u16; 4]; 4],
    score: u32,
    best: u32,
    over: bool,
    /// 2048 was reached (said once; play goes on).
    won: Option<u32>,
    clock: u32,
    rng: Rng,
}

impl Tiles {
    pub fn new(best: u32, rng: &mut Rng) -> Self {
        let mut tiles = Tiles { grid: [[0; 4]; 4], pop: [[0; 4]; 4], score: 0, best, over: false, won: None, clock: 0, rng: Rng::new(rng.next()) };
        tiles.spawn();
        tiles.spawn();
        tiles
    }

    fn spawn(&mut self) {
        let empty: Vec<(usize, usize)> = (0..16).map(|i| (i / 4, i % 4)).filter(|&(r, c)| self.grid[r][c] == 0).collect();
        if empty.is_empty() { return; }
        let (r, c) = empty[self.rng.below(empty.len() as u32) as usize];
        self.grid[r][c] = if self.rng.below(10) == 0 { 2 } else { 1 };
        self.pop[r][c] = POP;
    }

    /// Slides every line toward `dir`: whether anything moved, the biggest merge's exponent and the points.
    fn slide(&mut self, dir: Dir) -> (bool, u8, u32) {
        let mut moved = false;
        let mut biggest = 0;
        let mut points = 0;
        for line in 0..4 {
            // The line's cells from the edge it slides to.
            let cells: [(usize, usize); 4] = std::array::from_fn(|i| match dir {
                Dir::Left => (line, i), Dir::Right => (line, 3 - i), Dir::Up => (i, line), Dir::Down => (3 - i, line),
            });
            let values: Vec<u8> = cells.iter().map(|&(r, c)| self.grid[r][c]).filter(|&v| v > 0).collect();
            let mut out: Vec<(u8, bool)> = Vec::with_capacity(4);
            let mut i = 0;
            while i < values.len() {
                if i + 1 < values.len() && values[i] == values[i + 1] {
                    let v = values[i] + 1;
                    out.push((v, true));
                    biggest = biggest.max(v);
                    points += 1u32 << v;
                    i += 2;
                } else {
                    out.push((values[i], false));
                    i += 1;
                }
            }
            for (k, &(r, c)) in cells.iter().enumerate() {
                let (v, merged) = out.get(k).copied().unwrap_or((0, false));
                if self.grid[r][c] != v { moved = true; }
                self.grid[r][c] = v;
                if merged { self.pop[r][c] = POP; }
            }
        }
        (moved, biggest, points)
    }

    fn stuck(&self) -> bool {
        for r in 0..4 {
            for c in 0..4 {
                let v = self.grid[r][c];
                if v == 0 || (c < 3 && self.grid[r][c + 1] == v) || (r < 3 && self.grid[r + 1][c] == v) { return false; }
            }
        }
        true
    }
}

impl Game for Tiles {
    fn input(&mut self, input: Input, fx: &mut Fx) {
        match input {
            Input::Tap(Finger::Index) if self.over => {
                let best = self.best;
                *self = Tiles::new(best, &mut self.rng);
            }
            Input::Swipe(dir) if !self.over => {
                let (moved, biggest, points) = self.slide(dir);
                if !moved { return; }
                self.score += points;
                self.best = self.best.max(self.score);
                if biggest > 0 { fx.buzz(20 + u16::from(biggest) * 4, (25 + biggest * 6).min(95)); }
                if biggest >= 11 && self.won.is_none() {
                    self.won = Some(self.clock);
                    for i in 0..3 { fx.at(i * 160, 70, 90); }
                }
                self.spawn();
                if self.stuck() {
                    self.over = true;
                    fx.at(150, 400, 80);
                }
            }
            _ => {}
        }
    }

    fn step(&mut self, ms: u32, _fx: &mut Fx) -> bool {
        self.clock += ms;
        let mut changed = false;
        for cell in self.pop.iter_mut().flatten() {
            if *cell > 0 { *cell = cell.saturating_sub(ms as u16); changed = true; }
        }
        // The "2048!" note goes after a while.
        changed | self.won.is_some_and(|at| (self.clock - ms).saturating_sub(at) < 2500 && self.clock - at >= 2500)
    }

    fn draw(&self, c: &mut dyn Canvas) {
        c.fill(0, 0, W, H, BG);
        let size = 4 * TILE + 5 * GAP;
        c.rounded(LEFT, TOP, size, size, 7, CARD);
        for r in 0..4 {
            for col in 0..4 {
                let (x, y) = (LEFT + GAP + col as i32 * (TILE + GAP), TOP + GAP + r as i32 * (TILE + GAP));
                let v = self.grid[r][col];
                if v == 0 { c.rounded(x, y, TILE, TILE, 4, LINE); continue; }
                let grow = if self.pop[r][col] > 0 { 2 } else { 0 };
                c.rounded(x - grow, y - grow, TILE + 2 * grow, TILE + 2 * grow, 4, tile_ink(v));
                let label = (1u32 << v).to_string();
                let font = if label.len() <= 2 { Font::Title } else if label.len() == 3 { Font::BodyBold } else { Font::SmallBold };
                let baseline = match font { Font::Title => y + 20, Font::BodyBold => y + 18, _ => y + 17 };
                c.text(&label, x + TILE / 2, baseline, font, Align::Center, BG);
            }
        }
        let px = LEFT + size + 14;
        c.text("2048", px, 24, Font::Title, Align::Left, WHITE);
        c.text("SCORE", px, 44, Font::SmallBold, Align::Left, DIM);
        c.text(&self.score.to_string(), px, 62, Font::Title, Align::Left, TEXT);
        c.text("BEST", px, 80, Font::SmallBold, Align::Left, DIM);
        c.text(&self.best.to_string(), px, 94, Font::BodyBold, Align::Left, TEXT);
        c.text("Swipe your thumb", px, 114, Font::Small, Align::Left, DIM);
        c.text("along your index", px, 125, Font::Small, Align::Left, DIM);
        if self.over {
            banner(c, "No moves left", &format!("Score {}", self.score), "Tap to play again", VIOLET);
        } else if self.won.is_some_and(|at| self.clock - at < 2500) {
            banner(c, "2048!", "Keep going if you like", "", AMBER);
        }
    }

    fn best(&self) -> u32 { self.best.max(self.score) }
}

fn tile_ink(exponent: u8) -> u8 {
    [SKY, BLUE, VIOLET, PINK, RED, ORANGE, AMBER, LIME, GREEN, TEXT, WHITE][(exponent as usize - 1).min(10)]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tiles(grid: [[u8; 4]; 4]) -> Tiles {
        let mut t = Tiles::new(0, &mut Rng::new(1));
        t.grid = grid;
        t
    }

    #[test]
    fn merges_once_per_pair_toward_the_swipe() {
        let mut t = tiles([[1, 1, 1, 1], [2, 0, 2, 0], [0, 0, 0, 3], [1, 2, 3, 4]]);
        let (moved, biggest, points) = t.slide(Dir::Left);
        assert!(moved);
        assert_eq!(t.grid, [[2, 2, 0, 0], [3, 0, 0, 0], [3, 0, 0, 0], [1, 2, 3, 4]]);
        assert_eq!((biggest, points), (3, 4 + 4 + 8));
        let (moved, ..) = t.slide(Dir::Left);
        assert!(moved, "the two 4s merge next");
        assert_eq!(t.grid[0], [3, 0, 0, 0]);
        let mut t = tiles([[1, 0, 0, 0], [1, 0, 0, 0], [0, 0, 0, 0], [0, 0, 0, 0]]);
        t.slide(Dir::Down);
        assert_eq!(t.grid[3][0], 2);
    }

    #[test]
    fn stuck_when_nothing_moves() {
        let t = tiles([[1, 2, 1, 2], [2, 1, 2, 1], [1, 2, 1, 2], [2, 1, 2, 1]]);
        assert!(t.stuck());
        let t = tiles([[1, 1, 3, 4], [2, 3, 4, 5], [3, 4, 5, 6], [4, 5, 6, 7]]);
        assert!(!t.stuck());
    }
}
