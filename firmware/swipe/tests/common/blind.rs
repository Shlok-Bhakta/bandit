//! Eyes-free ("blind") swipes: the benchmark's noise model (examples/eval.rs, BENCH.md). The hand
//! imagines a keyboard it can't see, small (a few degrees of wrist turn a key), at its own aspect
//! and turn, and the band's gyro adds tremor, noise and drift on top.

use super::{lerp, Rng};
use swipe::ideal_path;

/// Degrees of wrist turn per key width of the dongle's trace (bandit's `pad::KEY_DEGREES`): the
/// firmware hands the decoder the wrist's turn over this, whatever keyboard the hand imagines.
pub const KEY_DEGREES: f32 = 3.5;

/// How an eyes-free swipe goes wrong, as ranges a trace's or a hand's values are drawn from.
/// Angles in degrees of wrist turn, lengths in the imagined keyboard's key widths.
#[derive(Clone, Copy, Debug)]
pub struct Blind {
    pub name: &'static str,
    /// The whole imagined keyboard (ten keys) spans this much wrist turn: small movements.
    pub span: [f32; 2],
    /// Its rows' pitch against its keys' (1 is square keys), and its turn (either way).
    pub aspect: [f32; 2],
    pub turn: f32,
    /// Word to word the hand's keyboard wanders about its own: σ of ln(scale) and ln(aspect), and of the turn (°).
    pub wander: [f32; 3],
    /// σ of each key's miss, per axis (a range: some hands aim better).
    pub aim: [f32; 2],
    /// Physiological tremor (8–12 Hz), RMS degrees. The one real trace logged (tests/fixtures)
    /// shows about 0.02° left over after a light smoothing: the band smooths its motion stream.
    pub tremor: [f32; 2],
    /// The gyro: white noise per sample (°/s σ), and what's left of its bias after learning (°/s, most).
    pub gyro_noise: f32,
    pub bias: f32,
    /// The hand's own slow wander (°/s per √s: a random walk in rate).
    pub wander_rate: f32,
    /// A hook at pen down and up (most length); the chance a small key-to-key move is skipped or
    /// cut short; the most a corner is overshot.
    pub hook: f32,
    pub miss_small: f32,
    pub overshoot: f32,
    /// Most Chaikin passes (corner cutting); a hand's mean speed, key widths a second.
    pub rounding: usize,
    pub speed: [f32; 2],
    /// The chance per sample of a radio gap (its motion is lost: the firmware drops a sample > 50 ms late).
    pub gap: f32,
}

pub const BLIND: Blind = Blind {
    name: "blind",
    span: [8.0, 20.0],
    aspect: [0.6, 1.6],
    turn: 15.0,
    wander: [0.12, 0.08, 3.0],
    aim: [0.2, 0.4],
    tremor: [0.01, 0.06],
    gyro_noise: 0.3,
    bias: 0.3,
    wander_rate: 0.3,
    hook: 0.6,
    miss_small: 0.3,
    overshoot: 0.3,
    rounding: 3,
    speed: [4.0, 10.0],
    gap: 0.002,
};

/// The same, sloppier: worse aim, more tremor and drift, more skipped moves, a keyboard that wanders more.
pub const SLOPPY: Blind = Blind {
    name: "sloppy",
    wander: [0.2, 0.12, 5.0],
    aim: [0.3, 0.5],
    tremor: [0.03, 0.12],
    bias: 0.6,
    wander_rate: 0.6,
    hook: 0.9,
    miss_small: 0.5,
    overshoot: 0.5,
    ..BLIND
};

/// One person's imagined keyboard and hand, kept across their words.
#[derive(Clone, Copy, Debug)]
pub struct Hand {
    /// Degrees per key width, the rows' pitch, the turn (radians).
    pub key: f32,
    pub aspect: f32,
    pub turn: f32,
    pub aim: f32,
    pub tremor: f32,
    pub tremor_hz: f32,
    pub speed: f32,
}

