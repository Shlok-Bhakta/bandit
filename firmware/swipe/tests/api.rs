mod common;

use swipe::{ideal_path, key_centre, normalize, resample, Candidate, Decoder, LEXICON};

fn words<'a>(out: &[Option<Candidate<'a>>], n: usize) -> Vec<&'a str> { out[..n].iter().map(|c| c.unwrap().word).collect() }

/// A trace along a word's ideal path, as the band would give it: densely sampled, then moved,
/// scaled, turned and squashed (degrees, ~100 Hz).
fn drawn(word: &str, scale: f32, turn: f32, squash: f32, at: [f32; 2]) -> Vec<[f32; 2]> {
    let mut keys = [[0.0; 2]; 32];
    let n = ideal_path(word, &mut keys);
    let mut dense = vec![[0.0; 2]; 150];
    resample(&keys[..n], &mut dense);
    let (s, c) = turn.to_radians().sin_cos();
    dense
        .iter()
        .map(|p| {
            let (x, y) = (p[0] * scale, p[1] * scale * squash);
            [at[0] + c * x - s * y, at[1] + s * x + c * y]
        })
        .collect()
}

#[test]
fn keyboard_layout() {
    assert_eq!(key_centre(b'q'), Some([0.0, 1.0]));
    assert_eq!(key_centre(b'p'), Some([9.0, 1.0]));
    assert_eq!(key_centre(b'a'), Some([0.5, 0.0]));
    assert_eq!(key_centre(b'L'), Some([8.5, 0.0]));
    assert_eq!(key_centre(b'z'), Some([1.5, -1.0]));
    assert_eq!(key_centre(b'm'), Some([7.5, -1.0]));
    assert_eq!(key_centre(b'-'), None);
}

#[test]
fn ideal_paths_collapse_repeats() {
    let mut out = [[0.0; 2]; 8];
    assert_eq!(ideal_path("hello", &mut out), 4);
    assert_eq!(&out[..4], &[key_centre(b'h').unwrap(), key_centre(b'e').unwrap(), key_centre(b'l').unwrap(), key_centre(b'o').unwrap()]);
    assert_eq!(ideal_path("Hello", &mut out), 4);
    assert_eq!(ideal_path("can't", &mut out), 0);
    assert_eq!(ideal_path("", &mut out), 0);
    assert_eq!(ideal_path("abcdefghij", &mut out[..3]), 3);
}

#[test]
fn normalize_centres_and_scales() {
    let mut pts = [[10.0, 5.0], [14.0, 5.0], [14.0, 8.0]];
    let k = normalize(&mut pts);
    let (cx, cy) = pts.iter().fold((0.0, 0.0), |a, p| (a.0 + p[0], a.1 + p[1]));
    let r2: f32 = pts.iter().map(|p| p[0] * p[0] + p[1] * p[1]).sum::<f32>() / 3.0;
    assert!(cx.abs() < 1e-5 && cy.abs() < 1e-5);
    assert!((r2 - 1.0).abs() < 1e-4);
    assert!(k > 0.0);
    let mut same = [[3.0, 3.0]; 4];
    assert_eq!(normalize(&mut same), 0.0);
}

#[test]
fn resample_spaces_evenly() {
    let line = [[0.0, 0.0], [1.0, 0.0], [1.0, 3.0]];
    let mut out = [[0.0; 2]; 9];
    resample(&line, &mut out);
    assert_eq!(out[0], [0.0, 0.0]);
    assert_eq!(out[8], [1.0, 3.0]);
    for w in out.windows(2) {
        let d = ((w[1][0] - w[0][0]).powi(2) + (w[1][1] - w[0][1]).powi(2)).sqrt();
        assert!(d <= 0.5 + 1e-4, "{d}"); // 4 / 8, or less where a step cuts the corner
    }
}

