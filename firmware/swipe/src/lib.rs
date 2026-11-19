//! Gesture typing ("swipe" or shape writing) for the band: while a pinch is held the wrist draws
//! a word in the air over an imaginary phone QWERTY keyboard, and on release this turns the trace
//! into the words it most likely was.
//!
//! There is no keyboard on screen, so where the trace sits and how big it is mean nothing: only
//! its shape does. Each word's ideal path (its keys' centres, joined, corners rounded) is fitted
//! to the trace with a free scale, a little rotation and a vertical squash (wrists swing wider
//! than they lift), and what the best fit leaves unexplained is the word's shape cost; a Zipf
//! prior from the lexicon's frequency order breaks the ties shape alone cannot (`as`, `df`, `jk`
//! look the same). This is SHARK2's shape channel (Kristensson & Zhai, 2004), plus where the
//! stroke heads (its steps) beside where it is.
//!
//! With a keyboard on screen ([`Decoder::on_screen`]) the trace is in the keyboard's own frame,
//! so where it runs means something too: SHARK2's location channel adds how far the trace runs
//! from each word's keys, the ends counting most, which tells apart what shape cannot (`we`, `to`).
//!
//! Two looks. The first goes through every word: two cheap gates (where the trace's start,
//! middle and end lie against the word's) drop most, and the rest are fitted without building
//! their path, since points spaced evenly along a straight segment are an arithmetic sequence:
//! every sum the fit needs comes per segment in closed form from running sums over the trace, and
//! a bound from the best unconstrained fit drops most of those. The best [`Decoder::shortlist`]
//! then get their path built point by point, corners rounded, and compared with a little time
//! warping, which forgives a stroke that overshoots or misses a key's place along the path.
//!
//! Eyes-free, the trace is small and the hand's idea of the keyboard wanders: the trace is
//! smoothed of tremor, a slow drift is fitted with every word, and [`Habits`] learns the person's
//! keyboard (its size, squash and turn) from the words they kept, which [`Decoder::prior`] then
//! narrows the fit to. Over a keyboard on screen that may not be looked at, [`Decoder::glanced`]
//! makes where the trace runs a soft prior. BENCH.md is the blind benchmark.
//!
//! `no_std`, no allocation and no dependencies: about 10 KB of stack, and the lexicon is borrowed,
//! so it can stay in flash.

#![no_std]

/// The bundled lexicon: one lowercase word per line, most frequent first (README: its source and licence).
pub const LEXICON: &str = include_str!("../words.txt");

/// Points the trace and paths are resampled to, evenly along their length: where $1-style
/// recognisers stop gaining. The first look costs the same whatever this is; the second grows with it.
pub const POINTS: usize = 32;
/// Keys a path may have (after repeated letters collapse); longer words are never candidates.
pub const MAX_KEYS: usize = 24;
/// Most words kept from the first look for the second ([`Decoder::shortlist`]).
pub const SHORTLIST: usize = 128;
/// The gates ([`Decoder::gate`]) test a side of the trace's start–middle–end triangle when it is
/// at least this share of the trace's length...
pub const GATE_REACH: f32 = 0.25;
/// ... against a word's same side when that is at least this long (key widths).
pub const GATE_KEYS: f32 = 1.5;
/// Vertical distance between keyboard rows, in key widths. A phone's keys are taller than wide,
/// but people swiping in the air flatten rows together; the fit's squash allowance covers the rest.
pub const ROW_PITCH: f32 = 1.0;

/// The keyboard's edges in key widths, in [`key_centre`]'s frame: [left, bottom], [right, top],
/// half a key past the outer keys' centres. A trace drawn over a keyboard on screen stays inside.
pub const KEYBOARD: [[f32; 2]; 2] = [[-0.5, -1.5], [9.5, 1.5]];
/// The location channel ([`Decoder::on_screen`]): a word's location costs the weighted mean of the
/// trace's squared distances from its path (point by point, warped as [`LOCATION_WARP`] allows;
/// key widths²) beyond [`LOCATION_TUNNEL`], over this. Lower trusts where the trace runs over its
/// shape. Tuned on synthetic traces (README), like the rest: 0.1–0.3 are within a point.
pub const LOCATION_VARIANCE: f32 = 0.15;
/// Distances within this many key widths of the path are free: aiming at a key is never exact.
pub const LOCATION_TUNNEL: f32 = 0.15;
/// The trace's ends weigh this much more than its middle (the weight runs linearly between): a
/// stroke starts on its first key, the hand aiming, and stops on its last.
pub const LOCATION_ENDS: f32 = 2.0;
/// A word whose first or last key is further than this (key widths) from the trace's start or end
/// is not even laid out.
pub const LOCATION_GATE: f32 = 2.0;
/// The most where a trace runs may cost a word ([`Decoder::glanced`]): e^−cap is how likely a
/// trace drawn over the keyboard is to run where it does by chance, against one drawn blind.
pub const LOCATION_CAP: f32 = 4.0;
/// How far (points of [`POINTS`]) the location comparison may shift the trace along the path: an
/// overshoot or a stroke slow to leave its first key puts its points a few places along. Worth
/// 3–4 points of top-1 over lockstep at medium noise.
pub const LOCATION_WARP: usize = 3;

/// One decoded word. `score` is a cost (a negative log-likelihood, up to a constant): LOWER is
/// better, and differences mean something (a gap of 1 is a factor of e in likelihood).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Candidate<'a> {
    pub word: &'a str,
    pub score: f32,
}

const ROWS: [&[u8]; 3] = [b"qwertyuiop", b"asdfghjkl", b"zxcvbnm"];
const ROW_OFFSET: [f32; 3] = [0.0, 0.5, 1.5];

/// Key centres a..z: x right in key widths from `q`, y up (top row 1, home row 0, bottom -1).
const KEYS: [[f32; 2]; 26] = {
    let mut keys = [[0.0; 2]; 26];
    let mut r = 0;
    while r < 3 {
        let mut i = 0;
        while i < ROWS[r].len() {
            keys[(ROWS[r][i] - b'a') as usize] = [i as f32 + ROW_OFFSET[r], (1 - r as i32) as f32 * ROW_PITCH];
            i += 1;
        }
        r += 1;
    }
    keys
};

/// The centre of a letter's key (either case), or `None` for anything but a–z.
pub fn key_centre(c: u8) -> Option<[f32; 2]> {
    let c = c.to_ascii_lowercase();
    c.is_ascii_lowercase().then(|| KEYS[(c - b'a') as usize])
}

/// The word's ideal path for drawing: its keys' centres in keyboard units ([`key_centre`]), in
/// order, with repeated letters collapsed (`hello` is h-e-l-o: a finger cannot swipe a key twice).
/// Writes at most `out.len()` points and returns how many; 0 if the word has anything but letters.
pub fn ideal_path(word: &str, out: &mut [[f32; 2]]) -> usize {
    let mut n = 0;
    let mut last = 0u8;
    for c in word.bytes() {
        let c = c.to_ascii_lowercase();
        let Some(k) = key_centre(c) else { return 0 };
        if c == last { continue }
        last = c;
        if n == out.len() { break }
        out[n] = k;
        n += 1;
    }
    n
}

/// Moves the points' centroid to the origin and scales them to an RMS radius of 1, which makes
/// them comparable whatever their position and size. Returns the factor they were scaled by
/// (0 for points that are all in one place, which are only centred).
pub fn normalize(points: &mut [[f32; 2]]) -> f32 {
    if points.is_empty() { return 0.0 }
    let c = centre(points);
    let r2: f32 = points.iter().map(|p| p[0] * p[0] + p[1] * p[1]).sum();
    let rms = sqrt(r2 / points.len() as f32);
    // Relative to where they are: points in one place still leave rounding behind.
    if rms <= 1e-5 * (1.0 + c[0].abs() + c[1].abs()) { return 0.0 }
    let k = 1.0 / rms;
    for p in points.iter_mut() {
        p[0] *= k;
        p[1] *= k;
    }
    k
}

/// Resamples a polyline to `out.len()` points evenly spaced along its length, first and last
/// kept, so that a trace drawn fast or slow, or sampled unevenly, gives the same points.
pub fn resample(points: &[[f32; 2]], out: &mut [[f32; 2]]) {
    resample_by(points.len(), |i| points[i], polyline_length(points.len(), |i| points[i]), out, &mut [])
}

/// √x to about 5e-6 relative, from the bit trick and two Newton steps: core has no square root
/// without std, and the S3's FPU has none either (it would be a software routine).
fn sqrt(x: f32) -> f32 {
    if x <= 0.0 { return 0.0 }
    let mut y = f32::from_bits(0x5f37_5a86 - (x.to_bits() >> 1));
    y *= 1.5 - 0.5 * x * y * y;
    y *= 1.5 - 0.5 * x * y * y;
    x * y
}

/// 1/x to about 1e-7 relative, from the bit trick and three Newton steps: the S3's FPU has no
/// divide, so `/` is a software routine of a hundred-odd cycles, and every word needs a few.
fn recip(x: f32) -> f32 {
    let mut y = f32::from_bits(0x7ef3_11c7u32.wrapping_sub(x.to_bits()));
    y *= 2.0 - x * y;
    y *= 2.0 - x * y;
    y *= 2.0 - x * y;
    y
}

/// ln x for x ≥ 1 to about 2e-4: once per word, for its prior.
fn ln(x: f32) -> f32 {
    let bits = x.to_bits();
    let e = ((bits >> 23) & 0xff) as f32 - 127.0;
    let m = f32::from_bits((bits & 0x007f_ffff) | 0x3f80_0000); // in [1, 2)
    // ln m as a polynomial in u = m − 1 (a least-squares fit on [0, 1]).
    let u = m - 1.0;
    let lm = u * (0.997_123_7 + u * (-0.470_003_4 + u * (0.224_309_7 + u * -0.058_413_7)));
    e * core::f32::consts::LN_2 + lm
}

/// ln x for any x > 0 ([`ln`] of x or of 1/x).
fn ln_any(x: f32) -> f32 { if x >= 1.0 { ln(x) } else { -ln(recip(x.max(1e-30))) } }

