//! Games for the Cardputer dongle, played with the band: a demo of what it senses. Each game
//! shows off one sense: a tap of index to thumb (Flap), thumb swipes (2048, Chomp), the pinch
//! dial (Safe, Pool), the band's buzzes felt and answered (Echo, Safe) and the wrist's tilt
//! (Slalom); Rocks uses them all at once: the wrist turns the ship, the pinch thrusts, the middle
//! finger fires. The Cardputer's keys stand in for the band, but every game plays from the band alone.
//!
//! The crate knows nothing of the chip: games take `Input`s, draw on a `Canvas` (the firmware's
//! frame, or the preview's image) and ask for buzzes as `Pulse`s. `Arcade` is the picker and the
//! game being played. The tests and `examples/preview.rs` run on a computer.

mod chomp;
mod echo;
mod flap;
mod pool;
mod rocks;
mod safe;
mod slalom;
mod tiles;

pub const W: i32 = 240;
pub const H: i32 = 135;

/// A palette index (the screen's pixels are 4 bits).
pub type Ink = u8;

/// The games' palette: the Cardputer's own colours first (as on its home screen), then more for
/// game pieces.
pub mod ink {
    use super::Ink;
    pub const BG: Ink = 0;
    pub const CARD: Ink = 1;
    pub const LINE: Ink = 2;
    pub const DIM: Ink = 3;
    pub const TEXT: Ink = 4;
    pub const WHITE: Ink = 5;
    pub const BLUE: Ink = 6;
    pub const GREEN: Ink = 7;
    pub const AMBER: Ink = 8;
    pub const RED: Ink = 9;
    pub const VIOLET: Ink = 10;
    pub const SKY: Ink = 11;
    pub const PINK: Ink = 12;
    pub const LIME: Ink = 13;
    pub const ORANGE: Ink = 14;
    pub const FELT: Ink = 15;
}

pub const PALETTE: [u32; 16] = [
    0x07080d, 0x141722, 0x262b3a, 0x7c8499, 0xe8eaf0, 0xffffff, 0x6094ff, 0x34d399,
    0xffb840, 0xff616b, 0xbf80ff, 0x4cc9f0, 0xff7ac6, 0xa6e05a, 0xff9a3c, 0x0c4a34,
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Finger { Index, Middle }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dir { Up, Down, Left, Right }

impl Dir {
    pub const ALL: [Dir; 4] = [Dir::Up, Dir::Left, Dir::Down, Dir::Right];
    pub fn dx(self) -> i32 { match self { Dir::Left => -1, Dir::Right => 1, _ => 0 } }
    pub fn dy(self) -> i32 { match self { Dir::Up => -1, Dir::Down => 1, _ => 0 } }
    pub fn opposite(self) -> Dir { match self { Dir::Up => Dir::Down, Dir::Down => Dir::Up, Dir::Left => Dir::Right, Dir::Right => Dir::Left } }
}

/// What the band (or a key standing in for it) did.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Input {
    /// A single tap of that finger to the thumb, at once (no wait for a double).
    Tap(Finger),
    /// A thumb swipe along the index finger.
    Swipe(Dir),
    /// The pinch dial: steps of 6° of wrist turn, clockwise positive.
    Dial(i32),
    /// The index pinch held (true) or let go.
    Pinch(bool),
    /// The middle finger held: back to the picker, or out of the games.
    Back,
}

/// One buzz of the band: `ms` long (20–2000), `strength` 1–100, starting `at_ms` from now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pulse { pub at_ms: u16, pub ms: u16, pub strength: u8 }

/// A small, fast random source (xorshift).
#[derive(Clone, Debug)]
pub struct Rng(u32);

impl Rng {
    pub fn new(seed: u32) -> Self { Rng(seed.max(1)) }
    pub fn next(&mut self) -> u32 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.0 = x;
        x
    }
    /// 0..n.
    pub fn below(&mut self, n: u32) -> u32 { if n == 0 { 0 } else { self.next() % n } }
    /// lo..hi.
    pub fn range(&mut self, lo: f32, hi: f32) -> f32 { lo + (hi - lo) * (self.next() % 10_000) as f32 / 10_000.0 }
}

/// What a game can ask of the world as it plays: buzzes, chance, and the wrist's tilt.
pub struct Fx {
    pulses: Vec<Pulse>,
    pub rng: Rng,
    /// The wrist's roll (degrees, rolling right positive; any zero), while the band reports it.
    pub tilt: Option<f32>,
}

