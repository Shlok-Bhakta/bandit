# swipe

Gesture typing for the band, as a proof of concept. While a pinch is held, the wrist draws a word
in the air as if swiping on an imaginary phone QWERTY keyboard. On release, `decode` turns the
gyro trace into the words it most likely was. The crate is pure Rust, `no_std`, with no
dependencies and no allocation.

```rust
let decoder = swipe::Decoder::new(swipe::LEXICON);    // borrows the lexicon (it can stay in flash)
let mut out = [None; 5];
let n = decoder.decode(&trace, &mut out);             // trace: &[[f32; 2]], x right, y up, ~100 Hz
for c in out[..n].iter().flatten() {
    println!("{} {}", c.word, c.score);               // best first; score is a cost: LOWER is better
}
```

`Candidate::score` is a negative log-likelihood up to a constant. Lower is better, and gaps mean
something: a gap of 1 is a factor of e. `ideal_path` gives a word's key centres, for drawing it
on a screen. `normalize` and `resample` are the helpers the decoder uses on traces.

**With a keyboard on screen** (the dongle's Cardputer draws one, and a dot the wrist moves over
it), `Decoder::on_screen` takes the trace in the keyboard's own frame: key widths, x right from
`q`'s centre, y up from the home row (`key_centre`; `KEYBOARD` is its edges). Then where the trace
runs counts as well as its shape: SHARK2's location channel (below).

## How it works

Over an imaginary keyboard the trace's position and size carry no information; only its shape
does (steps 1–5). Over one on screen, its position does too (step 6).

1. **Trace preparation.** The trace is smoothed (a 5-sample moving average) and resampled to 32
   points spaced evenly along its length. It is then centred and scaled to unit RMS radius.
2. **Fit.** A word's ideal path joins its key centres on a QWERTY grid: rows `qwertyuiop`,
   `asdfghjkl` offset by ½ key, `zxcvbnm` offset by 1½ keys. Repeated letters collapse, so
   `hello` is h-e-l-o. The path is fitted to the trace by least squares. The fit uses points and
   steps together (see the next item) and has a free scale, a rotation up to ±15°, and a vertical
   squash between 0.5 and 1.1. The best rotation comes in closed form, as the largest
   eigenvector of a 2×2 matrix. The cost is `unexplained/σ² + w·ln(rank+1)`: what the fit leaves
   unexplained, plus a Zipf prior from the lexicon's frequency order. This is SHARK2's shape
   channel with the location channel removed.
3. **Steps.** Comparing points alone misses small zigzags (`like` fitted `of`, a straight line).
   So the trace's steps (where the stroke heads) are fitted alongside its points.
4. **First look (every word).** Two gates drop most words cheaply. They compare a triangle that
   rotation and scale leave unchanged: the trace's start, middle and end against the word's. One
   gate needs only the first and last letters. The words that pass are fitted without building
   their path. Points spaced evenly along a straight segment form an arithmetic sequence, so
   every sum the fit needs comes per segment in closed form from running sums over the trace.
   The best unconstrained fit gives a lower bound on the cost, which drops most of those words
   before the constrained fit is solved.
5. **Second look (best 128).** The path is built point by point and its corners are rounded,
   since a hand never stops dead on a key. It is refitted and compared by banded dynamic time
   warping, which forgives an overshoot or a key missed along the path. The warping is worth
   about 25 points of top-1 accuracy over lockstep comparison.
6. **Location (`on_screen` only).** The trace is resampled where it is, not normalized, and each
   shortlisted word's path is laid on it as drawn: the cost is the mean squared distance between
   them beyond a 0.15-key tunnel (aiming is never exact), the ends weighing three times the
   middle (a stroke starts on its first key and stops on its last), over a variance of 0.15 key²,
   warped by up to 3 points as the shape is. It is added to the shape cost and the prior. In the
   first look it comes from the start, middle and end alone, and a word whose first or last key is
   over 2 keys from the trace's start or end is never laid out: that gate replaces the triangle
   gates, which cost accuracy here. The fit's squash is held to 0.8–1.2 and its turn to 8°, since
   the keyboard's shape is seen.

**Taps.** A trace shorter than `tap_length` (0.3, in the trace's own units: key widths from the
dongle) is a tap, not a swipe. It returns the lexicon's one-letter words (`a`, `i`) in frequency
order. Two-key words are swiped like any other.