/// eˣ for |x| < 4 or so: the series of x/16, squared four times. A few per decode.
fn exp(x: f32) -> f32 {
    let y = x * (1.0 / 16.0);
    let mut e = 1.0 + y * (1.0 + y * (0.5 + y * (1.0 / 6.0 + y * (1.0 / 24.0))));
    for _ in 0..4 {
        e *= e;
    }
    e
}

/// sin and cos of a small angle (|a| < 1 rad) by their series: one per decode.
fn sin_cos(a: f32) -> [f32; 2] {
    let a2 = a * a;
    let s = a * (1.0 - a2 / 6.0 * (1.0 - a2 / 20.0 * (1.0 - a2 / 42.0 * (1.0 - a2 / 72.0))));
    let c = 1.0 - a2 / 2.0 * (1.0 - a2 / 12.0 * (1.0 - a2 / 30.0 * (1.0 - a2 / 56.0)));
    [s, c]
}

/// Moves the points' centroid to the origin; returns where it was.
fn centre(points: &mut [[f32; 2]]) -> [f32; 2] {
    let (mut x, mut y) = (0.0, 0.0);
    for p in points.iter() {
        x += p[0];
        y += p[1];
    }
    let n = points.len() as f32;
    let (cx, cy) = (x / n, y / n);
    for p in points.iter_mut() {
        p[0] -= cx;
        p[1] -= cy;
    }
    [cx, cy]
}

fn dist(a: [f32; 2], b: [f32; 2]) -> f32 {
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    sqrt(dx * dx + dy * dy)
}

fn polyline_length(n: usize, point: impl Fn(usize) -> [f32; 2]) -> f32 {
    let mut len = 0.0;
    if n == 0 { return len }
    let mut prev = point(0);
    for i in 1..n {
        let p = point(i);
        len += dist(prev, p);
        prev = p;
    }
    len
}

/// [`resample`] over points produced on demand (so the trace can be smoothed as it is read, with
/// no copy). `times`, unless empty, gets each point's place in the input (a fractional index): when
/// the hand was there.
fn resample_by(n: usize, point: impl Fn(usize) -> [f32; 2], length: f32, out: &mut [[f32; 2]], times: &mut [f32]) {
    let m = out.len();
    if m == 0 || n == 0 { return }
    let timed = times.len() >= m;
    let first = point(0);
    out[0] = first;
    if timed { times[0] = 0.0 }
    let step = length / (m - 1).max(1) as f32;
    let mut filled = 1;
    if step > 0.0 {
        let (mut prev, mut i, mut at) = (first, 1, 0.0f32);
        let mut cur = if n > 1 { point(1) } else { first };
        let mut walked = 0.0;
        while i < n && filled < m - 1 {
            let d = dist(prev, cur);
            if walked + d >= step && d > 0.0 {
                let t = (step - walked) * recip(d);
                prev = [prev[0] + t * (cur[0] - prev[0]), prev[1] + t * (cur[1] - prev[1])];
                at += t * (i as f32 - at);
                out[filled] = prev;
                if timed { times[filled] = at }
                filled += 1;
                walked = 0.0;
            } else {
                walked += d;
                prev = cur;
                at = i as f32;
                i += 1;
                if i < n { cur = point(i) }
            }
        }
    }
    let last = point(n - 1);
    for (j, p) in out.iter_mut().enumerate().skip(filled) {
        *p = last;
        if timed { times[j] = (n - 1) as f32 }
    }
}

/// Most points of the smoothed trace the decoder reads (a longer trace is read at evenly spaced
/// samples): plenty for 32 points along its length.
pub const DENSE: usize = 160;
/// The longest smoothing kernel, in samples (`smoothing` is cut to fit).
const KERNEL: usize = 33;

/// The trace low-passed and thinned to at most [`DENSE`] points, each computed as it is read
/// (no copy): `passes` moving averages of `2·half + 1` samples (one is a box; three is close to a
/// Gaussian, σ ≈ half), renormalised at the ends. Tremor (8–12 Hz) is what a small, eyes-free
/// stroke is most made of after its shape; resampling along its length would otherwise spend its
/// points on the zigzags.
struct Dense<'t> {
    trace: &'t [[f32; 2]],
    kernel: [f32; KERNEL],
    reach: usize,
    n: usize,
}

impl<'t> Dense<'t> {
    fn new(trace: &'t [[f32; 2]], half: usize, passes: usize) -> Self {
        let mut kernel = [0.0f32; KERNEL];
        let passes = passes.max(1);
        let half = half.min((KERNEL - 1) / (2 * passes));
        let mut len = 1;
        kernel[0] = 1.0;
        for _ in 0..passes {
            // Convolve with a box of 2·half + 1 (running sums over the old kernel, from the top
            // down, so it is done in place).
            let next = len + 2 * half;
            for j in (0..next).rev() {
                let lo = j.saturating_sub(2 * half);
                kernel[j] = kernel[lo..=j.min(len - 1)].iter().sum();
            }
            len = next;
        }
        Dense { trace, kernel, reach: (len - 1) / 2, n: trace.len().min(DENSE) }
    }

    /// The k-th point of the thinned, smoothed trace.
    fn at(&self, k: usize) -> [f32; 2] {
        let (n, m, reach) = (self.trace.len(), self.n, self.reach);
        let i = if m > 1 { (k * (n - 1) + (m - 1) / 2) / (m - 1) } else { 0 };
        let (mut x, mut y, mut w) = (0.0, 0.0, 0.0);
        let lo = i.saturating_sub(reach);
        let hi = (i + reach).min(n - 1);
        for (j, q) in self.trace[lo..=hi].iter().enumerate() {
            let c = self.kernel[j + lo + reach - i];
            x += c * q[0];
            y += c * q[1];
            w += c;
        }
        let inv = recip(w);
        [x * inv, y * inv]
    }

    fn length(&self) -> f32 { polyline_length(self.n, |k| self.at(k)) }
}

/// One [1 2 1]/4 pass along a path (ends kept): corner rounding. Each pass adds a variance of
/// half a point² along the path, so σ points of rounding is 2σ² passes.
fn round_corners(w: &mut [[f32; 2]; POINTS]) {
    let mut prev = w[0];
    for i in 1..POINTS - 1 {
        let cur = w[i];
        w[i] = [0.25 * (prev[0] + w[i + 1][0]) + 0.5 * cur[0], 0.25 * (prev[1] + w[i + 1][1]) + 0.5 * cur[1]];
        prev = cur;
    }
}

/// The normalized trace as it is compared: its points, and its steps (point to next) scaled so
/// that they weigh `tangent_weight` times as much as the points. Points alone judge the overall
/// layout, in which a small zigzag hardly moves the total (`like` fitted `of`, a line); steps are
/// where the stroke heads, which a zigzag changes completely.
struct Trace {
    p: [[f32; 2]; POINTS],
    /// Steps, times `k`; the last repeats the one before it.
    d: [[f32; 2]; POINTS],
    /// What a path's points are multiplied by in a fit: points and steps in one, by summation by
    /// parts (Σ dᵢ·(wᵢ₊₁ − wᵢ) = Σ wᵢ·(dᵢ₋₁ − dᵢ)), so a path's steps never need forming.
    g: [[f32; 2]; POINTS],
    k: f32,
    /// 1 / (Σ|p|² + Σ|d|² − what drift explains): one over the most there is to explain.
    inv_energy: f32,
    /// Drift ([`Decoder::drift`]): the time regressor (when each point was drawn, centred) for the
    /// points and for the steps (times k), and the two in one as `g` is (ρ, so a path's Σ ρ·w is
    /// its part along it); the ridge's c = q / Σ r², and the trace's own Σ r·(points, steps).
    rp: [f32; POINTS],
    rd: [f32; POINTS],
    rho: [f32; POINTS],
    c: f32,
    r_trace: [f32; 2],
}

impl Trace {
    /// The smoothed trace resampled and normalized; `None` if it has no extent.
    #[cfg(test)]
    fn new(trace: &[[f32; 2]], length: f32, tangent_weight: f32) -> Option<Self> {
        let mut p = [[0.0; 2]; POINTS];
        let mut times = [0.0; POINTS];
        resample_by(trace.len(), |i| trace[i], length, &mut p, &mut times);
        Self::normalized(p, tangent_weight, &times, 0.5)
    }

    /// The resampled trace normalized; `None` if it has no extent.
    fn normalized(mut p: [[f32; 2]; POINTS], tangent_weight: f32, times: &[f32; POINTS], drift: f32) -> Option<Self> {
        if normalize(&mut p) == 0.0 { return None }
        Some(Self::from_points(p, tangent_weight, times, drift))
    }

