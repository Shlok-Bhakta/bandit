//! Chomp: a maze game after the arcade's, steered with thumb swipes. A swipe is kept until the
//! maze lets it turn, so it can come a little early (the band's swipe arrives as the thumb ends
//! it). Four ghosts: one chases, one heads where you're going, one flanks, one keeps its distance.

use crate::{banner, ink::*, Align, Canvas, Dir, Font, Fx, Game, Input, Rng, W};

const COLS: i32 = 29;
const ROWS: i32 = 15;
const TILE: i32 = 8;
const OX: i32 = 4;
const OY: i32 = 15;

/// `#` wall, `.` dot, `o` power dot, `-` the ghosts' door, `G` their house, `T` the tunnel
/// (it wraps), `P` where you start.
const MAZE: [&str; ROWS as usize] = [
    "#############################",
    "#o.....#.............#.....o#",
    "#.###..#.####.#.####.#..###.#",
    "#.............#.............#",
    "#.###.#.#####.#.#####.#.###.#",
    "#.....#...............#.....#",
    "###.#.####.###-###.####.#.###",
    "T...#......#GGGGG#......#...T",
    "###.#.####.#######.####.#.###",
    "#.....#...............#.....#",
    "#.###.#.#####.#.#####.#.###.#",
    "#...#.........P.........#...#",
    "###.#.#.#####.#.#####.#.#.###",
    "#o....#.......#.......#....o#",
    "#############################",
];

const DOOR_OUT: (i32, i32) = (14, 5);
const HOUSE: (i32, i32) = (14, 7);

fn cell(x: i32, y: i32) -> u8 {
    if !(0..ROWS).contains(&y) { return b'#'; }
    MAZE[y as usize].as_bytes()[x.rem_euclid(COLS) as usize]
}

fn wrap(x: i32, y: i32) -> (i32, i32) { (x.rem_euclid(COLS), y) }

fn open_for_pac(x: i32, y: i32) -> bool { !matches!(cell(x, y), b'#' | b'-' | b'G') }

/// Something moving tile to tile: at `tile`, `prog` of the way to the next one along `dir`.
#[derive(Clone, Copy, Debug)]
struct Mover { tile: (i32, i32), dir: Dir, prog: f32 }