impl Hand {
    pub fn new(rng: &mut Rng, level: &Blind) -> Self {
        let log_range = |rng: &mut Rng, r: [f32; 2]| rng.range(r[0].ln(), r[1].ln()).exp();
        Hand {
            key: log_range(rng, level.span) / 10.0,
            aspect: log_range(rng, level.aspect),
            turn: rng.range(-level.turn, level.turn).to_radians(),
            aim: rng.range(level.aim[0], level.aim[1]),
            tremor: rng.range(level.tremor[0], level.tremor[1]),
            tremor_hz: rng.range(8.0, 12.0),
            speed: rng.range(level.speed[0], level.speed[1]),
        }
    }
}

fn len(a: [f32; 2], b: [f32; 2]) -> f32 { ((b[0] - a[0]).powi(2) + (b[1] - a[1]).powi(2)).sqrt() }

/// An eyes-free trace of `word` by `hand`, as the dongle hands it to the decoder: the wrist's
/// turn in `KEY_DEGREES` units, ~100 Hz, unclamped, starting anywhere. The stroke (keys missed,
/// small moves skipped, corners overshot and cut, hooks at both ends, a dwell before and after,
/// slowing into corners), then the hand's keyboard (scale, aspect, turn, wandering word to word),
/// then the sensor (tremor, gyro noise, a bias left over, a slow wander, radio gaps, the raw
/// counts' quantisation), integrated sample by sample as the firmware does.
pub fn synth_blind(word: &str, rng: &mut Rng, level: &Blind, hand: &Hand) -> Vec<[f32; 2]> {
    let mut keys = [[0.0; 2]; 64];
    let n = ideal_path(word, &mut keys);
    let mut pts: Vec<[f32; 2]> = keys[..n].iter().map(|k| [k[0] + hand.aim * rng.gauss(), k[1] + hand.aim * rng.gauss()]).collect();
    // Small moves skipped or cut short: an inner key next to a short move pulled towards its
    // neighbours' midpoint; a short first or last move undershot.
    for i in 1..pts.len().saturating_sub(1) {
        let short = len(pts[i - 1], pts[i]).min(len(pts[i], pts[i + 1])) < 1.5;
        if short && rng.unit() < level.miss_small {
            let mid = lerp(pts[i - 1], pts[i + 1], 0.5);
            pts[i] = lerp(pts[i], mid, rng.range(0.4, 1.0));
        }
    }
    let m = pts.len();
    if m >= 2 {
        if len(pts[0], pts[1]) < 1.5 && rng.unit() < level.miss_small { pts[0] = lerp(pts[0], pts[1], rng.range(0.2, 0.5)) }
        if len(pts[m - 2], pts[m - 1]) < 1.5 && rng.unit() < level.miss_small { pts[m - 1] = lerp(pts[m - 1], pts[m - 2], rng.range(0.2, 0.5)) }
    }
    // Corners overshot: past the key along the way in, then on to the next.
    let mut over = Vec::with_capacity(2 * m + 4);
    for i in 0..m {
        over.push(pts[i]);
        if i > 0 && i + 1 < m && rng.unit() < 0.5 {
            let k = rng.range(0.0, level.overshoot) / len(pts[i - 1], pts[i]).max(1e-3);
            over.push([pts[i][0] + (pts[i][0] - pts[i - 1][0]) * k, pts[i][1] + (pts[i][1] - pts[i - 1][1]) * k]);
        }
    }
    let mut pts = over;
    // Hooks at pen down and up: the hand already moving, roughly in line or any way at all.
    if pts.len() >= 2 {
        let hook = |rng: &mut Rng, at: [f32; 2], from: [f32; 2]| {
            let d = [at[0] - from[0], at[1] - from[1]];
            let a = if rng.unit() < 0.5 { rng.range(-0.6, 0.6) } else { rng.range(-3.14, 3.14) };
            let (s, c) = a.sin_cos();
            let k = rng.range(0.0, level.hook) / len(from, at).max(1e-3);
            [at[0] + k * (c * d[0] - s * d[1]), at[1] + k * (s * d[0] + c * d[1])]
        };
        let head = hook(rng, pts[0], pts[1]);
        let tail = hook(rng, pts[pts.len() - 1], pts[pts.len() - 2]);
        pts.insert(0, head);
        pts.push(tail);
    }
    let corners = pts.clone();
    for _ in 0..1 + (rng.unit() * level.rounding as f32) as usize {
        if pts.len() < 3 { break }
        let mut r = vec![pts[0]];
        for w in pts.windows(2) {
            r.push(lerp(w[0], w[1], 0.25));
            r.push(lerp(w[0], w[1], 0.75));
        }
        r.push(*pts.last().unwrap());
        pts = r;
    }

    // Walked at a wandering speed that slows into the corners, with a dwell before and after.
    let seg: Vec<f32> = pts.windows(2).map(|w| len(w[0], w[1])).collect();
    let total: f32 = seg.iter().sum();
    let speed = hand.speed * rng.range(0.8, 1.25);
    let (phase, freq) = (rng.range(0.0, 6.3), rng.range(0.5, 2.0));
    let near_corner = |p: [f32; 2]| corners.iter().map(|&c| len(c, p)).fold(f32::INFINITY, f32::min);
    let dwell = |rng: &mut Rng| (rng.range(0.0, 0.25) / 0.01) as usize;
    let (start_dwell, end_dwell) = (dwell(rng), dwell(rng));
    let mut stroke = vec![pts[0]; start_dwell + 1];
    let (mut s, mut t, mut i, mut into) = (0.0f32, 0.0f32, 0usize, 0.0f32);
    loop {
        while i < seg.len() && into + seg[i] < s {
            into += seg[i];
            i += 1;
        }
        let p = if i >= seg.len() { *pts.last().unwrap() } else { lerp(pts[i], pts[i + 1], ((s - into) / seg[i].max(1e-6)).min(1.0)) };
        stroke.push(p);
        if s >= total || stroke.len() > 3000 { break }
        let slow = (near_corner(p) / 0.6).min(1.0);
        let v = speed * (0.6 + 0.4 * (phase + freq * t * 6.3).sin()) * (0.35 + 0.65 * slow * slow) + 0.3;
        s = (s + v * 0.01).min(total);
        t += 0.01;
    }
    let last = *stroke.last().unwrap();
    stroke.extend(std::iter::repeat_n(last, end_dwell));

    // The hand's keyboard for this word: its scale, aspect and turn, wandering about its own.
    let key = hand.key * (level.wander[0] * rng.gauss()).exp();
    let aspect = hand.aspect * (level.wander[1] * rng.gauss()).exp();
    let turn = hand.turn + (level.wander[2] * rng.gauss()).to_radians();
    let (sn, c) = turn.sin_cos();
    // Tremor rides on the hand's position (degrees), its amplitude breathing.
    let (tp, ta) = (rng.range(0.0, 6.3), rng.range(0.0, 6.3));
    let hz = hand.tremor_hz * rng.range(0.95, 1.05);
    let amp = hand.tremor * std::f32::consts::SQRT_2;
    let (ax, ay) = (amp * rng.range(0.5, 1.5), amp * rng.range(0.5, 1.5));
    let shown = |k: usize, p: [f32; 2]| {
        let t = k as f32 * 0.01;
        let w = 2.0 * std::f32::consts::PI * hz * t;
        let breathe = 1.0 + 0.3 * (0.7 * t * 6.3 + ta).sin();
        let (x, y) = (p[0] * key, p[1] * key * aspect);
        [c * x - sn * y + breathe * ax * (w + tp).sin(), sn * x + c * y + breathe * ay * (w * 1.03 + tp + 1.1).cos()]
    };
    // The gyro: rates with noise, a bias left over and a slow wander, quantised to the band's
    // raw counts (0.07 °/s), integrated; a radio gap loses its motion.
    let (ba, bias) = (rng.range(0.0, 6.3), rng.range(0.0, level.bias));
    let mut drift = [bias * ba.cos(), bias * ba.sin()];
    let mut at = [rng.range(-1.0, 10.0), rng.range(-1.5, 1.5)];
    let mut out = vec![at];
    let mut prev = shown(0, stroke[0]);
    let mut gap = 0;
    for (k, &p) in stroke.iter().enumerate().skip(1) {
        let now = shown(k, p);
        for d in drift.iter_mut() {
            *d += level.wander_rate * 0.1 * rng.gauss();
        }
        let rate = [0, 1].map(|a| (((now[a] - prev[a]) / 0.01 + drift[a] + level.gyro_noise * rng.gauss()) / 0.07).round() * 0.07);
        prev = now;
        if gap > 0 {
            gap -= 1;
            continue;
        }
        if rng.unit() < level.gap {
            gap = 2 + (rng.unit() * 6.0) as usize;
            continue;
        }
        // The firmware integrates over each sample's own interval (timestamps jitter a little).
        let dt = 0.01 * rng.range(0.9, 1.1);
        at = [at[0] + rate[0] * dt / KEY_DEGREES, at[1] + rate[1] * dt / KEY_DEGREES];
        out.push(at);
    }
    out
}