    /// The trace's points and steps, and what a fit multiplies a path by. With `drift` (q in
    /// [0, 1)), a slow wander of the hand's keyboard, a velocity v times when each point was drawn,
    /// is fitted along with the path, ridge-penalised (λ = Σr²·(1/q − 1)): eliminating v leaves
    /// the trace less its shrunken part along time, and each path's energy less its own (by Σ ρ·w),
    /// so it costs the first look a running sum more, nothing else.
    fn from_points(p: [[f32; 2]; POINTS], tangent_weight: f32, times: &[f32; POINTS], drift: f32) -> Self {
        let mut d = [[0.0; 2]; POINTS];
        let mut dd = 0.0;
        for i in 0..POINTS - 1 {
            d[i] = [p[i + 1][0] - p[i][0], p[i + 1][1] - p[i][1]];
            dd += d[i][0] * d[i][0] + d[i][1] * d[i][1];
        }
        let pp = POINTS as f32; // normalized: unit RMS radius
        let k = if dd > 0.0 { sqrt(tangent_weight * pp / dd) } else { 0.0 };
        for q in d.iter_mut() {
            q[0] *= k;
            q[1] *= k;
        }
        // Drift: the regressor, and the trace with its shrunken part along it taken out (for g).
        let mean = times.iter().sum::<f32>() * const { 1.0 / POINTS as f32 };
        let (mut rp, mut rd) = ([0.0; POINTS], [0.0; POINTS]);
        let mut rr = 0.0;
        for i in 0..POINTS {
            rp[i] = times[i] - mean;
            if i < POINTS - 1 { rd[i] = k * (times[i + 1] - times[i]) }
            rr += rp[i] * rp[i] + rd[i] * rd[i];
        }
        let c = if drift > 0.0 && rr > 1e-12 { drift.min(0.99) * recip(rr) } else { 0.0 };
        let mut r_trace = [0.0; 2];
        for i in 0..POINTS {
            for a in 0..2 {
                r_trace[a] += rp[i] * p[i][a] + if i < POINTS - 1 { rd[i] * d[i][a] } else { 0.0 };
            }
        }
        let (cx, cy) = (c * r_trace[0], c * r_trace[1]);
        let mut g = [[0.0; 2]; POINTS];
        let mut rho = [0.0; POINTS];
        let less = |i: usize| if i < POINTS - 1 { [d[i][0] - rd[i] * cx, d[i][1] - rd[i] * cy] } else { [0.0; 2] };
        for i in 0..POINTS {
            let before = if i > 0 { less(i - 1) } else { [0.0; 2] };
            let after = less(i);
            let q = [p[i][0] - rp[i] * cx, p[i][1] - rp[i] * cy];
            g[i] = [q[0] + k * (before[0] - after[0]), q[1] + k * (before[1] - after[1])];
            rho[i] = rp[i] + k * (if i > 0 { rd[i - 1] } else { 0.0 } - rd[i]);
        }
        d[POINTS - 1] = d[POINTS - 2];
        let energy = pp + k * k * dd - c * (r_trace[0] * r_trace[0] + r_trace[1] * r_trace[1]);
        Trace { p, d, g, k, inv_energy: 1.0 / energy, rp, rd, rho, c, r_trace }
    }

    /// The drift fitted along with a path whose Σ ρ·w is `rw`, mapped by `f`: c·(r·trace − M·rw).
    fn drift(&self, rw: [f32; 2], f: &Fit) -> [f32; 2] {
        let (x, y) = (rw[0] * f.sx, rw[1] * f.sy);
        let m = [f.cos * x - f.sin * y, f.sin * x + f.cos * y];
        [self.c * (self.r_trace[0] - m[0]), self.c * (self.r_trace[1] - m[1])]
    }
}

/// The trace as the first look sees it: running sums of its `g` ([`Trace::g`]), s0[i] = Σ_{l<i} gₗ
/// and s1[i] = Σ_{l<i} l·gₗ. A segment's points j = b..e are p + (j − b)·δ, so their Σ g·w is
/// (s0[e] − s0[b])·p + (s1[e] − s1[b] − b·(s0[e] − s0[b]))·δ. Its paths are not rounded (rounding
/// spreads each corner over several points, which no closed form follows cheaply), and its steps
/// weigh [`Decoder::quick_tangent_weight`]: less than the second look's, since unrounded corners
/// are where its steps disagree with a hand's.
struct Quick {
    s0: [[f32; 2]; POINTS + 1],
    s1: [[f32; 2]; POINTS + 1],
    /// The same for ρ ([`Trace::rho`]): r[i] = (Σ_{l<i} ρₗ, Σ_{l<i} l·ρₗ).
    r: [[f32; 2]; POINTS + 1],
    c: f32,
    k: f32,
    inv_energy: f32,
}

impl Quick {
    // Not inlined: its Trace is gone before the second look (decode's frame stays small).
    #[inline(never)]
    fn new(p: [[f32; 2]; POINTS], tangent_weight: f32, times: &[f32; POINTS], drift: f32) -> Self {
        let t = Trace::from_points(p, tangent_weight, times, drift);
        let (mut s0, mut s1) = ([[0.0; 2]; POINTS + 1], [[0.0; 2]; POINTS + 1]);
        let mut r = [[0.0; 2]; POINTS + 1];
        for (i, h) in t.g.iter().enumerate() {
            s0[i + 1] = [s0[i][0] + h[0], s0[i][1] + h[1]];
            s1[i + 1] = [s1[i][0] + i as f32 * h[0], s1[i][1] + i as f32 * h[1]];
            r[i + 1] = [r[i][0] + t.rho[i], r[i][1] + i as f32 * t.rho[i]];
        }
        Quick { s0, s1, r, c: t.c, k: t.k, inv_energy: t.inv_energy }
    }
}

/// What a fit needs to know of a path against the trace: s[a][b] = Σ g_a·w_b (a, b: 0 for x,
/// 1 for y), and the path's own energies, points about their mean plus steps (times k²).
#[derive(Clone, Copy, Default)]
struct Sums {
    s: [[f32; 2]; 2],
    wxx: f32,
    wyy: f32,
    /// Σ ρ·w ([`Trace::rho`]), already taken out of the energies; for the drift.
    rw: [f32; 2],
}

/// The sums for a path given point by point.
fn sums(t: &Trace, w: &[[f32; 2]; POINTS]) -> Sums {
    let mut s = [[0.0; 2]; 2];
    let (mut mx, mut my, mut xx, mut yy, mut dxx, mut dyy) = (0.0, 0.0, 0.0, 0.0, 0.0, 0.0);
    let mut prev = w[0];
    let mut rw = [0.0; 2];
    for ((&[gx, gy], &[wx, wy]), &r) in t.g.iter().zip(w).zip(&t.rho) {
        rw[0] += r * wx;
        rw[1] += r * wy;
        s[0][0] += gx * wx;
        s[1][0] += gy * wx;
        s[0][1] += gx * wy;
        s[1][1] += gy * wy;
        mx += wx;
        my += wy;
        xx += wx * wx;
        yy += wy * wy;
        let (ex, ey) = (wx - prev[0], wy - prev[1]);
        dxx += ex * ex;
        dyy += ey * ey;
        prev = [wx, wy];
    }
    let (k2, inv_n) = (t.k * t.k, 1.0 / POINTS as f32);
    let (wxx, wyy) = (xx - mx * mx * inv_n + k2 * dxx - t.c * rw[0] * rw[0], yy - my * my * inv_n + k2 * dyy - t.c * rw[1] * rw[1]);
    Sums { s, wxx, wyy, rw }
}

/// How a path best fits the trace: `unexplained` is the share of the trace left over, 0 a
/// perfect fit and 1 none; the rest maps the (centred) path onto the trace: x and y scales, then
/// a rotation.
#[derive(Clone, Copy, Debug, Default)]
struct Fit {
    unexplained: f32,
    cos: f32,
    sin: f32,
    sx: f32,
    sy: f32,
}

/// The best fit from the sums, turned by at most `limit` ([sin, cos] of the largest angle) and
/// squashed within `ratio` (least and most sy/sx). For rotation θ (u = R(−θ)·trace), a = Σ u·w
/// along x and b along y; the best scales are a/wxx and b/wyy if their ratio is allowed, else the
/// best on the nearer edge of the allowed cone; and what they explain is a·sx + b·sy. Unsquashed
/// that is a²/wxx + b²/wyy, a quadratic form in (cos θ, sin θ) whose best θ is its largest
/// eigenvector's: no search over angles. That angle (clamped to the limit) and level are both
/// tried, since a squash out of range can move the best angle.
fn fit(inv_energy: f32, m: &Sums, limit: [f32; 2], ratio: [f32; 2]) -> Fit {
    let ([[sxx, sxy], [syx, syy]], wxx, wyy) = (m.s, m.wxx, m.wyy);
    let mut best = Fit { unexplained: 1.0, ..Fit::default() };
    const FLAT: f32 = 1e-6;
    if wxx <= FLAT && wyy <= FLAT { return best }
    // A path along one row (or, never on QWERTY, one column) leaves the other scale free.
    let along_x = wyy <= FLAT * wxx;
    let along_y = wxx <= FLAT * wyy;
    let (iwx, iwy) = (recip(wxx.max(FLAT)), recip(wyy.max(FLAT)));
    let edge = [recip(wxx + ratio[0] * ratio[0] * wyy), recip(wxx + ratio[1] * ratio[1] * wyy)];
    let (ix, iy) = (if along_y { 0.0 } else { iwx }, if along_x { 0.0 } else { iwy });
    let m00 = sxx * sxx * ix + syy * syy * iy;
    let m11 = syx * syx * ix + sxy * sxy * iy;
    let m01 = sxx * syx * ix - syy * sxy * iy;
    let h = 0.5 * (m00 - m11);
    let r = sqrt(h * h + m01 * m01);
    let (mut c, mut s) = if h >= 0.0 { (r + h, m01) } else { (m01, r - h) };
    if c < 0.0 { (c, s) = (-c, -s) }
    let len2 = c * c + s * s;
    let turn = if len2 <= 1e-20 {
        [0.0, 1.0]
    } else {
        let inv = recip(sqrt(len2));
        let (c, s) = (c * inv, s * inv);
        if s.abs() > limit[0] { [limit[0].copysign(s), limit[1]] } else { [s, c] }
    };
    for [s, c] in [turn, [0.0, 1.0]] {
        let a = c * sxx + s * syx;
        let b = c * syy - s * sxy;
        let (mut g, mut sx, mut sy) = (0.0, 0.0, 0.0);
        if along_x {
            if a > 0.0 { (g, sx, sy) = (a * a * iwx, a * iwx, a * iwx) }
        } else if along_y {
            if b > 0.0 { (g, sx, sy) = (b * b * iwy, b * iwy, b * iwy) }
        } else {
            (sx, sy) = (a * iwx, b * iwy);
            if sx > 0.0 && sy >= ratio[0] * sx && sy <= ratio[1] * sx {
                g = a * sx + b * sy;
            } else {
                (sx, sy) = (0.0, 0.0);
                for e in 0..2 {
                    let num = a + ratio[e] * b;
                    let ge = num * num * edge[e];
                    if num > 0.0 && ge > g { (g, sx, sy) = (ge, num * edge[e], ratio[e] * num * edge[e]) }
                }
            }
        }
        let unexplained = 1.0 - g * inv_energy;
        if unexplained < best.unexplained { best = Fit { unexplained, cos: c, sin: s, sx, sy } }
    }
    best
}