impl Mover {
    fn next(&self) -> (i32, i32) { wrap(self.tile.0 + self.dir.dx(), self.tile.1 + self.dir.dy()) }
    /// Its centre on the screen.
    fn at(&self) -> (i32, i32) {
        let (x, y) = (self.tile.0 as f32 + self.dir.dx() as f32 * self.prog, self.tile.1 as f32 + self.dir.dy() as f32 * self.prog);
        // Halfway through the tunnel it shows at the other side.
        let x = if x > COLS as f32 - 0.5 { x - COLS as f32 } else if x < -0.5 { x + COLS as f32 } else { x };
        (OX + (x * TILE as f32) as i32 + TILE / 2, OY + (y * TILE as f32) as i32 + TILE / 2)
    }
    fn reverse(&mut self) {
        if self.prog > 0.0 { self.tile = self.next(); self.prog = 1.0 - self.prog; }
        self.dir = self.dir.opposite();
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Ghostly { House, Leaving, Out, Eaten }

struct Ghost {
    m: Mover,
    ink: u8,
    corner: (i32, i32),
    mode: Ghostly,
    scared: bool,
    /// When it leaves the house (ms into the life).
    release: u32,
    eaten_at: u32,
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum State { Ready, Playing, Dying(u32), Cleared(u32), Over }

pub struct Chomp {
    state: State,
    pac: Mover,
    moving: bool,
    want: Dir,
    ghosts: Vec<Ghost>,
    dots: Vec<u8>,
    dots_left: u32,
    score: u32,
    best: u32,
    lives: u8,
    level: u32,
    /// ms into this life (the ghosts' scatter and chase run on it).
    life: u32,
    clock: u32,
    fright: u32,
    chain: u32,
    rng: Rng,
}

impl Chomp {
    pub fn new(best: u32, rng: &mut Rng) -> Self {
        let mut game = Chomp {
            state: State::Ready, pac: Mover { tile: (14, 11), dir: Dir::Left, prog: 0.0 }, moving: false, want: Dir::Left,
            ghosts: Vec::new(), dots: Vec::new(), dots_left: 0, score: 0, best, lives: 3, level: 1, life: 0, clock: 0, fright: 0, chain: 0,
            rng: Rng::new(rng.next()),
        };
        game.fill_dots();
        game.place();
        game
    }

    fn fill_dots(&mut self) {
        self.dots = MAZE.iter().flat_map(|row| row.bytes().map(|b| match b { b'.' => 1, b'o' => 2, _ => 0 })).collect();
        self.dots_left = self.dots.iter().filter(|&&d| d > 0).count() as u32;
    }

    /// Everyone to their places, for a new life or level.
    fn place(&mut self) {
        self.pac = Mover { tile: (14, 11), dir: Dir::Left, prog: 0.0 };
        self.moving = false;
        self.want = Dir::Left;
        let ghost = |tile, dir, ink, corner, mode, release| Ghost { m: Mover { tile, dir, prog: 0.0 }, ink, corner, mode, scared: false, release, eaten_at: 0 };
        self.ghosts = vec![
            ghost(DOOR_OUT, Dir::Left, RED, (27, -1), Ghostly::Out, 0),
            ghost(HOUSE, Dir::Up, PINK, (1, -1), Ghostly::House, 1000),
            ghost((12, 7), Dir::Right, SKY, (28, 15), Ghostly::House, 4000),
            ghost((16, 7), Dir::Left, ORANGE, (0, 15), Ghostly::House, 7000),
        ];
        self.life = 0;
        self.fright = 0;
    }

    fn pace(&self) -> f32 { (1.0 + 0.06 * (self.level - 1) as f32).min(1.3) }

    fn scatter(&self) -> bool { self.life < 5000 || (25_000..30_000).contains(&self.life) }

    fn ghost_open(g: &Ghost, x: i32, y: i32) -> bool {
        match cell(x, y) {
            b'#' => false,
            b'-' | b'G' => matches!(g.mode, Ghostly::Leaving | Ghostly::Eaten | Ghostly::House),
            _ => true,
        }
    }

    fn eat(&mut self, fx: &mut Fx) {
        let (x, y) = self.pac.tile;
        let i = (y * COLS + x) as usize;
        match self.dots.get(i).copied() {
            Some(1) => { self.dots[i] = 0; self.dots_left -= 1; self.score += 10; }
            Some(2) => {
                self.dots[i] = 0;
                self.dots_left -= 1;
                self.score += 50;
                self.fright = (6000u32).saturating_sub((self.level - 1) * 700).max(2000);
                self.chain = 0;
                for g in &mut self.ghosts {
                    if g.mode == Ghostly::Out { g.scared = true; g.m.reverse(); }
                }
                fx.buzz(40, 60);
                fx.at(100, 40, 60);
            }
            _ => {}
        }
    }

    fn move_pac(&mut self, tiles: f32, fx: &mut Fx) {
        if self.moving && self.want == self.pac.dir.opposite() { self.pac.reverse(); }
        let mut left = tiles;
        for _ in 0..4 {
            if !self.moving {
                let (x, y) = self.pac.tile;
                if open_for_pac(x + self.want.dx(), y + self.want.dy()) { self.pac.dir = self.want; self.moving = true; } else { return; }
            }
            let remaining = 1.0 - self.pac.prog;
            if left < remaining { self.pac.prog += left; return; }
            left -= remaining;
            self.pac.tile = self.pac.next();
            self.pac.prog = 0.0;
            self.eat(fx);
            let (x, y) = self.pac.tile;
            if open_for_pac(x + self.want.dx(), y + self.want.dy()) {
                self.pac.dir = self.want;
            } else if !open_for_pac(x + self.pac.dir.dx(), y + self.pac.dir.dy()) {
                self.moving = false;
                return;
            }
        }
    }

    fn target(&self, i: usize) -> (i32, i32) {
        let g = &self.ghosts[i];
        match g.mode {
            Ghostly::Leaving => return DOOR_OUT,
            Ghostly::Eaten => return HOUSE,
            _ => {}
        }
        if self.scatter() { return g.corner; }
        let (px, py) = self.pac.tile;
        let (dx, dy) = (self.pac.dir.dx(), self.pac.dir.dy());
        match i {
            0 => (px, py),
            1 => (px + 4 * dx, py + 4 * dy),
            2 => {
                let (bx, by) = self.ghosts[0].m.tile;
                (2 * (px + 2 * dx) - bx, 2 * (py + 2 * dy) - by)
            }
            _ => {
                let (gx, gy) = g.m.tile;
                if (gx - px).pow(2) + (gy - py).pow(2) > 64 { (px, py) } else { g.corner }
            }
        }
    }

    fn move_ghost(&mut self, i: usize, ms: u32) {
        let pace = self.pace();
        let speed = {
            let g = &self.ghosts[i];
            match g.mode {
                Ghostly::House => 0.0,
                Ghostly::Leaving => 4.0,
                Ghostly::Eaten => 12.0,
                Ghostly::Out if g.scared => 3.6,
                Ghostly::Out if cell(g.m.tile.0, g.m.tile.1) == b'T' => 3.5,
                Ghostly::Out => 6.0 * pace,
            }
        };
        let mut left = speed * ms as f32 / 1000.0;
        for _ in 0..4 {
            if left <= 0.0 { return; }
            let remaining = 1.0 - self.ghosts[i].m.prog;
            if left < remaining { self.ghosts[i].m.prog += left; return; }
            left -= remaining;
            let target = self.target(i);
            let scared = self.ghosts[i].scared;
            let choice = self.rng.next();
            let g = &mut self.ghosts[i];
            g.m.tile = g.m.next();
            g.m.prog = 0.0;
            if g.mode == Ghostly::Leaving && g.m.tile == DOOR_OUT { g.mode = Ghostly::Out; }
            if g.mode == Ghostly::Eaten && g.m.tile == HOUSE { g.mode = Ghostly::Leaving; }
            let (x, y) = g.m.tile;
            let options: Vec<Dir> = Dir::ALL.iter().copied()
                .filter(|&d| d != g.m.dir.opposite() && Self::ghost_open(g, x + d.dx(), y + d.dy())).collect();
            g.m.dir = if options.is_empty() {
                g.m.dir.opposite()
            } else if scared && g.mode == Ghostly::Out {
                options[choice as usize % options.len()]
            } else {
                *options.iter().min_by_key(|d| (x + d.dx() - target.0).pow(2) + (y + d.dy() - target.1).pow(2)).unwrap()
            };
        }
    }

    fn die(&mut self, fx: &mut Fx) {
        self.state = State::Dying(self.clock);
        fx.buzz(120, 85);
        fx.at(220, 500, 60);
    }
}

impl Game for Chomp {
    fn input(&mut self, input: Input, _fx: &mut Fx) {
        match (self.state, input) {
            (State::Ready, Input::Tap(_)) => self.state = State::Playing,
            (State::Ready, Input::Swipe(d)) => { self.want = d; self.state = State::Playing; }
            (State::Playing, Input::Swipe(d)) => self.want = d,
            (State::Over, Input::Tap(_)) => {
                let best = self.best;
                *self = Chomp::new(best, &mut self.rng);
            }
            _ => {}
        }
    }

    fn step(&mut self, ms: u32, fx: &mut Fx) -> bool {
        self.clock += ms;
        match self.state {
            State::Ready | State::Over => return (self.clock / 250) != ((self.clock - ms) / 250),
            State::Dying(at) => {
                if self.clock - at >= 1500 {
                    self.lives -= 1;
                    if self.lives == 0 {
                        self.state = State::Over;
                        self.best = self.best.max(self.score);
                    } else {
                        self.place();
                        self.state = State::Playing;
                    }
                }
                return true;
            }
            State::Cleared(at) => {
                if self.clock - at >= 1600 {
                    self.level += 1;
                    self.fill_dots();
                    self.place();
                    self.state = State::Playing;
                }
                return true;
            }
            State::Playing => {}
        }
        let before = self.scatter();
        self.life += ms;
        if before != self.scatter() {
            for g in &mut self.ghosts { if g.mode == Ghostly::Out && !g.scared { g.m.reverse(); } }
        }
        if self.fright > 0 {
            self.fright = self.fright.saturating_sub(ms);
            if self.fright == 0 { for g in &mut self.ghosts { g.scared = false; } }
        }
        let life = self.life;
        for g in &mut self.ghosts {
            if g.mode == Ghostly::House && life >= g.release {
                g.mode = Ghostly::Leaving;
                // Out of its side of the house: along the row to the door's column, then up.
                g.m.dir = if g.m.tile.0 < HOUSE.0 { Dir::Right } else if g.m.tile.0 > HOUSE.0 { Dir::Left } else { Dir::Up };
            }
            // Lost on its way home: home now.
            if g.mode == Ghostly::Eaten && self.clock - g.eaten_at > 8000 { g.m = Mover { tile: HOUSE, dir: Dir::Up, prog: 0.0 }; g.mode = Ghostly::Leaving; }
        }
        self.move_pac(6.4 * self.pace() * ms as f32 / 1000.0, fx);
        for i in 0..self.ghosts.len() { self.move_ghost(i, ms); }
        let (px, py) = self.pac.at();
        for i in 0..self.ghosts.len() {
            let (gx, gy) = self.ghosts[i].m.at();
            if (gx - px).pow(2) + (gy - py).pow(2) >= 36 { continue; }
            let g = &mut self.ghosts[i];
            match g.mode {
                Ghostly::Out if g.scared => {
                    g.mode = Ghostly::Eaten;
                    g.scared = false;
                    g.eaten_at = self.clock;
                    self.score += 200 << self.chain.min(3);
                    self.chain += 1;
                    fx.buzz(90, 90);
                }
                Ghostly::Out => { self.die(fx); return true; }
                _ => {}
            }
        }
        if self.dots_left == 0 {
            self.state = State::Cleared(self.clock);
            for i in 0..3 { fx.at(i * 150, 60, 80); }
        }
        self.best = self.best.max(self.score);
        true
    }

    fn draw(&self, c: &mut dyn Canvas) {
        c.fill(0, 0, W, crate::H, BG);
        let flash = matches!(self.state, State::Cleared(at) if (self.clock - at) / 200 % 2 == 1);
        let edge = if flash { WHITE } else { BLUE };
        for y in 0..ROWS {
            let (sy, open) = (OY + y * TILE, |x: i32, y: i32| cell(x, y) != b'#' && (0..COLS).contains(&x));
            if !c.visible(0, sy, W, TILE) { continue; }
            for x in 0..COLS {
                let sx = OX + x * TILE;
                match cell(x, y) {
                    b'#' => {
                        c.fill(sx, sy, TILE, TILE, CARD);
                        if open(x, y - 1) { c.fill(sx, sy, TILE, 1, edge); }
                        if open(x, y + 1) { c.fill(sx, sy + TILE - 1, TILE, 1, edge); }
                        if open(x - 1, y) { c.fill(sx, sy, 1, TILE, edge); }
                        if open(x + 1, y) { c.fill(sx + TILE - 1, sy, 1, TILE, edge); }
                    }
                    b'-' => c.fill(sx, sy + 3, TILE, 2, PINK),
                    _ => match self.dots[(y * COLS + x) as usize] {
                        1 => c.fill(sx + 3, sy + 3, 2, 2, TEXT),
                        2 if (self.clock / 250) % 2 == 0 || self.state != State::Playing => c.disc(sx + 4, sy + 4, 2, AMBER),
                        _ => {}
                    },
                }
            }
        }
        let (px, py) = self.pac.at();
        match self.state {
            State::Dying(at) => {
                let t = (self.clock - at) as f32 / 1200.0;
                let r = (4.0 * (1.0 - t)).max(0.0) as i32;
                if r > 0 { draw_pac(c, px, py, r, Dir::Up, 0.3 + t * 3.0, AMBER); }
            }
            _ => {
                let mouth = if self.moving { ((self.clock as f32 / 55.0).sin().abs()) * 0.9 } else { 0.5 };
                draw_pac(c, px, py, 4, self.pac.dir, mouth, AMBER);
            }
        }
        if !matches!(self.state, State::Dying(_) | State::Cleared(_)) {
            for g in &self.ghosts {
                let (gx, gy) = g.m.at();
                let ink = if g.mode == Ghostly::Eaten { BG }
                    else if g.scared { if self.fright < 2000 && (self.clock / 180) % 2 == 0 { WHITE } else { BLUE } }
                    else { g.ink };
                draw_ghost(c, gx, gy, ink, (!g.scared).then_some(g.m.dir));
            }
        }
        // The heads-up line.
        c.text("SCORE", 4, 11, Font::SmallBold, Align::Left, DIM);
        c.text(&self.score.to_string(), 42, 11, Font::SmallBold, Align::Left, TEXT);
        c.text(&format!("LEVEL {}", self.level), W / 2, 11, Font::SmallBold, Align::Center, DIM);
        for i in 0..self.lives.saturating_sub(u8::from(matches!(self.state, State::Playing | State::Ready))) {
            draw_pac(c, W - 10 - i as i32 * 11, 7, 3, Dir::Left, 0.6, AMBER);
        }
        match self.state {
            State::Ready => banner(c, "Chomp", "Swipe your thumb to steer", "Swipe to start", AMBER),
            State::Over => banner(c, "Game over", &format!("Score {}, best {}", self.score, self.best), "Tap to play again", RED),
            _ => {}
        }
    }

    fn best(&self) -> u32 { self.best.max(self.score) }
}

/// A round eater facing `dir`, its mouth `mouth` open (0 shut, 1 a quarter, more for its end).
pub(crate) fn draw_pac(c: &mut dyn Canvas, cx: i32, cy: i32, r: i32, dir: Dir, mouth: f32, ink: u8) {
    if !c.visible(cx - r, cy - r, 2 * r + 1, 2 * r + 1) { return; }
    for dy in -r..=r {
        for dx in -r..=r {
            if dx * dx + dy * dy > r * r + r { continue; }
            let along = (dx * dir.dx() + dy * dir.dy()) as f32;
            let across = (dx * dir.dy() - dy * dir.dx()).abs() as f32;
            if along > 0.0 && across <= along * mouth { continue; }
            if mouth > 2.0 && along > -(mouth - 2.0) * r as f32 { continue; }
            c.pixel(cx + dx, cy + dy, ink);
        }
    }
}

/// A ghost 9 wide, its eyes looking along `eyes` (None: frightened, small eyes). BG: only eyes.
pub(crate) fn draw_ghost(c: &mut dyn Canvas, cx: i32, cy: i32, ink: u8, eyes: Option<Dir>) {
    if !c.visible(cx - 5, cy - 5, 11, 11) { return; }
    if ink != BG {
        c.disc(cx, cy - 1, 4, ink);
        c.fill(cx - 4, cy - 1, 9, 5, ink);
        for i in 0..3 { c.pixel(cx - 3 + i * 3, cy + 4, BG); }
    }
    match eyes {
        Some(dir) => {
            for ex in [cx - 3, cx + 1] {
                c.fill(ex, cy - 3, 3, 3, WHITE);
                c.pixel(ex + 1 + dir.dx(), cy - 2 + dir.dy(), BLUE);
            }
        }
        None => {
            c.fill(cx - 2, cy - 2, 1, 2, AMBER);
            c.fill(cx + 2, cy - 2, 1, 2, AMBER);
            for i in 0..4 { c.pixel(cx - 3 + i * 2, cy + 2 - i % 2, AMBER); }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_maze_is_whole() {
        for (y, row) in MAZE.iter().enumerate() {
            assert_eq!(row.len(), COLS as usize, "row {y}");
            let mirrored: String = row.chars().rev().collect();
            assert_eq!(row.replace('P', "."), mirrored.replace('P', "."), "row {y} is its own mirror");
        }
        // Every dot can be reached from the start.
        let mut seen = vec![false; (COLS * ROWS) as usize];
        let mut queue = vec![(14, 11)];
        while let Some((x, y)) = queue.pop() {
            let i = (y * COLS + x) as usize;
            if seen[i] || !open_for_pac(x, y) { continue; }
            seen[i] = true;
            for d in Dir::ALL { let (nx, ny) = wrap(x + d.dx(), y + d.dy()); if (0..ROWS).contains(&ny) { queue.push((nx, ny)); } }
        }
        for y in 0..ROWS {
            for x in 0..COLS {
                if matches!(cell(x, y), b'.' | b'o') { assert!(seen[(y * COLS + x) as usize], "dot at {x},{y} reachable"); }
            }
        }
    }

    #[test]
    fn ghosts_leave_the_house_and_come_out() {
        let mut fx = Fx::new(2);
        let mut game = Chomp::new(0, &mut Rng::new(4));
        game.input(Input::Swipe(Dir::Left), &mut fx);
        for _ in 0..300 {
            game.step(33, &mut fx);
            if game.state != State::Playing { break; }
        }
        assert!(game.ghosts.iter().filter(|g| g.mode == Ghostly::Out).count() >= 3 || game.state != State::Playing,
                "ghosts out: {:?}", game.ghosts.iter().map(|g| g.mode).collect::<Vec<_>>());
    }

    #[test]
    fn eats_dots_along_its_way_and_turns_when_it_can() {
        let mut fx = Fx::new(2);
        let mut game = Chomp::new(0, &mut Rng::new(4));
        game.ghosts.clear();
        game.input(Input::Swipe(Dir::Left), &mut fx);
        let left = game.dots_left;
        for _ in 0..20 { game.step(33, &mut fx); }
        assert!(game.dots_left < left, "dots eaten");
        // Asked early, the turn up waits for the corridor at column 13.
        game.input(Input::Swipe(Dir::Up), &mut fx);
        for _ in 0..30 { game.step(33, &mut fx); }
        assert_eq!(game.pac.dir, Dir::Up, "turned up");
    }

    #[test]
    fn plays_on_for_a_long_time() {
        let mut fx = Fx::new(5);
        let mut game = Chomp::new(0, &mut Rng::new(6));
        let mut rng = Rng::new(11);
        game.input(Input::Tap(crate::Finger::Index), &mut fx);
        for step in 0..20_000 {
            if step % 15 == 0 { game.input(Input::Swipe(Dir::ALL[rng.below(4) as usize]), &mut fx); }
            if game.state == State::Over { game.input(Input::Tap(crate::Finger::Index), &mut fx); }
            game.step(33, &mut fx);
            fx.take();
        }
    }
}
