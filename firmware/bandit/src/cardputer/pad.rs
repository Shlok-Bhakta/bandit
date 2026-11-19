//! Swipe typing's keyboard on the screen: while a swipe profile is active on a computer and the
//! wrist's motion streams, a QWERTY keyboard and a dot the wrist moves over it like a mouse, held
//! at its edges (which is all the recentring it needs: no calibration). The middle finger's press
//! is the pen going down where the dot is, and its trail is drawn as the wrist moves; on release
//! the word is decoded (controller.rs) in the keyboard's own frame, and the guesses show under it.
//!
//! The controller's side (`moved`, `pen`, `guesses`) is a few atomics and a lock only it takes in
//! the hot path; the screen's (`Pad`) reads them each round and redraws only what changed (the
//! dot, the trail's new segment, the key under the dot) in small windows of the screen.
//!
//! Eyes-free, the hand's keyboard is wherever it imagines it, a few degrees across: the dot is
//! still held at the edges, but the trace (`moved` with the pen down) is the pen's own way from
//! where it went down, unclamped, so a small stroke near an edge keeps its shape.
//!
//! The swipe lab (the Cardputer's W, `lab_*`) collects labelled swipes: it prompts a word, the
//! keyboard hidden, and the controller logs the prompt as `SWIPE label:` beside the trace.

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::Mutex;

use log::info;

use u8g2_fonts::fonts;
use u8g2_fonts::types::HorizontalAlignment;

use super::{fit, text_width, Frame, Ui, View, ACCENT, BAND, BG, CARD, DIM, HEIGHT, LIGHT, MID, SHADOW, TEXT, WHITE, WIDTH};

// ---- the controller's side ----

/// Degrees of wrist turn per key width, which is 24 px on the screen (6.9 px a degree): the ten
/// keys span 35° of turn and the three rows 10.5° of tilt, an easy range either side of where the
/// wrist rests, with keys wide enough that the hand's tremor (under a degree) stays on one.
pub const KEY_DEGREES: f64 = 3.5;
/// Pen up, a turn slower than this (°/s) leaves the dot where it is: the wrist at rest, and what's
/// left of the gyro's drift. Pen down every sample counts: the decoder wants the whole stroke.
const HOVER_DEADZONE: f64 = 2.0;
/// No motion for this long (s): the next sample puts the dot back in the keyboard's middle (on G).
const RECENTRE: f64 = 2.0;
const MIDDLE: [f64; 2] = [4.5, 0.0];
/// The keyboard shows while motion came this recently (s).
const FRESH: f64 = 1.5;

