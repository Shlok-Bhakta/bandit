//! Replays the dongle's logged swipes through the decoder: `cargo run --release --example replay
//! -- dongle.log` (or the log on stdin). Each trace (its `SWIPE trace <i>:` lines) prints its best
//! words, and the log's own result line under it, for trying a retuned decoder on real swipes.
//!
//! Labelled logs (the Cardputer's swipe lab, W: a `SWIPE label: <word>` line before each trace)
//! are the second metric: top-1/3/5 and MRR over the labelled traces, by word length, as the
//! blind benchmark counts them (BENCH.md), with the person's keyboard learnt as they went (each
//! trace's label is the word kept). DECODER=blind (the default for labelled logs: the lab hides
//! the keyboard), glanced (the dongle's over its keyboard, the default otherwise), on_screen, or
//! before (0.22.9's on-screen decoder); LEARN=0 learns nothing. Knobs as the bench's (LOC_VAR=...).

#[path = "../tests/common/mod.rs"]
mod common;

use std::io::Read;
use std::time::Instant;

use common::{Score, LENGTHS};
use swipe::{Decoder, Habits, LEXICON};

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
    let traces = common::logged_traces(&log);
    let labels = common::logged_labels(&log);
    let labelled = labels.iter().any(Option::is_some);
    let which = std::env::var("DECODER").unwrap_or_else(|_| if labelled { "blind" } else { "glanced" }.into());
    let mut d = match which.as_str() {
        "blind" => Decoder::new(LEXICON),
        "glanced" => Decoder::glanced(LEXICON),
        "on_screen" => Decoder::on_screen(LEXICON),
        "before" => {
            let mut d = Decoder::on_screen(LEXICON);
            (d.shape_variance, d.smoothing, d.smoothing_passes, d.tap_length, d.rounding, d.drift) = (0.01, 2, 1, 0.3, 0.06, 0.0);
            d
        }
        other => panic!("DECODER={other}: blind, glanced, on_screen or before"),
    };
    d.freq_weight = knob("FREQ_WEIGHT", d.freq_weight);
    d.shape_variance = knob("SHAPE_VARIANCE", d.shape_variance);
    d.smoothing = knob("SMOOTHING", d.smoothing);
    d.drift = knob("DRIFT", d.drift);
    d.habit_weight = knob("HABIT", d.habit_weight);
    d.location_variance = knob("LOC_VAR", d.location_variance);
    d.location_tunnel = knob("LOC_TUNNEL", d.location_tunnel);
    d.location_gate = knob("LOC_GATE", d.location_gate);
    d.location_cap = knob("LOC_CAP", d.location_cap);
    let learn = knob("LEARN", 1) != 0;
    // REPEAT=50 times each decode that often (warm), for the host's speed.
    let repeat = knob("REPEAT", 1usize).max(1);
    // What the dongle made of each, in order: `SWIPE: <words> in <n> ms (<n> samples)`.
    let said: Vec<&str> = log.lines().filter_map(|l| l.split("SWIPE: ").nth(1)).filter(|r| r.contains(" ms (")).collect();
    let (mut all, mut by_len) = (Score::default(), [Score::default(); 5]);
    let mut habits = Habits::default();
    let mut spent = 0.0;
    println!("{} traces, {} labelled; decoder {which}", traces.len(), labels.iter().flatten().count());
    for (i, trace) in traces.iter().enumerate() {
        d.prior = if learn { habits.prior() } else { None };
        let mut out = [None; 10];
        let started = Instant::now();
        let mut n = 0;
        for _ in 0..repeat {
            n = d.decode(std::hint::black_box(trace), &mut out);
        }
        spent += started.elapsed().as_secs_f64() / repeat as f64;
        let words: Vec<&str> = out[..n].iter().flatten().map(|c| c.word).collect();
        let shown: Vec<String> = out[..n.min(5)].iter().flatten().map(|c| format!("{} {:.1}", c.word, c.score)).collect();
        let label = labels.get(i).copied().flatten();
        let mark = match label {
            Some(w) => {
                let rank = words.iter().position(|g| *g == w);
                all.add(rank);
                if let Some(b) = LENGTHS.iter().position(|&(_, lo, hi)| (lo..=hi).contains(&w.len())) { by_len[b].add(rank) }
                if learn {
                    if let Some(f) = d.measure(trace, w) { habits.learn(&f) }
                }
                match rank { Some(0) => format!("  [{w}: ok]"), Some(r) => format!("  [{w}: #{}]", r + 1), None => format!("  [{w}: missed]") }
            }
            None => String::new(),
        };
        println!("#{i} ({} samples): {}{mark}", trace.len(), shown.join(", "));
        if let Some(said) = said.get(i) {
            println!("    dongle: {said}");
        }
    }
    if !traces.is_empty() {
        println!("host: {:.2} ms per decode", spent * 1e3 / traces.len() as f64);
    }
    if all.n > 0 {
        let lens: Vec<String> = LENGTHS.iter().zip(&by_len).filter(|(_, s)| s.n > 0).map(|((l, ..), s)| format!("{l}:{:.0}% of {}", s.pct(0), s.n)).collect();
        println!("labelled: {} traces: top-1 {:.1}% top-3 {:.1}% top-5 {:.1}% MRR {:.3}; by length {}",
                 all.n, all.pct(0), all.pct(1), all.pct(2), all.mrr(), lens.join(", "));
    }
}
