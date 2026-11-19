//! The blind-typing benchmark's floors (BENCH.md; tests/common/blind.rs): eyes-free swipes by
//! simulated people, each with their own small imagined keyboard, words drawn as people type them
//! (Zipf) and evenly over the lexicon. One seed of the benchmark's three, decoded as the dongle
//! does: `Decoder::new` learning the person's keyboard (`Habits`), and `Decoder::glanced` (the
//! keyboard on screen, not looked at). The floors sit a few points under what it scores, so a
//! change that costs blind accuracy fails here; `-- --nocapture` prints the table.

mod common;

use common::{blind_eval, swipeable, uniform_words, zipf_words, Adapting, Rng, Score, Typist, BLIND};
use swipe::{Decoder, LEXICON};

/// Floors (top-1, top-5) per decoder: Zipf-drawn words, then evenly drawn.
const FLOORS: [(&str, [f64; 2], [f64; 2]); 2] = [("new", [41.0, 59.0], [28.0, 48.0]), ("glanced", [40.0, 59.0], [28.0, 48.0])];

#[test]
fn blind_floors() {
    let words = swipeable(LEXICON);
    let freq = |n: usize, rng: &mut Rng| -> Vec<&'static str> { zipf_words(&words, n, rng) };
    let even = |n: usize, rng: &mut Rng| -> Vec<&'static str> { uniform_words(&words, n, rng) };
    let mut failed = Vec::new();
    println!("blind, 12 hands x 40 words; top-1 / top-3 / top-5 %, MRR");
    for (name, freq_floor, even_floor) in FLOORS {
        let decoder = if name == "new" { Decoder::new(LEXICON) } else { Decoder::glanced(LEXICON) };
        let mut typist = Adapting { decoder, habits: Default::default() };
        let score = |t: &mut dyn Typist<'static>, draw: &dyn Fn(usize, &mut Rng) -> Vec<&'static str>| -> Score { blind_eval(t, &BLIND, 9000, 12, 40, draw).0 };
        for (set, draw, floor) in [("freq", &freq as &dyn Fn(usize, &mut Rng) -> Vec<&'static str>, freq_floor), ("uniform", &even, even_floor)] {
            let s = score(&mut typist, draw);
            println!("{name:<8} {set:<8} {:>5.1} / {:>5.1} / {:>5.1}  {:.3}", s.pct(0), s.pct(1), s.pct(2), s.mrr());
            if s.pct(0) < floor[0] || s.pct(2) < floor[1] {
                failed.push(format!("{name} {set}: {:.1} / {:.1} (floor {floor:?})", s.pct(0), s.pct(2)));
            }
        }
    }
    assert!(failed.is_empty(), "below the floors:\n{}", failed.join("\n"));
}
