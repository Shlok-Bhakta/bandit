//! Accuracy and speed on synthetic traces, for tuning: `cargo run --release --example bench`.
//! Knobs can be overridden from the environment (FREQ_WEIGHT=0.5 SHAPE_VARIANCE=0.02 ...);
//! MISSES=1 lists what was missed, TOPK=10 measures top-10 instead of top-3.

#[path = "../tests/common/mod.rs"]
mod common;

use std::time::Instant;

use common::{evaluate_k, synth, test_words, Noise, Rng, DEV_WORDS, LEVELS};
use swipe::{Decoder, LEXICON};

fn knob<T: std::str::FromStr>(name: &str, default: T) -> T {
    std::env::var(name).ok().and_then(|v| v.parse().ok()).unwrap_or(default)
}

fn main() {
    let mut d = Decoder::new(LEXICON);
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
    let show_misses = knob("MISSES", 0) != 0;
    let k = knob("TOPK", 3usize);
    let zero = Noise { name: "none", aim: 0.0, jitter: 0.0, overshoot: 0.0, drift: 0.0, rounding: 0 };

    let (common_words, rarer) = test_words(LEXICON);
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
        println!(
            "{:<8} {:>6.1}/{:<6.1} {:>6.1}/{:<6.1} {:>6.1}/{:<6.1}",
            level.name, a1 * 100.0, a3 * 100.0, b1 * 100.0, b3 * 100.0, c1 * 100.0, c3 * 100.0
        );
        if show_misses {
            for (w, got) in ma.iter().chain(&mb).chain(&mc) {
                println!("  {w:<12} -> {got:?}");
            }
        }
    }

    // Speed: decodes of medium traces of common words; also with the frequency break off, which is
    // the worst case (every word fully fitted).
    let words = LEXICON.lines().count();
    let mut rng = Rng::new(7);
    let traces: Vec<_> = common_words.iter().take(100).map(|w| synth(w, &mut rng, &LEVELS[1])).collect();
    let mut flat = Decoder::new(LEXICON);
    flat.freq_weight = 0.0;
    for (label, dec) in [("as tuned", &d), ("no frequency break", &flat)] {
        let mut out = [None; 5];
        let start = Instant::now();
        for _ in 0..5 {
            for t in &traces {
                std::hint::black_box(dec.decode(std::hint::black_box(t), &mut out));
            }
        }
        let per = start.elapsed().as_secs_f64() / (5 * traces.len()) as f64;
        println!(
            "{label}: {:.2} ms per decode, {:.0} ns per lexicon word ({words} words)",
            per * 1e3,
            per * 1e9 / words as f64
        );
    }
}