#[test]
fn a_tap_gives_one_letter_words() {
    let d = Decoder::new(LEXICON);
    let mut out = [None; 4];
    let tap: Vec<[f32; 2]> = (0..25).map(|i| [3.0 + 0.002 * i as f32, -1.0]).collect();
    let n = d.decode(&tap, &mut out);
    assert_eq!(words(&out, n), ["a", "i"]);
    assert!(out[2].is_none() && out[3].is_none());
    assert!(out[0].unwrap().score <= out[1].unwrap().score);
    assert_eq!(d.decode(&[], &mut out), 0);
    assert_eq!(d.decode(&tap, &mut []), 0);
}

#[test]
fn clean_swipes_decode_whatever_their_size_turn_and_place() {
    let d = Decoder::new(LEXICON);
    for word in ["information", "people", "keyboard", "because", "through", "question", "refactor", "deploy"] {
        for (scale, turn, squash, at) in [(1.0, 0.0, 1.0, [0.0, 0.0]), (0.6, 12.0, 0.6, [-40.0, 7.0]), (4.0, -14.0, 0.8, [100.0, -30.0])] {
            let mut out = [None; 3];
            let n = d.decode(&drawn(word, scale, turn, squash, at), &mut out);
            assert!(n > 0);
            assert_eq!(out[0].unwrap().word, word, "{word} at scale {scale}, turn {turn}, squash {squash}: {:?}", words(&out, n));
        }
    }
}

#[test]
fn moving_or_scaling_a_trace_changes_nothing() {
    let mut d = Decoder::new(LEXICON);
    let mut rng = common::Rng::new(11);
    for word in ["the", "would", "people", "commit"] {
        let trace = common::synth(word, &mut rng, &common::LEVELS[1]);
        let moved: Vec<[f32; 2]> = trace.iter().map(|p| [p[0] * 3.0 - 70.0, p[1] * 3.0 + 12.0]).collect();
        let (mut a, mut b) = ([None; 5], [None; 5]);
        let (na, nb) = (d.decode(&trace, &mut a), d.decode(&moved, &mut b));
        assert_eq!(words(&a, na), words(&b, nb), "{word}");
        for (x, y) in a[..na].iter().zip(&b[..nb]) {
            assert!((x.unwrap().score - y.unwrap().score).abs() < 0.05 * (1.0 + x.unwrap().score.abs()));
        }
    }
}

#[test]
fn candidates_come_best_first_and_fill_the_out_list() {
    let d = Decoder::new(LEXICON);
    let mut rng = common::Rng::new(5);
    let trace = common::synth("there", &mut rng, &common::LEVELS[0]);
    let mut out = [None; 10];
    let n = d.decode(&trace, &mut out);
    assert_eq!(n, 10);
    for w in out.windows(2) {
        assert!(w[0].unwrap().score <= w[1].unwrap().score);
    }
    let mut long = [None; 200];
    let n = d.decode(&trace, &mut long);
    assert_eq!(n, swipe::SHORTLIST.min(200));
    assert!(long[n..].iter().all(Option::is_none));
}

#[test]
fn the_lexicon_is_clean() {
    let mut n = 0;
    for w in LEXICON.lines() {
        assert!(!w.is_empty() && w.bytes().all(|c| c.is_ascii_lowercase()), "{w:?}");
        assert!(w.len() > 1 || w == "a" || w == "i", "{w:?}");
        n += 1;
    }
    assert!(n > 9_900, "{n}");
    for w in ["git", "commit", "rebase", "async", "struct", "enum", "refactor", "deploy", "null", "bool", "json", "api", "repo", "branch"] {
        assert!(LEXICON.lines().any(|l| l == w), "{w} missing");
    }
}

/// A word's ideal path densely, in the keyboard's own frame (a keyboard on screen).
fn on_keys(word: &str) -> Vec<[f32; 2]> {
    let mut keys = [[0.0; 2]; 32];
    let n = ideal_path(word, &mut keys);
    let mut dense = vec![[0.0; 2]; 100];
    resample(&keys[..n], &mut dense);
    dense
}