/// [`fit`]'s `unexplained` alone, for the first look, or `None` if it is certainly above `worst`.
/// The form's largest eigenvalue is the best gain at any angle and any squash, so one minus it
/// bounds what the constraints can leave from below: most words are dropped on that bound alone,
/// and when the best angle is within the limit and its squash in range, it is the answer.
fn quick_unexplained(inv_energy: f32, m: &Sums, limit: [f32; 2], ratio: [f32; 2], worst: f32) -> Option<f32> {
    let ([[sxx, sxy], [syx, syy]], wxx, wyy) = (m.s, m.wxx, m.wyy);
    const FLAT: f32 = 1e-6;
    if wyy > FLAT * wxx && wxx > FLAT * wyy {
        let (ix, iy) = (recip(wxx), recip(wyy));
        let m00 = sxx * sxx * ix + syy * syy * iy;
        let m11 = syx * syx * ix + sxy * sxy * iy;
        let m01 = sxx * syx * ix - syy * sxy * iy;
        let h = 0.5 * (m00 - m11);
        let r = sqrt(h * h + m01 * m01);
        let bound = 1.0 - (0.5 * (m00 + m11) + r) * inv_energy;
        if bound >= worst { return None }
        let (mut c, mut s) = if h >= 0.0 { (r + h, m01) } else { (m01, r - h) };
        if c < 0.0 { (c, s) = (-c, -s) }
        // (c, s) is the angle unnormalized: the turn test and the scales' ratio do not need it to be.
        let (sx, sy) = ((c * sxx + s * syx) * ix, (c * syy - s * sxy) * iy);
        if s * s <= limit[0] * limit[0] * (c * c + s * s) && sx > 0.0 && sy >= ratio[0] * sx && sy <= ratio[1] * sx {
            return Some(bound);
        }
    }
    let u = fit(inv_energy, m, limit, ratio).unexplained;
    (u < worst).then_some(u)
}

/// Banded dynamic time warping between the trace and the fitted path (centred and mapped onto
/// the trace), points and steps, as a share of the trace: the same unit as [`Fit::unexplained`].
/// It forgives what even resampling gets wrong: a stroke that overshoots, cuts a corner or misses
/// a key by a little puts the trace's points a few places along from the path's.
#[inline(never)]
fn warped_distance(t: &Trace, w: &[[f32; 2]; POINTS], f: &Fit, band: usize, rw: [f32; 2]) -> f32 {
    const INF: f32 = f32::INFINITY;
    // The trace less the drift fitted with this path.
    let v = t.drift(rw, f);
    let (mut tp, mut td) = (t.p, t.d);
    for i in 0..POINTS {
        let j = i.min(POINTS - 2);
        tp[i] = [tp[i][0] - v[0] * t.rp[i], tp[i][1] - v[1] * t.rp[i]];
        td[i] = [td[i][0] - v[0] * t.rd[j], td[i][1] - v[1] * t.rd[j]];
    }
    let mut p = *w;
    centre(&mut p);
    for q in p.iter_mut() {
        let (x, y) = (q[0] * f.sx, q[1] * f.sy);
        *q = [f.cos * x - f.sin * y, f.sin * x + f.cos * y];
    }
    let mut d = [[0.0; 2]; POINTS];
    for i in 0..POINTS - 1 {
        d[i] = [t.k * (p[i + 1][0] - p[i][0]), t.k * (p[i + 1][1] - p[i][1])];
    }
    d[POINTS - 1] = d[POINTS - 2];
    let mut prev = [INF; POINTS];
    let mut row = [INF; POINTS];
    for i in 0..POINTS {
        let lo = i.saturating_sub(band);
        let hi = (i + band).min(POINTS - 1);
        if lo > 0 { row[lo - 1] = INF }
        for j in lo..=hi {
            let (px, py) = (tp[i][0] - p[j][0], tp[i][1] - p[j][1]);
            let (dx, dy) = (td[i][0] - d[j][0], td[i][1] - d[j][1]);
            let cost = px * px + py * py + dx * dx + dy * dy;
            let before = if i == 0 {
                if j == 0 { 0.0 } else { row[j - 1] }
            } else if j == 0 {
                prev[0]
            } else {
                prev[j].min(row[j - 1]).min(prev[j - 1])
            };
            row[j] = before + cost;
        }
        if hi + 1 < POINTS { row[hi + 1] = INF }
        prev = row;
    }
    // A warping path has between POINTS and 2·POINTS−1 cells; it is summed like the diagonal's,
    // so it stays comparable with the lockstep fit (and can only come out lower).
    prev[POINTS - 1] * t.inv_energy
}

/// A word's keys (rows squashed), repeats collapsed, and the segments between them.
struct Keys {
    at: [[f32; 2]; MAX_KEYS],
    /// Segment i runs from key i to key i + 1: its length, and one over it.
    len: [f32; MAX_KEYS],
    inv: [f32; MAX_KEYS],
    n: usize,
    total: f32,
}

impl Keys {
    fn new() -> Self { Keys { at: [[0.0; 2]; MAX_KEYS], len: [0.0; MAX_KEYS], inv: [0.0; MAX_KEYS], n: 0, total: 0.0 } }

    /// Lays out `word` (rows squashed by `squash`); false if it cannot be swiped (one key,
    /// anything but letters, or more than [`MAX_KEYS`] keys). [`ideal_path`], inline. Lengths are
    /// only estimated here (max + 0.4·min, within 4%), which is all the gates need: most words
    /// go no further, and [`Keys::measure`] makes them exact for those that do.
    fn lay_out(&mut self, word: &[u8], squash: f32) -> bool {
        let (mut n, mut last, mut total) = (0, 0u8, 0.0);
        for &c in word {
            let c = c.wrapping_sub(b'a');
            if c >= 26 { return false }
            if c == last && n > 0 { continue }
            if n == MAX_KEYS { return false }
            last = c;
            let k = KEYS[c as usize];
            let at = [k[0], k[1] * squash];
            self.at[n] = at;
            if n > 0 {
                let (dx, dy) = ((at[0] - self.at[n - 1][0]).abs(), (at[1] - self.at[n - 1][1]).abs());
                let len = 0.960_4 * dx.max(dy) + 0.397_8 * dx.min(dy);
                self.len[n - 1] = len;
                total += len;
            }
            n += 1;
        }
        self.n = n;
        self.total = total;
        n >= 2
    }

    /// Exact lengths, and their inverses, from one inverse square root each.
    fn measure(&mut self) {
        let mut total = 0.0;
        for i in 0..self.n - 1 {
            let (dx, dy) = (self.at[i + 1][0] - self.at[i][0], self.at[i + 1][1] - self.at[i][1]);
            let d2 = dx * dx + dy * dy; // never 0: repeats are collapsed
            let mut y = f32::from_bits(0x5f37_5a86 - (d2.to_bits() >> 1));
            y *= 1.5 - 0.5 * d2 * y * y;
            y *= 1.5 - 0.5 * d2 * y * y;
            self.len[i] = d2 * y;
            self.inv[i] = y;
            total += d2 * y;
        }
        self.total = total;
    }

    /// The point halfway along.
    fn half_way(&self) -> [f32; 2] {
        let mut left = 0.5 * self.total;
        let last = self.n - 2;
        for i in 0..=last {
            if left <= self.len[i] || i == last {
                let t = (left * recip(self.len[i])).min(1.0);
                let (a, b) = (self.at[i], self.at[i + 1]);
                return [a[0] + t * (b[0] - a[0]), a[1] + t * (b[1] - a[1])];
            }
            left -= self.len[i];
        }
        self.at[self.n - 1]
    }

    /// The path at [`POINTS`] points, for the second look: evenly along the keys, then rounded.
    fn path(&self, passes: usize, w: &mut [[f32; 2]; POINTS]) {
        let step = self.total * const { 1.0 / (POINTS - 1) as f32 };
        let (mut j, mut into) = (0, 0.0);
        for i in 0..self.n - 1 {
            let (a, b) = (self.at[i], self.at[i + 1]);
            let end = into + self.len[i];
            while j < POINTS - 1 && j as f32 * step <= end {
                let t = (j as f32 * step - into) * self.inv[i];
                w[j] = [a[0] + t * (b[0] - a[0]), a[1] + t * (b[1] - a[1])];
                j += 1;
            }
            into = end;
        }
        for q in &mut w[j..] {
            *q = self.at[self.n - 1];
        }
        for _ in 0..passes {
            round_corners(w);
        }
    }

