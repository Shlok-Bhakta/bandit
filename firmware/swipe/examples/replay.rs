//! Replays the dongle's logged swipes through the decoder: `cargo run --release --example replay
//! -- dongle.log` (or the log on stdin). Each trace (its `SWIPE trace <i>:` lines) prints its best
//! words, and the log's own result line under it, for trying a retuned decoder on real swipes.
//! Traces are in the keyboard's frame (key widths: the keyboard on screen); AIR=1 decodes older
//! ones, in degrees over an imagined keyboard, by shape alone. Knobs as the bench's (LOC_VAR=...).

#[path = "../tests/common/mod.rs"]
mod common;

use std::io::Read;

use swipe::{Decoder, LEXICON};

fn knob<T: std::str::FromStr>(name: &str, default: T) -> T {
    std::env::var(name).ok().and_then(|v| v.parse().ok()).unwrap_or(default)
}

fn main() {
    let mut log = String::new();
    match std::env::args().nth(1) {
        Some(path) => log = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{path}: {e}")),
        None => {
            std::io::stdin().read_to_string(&mut log).expect("stdin");
        }
    }
    let mut d = if knob("AIR", 0) == 1 { Decoder::new(LEXICON) } else { Decoder::on_screen(LEXICON) };
    d.freq_weight = knob("FREQ_WEIGHT", d.freq_weight);
    d.shape_variance = knob("SHAPE_VARIANCE", d.shape_variance);
    d.location_variance = knob("LOC_VAR", d.location_variance);
    d.location_tunnel = knob("LOC_TUNNEL", d.location_tunnel);
    d.location_gate = knob("LOC_GATE", d.location_gate);
    // What the dongle made of each, in order: `SWIPE: <words> in <n> ms (<n> samples)`.
    let said: Vec<&str> = log.lines().filter_map(|l| l.split("SWIPE: ").nth(1)).filter(|r| r.contains(" ms (")).collect();
    for (i, trace) in common::logged_traces(&log).iter().enumerate() {
        let mut out = [None; 5];
        let n = d.decode(trace, &mut out);
        let words: Vec<String> = out[..n].iter().flatten().map(|c| format!("{} {:.1}", c.word, c.score)).collect();
        println!("#{i} ({} samples): {}", trace.len(), words.join(", "));
        if let Some(said) = said.get(i) {
            println!("    dongle: {said}");
        }
    }
}
