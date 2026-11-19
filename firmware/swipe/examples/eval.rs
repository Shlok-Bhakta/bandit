//! The blind-typing benchmark (BENCH.md): `cargo run --release --example eval`. Eyes-free swipes
//! (tests/common/blind.rs: small, at an unknown scale, aspect and turn, tremor, gyro noise and
//! drift, skipped moves, hooks) by simulated people, each swiping a session of words drawn as
//! people type them (Zipf) and evenly over the lexicon, several seeds; top-1/3/5 and MRR, by word
//! length too. Then the eyes-on numbers (over the keyboard on screen) it must not lose, and speed.
//! SEEDS=, HANDS=, WORDS= size it; ONLY=blind|speed|sure|screen runs one part (sure: how often the
//! best word's margin is right, for the dongle's haptic); MISSES=1 lists misses; TYPISTS= picks
//! decoders (shipped, before, now, adapt, glanced, knobs: Decoder::new with the bench's knobs);
//! SET="aim=0.1,0.2 bias=0" overrides the noise model's fields, for exploring it.

#[path = "../tests/common/mod.rs"]
mod common;

use std::time::Instant;

use common::*;
use swipe::{Decoder, LEXICON};

fn knob<T: std::str::FromStr>(name: &str, default: T) -> T {
    std::env::var(name).ok().and_then(|v| v.parse().ok()).unwrap_or(default)
}

fn knobs(mut d: Decoder<'_>) -> Decoder<'_> {
    d.freq_weight = knob("FREQ_WEIGHT", d.freq_weight);
    d.shape_variance = knob("SHAPE_VARIANCE", d.shape_variance);
    d.y_squash = [knob("SQUASH_LO", d.y_squash[0]), knob("SQUASH_HI", d.y_squash[1])];
    d.max_rotation = knob("MAX_ROTATION", d.max_rotation);
    d.smoothing = knob("SMOOTHING", d.smoothing);
    d.smoothing_passes = knob("PASSES", d.smoothing_passes);
    d.shortlist = knob("SHORTLIST", d.shortlist);
    d.warp_band = knob("WARP_BAND", d.warp_band);
    d.tangent_weight = knob("TANGENT", d.tangent_weight);
    d.quick_tangent_weight = knob("QTANGENT", d.quick_tangent_weight);
    d.gate = knob("GATE", d.gate);
    d.mid_gate = knob("MID_GATE", d.mid_gate);
    d.tap_length = knob("TAP", d.tap_length);
    d.rounding = knob("ROUNDING", d.rounding);
    d.location_variance = knob("LOC_VAR", d.location_variance);
    d.location_tunnel = knob("LOC_TUNNEL", d.location_tunnel);
    d.location_ends = knob("LOC_ENDS", d.location_ends);
    d.location_gate = knob("LOC_GATE", d.location_gate);
    d.location_warp = knob("LOC_WARP", d.location_warp);
    d.location_cap = knob("LOC_CAP", d.location_cap);
    d.habit_weight = knob("HABIT", d.habit_weight);
    d.drift = knob("DRIFT", d.drift);
    d.noise_share = knob("NOISE", d.noise_share);
    d.variance_range = [knob("VAR_LO", d.variance_range[0]), knob("VAR_HI", d.variance_range[1])];
    d
}

/// `Decoder::new` as it was before the blind work (0.22.9): the baseline BENCH.md ratchets from.
fn before(mut d: Decoder<'_>) -> Decoder<'_> {
    d.shape_variance = 0.01;
    d.y_squash = [0.5, 1.1];
    d.smoothing = 2;
    d.smoothing_passes = 1;
    d.tap_length = 0.3;
    d.mid_gate = 0.5;
    d.rounding = 0.06;
    d.drift = 0.0;
    d.noise_share = 0.0;
    d
}

/// `Decoder::on_screen` as it was then.
fn before_on_screen(lexicon: &str) -> Decoder<'_> {
    let mut d = before(Decoder::on_screen(lexicon));
    (d.y_squash, d.max_rotation, d.gate) = ([0.8, 1.2], 8.0, 180.0);
    d
}

/// The decoder as it ran on the dongle before (0.22.9): over the Cardputer's keyboard, the dot
/// (and so the trace) held at its edges, decoded with the location channel.
struct Shipped<'d, 'a>(&'d Decoder<'a>);

impl<'a> Typist<'a> for Shipped<'_, 'a> {
    fn decode(&mut self, trace: &[[f32; 2]]) -> Vec<&'a str> {
        let [lo, hi] = swipe::KEYBOARD;
        let mut at = trace[0];
        let held: Vec<[f32; 2]> = std::iter::once(at).chain(trace.windows(2).map(|w| {
            at = [(at[0] + w[1][0] - w[0][0]).clamp(lo[0], hi[0]), (at[1] + w[1][1] - w[0][1]).clamp(lo[1], hi[1])];
            at
        })).collect();
        Plain(self.0).decode(&held)
    }
}