    /// The first look's sums, from the keys alone. The path's points, evenly spaced along it,
    /// fall on each segment as an arithmetic sequence p, p + δ, … p + (m − 1)·δ, whose Σ g·w comes
    /// from the trace's running sums ([`Quick`]) and whose own Σw, Σw² and steps are series: a few
    /// dozen flops a segment, however many points it has. Two passes (the path's own sums, then
    /// the trace's), each few enough sums to stay in the S3's sixteen float registers.
    fn quick_sums(&self, t: &Quick) -> Sums {
        let n = self.n;
        let step = self.total * const { 1.0 / (POINTS - 1) as f32 };
        let per_step = (POINTS - 1) as f32 * recip(self.total);
        // Each segment's first point and step, and its points' index range.
        let mut run = [[0.0f32; 4]; MAX_KEYS];
        let mut ends = [0u8; MAX_KEYS + 1];
        let (mut mx, mut my, mut xx, mut yy, mut dxx, mut dyy) = (0.0, 0.0, 0.0, 0.0, 0.0, 0.0);
        let (mut b, mut into, mut runs) = (0usize, 0.0, 0);
        let mut last = [0.0f32; 2];
        for s in 0..n - 1 {
            let end = into + self.len[s];
            // Points j with j·step ≤ end are on this segment (the last takes the rest).
            let e = if s == n - 2 { POINTS } else { ((end * per_step) as usize + 1).min(POINTS) };
            if e > b {
                let (a, z, inv) = (self.at[s], self.at[s + 1], self.inv[s]);
                let u = [(z[0] - a[0]) * inv, (z[1] - a[1]) * inv];
                let off = b as f32 * step - into;
                let p = [a[0] + u[0] * off, a[1] + u[1] * off];
                let dl = [u[0] * step, u[1] * step];
                let cnt = (e - b) as f32;
                // Σj and Σj² for j = 0..m−1.
                let j1 = 0.5 * cnt * (cnt - 1.0);
                let j2 = j1 * (2.0 * cnt - 1.0) * (1.0 / 3.0);
                mx += cnt * p[0] + j1 * dl[0];
                my += cnt * p[1] + j1 * dl[1];
                xx += p[0] * (cnt * p[0] + 2.0 * j1 * dl[0]) + j2 * dl[0] * dl[0];
                yy += p[1] * (cnt * p[1] + 2.0 * j1 * dl[1]) + j2 * dl[1] * dl[1];
                dxx += (cnt - 1.0) * dl[0] * dl[0];
                dyy += (cnt - 1.0) * dl[1] * dl[1];
                if runs > 0 {
                    // The step across the corner, from the last segment's last point.
                    let (cx, cy) = (p[0] - last[0], p[1] - last[1]);
                    dxx += cx * cx;
                    dyy += cy * cy;
                }
                last = [p[0] + (cnt - 1.0) * dl[0], p[1] + (cnt - 1.0) * dl[1]];
                run[runs] = [p[0], p[1], dl[0], dl[1]];
                ends[runs] = b as u8;
                ends[runs + 1] = e as u8;
                runs += 1;
                b = e;
            }
            into = end;
        }
        let mut m = Sums::default();
        let (k2, inv_n) = (t.k * t.k, 1.0 / POINTS as f32);
        m.wxx = xx - mx * mx * inv_n + k2 * dxx;
        m.wyy = yy - my * my * inv_n + k2 * dyy;
        let ([mut s00, mut s01], [mut s10, mut s11]) = ([0.0f32; 2], [0.0f32; 2]);
        let (mut rx, mut ry) = (0.0f32, 0.0f32);
        for r in 0..runs {
            let (b, e) = (ends[r] as usize, ends[r + 1] as usize);
            let [px, py, dx, dy] = run[r];
            let (g0, g1, h0, h1) = (t.s0[e], t.s0[b], t.s1[e], t.s1[b]);
            let bf = b as f32;
            let a0 = [g0[0] - g1[0], g0[1] - g1[1]];
            let a1 = [h0[0] - h1[0] - bf * a0[0], h0[1] - h1[1] - bf * a0[1]];
            s00 += a0[0] * px + a1[0] * dx;
            s01 += a0[0] * py + a1[0] * dy;
            s10 += a0[1] * px + a1[1] * dx;
            s11 += a0[1] * py + a1[1] * dy;
            if t.c > 0.0 {
                let r0 = t.r[e][0] - t.r[b][0];
                let r1 = t.r[e][1] - t.r[b][1] - bf * r0;
                rx += r0 * px + r1 * dx;
                ry += r0 * py + r1 * dy;
            }
        }
        m.s = [[s00, s01], [s10, s11]];
        m.wxx -= t.c * rx * rx;
        m.wyy -= t.c * ry * ry;
        m.rw = [rx, ry];
        m
    }
}

/// The lexicon's lines, as [`str::lines`] but a plain byte scan: `lines` goes through a general
/// pattern searcher, which on the S3 costs more per word than the gate that follows it.
struct Lines<'a>(&'a str, usize);

impl<'a> Iterator for Lines<'a> {
    type Item = &'a str;

    fn next(&mut self) -> Option<&'a str> {
        let bytes = self.0.as_bytes();
        let start = self.1;
        if start >= bytes.len() { return None }
        let mut end = start;
        while end < bytes.len() && bytes[end] != b'\n' {
            end += 1;
        }
        self.1 = end + 1;
        let line = if end > start && bytes[end - 1] == b'\r' { start..end - 1 } else { start..end };
        // A newline is ASCII, so both ends are on character boundaries.
        Some(self.0.get(line).unwrap_or(""))
    }
}

/// The gates: cheap tests that drop most words before their sums are formed. Three points of the
/// trace, its start, its halfway point and its end, are a triangle that no turn, scale or shift
/// changes; its longest side, if long for the trace ([`GATE_REACH`] of its length), says where
/// the stroke went. A word whose same side is long too ([`GATE_KEYS`]) must point the same way,
/// within [`Decoder::gate`], and have its third point where the trace's is, within
/// [`Decoder::mid_gate`]; one whose same side is short for its length cannot have drawn it.
/// They are heuristics, not bounds, so they are loose.
struct Gate {
    on: bool,
    /// The side: from and to points (0 start, 1 halfway, 2 end).
    from: usize,
    to: usize,
    side: [f32; 2],
    /// The side's share of the trace's length.
    reach: f32,
    /// The third point relative to the side, as a complex ratio: (third − from) / side.
    z: [f32; 2],
    cos2: f32,
    tol2: f32,
    /// Start to end, when long enough to test on the first and last letters ([`Gate::ends_pass`]),
    /// whichever side is longest; and its cos² test like `cos2`.
    ends: Option<[f32; 2]>,
    ends_cos2: f32,
}

impl Gate {
    fn new(t: &Trace, angle: f32, tol: f32) -> Self {
        let along = t.d.iter().take(POINTS - 1).map(|q| sqrt(q[0] * q[0] + q[1] * q[1])).sum::<f32>() * recip(t.k.max(1e-9));
        let h = POINTS / 2;
        let pts = [t.p[0], [0.5 * (t.p[h - 1][0] + t.p[h][0]), 0.5 * (t.p[h - 1][1] + t.p[h][1])], t.p[POINTS - 1]];
        let mut best = (0, 2, 0.0);
        for (from, to) in [(0, 2), (0, 1), (1, 2)] {
            let (dx, dy) = (pts[to][0] - pts[from][0], pts[to][1] - pts[from][1]);
            let d2 = dx * dx + dy * dy;
            if d2 > best.2 * 1.0001 { best = (from, to, d2) }
        }
        let (from, to, side2) = best;
        let side = [pts[to][0] - pts[from][0], pts[to][1] - pts[from][1]];
        let third = pts[3 - from - to];
        let (mx, my) = (third[0] - pts[from][0], third[1] - pts[from][1]);
        let inv = recip(side2.max(1e-12));
        let reach = sqrt(side2) * recip(along.max(1e-9));
        let cos = sin_cos(angle.clamp(0.0, 90.0).to_radians())[1];
        let ends = [pts[2][0] - pts[0][0], pts[2][1] - pts[0][1]];
        let ends2 = ends[0] * ends[0] + ends[1] * ends[1];
        let ends_on = angle < 180.0 && ends2 >= GATE_REACH * GATE_REACH * along * along;
        Gate {
            on: angle < 180.0 && reach >= GATE_REACH,
            from,
            to,
            side,
            reach,
            z: [(mx * side[0] + my * side[1]) * inv, (my * side[0] - mx * side[1]) * inv],
            cos2: cos * cos * side2,
            tol2: tol * tol,
            ends: ends_on.then_some(ends),
            ends_cos2: cos * cos * ends2,
        }
    }

    /// Whether a side of a word, `e`, may be the trace's `side` (true if it is too short to tell).
    fn direction(e: [f32; 2], side: [f32; 2], cos2: f32) -> bool {
        let e2 = e[0] * e[0] + e[1] * e[1];
        if e2 < GATE_KEYS * GATE_KEYS { return true }
        let dot = e[0] * side[0] + e[1] * side[1];
        dot > 0.0 && dot * dot >= cos2 * e2
    }

    /// The direction test on the first and last letters alone, before the word is laid out,
    /// whenever the trace's ends are far enough apart.
    fn ends_pass(&self, word: &[u8], squash: f32) -> bool {
        let Some(ends) = self.ends else { return true };
        let (Some(&a), Some(&z)) = (word.first(), word.last()) else { return false };
        let (a, z) = (a.wrapping_sub(b'a') as usize, z.wrapping_sub(b'a') as usize);
        if a >= 26 || z >= 26 { return true }
        Self::direction([KEYS[z][0] - KEYS[a][0], (KEYS[z][1] - KEYS[a][1]) * squash], ends, self.ends_cos2)
    }

    fn passes(&self, k: &Keys) -> bool {
        let pts = [k.at[0], k.half_way(), k.at[k.n - 1]];
        let (from, third) = (pts[self.from], pts[3 - self.from - self.to]);
        let e = [pts[self.to][0] - from[0], pts[self.to][1] - from[1]];
        let e2 = e[0] * e[0] + e[1] * e[1];
        // A side this short for the word's length is not the long side the trace drew.
        if e2 * SHORT_SIDE * SHORT_SIDE < self.reach * self.reach * k.total * k.total { return false }
        if !Self::direction(e, self.side, self.cos2) { return false }
        if e2 < GATE_KEYS * GATE_KEYS { return true }
        let z = self.z;
        let (dx, dy) = (third[0] - from[0] - (z[0] * e[0] - z[1] * e[1]), third[1] - from[1] - (z[0] * e[1] + z[1] * e[0]));
        dx * dx + dy * dy <= self.tol2 * e2
    }
}

/// A word's side may be this many times shorter, for its length, than the trace's ([`Gate`]):
/// the squash allowance alone can make it 2¼ times.
const SHORT_SIDE: f32 = 3.0;

/// The location channel: the trace resampled where it is (the keyboard's frame, not normalized),
/// and how its points are weighed. Paths come laid out with rows squashed; `unsquash` undoes it.
struct Place {
    at: [[f32; 2]; POINTS],
    /// Each point's weight over the variance, the weights summing to 1: 1 in the middle, rising
    /// linearly to 1 + ends at both ends.
    weight: [f32; POINTS],
    /// The first look's: the start, the halfway point and the end, each weighed by what it stands
    /// for (a third of the points around it).
    marks: [[f32; 2]; 3],
    mark_weight: [f32; 3],
    tunnel: f32,
    gate2: f32,
    unsquash: f32,
}