#[test]
fn location_tells_apart_what_shape_cannot() {
    let (shape, located) = (Decoder::new(LEXICON), Decoder::on_screen(LEXICON));
    let mut shape_right = 0;
    // One row's two-key strokes, and near-twins: the same shape in different places.
    let list = ["we", "to", "op", "as", "up", "it", "or", "is", "of", "in", "on", "no", "go", "my", "be", "he"];
    for word in list {
        let trace = on_keys(word);
        let mut out = [None; 3];
        let n = located.decode(&trace, &mut out);
        assert_eq!(out[0].map(|c| c.word), Some(word), "{word}: {:?}", words(&out, n));
        let n = shape.decode(&trace, &mut out);
        if n > 0 && out[0].unwrap().word == word { shape_right += 1 }
    }
    assert!(shape_right < list.len(), "shape alone got them all: the test shows nothing");
}

#[test]
fn labels_go_with_the_next_trace() {
    let mut rng = common::Rng::new(3);
    let (a, b) = (common::synth_on_screen("people", &mut rng, &common::SCREEN_LEVELS[0]), common::synth_on_screen("the", &mut rng, &common::SCREEN_LEVELS[0]));
    let log = format!("I (1) x: SWIPE label: people\n{}{}I (2) x: SWIPE label: the\nI (3) x: SWIPE label: and\n", common::log_lines(&a), common::log_lines(&b));
    assert_eq!(common::logged_labels(&log), vec![Some("people"), None]);
}

/// The one real trace logged (eyes-on, over the Cardputer's keyboard) still reads and decodes.
#[test]
fn the_logged_trace_decodes() {
    let traces = common::logged_traces(include_str!("fixtures/loved-eyes-on.log"));
    assert_eq!(traces.len(), 1);
    assert_eq!(traces[0].len(), 388);
    let mut out = [None; 5];
    let n = Decoder::glanced(LEXICON).decode(&traces[0], &mut out);
    assert!(words(&out, n).contains(&"loved"), "{:?}", words(&out, n));
}

/// Kept words teach the decoder a person's keyboard: its size, squash and turn come out near
/// theirs, and the prior's σ shrinks.
#[test]
fn habits_learn_the_hand() {
    let mut d = Decoder::new(LEXICON);
    let mut rng = common::Rng::new(11);
    let hand = common::Hand { key: 1.2, aspect: 0.8, turn: 0.15, aim: 0.25, tremor: 0.03, tremor_hz: 10.0, speed: 6.0 };
    let mut habits = swipe::Habits::default();
    assert!(habits.prior().is_none());
    for w in ["people", "would", "there", "about", "think", "keyboard", "from", "your", "what", "which", "their", "after"] {
        let trace = common::synth_blind(w, &mut rng, &common::BLIND, &hand);
        d.prior = habits.prior();
        if let Some(f) = d.measure(&trace, w) { habits.learn(&f) }
    }
    let p = habits.prior().expect("learnt");
    // Trace units are on-screen key widths (3.5°): this hand's keys are 1.2° (ln ≈ −1.07), and
    // a trace runs a little longer than its path (hooks, overshoot).
    assert!((p.scale[0] - (1.2f32 / 3.5).ln()).abs() < 0.35 && p.scale[1] < 0.3, "{p:?}");
    assert!((p.aspect[0] - 0.8f32.ln()).abs() < 0.3, "{p:?}");
    assert!((p.turn[0] - 0.15).abs() < 0.12, "{p:?}");
}

#[test]
fn logged_traces_replay() {
    let d = Decoder::on_screen(LEXICON);
    let mut rng = common::Rng::new(9);
    let traces: Vec<_> = ["people", "keyboard", "the", "refactor"].iter().map(|w| common::synth_on_screen(w, &mut rng, &common::SCREEN_LEVELS[0])).collect();
    let log: String = traces.iter().map(|t| format!("I (1) bandit::controller: SWIPE: something else\n{}", common::log_lines(t))).collect();
    let back = common::logged_traces(&log);
    assert_eq!(back.len(), traces.len());
    for (logged, trace) in back.iter().zip(&traces) {
        assert_eq!(logged.len(), trace.len());
        let (mut a, mut b) = ([None; 3], [None; 3]);
        let (na, nb) = (d.decode(trace, &mut a), d.decode(logged, &mut b));
        assert_eq!(words(&a, na), words(&b, nb));
    }
}