## Accuracy (synthetic traces)

`cargo test --test accuracy -- --nocapture` prints this table. The test asserts floors a few
points below it.

Each trace is a word's ideal path drawn the way a wrist would draw it in the air (tests/common):

- **Aim error:** every key is missed by a Gaussian error (σ per axis, in key widths).
- **Overshoot:** a lead-in before the first key and a run-on past the last.
- **Corner rounding:** 1–3 Chaikin passes.
- **Uneven speed and sampling:** about 100 Hz with ±30% timing jitter.
- **Random placement:** a 5–40° keyboard width, ±15° rotation, a 0.5–1.0 vertical squash, and a
  random position.
- **Drift and jitter:** both added on top.

The noise levels are:

| level  | aim σ | jitter σ | overshoot | drift | rounding |
|--------|------:|---------:|----------:|------:|---------:|
| none   | 0     | 0        | 0         | 0     | 0        |
| low    | 0.15  | 0.02     | ≤ 0.2     | ≤ 0.2/s | 1      |
| medium | 0.30  | 0.04     | ≤ 0.4     | ≤ 0.5/s | 2      |
| high   | 0.45  | 0.07     | ≤ 0.6     | ≤ 1/s   | 3      |

The word sets are:

- **common:** the 300 most frequent swipeable words. Many are 2–3 letters, which is the hard case.
- **rarer:** every 12th word of ranks 300–3900 (299 words).
- **dev:** 30 developer words appended to the list, such as `rebase`, `mutex` and `refactor`.

Results are top-1 / top-3, in %:

| noise  | common      | rarer       | dev         |
|--------|-------------|-------------|-------------|
| none   | 82.7 / 93.0 | 80.9 / 91.3 | 80.0 / 86.7 |
| low    | 74.3 / 90.0 | 67.2 / 80.6 | 66.7 / 86.7 |
| medium | 54.7 / 71.3 | 47.5 / 62.9 | 56.7 / 66.7 |
| high   | 35.3 / 52.0 | 29.4 / 44.1 | 20.0 / 26.7 |

The "none" row is the ceiling set by ambiguity alone (over an imaginary keyboard). Words whose paths have the same shape
cannot be told apart without knowing where the keyboard is: all two-key words on one row (`we`,
`to`, `as`, `up`) are the same horizontal stroke, and `it`/`of`/`is`/`or` are nearly so. In those
cases the prior picks the more frequent word. How well real air-swiping matches any of these
levels is unknown until it is tried on the band. An imagined keyboard probably means more aim
error than "low".

### Over a keyboard on screen

`synth_on_screen` (tests/common) draws the same strokes in the keyboard's own frame. On top of
each level's aim error, jitter, overshoot and rounding, the whole stroke is offset (σ 0.1 / 0.2 /
0.3 keys), turned (up to 2 / 4 / 6°) and scaled (each axis up to 5 / 10 / 15%) about its start,
drifts up to 0.05 / 0.1 / 0.2 keys a second (the hand steers the dot it sees, so drift doesn't
pile up as over an imagined keyboard), and is held inside the keyboard's edges as the dongle holds
its dot. `cargo test --test accuracy -- --nocapture` prints both columns. Top-1 / top-3, in %,
shape alone (`Decoder::new`, as before) → with location (`Decoder::on_screen`):

| noise  | common                    | rarer                     | dev                       |
|--------|---------------------------|---------------------------|---------------------------|
| low    | 78.0 / 89.0 → 95.0 / 100  | 74.2 / 85.6 → 93.6 / 99.0 | 76.7 / 86.7 → 93.3 / 100  |
| medium | 57.0 / 72.3 → 80.0 / 91.3 | 57.2 / 68.9 → 77.9 / 91.3 | 50.0 / 73.3 → 66.7 / 86.7 |
| high   | 36.7 / 53.3 → 54.0 / 74.3 | 35.1 / 48.8 → 50.2 / 70.9 | 23.3 / 36.7 → 46.7 / 63.3 |

Most of the gain is in short words, whose shapes are shared (`we`/`to`/`op`, `in`/`on`/`no`): their
places are not. Lockstep location (no warping) is 3–4 points lower at medium noise; the knobs
(variance 0.1–0.3, tunnel 0–0.25, end weight 1–5) are within a point or two of each other.

