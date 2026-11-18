//! Synthetic swipes: a word's ideal path drawn the way a wrist would draw it in the air, so the
//! decoder can be measured without a band. Deterministic (a seeded SplitMix64), no dependencies.
#![allow(dead_code)]

use swipe::ideal_path;

pub struct Rng(u64);

impl Rng {
    pub fn new(seed: u64) -> Self { Rng(seed) }

    pub fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// Uniform in [0, 1).
    pub fn unit(&mut self) -> f32 { (self.next_u64() >> 40) as f32 / (1u64 << 24) as f32 }

    pub fn range(&mut self, lo: f32, hi: f32) -> f32 { lo + (hi - lo) * self.unit() }

    /// Standard normal (Box–Muller).
    pub fn gauss(&mut self) -> f32 {
        let u = self.unit().max(1e-7);
        let v = self.unit();
        (-2.0 * u.ln()).sqrt() * (2.0 * std::f32::consts::PI * v).cos()
    }
}

/// How sloppily a trace is drawn. Lengths are in key widths unless they say otherwise.
#[derive(Clone, Copy, Debug)]
pub struct Noise {
    pub name: &'static str,
    /// How far each key is missed by (σ, per axis): the hand only roughly knows where keys are.
    pub aim: f32,
    /// Sensor and tremor noise per sample (σ).
    pub jitter: f32,
    /// Most extra stroke before the first key and after the last (pinch and release mid-motion).
    pub overshoot: f32,
    /// Most drift, key widths per second (the gyro's integration wandering).
    pub drift: f32,
    /// Corner rounding: Chaikin passes over the key polyline (each cuts a quarter of every corner).
    pub rounding: usize,
}

pub const LEVELS: [Noise; 3] = [
    Noise { name: "low", aim: 0.15, jitter: 0.02, overshoot: 0.2, drift: 0.2, rounding: 1 },
    Noise { name: "medium", aim: 0.3, jitter: 0.04, overshoot: 0.4, drift: 0.5, rounding: 2 },
    Noise { name: "high", aim: 0.45, jitter: 0.07, overshoot: 0.6, drift: 1.0, rounding: 3 },
];

fn lerp(a: [f32; 2], b: [f32; 2], t: f32) -> [f32; 2] { [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t] }

/// A trace of `word` as the band would report it: degrees, ~100 Hz, anywhere, any size.
pub fn synth(word: &str, rng: &mut Rng, noise: &Noise) -> Vec<[f32; 2]> {
    let mut keys = [[0.0; 2]; 64];
    let n = ideal_path(word, &mut keys);
    let mut pts: Vec<[f32; 2]> = keys[..n].iter().map(|k| [k[0] + noise.aim * rng.gauss(), k[1] + noise.aim * rng.gauss()]).collect();

    // Overshoot: a lead-in towards the first key and a run-on past the last, roughly in line.
    if pts.len() >= 2 {
        let lead = |rng: &mut Rng, from: [f32; 2], to: [f32; 2]| {
            let (dx, dy) = (to[0] - from[0], to[1] - from[1]);
            let l = (dx * dx + dy * dy).sqrt().max(1e-3);
            let a = rng.range(-0.8, 0.8);
            let (c, s) = (a.cos(), a.sin());
            let (ux, uy) = ((dx * c - dy * s) / l, (dx * s + dy * c) / l);
            let k = rng.range(0.0, noise.overshoot);
            [to[0] + ux * k, to[1] + uy * k]
        };
        let head = lead(rng, pts[1], pts[0]);
        let tail = lead(rng, pts[pts.len() - 2], pts[pts.len() - 1]);
        pts.insert(0, head);
        pts.push(tail);
    }

    // Corner rounding (Chaikin), keeping the ends.
    for _ in 0..noise.rounding {
        if pts.len() < 3 { break }
        let mut r = vec![pts[0]];
        for w in pts.windows(2) {
            r.push(lerp(w[0], w[1], 0.25));
            r.push(lerp(w[0], w[1], 0.75));
        }
        r.push(*pts.last().unwrap());
        pts = r;
    }

    // Uneven speed: walk the polyline at a speed that wanders (slow, fast) and with uneven sample times.
    let seg: Vec<f32> = pts.windows(2).map(|w| ((w[1][0] - w[0][0]).powi(2) + (w[1][1] - w[0][1]).powi(2)).sqrt()).collect();
    let total: f32 = seg.iter().sum();
    let mean_speed = rng.range(4.0, 9.0); // key widths per second
    let (phase, freq) = (rng.range(0.0, 6.3), rng.range(1.0, 3.0));
    let mut out = Vec::new();
    let (mut s, mut t, mut i, mut into) = (0.0f32, 0.0f32, 0usize, 0.0f32);
    loop {
        // Where s falls on the polyline.
        while i < seg.len() && into + seg[i] < s {
            into += seg[i];
            i += 1;
        }
        let p = if i >= seg.len() { *pts.last().unwrap() } else { lerp(pts[i], pts[i + 1], ((s - into) / seg[i].max(1e-6)).min(1.0)) };
        out.push((p, t));
        if s >= total { break }
        let dt = 0.01 * rng.range(0.7, 1.3);
        let v = mean_speed * (0.35 + 1.3 * (phase + freq * t * 6.3).sin().abs());
        s = (s + v * dt).min(total);
        t += dt;
    }

    // Into the wrist's frame: squash, rotate, scale to 5–40° wide, place anywhere; then drift and jitter.
    let squash = rng.range(0.5, 1.0);
    let rot = rng.range(-15.0f32, 15.0).to_radians();
    let scale = rng.range(5.0, 40.0) / 10.0; // degrees per key width (the keyboard is ~10 keys wide)
    let origin = [rng.range(-60.0, 60.0), rng.range(-30.0, 30.0)];
    let da = rng.range(0.0, 6.3);
    let drift = rng.range(0.0, noise.drift);
    let (dvx, dvy) = (drift * da.cos(), drift * da.sin());
    let (c, sn) = (rot.cos(), rot.sin());
    out.iter()
        .map(|&(p, t)| {
            let (x, y) = (p[0] + dvx * t + noise.jitter * rng.gauss(), (p[1] + dvy * t + noise.jitter * rng.gauss()) * squash);
            [origin[0] + scale * (c * x - sn * y), origin[1] + scale * (sn * x + c * y)]
        })
        .collect()
}