/// The lexicon's swipeable words (two keys or more) with their frequency ranks.
pub fn swipeable(lexicon: &str) -> Vec<(usize, &str)> {
    lexicon.lines().enumerate().filter(|(_, w)| ideal_path(w, &mut [[0.0; 2]; 64]) >= 2).collect()
}

/// `n` words as people type them: drawn by Zipf's law over the lexicon's ranks (1 / (rank + 1)).
pub fn zipf_words<'a>(words: &[(usize, &'a str)], n: usize, rng: &mut Rng) -> Vec<&'a str> {
    let mut cdf = Vec::with_capacity(words.len());
    let mut total = 0.0f64;
    for (rank, _) in words {
        total += 1.0 / (*rank as f64 + 1.0);
        cdf.push(total);
    }
    (0..n).map(|_| {
        let u = rng.unit() as f64 * total;
        words[cdf.partition_point(|&c| c < u).min(words.len() - 1)].1
    }).collect()
}

/// `n` words drawn evenly over the lexicon (every word as likely: the rare ones' test).
pub fn uniform_words<'a>(words: &[(usize, &'a str)], n: usize, rng: &mut Rng) -> Vec<&'a str> {
    (0..n).map(|_| words[((rng.unit() * words.len() as f32) as usize).min(words.len() - 1)].1).collect()
}

