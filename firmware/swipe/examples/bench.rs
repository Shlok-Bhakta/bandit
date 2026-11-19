//! Accuracy and speed on synthetic traces, for tuning: `cargo run --release --example bench`.
//! Knobs can be overridden from the environment (FREQ_WEIGHT=0.5 SHAPE_VARIANCE=0.02 ...);
//! MISSES=1 lists what was missed, TOPK=10 measures top-10 instead of top-3. Two tables: traces
//! over an imaginary keyboard (shape only), then over one on screen (shape alone, and with the
//! location channel: LOC_VAR, LOC_TUNNEL, LOC_ENDS, LOC_GATE); ONLY=air or ONLY=screen runs one.

#[path = "../tests/common/mod.rs"]
mod common;

use std::time::Instant;

use common::{evaluate_k, evaluate_on_screen, synth, synth_on_screen, test_words, Noise, Rng, DEV_WORDS, LEVELS, SCREEN_LEVELS};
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
    d.smoothing_passes = knob("PASSES", d.smoothing_passes);
    d.drift = knob("DRIFT", d.drift);
    d.noise_share = knob("NOISE", d.noise_share);
    d.variance_range = [knob("VAR_LO", d.variance_range[0]), knob("VAR_HI", d.variance_range[1])];
    d
}

fn speed(label: &str, dec: &Decoder<'_>, traces: &[Vec<[f32; 2]>]) {
    let words = LEXICON.lines().count();
    let mut out = [None; 5];
    let start = Instant::now();
    for _ in 0..5 {
        for t in traces {
            std::hint::black_box(dec.decode(std::hint::black_box(t), &mut out));
        }
    }
    let per = start.elapsed().as_secs_f64() / (5 * traces.len()) as f64;
    println!("{label}: {:.2} ms per decode, {:.0} ns per lexicon word ({words} words)", per * 1e3, per * 1e9 / words as f64);
}

fn main() {
    let only = std::env::var("ONLY").unwrap_or_default();
    let show_misses = knob("MISSES", 0) != 0;
    let k = knob("TOPK", 3usize);
    let zero = Noise { name: "none", aim: 0.0, jitter: 0.0, overshoot: 0.0, drift: 0.0, rounding: 0 };
    let (common_words, rarer) = test_words(LEXICON);
    let row = |name: &str, r: [(f32, f32); 3]| {
        println!("{:<8} {:>6.1}/{:<6.1} {:>6.1}/{:<6.1} {:>6.1}/{:<6.1}", name, r[0].0 * 1e2, r[0].1 * 1e2, r[1].0 * 1e2, r[1].1 * 1e2, r[2].0 * 1e2, r[2].1 * 1e2);
    };
    let misses = |m: &[Vec<(String, Vec<&str>)>]| {
        if show_misses {
            for (w, got) in m.iter().flatten() {
                println!("  {w:<12} -> {got:?}");
            }
        }
    };

    let d = knobs(Decoder::new(LEXICON));
    if only != "screen" {
        println!("imaginary keyboard (shape only)");
        println!("{:<8} {:>14} {:>14} {:>14}   (top-1/top-{k} %)", "noise", "top-300", "rarer", "dev");
        let mut levels: Vec<Noise> = [zero].into_iter().chain(LEVELS).collect();
        // LEVEL=aim,jitter,overshoot,drift,rounding measures that one instead.
        if let Ok(v) = std::env::var("LEVEL") {
            let f: Vec<f32> = v.split(',').map(|x| x.parse().unwrap()).collect();
            levels = vec![Noise { name: "custom", aim: f[0], jitter: f[1], overshoot: f[2], drift: f[3], rounding: f[4] as usize }];
        }
        for (j, level) in levels.iter().enumerate() {
            let seed = 1000 + j as u64;
            let (a1, a3, ma) = evaluate_k(&d, &common_words, level, seed, k);
            let (b1, b3, mb) = evaluate_k(&d, &rarer, level, seed + 10, k);
            let (c1, c3, mc) = evaluate_k(&d, &DEV_WORDS, level, seed + 20, k);
            row(level.name, [(a1, a3), (b1, b3), (c1, c3)]);
            misses(&[ma, mb, mc]);
        }
    }

    let located = knobs(Decoder::on_screen(LEXICON));
    if only != "air" {
        println!("keyboard on screen: shape only | with location");
        for (label, dec) in [("shape", &d), ("location", &located)] {
            println!("{label}");
            for (j, level) in SCREEN_LEVELS.iter().enumerate() {
                let seed = 2000 + j as u64;
                let (a1, a3, ma) = evaluate_on_screen(dec, &common_words, level, seed, k);
                let (b1, b3, mb) = evaluate_on_screen(dec, &rarer, level, seed + 10, k);
                let (c1, c3, mc) = evaluate_on_screen(dec, &DEV_WORDS, level, seed + 20, k);
                row(level.noise.name, [(a1, a3), (b1, b3), (c1, c3)]);
                if label == "location" { misses(&[ma, mb, mc]); }
            }
        }
    }

    // Speed: decodes of medium traces of common words; also with the frequency break off, which is
    // the worst case (every word fully fitted).
    let mut rng = Rng::new(7);
    let traces: Vec<_> = common_words.iter().take(100).map(|w| synth(w, &mut rng, &LEVELS[1])).collect();
    let on_screen: Vec<_> = common_words.iter().take(100).map(|w| synth_on_screen(w, &mut rng, &SCREEN_LEVELS[1])).collect();
    let mut flat = Decoder::new(LEXICON);
    flat.freq_weight = 0.0;
    let mut flat_located = located.clone();
    flat_located.freq_weight = 0.0;
    speed("as tuned", &d, &traces);
    speed("no frequency break", &flat, &traces);
    speed("on screen, with location", &located, &on_screen);
    speed("on screen, no frequency break", &flat_located, &on_screen);
}