impl Place {
    fn new(at: [[f32; 2]; POINTS], d: &Decoder, squash: f32) -> Self {
        let raw = |i: usize| 1.0 + d.location_ends.max(0.0) * (2.0 * i as f32 / (POINTS - 1) as f32 - 1.0).abs();
        let total: f32 = (0..POINTS).map(raw).sum();
        let per = recip(total * d.location_variance.max(1e-6));
        let weight = core::array::from_fn(|i| raw(i) * per);
        // A third of the points around each mark: what each stands for in the full sum.
        let third = |range: core::ops::Range<usize>| range.map(raw).sum::<f32>() * per;
        let h = POINTS / 2;
        let mid = [0.5 * (at[h - 1][0] + at[h][0]), 0.5 * (at[h - 1][1] + at[h][1])];
        Place {
            at,
            weight,
            marks: [at[0], mid, at[POINTS - 1]],
            mark_weight: [third(0..POINTS / 3), third(POINTS / 3..POINTS - POINTS / 3), third(POINTS - POINTS / 3..POINTS)],
            tunnel: d.location_tunnel.max(0.0),
            gate2: d.location_gate * d.location_gate,
            unsquash: recip(squash),
        }
    }

    /// The squared distance beyond the tunnel.
    fn excess(&self, dx: f32, dy: f32) -> f32 {
        let d2 = dx * dx + dy * dy;
        if d2 <= self.tunnel * self.tunnel { return 0.0 }
        let e = sqrt(d2) - self.tunnel;
        e * e
    }

    /// Whether the word's first and last keys are near enough the trace's ends ([`Decoder::location_gate`]).
    fn ends_pass(&self, word: &[u8]) -> bool {
        let (Some(&a), Some(&z)) = (word.first(), word.last()) else { return false };
        let (a, z) = (a.wrapping_sub(b'a') as usize, z.wrapping_sub(b'a') as usize);
        if a >= 26 || z >= 26 { return true }
        let near = |k: [f32; 2], p: [f32; 2]| (k[0] - p[0]) * (k[0] - p[0]) + (k[1] - p[1]) * (k[1] - p[1]) <= self.gate2;
        near(KEYS[a], self.marks[0]) && near(KEYS[z], self.marks[2])
    }

    /// The first look's location cost, from the word's ends and halfway point alone.
    fn quick(&self, k: &Keys) -> f32 {
        let u = self.unsquash;
        let (a, m, z) = (k.at[0], k.half_way(), k.at[k.n - 1]);
        let mut cost = 0.0;
        for ((p, q), w) in [a, m, z].iter().zip(&self.marks).zip(&self.mark_weight) {
            cost += w * self.excess(p[0] - q[0], p[1] * u - q[1]);
        }
        cost
    }

    /// The second look's: point by point against the word's path (rounded, rows squashed).
    #[inline(never)]
    fn cost(&self, w: &[[f32; 2]; POINTS], band: usize) -> f32 {
        let u = self.unsquash;
        if band == 0 {
            let mut cost = 0.0;
            for ((p, q), a) in w.iter().zip(&self.at).zip(&self.weight) {
                cost += a * self.excess(p[0] - q[0], p[1] * u - q[1]);
            }
            return cost;
        }
        const INF: f32 = f32::INFINITY;
        let mut prev = [INF; POINTS];
        let mut row = [INF; POINTS];
        for i in 0..POINTS {
            let lo = i.saturating_sub(band);
            let hi = (i + band).min(POINTS - 1);
            if lo > 0 { row[lo - 1] = INF }
            let (q, a) = (self.at[i], self.weight[i]);
            for j in lo..=hi {
                let cost = a * self.excess(w[j][0] - q[0], w[j][1] * u - q[1]);
                let before = if i == 0 {
                    if j == 0 { 0.0 } else { row[j - 1] }
                } else if j == 0 {
                    prev[0]
                } else {
                    prev[j].min(row[j - 1]).min(prev[j - 1])
                };
                row[j] = before + cost;
            }
            if hi + 1 < POINTS { row[hi + 1] = INF }
            prev = row;
        }
        prev[POINTS - 1]
    }
}

/// What the decoder expects of a person's imagined keyboard ([`Decoder::prior`]): a mean and a
/// σ each, learnt from the words they kept ([`Habits`]); nothing is ever calibrated.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Prior {
    /// ln(trace length / the word's path length in key widths): how big their keys are, in the trace's units.
    pub scale: [f32; 2],
    /// ln of their rows' pitch against their keys' width (the vertical squash).
    pub aspect: [f32; 2],
    /// How far their keyboard is turned, radians (anticlockwise).
    pub turn: [f32; 2],
}

/// How a word fitted a trace ([`Decoder::measure`]), as [`Prior`] counts it: its scale, and its
/// aspect and turn where the word's path shows them (not along one row; long enough to turn).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Fitted {
    pub scale: f32,
    pub aspect: Option<f32>,
    pub turn: Option<f32>,
}

/// A running mean and spread that forgets ([`HABIT_MEMORY`]): weighted Welford.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Running {
    w: f32,
    mean: f32,
    m2: f32,
}

impl Running {
    fn add(&mut self, x: f32) {
        let k = 1.0 - 1.0 / HABIT_MEMORY;
        self.w = self.w * k + 1.0;
        let d = x - self.mean;
        self.mean += d * recip(self.w);
        self.m2 = self.m2 * k + d * (x - self.mean);
    }

    /// The mean and the σ of the next value, once seen [`HABIT_WORDS`] times: the spread is shrunk
    /// towards `typical` (as if seen twice more), widened by the mean's own doubt, and floored.
    fn get(&self, typical: f32, floor: f32) -> Option<[f32; 2]> {
        if self.w < HABIT_WORDS { return None }
        let var = (self.m2 + 2.0 * typical * typical) * recip(self.w + 1.0);
        Some([self.mean, sqrt(var * (1.0 + recip(self.w))).max(floor)])
    }
}

/// Once a person's keyboard is known ([`Habits`]), a word whose size would be more than this
/// many σ off theirs is not even fitted.
pub const SCALE_GATE: f32 = 3.0;
/// Words remembered, about (an exponential forgetting: a person's keyboard drifts over a session).
pub const HABIT_MEMORY: f32 = 20.0;
/// Words kept before a habit is used.
pub const HABIT_WORDS: f32 = 2.0;

/// A person's imagined keyboard, learnt implicitly from the words they kept: how big, how squashed
/// and how turned it is. Before [`HABIT_WORDS`] words nothing is assumed; after, [`Habits::prior`]
/// narrows what the decoder allows and costs what strays from it, which mostly tells short words
/// of the same shape apart by their size (`we`, `to`, `op`). A few dozen bytes; no allocation.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Habits {
    scale: Running,
    aspect: Running,
    turn: Running,
}

impl Habits {
    /// A kept word's fit ([`Decoder::measure`]).
    pub fn learn(&mut self, f: &Fitted) {
        self.scale.add(f.scale);
        if let Some(a) = f.aspect { self.aspect.add(a) }
        if let Some(t) = f.turn { self.turn.add(t) }
    }

    /// Words learnt from (forgetting: at most about [`HABIT_MEMORY`]).
    pub fn words(&self) -> f32 { self.scale.w }

    /// What to expect, once something is known (each part on its own).
    pub fn prior(&self) -> Option<Prior> {
        let scale = self.scale.get(0.2, 0.08)?;
        Some(Prior {
            scale,
            aspect: self.aspect.get(0.15, 0.06).unwrap_or([0.0, f32::INFINITY]),
            turn: self.turn.get(0.09, 0.035).unwrap_or([0.0, f32::INFINITY]),
        })
    }
}

/// The trace as every word is compared with it: resampled where it is (`at`, for the location
/// channel), turned by the prior's turn and normalized (`t`), its length, and the fit's limits.
struct Prepared {
    at: [[f32; 2]; POINTS],
    times: [f32; POINTS],
    t: Trace,
    length: f32,
    squash: f32,
    ratio: [f32; 2],
    limit: [f32; 2],
    turn: f32,
}

/// −ln(e^−x + e^−cap): x while well under the cap, the cap well over it (both costs, ≥ 0).
fn soft_cap(x: f32, cap: f32) -> f32 {
    if !cap.is_finite() { return x }
    if x > cap + 9.0 { return cap }
    let (lo, hi) = if x < cap { (x, cap) } else { (cap, x) };
    lo - ln(1.0 + exp((lo - hi).max(-12.0)))
}

#[derive(Clone, Copy)]
struct Entry<'a> {
    word: &'a str,
    cost: f32,
    /// The first look's prior (frequency and size); the second look's, everything but its shape.
    prior: f32,
}

/// Inserts into a best-first list, dropping the worst if it is full; `len` is how much is used.
fn insert<'a>(list: &mut [Option<Entry<'a>>], len: &mut usize, e: Entry<'a>) {
    let n = *len;
    if n == list.len() && list[n - 1].is_some_and(|w| w.cost <= e.cost) { return }
    let mut i = n.min(list.len() - 1);
    while i > 0 && list[i - 1].is_some_and(|o| o.cost > e.cost) {
        list[i] = list[i - 1];
        i -= 1;
    }
    list[i] = Some(e);
    if n < list.len() { *len = n + 1 }
}

