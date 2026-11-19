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
runs counts as well as its shape: SHARK2's location channel (below). `Decoder::glanced` is for a
keyboard on screen that may not be looked at (the dongle's): where the trace runs is only a soft
prior, capped, so an eyes-free trace drawn anywhere decodes by its shape.

**Eyes-free** is the point: a small wave of the hand over a keyboard only imagined.
`Habits` learns the person's keyboard (its size, squash and turn) from the words they keep, with
no calibration; `Decoder::prior` takes what it learnt, and `Decoder::measure` is what it learns
from. BENCH.md is the blind benchmark and its numbers (top-1 on words as people type them: 28.7%
in 0.22.9, 48.1% now).

```rust
let mut habits = swipe::Habits::default();
decoder.prior = habits.prior();                       // None until two words were kept
let n = decoder.decode(&trace, &mut out);
// ... the person kept `word` (didn't back it out):
if let Some(f) = decoder.measure(&trace, word) { habits.learn(&f) }
```

## How it works

Over an imaginary keyboard the trace's position and size carry no information; only its shape
does (steps 1–8). Over one on screen, its position does too (step 9).

1. **Trace preparation.** The trace is smoothed (two 5-sample moving averages: a triangle,
   which takes tremor out and keeps corners), thinned to at most 160 points (`DENSE`), and
   resampled to 32 points spaced evenly along its length, each remembering when it was drawn.
   It is then centred and scaled to unit RMS radius (and turned by the person's learnt turn).
2. **Fit.** A word's ideal path joins its key centres on a QWERTY grid: rows `qwertyuiop`,
   `asdfghjkl` offset by ½ key, `zxcvbnm` offset by 1½ keys. Repeated letters collapse, so
   `hello` is h-e-l-o. The path is fitted to the trace by least squares. The fit uses points and
   steps together (see the next item) and has a free scale, a rotation up to ±15°, and a vertical
   squash between 0.55 and 1.7 (an imagined keyboard is any shape). The best rotation comes in closed form, as the largest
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
6. **Drift.** Over an imagined keyboard the hand's idea of it wanders, and the gyro's bias with
   it: a slow velocity over the stroke. It is fitted with every word (`drift`: a ridge-penalised
   velocity times each point's time). Eliminating it leaves the trace less its shrunken part
   along time, and each path's energy less its own, so the first look pays one running sum
   more. It is worth 3–4 points of blind top-1, most in long words.
7. **Trust.** The second look sets the shape's variance from the trace itself: 0.2 × the best
   word's unexplained share, within 0.01–0.03 (`noise_share`). A clean trace trusts its shape;
   a sloppy one leans on the word list.
8. **Habits** (when `prior` is set). The person's size, squash and turn, each a mean and a σ
   learnt from kept words. A word's size is its trace's length over its path's (in key widths).
   Words more than 3σ off are not fitted (`SCALE_GATE`), the rest pay their size's Gaussian cost,
   the fit is narrowed to the person's squash and turn, and straying from them costs too
   (`habit_weight` 0.5). Size is what tells `we` from `to` once nothing else can.
9. **Location (`on_screen`, `glanced`).** The trace is resampled where it is, not normalized, and each
   shortlisted word's path is laid on it as drawn: the cost is the mean squared distance between
   them beyond a 0.15-key tunnel (aiming is never exact), the ends weighing three times the
   middle (a stroke starts on its first key and stops on its last), over a variance of 0.15 key²,
   warped by up to 3 points as the shape is. It is added to the shape cost and the prior. In the
   first look it comes from the start, middle and end alone, and a word whose first or last key is
   over 2 keys from the trace's start or end is never laid out: that gate replaces the triangle
   gates, which cost accuracy here. The fit's squash is held to 0.8–1.2 and its turn to 8°, since
   the keyboard's shape is seen. `glanced` keeps the blind fit and gates, and costs location
   −ln(e^−location + e^−4): at most 4 (`location_cap`), so a trace drawn blind, anywhere, costs
   every word about the same.

**Taps.** A trace shorter than `tap_length` (0.15, in the trace's own units: key widths from the
dongle; an eyes-free key is a quarter to a half of one) is a tap, not a swipe. It returns the lexicon's one-letter words (`a`, `i`) in frequency
order. Two-key words are swiped like any other.

## Accuracy (synthetic traces)

The eyes-free numbers are in BENCH.md (`cargo run --release --example eval`); the tables here are
the older models, kept as floors.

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
| none   | 81.3 / 92.0 | 81.9 / 90.6 | 76.7 / 86.7 |
| low    | 68.0 / 84.7 | 58.5 / 74.2 | 46.7 / 76.7 |
| medium | 50.7 / 68.3 | 42.5 / 57.5 | 30.0 / 46.7 |
| high   | 37.0 / 56.0 | 28.8 / 43.8 | 20.0 / 26.7 |

(0.22.9: 82.7 / 80.9 / 80.0 at none, 74.3 / 67.2 / 66.7 at low. The blind tuning trusts the word
list more on noisy traces, which costs this model's rarer words; it has no tremor or wander.)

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

| noise  | common                    | rarer                     |
|--------|---------------------------|---------------------------|
| low    | 73.0 / 88.7 → 95.3 / 99.7 | 67.6 / 82.9 → 94.6 / 98.7 |
| medium | 56.3 / 74.0 → 83.0 / 93.7 | 46.5 / 63.5 → 77.9 / 93.6 |
| high   | 40.3 / 60.7 → 60.0 / 77.0 | 31.1 / 45.2 → 53.8 / 70.9 |

`glanced` over the keyboard (looked at) scores within 1–3 points of 0.22.9's `on_screen` on words
as people type them, and 12 lower on rare ones (BENCH.md).

Most of the gain is in short words, whose shapes are shared (`we`/`to`/`op`, `in`/`on`/`no`): their
places are not. Lockstep location (no warping) is 3–4 points lower at medium noise; the knobs
(variance 0.1–0.3, tunnel 0–0.25, end weight 1–5) are within a point or two of each other.

## Speed and memory

**Now** (BENCH.md): the dongle's `glanced` decode is ~0.93 ms on the host for a blind trace once
habits are learnt (~1.1 ms cold), and about 125 times that on the S3 (calibrated on the one
decode timed there: 100 ms for 0.8 ms here), so **~115 ms** (~140 cold). The stack peaks at
about 10 KB (`decode`'s 6.2 KB frame, `prepare`'s 2.6 under it and `Trace::from_points`' 1.1;
the Xtensa build's `entry` instructions). The figures below are 0.22.9's analysis, kept for the
method.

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
| `shape_variance` | 0.02 | σ² of the shape cost: lower trusts shape over frequency (the first look's) |
| `noise_share` | 0.2 | the second look's σ² is this × the best word's unexplained share (0: `shape_variance`) |
| `variance_range` | [0.01, 0.03] | ... held within this |
| `y_squash` | [0.55, 1.7] | vertical squash allowed (anisotropic scale) |
| `max_rotation` | 15° | most the trace may be turned |
| `smoothing` | 2 | half-width of the trace's moving average, in samples |
| `smoothing_passes` | 2 | how many times it is applied (2: a triangle) |
| `tap_length` | 0.15 | shorter traces are taps (trace units) |
| `drift` | 0.6 | how freely a slow drift is fitted with each word (0 none, towards 1 freely) |
| `prior` | None | the person's keyboard (`Habits::prior`) |
| `habit_weight` | 0.5 | how much straying from it costs |
| `shortlist` | 128 | words given the second look (at most `SHORTLIST`) |
| `warp_band` | 3 | how far warping may shift, in points of 32 |
| `tangent_weight` | 1.5 | weight of steps against points |
| `quick_tangent_weight` | 1.0 | the same, for the first look |
| `gate` | 60° | gate angle; 180 turns the gates off |
| `mid_gate` | 1.0 | gate tolerance for the triangle's third point; ∞ turns it off |
| `rounding` | 0.04 | corner rounding of paths (σ as a share of path length) |

| `location` | false | the trace is in the keyboard's frame: the location channel (`on_screen` sets it) |
| `location_variance` | 0.15 | σ² of the location cost (key widths²) |
| `location_tunnel` | 0.15 | distances within this (key widths) are free |
| `location_ends` | 2.0 | the ends weigh 1 + this, the middle 1 |
| `location_gate` | 2.0 | first and last keys at most this far from the trace's ends; ∞ turns it off |
| `location_warp` | 3 | how far the location comparison may warp, in points of 32 |
| `location_cap` | ∞ | the most location may cost, softly (`glanced`: 4) |

`Decoder::on_screen` also sets `y_squash` to [0.8, 1.2], `max_rotation` to 8° and `gate` to 180
(the triangle gates off), one smoothing pass and rounding 0.06. `Decoder::glanced` sets the
location channel on with no ends gate, `location_cap` 4 and `noise_share` 0. The bench reads
LOC_VAR, LOC_TUNNEL, LOC_ENDS, LOC_GATE and LOC_WARP; the eval also PASSES, DRIFT, NOISE, HABIT, LOC_CAP.

The consts are `POINTS` (32), `SHORTLIST` (128, which sizes the stack array), `MAX_KEYS` (24),
`GATE_REACH` (0.25), `GATE_KEYS` (1.5), `ROW_PITCH` (1.0), `KEYBOARD` and the location knobs'
defaults (`LOCATION_VARIANCE`, `LOCATION_TUNNEL`, `LOCATION_ENDS`, `LOCATION_GATE`, `LOCATION_WARP`).

## Known weaknesses

- **Short words and words of the same shape.** Two- and three-key words carry little shape, and
  identical shapes (`we`/`to`/`op`, `as`/`df`/`jk`) can only be ranked by frequency, until
  `Habits` knows the person's key size; then their length tells them apart.
- **Only synthetic traces so far** (and one real eyes-on one). It has been tuned against them, the
  knobs included; the swipe lab's labelled logs (`replay`) are the real metric.
- **Aspect is learnt noisily.** A word's fitted squash wanders ±40%; its σ says so, so it costs
  little, but it is the weakest of the three habits.
- **Large rotation or squash.** Rotation beyond ±15° or squash outside 0.5–1.1 is refused by the
  fit. Widening either raises the confusion between words.
- **The gates are heuristics.** On a badly drawn trace (a long overshoot, or a stroke that ends
  somewhere else), they can drop the right word before it is scored.
- **No language model.** A word is chosen alone, with no context.
- **`on_screen` trusts the keyboard on screen.** A trace drawn while it isn't looked at is
  penalised for where it runs, and the ends gate can drop the right word outright (blind top-1
  4%). `glanced` caps what location costs, at some cost to rare words drawn eyes-on.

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
cargo run --release --example eval           # the blind benchmark (BENCH.md), eyes-on, speed
cargo test --test blind -- --nocapture       # its floors
cargo run --release --example replay -- dongle.log   # the dongle's logged swipes, decoded again
```

The dongle logs each swiped word's trace as `SWIPE trace <i>: x,y x,y ...` lines (50 points each,
key widths, the keyboard's frame), then its result as `SWIPE: <word score>, ... in <n> ms`. The
replay example decodes every logged trace again (DECODER=glanced, the dongle's, by default;
blind, on_screen, or before: 0.22.9's) and prints the dongle's own result under each;
`logged_traces` in tests/common reads them. The swipe lab (the Cardputer's W) logs `SWIPE label:
<word>` before each trace; with labels, replay scores top-1/3/5 and MRR by word length, decoding
blind and learning the person's keyboard as it goes (LEARN=0 doesn't). REPEAT=50 times it.

`make test-rust` at the repo root runs `cargo test` here too.