/// The words measured: the 300 most common that are swiped (two keys or more), and every 12th of
/// the next 3600 (ranks 300–3900), which are longer and rarer.
pub fn test_words(lexicon: &str) -> (Vec<&str>, Vec<&str>) {
    let swipeable = |w: &&str| ideal_path(w, &mut [[0.0; 2]; 64]) >= 2;
    let all: Vec<&str> = lexicon.lines().collect();
    let common = all.iter().copied().filter(swipeable).take(300).collect();
    let rarer = all[300..3900].iter().copied().step_by(12).filter(swipeable).collect();
    (common, rarer)
}

/// Developer words from the end of the bundled lexicon.
pub const DEV_WORDS: [&str; 30] = [
    "git", "commit", "merge", "rebase", "branch", "repo", "push", "pull", "async", "await", "struct", "enum",
    "refactor", "deploy", "null", "bool", "json", "api", "debug", "test", "build", "release", "config", "string",
    "vector", "thread", "mutex", "regex", "parser", "kernel",
];

/// Top-1 and top-3 accuracy (fractions) over `words`, one synthetic trace each, plus the misses.
pub fn evaluate<'a>(decoder: &swipe::Decoder<'a>, words: &[&str], noise: &Noise, seed: u64) -> (f32, f32, Vec<(String, Vec<&'a str>)>) {
    evaluate_k(decoder, words, noise, seed, 3)
}

/// Top-1 and top-`k` accuracy (k at most 256).
pub fn evaluate_k<'a>(decoder: &swipe::Decoder<'a>, words: &[&str], noise: &Noise, seed: u64, k: usize) -> (f32, f32, Vec<(String, Vec<&'a str>)>) {
    let mut rng = Rng::new(seed);
    let (mut top1, mut top3) = (0, 0);
    let mut misses = Vec::new();
    for &w in words {
        let trace = synth(w, &mut rng, noise);
        let mut out = [None; 256];
        let n = decoder.decode(&trace, &mut out[..k]);
        let got: Vec<&str> = out[..n].iter().map(|c| c.unwrap().word).collect();
        if got.first() == Some(&w) { top1 += 1 }
        if got.contains(&w) { top3 += 1 } else { misses.push((w.to_string(), got)) }
    }
    let n = words.len() as f32;
    (top1 as f32 / n, top3 as f32 / n, misses)
}
