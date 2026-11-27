//! Band events in, host input out: what each gesture does in the active host's profile
//! (../bandit-profiles, PROFILES.md), the letter menu, handwriting typing and the air mouse,
//! push-to-talk, and the band's power (wrist motion and handwriting only while something uses them).

use band_core::controls::{palm::RIGHT_PALM_DOWN_ROLL, pinch::{roll_or, to_forearm, up_in_band, GyroBias, MAX_DT}};
use band_core::events::{Event, Hand};
use band_core::gestures::{GestureRouter, Recognized, Swipe, Tap};
use band_core::haptics::HapticsCommand;
use band_core::session::BandSession;
use log::{info, warn};
use bandit_profiles::{Action as Do, BandEvent, Button, Chain, ChainStep, Chains, Feedback, Finger, Gesture, HostTarget, Media, Profile, Taps};

use crate::control;
use crate::remote::{buttons, keys, Action, Kind, MediaKey, Remote};

/// Pinch-and-turn → volume steps with a detent: one step per `DETENT` degrees, at most one per
/// `MIN_INTERVAL`, reset when the pinch ends. Replaces band-core's 2° DialRouter, which turned
/// wrist jitter into a stream of volume changes.
struct VolumeKnob {
    accumulated: f64,
    last_step: f64,
}

impl VolumeKnob {
    const DETENT: f64 = 6.0;
    const MIN_INTERVAL: f64 = 0.06;

    fn new() -> Self { Self { accumulated: 0.0, last_step: f64::NEG_INFINITY } }
    fn reset(&mut self) { self.accumulated = 0.0; }

    fn turn(&mut self, degrees: f64, now: f64) -> i32 {
        if !degrees.is_finite() { return 0; }
        // A reversal drops what was building up the other way (no backlash steps).
        if self.accumulated * degrees < 0.0 { self.accumulated = 0.0; }
        // Room for a fast turn's steps (they come out `MIN_INTERVAL` apart), not jitter's.
        self.accumulated = (self.accumulated + degrees).clamp(-6.0 * Self::DETENT, 6.0 * Self::DETENT);
        if self.accumulated.abs() < Self::DETENT || now - self.last_step < Self::MIN_INTERVAL { return 0; }
        let step = self.accumulated.signum() as i32;
        self.accumulated -= step as f64 * Self::DETENT;
        self.last_step = now;
        step
    }
}

/// A pinch held (the band's own "hold") and let go within this long, without turning the dial,
/// is `index.hold` (usually the letter menu). Needs no wrist motion, unlike the dial.
const SWITCH_HOLD_MAX: f64 = 3.0;
/// Pulses waiting to be sent to the band: four patterns of `PATTERN_MAX_STEPS`.
const HAPTICS_QUEUED: usize = 4 * bandit_profiles::PATTERN_MAX_STEPS;
/// How long the letter menu waits for a letter once handwriting is asked for (the band takes a
/// moment to start).
const MENU_WINDOW: f64 = 6.0;
/// How long it waits for the band to start writing before giving up.
const MENU_START_MAX: f64 = 6.0;
/// The air mouse ignores turns slower than this (°/s): tremor and drift.
const POINTER_DEADZONE: f64 = 4.0;
/// A pinch hold that moved the pointer this far (degrees) doesn't open the menu on release.
const POINTER_MOVED: f64 = 3.0;
/// Pointer counts per degree of wrist turn, per speed step (speed 1–10).
const POINTER_GAIN: f64 = 4.0;
/// A pinch hold with no word from the band this long (a lost release) no longer moves the pointer.
const HOLD_LOST: f64 = 10.0;
/// In a `pointer` profile the gyro keeps streaming this long after the last pinch (and after
/// switching to it), so the next pinch moves the pointer at once (turning motion on takes the band
/// a moment). Then it stops, for the band's battery: the first pinch after a pause waits for it.
const POINTER_WARM: f64 = 10.0;
/// The same for a profile that turns the dial or flicks (not a pointer one): longer, since a
/// volume turn that waits ~0.8 s for motion to start feels dead.
const MOTION_WARM: f64 = 45.0;
/// After the held air mouse (`mouse:point`) lets go, index taps this long click at once (each
/// tap gives it this long again), instead of running their bindings.
const POINT_CLICK: f64 = 3.0;
/// A held air mouse with no word from the band this long (a lost release) stops.
const POINT_MAX: f64 = 60.0;
/// Seconds between two alerts that come close together, so each pattern can be told apart.
const ALERT_GAP: f64 = 0.5;
/// Seconds between a ringing call's buzzes (or the pattern and a second, if that's longer).
const RING_EVERY: f64 = 3.0;
/// A flick: the wrist turning at least this fast (°/s, the air mouse's frame), mostly one way.
const FLICK_RATE: f64 = 150.0;
/// ... with the main direction at least this many times the other.
const FLICK_DOMINANCE: f64 = 1.8;
/// In a profile with flicks, a pinch's first dial steps wait this long (s) before they're sent: a
/// flick starts as a fast turn, whose first degrees made a volume step before the flick was seen
/// (switching devices nudged the volume, which also unmutes a Mac). A flick meanwhile drops them,
/// and the rest of that pinch doesn't turn the dial: the band often holds the pinch a second or two
/// after the fingers part on a flick. (0.25 s lost whole volume turns to flicks.)
const DIAL_SETTLE: f64 = 0.15;
/// The band reports a pinch's start twice (`press`, `buttonPress`) this close (s) at most.
const PRESS_TWICE: f64 = 0.25;
/// A light tick on the band for each dial step that did something, so the dial feels like a knob
/// with detents (its shortest pulse, gently).
const DIAL_TICK: bandit_profiles::Pulse = bandit_profiles::Pulse { at_ms: 0, ms: 20, strength: 35 };
/// Swipes that stopped short of every chain they started (a dead end): two quick buzzes, shorter
/// and closer than `double`, unlike the tick each swipe of a chain gets.
const CHAIN_DEAD: [bandit_profiles::Pulse; 2] = [
    bandit_profiles::Pulse { at_ms: 0, ms: 35, strength: 60 }, bandit_profiles::Pulse { at_ms: 95, ms: 35, strength: 60 },
];
/// Swipe typing: the most samples of a word's trace (~100 a second; a longer one is thinned to
/// every other sample, so a slow word is kept whole), the fewest worth decoding, how many guesses
/// are kept, how long an index tap swaps in the next one (s), and how long wrist motion stays on
/// after a word, so the next starts at once (turning it on takes the band ~0.8 s).
const SWIPE_SAMPLES: usize = 600;
/// The decoder runs on a thread of its own with this much stack, made for each word (`bench`
/// measured 10.6 KB used): the band's task needn't keep ~10 KB for it between words.
pub const SWIPE_STACK: usize = 13 * 1024;
/// The decoder's word list (76 KB), once: swipe's is a const, and each crate using it kept a copy.
pub static LEXICON: &str = swipe::LEXICON;
const SWIPE_MIN_SAMPLES: usize = 8;
const SWIPE_GUESSES: usize = 5;
const SWIPE_PICK: f64 = 3.0;
const SWIPE_WARM: f64 = 60.0;
/// A trace less than this across (degrees of wrist turn) types nothing: a pinch held still, or a
/// word given up on. An eyes-free key can be under a degree, so this is about half of one.
const SWIPE_MIN_TURN: f32 = 0.6;
/// A gap in the motion stream up to this long (s) still moves the pen (its rate times the gap):
/// the air mouse drops what's later than `MAX_DT`, but a stroke would lose that much of itself.
const SWIPE_GAP: f64 = 0.15;
/// The best guess beat the next by this much (nats, the decoder's score) or more: it's typed with
/// one firm tick; else with two light ones, so the hand knows to check (an index tap swaps in the
/// next guess). On the blind benchmark, a sure word is right 63% of the time, an unsure one 27%.
const SWIPE_SURE: f32 = 1.0;
const SWIPE_SURE_TICK: [bandit_profiles::Pulse; 1] = [bandit_profiles::Pulse { at_ms: 0, ms: 40, strength: 70 }];
const SWIPE_UNSURE_TICKS: [bandit_profiles::Pulse; 2] = [
    bandit_profiles::Pulse { at_ms: 0, ms: 25, strength: 40 }, bandit_profiles::Pulse { at_ms: 160, ms: 25, strength: 40 },
];
/// The band's orientation is this old at most (s) for a gesture's palm way.
const PALM_FRESH: f64 = 1.0;
/// Below this the wrist is still again and the next flick may come (°/s).
const FLICK_REARM: f64 = 60.0;
/// A turn back the other way this soon after a flick is the hand returning, not a flick.
const FLICK_RETURN: f64 = 0.45;
/// Motion faster than this (°/s) is a swing worth reporting in the gesture lab.
const SWING_RATE: f64 = 40.0;
/// The same raw band event this soon again is the band repeating itself.
const BAND_EVENT_REPEAT: f64 = 0.15;
/// Apple's voice key held on a phone at least this long (s): iOS starts Siri on a held key, like
/// the side button, and a quick press and release is nothing there.
const VOICE_MIN: f64 = 0.8;
/// The app switcher lets go of ⌘ by itself after this long (a lost release).
const SWITCHER_MAX: f64 = 15.0;
/// A typing profile's handwriting sleeps after this long with nothing written (the band's model
/// costs battery); any gesture wakes it.
const WRITE_IDLE: f64 = 90.0;

/// A word being swiped: where the wrist has taken the keyboard's dot since the middle finger went
/// down (key widths, the keyboard's frame: `cardputer::pad`), and whether the band has called it a
/// hold yet (a tap isn't a word).
struct SwipeTrace {
    points: Vec<[f32; 2]>,
    held: bool,
    /// Samples kept one in `stride` (doubled each time the trace fills), and how many to skip next.
    stride: usize,
    skip: usize,
}

impl SwipeTrace {
    /// The pen down, where the dot is (the next motion sample is the trace's first point).
    fn new() -> Self {
        crate::cardputer::pad::pen(true);
        SwipeTrace { points: Vec::with_capacity(SWIPE_SAMPLES / 2), held: false, stride: 1, skip: 0 }
    }

    /// One more sample; a full trace keeps every other one and takes half as many from then on.
    fn push(&mut self, at: [f32; 2]) {
        if self.skip > 0 {
            self.skip -= 1;
            return;
        }
        if self.points.len() == SWIPE_SAMPLES {
            let mut i = 0;
            self.points.retain(|_| { i += 1; i % 2 == 1 });
            self.stride *= 2;
        }
        self.points.push(at);
        self.skip = self.stride - 1;
    }
}