/// Word-length buckets of the scores (letters).
pub const LENGTHS: [(&str, usize, usize); 5] = [("2", 2, 2), ("3", 3, 3), ("4", 4, 4), ("5-6", 5, 6), ("7+", 7, 99)];

/// Hits in the top 1, 3 and 5, the reciprocal rank summed (0 past the top 10), and words found at all.
#[derive(Clone, Copy, Debug, Default)]
pub struct Score {
    pub n: usize,
    pub top: [usize; 3],
    pub rr: f64,
    /// Found at all (in the decoder's shortlist).
    pub found: usize,
}

impl Score {
    /// One word, found at `rank` (0 best) or not at all.
    pub fn add(&mut self, rank: Option<usize>) {
        self.n += 1;
        if let Some(r) = rank {
            for (k, at) in [1, 3, 5].iter().zip(self.top.iter_mut()) {
                if r < *k { *at += 1 }
            }
            if r < 10 { self.rr += 1.0 / (r + 1) as f64 }
            self.found += 1;
        }
    }

    pub fn merge(&mut self, o: &Score) {
        self.n += o.n;
        for i in 0..3 {
            self.top[i] += o.top[i];
        }
        self.rr += o.rr;
        self.found += o.found;
    }

    /// Top-1, top-3 or top-5 (i = 0, 1, 2) in %.
    pub fn pct(&self, i: usize) -> f64 { 100.0 * self.top[i] as f64 / self.n.max(1) as f64 }

    pub fn mrr(&self) -> f64 { self.rr / self.n.max(1) as f64 }
}