## Speed and memory

**Host:** 75 ns per lexicon word, or 0.75 ms per decode for the 10,027-word lexicon (Apple
silicon, release build; `cargo run --release --example bench`). On screen, with location, about
0.8 times that (0.66 against 0.80 ms in one run): its ends gate drops more words before they are
laid out than its warping costs the shortlist, so the S3 estimate below is, if anything, high.

**ESP32-S3 (estimated, not measured).** The estimate counts instructions in the Xtensa build
(`cargo +esp build --target xtensa-esp32s3-none-elf -Zbuild-std=core`, read with objdump). It
multiplies each loop's size by how many times it runs per decode, which is counted on the bench
traces. For each word, on average:

| step | words per decode | instructions each |
|------|-----------------:|------------------:|
| read the line, prior and ends gate (every word) | 10,027 | ~120 |
| lay out the keys | 7,341 | ~500 |
| triangle gate | 7,341 | ~165 |
| closed-form sums and bound | 2,182 | ~1,400 |
| full constrained fit | 578 | ~250 |
| second look | 128 | ~10,500 |

That is about **10.7 M instructions per decode**. At 1.1–1.4 cycles per instruction on the
in-order LX7, that comes to **about 50–60 ms at 240 MHz**: at the 60 ms target, with little
margin. The usual "host is 10–30× faster" rule does not hold for this code: an Apple core runs
it about 70–80× faster than one LX7. Further savings are available if needed:

- Run the lexicon in two halves on the S3's two cores.
- Lower `shortlist` to 64, which saves ~0.7 M instructions and loses 1–3 points of accuracy.
- Trim the lexicon.

Every hot-path division and square root is replaced by a bit-trick reciprocal or inverse square
root. The S3's FPU has neither instruction, so `/` would be a software routine of a hundred-odd
cycles.

**Memory:**