/// The air mouse: the wrist's turn, while a pinch is held, as pointer moves.
#[derive(Default)]
struct Pointer {
    bias: GyroBias,
    last_us: Option<u64>,
    /// Fractions of a count not sent yet.
    carry: [f64; 2],
    /// Degrees moved during this pinch hold.
    moved: f64,
}

/// What the pinch held now has been used for: the dial or flicks, never both (a flick's start and
/// the hand coming back both turn the dial). Flicked: when.
#[derive(Clone, Copy, Default, PartialEq)]
enum PinchUse { #[default] Open, Dial, Flicked(f64) }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Direction { Up, Down, Left, Right }

impl Direction {
    fn name(self) -> &'static str { match self { Direction::Up => "up", Direction::Down => "down", Direction::Left => "left", Direction::Right => "right" } }
    fn opposite(self) -> Direction { match self { Direction::Up => Direction::Down, Direction::Down => Direction::Up, Direction::Left => Direction::Right, Direction::Right => Direction::Left } }
    fn gesture(self) -> Gesture { match self { Direction::Up => Gesture::FlickUp, Direction::Down => Gesture::FlickDown, Direction::Left => Gesture::FlickLeft, Direction::Right => Gesture::FlickRight } }
    fn of(x: f64, y: f64) -> Direction {
        if x.abs() >= y.abs() { if x > 0.0 { Direction::Right } else { Direction::Left } } else if y > 0.0 { Direction::Up } else { Direction::Down }
    }
}

/// Flicks during a pinch hold, from the wrist's turn rate.
#[derive(Default)]
struct Flicks {
    /// Still enough for the next flick.
    armed: bool,
    last: Option<(Direction, f64)>,
    /// The fastest moment of the swing going on (°/s, x, y), and whether it flicked.
    swing: Option<(f64, f64, f64, bool)>,
}

/// `write`: the band's handwriting on, typed on the host, until nothing is written for a while.
struct Burst {
    /// Off after this long with nothing typed.
    seconds: f64,
    asked: f64,
    /// When it turns off (set once the band is writing; each typed letter pushes it back).
    until: Option<f64>,
    /// The host and profile it was for (`Remote::generation`): it ends when they change.
    generation: u32,
}

/// The letter menu, opened by a pinch hold: the band's handwriting on for one letter.
struct Menu {
    opened: f64,
    /// When handwriting was on (asked for), so the window starts.
    writing_since: Option<f64>,
}

pub struct Controller<'a> {
    remote: &'a Remote,
    router: GestureRouter,
    knob: VolumeKnob,
    haptics: std::collections::VecDeque<(f64, HapticsCommand)>,
    /// When the last alert's pattern ends: the next one plays after it, not over it.
    alerts_until: f64,
    /// When a ringing call buzzes next.
    next_ring: f64,
    pub gestures: usize,
    /// Orientation samples, for the streaming report.
    pub orientations: usize,
    /// Swipe typing: the word being traced, a finished one waiting to be decoded (`poll`), and the
    /// last word's guesses, the one typed and until when an index tap swaps it.
    swipe: Option<SwipeTrace>,
    swiped_trace: Option<Vec<[f32; 2]>>,
    swiped: Option<(Vec<&'static str>, usize, f64)>,
    /// The last swiped word typed and its trace, until the next is swiped: kept then (and the
    /// person's keyboard learnt from it), unless another gesture came between (a back-out).
    kept: Option<(Vec<[f32; 2]>, &'static str)>,
    /// The person's imagined keyboard, learnt from the words they kept (`swipe::Habits`).
    habits: swipe::Habits,
    /// When the band's orientation (`up`) last came.
    up_at: f64,
    /// The palm's way last time it was read (its hysteresis starts from there).
    facing: band_core::controls::palm::Palm,
    /// The motion field `power fields` last set on the session.
    motion_field: u32,
    /// The detail of the battery answer being handled (band-core keeps it beside the event).
    pub battery_detail: Option<band_core::events::BatteryDetail>,
    pub motion: usize,
    /// When the band reported the current index hold, and whether it turned the volume (or moved
    /// the pointer) since.
    hold: Option<(f64, bool)>,
    /// The band's last word about that hold (it may repeat the hold message while it lasts).
    hold_seen: f64,
    pointer: Pointer,
    /// "Up" in the band's frame, from its last orientation sample: the wrist's roll for the
    /// pointer and flicks, so a turn left or right moves the pointer sideways however the palm faces.
    up: Option<[f64; 3]>,
    last_writing_request: f64,
    /// A `hold:` chord (push-to-talk): the host holding it, since when.
    talking: Option<(u16, f64)>,
    /// A `latch:` chord, down until its gesture runs again: the host holding it, since when.
    latched: Option<(u16, f64)>,
    /// The band in standby (`deviceState` 1, its small wake model: 6 mA against 8 idle) since
    /// then, by `band nap` or `power nap <minutes>` with nothing used that long.
    napping: Option<f64>,
    /// The last gesture, or the last moment something used the band (a hold, motion, writing…).
    last_use: f64,
    /// A gesture came in standby, or `band wake`: ask for active at the next poll.
    wake_pending: bool,
    /// Apple's voice key held on a phone (Siri while it's down): the host, since when, and whether
    /// the finger has let go (the key goes up once it's been down `VOICE_MIN`).
    voice: Option<(u16, f64, bool)>,
    /// Single, double and triple taps, from the band's taps.
    taps: Taps,
    /// The host and profile the taps being counted were for (`Remote::generation`): a tap still
    /// waiting for a second one when that changes is dropped, not acted on somewhere else.
    taps_for: u32,
    /// Thumb swipes into the profile's chains (`chain.uul`), for the host and profile they were
    /// swiped in (`Remote::generation`), and when the last came.
    chains: Chains,
    chains_for: u32,
    chain_last: f64,
    menu: Option<Menu>,
    /// When the menu last closed: what the band writes just after is the rest of that letter.
    menu_closed: f64,
    /// Turn handwriting off without a buzz (the menu had it on, not write mode).
    quiet_off: bool,
    /// A new pinch hold whose dial band-core should arm once motion flows (`poll`).
    arm_dial: bool,
    /// Flick detection for the pinch held now.
    flicks: Flicks,
    /// The index finger is down (the band's `press`), since when: flicks count from then.
    pinch_down: Option<f64>,
    pinch_use: PinchUse,
    /// Dial steps waiting out `DIAL_SETTLE` (+ clockwise), since when.
    dial_pending: Option<(i32, f64)>,
    /// Smooth scrolling: swipes' glides and the dial bound to a scroll (scroll.rs).
    scroller: crate::scroll::Scroller,
    /// The same for a dial bound to a scroll: its steps (+ up) waiting out `DIAL_SETTLE`, since when.
    scroll_pending: Option<(f64, f64)>,
    /// The host and profile a glide is for (`Remote::generation`): it stops when they change.
    scroll_for: u32,
    /// The dial's scroll this pinch: degrees since its last tick, when that was, and steps sent.
    scroll_tick: (f64, f64, f64),
    /// The app switcher holding ⌘ (or Alt) on a host, since when (`apps:` on a flick).
    switcher: Option<(u16, f64)>,
    /// Raw band events lately fired, for the band's repeats (`BAND_EVENT_REPEAT`).
    band_fired: Vec<(BandEvent, f64)>,
    /// Band messages already looked at (sequence, timestamp).
    band_seen: std::collections::VecDeque<(u64, u64)>,
    /// A typing profile's handwriting stays on until then (see `WRITE_IDLE`).
    write_awake_until: f64,
    /// Whether the profile wanted typing at the last poll (switching to it wakes the handwriting).
    was_typing: bool,
    burst: Option<Burst>,
    /// The gyro stays on until then in a pointer profile (`POINTER_WARM`).
    pointer_warm_until: f64,
    /// Since when `middle.hold`'s `mouse:point` moves the pointer (until the finger lets go).
    pointing: Option<f64>,
    /// Index taps click until then (`POINT_CLICK`).
    click_until: f64,
}

/// The active host's profile, as the controller needs it.
struct Active {
    set: std::sync::Arc<bandit_profiles::ProfileSet>,
    index: usize,
    kind: Kind,
}

impl Active {
    fn profile(&self) -> &Profile { &self.set.profiles[self.index] }
    fn action(&self, gesture: Gesture) -> Option<&Do> { self.profile().action(gesture, self.kind.host_kind()) }
    fn types(&self, remote: &Remote) -> bool { self.profile().types(self.kind.host_kind()) && remote.mouse_settings().typing }
    fn points(&self) -> bool { self.profile().points(self.kind.host_kind()) }
}

impl<'a> Controller<'a> {
    pub fn new(remote: &'a Remote) -> Self {
        // A switch while the band was away buzzes nothing: it isn't news now.
        remote.take_switched();
        Self {
            remote, router: GestureRouter::default(), knob: VolumeKnob::new(), haptics: Default::default(), alerts_until: f64::NEG_INFINITY, next_ring: f64::NEG_INFINITY,
            gestures: 0, orientations: 0, swipe: None, swiped_trace: None, swiped: None, kept: None, habits: swipe::Habits::default(), up_at: f64::NEG_INFINITY, facing: band_core::controls::palm::Palm::Down, motion_field: 0, battery_detail: None, motion: 0, hold: None, last_writing_request: f64::NEG_INFINITY, talking: None, latched: None, napping: None, last_use: 0.0, wake_pending: false, voice: None, taps: Taps::default(), taps_for: remote.generation(),
            chains: Chains::default(), chains_for: remote.generation(), chain_last: f64::NEG_INFINITY,
            menu: None, menu_closed: f64::NEG_INFINITY, quiet_off: false,
            hold_seen: f64::NEG_INFINITY, pointer: Pointer::default(), up: None,
            write_awake_until: f64::NEG_INFINITY, was_typing: false, burst: None, pointer_warm_until: f64::NEG_INFINITY, pointing: None, click_until: f64::NEG_INFINITY, arm_dial: false,
            flicks: Flicks::default(), pinch_down: None, pinch_use: PinchUse::Open, dial_pending: None,
            scroller: Default::default(), scroll_pending: None, scroll_for: remote.generation(), scroll_tick: (0.0, f64::NEG_INFINITY, 0.0), switcher: None, band_fired: Vec::new(), band_seen: Default::default(),
        }
    }

    /// Plays a pattern from `start`, its pulses in time order among what's queued.
    fn play(&mut self, start: f64, pattern: &[bandit_profiles::Pulse]) {
        for pulse in pattern {
            // A band that stops taking haptics mustn't let a ringing call queue them forever.
            if self.haptics.len() >= HAPTICS_QUEUED { break; }
            let at = start + f64::from(pulse.at_ms) / 1000.0;
            let command = HapticsCommand::Vibrate { duration_ms: u64::from(pulse.ms), amplitude: pulse.amplitude() };
            let index = self.haptics.iter().position(|(due, _)| *due > at).unwrap_or(self.haptics.len());
            self.haptics.insert(index, (at, command));
        }
    }

    /// The set's pattern for one of the band's own moments (nothing if it's `none`).
    fn feedback(&mut self, now: f64, moment: Feedback) {
        if let Some(pattern) = crate::profiles::current().feedback(moment).cloned() { self.play(now, &pattern); }
    }

    /// A built-in (or redefined) pattern by name.
    fn named(&mut self, now: f64, name: &str) {
        if let Some(pattern) = crate::profiles::current().pattern(name) { self.play(now, &pattern); }
    }

    /// An alert from a computer's helper, after any alert still playing (so each can be told apart).
    fn buzz_alert(&mut self, now: f64, alert: crate::remote::Alert) {
        use crate::remote::Alert;
        let moment = match alert { Alert::Done => Feedback::AlertDone, Alert::Question => Feedback::AlertQuestion, Alert::Error => Feedback::AlertError };
        let Some(pattern) = crate::profiles::current().feedback(moment).cloned() else { return };
        let start = now.max(self.alerts_until + ALERT_GAP);
        self.play(start, &pattern);
        self.alerts_until = self.alerts_until.max(start + f64::from(bandit_profiles::pattern_ms(&pattern)) / 1000.0);
    }

    /// Something didn't work.
    fn buzz_long(&mut self, now: f64) { self.feedback(now, Feedback::Refused); }

    fn close_menu(&mut self, now: f64) {
        if self.menu.take().is_some() {
            crate::cardputer::menu(false);
            self.menu_closed = now;
            self.quiet_off = true;
        }
    }

    /// The active host's profile; none while the games are open (nothing goes to any host then).
    fn active(&self) -> Option<Active> {
        if crate::games::playing() { return None; }
        self.remote.active_profile().map(|(set, index, kind)| Active { set, index, kind })
    }

    /// The menu's letter: what the profile set's `menu` says it does.
    fn menu_letter(&mut self, letter: Option<char>, now: f64) {
        self.close_menu(now);
        let set = crate::profiles::current();
        match letter.and_then(|letter| set.menu.get(&letter).map(|action| (letter, action.clone()))) {
            Some((letter, action)) => {
                info!("MENU: {letter}: {action:?}");
                // Switches buzz for themselves (`poll`); anything else gets one buzz.
                let switches = matches!(action, Do::Profile(_) | Do::Host(_));
                if self.perform(&action, Gesture::IndexHold, &set, now) && !switches && !matches!(action, Do::Buzz(_)) { self.named(now, "tap"); }
            }
            // An unbound G opens the games, so a set made before them still reaches them.
            None if letter == Some('g') && crate::games::open() => self.named(now, "tap"),
            None => {
                info!("MENU: {letter:?} isn't a menu letter");
                self.buzz_long(now);
            }
        }
    }

    /// Runs an action on the active host. False (and a long buzz) when it can't happen there.
    /// `set` is the profile set the action came from (its `profile:` index means a profile there).
    fn perform(&mut self, action: &Do, gesture: Gesture, set: &bandit_profiles::ProfileSet, now: f64) -> bool {
        let media = |key: Media| Action::Media(match key {
            Media::PlayPause => MediaKey::PlayPause, Media::Next => MediaKey::Next, Media::Previous => MediaKey::Previous,
            Media::VolumeUp => MediaKey::VolumeUp, Media::VolumeDown => MediaKey::VolumeDown, Media::Mute => MediaKey::Mute,
            Media::Voice => MediaKey::Voice,
        });
        match action {
            Do::None => {}
            Do::Media(key) => self.remote.send(media(*key)),
            Do::PhoneMute => self.remote.send(Action::PhoneMute),
            Do::Call(call) => {
                let done = match call {
                    bandit_profiles::Call::Answer => crate::ancs::answer(),
                    bandit_profiles::Call::End => crate::ancs::end(),
                    bandit_profiles::Call::Toggle => if crate::ancs::ringing() { crate::ancs::answer() } else { crate::ancs::end() },
                };
                if !done { self.buzz_long(now); return false; }
            }
            Do::Key(chord) => self.remote.send(Action::Key { modifiers: chord.modifiers, usage: chord.usage }),
            // Only `middle.hold` holds (`event`); elsewhere the check refused it.
            Do::Hold(chord) => self.remote.send(Action::Key { modifiers: chord.modifiers, usage: chord.usage }),
            Do::Latch(chord) => match self.latched.take() {
                Some((handle, since)) => {
                    info!("{}: latch let go after {:.0} s", gesture.name(), now - since);
                    self.remote.release(handle);
                }
                // One held chord at a time: push-to-talk has the keyboard's held slot.
                None if self.talking.is_some() => { self.buzz_long(now); return false; }
                None => match self.remote.hold(chord.modifiers, chord.usage) {
                    Some(handle) => {
                        info!("{}: latched {chord:?} down until it runs again", gesture.name());
                        self.latched = Some((handle, now));
                    }
                    None => { self.buzz_long(now); return false; }
                },
            },
            Do::Type(text) => self.remote.type_text(text),
            Do::Click(button) => self.remote.click(match button { Button::Left => buttons::LEFT, Button::Right => buttons::RIGHT, Button::Middle => buttons::MIDDLE, Button::Extra(n) => 1 << ((*n).clamp(4, 8) - 1) }),
            Do::Scroll(steps) => self.scroller.glide(f64::from(*steps), now),
            Do::Profile(target) => if let Err(error) = match target {
                // By id: a new set may have arrived since this one was read.
                bandit_profiles::ProfileTarget::Index(index) => self.remote.set_profile_id(None, &set.profiles[*index].id),
                target => self.remote.set_profile(None, *target),
            } {
                info!("PROFILE: {error}");
                self.buzz_long(now);
                return false;
            },
            Do::Host(target) => {
                let switched = match target {
                    HostTarget::Next => self.remote.step(true),
                    HostTarget::Previous => self.remote.step(false),
                    HostTarget::Kind(hosts) => self.remote.target_kind(*hosts),
                };
                // The switch buzzes once for a phone, twice for a computer (`poll`).
                if !switched {
                    info!("{}: no host to switch to", gesture.name());
                    self.buzz_long(now);
                    return false;
                }
            }
            Do::Menu => {
                info!("MENU: open: write one letter");
                self.menu = Some(Menu { opened: now, writing_since: None });
                crate::cardputer::menu(true);
            }
            Do::Buzz(pattern) => self.play(now, pattern),
            // Only `middle.hold` points or swipes (`event`); elsewhere the check refused it.
            Do::Point | Do::Swipe => {}
            Do::Apps(forward) => {
                let Some(active) = self.active().filter(|a| a.kind.computer()) else {
                    info!("{}: the app switcher is for computers", gesture.name());
                    self.buzz_long(now);
                    return false;
                };
                let shift = if *forward { 0 } else { keys::SHIFT };
                // ⌘Tab on a Mac; Alt+Tab elsewhere (⌘ would be sent as Ctrl there).
                let modifier = if active.kind == Kind::Mac { keys::GUI } else { keys::ALT };
                let in_pinch = gesture.is_flick() && (self.hold.is_some() || self.pinch_down.is_some_and(|at| now - at < HOLD_LOST));
                if in_pinch && self.switcher.is_none() && self.talking.is_none() && self.latched.is_none() {
                    if let Some(handle) = self.remote.hold(modifier, 0) { self.switcher = Some((handle, now)); }
                }
                if self.switcher.is_some() {
                    self.remote.send(Action::Key { modifiers: shift, usage: keys::TAB });
                } else {
                    self.remote.send(Action::Key { modifiers: modifier | shift, usage: keys::TAB });
                }
            }
            Do::Games => {
                if !crate::games::open() {
                    info!("{}: no screen for the games", gesture.name());
                    self.buzz_long(now);
                    return false;
                }
                // Let go of whatever was held for a host.
                if let Some((handle, _)) = self.talking.take() { self.remote.release(handle); }
                if let Some((handle, _)) = self.latched.take() { self.remote.release(handle); }
                self.end_switcher();
                self.pointing = None;
                self.scroller.stop();
            }
            Do::Write(seconds) => {
                if self.burst.take().is_some() {
                    info!("WRITE: off ({})", gesture.name());
                } else if self.active().is_some_and(|a| a.kind == Kind::Phone) {
                    info!("WRITE: a phone isn't typed on");
                    self.buzz_long(now);
                    return false;
                } else {
                    info!("WRITE: on until {seconds} s pass with nothing written");
                    self.burst = Some(Burst { seconds: f64::from(*seconds), asked: now, until: None, generation: self.remote.generation() });
                }
            }
        }
        true
    }

    /// Forgets taps counted for another host or profile.
    fn check_taps(&mut self) {
        let generation = self.remote.generation();
        if generation != self.taps_for {
            self.taps = Taps::default();
            self.taps_for = generation;
        }
    }

    /// A gesture of the active profile, if it binds one.
    fn gesture(&mut self, gesture: Gesture, now: f64) {
        // The games: the dial's steps are theirs; the rest came to them already (`event`).
        if crate::games::playing() {
            match gesture {
                Gesture::DialCw => crate::games::input(crate::games::Input::Dial(1)),
                Gesture::DialCcw => crate::games::input(crate::games::Input::Dial(-1)),
                _ => {}
            }
            return;
        }
        // After a swiped word: it may be this backing it out (Lab's middle.doubleTap erases a
        // word), so it's not learnt from, and an index tap no longer swaps it (that would erase
        // text that isn't it).
        self.kept = None;
        self.swiped = None;
        let Some(active) = self.active() else { return };
        let gesture = self.palmed(gesture, &active, now);
        let Some(action) = active.action(gesture).cloned() else { return };
        info!("GESTURE: {} in {}: {action:?}", gesture.name(), active.profile().id);
        crate::cardputer::gesture(&gesture.name(), &action);
        if !self.perform(&action, gesture, &active.set, now) { return; }
        // Its own buzz, else the set's `gesture` one (switches and buzzes say enough by themselves).
        match active.profile().buzz(gesture, active.kind.host_kind()).cloned() {
            Some(pattern) => self.play(now, &pattern),
            None if !matches!(action, Do::Profile(_) | Do::Host(_) | Do::Buzz(_)) => self.feedback(now, Feedback::Gesture),
            None => {}
        }
    }

    /// The band's message as raw `band.` events, for those the profile binds.
    fn band_events(&mut self, message: &band_core::events::GestureMessage, active: &Active, now: f64) {
        let age = now - message.received_at;
        if message.synthetic || !(-0.1..=0.35).contains(&age) { return; }
        let identity = (message.sequence, message.timestamp_us);
        if self.band_seen.contains(&identity) { return; }
        self.band_seen.push_back(identity);
        if self.band_seen.len() > 32 { self.band_seen.pop_front(); }
        let bound: Vec<BandEvent> = active.profile().band_events().collect();
        if bound.is_empty() { return; }
        self.band_fired.retain(|(_, at)| now - at < BAND_EVENT_REPEAT);
        for event in BandEvent::of_message(&message.finger, &message.action, &message.derived_action) {
            if !bound.contains(&event) || self.band_fired.iter().any(|(e, _)| *e == event) { continue; }
            self.band_fired.push((event, now));
            self.gesture(Gesture::Band(event), now);
        }
    }

    /// A gesture for the games: single taps at once (the band's double tap comes with its second
    /// single, already sent), swipes, and the middle finger's hold for back.
    fn game_gesture(&mut self, recognized: Recognized, now: f64) {
        use crate::games::{Dir, Finger as GameFinger, Input};
        let input = match recognized {
            Recognized::Tap(tap @ (Tap::IndexTap | Tap::MiddleTap)) => {
                let finger = if tap == Tap::IndexTap { Finger::Index } else { Finger::Middle };
                // Not what the band reports as a hold lets go.
                self.check_taps();
                if self.taps.tap(finger, false, now, 1).is_none() { return; }
                Input::Tap(if finger == Finger::Index { GameFinger::Index } else { GameFinger::Middle })
            }
            Recognized::Tap(Tap::MiddleHold) => Input::Back,
            Recognized::Swipe(swipe) => Input::Swipe(match swipe { Swipe::Up => Dir::Up, Swipe::Down => Dir::Down, Swipe::Left => Dir::Left, Swipe::Right => Dir::Right }),
            _ => return,
        };
        info!("GAMES: {input:?}");
        crate::games::input(input);
    }

    /// Lets go of the app switcher's ⌘: the app it reached comes to the front.
    fn end_switcher(&mut self) {
        if let Some((handle, _)) = self.switcher.take() { self.remote.release(handle); }
    }

    /// Gestures go through the active host's profile (`gesture`). The pinch is special: held, it
    /// arms the dial (or the pointer in a `pointer` profile); let go without turning, it is
    /// `index.hold`. `middle.hold` with a `hold:` chord keeps the chord pressed until the finger
    /// lets go (push-to-talk).
    pub fn event(&mut self, event: Event, now: f64, hand: Option<Hand>) {
        let active = self.active();
        match event {
            Event::Connected => {
                info!("RESULT: owner trust accepted and streams subscribed: the band is live");
                control::set_band_state("live");
                self.feedback(now, Feedback::Connected);
            }
            Event::Gesture(message) => {
                self.gestures += 1;
                self.last_use = now;
                if let Some(since) = self.napping.take() {
                    info!("NAP: {} {} ({}) came {:.0} s into standby: waking the band", message.finger, message.action, message.derived_action, now - since);
                    self.wake_pending = true;
                }
                let typing = active.as_ref().is_some_and(|a| a.types(self.remote));
                if typing && now >= self.write_awake_until { info!("handwriting: waking (a gesture)"); }
                if typing { self.write_awake_until = now + WRITE_IDLE; }
                info!("gesture #{}: {} {} {}", message.sequence, message.finger, message.action, message.derived_action);
                let released = message.action == "release" || message.derived_action.ends_with("Release");
                let finger = match message.finger.as_str() { "index" => Some(Finger::Index), "middle" => Some(Finger::Middle), _ => None };
                if let Some(finger) = finger.filter(|_| !message.synthetic) {
                    if message.derived_action == "buttonHold" { self.taps.hold(finger); } else if released { self.taps.release(finger, now); }
                }
                if message.finger == "middle" && !message.synthetic && (message.action == "press" || message.derived_action == "buttonPress")
                    && self.swipe.is_none() && active.as_ref().is_some_and(|a| a.kind.computer() && a.profile().swipes(a.kind.host_kind())) {
                    self.swipe = Some(SwipeTrace::new());
                    // A middle tap brings the keyboard up too (motion on, and staying on).
                    self.pointer_warm_until = now + SWIPE_WARM;
                }
                if message.finger == "middle" && released {
                    if let Some(trace) = self.swipe.take() {
                        crate::cardputer::pad::pen(false);
                        if trace.held { self.swiped_trace = Some(trace.points); }
                    }
                    if let Some((handle, _)) = self.talking.take() { self.remote.release(handle); }
                    if let Some(voice) = &mut self.voice { voice.2 = true; }
                    if self.pointing.take().is_some() {
                        info!("POINT: off; index taps click for {POINT_CLICK} s");
                        self.click_until = now + POINT_CLICK;
                    }
                }
                if self.menu.is_some() {
                    // Writing the letter makes the band see pinches and taps: none of them count.
                    let _ = self.router.gesture(&message, now);
                    return;
                }
                if let Some(active) = &active { self.band_events(&message, active, now); }
                if message.finger == "index" && !message.synthetic && crate::games::playing() {
                    if message.action == "press" || message.derived_action == "buttonPress" { crate::games::input(crate::games::Input::Pinch(true)); }
                    else if released { crate::games::input(crate::games::Input::Pinch(false)); }
                }
                if message.finger == "index" && !message.synthetic {
                    if message.action == "press" || message.derived_action == "buttonPress" {
                        // A press after the last one's lost release starts afresh too.
                        if self.pinch_down.is_none_or(|at| now - at >= PRESS_TWICE) {
                            self.flicks = Flicks::default();
                            self.pinch_use = PinchUse::Open;
                            self.pinch_down = Some(now);
                            // A pinch catches a glide, as a finger on a trackpad does.
                            if self.scroller.gliding() { info!("SCROLL: glide caught by a pinch"); self.scroller.stop(); }
                        }
                    } else if released {
                        self.pinch_down = None;
                        self.end_switcher();
                        // A turn let go of before it settled is still a turn.
                        if let Some((steps, _)) = self.dial_pending.take() { self.dial(steps, now); }
                        if let Some((steps, _)) = self.scroll_pending.take() { self.dial_scroll(steps, now); }
                        self.end_dial_scroll(now);
                        self.pinch_use = PinchUse::Open;
                    }
                }
                if message.finger == "index" && !message.synthetic {
                    if message.derived_action == "buttonHold" {
                        // A repeat of the same hold keeps its start (and whether it moved).
                        self.pointer_warm_until = now + if active.as_ref().is_some_and(Active::points) { POINTER_WARM } else { MOTION_WARM };
                        if self.hold.is_none() || now - self.hold_seen > HOLD_LOST {
                            // A flick between the press and the band's hold message counts for the hold.
                            let flicked = self.pinch_down.is_some() && self.flicks.last.is_some();
                            self.hold = Some((now, flicked));
                            self.pointer.moved = 0.0;
                            self.arm_dial = true;
                            if !flicked { self.flicks = Flicks::default(); }
                        }
                        self.hold_seen = now;
                    } else if released {
                        if let Some((since, turned)) = self.hold.take() {
                            if !turned && now - since <= SWITCH_HOLD_MAX {
                                let _ = self.router.gesture(&message, now);
                                return self.gesture(Gesture::IndexHold, now);
                            }
                        }
                    }
                }
                let Some(recognized) = self.router.gesture(&message, now) else { return };
                info!("RECOGNIZED: {recognized:?}");
                // Another gesture ends a chain waiting: it runs first, as swiped so far.
                if !matches!(recognized, Recognized::Swipe(_)) { self.end_chain(now, "another gesture came"); }
                if crate::games::playing() { return self.game_gesture(recognized, now); }
                let Some(active) = active else { return };
                let taps = |finger| active.profile().max_taps(finger, active.kind.host_kind());
                match recognized {
                    Recognized::Tap(tap @ (Tap::IndexTap | Tap::IndexDoubleTap | Tap::MiddleTap | Tap::MiddleDoubleTap)) => {
                        let finger = if matches!(tap, Tap::IndexTap | Tap::IndexDoubleTap) { Finger::Index } else { Finger::Middle };
                        let double = matches!(tap, Tap::IndexDoubleTap | Tap::MiddleDoubleTap);
                        // Just after a swiped word: a tap types the next guess instead.
                        if finger == Finger::Index && self.swiped.as_ref().is_some_and(|(.., until)| now < *until) {
                            return self.next_guess(now);
                        }
                        // Just after the held air mouse: a tap clicks where it left the pointer.
                        if finger == Finger::Index && now < self.click_until {
                            for _ in 0..if double { 2 } else { 1 } { self.remote.click(buttons::LEFT); }
                            info!("POINT: click");
                            self.click_until = now + POINT_CLICK;
                            return;
                        }
                        self.check_taps();
                        if let Some(count) = self.taps.tap(finger, double, now, taps(finger)) {
                            if let Some(gesture) = Gesture::taps(finger, count) { self.gesture(gesture, now); }
                        }
                    }
                    // The pinch: the dial, the pointer or index.hold (above).
                    Recognized::Tap(Tap::IndexHold) => {}
                    Recognized::Tap(Tap::MiddleHold) => {
                        let held = self.palmed(Gesture::MiddleHold, &active, now);
                        let Some(action) = active.action(held).cloned() else { return };
                        // A buzz: it started (speak now, for voice and push-to-talk).
                        match active.profile().buzz(held, active.kind.host_kind()).cloned() {
                            Some(pattern) => self.play(now, &pattern),
                            None => self.feedback(now, Feedback::HoldStart),
                        }
                        match action {
                            Do::Hold(chord) if self.talking.is_none() && self.latched.is_none() => {
                                info!("GESTURE: middle.hold: holding {chord:?}");
                                if let Some(handle) = self.remote.hold(chord.modifiers, chord.usage) { self.talking = Some((handle, now)); }
                            }
                            Do::Hold(_) => {}
                            Do::Media(Media::Voice) if active.kind == Kind::Phone => {
                                info!("GESTURE: middle.hold: holding the voice key (Siri)");
                                if self.voice.is_none() {
                                    if let Some(handle) = self.remote.hold_media(MediaKey::Voice) { self.voice = Some((handle, now, false)); }
                                }
                            }
                            Do::Swipe if active.kind.computer() => {
                                info!("GESTURE: {}: swipe a word", held.name());
                                self.swipe.get_or_insert_with(SwipeTrace::new).held = true;
                                self.pointer_warm_until = now + SWIPE_WARM;
                            }
                            Do::Swipe => {
                                info!("GESTURE: {}: swipe typing is for computers", held.name());
                                self.buzz_long(now);
                            }
                            Do::Point if active.kind.computer() || active.kind == Kind::Phone => {
                                info!("GESTURE: middle.hold: the air mouse, while held");
                                self.pointing = Some(now);
                                self.pointer.carry = [0.0; 2];
                                self.pointer_warm_until = now + POINTER_WARM;
                            }
                            action => { info!("GESTURE: {}: {action:?}", held.name()); self.perform(&action, held, &active.set, now); }
                        }
                    }
                    Recognized::Swipe(swipe) => self.chain_swipe(match swipe {
                        Swipe::Up => Gesture::SwipeUp, Swipe::Down => Gesture::SwipeDown,
                        Swipe::Left => Gesture::SwipeLeft, Swipe::Right => Gesture::SwipeRight,
                    }, now),
                }
            }
            Event::Orientation(q) => {
                self.orientations += 1;
                let up = up_in_band(q);
                self.up = Some(up);
                self.up_at = now;
                let roll = roll_or(up, f64::NAN);
                if roll.is_finite() { control::set_palm_roll(roll); }
            }
            Event::Motion { timestamp_us, gyro } => {
                self.motion += 1;
                let flicks = active.as_ref().is_some_and(|a| a.profile().flicks(a.kind.host_kind()));
                let swipes = active.as_ref().is_some_and(|a| a.kind.computer() && a.profile().swipes(a.kind.host_kind()));
                self.point(timestamp_us, gyro, now, active.as_ref().is_some_and(Active::points), swipes, hand);
                if let Some(direction) = self.flick(gyro, now, flicks, hand) { self.gesture(direction.gesture(), now); }
            }
            Event::DialState(on) => {
                info!("pinch dial {}", if on { "engaged" } else { "released" });
                self.knob.reset();
                if !on { self.end_dial_scroll(now); }
            }
            // A pointer profile: a pinch's turn moves the pointer (`point`), not the dial.
            Event::DialTurn(_) if self.menu.is_some() || active.as_ref().is_some_and(Active::points) => {}
            // Motion streams in a pinch for flicks too (`host:next` is everywhere): with no dial
            // bound, a turn is nothing, not a turned index.hold (the menu) or a pinch kept from flicking.
            Event::DialTurn(_) if !crate::games::playing()
                && !active.as_ref().is_some_and(|a| a.action(Gesture::DialCw).is_some() || a.action(Gesture::DialCcw).is_some()) => {}
            Event::DialTurn(delta) => {
                // kinesis: on the left wrist the gyro-derived rotation is reversed.
                let delta = if hand == Some(Hand::Left) { -delta } else { delta };
                // Bound to a scroll: a smooth wheel, not steps (scroll.rs).
                let gesture = if delta > 0.0 { Gesture::DialCw } else { Gesture::DialCcw };
                if let Some(Do::Scroll(n)) = active.as_ref().and_then(|a| a.action(gesture)) {
                    if let PinchUse::Flicked(_) = self.pinch_use { return; }
                    let per_degree = f64::from(*n) / VolumeKnob::DETENT;
                    let steps = self.scroller.turn(delta, per_degree, now);
                    if steps == 0.0 { return; }
                    if let Some(hold) = self.hold.as_mut() { hold.1 = true; }
                    let flicks = active.as_ref().is_some_and(|a| a.profile().flicks(a.kind.host_kind()));
                    if flicks && self.pinch_use == PinchUse::Open {
                        self.scroll_pending.get_or_insert((0.0, now)).0 += steps;
                    } else {
                        self.dial_scroll(steps, now);
                    }
                    self.scroll_tick.0 += delta.abs();
                    if self.scroll_tick.0 >= VolumeKnob::DETENT && now - self.scroll_tick.1 >= VolumeKnob::MIN_INTERVAL {
                        self.scroll_tick.0 = 0.0;
                        self.scroll_tick.1 = now;
                        self.play(now, &[DIAL_TICK]);
                    }
                    return;
                }
                let step = self.knob.turn(delta, now);
                if step == 0 { return; }
                // A pinch that flicked: its turns are the flick's.
                if let PinchUse::Flicked(at) = self.pinch_use {
                    info!("DIAL: {step:+} dropped {:.0} ms after a flick", (now - at) * 1e3);
                    return;
                }
                if let Some(hold) = self.hold.as_mut() { hold.1 = true; }
                let flicks = active.as_ref().is_some_and(|a| a.profile().flicks(a.kind.host_kind()));
                if flicks && self.pinch_use == PinchUse::Open {
                    let pending = self.dial_pending.get_or_insert((0, now));
                    pending.0 += step;
                    info!("DIAL: {step:+} held ({:+} waiting {:.0} ms)", pending.0, (now - pending.1) * 1e3);
                } else {
                    self.dial(step, now);
                }
            }
            Event::BatteryStatus(Some(status)) => {
                let detail = self.battery_detail.take();
                let shown = |value: Option<String>| value.unwrap_or_else(|| "?".into());
                match detail {
                    Some(d) => info!("battery {}% charging {:?} · {} mV, {} mA, {} °C, counter {}", status.level, status.charging,
                                     shown(d.millivolts.map(|v| v.to_string())), shown(d.milliamps.map(|v| v.to_string())),
                                     shown(d.temperature_c.map(|v| format!("{v:.1}"))), shown(d.counter.map(|v| v.to_string()))),
                    None => info!("battery {}% charging {:?}", status.level, status.charging),
                }
                control::set_band_battery(status.level, status.charging, detail);
                self.remote.set_battery(status.level);
            }
            Event::Handedness(hand) => {
                info!("band hand setting: {hand:?}");
                control::set_band_hand(Some(match hand { Hand::Left => "left", Hand::Right => "right" }));
            }
            Event::HandednessFailure(message) => warn!("hand: {message}"),
            Event::HapticsFinished { rpc_success, .. } if !rpc_success => warn!("haptics not confirmed by the band"),
            _ => {}
        }
    }

    /// Standby when asked or after `power nap` minutes unused, active again on a gesture or `band
    /// wake`: the `ConfigReq` to send.
    fn nap(&mut self, session: &mut BandSession, now: f64) -> Option<Vec<u8>> {
        if !session.streams_enabled() { return None; }
        let busy = self.hold.is_some() || self.pointing.is_some() || self.menu.is_some() || self.latched.is_some() || self.talking.is_some()
            || self.voice.is_some() || self.burst.is_some() || session.motion_on() || session.band_writing() || crate::ancs::ringing()
            || crate::games::playing();
        if busy || self.last_use == 0.0 { self.last_use = now; }
        let minutes = control::nap_minutes();
        let (nap, why) = match control::take_nap_request() {
            Some(true) if self.napping.is_none() => (true, "asked".to_string()),
            Some(false) if self.napping.is_some() => { self.napping = None; self.wake_pending = true; (false, String::new()) }
            _ if minutes > 0 && self.napping.is_none() && !busy && now - self.last_use >= f64::from(minutes) * 60.0 =>
                (true, format!("nothing used for {minutes} min")),
            _ => (false, String::new()),
        };
        let state = if nap { 1 } else if std::mem::take(&mut self.wake_pending) { 2 } else { return None };
        match session.write_config(&[0x30, state]) {
            Ok(bytes) => {
                if nap { self.napping = Some(now); info!("NAP: the band to standby ({why})"); } else { info!("NAP: the band to active"); }
                Some(bytes)
            }
            Err(error) => { warn!("NAP: {error}"); None }
        }
    }

    /// Handwriting on or off as the mode asks, what it wrote typed, queued haptics. Returns bytes
    /// for the band.
    pub fn poll(&mut self, session: &mut BandSession, now: f64) -> Vec<u8> {
        // Here, not as the band's message comes in: the decoder's thread waits for it.
        static PROBED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
        if !PROBED.swap(true, std::sync::atomic::Ordering::Relaxed) {
            info!("PROBE: poll: {} B of stack left here, {} B never used", crate::memory::stack_left(), crate::memory::own_stack_unused());
        }
        if let Some(trace) = self.swiped_trace.take() { self.decode_swipe(trace, now); }
        control::expire_forced();
        if let Some(bytes) = self.nap(session, now) { return bytes; }
        if session.streams_enabled() {
            if let Some(body) = control::take_probe_config() {
                match session.probe_config(&body, now) {
                    Ok(bytes) => return bytes,
                    Err(error) => warn!("band config: {error}"),
                }
            }
        }
        let field = control::MOTION_FIELD.load(std::sync::atomic::Ordering::Relaxed);
        if field != self.motion_field && session.streams_enabled() {
            self.motion_field = field;
            match session.set_motion_fields((field != 0).then_some(field)) {
                Ok(bytes) if !bytes.is_empty() => return bytes,
                Ok(_) => {}
                Err(error) => warn!("motion fields: {error}"),
            }
        }
        if let Some((steps, since)) = self.dial_pending {
            if now - since >= DIAL_SETTLE {
                self.dial_pending = None;
                self.dial(steps, now);
            }
        }
        if let Some((steps, since)) = self.scroll_pending {
            if now - since >= DIAL_SETTLE {
                self.scroll_pending = None;
                self.dial_scroll(steps, now);
            }
        }
        let generation = self.remote.generation();
        if generation != self.scroll_for {
            self.scroll_for = generation;
            self.scroller.stop();
        }
        self.scroller.take_test(now);
        if let Some(wheel) = self.scroller.poll(now) { self.remote.mouse(0, 0, 0, wheel); }
        // A lost release would leave ⌥Space held: let go after a minute whatever happens.
        if let Some((handle, since)) = self.talking {
            if now - since > 60.0 {
                warn!("push-to-talk held 60 s without a release from the band: letting go");
                self.remote.release(handle);
                self.talking = None;
            }
        }
        if let Some((handle, since)) = self.latched {
            if now - since > bandit_profiles::LATCH_SECONDS {
                warn!("a latched key held {:.0} s: letting go", bandit_profiles::LATCH_SECONDS);
                self.remote.release(handle);
                self.latched = None;
                self.buzz_long(now);
            }
        }
        if let Some((handle, since, let_go)) = self.voice {
            if (let_go && now - since >= VOICE_MIN) || now - since > 60.0 {
                self.remote.release_media(handle);
                self.voice = None;
            }
        }
        // Where gestures go now, by the host's number in the ring: 1, 2, 3 short buzzes... (or
        // the set's own `host.phone` / `host.computer` pattern).
        if let Some((kind, number)) = self.remote.take_switched() {
            let moment = if kind == Kind::Phone { Feedback::HostPhone } else { Feedback::HostComputer };
            if crate::profiles::current().custom.contains(&moment) { self.feedback(now, moment) }
            else { self.play(now, &bandit_profiles::count_pattern(number)) }
        }
        if let Some(pattern) = self.remote.take_profile_switched() {
            self.play(now, &pattern);
            // Into a pointer profile (the air mouse's mode): motion starts now, not at the first pinch.
            if self.active().is_some_and(|a| a.points()) { self.pointer_warm_until = now + POINTER_WARM; }
            if self.active().is_some_and(|a| a.profile().swipes(a.kind.host_kind())) { self.pointer_warm_until = now + SWIPE_WARM; }
        }
        if let Some(alert) = self.remote.take_alert() { self.buzz_alert(now, alert); }
        if let Some(pattern) = self.remote.take_play() { self.play(now, &pattern); }
        let pulses = crate::games::pulses();
        if !pulses.is_empty() { self.play(now, &pulses); }
        if self.switcher.is_some_and(|(_, since)| now - since > SWITCHER_MAX) {
            warn!("app switcher held {SWITCHER_MAX} s without the pinch letting go: letting go");
            self.end_switcher();
        }
        if crate::ancs::ringing() && now >= self.next_ring {
            let pattern = crate::profiles::current().feedback(Feedback::CallRinging).cloned().unwrap_or_default();
            self.play(now, &pattern);
            self.next_ring = now + RING_EVERY.max(f64::from(bandit_profiles::pattern_ms(&pattern)) / 1000.0 + 1.0);
        }
        self.check_taps();
        for (finger, count) in self.taps.poll(now) {
            // The first may switch host or profile: the other finger's taps were for the old one.
            if self.remote.generation() != self.taps_for { break; }
            if let Some(gesture) = Gesture::taps(finger, count) { self.gesture(gesture, now); }
        }
        self.poll_chain(now);
        let active = self.active();
        // Wrist motion streams ~70 messages a second: only while a pinch hold can use it, in a
        // profile that has a use for it (the dial, or the pointer).
        let uses_motion = active.as_ref().is_some_and(|a| a.profile().uses_motion(a.kind.host_kind()) || a.profile().swipes(a.kind.host_kind()));
        let warm = active.as_ref().is_some_and(|a| a.points() || a.profile().uses_motion(a.kind.host_kind()) || a.profile().swipes(a.kind.host_kind())) && now < self.pointer_warm_until;
        let pinching = self.hold.is_some() && now - self.hold_seen < HOLD_LOST || self.pinch_down.is_some_and(|at| now - at < HOLD_LOST)
            || self.pointing.is_some_and(|at| now - at < POINT_MAX) || self.swipe.is_some();
        // The gesture lab shows every pinch's swings, flicks bound or not.
        // A profile with palm ways reads the palm at every gesture: the band's orientation all along.
        let palms = active.as_ref().is_some_and(|a| a.profile().palms(a.kind.host_kind()))
            || control::PALM_CALIBRATING.load(std::sync::atomic::Ordering::Relaxed);
        let want_motion = ((uses_motion || control::lab_on() || self.pointing.is_some()) && (warm || pinching) && self.menu.is_none()) || palms
            || control::FORCE_MOTION.load(std::sync::atomic::Ordering::Relaxed) || crate::games::wants_motion();
        // Motion was off when the pinch began, so band-core's dial wouldn't arm by itself.
        if std::mem::take(&mut self.arm_dial) && want_motion { session.arm_dial(now); }
        if want_motion != session.motion_on() && session.streams_enabled() {
            match session.set_motion(want_motion) {
                Ok(bytes) if !bytes.is_empty() => return bytes,
                Ok(_) => {}
                Err(error) => warn!("motion: {error}"),
            }
        }
        // The band's handwriting model costs battery: only while a typing profile is active on a
        // computer and writing isn't idle (`WRITE_IDLE`), or the letter menu is open.
        let write_mode = active.as_ref().is_some_and(|a| a.types(self.remote));
        if write_mode && !self.was_typing { self.write_awake_until = now + WRITE_IDLE; }
        self.was_typing = write_mode;
        let write_awake = write_mode && now < self.write_awake_until;
        if let Some(burst) = &mut self.burst {
            if burst.until.is_none() && session.band_writing() { burst.until = Some(now + burst.seconds); }
            let over = match burst.until {
                Some(until) => now >= until,
                None => now - burst.asked > MENU_START_MAX,
            };
            if over || burst.generation != self.remote.generation() {
                info!("WRITE: off ({})", if burst.generation != self.remote.generation() { "the host or profile changed" }
                                          else if burst.until.is_some() { "nothing written for a while" } else { "the band didn't start writing" });
                self.burst = None;
            }
        }
        let bursting = self.burst.is_some();
        let forced = control::FORCE_WRITING.load(std::sync::atomic::Ordering::Relaxed);
        let want = session.streams_enabled() && (write_awake || bursting || self.menu.is_some() || forced);
        if want == session.band_writing() { self.quiet_off = false; }
        if want != session.band_writing() && now - self.last_writing_request >= 3.0 {
            self.last_writing_request = now;
            match session.set_band_handwriting(want) {
                Ok(bytes) => {
                    let for_menu = self.menu.is_some() || std::mem::take(&mut self.quiet_off);
                    info!("handwriting {}", match (want, for_menu) {
                        (true, true) => "ON for the letter menu",
                        (true, false) if bursting => "ON: write on any surface until you stop for a while",
                        (true, false) => "ON: write on any surface, letters are typed on the computer",
                        (false, _) if write_mode => "asleep (nothing written for a while; any write-mode gesture wakes it)",
                        (false, _) => "off",
                    });
                    // Write now, or stopped. (The menu buzzes for itself.)
                    if !for_menu { self.feedback(now, if want { Feedback::WriteOn } else { Feedback::WriteOff }); }
                    return bytes;
                }
                Err(error) => {
                    warn!("handwriting: {error}");
                    if self.menu.is_some() {
                        // No handwriting now: a pinch hold switches host, as it did before the menu.
                        self.close_menu(now);
                        if !self.remote.step(true) { self.buzz_long(now); }
                    }
                }
            }
        }
        if let Some(menu) = &mut self.menu {
            let started = menu.writing_since.is_none() && session.band_writing();
            if started { menu.writing_since = Some(now); }
            let expired = match menu.writing_since {
                Some(since) => now - since > MENU_WINDOW,
                None => now - menu.opened > MENU_START_MAX,
            };
            if started {
                // What the band wrote before the menu opened isn't the menu's letter.
                session.take_written();
                // Write the letter now.
                self.feedback(now, Feedback::MenuReady);
            } else if expired {
                info!("MENU: no letter written");
                self.close_menu(now);
                self.buzz_long(now);
            }
        }
        for written in session.take_written() {
            if self.menu.as_ref().is_some_and(|menu| menu.writing_since.is_some()) {
                use band_core::handwriting::{group, PAUSE, SPACE};
                if written.index == PAUSE || group(written.index) == SPACE { continue; }
                let letter = menu_letter(&written);
                self.menu_letter(letter, now);
            } else if self.menu.is_none() && (write_mode || self.burst.is_some()) && now - self.menu_closed > 1.0 {
                // Pauses and symbols that type nothing don't keep the model awake.
                if self.type_symbol(written.index) {
                    self.write_awake_until = now + WRITE_IDLE;
                    if let Some(burst) = &mut self.burst { burst.until = Some(now + burst.seconds); }
                }
            }
        }
        if let Some(&(due, command)) = self.haptics.front() {
            if now >= due && session.haptics_ready() {
                self.haptics.pop_front();
                return session.send_haptics(command, now).unwrap_or_default();
            }
        }
        Vec::new()
    }
}

/// A gyro step (band frame, °/s) as the pointer's and flicks' x right, y up, for a pinch at
/// `roll`: the forearm's turn about the vertical is x, its tilt about the axis across it is y
/// (a right wrist's; the caller flips y on the left). Not `draw::project`: handwriting's frame
/// sits 37.7° off these axes (`draw::FRAME_ROLL`), so a turn left or right went diagonal and a
/// clean swing never passed `FLICK_DOMINANCE` (0.16.2 and before).
fn screen(step: [f64; 3], roll: f64) -> [f64; 2] {
    let forearm = to_forearm(step, roll);
    [-forearm[2], forearm[0]]
}

impl Controller<'_> {
    /// The wrist's roll about the forearm now (degrees), from the band's orientation; palm down
    /// until the first sample, or while the forearm points nearly straight up or down.
    fn roll(&self) -> f64 { self.up.map_or(RIGHT_PALM_DOWN_ROLL, |up| roll_or(up, RIGHT_PALM_DOWN_ROLL)) }

    /// One gyro sample: in a pointer profile with a pinch held, a pointer move (`screen`). The gyro's resting offset is
    /// learned from every still sample: motion streams only during pinch holds (`poll`).
    fn point(&mut self, timestamp_us: u64, raw: [f64; 3], now: f64, points: bool, swipes: bool, hand: Option<Hand>) {
        let roll = self.roll();
        let pointer = &mut self.pointer;
        let dt = pointer.last_us.replace(timestamp_us).map(|last| timestamp_us.saturating_sub(last) as f64 / 1e6);
        let Some(dt) = dt.filter(|dt| *dt > 0.0 && *dt <= SWIPE_GAP) else { return };
        // Swipe typing: the wrist moves the keyboard's dot, pen up or down, in the air mouse's
        // frame; a word being swiped is where the pen went (every sample, however slow: a small
        // eyes-free stroke is all small motions).
        if swipes || self.swipe.is_some() {
            let [x, y] = screen(pointer.bias.rate(raw), roll);
            let y = if hand == Some(Hand::Left) { -y } else { y };
            let at = crate::cardputer::pad::moved([x, y], dt, self.swipe.is_some());
            if let Some(trace) = self.swipe.as_mut() { trace.push(at); }
        }
        if dt > MAX_DT { return; }
        let clutched = self.menu.is_none()
            && (points && self.hold.is_some() && now - self.hold_seen < HOLD_LOST || self.pointing.is_some_and(|at| now - at < POINT_MAX));
        // Not while a word is swiped: its slow corners and pauses (under 3 °/s) would be learnt
        // as the gyro's offset, and drift the rest of the stroke.
        if self.swipe.is_none() { pointer.bias.learn(raw, dt); }
        if !clutched {
            pointer.carry = [0.0; 2];
            return;
        }
        let [x, y] = screen(pointer.bias.rate(raw), roll);
        // The frame is a right wrist's: on the left the band sits turned over, and up comes out
        // as down (left and right agree; the dial mirrors its turn the same way).
        let y = if hand == Some(Hand::Left) { -y } else { y };
        let rate = x.hypot(y);
        if rate < POINTER_DEADZONE { return; }
        pointer.moved += rate * dt;
        if pointer.moved > POINTER_MOVED {
            if let Some(hold) = self.hold.as_mut() { hold.1 = true; }
        }
        let settings = self.remote.mouse_settings();
        let gain = f64::from(settings.speed) * POINTER_GAIN * dt;
        let sign = |flip: bool| if flip { -1.0 } else { 1.0 };
        // HID y grows downwards.
        let wanted = [pointer.carry[0] + x * gain * sign(settings.flip_x), pointer.carry[1] - y * gain * sign(settings.flip_y)];
        let counts = wanted.map(|v| v.round().clamp(-127.0, 127.0));
        pointer.carry = [wanted[0] - counts[0], wanted[1] - counts[1]];
        if counts != [0.0, 0.0] {
            self.remote.mouse(0, counts[0] as i8, counts[1] as i8, 0);
        }
    }
}

impl Controller<'_> {
    /// One gyro sample during a pinch, in a profile with flicks: a flick's direction, once per
    /// flick. Uses the air mouse's frame and its learned gyro offset (`point` learns it first).
    fn flick(&mut self, raw: [f64; 3], now: f64, enabled: bool, hand: Option<Hand>) -> Option<Direction> {
        let pinching = self.menu.is_none() && (self.hold.is_some() && now - self.hold_seen < HOLD_LOST || self.pinch_down.is_some_and(|at| now - at < HOLD_LOST));
        let lab = control::lab_on();
        if !(enabled || lab) || !pinching {
            self.flicks.armed = false;
            self.flicks.swing = None;
            return None;
        }
        let [x, y] = screen(self.pointer.bias.rate(raw), self.roll());
        let y = if hand == Some(Hand::Left) { -y } else { y };
        let rate = x.hypot(y);
        let flicks = &mut self.flicks;
        // The lab: each swing's peak, once it's over.
        if rate >= SWING_RATE {
            if flicks.swing.is_none_or(|(peak, ..)| rate > peak) {
                let fired = flicks.swing.is_some_and(|(.., fired)| fired);
                flicks.swing = Some((rate, x, y, fired));
            }
        } else if let Some((peak, px, py, fired)) = flicks.swing.take() {
            if lab { info!("LAB {} {} {peak:.0}", if fired { "flick" } else { "swing" }, Direction::of(px, py).name()); }
        }
        if rate < FLICK_REARM {
            flicks.armed = true;
            return None;
        }
        let (major, minor) = if x.abs() >= y.abs() { (x.abs(), y.abs()) } else { (y.abs(), x.abs()) };
        if !enabled || self.pinch_use == PinchUse::Dial || !flicks.armed || rate < FLICK_RATE || major < FLICK_DOMINANCE * minor { return None; }
        let direction = Direction::of(x, y);
        flicks.armed = false;
        if flicks.last.is_some_and(|(last, at)| last.opposite() == direction && now - at < FLICK_RETURN) { return None; }
        flicks.last = Some((direction, now));
        if let Some(swing) = flicks.swing.as_mut() { swing.3 = true; }
        self.pinch_use = PinchUse::Flicked(now);
        let dropped = self.dial_pending.take().map_or(0, |(steps, _)| steps) + self.scroll_pending.take().map_or(0.0, |(steps, _)| steps) as i32;
        info!("FLICK: {} at {rate:.0}°/s; {dropped:+} dial step(s) dropped", direction.name());
        // A pinch that flicked isn't index.hold when it lets go.
        if let Some(hold) = self.hold.as_mut() { hold.1 = true; }
        Some(direction)
    }
}

