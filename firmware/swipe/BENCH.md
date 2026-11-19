# Blind-typing benchmark

The ratchet for eyes-free swipe typing: `cargo run --release --example eval`. Each change to the
decoder is measured here and the table below gains a row; a change that loses blind accuracy
doesn't go in. `cargo test --test blind` holds floors a few points under the current numbers (one
seed of the three). Real swipes are the second metric: `cargo run --release --example replay --
dongle.log` scores labelled logs from the Cardputer's swipe lab (README, and the table at the end).

## The model (tests/common/blind.rs)

The person can't see a keyboard, so they imagine one. It is small, since nobody waves their arm
across a room in public, and it is never the one on the Cardputer's screen. Each simulated person
(a `Hand`) keeps their own keyboard across a session of words:

- **Size:** the whole keyboard (ten keys) spans 8–20° of wrist turn, drawn log-uniform. That is
  0.8–2° a key, against 3.5° a key on screen (`pad::KEY_DEGREES`). The firmware hands the decoder
  the wrist's turn in on-screen key widths, so a blind trace is 2–4 times smaller than the keys.
- **Shape:** an aspect ratio (row pitch over key width) of 0.6–1.6 and a turn of ±15°.
- **Position:** anywhere. The trace is unclamped and starts wherever the dot was.
- **Wander:** from word to word the keyboard drifts about the person's own: σ 12% in scale,
  8% in aspect, 3° in turn.
- **The stroke:** each key is missed by σ 0.2–0.4 key (per person). A short move (under 1.5
  keys) next to an inner key is cut short 30% of the time, and a short first or last move is
  undershot. Half the corners are overshot by up to 0.3 key. Hooks of up to 0.6 key come at pen
  down and up, half roughly in line and half any way at all. 1–3 Chaikin passes cut the corners.
  A dwell of 0–0.25 s comes before and after. The speed is 4–10 keys a second, wandering and
  slowing into the corners.
- **The sensor:** tremor of 0.01–0.06° RMS at 8–12 Hz with a breathing amplitude. The one real
  trace logged (tests/fixtures/loved-eyes-on.log) has about 0.02° left after a light smoothing,
  since the band smooths its motion stream. The gyro adds 0.3 °/s of white noise and a leftover
  bias of up to 0.3 °/s. Hand and bias also wander slowly, as a random walk of 0.3 °/s per √s.
  Rates are quantised to the band's raw counts (0.07 °/s). A radio gap comes every ~500 samples
  and its motion is lost, as when the firmware drops a sample more than 50 ms late.
- **Sloppy** is the same with worse aim (0.3–0.5), more tremor (0.03–0.12°), twice the bias and
  wander, longer hooks and more skipped moves.

The bias and wander matter most. Taking them out lifts top-1 from 41 to 53%. Aim error comes next.

**Word sets:** *freq* draws words by Zipf's law over the lexicon's ranks (1/(rank+1)), which is
what people actually type, so `the`, `of`, `and` and `to` dominate. *uniform* draws every word as
likely, which is the rare words' test. Both use 3 seeds × 12 people × 40 words, or 1,440 words
each, and the same people and words for every decoder.

**A session** means each person's words in turn. A word counts as *kept* when it is in the
decoder's top 5, since the person picks it with index taps (`SWIPE_PICK`). Otherwise they back out
and nothing is learnt. Decoders that adapt learn only from kept words, so nothing is ever
calibrated.

**Scores:** top-1, top-3 and top-5, MRR (the mean reciprocal rank, 0 past the top 10), top-1 by
word length in letters (2, 3, 4, 5–6, 7+), and *found* (the word made the decoder's shortlist at
all). The headline is **top-1 on the blind freq set.**

## Results

Top-1 / top-3 / top-5 %, then MRR:

| decoder | blind freq | blind uniform | sloppy freq |
|---|---|---|---|
| as shipped in 0.22.9 (on screen, the dot held at the keyboard's edges, location channel) | 4.1 / 6.3 / 7.3, .055 | 3.4 / 5.8 / 6.2, .048 | 1.4 / 2.8 / 3.6 |
| **baseline:** 0.22.9's shape decoder (`Decoder::new`), unclamped | **28.7** / 41.7 / 47.4, .368 | **21.0** / 31.5 / 36.5, .277 | 9.8 / 17.1 / 20.3 |
| `Decoder::new` now, cold (nothing learnt) | 39.9 / 55.3 / 60.6, .489 | 26.8 / 39.0 / 44.8, .343 | 18.5 / 28.0 / 32.7 |
| `Decoder::new` + `Habits` (learnt from kept words) | **48.1** / 63.5 / 67.5, .567 | **30.1** / 44.0 / 50.0, .387 | 21.3 / 31.9 / 36.7 |
| `Decoder::glanced` + `Habits` (the dongle's, over its screen) | **46.9** / 63.3 / 68.3, .562 | 29.9 / 43.8 / 49.2, .382 | 19.7 / 30.3 / 35.3 |

On blind freq, top-1 goes from 28.7 to 48.1%. That is **+68% relative** (+63% for the dongle's
`glanced`). Against what the dongle actually did in 0.22.9 it is 11 times better. Blind uniform
gains 43% relative. By length (top-1 %, blind freq):

| letters | 2 | 3 | 4 | 5–6 | 7+ |
|---|---|---|---|---|---|
| baseline | 32 | 29 | 26 | 28 | 28 |
| + habits | 53 | 56 | 42 | 36 | 48 |

### The ratchet: each idea in turn (blind freq, top-1 / top-5)

| step | top-1 | top-5 | uniform top-1 | kept? |
|---|---|---|---|---|
| 0.22.9 (5-sample moving average, squash 0.5–1.1, variance 0.01) | 28.7 | 47.4 | 21.0 | |
| + triangle smoothing (two 5-sample averages: tremor out, corners kept) | 28.8 | 48.7 | 21.9 | yes: +1.3 top-5, and worth 9 points of top-1 with 4× the tremor (the model's first draft) |
| + squash 0.55–1.7 (imagined keyboards are any aspect) | 32.9 | 52.4 | 23.3 | yes |
| + looser triangle gate (`mid_gate` 0.5 → 1.0: found 77 → 80%) | 33.3 | 53.4 | 23.5 | yes |
| + less corner rounding of paths (0.06 → 0.04) | 33.5 | 53.9 | 25.2 | yes |
| + drift fit (a ridge-penalised velocity fitted with every word: `Decoder::drift`) | 36.8 | 56.0 | 29.0 | yes |
| + shape variance 0.02 (trust the word list more on noisy traces) | 41.5 | 62.2 | 26.2 | yes |
| + the shape variance from the trace's own noise (`noise_share`) | 39.9 | 60.6 | 26.8 | yes: −1.6 here, but it keeps clean traces' rare words (old model: 69.9 → 81.9% rarer, no noise) |
| + habits: scale, aspect and turn learnt from kept words (`Habits`) | 48.1 | 67.3 | 30.1 | yes: scale alone 45.6, without turn 45.5 |
| + scale gate (a word over 3σ off the person's size isn't fitted) | 48.1 | 67.5 | 30.1 | yes: a 15% speed-up and no loss |

Tried and not kept:

| idea | effect | why not |
|---|---|---|
| heavier smoothing (17-sample box, or 3 passes) | ±1 with today's tremor | corners blur, and the old model loses 6–10 points |
| a cap on each warped point's cost (robust DTW: hooks, glitches) | +2 top-1 freq at a cap of 0.5, −9 uniform | it flattens differences between long words; at 2 it's a wash |
| rotation up to 20° | −0.5 | more confusions than it fixes |
| `warp_band` 5 | +0.0 | |
| `tangent_weight` 1.0 or 2.5 | −1 / ±1 | |
| triangle gates off | +0.4 top-1, found 82% | 45% slower |
| `shortlist` 64 | −1 top-1, found 80% | the time is in the first look |
| habit weight 2–6 | −4 to −20 | the learnt σ is already the right scale (weight 0.5 is best) |

The last entry needed a bug fixed first: `recip(∞)` is not 0 with the bit-trick reciprocal, so a
habit nothing had been learnt about cost garbage (σ = ∞ is now weight 0).

## Eyes-on (over the keyboard on screen)

The `synth_on_screen` traces of tests/accuracy.rs: top-1 / top-3 % for the common and rarer sets,
plus a Zipf draw (freq):

| decoder | low common | low rarer | medium common | medium rarer | medium freq | high common | high rarer |
|---|---|---|---|---|---|---|---|
| 0.22.9 `on_screen` | 95.0 / 100 | 94.0 / 99.0 | 80.0 / 91.3 | 77.6 / 91.3 | 82.2 / 92.8 | 54.3 / 74.3 | 49.8 / 69.6 |
| `on_screen` now | 95.3 / 99.7 | 94.6 / 98.7 | 83.0 / 93.7 | 77.9 / 93.6 | 83.7 / 94.5 | 60.0 / 77.0 | 53.8 / 70.9 |
| `glanced` (the dongle's) | 94.0 / 99.0 | 87.6 / 96.3 | 79.7 / 89.0 | 65.2 / 81.3 | 81.3 / 91.0 | 55.3 / 73.0 | 42.1 / 53.8 |

`on_screen` gained everywhere but low-noise rare words. `glanced` is what the dongle runs over its
screen, since it can't know whether the screen is looked at. On words as people type them it is
within 1–3 points of 0.22.9 eyes-on, and it is 11 times better blind. Rare words drawn eyes-on lose
about 12 points, because it fits blind shapes (wide squash, the triangle gates) and the location
channel can't overrule them.

## Speed

On this host (Apple silicon), in ms per blind decode. The S3 estimate uses one measurement:
0.22.9's on-screen decode of the logged trace took 100 ms on the dongle and 0.80 ms here, so the
S3 is about 125 times slower.

| decoder | host | S3 (est.) |
|---|---|---|
| 0.22.9 `Decoder::new` | 0.88 | ~110 ms |
| 0.22.9 `on_screen` (its location gate drops most words) | 0.56 | ~70 ms (100 measured on the real trace) |
| `Decoder::new` now, cold | 0.92 | ~115 ms |
| `Decoder::new` + habits | 0.77 | ~96 ms |
| `Decoder::glanced` + habits (the dongle's) | 0.93 | ~116 ms |

Cold, `glanced` takes about 1.1 ms (~140 ms on the S3) until the first two words are kept and the
scale gate starts dropping words.

**Stack**, from the Xtensa build's `entry` instructions: `decode`'s frame is 6.2 KB (0.22.9: 5.3
KB), and the deepest it goes is `prepare` (2.6 KB) and `Trace::from_points` (1.1 KB) under it:
about **10 KB** in all (0.22.9: ~6 KB). Learning a kept word (`measure`) peaks at about 9 KB. The
growth is the drift's time arrays and the habits' bookkeeping. The smoothed trace is computed as
it is read, so it takes no stack. The dongle decodes on its 20 KB main task.

## Real swipes (labelled, from the swipe lab)

None labelled yet. One unlabelled eyes-on trace is in tests/fixtures (`loved`, as 0.22.9 decoded
it, and `replay` reproduces that exactly with DECODER=before). Fill this in as swipe-lab logs
come:

| log | traces | decoder | top-1 | top-3 | top-5 | MRR |
|---|---|---|---|---|---|---|