- **Heap:** none. `tests/alloc.rs` counts allocations during `decode` and asserts there are none.
- **Stack:** about 6 KB (with location up to 1 KB more: the trace where it is, its weights,
  and the location warp's two rows). `decode`'s frame is 5,344 bytes, from the Xtensa `entry` instruction,
  plus 592 bytes for the trace setup. Run it on a task with at least 8 KB of stack. Most of that
  is the 128-entry shortlist (2 KB) and the trace in three forms (1.3 KB).
- **Flash:** about 20 KB of code, plus the 76 KB lexicon, which is read in place.

## Tuning knobs

The knobs are public fields of `Decoder`, set by `Decoder::new`. The bench example overrides
them from the environment, e.g. `FREQ_WEIGHT=0.8 cargo run --release --example bench`.

| field | default | what it does |
|-------|--------:|--------------|
| `freq_weight` | 0.6 | prior cost per e-fold of frequency rank |
| `shape_variance` | 0.01 | σ² of the shape cost: lower trusts shape over frequency |
| `y_squash` | [0.5, 1.1] | vertical squash allowed (anisotropic scale) |
| `max_rotation` | 15° | most the trace may be turned |
| `smoothing` | 2 | half-width of the trace's moving average, in samples |
| `tap_length` | 0.3 | shorter traces are taps (trace units) |
| `shortlist` | 128 | words given the second look (at most `SHORTLIST`) |
| `warp_band` | 3 | how far warping may shift, in points of 32 |
| `tangent_weight` | 1.5 | weight of steps against points |
| `quick_tangent_weight` | 1.0 | the same, for the first look |
| `gate` | 60° | gate angle; 180 turns the gates off |
| `mid_gate` | 0.5 | gate tolerance for the triangle's third point; ∞ turns it off |
| `rounding` | 0.06 | corner rounding of paths (σ as a share of path length) |

| `location` | false | the trace is in the keyboard's frame: the location channel (`on_screen` sets it) |
| `location_variance` | 0.15 | σ² of the location cost (key widths²) |
| `location_tunnel` | 0.15 | distances within this (key widths) are free |
| `location_ends` | 2.0 | the ends weigh 1 + this, the middle 1 |
| `location_gate` | 2.0 | first and last keys at most this far from the trace's ends; ∞ turns it off |
| `location_warp` | 3 | how far the location comparison may warp, in points of 32 |

`Decoder::on_screen` also sets `y_squash` to [0.8, 1.2], `max_rotation` to 8° and `gate` to 180
(the triangle gates off). The bench reads LOC_VAR, LOC_TUNNEL, LOC_ENDS, LOC_GATE and LOC_WARP.

The consts are `POINTS` (32), `SHORTLIST` (128, which sizes the stack array), `MAX_KEYS` (24),
`GATE_REACH` (0.25), `GATE_KEYS` (1.5), `ROW_PITCH` (1.0), `KEYBOARD` and the location knobs'
defaults (`LOCATION_VARIANCE`, `LOCATION_TUNNEL`, `LOCATION_ENDS`, `LOCATION_GATE`, `LOCATION_WARP`).

## Known weaknesses

- **Short words and words of the same shape.** Two- and three-key words carry little shape, and
  identical shapes (`we`/`to`/`op`, `as`/`df`/`jk`) can only be ranked by frequency. A calibrated
  keyboard size would help: the fitted scale could be compared with the user's usual key width.
  That needs state across decodes, and nothing here keeps any.
- **Only synthetic traces so far.** It has been tuned against them, the knobs included; real air
  traces will need re-tuning.
- **Large rotation or squash.** Rotation beyond ±15° or squash outside 0.5–1.1 is refused by the
  fit. Widening either raises the confusion between words.
- **The gates are heuristics.** On a badly drawn trace (a long overshoot, or a stroke that ends
  somewhere else), they can drop the right word before it is scored.
- **No language model.** A word is chosen alone, with no context.
- **Location trusts the keyboard on screen.** A trace drawn while the keyboard isn't looked at
  (or the dot far from the hand's idea of it) is penalised for where it runs; the ends gate can
  then drop the right word outright. `Decoder::new` is the shape-only decoder for that case.

## Credits and prior art

- **SHARK2:** Kristensson & Zhai, *SHARK2: A Large Vocabulary Shorthand Writing System for
  Pen-based Computers*, UIST 2004. This crate uses the shape channel, the frequency prior, and
  (on screen) the location channel, with a soft tunnel and warping of its own.
- **The $1 recognizer:** Wobbrock, Wilson & Li, UIST 2007. This crate uses its resample,
  translate and scale normalisation.
- **FlorisBoard's `StatisticalGlideTypingClassifier`** (Apache-2.0): its pruning by start and end
  keys before the full comparison suggested the gates. No code was taken from it.

The fits, closed-form sums, bounds and gates are this crate's own.

## Lexicon: words.txt (NOT for main as is)

`words.txt` holds 10,027 words: the first 9,860 lines of
[google-10000-english-usa-no-swears.txt](https://github.com/first20hours/google-10000-english)
(Josh Kaufman), followed by 167 developer words that list lacked (`git`, `rebase`, `async`,
`mutex`, `refactor`, `deploy`, `json`, `repo`, …). Words with anything but a–z were removed, as
were one-letter words other than `a` and `i`. The word list is derived from the Google Web
Trillion Word Corpus (Brants & Franz), distributed by the Linguistic Data Consortium, with
subsets by Peter Norvig. Its README permits educational and personal/research use under the LDC
licence, Norvig's MIT licence for his part, and US fair use, and recommends licensing from the
LDC for anything commercial.

**It must be replaced with a permissively licensed frequency list (for example one built from
SCOWL) before this crate is merged to main.** The format is one lowercase word per line, most
frequent first.

## Tests

```
cargo test                                   # unit, API, accuracy floors, no-allocation
cargo test --test accuracy -- --nocapture    # with the accuracy table
cargo run --release --example bench          # accuracy + speed; MISSES=1 lists the misses
cargo run --release --example replay -- dongle.log   # the dongle's logged swipes, decoded again
```

The dongle logs each swiped word's trace as `SWIPE trace <i>: x,y x,y ...` lines (50 points each,
key widths, the keyboard's frame), then its result as `SWIPE: <word score>, ... in <n> ms`. The
replay example decodes every logged trace again with `Decoder::on_screen` (AIR=1: shape only, for
traces from before the keyboard was on screen, which are in degrees) and prints the dongle's own
result under each; `logged_traces` in tests/common reads them.

`make test-rust` at the repo root runs `cargo test` here too.