/// Decodes traces against a borrowed lexicon. The public fields are the tuning knobs; [`Decoder::new`]
/// sets them to values tuned on synthetic traces (`cargo run --release --example bench`).
#[derive(Clone, Debug)]
pub struct Decoder<'a> {
    lexicon: &'a str,
    /// Prior cost per e-fold of frequency rank: a word costs `freq_weight · ln(rank + 1)` before its
    /// shape is looked at (Zipf: likelihood ∝ 1/rank). Higher trusts the word list over the shape.
    pub freq_weight: f32,
    /// A word's shape costs `unexplained / shape_variance`, where unexplained is the share of the
    /// trace its best fit leaves (0 perfect, 1 nothing). Lower trusts the shape over frequency.
    pub shape_variance: f32,
    /// Then the second look's variance is this times the best word's unexplained share, within
    /// `variance_range`: a trace's own noise sets how far its shape is trusted. 0 keeps `shape_variance`.
    pub noise_share: f32,
    pub variance_range: [f32; 2],
    /// The vertical squash allowed, as [least, most] of the keyboard's height: wrists swinging an
    /// imaginary keyboard flatten its rows (0.5 is half height). Paths are laid out at the middle
    /// (geometric mean) and fitted within the range.
    pub y_squash: [f32; 2],
    /// The most the trace may be turned from level, in degrees, either way (at most 45).
    pub max_rotation: f32,
    /// Half-width of the trace's moving average, in samples (2 is 5 samples: 50 ms at 100 Hz).
    pub smoothing: usize,
    /// How many times that moving average is applied (1 a box, 3 nearly a Gaussian).
    pub smoothing_passes: usize,
    /// A trace shorter than this (along its length, in the trace's own units: key widths from the
    /// dongle, degrees from older ones) is a tap, not a swipe, and the lexicon's one-letter words
    /// come back, in frequency order.
    pub tap_length: f32,
    /// How many of the first look's best words get the second (raised to the out list's length,
    /// at most [`SHORTLIST`], which is also the most `decode` returns). Each costs a path, a fit
    /// and a warp: 128 is ~1.3 M of the ~11 M instructions a decode takes on the S3 (README), and
    /// 64 loses 1–3 points of accuracy.
    pub shortlist: usize,
    /// How far (in points of [`POINTS`]) warping may shift the trace against the path; 0 is none.
    pub warp_band: usize,
    /// How much where the stroke heads (its steps, point to next) counts beside where it is: 0 is
    /// points only. Points alone hardly see a small zigzag (`like` fitted `of`, a line).
    pub tangent_weight: f32,
    /// The same for the first look, whose paths' corners are not rounded (no closed form follows
    /// rounding cheaply), so where its steps disagree with a hand's most.
    pub quick_tangent_weight: f32,
    /// The gates' angle, in degrees: a word's side of the start–middle–end triangle must point
    /// within this of the trace's. On the start-to-end side it needs only the first and last
    /// letters, so it drops words before they are even laid out. 180 turns both gates off. They
    /// are heuristics, not bounds (README).
    pub gate: f32,
    /// The gates' place: the word's third corner of the triangle must be within this (times the
    /// side's length) of where the trace's is. INFINITY turns this one off.
    pub mid_gate: f32,
    /// Corner rounding of every word's path before it is compared, as the σ of a smoothing along
    /// the path in fractions of its length: a hand never stops dead on a key, it cuts the corner.
    pub rounding: f32,
    /// The trace is in the keyboard's own frame (key widths, keys at [`key_centre`]: a keyboard on
    /// screen), so where it runs counts too: SHARK2's location channel. Off, only shape counts.
    pub location: bool,
    /// The location channel's knobs: [`LOCATION_VARIANCE`], [`LOCATION_TUNNEL`], [`LOCATION_ENDS`],
    /// [`LOCATION_GATE`] (INFINITY turns the gate off) and [`LOCATION_WARP`] (0 is lockstep).
    pub location_variance: f32,
    pub location_tunnel: f32,
    pub location_ends: f32,
    pub location_gate: f32,
    pub location_warp: usize,
    /// The most location may cost a word, softly ([`Decoder::glanced`]); INFINITY is no cap.
    pub location_cap: f32,
    /// How freely a slow drift of the hand's keyboard (a velocity, over the stroke's time) is
    /// fitted along with each word: 0 not at all, towards 1 freely (a ridge: [`Trace::from_points`]).
    /// Eyes-free, the imagined keyboard wanders (and the gyro's bias with it), most in long words.
    pub drift: f32,
    /// What this person's keyboard is like ([`Habits::prior`]); None assumes nothing.
    pub prior: Option<Prior>,
    /// How much straying from the prior costs (1 is its likelihood as is; 0 only narrows the fit).
    pub habit_weight: f32,
}

impl<'a> Decoder<'a> {
    /// A decoder over `lexicon`: one word per line, most frequent first (a line with anything but
    /// letters is skipped). It is only borrowed, and read again on every decode.
    pub fn new(lexicon: &'a str) -> Self {
        Decoder {
            lexicon,
            freq_weight: 0.6,
            shape_variance: 0.02,
            noise_share: 0.2,
            variance_range: [0.01, 0.03],
            y_squash: [0.55, 1.7],
            max_rotation: 15.0,
            smoothing: 2,
            smoothing_passes: 2,
            tap_length: 0.15,
            shortlist: SHORTLIST,
            warp_band: 3,
            tangent_weight: 1.5,
            quick_tangent_weight: 1.0,
            gate: 60.0,
            mid_gate: 1.0,
            rounding: 0.04,
            location: false,
            location_variance: LOCATION_VARIANCE,
            location_tunnel: LOCATION_TUNNEL,
            location_ends: LOCATION_ENDS,
            location_gate: LOCATION_GATE,
            location_warp: LOCATION_WARP,
            location_cap: f32::INFINITY,
            drift: 0.6,
            prior: None,
            habit_weight: 0.5,
        }
    }

    /// A decoder for traces drawn over a keyboard on screen, in its frame ([`Decoder::location`]):
    /// key widths, x right from `q`'s centre, y up from the home row ([`KEYBOARD`]'s edges). The
    /// keyboard's shape is seen, so the fit allows less squash (0.8–1.2) and turn (8°); and the
    /// triangle gates are off, the location gate doing their work (they cost 1–4 points here).
    /// The hand steers a dot it sees, so tremor and drift matter less: lighter smoothing, no drift.
    pub fn on_screen(lexicon: &'a str) -> Self {
        Decoder {
            location: true,
            y_squash: [0.8, 1.2],
            max_rotation: 8.0,
            gate: 180.0,
            smoothing_passes: 1,
            rounding: 0.06,
            ..Self::new(lexicon)
        }
    }

    /// A decoder for a keyboard on screen that may not be looked at (the dongle's: eyes-free
    /// swipes are the point). The trace is in the keyboard's frame as for [`Decoder::on_screen`],
    /// but the fit and gates are [`Decoder::new`]'s, and where the trace runs is only a soft prior:
    /// it may have been drawn over the keyboard (the location channel as on screen) or anywhere
    /// (it says nothing), so a word's location costs −ln(e^−location + e^−cap), at most
    /// [`Decoder::location_cap`]. A trace over the keys a word's path takes still wins it the
    /// channel's full help; one drawn blind costs every word about the cap, and shape decides.
    /// The shape's variance stays fixed (a trace's own noise would set it against location).
    pub fn glanced(lexicon: &'a str) -> Self {
        Decoder { location: true, location_gate: f32::INFINITY, location_cap: LOCATION_CAP, noise_share: 0.0, ..Self::new(lexicon) }
    }

