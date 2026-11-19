//! Top-1 and top-3 accuracy on synthetic swipes (tests/common: aim error, jitter, overshoot,
//! drift, rounded corners, uneven speed, then a random 5–40° size, ±15° turn, 0.5–1 squash and
//! position). The floors sit a few points under what the tuned decoder scores, so a change that
//! costs accuracy fails here; `cargo test --test accuracy -- --nocapture` prints the table. The
//! same over a keyboard on screen (`synth_on_screen`: the keyboard's own frame, offset, a little
//! turn and scale), shape alone and with the location channel.

mod common;

use common::{evaluate, evaluate_on_screen, test_words, Noise, DEV_WORDS, LEVELS, SCREEN_LEVELS};
use swipe::{Decoder, LEXICON};

const CLEAN: Noise = Noise { name: "none", aim: 0.0, jitter: 0.0, overshoot: 0.0, drift: 0.0, rounding: 0 };

/// Floors (top-1, top-3), per level, for the 300 most common words and the rarer sample. Since
/// the blind work (BENCH.md) the decoder trusts the word list more on a noisy trace, which costs
/// these rarer words 5-9 points at low and medium noise (this model has no tremor or wander).
const FLOORS: [(&str, [f32; 2], [f32; 2]); 4] = [
    ("none", [0.77, 0.88], [0.77, 0.86]),
    ("low", [0.64, 0.81], [0.55, 0.70]),
    ("medium", [0.47, 0.64], [0.39, 0.53]),
    ("high", [0.33, 0.51], [0.25, 0.40]),
];

#[test]
fn accuracy_floors() {
    let decoder = Decoder::new(LEXICON);
    let (common_words, rarer) = test_words(LEXICON);
    println!("{} common words, {} rarer, {} dev; top-1 / top-3 %", common_words.len(), rarer.len(), DEV_WORDS.len());
    println!("{:<8} {:>13} {:>13} {:>13}", "noise", "common", "rarer", "dev");
    let mut failed = Vec::new();
    for (j, level) in [CLEAN].iter().chain(LEVELS.iter()).enumerate() {
        let seed = 1000 + j as u64;
        let (a1, a3, _) = evaluate(&decoder, &common_words, level, seed);
        let (b1, b3, _) = evaluate(&decoder, &rarer, level, seed + 10);
        let (c1, c3, _) = evaluate(&decoder, &DEV_WORDS, level, seed + 20);
        println!(
            "{:<8} {:>5.1} / {:<5.1} {:>5.1} / {:<5.1} {:>5.1} / {:<5.1}",
            level.name, a1 * 100.0, a3 * 100.0, b1 * 100.0, b3 * 100.0, c1 * 100.0, c3 * 100.0
        );
        let (name, common_floor, rarer_floor) = FLOORS[j];
        assert_eq!(name, level.name);
        if a1 < common_floor[0] || a3 < common_floor[1] || b1 < rarer_floor[0] || b3 < rarer_floor[1] {
            failed.push(format!("{name}: common {a1:.3}/{a3:.3} (floor {common_floor:?}), rarer {b1:.3}/{b3:.3} (floor {rarer_floor:?})"));
        }
    }
    assert!(failed.is_empty(), "below the floors:\n{}", failed.join("\n"));
}

/// Floors (top-1, top-3) over a keyboard on screen with the location channel, per level.
const SCREEN_FLOORS: [(&str, [f32; 2], [f32; 2]); 3] = [
    ("low", [0.92, 0.97], [0.91, 0.96]),
    ("medium", [0.79, 0.90], [0.74, 0.90]),
    ("high", [0.56, 0.73], [0.50, 0.66]),
];

#[test]
fn on_screen_floors() {
    let (shape, located) = (Decoder::new(LEXICON), Decoder::on_screen(LEXICON));
    let (common_words, rarer) = test_words(LEXICON);
    println!("on screen: shape only -> with location; top-1 / top-3 %");
    println!("{:<8} {:>27} {:>27}", "noise", "common", "rarer");
    let mut failed = Vec::new();
    for (j, level) in SCREEN_LEVELS.iter().enumerate() {
        let seed = 2000 + j as u64;
        let (s1, s3, _) = evaluate_on_screen(&shape, &common_words, level, seed, 3);
        let (t1, t3, _) = evaluate_on_screen(&shape, &rarer, level, seed + 10, 3);
        let (a1, a3, _) = evaluate_on_screen(&located, &common_words, level, seed, 3);
        let (b1, b3, _) = evaluate_on_screen(&located, &rarer, level, seed + 10, 3);
        println!(
            "{:<8} {:>5.1}/{:<5.1} -> {:>5.1}/{:<5.1} {:>5.1}/{:<5.1} -> {:>5.1}/{:<5.1}",
            level.noise.name, s1 * 1e2, s3 * 1e2, a1 * 1e2, a3 * 1e2, t1 * 1e2, t3 * 1e2, b1 * 1e2, b3 * 1e2
        );
        let (name, common_floor, rarer_floor) = SCREEN_FLOORS[j];
        assert_eq!(name, level.noise.name);
        if a1 < common_floor[0] || a3 < common_floor[1] || b1 < rarer_floor[0] || b3 < rarer_floor[1] {
            failed.push(format!("{name}: common {a1:.3}/{a3:.3} (floor {common_floor:?}), rarer {b1:.3}/{b3:.3} (floor {rarer_floor:?})"));
        }
    }
    assert!(failed.is_empty(), "below the floors:\n{}", failed.join("\n"));
}