impl Controller<'_> {
    /// A swiped word's trace: the likeliest word typed (and a space), the rest kept for `next_guess`.
    /// Over the Cardputer's keyboard it's decoded `glanced` (where it ran is a soft prior: the
    /// screen may not be looked at); headless or in the swipe lab, by shape alone. Either way with
    /// the person's keyboard as learnt so far.
    fn decode_swipe(&mut self, trace: Vec<[f32; 2]>, now: f64) {
        // The word before wasn't backed out (`gesture` forgets it): the person kept it.
        if let Some((kept, word)) = self.kept.take() { self.learn(&kept, word); }
        if trace.len() < SWIPE_MIN_SAMPLES {
            return info!("SWIPE: {} samples, too few: nothing typed (is wrist motion on?)", trace.len());
        }
        let (mut lo, mut hi) = ([f32::INFINITY; 2], [f32::NEG_INFINITY; 2]);
        for p in &trace {
            for axis in 0..2 { lo[axis] = lo[axis].min(p[axis]); hi[axis] = hi[axis].max(p[axis]); }
        }
        let across = (hi[0] - lo[0]).hypot(hi[1] - lo[1]) * crate::cardputer::pad::KEY_DEGREES as f32;
        if across < SWIPE_MIN_TURN {
            return info!("SWIPE: {} samples, {across:.2} degrees across: too small, nothing typed", trace.len());
        }
        let label = crate::cardputer::pad::lab_prompt();
        let glanced = crate::cardputer::pad::on_screen() && label.is_none();
        // The trace, for tuning the decoder on real swipes (swipe's `replay` example reads these;
        // a label is the word the swipe lab asked for).
        if let Some(word) = label { info!("SWIPE label: {word}"); }
        info!("SWIPE: {} samples in key widths, {across:.1} degrees across, {}", trace.len(),
              if glanced { "over the keyboard on screen (location a soft prior)" } else if label.is_some() { "swipe lab: shape only" } else { "no screen: shape only" });
        for (i, chunk) in trace.chunks(50).enumerate() {
            info!("SWIPE trace {i}: {}", chunk.iter().map(|[x, y]| format!("{x:.2},{y:.2}")).collect::<Vec<_>>().join(" "));
        }
        let started = std::time::Instant::now();
        let mut decoder = if glanced { swipe::Decoder::glanced(LEXICON) } else { swipe::Decoder::new(LEXICON) };
        decoder.prior = self.habits.prior();
        let decoded = crate::memory::run_on(c"decode", SWIPE_STACK, 1, || {
            let mut guesses = [None; SWIPE_GUESSES];
            decoder.decode(&trace, &mut guesses);
            (guesses, crate::memory::own_stack_unused())
        });
        let Some((guesses, unused)) = decoded else {
            warn!("SWIPE: couldn't start the decoder ({} B of stack): nothing typed", SWIPE_STACK);
            return self.buzz_long(now);
        };
        let words: Vec<&'static str> = guesses.iter().flatten().map(|guess| guess.word).collect();
        let scores: Vec<f32> = guesses.iter().flatten().map(|guess| guess.score).collect();
        let sure = scores.len() < 2 || scores[1] - scores[0] >= SWIPE_SURE;
        info!("SWIPE: {} in {} ms ({} samples; {}, habits from {:.0} words; {unused} B of the decoder's stack unused)", guesses.iter().flatten().map(|g| format!("{} {:.1}", g.word, g.score)).collect::<Vec<_>>().join(", "),
              started.elapsed().as_millis(), trace.len(), if sure { "sure" } else { "unsure" }, self.habits.words());
        let Some(first) = words.first().copied() else { return self.buzz_long(now) };
        // One firm tick, sure; two light ones, not (the set's gesture buzz off: neither).
        if crate::profiles::current().feedback(Feedback::Gesture).is_some() {
            self.play(now, if sure { &SWIPE_SURE_TICK[..] } else { &SWIPE_UNSURE_TICKS[..] });
        }
        if let Some(label) = label {
            // The lab types nothing: it scores the guess, and learns from the swipe when the
            // label was among the guesses (as a person would have picked it).
            let rank = crate::cardputer::pad::lab_result(label, &words);
            info!("SWIPE LAB: {label}: {}", rank.map_or("not guessed".to_string(), |r| if r == 0 { "first".to_string() } else { format!("guess {}", r + 1) }));
            if rank.is_some() { self.learn(&trace, label); }
            return;
        }
        self.remote.type_text(&format!("{first} "));
        crate::cardputer::note(format!("{first}    {}", words[1..].join("  ")));
        crate::cardputer::pad::guesses(&words, 0);
        self.swiped = Some((words, 0, now + SWIPE_PICK));
        self.kept = Some((trace, first));
    }

    /// The person kept `word` for `trace`: their keyboard's size, squash and turn learnt from it.
    fn learn(&mut self, trace: &[[f32; 2]], word: &str) {
        let mut decoder = swipe::Decoder::new(LEXICON);
        decoder.prior = self.habits.prior();
        let Some(fitted) = crate::memory::run_on(c"decode", SWIPE_STACK, 1, || decoder.measure(trace, word)).flatten() else { return };
        self.habits.learn(&fitted);
        if let Some(prior) = self.habits.prior() {
            info!("SWIPE: kept {word}: keys {:.2} trace units (+-{:.0}%), squash {:.2}, turn {:.0} degrees, from {:.0} words",
                  prior.scale[0].exp(), prior.scale[1] * 100.0, prior.aspect[0].exp(), prior.turn[0].to_degrees(), self.habits.words());
        }
    }

    /// An index tap just after a swiped word: it's erased and the next guess typed instead.
    fn next_guess(&mut self, now: f64) {
        let Some((words, index, until)) = self.swiped.as_mut() else { return };
        for _ in 0..=words[*index].len() { self.remote.send(Action::Key { modifiers: 0, usage: keys::BACKSPACE }); }
        *index = (*index + 1) % words.len();
        *until = now + SWIPE_PICK;
        let word = words[*index];
        if let Some((_, kept)) = self.kept.as_mut() { *kept = word; }
        info!("SWIPE: next guess {word}");
        self.remote.type_text(&format!("{word} "));
        crate::cardputer::note(format!("{word}    guess {} of {}", *index + 1, words.len()));
        crate::cardputer::pad::guesses(words, *index);
    }

    /// The palm's way now (`PALM_FRESH`), from the band's roll against this wrist's calibration.
    fn facing(&mut self, now: f64) -> Option<(bandit_profiles::Facing, f64)> {
        use band_core::controls::palm::{Palm, PalmCalibration};
        let up = self.up.filter(|_| now - self.up_at <= PALM_FRESH)?;
        let roll = roll_or(up, f64::NAN);
        if !roll.is_finite() { return None; }
        let (down_roll, up_roll) = { let palm = control::palm(); (palm.down, palm.up) };
        self.facing = PalmCalibration { down_roll, up_roll }.position(roll, self.facing);
        let facing = match self.facing { Palm::Down => bandit_profiles::Facing::Down, Palm::Side => bandit_profiles::Facing::Side, Palm::Up => bandit_profiles::Facing::Up };
        Some((facing, roll))
    }

    /// The gesture with the palm's way, when the profile binds that (`palmUp.index.tap`), else as is.
    fn palmed(&mut self, gesture: Gesture, active: &Active, now: f64) -> Gesture {
        if !active.profile().palms(active.kind.host_kind()) || gesture.with_palm(bandit_profiles::Facing::Up).is_none() { return gesture; }
        let Some((facing, roll)) = self.facing(now) else {
            info!("PALM: {}: no orientation from the band, the plain gesture", gesture.name());
            return gesture;
        };
        let palmed = gesture.with_palm(facing).filter(|g| active.action(*g).is_some());
        info!("PALM: {} at {roll:.0}° is {}{}", gesture.name(), facing.key(), if palmed.is_some() { "" } else { " (unbound: the plain gesture)" });
        palmed.unwrap_or(gesture)
    }

    /// Wheel steps (+ up) from the dial bound to a scroll: the pinch is the dial's from now on.
    fn dial_scroll(&mut self, steps: f64, now: f64) {
        self.pinch_use = PinchUse::Dial;
        self.last_use = now;
        self.scroll_tick.2 += steps;
        self.scroller.add(steps);
    }

    /// The pinch let go of the dial: a fast turn glides on, and the scroll is logged.
    fn end_dial_scroll(&mut self, now: f64) {
        if self.scroll_tick.2 != 0.0 { info!("SCROLL: dial {:+.0} steps", self.scroll_tick.2); }
        self.scroll_tick = (0.0, f64::NEG_INFINITY, 0.0);
        self.scroller.let_go(now);
    }

    /// Dial steps (+ clockwise) as dial.cw or dial.ccw: the pinch is the dial's from now on.
    fn dial(&mut self, steps: i32, now: f64) {
        if steps == 0 { return; }
        self.pinch_use = PinchUse::Dial;
        let gesture = if steps > 0 { Gesture::DialCw } else { Gesture::DialCcw };
        info!("DIAL: {steps:+} sent");
        let bound = self.active().is_some_and(|a| a.action(gesture).is_some());
        for _ in 0..steps.unsigned_abs() { self.gesture(gesture, now); }
        if bound { self.play(now, &[DIAL_TICK]); }
    }
}