    /// Decodes a trace (x right, y up, any units, position and size; ~100 Hz) into `out`, best
    /// first, and returns how many it filled (the rest are set to `None`). A tap (see
    /// [`Decoder::tap_length`]) gives the one-letter words. No allocation: about 10 KB of stack.
    pub fn decode(&self, trace: &[[f32; 2]], out: &mut [Option<Candidate<'a>>]) -> usize {
        for o in out.iter_mut() {
            *o = None;
        }
        if out.is_empty() || trace.is_empty() { return 0 }
        let Some(p) = self.prepare(trace) else { return self.taps(out) };
        let Prepared { at, times, ref t, length, squash, ratio, limit, .. } = p;
        let sigma = self.rounding * (POINTS - 1) as f32;
        let passes = (2.0 * sigma * sigma + 0.5) as usize;
        let quick = Quick::new(t.p, self.quick_tangent_weight, &times, self.drift);
        let gate = Gate::new(t, self.gate, self.mid_gate);
        let per_shape = 1.0 / self.shape_variance;
        let place = self.location.then(|| Place::new(at, self, squash));
        let habit = self.prior.filter(|_| self.habit_weight > 0.0);
        // Each part's cost per unit², 0 where nothing is known (σ infinite).
        let per = |sigma: f32| if sigma.is_finite() && sigma > 0.0 { 0.5 * self.habit_weight * recip(sigma * sigma) } else { 0.0 };
        let (scale, per_scale) = habit.map_or((0.0, 0.0), |h| (h.scale[0], per(h.scale[1])));
        let per_aspect = habit.map_or(0.0, |h| per(h.aspect[1]));
        let per_turn = habit.map_or(0.0, |h| per(h.turn[1]));
        let log_length = ln_any(length);
        // A word whose size is further than SCALE_GATE σ off the person's isn't fitted.
        let scale_gate2 = habit.map_or(f32::INFINITY, |h| h.scale[1] * h.scale[1] * SCALE_GATE * SCALE_GATE);

        // First look: every word, from its keys.
        let size = self.shortlist.max(out.len()).clamp(1, SHORTLIST);
        let mut list: [Option<Entry<'a>>; SHORTLIST] = [None; SHORTLIST];
        let list = &mut list[..size];
        let mut used = 0;
        let mut k = Keys::new();
        for (rank, word) in Lines(self.lexicon, 0).enumerate() {
            let prior = self.freq_weight * ln(rank as f32 + 1.0);
            // The lexicon is in frequency order, so once the prior alone loses, every later word does.
            if used == size && list[size - 1].is_some_and(|e| e.cost <= prior) { break }
            if !gate.ends_pass(word.as_bytes(), squash) { continue }
            if place.as_ref().is_some_and(|p| !p.ends_pass(word.as_bytes())) { continue }
            if !k.lay_out(word.as_bytes(), squash) { continue }
            // Its size, from the layout's estimate of its length (within 4%), before the rest.
            if per_scale > 0.0 {
                let d = (log_length - ln_any(k.total) - scale).abs() - 0.05;
                if d > 0.0 && d * d > scale_gate2 { continue }
            }
            if gate.on && !gate.passes(&k) { continue }
            k.measure();
            // The prior's size: what this word's path would make the person's keys.
            let sized = if per_scale > 0.0 {
                let d = log_length - ln_any(k.total) - scale;
                if d * d > scale_gate2 { continue }
                per_scale * d * d
            } else { 0.0 };
            let prior = prior + sized;
            // Its size alone loses (or its prior did): not worth placing.
            if used == size && list[size - 1].is_some_and(|e| e.cost <= prior) { continue }
            let located = place.as_ref().map_or(0.0, |p| soft_cap(p.quick(&k), self.location_cap));
            // The most unexplained this word can have and still make the list.
            let worst = if used == size { list[size - 1].map_or(f32::INFINITY, |e| (e.cost - prior - located) * self.shape_variance) } else { f32::INFINITY };
            if worst <= 0.0 { continue }
            let Some(unexplained) = quick_unexplained(quick.inv_energy, &k.quick_sums(&quick), limit, ratio, worst) else { continue };
            insert(list, &mut used, Entry { word, cost: unexplained * per_shape + located + prior, prior });
        }

        // Second look: the shortlist, point by point and with warping.
        let mut w = [[0.0; 2]; POINTS];
        for e in list[..used].iter_mut().flatten() {
            if !k.lay_out(e.word.as_bytes(), squash) { continue }
            k.measure();
            k.path(passes, &mut w);
            let m = sums(t, &w);
            let f = fit(t.inv_energy, &m, limit, ratio);
            let shape = if self.warp_band > 0 { warped_distance(t, &w, &f, self.warp_band, m.rw) } else { f.unexplained };
            // The prior's aspect and turn (the path was laid out at its aspect, the trace turned by its turn).
            let habitual = if f.sx > 0.0 && f.sy > 0.0 {
                let a = ln_any(f.sy * recip(f.sx));
                per_aspect * a * a + per_turn * f.sin * f.sin
            } else { 0.0 };
            // The shape is costed once the shortlist's best is known: cost holds it till then.
            e.prior += place.as_ref().map_or(0.0, |p| soft_cap(p.cost(&w, self.location_warp), self.location_cap)) + habitual;
            e.cost = shape;
        }
        // The shape's variance: how badly even the best word fits says how noisy this trace is
        // (a clean one trusts its shape over the word list, a sloppy one less).
        let best = list[..used].iter().flatten().map(|e| e.cost).fold(f32::INFINITY, f32::min);
        let variance = if self.noise_share > 0.0 && best.is_finite() {
            (self.noise_share * best).clamp(self.variance_range[0], self.variance_range[1])
        } else { self.shape_variance };
        let per_shape = recip(variance);
        for e in list[..used].iter_mut().flatten() {
            e.cost = e.cost * per_shape + e.prior;
        }
        for i in 1..used {
            let mut j = i;
            while j > 0 && list[j - 1].unwrap().cost > list[j].unwrap().cost {
                list.swap(j - 1, j);
                j -= 1;
            }
        }
        let n = used.min(out.len());
        for (o, e) in out.iter_mut().zip(list[..n].iter().flatten()) {
            *o = Some(Candidate { word: e.word, score: e.cost });
        }
        n
    }

    /// The trace smoothed, resampled, turned by the prior's turn and normalized, and the fit's
    /// limits (narrowed to the prior's); None for a tap or a trace with no extent.
    // Not inlined: what it needs lives only while it runs.
    #[inline(never)]
    fn prepare(&self, trace: &[[f32; 2]]) -> Option<Prepared> {
        if trace.is_empty() { return None }
        let dense = Dense::new(trace, self.smoothing, self.smoothing_passes);
        let length = dense.length();
        if length < self.tap_length { return None }
        let mut at = [[0.0; 2]; POINTS];
        let mut times = [0.0; POINTS];
        resample_by(dense.n, |k| dense.at(k), length, &mut at, &mut times);
        let mut max_turn = self.max_rotation.clamp(0.0, 45.0).to_radians();
        let mut squash = sqrt(self.y_squash[0] * self.y_squash[1]);
        let mut ratio = [self.y_squash[0] / squash, self.y_squash[1] / squash];
        let mut turned = at;
        let mut turn = 0.0;
        if let Some(h) = self.prior {
            if h.turn[1].is_finite() {
                turn = h.turn[0].clamp(-0.8, 0.8);
                max_turn = max_turn.min((2.5 * h.turn[1]).max(0.05));
                let [s, c] = sin_cos(-turn);
                for q in turned.iter_mut() {
                    *q = [c * q[0] - s * q[1], s * q[0] + c * q[1]];
                }
            }
            if h.aspect[1].is_finite() {
                squash = exp(h.aspect[0].clamp(-1.0, 1.0));
                let r = exp((2.5 * h.aspect[1]).clamp(0.05, 0.7));
                ratio = [recip(r), r];
            }
        }
        let t = Trace::normalized(turned, self.tangent_weight, &times, self.drift)?;
        Some(Prepared { at, times, t, length, squash, ratio, limit: sin_cos(max_turn), turn })
    }

    /// How `word` fits `trace` as this decoder sees it: what [`Habits::learn`] takes from a word
    /// the person kept. None if the word can't be swiped or the trace is a tap.
    pub fn measure(&self, trace: &[[f32; 2]], word: &str) -> Option<Fitted> {
        let p = self.prepare(trace)?;
        let mut k = Keys::new();
        if !k.lay_out(word.as_bytes(), p.squash) { return None }
        k.measure();
        let sigma = self.rounding * (POINTS - 1) as f32;
        let mut w = [[0.0; 2]; POINTS];
        k.path((2.0 * sigma * sigma + 0.5) as usize, &mut w);
        let f = fit(p.t.inv_energy, &sums(&p.t, &w), p.limit, p.ratio);
        if f.sx <= 0.0 || f.sy <= 0.0 { return None }
        // A path along one row shows no aspect; one shorter than two keys shows little turn.
        let (mut lo, mut hi) = ([f32::INFINITY; 2], [f32::NEG_INFINITY; 2]);
        for q in &k.at[..k.n] {
            for a in 0..2 {
                lo[a] = lo[a].min(q[a]);
                hi[a] = hi[a].max(q[a]);
            }
        }
        let tall = hi[1] - lo[1] >= 0.9 * p.squash && hi[0] - lo[0] >= 0.9;
        Some(Fitted {
            scale: ln_any(p.length) - ln_any(k.total),
            aspect: tall.then(|| ln_any(p.squash) + ln_any(f.sy * recip(f.sx))),
            turn: (k.total >= 2.0).then(|| p.turn + f.sin),
        })
    }

    fn taps(&self, out: &mut [Option<Candidate<'a>>]) -> usize {
        let mut n = 0;
        for (rank, word) in Lines(self.lexicon, 0).enumerate() {
            if n == out.len() { break }
            if word.len() == 1 && key_centre(word.as_bytes()[0]).is_some() {
                out[n] = Some(Candidate { word, score: self.freq_weight * ln(rank as f32 + 1.0) });
                n += 1;
            }
        }
        n
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The first look's closed-form sums are the second look's, point by point, for an unrounded path.
    #[test]
    fn quick_sums_match_points() {
        let mut trace = [[0.0f32; 2]; 120];
        for (i, q) in trace.iter_mut().enumerate() {
            let a = i as f32 * 0.05;
            *q = [10.0 * sin_cos(a - 3.0)[1] + a, 6.0 * sin_cos(0.3 * a - 1.0)[0]];
        }
        let length = polyline_length(trace.len(), |i| trace[i]);
        let t = Trace::new(&trace, length, 1.0).unwrap();
        let times = core::array::from_fn(|i| (i * i) as f32 * 0.1);
        let t = Trace::from_points(t.p, 1.0, &times, 0.5);
        let quick = Quick::new(t.p, 1.0, &times, 0.5);
        let mut k = Keys::new();
        for word in ["the", "information", "we", "people", "qp", "zxcvbnm", "hello", "rebase"] {
            assert!(k.lay_out(word.as_bytes(), 0.7));
            k.measure();
            let q = k.quick_sums(&quick);
            let mut w = [[0.0; 2]; POINTS];
            k.path(0, &mut w);
            let e = sums(&t, &w);
            let close = |a: f32, b: f32| (a - b).abs() <= 1e-3 * (1.0 + a.abs().max(b.abs()));
            for r in 0..2 {
                for c in 0..2 {
                    assert!(close(q.s[r][c], e.s[r][c]), "{word}: s[{r}][{c}] {} vs {}", q.s[r][c], e.s[r][c]);
                }
            }
            assert!(close(q.wxx, e.wxx) && close(q.wyy, e.wyy), "{word}: energies {} {} vs {} {}", q.wxx, q.wyy, e.wxx, e.wyy);
            assert!(close(q.rw[0], e.rw[0]) && close(q.rw[1], e.rw[1]), "{word}: drift sums {:?} vs {:?}", q.rw, e.rw);
        }
    }

    #[test]
    fn fast_math() {
        for x in [1e-4f32, 0.01, 0.5, 1.0, 2.0, 7.3, 123.0, 1e5] {
            assert!((sqrt(x) - x.sqrt()).abs() <= 6e-6 * x.sqrt(), "sqrt {x}");
            assert!((recip(x) - 1.0 / x).abs() <= 1e-6 / x, "recip {x}");
            if x >= 1.0 { assert!((ln(x) - x.ln()).abs() <= 3e-4, "ln {x}") }
            assert!((ln_any(x) - x.ln()).abs() <= 3e-4, "ln_any {x}");
        }
        for x in [-12.0f32, -3.0, -0.5, 0.0, 0.7, 2.0] {
            assert!((exp(x) - x.exp()).abs() <= 2e-3 * x.exp() + 1e-6, "exp {x}");
        }
        // The soft cap: x well under the cap, the cap well over it, never more than either.
        assert!((soft_cap(0.5, 4.0) - 0.5).abs() < 0.03 && (soft_cap(20.0, 4.0) - 4.0).abs() < 1e-3);
        assert!(soft_cap(4.0, 4.0) < 4.0 && soft_cap(3.0, f32::INFINITY) == 3.0);
        for a in [-0.8f32, -0.26, 0.0, 0.1, 0.5] {
            let [s, c] = sin_cos(a);
            assert!((s - a.sin()).abs() < 1e-6 && (c - a.cos()).abs() < 1e-6, "sin_cos {a}");
        }
    }
}