/// What the benchmark decodes with: a decoder, and whatever it learns from the words a person kept.
pub trait Typist<'a> {
    /// The guesses, best first (the whole shortlist: whether the word made it is measured too).
    fn decode(&mut self, trace: &[[f32; 2]]) -> Vec<&'a str>;
    /// The person kept `word` for `trace` (picked it from the guesses): adapt, if it does.
    fn kept(&mut self, _trace: &[[f32; 2]], _word: &str) {}
    /// A new person: forget what was learnt.
    fn reset(&mut self) {}
}

/// A decoder as is, learning nothing.
pub struct Plain<'d, 'a>(pub &'d swipe::Decoder<'a>);

impl<'a> Typist<'a> for Plain<'_, 'a> {
    fn decode(&mut self, trace: &[[f32; 2]]) -> Vec<&'a str> {
        let mut out = [None; swipe::SHORTLIST];
        let n = self.0.decode(trace, &mut out[..self.0.shortlist.clamp(10, swipe::SHORTLIST)]);
        out[..n].iter().flatten().map(|c| c.word).collect()
    }
}

/// A decoder that learns the person's keyboard from the words they kept (`swipe::Habits`), as
/// the dongle does.
pub struct Adapting<'a> {
    pub decoder: swipe::Decoder<'a>,
    pub habits: swipe::Habits,
}

impl Adapting<'_> {
    /// The prior to decode with; PARTS=sat (scale, aspect, turn) picks which parts it keeps, for measuring each.
    fn prior(&self) -> Option<swipe::Prior> {
        let mut prior = self.habits.prior();
        if let (Ok(parts), Some(p)) = (std::env::var("PARTS"), prior.as_mut()) {
            if !parts.contains('s') { p.scale[1] = 1e3 }
            if !parts.contains('a') { p.aspect[1] = f32::INFINITY }
            if !parts.contains('t') { p.turn[1] = f32::INFINITY }
        }
        prior
    }
}

impl<'a> Typist<'a> for Adapting<'a> {
    fn decode(&mut self, trace: &[[f32; 2]]) -> Vec<&'a str> {
        self.decoder.prior = self.prior();
        Plain(&self.decoder).decode(trace)
    }

    fn kept(&mut self, trace: &[[f32; 2]], word: &str) {
        self.decoder.prior = self.prior();
        if let Some(f) = self.decoder.measure(trace, word) { self.habits.learn(&f) }
    }

    fn reset(&mut self) { self.habits = swipe::Habits::default() }
}

/// The blind benchmark: `hands` people, each with their own imagined keyboard, swipe `per_hand`
/// words each (drawn by `draw`) in one session the typist may learn from: a word is kept when it
/// is in the top 5 (the person picks it with index taps), else they back out and nothing is
/// learnt. Returns the score, the score by word length (`LENGTHS`), and the misses (top-1).
pub fn blind_eval<'a>(typist: &mut dyn Typist<'a>, level: &Blind, seed: u64, hands: usize, per_hand: usize,
                      draw: &dyn Fn(usize, &mut Rng) -> Vec<&'a str>) -> (Score, [Score; 5], Vec<(String, Vec<&'a str>)>) {
    let mut rng = Rng::new(seed);
    let (mut all, mut by_len, mut misses) = (Score::default(), [Score::default(); 5], Vec::new());
    for _ in 0..hands {
        typist.reset();
        let hand = Hand::new(&mut rng, level);
        for w in draw(per_hand, &mut rng) {
            let trace = synth_blind(w, &mut rng, level, &hand);
            let got = typist.decode(&trace);
            let rank = got.iter().position(|g| *g == w);
            all.add(rank);
            if let Some(b) = LENGTHS.iter().position(|&(_, lo, hi)| (lo..=hi).contains(&w.len())) { by_len[b].add(rank) }
            if rank.is_some_and(|r| r < 5) { typist.kept(&trace, w) }
            if rank != Some(0) { misses.push((w.to_string(), got.into_iter().take(5).collect())) }
        }
    }
    (all, by_len, misses)
}