impl Controller<'_> {
    /// The chains bound on the active host (none: every swipe is plain, at once).
    fn bound_chains(&self) -> Vec<Chain> {
        self.active().map(|a| a.profile().chains(a.kind.host_kind())).unwrap_or_default()
    }

    /// Forgets a chain swiped for another host or profile (dropped, not run somewhere else).
    fn check_chain(&mut self) {
        let generation = self.remote.generation();
        if generation == self.chains_for { return; }
        self.chains_for = generation;
        if let Some(chain) = self.chains.pending() {
            info!("CHAIN: {} dropped: the host or profile changed", chain.letters());
            self.chains.clear();
            crate::cardputer::chain(None);
        }
    }

    /// A thumb swipe, through the profile's chains (`Chains`): a plain swipe at once if it starts
    /// none, else a tick and a wait for the next.
    fn chain_swipe(&mut self, swipe: Gesture, now: f64) {
        self.check_chain();
        let bound = self.bound_chains();
        if bound.is_empty() { return self.gesture(swipe, now); }
        let gap = now - std::mem::replace(&mut self.chain_last, now);
        // What waited, if this swipe breaks it off: how long since its first swipe.
        let waited = self.chains.age(now);
        let steps = self.chains.swipe(swipe, now, &bound);
        let last = steps.len() - 1;
        for (i, step) in steps.into_iter().enumerate() {
            let own = i == last;
            if own && matches!(step, ChainStep::Wait(_) | ChainStep::Chain(_)) { self.play(now, &[DIAL_TICK]); }
            let why = if !own { "the next swipe went off it".into() }
                      else if gap < 10.0 { format!("{:.0} ms after the last swipe", gap * 1e3) } else { "the first swipe in a while".into() };
            // A swipe of its own (it starts no chain) runs at once.
            let age = match step { ChainStep::Swipe(_) if own => None, _ if own => Some(self.chains.age(now)), _ => Some(waited) };
            self.chain_step(step, now, &bound, age, &why);
            // It switched the host or profile: what's left was swiped for the old one.
            if self.remote.generation() != self.chains_for { return self.check_chain(); }
        }
    }

    /// The chain waiting, once `CHAIN_GAP` passes with no swipe.
    fn poll_chain(&mut self, now: f64) {
        self.check_chain();
        if self.chains.pending().is_none() { return; }
        let bound = self.bound_chains();
        let age = Some(self.chains.age(now));
        if let Some(step) = self.chains.poll(now, &bound) { self.chain_step(step, now, &bound, age, "nothing followed"); }
    }

    /// The chain waiting, now (`why`): another gesture came.
    fn end_chain(&mut self, now: f64, why: &str) {
        self.check_chain();
        if self.chains.pending().is_none() { return; }
        let bound = self.bound_chains();
        let age = Some(self.chains.age(now));
        if let Some(step) = self.chains.finish(&bound) { self.chain_step(step, now, &bound, age, why); }
    }

    /// What swipes came to: a wait (the Cardputer lists the ways on), a chain's or a plain swipe's
    /// action, or a dead end. `age`: since the chain's first swipe (None: a swipe that waited not at all).
    fn chain_step(&mut self, step: ChainStep, now: f64, bound: &[Chain], age: Option<f64>, why: &str) {
        let ms = age.unwrap_or(0.0) * 1e3;
        match step {
            ChainStep::Wait(chain) => {
                info!("CHAIN: {} waits {:.0} ms for more ({why})", chain.letters(), bandit_profiles::CHAIN_GAP * 1e3);
                let Some(active) = self.active() else { return };
                let stop = if chain.len() == 1 { chain.swipes().next() } else { Some(Gesture::Chain(chain)) };
                let mut ways: Vec<(String, &Do)> = stop.and_then(|g| active.action(g)).map(|a| (String::new(), a)).into_iter().collect();
                for longer in bound.iter().filter(|b| b.len() > chain.len() && b.starts_with(chain)) {
                    if let Some(action) = active.action(Gesture::Chain(*longer)) { ways.push((longer.letters()[chain.len()..].to_string(), action)); }
                }
                crate::cardputer::chain(Some((chain.letters(), ways)));
            }
            ChainStep::Chain(chain) => {
                info!("CHAIN: {} runs, {ms:.0} ms from its first swipe ({why})", chain.letters());
                crate::cardputer::chain(None);
                self.gesture(Gesture::Chain(chain), now);
            }
            ChainStep::Swipe(swipe) => {
                if age.is_some() { info!("CHAIN: {} on its own after {ms:.0} ms ({why})", swipe.name()); }
                else { info!("CHAIN: {} starts no chain: at once", swipe.name()); }
                crate::cardputer::chain(None);
                self.gesture(swipe, now);
            }
            ChainStep::Dead(chain) => {
                info!("CHAIN: {} is a dead end after {ms:.0} ms ({why})", chain.letters());
                crate::cardputer::chain(None);
                self.play(now, &CHAIN_DEAD);
            }
        }
    }
}