/// A level with fields overridden from `SET="tremor=0,0 bias=0 aim=0.1,0.2"` (exploring the model).
fn overridden(mut l: Blind) -> Blind {
    let set = std::env::var("SET").unwrap_or_default();
    for kv in set.split([' ', ';']).filter(|s| !s.is_empty()) {
        let (k, v) = kv.split_once('=').expect("SET: name=value");
        let f: Vec<f32> = v.split(',').map(|x| x.parse().unwrap()).collect();
        let pair = || [f[0], *f.get(1).unwrap_or(&f[0])];
        match k {
            "span" => l.span = pair(), "aspect" => l.aspect = pair(), "turn" => l.turn = f[0],
            "wander" => l.wander = [f[0], f[1], f[2]], "aim" => l.aim = pair(), "tremor" => l.tremor = pair(),
            "gyro" => l.gyro_noise = f[0], "bias" => l.bias = f[0], "wrate" => l.wander_rate = f[0],
            "hook" => l.hook = f[0], "miss" => l.miss_small = f[0], "over" => l.overshoot = f[0],
            "round" => l.rounding = f[0] as usize, "speed" => l.speed = pair(), "gap" => l.gap = f[0],
            _ => panic!("SET: no field {k}"),
        }
    }
    l
}

fn main() {
    let only = std::env::var("ONLY").unwrap_or_default();
    let (seeds, hands, per_hand) = (knob("SEEDS", 3u64), knob("HANDS", 12usize), knob("WORDS", 40usize));
    let show_misses = knob("MISSES", 0) != 0;
    let typists = std::env::var("TYPISTS").unwrap_or_else(|_| "shipped,before,now,adapt,glanced".into());
    let words = swipeable(LEXICON);
    let freq = |n: usize, rng: &mut Rng| -> Vec<&'static str> { zipf_words(&words, n, rng) };
    let even = |n: usize, rng: &mut Rng| -> Vec<&'static str> { uniform_words(&words, n, rng) };
    type Draw<'f> = &'f dyn Fn(usize, &mut Rng) -> Vec<&'static str>;
    let (old, old_located) = (before(Decoder::new(LEXICON)), before_on_screen(LEXICON));
    let (shape, located) = (Decoder::new(LEXICON), Decoder::on_screen(LEXICON));
    let tuned = knobs(Decoder::new(LEXICON));

    let part = |name: &str| only.is_empty() || only == name;
    if part("blind") {
        println!("blind: {seeds} seeds x {hands} hands x {per_hand} words; top-1 / top-3 / top-5 %, MRR");
        for name in typists.split(',') {
            let mut typist: Box<dyn Typist<'static> + '_> = match name {
                "shipped" => Box::new(Shipped(&old_located)),
                "before" => Box::new(Plain(&old)),
                "now" => Box::new(Plain(&shape)),
                "knobs" => Box::new(Plain(&tuned)),
                "adapt" => Box::new(Adapting { decoder: tuned.clone(), habits: Default::default() }),
                // The dongle's: a keyboard on screen that may not be looked at, learning the hand.
                "glanced" => Box::new(Adapting { decoder: knobs(Decoder::glanced(LEXICON)), habits: Default::default() }),
                other => panic!("no typist {other}"),
            };
            println!("{name}");
            for level in [overridden(BLIND), overridden(SLOPPY)] {
                for (set, draw) in [("freq", &freq as Draw), ("uniform", &even as Draw)] {
                    let (mut all, mut by_len) = (Score::default(), [Score::default(); 5]);
                    let mut misses = Vec::new();
                    let started = Instant::now();
                    for s in 0..seeds {
                        let (a, l, m) = blind_eval(typist.as_mut(), &level, 9000 + 100 * s, hands, per_hand, draw);
                        all.merge(&a);
                        for (b, x) in by_len.iter_mut().zip(&l) { b.merge(x) }
                        misses.extend(m);
                    }
                    let ms = started.elapsed().as_secs_f64() * 1e3 / all.n as f64;
                    let lens: Vec<String> = LENGTHS.iter().zip(&by_len).map(|((l, ..), s)| format!("{l}:{:.0}", s.pct(0))).collect();
                    println!("  {:<7} {:<8} {:>5.1} / {:>5.1} / {:>5.1}  {:.3}   by length {}   found {:.0}%  ({ms:.2} ms)",
                             level.name, set, all.pct(0), all.pct(1), all.pct(2), all.mrr(), lens.join(" "), 100.0 * all.found as f64 / all.n as f64);
                    if show_misses && level.name == "blind" {
                        for (w, got) in misses.iter().take(60) { println!("      {w:<12} -> {got:?}") }
                    }
                }
            }
        }
    }

    if part("speed") {
        // Speed: blind traces of Zipf-drawn words, decoded as the dongle does (with a learnt prior:
        // it narrows the fit and the scale cost drops more words), against the old decoder.
        let mut rng = Rng::new(5);
        let hand = Hand::new(&mut rng, &BLIND);
        let traces: Vec<(&str, Vec<[f32; 2]>)> = zipf_words(&words, 200, &mut rng).into_iter().map(|w| (w, synth_blind(w, &mut rng, &BLIND, &hand))).collect();
        let mut habits = swipe::Habits::default();
        let learner = knobs(Decoder::new(LEXICON));
        for (w, t) in traces.iter().take(20) {
            if let Some(f) = learner.measure(t, w) { habits.learn(&f) }
        }
        let time = |d: &Decoder<'_>| {
            let mut out = [None; 5];
            let start = Instant::now();
            for _ in 0..3 {
                for (_, t) in &traces { std::hint::black_box(d.decode(std::hint::black_box(t), &mut out)); }
            }
            start.elapsed().as_secs_f64() * 1e3 / (3 * traces.len()) as f64
        };
        let warm = |mut d: Decoder<'static>| { d.prior = habits.prior(); d };
        let rows: [(&str, Decoder<'static>); 5] = [("before (shape)", old.clone()), ("before (on screen)", old_located.clone()),
            ("now (shape)", tuned.clone()), ("now (shape, learnt)", warm(tuned.clone())), ("glanced, learnt", warm(knobs(Decoder::glanced(LEXICON))))];
        // The one decode timed on the dongle (0.22.9's on-screen decoder, the logged trace in
        // tests/fixtures: 100 ms) took 0.80 ms here: the S3 is about 125 times slower than this host.
        println!("speed (blind traces; ms per decode: this host, and the S3 at 125x)");
        for (name, d) in rows {
            let ms = time(&d);
            println!("  {name:<22} {ms:.2}  ~{:.0} ms", ms * 125.0);
        }
    }

    if part("sure") {
        // Confidence, for the dongle's haptic: how often the best word beats the next by a
        // margin (nats), and how often it is right then and otherwise (glanced, learning).
        let mut rng = Rng::new(31);
        let mut d = knobs(Decoder::glanced(LEXICON));
        let mut seen: Vec<(f32, bool)> = Vec::new();
        for _ in 0..12 {
            let hand = Hand::new(&mut rng, &BLIND);
            let mut habits = swipe::Habits::default();
            for w in zipf_words(&words, 40, &mut rng) {
                let trace = synth_blind(w, &mut rng, &BLIND, &hand);
                d.prior = habits.prior();
                let mut out = [None; 5];
                let n = d.decode(&trace, &mut out);
                let got: Vec<_> = out[..n].iter().flatten().collect();
                if got.is_empty() { continue }
                let margin = got.get(1).map_or(f32::INFINITY, |c| c.score - got[0].score);
                seen.push((margin, got[0].word == w));
                if got.iter().any(|c| c.word == w) {
                    if let Some(f) = d.measure(&trace, w) { habits.learn(&f) }
                }
            }
        }
        println!("confidence (glanced, blind freq): margin  sure%  right when sure  right when not");
        for t in [0.5f32, 1.0, 1.5, 2.0, 3.0, 4.0] {
            let (sure, not): (Vec<_>, Vec<_>) = seen.iter().partition(|(m, _)| *m >= t);
            let right = |v: &[&(f32, bool)]| 100.0 * v.iter().filter(|(_, r)| *r).count() as f64 / v.len().max(1) as f64;
            println!("  {t:>4.1}   {:>5.1}   {:>5.1}   {:>5.1}", 100.0 * sure.len() as f64 / seen.len() as f64, right(&sure), right(&not));
        }
    }

    if part("screen") {
        // Eyes-on: over the keyboard on screen, as tests/accuracy.rs measures it.
        let (common_words, rarer) = test_words(LEXICON);
        let glanced = knobs(Decoder::glanced(LEXICON));
        // And as people type: Zipf-drawn words (a fixed draw).
        let zipf = zipf_words(&words, 600, &mut Rng::new(77));
        println!("eyes-on (over the keyboard on screen): top-1 / top-3 %");
        for (name, d) in [("before", &old_located), ("on_screen", &located), ("glanced", &glanced)] {
            println!("{name}");
            for (j, level) in SCREEN_LEVELS.iter().enumerate() {
                let seed = 2000 + j as u64;
                let (a1, a3, _) = evaluate_on_screen(d, &common_words, level, seed, 3);
                let (b1, b3, _) = evaluate_on_screen(d, &rarer, level, seed + 10, 3);
                let (c1, c3, _) = evaluate_on_screen(d, &zipf, level, seed + 20, 3);
                println!("  {:<7} common {:>5.1} / {:>5.1}   rarer {:>5.1} / {:>5.1}   freq {:>5.1} / {:>5.1}",
                         level.noise.name, a1 * 1e2, a3 * 1e2, b1 * 1e2, b3 * 1e2, c1 * 1e2, c3 * 1e2);
            }
        }
    }
}