/// There's a screen to show the keyboard on (`start`): the dot is held at its edges and words are
/// decoded where they ran. Without one (headless) the trace is free and only its shape counts.
static SCREEN: AtomicBool = AtomicBool::new(false);
/// The dot for the screen: x (9 bits) and y (7) in 1/32 key from the keyboard's top left, the pen
/// (bit 16) and which stroke (bits 17–24, counting pen downs).
static DOT: AtomicU32 = AtomicU32::new(0);
/// When motion last came (ms of uptime, 0 never).
static SEEN: AtomicU32 = AtomicU32::new(0);
/// The last word's guesses and the one typed; empty while a word is drawn.
static GUESSES: Mutex<(Vec<&'static str>, usize)> = Mutex::new((Vec::new(), 0));
/// When the dot last moved, where it is (key widths, `swipe::key_centre`'s frame, held at the
/// keyboard's edges on a screen) and where the pen is (the same, never held: the trace). The
/// controller's alone.
static HOVER: Mutex<(f64, [f64; 2], [f64; 2])> = Mutex::new((f64::NEG_INFINITY, MIDDLE, MIDDLE));

const FIX: f64 = 32.0;
const PEN: u32 = 1 << 16;

pub(super) fn has_screen() { SCREEN.store(true, Ordering::Relaxed); }

/// Whether the keyboard is on a screen (the decoder uses where the trace ran).
pub fn on_screen() -> bool { SCREEN.load(Ordering::Relaxed) }

/// A gyro sample (°/s, the air mouse's frame: x right, y up) over `dt` s, `pen` down or not:
/// moves the dot, and returns where the pen is now (key widths): with the pen down, its way from
/// where it went down, unclamped (the trace); up, the dot.
pub fn moved(rate: [f64; 2], dt: f64, pen: bool) -> [f32; 2] {
    let now = crate::control::uptime();
    let mut hover = HOVER.lock().unwrap();
    let (last, at, free) = &mut *hover;
    if now - *last > RECENTRE { *at = MIDDLE; }
    *last = now;
    if pen || rate[0].hypot(rate[1]) >= HOVER_DEADZONE {
        for (a, r) in [&mut *at, &mut *free].into_iter().flat_map(|p| p.iter_mut().zip(rate)) {
            *a += r * dt / KEY_DEGREES;
        }
    }
    if on_screen() {
        let [lo, hi] = swipe::KEYBOARD;
        at[0] = at[0].clamp(f64::from(lo[0]), f64::from(hi[0]));
        at[1] = at[1].clamp(f64::from(lo[1]), f64::from(hi[1]));
    }
    // Pen up, the pen is the dot (so a stroke starts where the dot is).
    if !pen { *free = *at; }
    let pen_at = [free[0] as f32, free[1] as f32];
    let x = ((at[0] + 0.5) * FIX).round().clamp(0.0, 10.0 * FIX) as u32;
    let y = ((1.5 - at[1]) * FIX).round().clamp(0.0, 3.0 * FIX) as u32;
    let old = DOT.load(Ordering::Relaxed);
    DOT.store(old & !0xffff | x | y << 9, Ordering::Relaxed);
    SEEN.store((now * 1e3) as u32 | 1, Ordering::Relaxed);
    pen_at
}

/// The pen down (the middle finger pressed: a new stroke, the old guesses gone) or up.
pub fn pen(down: bool) {
    let old = DOT.load(Ordering::Relaxed);
    let new = if down { old & 0xffff | PEN | ((old >> 17).wrapping_add(1) & 0xff) << 17 } else { old & !PEN };
    if down { GUESSES.lock().unwrap().0.clear(); }
    DOT.store(new, Ordering::Relaxed);
}

/// The guesses for the word just swiped, and which of them is typed.
pub fn guesses(words: &[&'static str], chosen: usize) { *GUESSES.lock().unwrap() = (words.to_vec(), chosen); }

// ---- the swipe lab ----

/// Words the swipe lab prompts, common ones of every length (two-letter ones are the hardest),
/// all in swipe's lexicon; taken in a fixed shuffle (`LAB_STEP`), round and round.
pub const LAB_WORDS: [&str; 122] = [
    "the", "and", "you", "that", "was", "for", "are", "with", "his", "they", "this", "have", "from", "one", "had",
    "word", "but", "not", "what", "all", "were", "when", "your", "can", "said", "there", "use", "each", "which",
    "she", "how", "their", "will", "other", "about", "out", "many", "then", "them", "these", "some", "her",
    "would", "make", "like", "him", "into", "time", "has", "look", "two", "more", "write", "see", "number", "way",
    "could", "people", "than", "first", "water", "been", "call", "who", "now", "find", "long", "down", "day",
    "did", "get", "come", "made", "may", "part", "hello", "thanks", "keyboard", "typing", "great", "today",
    "please", "maybe", "right", "think", "going", "know", "good", "just", "we", "to", "of", "in", "is", "it",
    "on", "or", "be", "at", "as", "if", "my", "no", "up", "go", "so", "me", "an", "do", "between", "something",
    "important", "question", "computer", "together", "morning", "because", "little", "should", "through",
    "before", "family",
];
/// Coprime with the list's length: consecutive prompts land far apart in it.
const LAB_STEP: usize = 47;

/// The swipe lab, while it runs: prompts so far, how the swiped ones went (top-1, top-5), and
/// the last (its prompt, the decoder's best, where the prompt ranked).
#[derive(Clone, Default, PartialEq)]
pub(super) struct Lab {
    pub prompted: usize,
    pub swiped: u32,
    pub top1: u32,
    pub top5: u32,
    pub last: Option<(&'static str, Option<&'static str>, Option<usize>)>,
}

impl Lab {
    pub fn prompt(&self) -> &'static str { LAB_WORDS[self.prompted * LAB_STEP % LAB_WORDS.len()] }
}

static LAB: Mutex<Option<Lab>> = Mutex::new(None);

/// The lab starts (from a random place in the list, so sessions differ) or stops.
pub(super) fn lab_start() {
    let start = (crate::control::uptime() * 1e3) as usize % LAB_WORDS.len();
    *LAB.lock().unwrap() = Some(Lab { prompted: start, ..Lab::default() });
    info!("SWIPE LAB: on (prompts a word, the keyboard hidden; swipe it eyes-free)");
}

pub(super) fn lab_stop() {
    if let Some(lab) = LAB.lock().unwrap().take() {
        info!("SWIPE LAB: off after {} swiped: {} first, {} in the top 5", lab.swiped, lab.top1, lab.top5);
    }
}

/// The next prompt, the last one unswiped.
pub(super) fn lab_skip() {
    if let Some(lab) = LAB.lock().unwrap().as_mut() {
        info!("SWIPE LAB: skipped {}", lab.prompt());
        lab.prompted += 1;
    }
}

/// The lab's state, for the screen.
pub(super) fn lab() -> Option<Lab> { LAB.lock().unwrap().clone() }

/// The word the lab wants swiped now, if it runs (the controller logs it as the trace's label).
pub fn lab_prompt() -> Option<&'static str> { LAB.lock().unwrap().as_ref().map(Lab::prompt) }

/// The decoder's guesses for the lab's prompt `label`: scored, and the next prompt comes. Returns
/// where the label ranked (0 best), or None if it wasn't guessed at all.
pub fn lab_result(label: &'static str, guesses: &[&'static str]) -> Option<usize> {
    let rank = guesses.iter().position(|g| *g == label);
    let mut lab = LAB.lock().unwrap();
    let Some(lab) = lab.as_mut().filter(|lab| lab.prompt() == label) else { return rank };
    lab.swiped += 1;
    if rank == Some(0) { lab.top1 += 1; }
    if rank.is_some_and(|r| r < 5) { lab.top5 += 1; }
    lab.last = Some((label, guesses.first().copied(), rank));
    lab.prompted += 1;
    rank
}

/// Whether the keyboard shows: motion came lately.
fn fresh() -> bool {
    let seen = SEEN.load(Ordering::Relaxed);
    seen != 0 && crate::control::uptime() * 1e3 - f64::from(seen) < FRESH * 1e3
}

/// The keyboard's guesses while it shows, for the screen's `View`.
pub(super) fn shown() -> Option<(Vec<&'static str>, usize)> { fresh().then(|| GUESSES.lock().unwrap().clone()) }

// ---- the screen's side ----

/// A key's pitch (px) and the keyboard's top row; the guesses' strip below it.
const KEY: i32 = 24;
const TOP: i32 = 28;
const STRIP: i32 = 108;
const ROWS: [&[u8]; 3] = [b"qwertyuiop", b"asdfghjkl", b"zxcvbnm"];
/// Each row's left edge (px): swipe's half and one and a half keys.
const OFFSET: [i32; 3] = [0, KEY / 2, 3 * KEY / 2];
/// The dot's radius, and how far its window reaches past it.
const DOT_R: i32 = 4;
/// The most trail kept (px points, one per pixel or more moved).
const TRAIL: usize = 1000;

/// A rectangle of the screen: x, y, width, height.
type Rect = (i32, i32, i32, i32);

/// The keyboard as drawn, so only what changes is redrawn.
#[derive(Default)]
pub(super) struct Pad {
    /// `DOT` as last read, and the dot as drawn (px).
    raw: u32,
    dot: Option<(i32, i32)>,
    /// The stroke's trail as drawn (px).
    trail: Vec<(u8, u8)>,
    /// The key under the dot, as drawn.
    key: Option<u8>,
    /// What needs redrawing.
    dirty: Vec<Rect>,
}

impl Pad {
    /// Whether the dot moved, or the pen, since this was last asked: wakes the screen.
    pub(super) fn stirred(&mut self) -> bool {
        let raw = DOT.load(Ordering::Relaxed);
        let stirred = raw != self.raw && fresh();
        if stirred { self.dirty_from(raw); }
        stirred
    }

    /// Off the screen: drawn from scratch when it's back.
    pub(super) fn forget(&mut self) {
        self.dot = None;
        self.key = None;
        self.dirty.clear();
    }

    /// Takes the controller's dot: the trail grows, and what changed is marked dirty.
    fn dirty_from(&mut self, raw: u32) {
        let old = std::mem::replace(&mut self.raw, raw);
        let dot = ((raw & 0x1ff) as i32 * 3 / 4, TOP + ((raw >> 9) & 0x7f) as i32 * 3 / 4);
        let dot = (dot.0.clamp(DOT_R, WIDTH as i32 - 1 - DOT_R), dot.1);
        if raw >> 17 != old >> 17 {
            // A new stroke: the old trail goes (the whole keyboard is redrawn).
            self.trail.clear();
            self.dirty.push((0, TOP - DOT_R - 1, WIDTH as i32, 3 * KEY + 2 * DOT_R + 2));
        }
        if raw & PEN != 0 {
            let at = (dot.0 as u8, dot.1 as u8);
            if let Some(&(x, y)) = self.trail.last() {
                if (x, y) != at && self.trail.len() < TRAIL {
                    self.dirty.push(span((i32::from(x), i32::from(y)), dot, 2));
                    self.trail.push(at);
                }
            } else {
                self.trail.push(at);
            }
        }
        if let Some(drawn) = self.dot.replace(dot) {
            if drawn != dot || (old ^ raw) & PEN != 0 { self.dirty.push(span(drawn, dot, DOT_R + 1)); }
        } else {
            self.dirty.push(span(dot, dot, DOT_R + 1));
        }
        let key = key_at(dot);
        if key != self.key {
            for k in [self.key, key].into_iter().flatten() { self.dirty.push(key_rect(k)); }
            self.key = key;
        }
    }
}

/// The rectangle around two points, `pad` px past them.
fn span(a: (i32, i32), b: (i32, i32), pad: i32) -> Rect {
    let (x, y) = (a.0.min(b.0) - pad, a.1.min(b.1) - pad);
    (x, y, (a.0 - b.0).abs() + 2 * pad + 1, (a.1 - b.1).abs() + 2 * pad + 1)
}

/// The key under a point (px), by letter (the keyboard's bottom edge is still its bottom row).
fn key_at((x, y): (i32, i32)) -> Option<u8> {
    let row = (y.min(TOP + 3 * KEY - 1) - TOP).div_euclid(KEY);
    let keys = ROWS.get(usize::try_from(row).ok()?)?;
    let column = (x - OFFSET[row as usize]).div_euclid(KEY);
    keys.get(usize::try_from(column).ok()?).copied()
}

fn key_rect(letter: u8) -> Rect {
    for (row, keys) in ROWS.iter().enumerate() {
        if let Some(column) = keys.iter().position(|&k| k == letter) {
            return (OFFSET[row] + column as i32 * KEY, TOP + row as i32 * KEY, KEY, KEY);
        }
    }
    (0, 0, 0, 0)
}

impl Frame {
    /// A line two pixels wide (Bresenham's, with a 2×2 pen).
    fn line(&mut self, from: (i32, i32), to: (i32, i32), ink: super::Ink) {
        let (dx, dy) = ((to.0 - from.0).abs(), -(to.1 - from.1).abs());
        let (sx, sy) = ((to.0 - from.0).signum(), (to.1 - from.1).signum());
        let (mut x, mut y, mut error) = (from.0, from.1, dx + dy);
        loop {
            self.fill(x, y, 2, 2, ink);
            if (x, y) == to { break; }
            let twice = 2 * error;
            if twice >= dy { error += dy; x += sx; }
            if twice <= dx { error += dx; y += sy; }
        }
    }
}

impl Ui<'_> {
    /// Takes the controller's dot (`Pad::stirred` may have already), and redraws what changed
    /// unless the whole screen is about to be (`full`).
    pub(super) fn pad_step(&mut self, view: &View, full: bool) -> anyhow::Result<()> {
        let raw = DOT.load(Ordering::Relaxed);
        if raw != self.pad.raw || self.pad.dot.is_none() { self.pad.dirty_from(raw); }
        let mut dirty = std::mem::take(&mut self.pad.dirty);
        if !full {
            for &rect in &dirty { self.pad_window(view, rect)?; }
        }
        dirty.clear();
        self.pad.dirty = dirty;
        Ok(())
    }

    /// Redraws one rectangle of the keyboard: clipped to the screen, widened to whole pixel pairs,
    /// and sent a frame's worth of rows at a time.
    fn pad_window(&mut self, view: &View, (x, y, w, h): Rect) -> anyhow::Result<()> {
        let (left, right) = (x.max(0) & !1, ((x + w).min(WIDTH as i32) + 1) & !1);
        let (top, bottom) = (y.max(TOP - DOT_R - 1), (y + h).min(HEIGHT as i32));
        let width = right.min(WIDTH as i32) - left;
        if width <= 0 || bottom <= top { return Ok(()); }
        let per = (WIDTH * BAND) as i32 / width;
        self.display.begin_window(left as u16, top as u16, width as u16, (bottom - top) as u16)?;
        let mut row = top;
        while row < bottom {
            let rows = per.min(bottom - row);
            self.frame.window(left, row, width, rows);
            self.frame.clear(BG);
            self.draw_pad(view);
            self.display.send(&self.frame)?;
            row += rows;
        }
        Ok(())
    }

    /// The keyboard (`draw`, and each window of it): keys, the trail, the dot, the guesses.
    pub(super) fn draw_pad(&mut self, view: &View) {
        let (f, pad) = (&mut self.frame, &self.pad);
        for (row, keys) in ROWS.iter().enumerate() {
            for (column, &letter) in keys.iter().enumerate() {
                let (x, y) = (OFFSET[row] + column as i32 * KEY, TOP + row as i32 * KEY);
                if !f.visible(x, y, KEY, KEY) { continue; }
                let lit = pad.key == Some(letter);
                f.rounded(x + 1, y + 1, KEY - 2, KEY - 2, 4, if lit { MID } else { CARD });
                let label = [letter.to_ascii_uppercase()];
                let label = std::str::from_utf8(&label).unwrap_or("?");
                f.text::<fonts::u8g2_font_helvB10_tr>(label, x + KEY / 2, y + 17, HorizontalAlignment::Center, if lit { WHITE } else { TEXT });
            }
        }
        let point = |&(x, y): &(u8, u8)| (i32::from(x), i32::from(y));
        if let [only] = pad.trail.as_slice() { f.fill(point(only).0, point(only).1, 2, 2, ACCENT); }
        for pair in pad.trail.windows(2) {
            let (a, b) = (point(&pair[0]), point(&pair[1]));
            let (x, y, w, h) = span(a, b, 2);
            if f.visible(x, y, w, h) { f.line(a, b, ACCENT); }
        }
        if let Some((x, y)) = pad.dot.filter(|&(x, y)| f.visible(x - DOT_R, y - DOT_R, 2 * DOT_R + 1, 2 * DOT_R + 1)) {
            if pad.raw & PEN != 0 {
                f.disc(x, y, DOT_R, WHITE);
            } else {
                f.disc(x, y, DOT_R, LIGHT);
                f.disc(x, y, DOT_R - 2, SHADOW);
            }
        }
        if !f.visible(0, STRIP, WIDTH as i32, HEIGHT as i32 - STRIP) { return; }
        let baseline = STRIP + 18;
        match view.pad.as_ref() {
            Some((words, chosen)) if !words.is_empty() => {
                let mut x = 10;
                for (i, word) in words.iter().enumerate() {
                    if i == *chosen {
                        let word = fit::<fonts::u8g2_font_helvB10_tr>(word, WIDTH as i32 - 20);
                        let width = text_width::<fonts::u8g2_font_helvB10_tr>(&word);
                        f.rounded(x - 6, STRIP + 4, width + 12, 20, 6, ACCENT);
                        f.text::<fonts::u8g2_font_helvB10_tr>(&word, x, baseline, HorizontalAlignment::Left, WHITE);
                        x += width + 16;
                    } else {
                        let width = text_width::<fonts::u8g2_font_helvR10_tr>(word);
                        if x + width > WIDTH as i32 - 6 { continue; }
                        f.text::<fonts::u8g2_font_helvR10_tr>(word, x, baseline, HorizontalAlignment::Left, TEXT);
                        x += width + 14;
                    }
                }
            }
            _ => {
                let hint = "pinch the middle finger and swipe a word";
                f.text::<fonts::u8g2_font_helvR08_tr>(hint, WIDTH as i32 / 2, baseline - 2, HorizontalAlignment::Center, DIM);
            }
        }
    }
}