impl Drop for Controller<'_> {
    /// The band went away mid push-to-talk: don't leave ⌥Space held on the computer.
    fn drop(&mut self) {
        crate::cardputer::menu(false);
        crate::cardputer::chain(None);
        if let Some((handle, _)) = self.talking.take() { self.remote.release(handle); }
        if let Some((handle, _)) = self.latched.take() { self.remote.release(handle); }
        if let Some((handle, ..)) = self.voice.take() { self.remote.release_media(handle); }
        self.end_switcher();
    }
}

impl Controller<'_> {
    /// One handwritten symbol, as keys. Letters are typed lowercase and o/0 as "o" (the band
    /// confuses them); the band's pause marker, shift and pinch symbols type nothing.
    /// Whether it typed anything.
    fn type_symbol(&mut self, index: usize) -> bool {
        use band_core::handwriting::{group, symbol, PAUSE, SPACE};
        let key = match index {
            PAUSE => return false,
            94 => (0, keys::BACKSPACE),
            95 => (0, keys::ENTER),
            _ if group(index) == SPACE => (0, keys::SPACE),
            _ => {
                let Some(c) = symbol(group(index)).chars().next() else { return false };
                match keys::for_char(c) { Some(key) => key, None => return false }
            }
        };
        info!("WRITE: {:?}", symbol(index));
        self.remote.send(Action::Key { modifiers: key.0, usage: key.1 });
        true
    }
}

/// The menu letter the band wrote: what it wrote if that's a menu letter ("1", "i" and "|" are
/// "l"), otherwise the menu letter it thought likeliest, if it thought it fairly likely. With a
/// screen, G counts as a menu letter even when the set doesn't bind it (it opens the games).
fn menu_letter(written: &band_core::handwriting::Written) -> Option<char> {
    use band_core::handwriting::{group, symbol};
    let mut menu = crate::profiles::current().menu.keys().copied().collect::<Vec<char>>();
    // An unbound G is the games' (`Controller::menu_letter`).
    if crate::games::available() && !menu.contains(&'g') { menu.push('g'); }
    let written_char = symbol(group(written.index)).chars().next()?.to_ascii_lowercase();
    let letter = match written_char { c if menu.contains(&c) => c, '1' | 'i' | '|' if menu.contains(&'l') => 'l', c => c };
    if menu.contains(&letter) {
        return Some(letter);
    }
    menu.into_iter().filter(char::is_ascii_lowercase)
        .map(|c| (c, written.letters[(c as u8 - b'a') as usize]))
        .max_by(|a, b| a.1.total_cmp(&b.1))
        .filter(|(_, odds)| *odds > 0.25)
        .map(|(c, _)| c)
}
