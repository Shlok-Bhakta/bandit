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

## How it works

There is no keyboard on screen, so the trace's position and size carry no information; only its
shape does.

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

**Taps.** A trace shorter than `tap_length` (0.3, in the trace's own units: degrees) is a tap,
not a swipe. It returns the lexicon's one-letter words (`a`, `i`) in frequency order. Two-key
words are swiped like any other.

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

The "none" row is the ceiling set by ambiguity alone. Words whose paths have the same shape
cannot be told apart without knowing where the keyboard is: all two-key words on one row (`we`,
`to`, `as`, `up`) are the same horizontal stroke, and `it`/`of`/`is`/`or` are nearly so. In those
cases the prior picks the more frequent word. How well real air-swiping matches any of these
levels is unknown until it is tried on the band. An imagined keyboard probably means more aim
error than "low".

## Speed and memory

**Host:** 75 ns per lexicon word, or 0.75 ms per decode for the 10,027-word lexicon (Apple
silicon, release build; `cargo run --release --example bench`).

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
- **Stack:** about 6 KB. `decode`'s frame is 5,344 bytes, from the Xtensa `entry` instruction,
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

The consts are `POINTS` (32), `SHORTLIST` (128, which sizes the stack array), `MAX_KEYS` (24),
`GATE_REACH` (0.25), `GATE_KEYS` (1.5) and `ROW_PITCH` (1.0).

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
- **No location channel, no language model.** A word is chosen alone, with no context.

## Credits and prior art

- **SHARK2:** Kristensson & Zhai, *SHARK2: A Large Vocabulary Shorthand Writing System for
  Pen-based Computers*, UIST 2004. This crate uses the shape channel and the frequency prior.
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
```

`make test-rust` at the repo root runs `cargo test` here too.