impl Fx {
    pub fn new(seed: u32) -> Self { Fx { pulses: Vec::new(), rng: Rng::new(seed), tilt: None } }
    /// A buzz now.
    pub fn buzz(&mut self, ms: u16, strength: u8) { self.at(0, ms, strength); }
    /// A buzz `at_ms` from now.
    pub fn at(&mut self, at_ms: u16, ms: u16, strength: u8) {
        if self.pulses.len() >= 16 { return; }
        self.pulses.push(Pulse { at_ms, ms: ms.clamp(20, 2000), strength: strength.clamp(1, 100) });
    }
    pub fn take(&mut self) -> Vec<Pulse> { std::mem::take(&mut self.pulses) }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Font {
    /// Helvetica 8, regular and bold.
    Small,
    SmallBold,
    /// Helvetica 10.
    Body,
    BodyBold,
    /// Fira bold 14 and 20, for titles and scores.
    Title,
    Huge,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Align { Left, Center, Right }

/// Where games draw: the screen, 240×135, in palette inks. Drawing outside is clipped.
pub trait Canvas {
    fn fill(&mut self, x: i32, y: i32, w: i32, h: i32, ink: Ink);
    /// Text with its baseline at `y`; returns its width.
    fn text(&mut self, text: &str, x: i32, y: i32, font: Font, align: Align, ink: Ink) -> i32;
    fn text_width(&self, text: &str, font: Font) -> i32;
    /// Whether any of this rectangle can show (the firmware draws a band of rows at a time).
    fn visible(&self, _x: i32, _y: i32, _w: i32, _h: i32) -> bool { true }

    fn pixel(&mut self, x: i32, y: i32, ink: Ink) { self.fill(x, y, 1, 1, ink); }

    fn disc(&mut self, cx: i32, cy: i32, r: i32, ink: Ink) {
        if !self.visible(cx - r, cy - r, 2 * r + 1, 2 * r + 1) { return; }
        for dy in -r..=r {
            let half = (((r * r - dy * dy) as f32).sqrt() + 0.3) as i32;
            self.fill(cx - half, cy + dy, 2 * half + 1, 1, ink);
        }
    }

    /// A circle's outline.
    fn ring(&mut self, cx: i32, cy: i32, r: i32, ink: Ink) {
        if !self.visible(cx - r, cy - r, 2 * r + 1, 2 * r + 1) { return; }
        let (mut x, mut y, mut err) = (r, 0, 1 - r);
        while x >= y {
            for (px, py) in [(x, y), (y, x), (-y, x), (-x, y), (-x, -y), (-y, -x), (y, -x), (x, -y)] { self.pixel(cx + px, cy + py, ink); }
            y += 1;
            if err < 0 { err += 2 * y + 1; } else { x -= 1; err += 2 * (y - x) + 1; }
        }
    }

    /// A rectangle with corners of radius `r`.
    fn rounded(&mut self, x: i32, y: i32, w: i32, h: i32, r: i32, ink: Ink) {
        if !self.visible(x, y, w, h) { return; }
        let r = r.min(w / 2).min(h / 2);
        for row in 0..h {
            let dy = if row < r { r - row } else if row >= h - r { row - (h - r) + 1 } else { 0 };
            let inset = if dy == 0 { 0 } else { r - ((r * r - dy * dy) as f32).max(0.0).sqrt() as i32 };
            self.fill(x + inset, y + row, w - 2 * inset, 1, ink);
        }
    }

    fn line(&mut self, x0: i32, y0: i32, x1: i32, y1: i32, ink: Ink) {
        let (dx, dy) = ((x1 - x0).abs(), -(y1 - y0).abs());
        let (sx, sy) = (if x0 < x1 { 1 } else { -1 }, if y0 < y1 { 1 } else { -1 });
        let (mut x, mut y, mut err) = (x0, y0, dx + dy);
        loop {
            self.pixel(x, y, ink);
            if x == x1 && y == y1 { break; }
            let e2 = 2 * err;
            if e2 >= dy { err += dy; x += sx; }
            if e2 <= dx { err += dx; y += sy; }
        }
    }
}

/// A game: it takes input, moves on with time, and draws itself.
pub trait Game {
    fn input(&mut self, input: Input, fx: &mut Fx);
    /// `ms` passed; true when the picture changed.
    fn step(&mut self, ms: u32, fx: &mut Fx) -> bool;
    fn draw(&self, c: &mut dyn Canvas);
    /// The best score this session, kept by the arcade between plays.
    fn best(&self) -> u32;
    /// The band's motion is needed (the dial, or the tilt) all along, not only in a pinch.
    fn motion(&self) -> bool { false }
}

/// A game on the picker.
pub struct Info {
    pub name: &'static str,
    /// What to do, in a few words.
    pub how: &'static str,
    /// The band's sense it shows off.
    pub sense: &'static str,
    pub color: Ink,
    new: fn(u32, &mut Rng) -> Box<dyn Game>,
}

pub const GAMES: [Info; 8] = [
    Info { name: "Rocks", how: "Roll to turn, pinch to thrust", sense: "ROLL, PINCH AND TAP", color: ink::ORANGE, new: |best, rng| Box::new(rocks::Rocks::new(best, rng)) },
    Info { name: "Flap", how: "Tap to fly through the gaps", sense: "TAP", color: ink::AMBER, new: |best, rng| Box::new(flap::Flap::new(best, rng)) },
    Info { name: "2048", how: "Slide the tiles, merge to 2048", sense: "THUMB SWIPES", color: ink::VIOLET, new: |best, rng| Box::new(tiles::Tiles::new(best, rng)) },
    Info { name: "Chomp", how: "Eat every dot, dodge the ghosts", sense: "THUMB SWIPES", color: ink::AMBER, new: |best, rng| Box::new(chomp::Chomp::new(best, rng)) },
    Info { name: "Safe", how: "Feel for the click, crack it", sense: "PINCH AND TURN", color: ink::GREEN, new: |best, rng| Box::new(safe::Safe::new(best, rng)) },
    Info { name: "Pool", how: "Aim with the dial, tap to strike", sense: "PINCH AND TURN", color: ink::LIME, new: |best, rng| Box::new(pool::Pool::new(best, rng)) },
    Info { name: "Echo", how: "Feel the buzzes, tap them back", sense: "HAPTICS", color: ink::PINK, new: |best, rng| Box::new(echo::Echo::new(best, rng)) },
    Info { name: "Slalom", how: "Tilt your wrist through the gates", sense: "WRIST TILT", color: ink::SKY, new: |best, rng| Box::new(slalom::Slalom::new(best, rng)) },
];

/// The picker and the game being played.
pub struct Arcade {
    pick: usize,
    game: Option<Box<dyn Game>>,
    best: [u32; GAMES.len()],
    fx: Fx,
    /// The picker's slide after a move: -1..1, easing to 0.
    slide: f32,
    clock: u32,
    dirty: bool,
}

impl Arcade {
    pub fn new(seed: u32) -> Self {
        Arcade { pick: 0, game: None, best: [0; GAMES.len()], fx: Fx::new(seed), slide: 0.0, clock: 0, dirty: true }
    }

    /// The game being played, if one is.
    pub fn playing(&self) -> Option<&'static str> { self.game.as_ref().map(|_| GAMES[self.pick].name) }

    /// False: leave the games.
    pub fn input(&mut self, input: Input) -> bool {
        self.dirty = true;
        if let Some(game) = &mut self.game {
            if input == Input::Back {
                self.best[self.pick] = game.best();
                self.game = None;
                self.fx.buzz(30, 40);
                return true;
            }
            game.input(input, &mut self.fx);
            return true;
        }
        match input {
            Input::Back => return false,
            Input::Swipe(Dir::Left) | Input::Dial(-1) => self.move_pick(-1),
            Input::Swipe(Dir::Right) | Input::Dial(1) => self.move_pick(1),
            Input::Swipe(Dir::Up) => self.move_pick(-1),
            Input::Swipe(Dir::Down) => self.move_pick(1),
            Input::Dial(n) => self.move_pick(n.signum()),
            Input::Tap(Finger::Index) => {
                let info = &GAMES[self.pick];
                self.game = Some((info.new)(self.best[self.pick], &mut self.fx.rng));
                self.fx.buzz(60, 60);
            }
            _ => {}
        }
        true
    }

    fn move_pick(&mut self, by: i32) {
        self.pick = (self.pick as i32 + by).rem_euclid(GAMES.len() as i32) as usize;
        self.slide = by as f32;
        self.fx.buzz(20, 30);
    }

    /// `ms` passed; true when the screen needs drawing again.
    pub fn step(&mut self, ms: u32) -> bool {
        let ms = ms.min(60);
        self.clock = self.clock.wrapping_add(ms);
        let mut changed = std::mem::take(&mut self.dirty);
        match &mut self.game {
            Some(game) => changed |= game.step(ms, &mut self.fx),
            None => {
                if self.slide != 0.0 {
                    let decay = (ms as f32 / 140.0).min(1.0);
                    self.slide = if self.slide.abs() < 0.04 { 0.0 } else { self.slide * (1.0 - decay) };
                    changed = true;
                }
                // The card's art moves a little.
                changed |= self.clock / 120 != (self.clock - ms) / 120;
            }
        }
        changed
    }

    /// The wrist's roll, while fresh.
    pub fn set_tilt(&mut self, tilt: Option<f32>) { self.fx.tilt = tilt; }
    /// The band's motion is wanted all along (the picker turns with the dial too).
    pub fn motion(&self) -> bool { self.game.as_ref().is_none_or(|g| g.motion()) }
    /// Buzzes asked for since the last call.
    pub fn pulses(&mut self) -> Vec<Pulse> { self.fx.take() }

    pub fn draw(&self, c: &mut dyn Canvas) {
        match &self.game {
            Some(game) => game.draw(c),
            None => self.draw_picker(c),
        }
    }

    fn draw_picker(&self, c: &mut dyn Canvas) {
        use ink::*;
        c.fill(0, 0, W, H, BG);
        let info = &GAMES[self.pick];
        c.text("GAMES", 10, 12, Font::SmallBold, Align::Left, info.color);
        c.text("Hold middle finger to leave", W - 10, 12, Font::Small, Align::Right, DIM);
        // The neighbours peeking in at the sides.
        c.rounded(-20, 32, 44, 68, 9, CARD);
        c.rounded(W - 24, 32, 44, 68, 9, CARD);
        let offset = (self.slide * 36.0) as i32;
        let (x, y, w, h) = (38 + offset, 20, 164, 92);
        c.rounded(x, y, w, h, 12, CARD);
        c.rounded(x + 12, y, w - 24, 2, 1, info.color);
        let cx = x + w / 2;
        icon(c, self.pick, cx, y + 27, self.clock);
        c.text(info.name, cx, y + 61, Font::Title, Align::Center, WHITE);
        c.text(info.how, cx, y + 73, Font::Small, Align::Center, DIM);
        let chip = c.text_width(info.sense, Font::SmallBold) + 14;
        c.rounded(cx - chip / 2, y + 77, chip, 12, 6, info.color);
        c.text(info.sense, cx, y + 86, Font::SmallBold, Align::Center, BG);
        let best = self.best[self.pick];
        if best > 0 {
            c.text(&format!("Best {}", best_text(self.pick, best)), x + w - 8, y + 14, Font::Small, Align::Right, DIM);
        }
        // Where it is in the list.
        let n = GAMES.len() as i32;
        let left = W / 2 - (n - 1) * 4;
        for i in 0..n {
            let ink = if i as usize == self.pick { info.color } else { LINE };
            c.disc(left + i * 8, 119, if i as usize == self.pick { 2 } else { 1 }, ink);
        }
        c.text("Swipe or turn to choose, tap to play", W / 2, 132, Font::Small, Align::Center, DIM);
    }
}

/// A best score as each game counts it.
fn best_text(game: usize, best: u32) -> String {
    match GAMES[game].name {
        "Safe" => format!("{}.{} s", best / 1000, best % 1000 / 100),
        "Pool" => format!("{best} shots"),
        _ => best.to_string(),
    }
}

/// Each game's picture on its card, about 40×30 around (cx, cy).
fn icon(c: &mut dyn Canvas, game: usize, cx: i32, cy: i32, clock: u32) {
    use ink::*;
    let bob = ((clock as f32 / 300.0).sin() * 2.0) as i32;
    match GAMES[game].name {
        "Rocks" => {
            let rock = |c: &mut dyn Canvas, x: i32, y: i32, r: f32, spin: f32| {
                let shape = [1.0, 0.8, 1.05, 0.75, 1.0, 0.9, 1.1];
                let point = |i: usize| {
                    let a = spin + i as f32 * std::f32::consts::TAU / 7.0;
                    (x + (a.cos() * r * shape[i % 7]) as i32, y + (a.sin() * r * shape[i % 7]) as i32)
                };
                for i in 0..7 { let (p, q) = (point(i), point(i + 1)); c.line(p.0, p.1, q.0, q.1, TEXT); }
            };
            let spin = clock as f32 / 700.0;
            rock(c, cx + 16, cy - 8, 10.0, spin);
            rock(c, cx + 22, cy + 13, 5.0, -spin);
            // The ship, turning to and fro, firing.
            let a = (clock as f32 / 600.0).sin() * 0.5 + 0.9;
            let at = |px: f32, py: f32| (cx - 14 + (px * a.cos() - py * a.sin()) as i32, cy + 4 + (px * a.sin() + py * a.cos()) as i32);
            let pts = [at(0.0, -7.0), at(-5.0, 5.0), at(0.0, 2.5), at(5.0, 5.0)];
            for i in 0..4 { let (p, q) = (pts[i], pts[(i + 1) % 4]); c.line(p.0, p.1, q.0, q.1, SKY); }
            let tail = at(0.0, 9.0 + (clock / 80 % 2) as f32 * 2.0);
            for side in [at(-2.5, 4.0), at(2.5, 4.0)] { c.line(side.0, side.1, tail.0, tail.1, ORANGE); }
            let shot = ((clock % 600) as f32 / 600.0) * 18.0 + 8.0;
            let s = at(0.0, -shot);
            c.fill(s.0 - 1, s.1 - 1, 2, 2, AMBER);
        }
        "Flap" => {
            c.fill(cx + 8, cy - 18, 10, 12, GREEN);
            c.fill(cx + 6, cy - 8, 14, 3, LIME);
            c.fill(cx + 8, cy + 8, 10, 12, GREEN);
            c.fill(cx + 6, cy + 6, 14, 3, LIME);
            c.disc(cx - 10, cy + bob, 6, AMBER);
            c.fill(cx - 5, cy + bob - 1, 4, 3, ORANGE);
            c.fill(cx - 9, cy + bob - 3, 2, 2, BG);
        }
        "2048" => {
            for (i, (ink, label)) in [(SKY, "2"), (BLUE, "4"), (VIOLET, "8"), (PINK, "16")].into_iter().enumerate() {
                let (x, y) = (cx - 21 + (i as i32 % 2) * 22, cy - 19 + (i as i32 / 2) * 20);
                c.rounded(x, y, 20, 18, 3, ink);
                c.text(label, x + 10, y + 13, Font::SmallBold, Align::Center, BG);
            }
        }
        "Chomp" => {
            let open = (clock / 150) % 2 == 0;
            chomp::draw_pac(c, cx - 12, cy, 8, Dir::Right, if open { 0.7 } else { 0.15 }, AMBER);
            for i in 0..3 { c.fill(cx + 2 + i * 7, cy - 1, 2, 2, TEXT); }
            chomp::draw_ghost(c, cx + 22, cy, RED, Some(Dir::Left));
        }
        "Safe" => {
            c.disc(cx, cy, 17, LINE);
            c.disc(cx, cy, 13, BG);
            c.disc(cx, cy, 5, LINE);
            let a = clock as f32 / 900.0;
            for i in 0..12 {
                let t = a + i as f32 * std::f32::consts::TAU / 12.0;
                c.pixel(cx + (t.cos() * 15.0) as i32, cy + (t.sin() * 15.0) as i32, TEXT);
            }
            c.fill(cx - 1, cy - 21, 3, 4, AMBER);
        }
        "Pool" => {
            c.rounded(cx - 26, cy - 16, 52, 32, 5, FELT);
            c.disc(cx - 12, cy + 2, 4, WHITE);
            c.disc(cx + 10, cy - 3, 4, AMBER);
            c.disc(cx + 16, cy + 5, 4, RED);
            c.line(cx - 34, cy + 10, cx - 17, cy + 4, ORANGE);
            c.disc(cx - 26, cy - 16, 3, BG);
            c.disc(cx + 26, cy + 16, 3, BG);
        }
        "Echo" => {
            let lit = (clock / 400) % 3;
            c.disc(cx - 13, cy, 10, if lit == 0 { SKY } else { LINE });
            c.disc(cx + 13, cy, 10, if lit == 1 { PINK } else { LINE });
            c.disc(cx - 13, cy, 2, BG);
            c.disc(cx + 11, cy, 2, BG);
            c.disc(cx + 16, cy, 2, BG);
        }
        _ => {
            let sway = ((clock as f32 / 500.0).sin() * 8.0) as i32;
            for (x, y, ink) in [(-18, -12, RED), (-2, -12, RED), (4, 8, BLUE), (20, 8, BLUE)] {
                c.fill(cx + x, cy + y, 1, 10, DIM);
                c.fill(cx + x + 1, cy + y, 5, 4, ink);
            }
            c.disc(cx + sway, cy - 1, 3, WHITE);
            c.line(cx + sway - 4, cy + 4, cx + sway + 4, cy + 2, SKY);
        }
    }
}

/// A panel in the middle with a title and up to two lines under it.
pub(crate) fn banner(c: &mut dyn Canvas, title: &str, line1: &str, line2: &str, accent: Ink) {
    use ink::*;
    let lines = [line1, line2].iter().filter(|l| !l.is_empty()).count() as i32;
    let width = [c.text_width(title, Font::Title), c.text_width(line1, Font::Small), c.text_width(line2, Font::Small)]
        .into_iter().max().unwrap_or(0).max(110) + 28;
    let h = 34 + lines * 12;
    let (x, y) = (W / 2 - width / 2, H / 2 - h / 2);
    c.rounded(x - 1, y - 1, width + 2, h + 2, 11, accent);
    c.rounded(x, y, width, h, 10, CARD);
    c.text(title, W / 2, y + 24, Font::Title, Align::Center, WHITE);
    if !line1.is_empty() { c.text(line1, W / 2, y + 38, Font::Small, Align::Center, TEXT); }
    if !line2.is_empty() { c.text(line2, W / 2, y + 50, Font::Small, Align::Center, DIM); }
}

#[cfg(test)]
pub(crate) mod test_canvas {
    use super::*;

    /// A canvas that keeps pixels, with text as boxes (enough for tests).
    pub struct Pixels { pub ink: Vec<Ink> }

    impl Pixels {
        pub fn new() -> Self { Pixels { ink: vec![0; (W * H) as usize] } }
    }

    impl Canvas for Pixels {
        fn fill(&mut self, x: i32, y: i32, w: i32, h: i32, ink: Ink) {
            for row in y.max(0)..(y + h).min(H) {
                for col in x.max(0)..(x + w).min(W) { self.ink[(row * W + col) as usize] = ink; }
            }
        }
        fn text(&mut self, text: &str, x: i32, _y: i32, _font: Font, _align: Align, _ink: Ink) -> i32 { let _ = x; text.len() as i32 * 6 }
        fn text_width(&self, text: &str, _font: Font) -> i32 { text.len() as i32 * 6 }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_game_starts_plays_and_draws() {
        let mut arcade = Arcade::new(7);
        for i in 0..GAMES.len() {
            assert!(arcade.input(Input::Tap(Finger::Index)), "{} starts", GAMES[i].name);
            assert_eq!(arcade.playing(), Some(GAMES[i].name));
            arcade.set_tilt(Some(0.0));
            for step in 0..600 {
                let input = match step % 9 {
                    0 => Input::Tap(Finger::Index), 1 => Input::Swipe(Dir::Left), 2 => Input::Dial(1), 3 => Input::Pinch(true),
                    4 => Input::Pinch(false), 5 => Input::Swipe(Dir::Up), 6 => Input::Tap(Finger::Middle), 7 => Input::Swipe(Dir::Right), _ => Input::Dial(-1),
                };
                arcade.input(input);
                arcade.set_tilt(Some((step as f32 / 20.0).sin() * 30.0));
                arcade.step(33);
                let mut canvas = test_canvas::Pixels::new();
                if step % 50 == 0 { arcade.draw(&mut canvas); }
                for pulse in arcade.pulses() { assert!((20..=2000).contains(&pulse.ms) && (1..=100).contains(&pulse.strength)); }
            }
            assert!(arcade.input(Input::Back), "back to the picker");
            assert_eq!(arcade.playing(), None);
            arcade.input(Input::Swipe(Dir::Right));
        }
        assert_eq!(arcade.pick, 0, "round the list");
        assert!(!arcade.input(Input::Back), "the picker's back leaves");
    }

    #[test]
    fn the_picker_turns_both_ways() {
        let mut arcade = Arcade::new(1);
        arcade.input(Input::Dial(-1));
        assert_eq!(arcade.pick, GAMES.len() - 1);
        arcade.input(Input::Swipe(Dir::Right));
        assert_eq!(arcade.pick, 0);
    }
}
