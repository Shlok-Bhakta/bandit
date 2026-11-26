//! Gesture profiles for the band dongle: what each gesture does, per profile and per kind of
//! host, and what the letter menu's letters do. The format is `bandit-profiles` JSON, version 1
//! (PROFILES.md); the Bandit app edits it and sends it to the dongle, which
//! checks it again here before saving it.
//!
//! Pure Rust (serde), so the dongle, its host tests and the app's test vectors share one reading.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::sync::Arc;

use serde::Deserialize;
use serde_json::Value;

pub const FORMAT: &str = "bandit-profiles";
/// The name before Bandit, still read: sets saved under it keep working.
pub const LEGACY_FORMAT: &str = "np-profiles";
pub const VERSION: u64 = 1;
/// The largest file the dongle keeps (it lives in NVS beside the Bluetooth bonds), minified.
pub const MAX_BYTES: usize = 12288;
/// The deepest a file may nest (arrays and objects): real ones are 5 deep. Each level is stack
/// for the parser, and on the dongle 120 levels ran its worker's 24 KB out.
pub const MAX_DEPTH: usize = 12;
pub const MAX_PROFILES: usize = 12;
/// `write` with no time: handwriting stops after this many seconds with nothing written.
pub const WRITE_SECONDS: u8 = 10;
/// Apps one profile may list.
pub const MAX_APPS: usize = 16;
/// A `latch:` key lets go by itself after this long (a lost second tap).
pub const LATCH_SECONDS: f64 = 600.0;
/// The built-in profiles: what the dongle does with no file of yours (and what `profiles reset` restores).
pub const DEFAULT_JSON: &str = include_str!("../profiles/default.json");
/// Taps of one finger closer together than this count as one double or triple tap.
pub const TAP_WINDOW: f64 = 0.4;

/// What kind of host gestures are going to (the dongle's `Kind`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum HostKind { Phone, Mac, Windows, Linux, Tv }

impl HostKind {
    pub fn is_computer(self) -> bool { matches!(self, HostKind::Mac | HostKind::Windows | HostKind::Linux) }
}

/// A set of hosts named in a file: `phone`, `computer` (any of the three), `mac`, `windows`, `linux`, `tv`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Hosts { Phone, Computer, Mac, Windows, Linux, Tv }

impl Hosts {
    pub const ALL: [Hosts; 6] = [Hosts::Phone, Hosts::Computer, Hosts::Mac, Hosts::Windows, Hosts::Linux, Hosts::Tv];

    pub fn name(self) -> &'static str {
        match self {
            Hosts::Phone => "phone", Hosts::Computer => "computer", Hosts::Mac => "mac",
            Hosts::Windows => "windows", Hosts::Linux => "linux", Hosts::Tv => "tv",
        }
    }

    pub fn from_name(name: &str) -> Option<Hosts> { Hosts::ALL.into_iter().find(|h| h.name() == name) }

    pub fn matches(self, kind: HostKind) -> bool {
        match self {
            Hosts::Phone => kind == HostKind::Phone,
            Hosts::Computer => kind.is_computer(),
            Hosts::Mac => kind == HostKind::Mac,
            Hosts::Windows => kind == HostKind::Windows,
            Hosts::Linux => kind == HostKind::Linux,
            Hosts::Tv => kind == HostKind::Tv,
        }
    }

    /// Exact kinds win over `computer` when one binding names both.
    fn specific(self) -> bool { self != Hosts::Computer }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Finger { Index, Middle }

/// The fingers the band names in its gesture messages.
pub const BAND_FINGERS: [&str; 3] = ["thumb", "index", "middle"];
/// Everything the band's gesture messages can say: its `action` table, then its `derived` one
/// (band-core's session.rs). A `band.` gesture fires when a message says this in either field.
pub const BAND_EVENTS: [&str; 30] = [
    "press", "release", "tap", "doubletap", "click", "up", "down", "left", "right", "wake",
    "swipeIn", "swipeOut", "ia", "partialPress", "partialRelease", "partialClick", "partialUp",
    "partialDown", "partialLeft", "partialRight",
    "singleTap", "doubleTap", "buttonHold", "buttonRelease", "buttonUp", "buttonDown", "buttonLeft",
    "buttonRight", "buttonPress", "buttonHoldRelease",
];

/// One raw band event: `band.<event>` (any finger) or `band.<finger>.<event>`. Indexes into
/// [`BAND_FINGERS`] and [`BAND_EVENTS`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct BandEvent { pub finger: Option<u8>, pub event: u8 }

impl BandEvent {
    pub fn event_name(self) -> &'static str { BAND_EVENTS[self.event as usize] }
    pub fn finger_name(self) -> Option<&'static str> { self.finger.map(|f| BAND_FINGERS[f as usize]) }

    /// Whether a band message (its finger, action and derived action) is this event.
    pub fn matches(self, finger: &str, action: &str, derived: &str) -> bool {
        self.finger_name().is_none_or(|f| f == finger) && (action == self.event_name() || derived == self.event_name())
    }

    /// Every event a message is, most specific first: `band.<finger>.<event>`, then `band.<event>`.
    pub fn of_message(finger: &str, action: &str, derived: &str) -> Vec<BandEvent> {
        let finger = BAND_FINGERS.iter().position(|f| *f == finger).map(|f| f as u8);
        let mut events = Vec::new();
        for name in [action, derived] {
            let Some(event) = BAND_EVENTS.iter().position(|e| *e == name).map(|e| e as u8) else { continue };
            if events.iter().any(|e: &BandEvent| e.event == event) { continue; }
            if finger.is_some() { events.push(BandEvent { finger, event }); }
            events.push(BandEvent { finger: None, event });
        }
        events.sort_by_key(|e| e.finger.is_none());
        events
    }
}

/// Which way the palm faces, for a gesture that means something else palm up (`palmUp.index.tap`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Facing { Down, Side, Up }

impl Facing {
    pub const ALL: [Facing; 3] = [Facing::Down, Facing::Side, Facing::Up];

    /// The prefix in gesture names.
    pub fn key(self) -> &'static str {
        match self { Facing::Down => "palmDown", Facing::Side => "palmSide", Facing::Up => "palmUp" }
    }
}

/// Thumb swipes one after another (`chain.uul`), like a vim key sequence: 2–5 of u d l r in a
/// profile (`MIN_LEN`), 1–5 as a chain being swiped. Two bits a letter, the first lowest.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Chain { len: u8, code: u16 }

impl Chain {
    pub const MIN_LEN: usize = 2;
    pub const MAX_LEN: usize = 5;
    /// The letters, and the swipes they are.
    pub const LETTERS: [(char, Gesture); 4] = [('u', Gesture::SwipeUp), ('d', Gesture::SwipeDown), ('l', Gesture::SwipeLeft), ('r', Gesture::SwipeRight)];

    /// `uul`, as a chain a profile may bind (2–5 letters).
    pub fn parse(letters: &str) -> Option<Chain> {
        if !(Chain::MIN_LEN..=Chain::MAX_LEN).contains(&letters.len()) { return None; }
        letters.chars().try_fold(Chain::default(), |chain, c| chain.push(Chain::LETTERS.iter().find(|(l, _)| *l == c)?.1))
    }

    pub fn len(self) -> usize { usize::from(self.len) }
    pub fn is_empty(self) -> bool { self.len == 0 }

    /// One more swipe on the end (None: not a swipe, or the chain is full).
    pub fn push(self, swipe: Gesture) -> Option<Chain> {
        let letter = Chain::LETTERS.iter().position(|(_, g)| *g == swipe)? as u16;
        (self.len() < Chain::MAX_LEN).then(|| Chain { len: self.len + 1, code: self.code | letter << (2 * self.len) })
    }

    /// The swipes, in order.
    pub fn swipes(self) -> impl Iterator<Item = Gesture> {
        (0..self.len()).map(move |i| Chain::LETTERS[usize::from(self.code >> (2 * i) & 3)].1)
    }

    pub fn letters(self) -> String {
        (0..self.len()).map(|i| Chain::LETTERS[usize::from(self.code >> (2 * i) & 3)].0).collect()
    }

    /// Whether this chain begins with `prefix` (itself included).
    pub fn starts_with(self, prefix: Chain) -> bool {
        prefix.len <= self.len && self.code & ((1u16 << (2 * prefix.len)) - 1) == prefix.code
    }
}

/// Everything a profile can bind.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Gesture {
    IndexTap, IndexDoubleTap, IndexTripleTap,
    /// Pinch, hold and let go without turning (or moving the pointer).
    IndexHold,
    MiddleTap, MiddleDoubleTap, MiddleTripleTap,
    /// Held as long as the middle finger is (a `hold:` chord is released with it).
    MiddleHold,
    SwipeUp, SwipeDown, SwipeLeft, SwipeRight,
    /// Pinch and turn the wrist, one detent clockwise / anticlockwise (as seen looking at the back of the hand).
    DialCw, DialCcw,
    /// Pinch, hold and flick the wrist (the way the air mouse would go), during the hold: as often as you flick.
    FlickUp, FlickDown, FlickLeft, FlickRight,
    /// What the band itself said, as it said it (`band.index.click`).
    Band(BandEvent),
    /// A tap, a hold or a swipe with the palm facing one way (`palmUp.index.tap`): it wins over the
    /// plain gesture while the palm faces so. The gesture is `Gesture::PALM`'s, by index.
    Palm(Facing, u8),
    /// Thumb swipes one after another (`chain.uul`): a swipe that starts a bound chain waits for
    /// the next (`Chains`).
    Chain(Chain),
}

impl Gesture {
    /// The named gestures (not `band.` ones).
    pub const ALL: [Gesture; 18] = [
        Gesture::IndexTap, Gesture::IndexDoubleTap, Gesture::IndexTripleTap, Gesture::IndexHold,
        Gesture::MiddleTap, Gesture::MiddleDoubleTap, Gesture::MiddleTripleTap, Gesture::MiddleHold,
        Gesture::SwipeUp, Gesture::SwipeDown, Gesture::SwipeLeft, Gesture::SwipeRight,
        Gesture::DialCw, Gesture::DialCcw,
        Gesture::FlickUp, Gesture::FlickDown, Gesture::FlickLeft, Gesture::FlickRight,
    ];

    /// The gestures that can have a palm way (`Palm`): not the dial or flicks, which turn the
    /// wrist the palm's way is read from.
    pub const PALM: [Gesture; 12] = [
        Gesture::IndexTap, Gesture::IndexDoubleTap, Gesture::IndexTripleTap, Gesture::IndexHold,
        Gesture::MiddleTap, Gesture::MiddleDoubleTap, Gesture::MiddleTripleTap, Gesture::MiddleHold,
        Gesture::SwipeUp, Gesture::SwipeDown, Gesture::SwipeLeft, Gesture::SwipeRight,
    ];

    /// This gesture with the palm facing so, if it can have a palm way.
    pub fn with_palm(self, facing: Facing) -> Option<Gesture> {
        Gesture::PALM.iter().position(|g| *g == self).map(|index| Gesture::Palm(facing, index as u8))
    }

    /// The gesture without its palm way.
    pub fn plain(self) -> Gesture {
        match self { Gesture::Palm(_, index) => Gesture::PALM[usize::from(index)], other => other }
    }

    pub fn name(self) -> String {
        match self {
            Gesture::Palm(facing, _) => format!("{}.{}", facing.key(), self.plain().fixed_name()),
            Gesture::Chain(chain) => format!("chain.{}", chain.letters()),
            Gesture::Band(band) => match band.finger_name() {
                Some(finger) => format!("band.{finger}.{}", band.event_name()),
                None => format!("band.{}", band.event_name()),
            },
            named => named.fixed_name().to_string(),
        }
    }

    fn fixed_name(self) -> &'static str {
        match self {
            Gesture::IndexTap => "index.tap", Gesture::IndexDoubleTap => "index.doubleTap",
            Gesture::IndexTripleTap => "index.tripleTap", Gesture::IndexHold => "index.hold",
            Gesture::MiddleTap => "middle.tap", Gesture::MiddleDoubleTap => "middle.doubleTap",
            Gesture::MiddleTripleTap => "middle.tripleTap", Gesture::MiddleHold => "middle.hold",
            Gesture::SwipeUp => "swipe.up", Gesture::SwipeDown => "swipe.down",
            Gesture::SwipeLeft => "swipe.left", Gesture::SwipeRight => "swipe.right",
            Gesture::DialCw => "dial.cw", Gesture::DialCcw => "dial.ccw",
            Gesture::FlickUp => "flick.up", Gesture::FlickDown => "flick.down",
            Gesture::FlickLeft => "flick.left", Gesture::FlickRight => "flick.right",
            Gesture::Band(_) => "band",
            Gesture::Palm(..) => "palm",
            Gesture::Chain(_) => "chain",
        }
    }

    pub fn from_name(name: &str) -> Option<Gesture> {
        if let Some(letters) = name.strip_prefix("chain.") { return Chain::parse(letters).map(Gesture::Chain); }
        if let Some(rest) = name.strip_prefix("band.") {
            let (finger, event) = match rest.split_once('.') {
                Some((finger, event)) => (Some(BAND_FINGERS.iter().position(|f| *f == finger)? as u8), event),
                None => (None, rest),
            };
            let event = BAND_EVENTS.iter().position(|e| *e == event)? as u8;
            return Some(Gesture::Band(BandEvent { finger, event }));
        }
        if let Some((facing, rest)) = name.split_once('.').and_then(|(key, rest)| Some((Facing::ALL.into_iter().find(|f| f.key() == key)?, rest))) {
            return Gesture::PALM.into_iter().find(|g| g.fixed_name() == rest)?.with_palm(facing);
        }
        Gesture::ALL.into_iter().find(|g| g.fixed_name() == name)
    }

    pub fn is_flick(self) -> bool { matches!(self, Gesture::FlickUp | Gesture::FlickDown | Gesture::FlickLeft | Gesture::FlickRight) }

    /// A finger's tap count as a gesture (1–3).
    pub fn taps(finger: Finger, count: u8) -> Option<Gesture> {
        Some(match (finger, count) {
            (Finger::Index, 1) => Gesture::IndexTap, (Finger::Index, 2) => Gesture::IndexDoubleTap,
            (Finger::Index, 3) => Gesture::IndexTripleTap, (Finger::Middle, 1) => Gesture::MiddleTap,
            (Finger::Middle, 2) => Gesture::MiddleDoubleTap, (Finger::Middle, 3) => Gesture::MiddleTripleTap,
            _ => return None,
        })
    }

    fn tap_count(self) -> Option<(Finger, u8)> {
        Some(match self.plain() {
            Gesture::IndexTap => (Finger::Index, 1), Gesture::IndexDoubleTap => (Finger::Index, 2),
            Gesture::IndexTripleTap => (Finger::Index, 3), Gesture::MiddleTap => (Finger::Middle, 1),
            Gesture::MiddleDoubleTap => (Finger::Middle, 2), Gesture::MiddleTripleTap => (Finger::Middle, 3),
            _ => return None,
        })
    }
}

/// One step of a buzz pattern: a vibration starting `at_ms` after the pattern starts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pulse {
    pub at_ms: u16,
    pub ms: u16,
    /// 1–100 (%).
    pub strength: u8,
}

impl Pulse {
    /// The band's vibration amplitude (0–255).
    pub fn amplitude(self) -> u8 { ((u16::from(self.strength) * 255 + 50) / 100) as u8 }
}

/// A buzz pattern: its pulses, in order.
pub type Pattern = Vec<Pulse>;

pub const MAX_BUZZES: usize = 16;
pub const PATTERN_MAX_STEPS: usize = 16;
pub const PATTERN_MAX_MS: u32 = 8000;
/// A pulse's strength when the pattern doesn't say (`250` is `250*70`).
pub const DEFAULT_STRENGTH: u8 = 70;

/// The buzz patterns every set has. A set's `buzzes` may redefine any of them.
pub const BUILTIN_BUZZES: [(&str, &str); 14] = [
    ("tick", "40*55"),
    ("tap", "60*63"),
    ("double", "60*63 _190 60*63"),
    ("triple", "60*63 _190 60*63 _190 60*63"),
    ("quad", "60*63 _190 60*63 _190 60*63 _190 60*63"),
    ("long", "400*78"),
    ("done", "250*78 _200 250*78"),
    ("question", "70*67 _130 70*67 _130 380*86"),
    ("error", "900*90"),
    ("ring", "600*90 _300 600*90"),
    ("heartbeat", "90*85 _110 70*45"),
    ("rise", "60*30 _90 60*55 _90 60*80 _90 80*100"),
    ("fall", "80*100 _90 60*80 _90 60*55 _90 60*30"),
    ("nudge", "30*50"),
];

/// `250 _200 250*90`: pulses (ms, or ms*strength 1–100) and pauses (`_ms`), starting and ending
/// with a pulse.
pub fn parse_pattern(text: &str) -> Result<Pattern, String> {
    const HOW: &str = "a pattern is pulses (ms, or ms*strength 1–100) and pauses (_ms), like \"250 _200 250*90\"";
    if text.len() > 120 { return Err("a pattern is at most 120 characters".into()); }
    let tokens: Vec<&str> = text.split_ascii_whitespace().collect();
    if tokens.is_empty() { return Err(HOW.into()); }
    if tokens.len() > PATTERN_MAX_STEPS { return Err(format!("at most {PATTERN_MAX_STEPS} pulses and pauses")); }
    let mut pulses = Vec::new();
    let mut at: u32 = 0;
    let mut last_pause = false;
    for (i, token) in tokens.iter().enumerate() {
        let number = |text: &str| text.parse::<u32>().ok().filter(|_| !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit()));
        if let Some(pause) = token.strip_prefix('_') {
            let ms = number(pause).ok_or_else(|| HOW.to_string())?;
            if !(20..=3000).contains(&ms) { return Err("a pause is 20–3000 ms".into()); }
            if i == 0 || last_pause { return Err("a pause goes between two pulses".into()); }
            at += ms;
            last_pause = true;
        } else {
            let (ms, strength) = match token.split_once('*') {
                Some((ms, strength)) => (number(ms), number(strength).filter(|s| (1..=100).contains(s)).ok_or("strength is 1–100")?),
                None => (number(token), u32::from(DEFAULT_STRENGTH)),
            };
            let ms = ms.ok_or_else(|| HOW.to_string())?;
            if !(20..=2000).contains(&ms) { return Err("a pulse is 20–2000 ms".into()); }
            pulses.push(Pulse { at_ms: at as u16, ms: ms as u16, strength: strength as u8 });
            at += ms;
            last_pause = false;
        }
        if at > PATTERN_MAX_MS { return Err(format!("a pattern lasts at most {PATTERN_MAX_MS} ms")); }
    }
    if last_pause { return Err("a pattern ends with a pulse".into()); }
    Ok(pulses)
}

/// `n` short buzzes (1–5): which host gestures went to, by its number (`host.*` feedback).
pub fn count_pattern(n: usize) -> Pattern {
    let text = vec!["60*63"; n.clamp(1, 5)].join(" _190 ");
    parse_pattern(&text).expect("a count is a valid pattern")
}

/// How long a pattern lasts (ms).
pub fn pattern_ms(pattern: &[Pulse]) -> u32 { pattern.last().map_or(0, |p| u32::from(p.at_ms) + u32::from(p.ms)) }

/// The moments the band buzzes for by itself, each with a pattern a set's `feedback` may change.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Feedback {
    /// The band connected to the dongle.
    Connected,
    /// Something didn't work: no such profile here, no host to switch to, a letter the menu doesn't know.
    Refused,
    /// Gestures now go to a phone / a computer or TV. By default, the host's number in buzzes
    /// (`count_pattern`): these patterns only when the file gives them.
    HostPhone, HostComputer,
    /// A computer's helper (bandit-mac): an agent finished, asks something, failed.
    AlertDone, AlertQuestion, AlertError,
    /// An iPhone call ringing (again every 3 s).
    CallRinging,
    /// Handwriting on (write now) / off.
    WriteOn, WriteOff,
    /// The letter menu is ready for its letter.
    MenuReady,
    /// `middle.hold` started (speak now).
    HoldStart,
    /// Any gesture that ran an action (none by default; a binding's own `buzz` beats it).
    Gesture,
}

impl Feedback {
    pub const ALL: [(Feedback, &'static str, &'static str); 13] = [
        (Feedback::Connected, "connected", "tap"),
        (Feedback::Refused, "refused", "long"),
        (Feedback::HostPhone, "host.phone", "tap"),
        (Feedback::HostComputer, "host.computer", "double"),
        (Feedback::AlertDone, "alert.done", "done"),
        (Feedback::AlertQuestion, "alert.question", "question"),
        (Feedback::AlertError, "alert.error", "error"),
        (Feedback::CallRinging, "call.ringing", "ring"),
        (Feedback::WriteOn, "write.on", "double"),
        (Feedback::WriteOff, "write.off", "tap"),
        (Feedback::MenuReady, "menu.ready", "double"),
        (Feedback::HoldStart, "hold.start", "tick"),
        (Feedback::Gesture, "gesture", "none"),
    ];

    pub fn name(self) -> &'static str { Self::ALL.iter().find(|(f, ..)| *f == self).map(|(_, n, _)| *n).unwrap_or("") }
    pub fn from_name(name: &str) -> Option<Feedback> { Self::ALL.iter().find(|(_, n, _)| *n == name).map(|(f, ..)| *f) }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Media { PlayPause, Next, Previous, VolumeUp, VolumeDown, Mute, Voice }

impl Media {
    const NAMES: [(&'static str, Media); 7] = [
        ("playPause", Media::PlayPause), ("next", Media::Next), ("previous", Media::Previous),
        ("volumeUp", Media::VolumeUp), ("volumeDown", Media::VolumeDown), ("mute", Media::Mute), ("voice", Media::Voice),
    ];
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
/// `Extra(4..=8)`: buttons 4–8. Back and forward on a computer (4, 5); on an iPhone, AssistiveTouch
/// gives each one an action of your choice (Home, App Switcher, Control Center, a Shortcut...).
pub enum Button { Left, Right, Middle, Extra(u8) }

/// A phone call on an iPhone (its notifications' actions, through ANCS).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Call {
    /// Answers the ringing call.
    Answer,
    /// Declines the ringing call, else hangs up the one in progress.
    End,
    /// One gesture for both: answers the ringing call, else hangs up the one in progress.
    Toggle,
}

/// A key with modifiers, as HID usages (keyboard page 0x07). `cmd` is GUI: the dongle sends it as
/// Ctrl to Windows and Linux.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Chord { pub modifiers: u8, pub usage: u8 }

pub mod modifiers {
    pub const CTRL: u8 = 0x01;
    pub const SHIFT: u8 = 0x02;
    pub const ALT: u8 = 0x04;
    pub const GUI: u8 = 0x08;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProfileTarget {
    Index(usize),
    Next,
    Previous,
    /// Back down one level: the profile this one was entered from (`profile:back`). Home if there
    /// is none, and at home the home buzz again, so backing out always ends somewhere known.
    Back,
    /// Straight home: the host's start profile (`start`), whatever was entered on the way.
    Home,
    /// Up into the profile that lists the computer's app in front (`apps`).
    App,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HostTarget { Next, Previous, Kind(Hosts) }

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    /// Explicitly nothing (a host-specific "none" beats the profile's default).
    None,
    Media(Media),
    /// The headset phone-mute button (phones).
    PhoneMute,
    /// A call on an iPhone.
    Call(Call),
    Key(Chord),
    /// Pressed while the gesture is held (`middle.hold` only), released with it.
    Hold(Chord),
    /// Pressed and kept down until it runs again (dictation that listens while its key is held,
    /// started and stopped with taps), or for at most [`LATCH_SECONDS`].
    Latch(Chord),
    /// Typed text (ASCII, US layout).
    Type(String),
    Click(Button),
    /// Wheel steps, up positive: a glide (bandit's scroll.rs), or on the dial, steps per 6° turned.
    Scroll(i8),
    Profile(ProfileTarget),
    Host(HostTarget),
    /// The letter menu: write one letter next.
    Menu,
    /// Handwriting on, typed on the host, until nothing is written for this many seconds.
    Write(u8),
    /// Plays a buzz pattern.
    Buzz(Pattern),
    /// The computer's app switcher: ⌘Tab (Alt+Tab on Windows and Linux), or with Shift
    /// (`false`). In a pinch hold (a flick) ⌘ stays down until the pinch lets go, so flicking again
    /// moves on through the apps.
    Apps(bool),
    /// The air mouse while the gesture is held (`middle.hold` only): the wrist moves the pointer
    /// until the finger lets go, and an index tap just after clicks (computers, and iPhones with
    /// AssistiveTouch).
    Point,
    /// `middle.hold` only: swipe typing (experimental). The wrist traces a word over an imagined
    /// phone keyboard while the finger is held, and the word is typed when it lets go.
    Swipe,
    /// The Cardputer's games, played with the band; nothing reaches a host until they close.
    Games,
}

/// What one gesture does: a default, and variants for kinds of host.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Binding {
    pub default: Option<Action>,
    pub variants: Vec<(Hosts, Action)>,
    /// Played when its action runs (`"buzz": "tick"`), instead of the set's `feedback.gesture`.
    pub buzz: Option<Pattern>,
}

impl Binding {
    /// The action for `kind`: an exact kind's variant, then `computer`'s, then the default.
    pub fn resolve(&self, kind: HostKind) -> Option<&Action> {
        let pick = |specific: bool| self.variants.iter()
            .find(|(hosts, _)| hosts.specific() == specific && hosts.matches(kind)).map(|(_, a)| a);
        pick(true).or_else(|| pick(false)).or(self.default.as_ref()).filter(|a| **a != Action::None)
    }
}

/// Gestures' bindings, sorted by gesture, in one allocation their size: a BTreeMap's nodes have
/// room for 11 each, mostly empty, and a 3.5 KB file's took 12 KB of the dongle's heap.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Bindings(Box<[(Gesture, Binding)]>);

impl Bindings {
    pub fn get(&self, gesture: &Gesture) -> Option<&Binding> {
        self.0.binary_search_by(|(g, _)| g.cmp(gesture)).ok().map(|i| &self.0[i].1)
    }
    pub fn keys(&self) -> impl Iterator<Item = &Gesture> + '_ { self.0.iter().map(|(g, _)| g) }
    pub fn iter(&self) -> impl Iterator<Item = (&Gesture, &Binding)> + '_ { self.0.iter().map(|(g, b)| (g, b)) }
    pub fn len(&self) -> usize { self.0.len() }
    pub fn is_empty(&self) -> bool { self.0.is_empty() }
}

impl From<BTreeMap<Gesture, Binding>> for Bindings {
    fn from(map: BTreeMap<Gesture, Binding>) -> Self { Bindings(map.into_iter().collect()) }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Profile {
    pub id: String,
    pub name: String,
    /// Played when switching to it (1–4 short buzzes, or a pattern), so you can tell where you landed.
    pub buzz: Pattern,
    /// Who may use it (empty: everyone).
    pub hosts: Vec<Hosts>,
    /// The band's handwriting is typed (computers).
    pub typing: bool,
    /// A pinch held and moved is the mouse pointer (computers, and iPhones with AssistiveTouch); the dial is off.
    pub pointer: bool,
    pub gestures: Bindings,
    /// Computer apps (Mac bundle ids) that switch a computer to this profile while in front.
    pub apps: Vec<String>,
    /// Pressed on the computer when you switch to this profile yourself and its app isn't already
    /// in front: a window manager's shortcut for the app (AeroSpace's `alt+p`) brings it there.
    pub focus: Option<Chord>,
    /// The set's `everywhere` bindings (shared by every profile): they win over this profile's
    /// own, for the kinds of host they cover.
    pub everywhere: Arc<Bindings>,
    /// The app's colour for it (0xRRGGBB), when it set one: anything else there is ignored.
    pub color: Option<u32>,
}

impl Profile {
    pub fn allows(&self, kind: HostKind) -> bool { self.hosts.is_empty() || self.hosts.iter().any(|h| h.matches(kind)) }

    /// The binding a gesture runs on `kind`: the set's `everywhere` one if it covers `kind`, else
    /// this profile's.
    pub fn binding(&self, gesture: Gesture, kind: HostKind) -> Option<&Binding> {
        self.everywhere.get(&gesture).filter(|binding| binding.resolve(kind).is_some()).or_else(|| self.gestures.get(&gesture))
    }

    pub fn action(&self, gesture: Gesture, kind: HostKind) -> Option<&Action> {
        self.binding(gesture, kind).and_then(|binding| binding.resolve(kind))
    }

    /// The highest tap count bound for `finger` on `kind` (0: none), which decides how long a tap waits.
    pub fn max_taps(&self, finger: Finger, kind: HostKind) -> u8 {
        self.gestures.keys().chain(self.everywhere.keys())
            .filter_map(|gesture| gesture.tap_count().filter(|(f, _)| *f == finger).map(|(_, n)| (n, *gesture)))
            .filter(|(_, gesture)| self.action(*gesture, kind).is_some())
            .map(|(n, _)| n).max().unwrap_or(0)
    }

    /// Whether a palm way is bound here (`palmUp.index.tap`): the band's orientation is needed.
    pub fn palms(&self, kind: HostKind) -> bool {
        self.gestures.keys().chain(self.everywhere.keys()).any(|g| matches!(g, Gesture::Palm(..)) && self.action(*g, kind).is_some())
    }

    /// The chains bound here on `kind` (`chain.uul`), for the swipes that may start one.
    pub fn chains(&self, kind: HostKind) -> Vec<Chain> {
        let mut chains: Vec<Chain> = self.gestures.keys().chain(self.everywhere.keys())
            .filter_map(|g| match g { Gesture::Chain(c) if self.action(*g, kind).is_some() => Some(*c), _ => None }).collect();
        chains.sort();
        chains.dedup();
        chains
    }

    /// Whether a pinch hold needs wrist motion here (the pointer, a bound dial or flicks).
    /// Whether `middle.hold` swipe-types here (wrist motion stays warm for the next word).
    pub fn swipes(&self, kind: HostKind) -> bool { self.action(Gesture::MiddleHold, kind) == Some(&Action::Swipe) }

    pub fn uses_motion(&self, kind: HostKind) -> bool {
        self.points(kind) || [Gesture::DialCw, Gesture::DialCcw].into_iter().any(|g| self.action(g, kind).is_some()) || self.flicks(kind)
    }

    /// Whether flicks are bound here (a `pointer` profile has none where it points: the pinch moves the pointer).
    pub fn flicks(&self, kind: HostKind) -> bool {
        !self.points(kind) && [Gesture::FlickUp, Gesture::FlickDown, Gesture::FlickLeft, Gesture::FlickRight].into_iter().any(|g| self.action(g, kind).is_some())
    }

    /// The `band.` gestures bound here, for matching the band's messages.
    pub fn band_events(&self) -> impl Iterator<Item = BandEvent> + '_ {
        self.gestures.keys().chain(self.everywhere.keys()).filter_map(|g| match g { Gesture::Band(b) => Some(*b), _ => None })
    }

    /// The pattern a gesture's binding plays on `kind` when its action runs, if it has its own.
    pub fn buzz(&self, gesture: Gesture, kind: HostKind) -> Option<&Pattern> { self.binding(gesture, kind).and_then(|b| b.buzz.as_ref()) }

    pub fn types(&self, kind: HostKind) -> bool { self.typing && kind.is_computer() }
    pub fn points(&self, kind: HostKind) -> bool { self.pointer && (kind.is_computer() || kind == HostKind::Phone) }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ProfileSet {
    pub name: String,
    pub profiles: Vec<Profile>,
    /// The letter menu: letter → action.
    pub menu: BTreeMap<char, Action>,
    /// The profile a host starts with, by kind: phone, computer, tv.
    pub start: [usize; 3],
    /// The file's own buzz patterns, by name (the built-in ones are in [`BUILTIN_BUZZES`]).
    pub buzzes: BTreeMap<String, Pattern>,
    /// What the band buzzes by itself, resolved (None: silent).
    pub feedback: BTreeMap<Feedback, Option<Pattern>>,
    /// The moments the file gives a pattern of its own (the rest have their defaults).
    pub custom: BTreeSet<Feedback>,
    /// Bindings for every profile (each profile shares them: `Profile::everywhere`).
    pub everywhere: Arc<Bindings>,
}

impl ProfileSet {
    pub fn builtin() -> ProfileSet { ProfileSet::parse(DEFAULT_JSON).expect("the built-in profiles are valid") }

    pub fn index_of(&self, id: &str) -> Option<usize> { self.profiles.iter().position(|p| p.id == id) }

    /// The pattern for one of the band's own moments (None: silent).
    pub fn feedback(&self, moment: Feedback) -> Option<&Pattern> { self.feedback.get(&moment).and_then(Option::as_ref) }

    /// A pattern by name: the file's, else a built-in one.
    pub fn pattern(&self, name: &str) -> Option<Pattern> { find_buzz(name, &self.buzzes) }

    /// The profile that lists `app` (ignoring case), if this kind of host may use it.
    pub fn for_app(&self, app: &str, kind: HostKind) -> Option<usize> {
        self.profiles.iter().position(|p| p.apps.iter().any(|a| a.eq_ignore_ascii_case(app))).filter(|&i| self.profiles[i].allows(kind))
    }

    /// The profile a new host of this kind starts with.
    pub fn start_for(&self, kind: HostKind) -> usize {
        self.start[match kind { HostKind::Phone => 0, HostKind::Tv => 2, _ => 1 }]
    }

    /// `next`/`previous` from `current`, skipping profiles this host can't use.
    pub fn step(&self, current: usize, forward: bool, kind: HostKind) -> Option<usize> {
        let n = self.profiles.len();
        (1..n).map(|i| if forward { (current + i) % n } else { (current + n - i) % n })
            .find(|&i| self.profiles[i].allows(kind))
    }

    pub fn parse(text: &str) -> Result<ProfileSet, Error> {
        if text.len() > MAX_BYTES {
            return Err(Error::new("", format!("{} bytes is too big (at most {MAX_BYTES}, minified)", text.len())));
        }
        if nesting(text) > MAX_DEPTH {
            return Err(Error::new("", format!("nested more than {MAX_DEPTH} deep")));
        }
        let raw: RawFile = serde_json::from_str(text).map_err(|e| Error::new("", format!("not bandit-profiles JSON: {e}")))?;
        raw.check()
    }
}

/// A problem with a file, and where (`profiles[2].gestures.swipe.up`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Error { pub path: String, pub message: String }

impl Error {
    fn new(path: impl Into<String>, message: impl Into<String>) -> Error { Error { path: path.into(), message: message.into() } }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.path.is_empty() { write!(f, "{}", self.message) } else { write!(f, "{}: {}", self.path, self.message) }
    }
}

impl std::error::Error for Error {}

#[derive(Deserialize)]
struct RawFile {
    format: String,
    version: u64,
    #[serde(default)]
    name: String,
    #[serde(default)]
    menu: BTreeMap<String, String>,
    #[serde(default)]
    start: BTreeMap<String, String>,
    #[serde(default)]
    buzzes: BTreeMap<String, String>,
    #[serde(default)]
    feedback: BTreeMap<String, String>,
    /// Bindings that work the same in every profile (they win over a profile's own).
    #[serde(default)]
    everywhere: BTreeMap<String, Value>,
    profiles: Vec<RawProfile>,
}

#[derive(Deserialize)]
struct RawProfile {
    id: String,
    name: String,
    /// 1–4, or a pattern's name (missing or null: 1).
    #[serde(default)]
    buzz: Value,
    #[serde(default)]
    hosts: Vec<String>,
    #[serde(default)]
    typing: bool,
    #[serde(default)]
    pointer: bool,
    #[serde(default)]
    gestures: BTreeMap<String, Value>,
    #[serde(default)]
    apps: Vec<String>,
    #[serde(default)]
    focus: Option<String>,
    /// The app's own colour for it (`#rrggbb`): the dongle's screen and light use it too.
    #[serde(default)]
    color: Option<Value>,
}

impl RawFile {
    fn check(self) -> Result<ProfileSet, Error> {
        if self.format != FORMAT && self.format != LEGACY_FORMAT { return Err(Error::new("format", format!("must be \"{FORMAT}\""))); }
        if self.version != VERSION { return Err(Error::new("version", format!("{} isn't supported (this dongle reads version {VERSION})", self.version))); }
        if self.name.chars().count() > 40 { return Err(Error::new("name", "at most 40 characters")); }
        if self.profiles.is_empty() || self.profiles.len() > MAX_PROFILES {
            return Err(Error::new("profiles", format!("1 to {MAX_PROFILES} profiles")));
        }
        if self.buzzes.len() > MAX_BUZZES { return Err(Error::new("buzzes", format!("at most {MAX_BUZZES} patterns"))); }
        let mut buzzes = BTreeMap::new();
        for (name, text) in &self.buzzes {
            let path = format!("buzzes.{name}");
            if !valid_id(name) { return Err(Error::new(path, "a pattern's name is 1–16 of a–z, 0–9 and -")); }
            if name == "none" { return Err(Error::new(path, "\"none\" means no buzz: pick another name")); }
            buzzes.insert(name.clone(), parse_pattern(text).map_err(|m| Error::new(&path, m))?);
        }
        let ids: Vec<&str> = self.profiles.iter().map(|p| p.id.as_str()).collect();
        let names = Names { ids: &ids, buzzes: &buzzes };
        let everywhere = Arc::new(parse_gestures(&self.everywhere, &names, "everywhere")?);
        let mut profiles = Vec::new();
        for (i, raw) in self.profiles.iter().enumerate() {
            let at = format!("profiles[{i}]");
            if !valid_id(&raw.id) { return Err(Error::new(format!("{at}.id"), "1–16 of a–z, 0–9 and -")); }
            if RESERVED_IDS.contains(&raw.id.as_str()) { return Err(Error::new(format!("{at}.id"), format!("\"{}\" means something else in profile:… actions: pick another id", raw.id))); }
            if ids[..i].contains(&raw.id.as_str()) { return Err(Error::new(format!("{at}.id"), format!("\"{}\" is used twice", raw.id))); }
            let name_len = raw.name.chars().count();
            if name_len == 0 || name_len > 24 { return Err(Error::new(format!("{at}.name"), "1–24 characters")); }
            let buzz = match &raw.buzz {
                Value::Null => find_buzz("tap", &buzzes).expect("built in"),
                Value::Number(n) => match n.as_u64().filter(|n| (1..=4).contains(n)) {
                    Some(n) => find_buzz(["tap", "double", "triple", "quad"][n as usize - 1], &buzzes).expect("built in"),
                    None => return Err(Error::new(format!("{at}.buzz"), "1–4 buzzes")),
                },
                Value::String(name) => find_buzz(name, &buzzes).ok_or_else(|| Error::new(format!("{at}.buzz"), unknown_buzz(name)))?,
                _ => return Err(Error::new(format!("{at}.buzz"), "1–4 buzzes, or a pattern's name")),
            };
            let mut hosts = Vec::new();
            for (j, name) in raw.hosts.iter().enumerate() {
                let host = Hosts::from_name(name).ok_or_else(|| Error::new(format!("{at}.hosts[{j}]"), unknown_hosts(name)))?;
                hosts.push(host);
            }
            if raw.apps.len() > MAX_APPS { return Err(Error::new(format!("{at}.apps"), format!("at most {MAX_APPS} apps"))); }
            for (j, app) in raw.apps.iter().enumerate() {
                let path = format!("{at}.apps[{j}]");
                if !valid_app(app) { return Err(Error::new(path, "an app is 1–64 of A–Z, a–z, 0–9, . _ and - (a Mac bundle id, like com.google.Chrome)")); }
                let earlier = self.profiles[..i].iter().flat_map(|p| &p.apps).chain(&raw.apps[..j]);
                if earlier.into_iter().any(|a| a.eq_ignore_ascii_case(app)) { return Err(Error::new(path, format!("\"{app}\" is listed twice"))); }
            }
            let computer = hosts.is_empty() || hosts.iter().any(|h| [HostKind::Mac, HostKind::Windows, HostKind::Linux].iter().any(|k| h.matches(*k)));
            if !raw.apps.is_empty() && !computer { return Err(Error::new(format!("{at}.apps"), "apps are for computers, and this profile isn't")); }
            let focus = match &raw.focus {
                None => None,
                Some(_) if !computer => return Err(Error::new(format!("{at}.focus"), "focus is a computer's shortcut, and this profile isn't for computers")),
                Some(text) => Some(parse_chord(text).map_err(|m| Error::new(format!("{at}.focus"), m))?),
            };
            let gestures = parse_gestures(&raw.gestures, &names, &format!("{at}.gestures"))?;
            profiles.push(Profile {
                id: raw.id.clone(), name: raw.name.clone(), buzz, hosts,
                typing: raw.typing, pointer: raw.pointer, gestures, apps: raw.apps.clone(), focus, everywhere: everywhere.clone(),
                color: raw.color.as_ref().and_then(Value::as_str).and_then(parse_color),
            });
        }
        let mut menu = BTreeMap::new();
        for (key, text) in &self.menu {
            let path = format!("menu.{key}");
            let mut chars = key.chars();
            let (Some(letter), None) = (chars.next(), chars.next()) else { return Err(Error::new(path, "a menu key is one letter or digit")) };
            if !(letter.is_ascii_lowercase() || letter.is_ascii_digit()) { return Err(Error::new(path, "a menu key is a–z or 0–9")); }
            let action = parse_action_in(text, &names, &path)?;
            if matches!(action, Action::Hold(_) | Action::Point | Action::Swipe | Action::Menu) { return Err(Error::new(path, "the menu can't hold a key, point or open itself")); }
            menu.insert(letter, action);
        }
        let mut start = [0usize; 3];
        for (slot, kind, group) in [(0, HostKind::Phone, "phone"), (1, HostKind::Mac, "computer"), (2, HostKind::Tv, "tv")] {
            let path = format!("start.{group}");
            start[slot] = match self.start.get(group) {
                Some(id) => ids.iter().position(|i| i == id).ok_or_else(|| Error::new(&path, format!("no profile \"{id}\"")))?,
                None => profiles.iter().position(|p| p.allows(kind)).ok_or_else(|| Error::new(&path, format!("no profile allows a {group}")))?,
            };
            let allowed = if group == "computer" { [HostKind::Mac, HostKind::Windows, HostKind::Linux].iter().all(|k| profiles[start[slot]].allows(*k)) }
                          else { profiles[start[slot]].allows(kind) };
            if !allowed { return Err(Error::new(path, format!("\"{}\" isn't for a {group}", profiles[start[slot]].id))); }
        }
        for key in self.start.keys() {
            if !["phone", "computer", "tv"].contains(&key.as_str()) { return Err(Error::new(format!("start.{key}"), "start is for phone, computer and tv")); }
        }
        let mut feedback = BTreeMap::new();
        let mut custom = BTreeSet::new();
        for (key, name) in &self.feedback {
            let path = format!("feedback.{key}");
            let moment = Feedback::from_name(key).ok_or_else(|| Error::new(&path, format!(
                "unknown moment (one of {})", Feedback::ALL.map(|(_, n, _)| n).join(", "))))?;
            let pattern = if name == "none" { None } else { Some(find_buzz(name, &buzzes).ok_or_else(|| Error::new(&path, unknown_buzz(name)))?) };
            feedback.insert(moment, pattern);
            custom.insert(moment);
        }
        for (moment, _, default) in Feedback::ALL {
            feedback.entry(moment).or_insert_with(|| find_buzz(default, &buzzes));
        }
        Ok(ProfileSet { name: self.name, profiles, menu, start, buzzes, feedback, custom, everywhere })
    }
}

/// How deep arrays and objects nest in `text`, outside strings (malformed JSON is serde's to refuse).
fn nesting(text: &str) -> usize {
    let (mut depth, mut deepest, mut in_string, mut escaped) = (0usize, 0, false, false);
    for byte in text.bytes() {
        match byte {
            _ if escaped => escaped = false,
            b'\\' if in_string => escaped = true,
            b'"' => in_string = !in_string,
            b'[' | b'{' if !in_string => { depth += 1; deepest = deepest.max(depth); }
            b']' | b'}' if !in_string => depth = depth.saturating_sub(1),
            _ => {}
        }
    }
    deepest
}

fn valid_app(app: &str) -> bool {
    (1..=64).contains(&app.len()) && app.bytes().all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
}

/// `profile:<word>` targets, so no profile may be called these.
const RESERVED_IDS: [&str; 5] = ["next", "previous", "back", "home", "app"];

fn valid_id(id: &str) -> bool {
    (1..=16).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

/// `#rrggbb` (the app's form), as 0xRRGGBB.
fn parse_color(text: &str) -> Option<u32> {
    let hex = text.strip_prefix('#')?;
    if hex.len() != 6 { return None; }
    u32::from_str_radix(hex, 16).ok()
}

fn unknown_hosts(name: &str) -> String {
    format!("unknown host kind \"{name}\" (one of {})", Hosts::ALL.map(Hosts::name).join(", "))
}

/// What an action's text may name: the file's profile ids and its buzz patterns.
pub struct Names<'a> {
    pub ids: &'a [&'a str],
    pub buzzes: &'a BTreeMap<String, Pattern>,
}

/// A pattern by name: the file's, else a built-in one.
pub fn find_buzz(name: &str, buzzes: &BTreeMap<String, Pattern>) -> Option<Pattern> {
    buzzes.get(name).cloned().or_else(|| BUILTIN_BUZZES.iter().find(|(n, _)| *n == name).map(|(_, text)| parse_pattern(text).expect("built-in patterns are valid")))
}

fn unknown_buzz(name: &str) -> String {
    format!("no buzz pattern \"{name}\" (the file's buzzes, or one of {})", BUILTIN_BUZZES.map(|(n, _)| n).join(", "))
}

const CHAIN_HOW: &str = "a chain is 2–5 thumb swipes, each u, d, l or r (up, down, left, right), like chain.uul";

/// A `gestures` map (a profile's, or the set's `everywhere`) at `path`.
fn parse_gestures(raw: &BTreeMap<String, Value>, names: &Names, path: &str) -> Result<Bindings, Error> {
    let mut gestures = BTreeMap::new();
    for (name, value) in raw {
        let path = format!("{path}.{name}");
        if name.starts_with("chain.") && Gesture::from_name(name).is_none() {
            return Err(Error::new(&path, CHAIN_HOW));
        }
        let gesture = Gesture::from_name(name).ok_or_else(|| Error::new(&path, format!(
            "unknown gesture (one of {}, or band.<event> / band.<finger>.<event>, or palmUp. / palmDown. / palmSide. before a tap, hold or swipe, or chain.<letters>)", Gesture::ALL.map(Gesture::name).join(", "))))?;
        gestures.insert(gesture, parse_binding(value, gesture, names, &path)?);
    }
    Ok(gestures.into())
}

fn parse_binding(value: &Value, gesture: Gesture, names: &Names, path: &str) -> Result<Binding, Error> {
    let action = |text: &Value, path: &str| -> Result<Action, Error> {
        let text = text.as_str().ok_or_else(|| Error::new(path, "an action is a string, like \"media:playPause\""))?;
        let action = parse_action_in(text, names, path)?;
        if matches!(action, Action::Hold(_)) && gesture.plain() != Gesture::MiddleHold {
            return Err(Error::new(path, "hold: only works on middle.hold (it's released with the finger)"));
        }
        if matches!(action, Action::Swipe) && gesture.plain() != Gesture::MiddleHold {
            return Err(Error::new(path, "swipe only works on middle.hold (the word is traced while it's held)"));
        }
        if matches!(action, Action::Point) && gesture.plain() != Gesture::MiddleHold {
            return Err(Error::new(path, "mouse:point only works on middle.hold (the pointer moves while it's held)"));
        }
        Ok(action)
    };
    match value {
        Value::String(_) => Ok(Binding { default: Some(action(value, path)?), variants: Vec::new(), buzz: None }),
        Value::Object(map) => {
            let mut binding = Binding::default();
            for (key, value) in map {
                let path = format!("{path}.{key}");
                if key == "default" {
                    binding.default = Some(action(value, &path)?);
                } else if key == "buzz" {
                    let name = value.as_str().ok_or_else(|| Error::new(&path, "a buzz is a pattern's name, like \"tick\""))?;
                    binding.buzz = Some(find_buzz(name, names.buzzes).ok_or_else(|| Error::new(&path, unknown_buzz(name)))?);
                } else {
                    let hosts = Hosts::from_name(key).ok_or_else(|| Error::new(&path, unknown_hosts(key)))?;
                    binding.variants.push((hosts, action(value, &path)?));
                }
            }
            binding.variants.shrink_to_fit();
            Ok(binding)
        }
        _ => Err(Error::new(path, "an action string, or an object of them by host kind (\"phone\", \"computer\", \"tv\", …, \"default\", and \"buzz\")")),
    }
}

/// One action, like `media:playPause`, `key:cmd+shift+m`, `profile:write` (PROFILES.md lists
/// them), in a file with these profile ids and only the built-in buzz patterns.
pub fn parse_action(text: &str, ids: &[&str], path: &str) -> Result<Action, Error> {
    parse_action_in(text, &Names { ids, buzzes: &BTreeMap::new() }, path)
}

/// One action, naming the file's profiles and buzz patterns.
pub fn parse_action_in(text: &str, names: &Names, path: &str) -> Result<Action, Error> {
    let ids = names.ids;
    let fail = |message: String| Error::new(path, message);
    let (kind, arg) = text.split_once(':').unwrap_or((text, ""));
    Ok(match kind {
        "none" if arg.is_empty() => Action::None,
        "menu" if arg.is_empty() => Action::Menu,
        "swipe" if arg.is_empty() => Action::Swipe,
        "games" if arg.is_empty() => Action::Games,
        "write" => Action::Write(if arg.is_empty() { WRITE_SECONDS } else {
            arg.parse::<u8>().ok().filter(|n| (3..=60).contains(n)).ok_or_else(|| fail("write: stops after 3–60 s with nothing written".into()))?
        }),
        "phoneMute" if arg.is_empty() => Action::PhoneMute,
        "call" => match arg {
            "answer" => Action::Call(Call::Answer),
            "end" => Action::Call(Call::End),
            "toggle" => Action::Call(Call::Toggle),
            _ => return Err(fail(format!("unknown call action \"{arg}\" (call:answer, call:end, call:toggle)"))),
        },
        "media" => Action::Media(Media::NAMES.iter().find(|(n, _)| *n == arg).map(|(_, m)| *m).ok_or_else(|| fail(format!(
            "unknown media key \"{arg}\" (one of {})", Media::NAMES.map(|(n, _)| n).join(", "))))?),
        "key" => Action::Key(parse_chord(arg).map_err(fail)?),
        "hold" => Action::Hold(parse_chord(arg).map_err(fail)?),
        "latch" => Action::Latch(parse_chord(arg).map_err(fail)?),
        "type" => {
            if arg.is_empty() || arg.len() > 64 || !arg.bytes().all(|b| (0x20..0x7f).contains(&b)) {
                return Err(fail("type: is 1–64 printable ASCII characters".into()));
            }
            Action::Type(arg.to_string())
        }
        "mouse" => {
            let (what, count) = arg.split_once(':').unwrap_or((arg, ""));
            let steps = if count.is_empty() { 4 } else {
                count.parse::<i8>().ok().filter(|n| (1..=100).contains(n)).ok_or_else(|| fail("scroll steps are 1–100".into()))?
            };
            match what {
                "click" if count.is_empty() => Action::Click(Button::Left),
                "rightClick" if count.is_empty() => Action::Click(Button::Right),
                "middleClick" if count.is_empty() => Action::Click(Button::Middle),
                "point" if count.is_empty() => Action::Point,
                "scrollUp" => Action::Scroll(steps),
                "scrollDown" => Action::Scroll(-steps),
                button => match button.strip_prefix("button").and_then(|n| n.parse::<u8>().ok()) {
                    Some(n @ 4..=8) if count.is_empty() => Action::Click(Button::Extra(n)),
                    _ => return Err(fail(format!("unknown mouse action \"{arg}\" (click, rightClick, middleClick, button4–button8, scrollUp[:n], scrollDown[:n], point)"))),
                },
            }
        }
        "profile" => Action::Profile(match arg {
            "next" => ProfileTarget::Next,
            "previous" => ProfileTarget::Previous,
            "back" => ProfileTarget::Back,
            "home" => ProfileTarget::Home,
            "app" => ProfileTarget::App,
            id => ProfileTarget::Index(ids.iter().position(|i| *i == id).ok_or_else(|| fail(format!("no profile \"{id}\"")))?),
        }),
        "host" => Action::Host(match arg {
            "next" => HostTarget::Next,
            "previous" => HostTarget::Previous,
            kind => HostTarget::Kind(Hosts::from_name(kind).ok_or_else(|| fail(format!("host:next, host:previous or a kind ({})", Hosts::ALL.map(Hosts::name).join(", "))))?),
        }),
        "buzz" => Action::Buzz(find_buzz(arg, names.buzzes).ok_or_else(|| fail(unknown_buzz(arg)))?),
        "apps" => match arg {
            "next" => Action::Apps(true),
            "previous" => Action::Apps(false),
            _ => return Err(fail(format!("unknown apps action \"{arg}\" (apps:next, apps:previous)"))),
        },
        _ => return Err(fail(format!("unknown action \"{text}\" (none, menu, write, phoneMute, call:, media:, key:, hold:, latch:, type:, mouse:, profile:, host:, buzz:, apps:)"))),
    })
}

/// `cmd+shift+m`, `ctrl+alt+delete`, `f5`, `]`: modifiers, then one key.
pub fn parse_chord(text: &str) -> Result<Chord, String> {
    if text.is_empty() { return Err("a key, like key:enter or key:cmd+shift+m".into()); }
    // "+" alone is the plus key; "cmd++" is ⌘ and plus.
    let (mods_text, key) = match text.strip_suffix("++") {
        Some(rest) => (rest, "+"),
        None => match text.rsplit_once('+') { Some((m, k)) if !k.is_empty() => (m, k), _ => ("", text) },
    };
    let mut modifiers = 0u8;
    if !mods_text.is_empty() {
        for name in mods_text.split('+') {
            modifiers |= match name.to_ascii_lowercase().as_str() {
                "cmd" | "command" | "gui" | "win" | "super" | "meta" => modifiers::GUI,
                "ctrl" | "control" => modifiers::CTRL,
                "alt" | "option" | "opt" => modifiers::ALT,
                "shift" => modifiers::SHIFT,
                other => return Err(format!("unknown modifier \"{other}\" (cmd, ctrl, alt, shift)")),
            };
        }
    }
    let (shift, usage) = key_usage(key).ok_or_else(|| format!("unknown key \"{key}\" (PROFILES.md lists the names)"))?;
    Ok(Chord { modifiers: modifiers | if shift { modifiers::SHIFT } else { 0 }, usage })
}

/// A key name or character → (needs shift, HID usage), US layout.
pub fn key_usage(name: &str) -> Option<(bool, u8)> {
    let lower = name.to_ascii_lowercase();
    let named = match lower.as_str() {
        "enter" | "return" => 0x28, "escape" | "esc" => 0x29, "backspace" => 0x2A, "tab" => 0x2B,
        "space" => 0x2C, "minus" => 0x2D, "equal" | "equals" => 0x2E, "capslock" => 0x39,
        "right" => 0x4F, "left" => 0x50, "down" => 0x51, "up" => 0x52,
        "home" => 0x4A, "pageup" => 0x4B, "delete" | "forwarddelete" => 0x4C, "end" => 0x4D, "pagedown" => 0x4E,
        "insert" => 0x49, "printscreen" => 0x46, "menu" | "application" => 0x65,
        _ => 0,
    };
    if named != 0 { return Some((false, named)); }
    if let Some(n) = lower.strip_prefix('f').and_then(|n| n.parse::<u8>().ok()).filter(|n| (1..=12).contains(n)) {
        return Some((false, 0x3A + n - 1));
    }
    let mut chars = name.chars();
    let (Some(c), None) = (chars.next(), chars.next()) else { return None };
    char_usage(c)
}

/// One character → (needs shift, HID usage), US layout.
pub fn char_usage(c: char) -> Option<(bool, u8)> {
    Some(match c {
        'a'..='z' => (false, 0x04 + (c as u8 - b'a')),
        'A'..='Z' => (true, 0x04 + (c as u8 - b'A')),
        '1'..='9' => (false, 0x1E + (c as u8 - b'1')),
        '0' => (false, 0x27),
        ' ' => (false, 0x2C),
        '-' => (false, 0x2D), '_' => (true, 0x2D), '=' => (false, 0x2E), '+' => (true, 0x2E),
        '[' => (false, 0x2F), '{' => (true, 0x2F), ']' => (false, 0x30), '}' => (true, 0x30),
        '\\' => (false, 0x31), '|' => (true, 0x31), ';' => (false, 0x33), ':' => (true, 0x33),
        '\'' => (false, 0x34), '"' => (true, 0x34), '`' => (false, 0x35), '~' => (true, 0x35),
        ',' => (false, 0x36), '<' => (true, 0x36), '.' => (false, 0x37), '>' => (true, 0x37),
        '/' => (false, 0x38), '?' => (true, 0x38),
        '!' => (true, 0x1E), '@' => (true, 0x1F), '#' => (true, 0x20), '$' => (true, 0x21), '%' => (true, 0x22),
        '^' => (true, 0x23), '&' => (true, 0x24), '*' => (true, 0x25), '(' => (true, 0x26), ')' => (true, 0x27),
        _ => return None,
    })
}

/// Counts one finger's taps into single, double and triple taps. The band reports every tap
/// (`singleTap`) and a `doubleTap` with the second; a tap waits `TAP_WINDOW` for another only if
/// the profile binds more taps of that finger, so double taps alone have no delay.
#[derive(Debug, Default)]
pub struct Taps {
    fingers: [FingerTaps; 2],
}

#[derive(Debug, Default)]
struct FingerTaps {
    count: u8,
    last: f64,
    /// The last count emitted, and when (the band's doubleTap arrives with the tap that made it).
    emitted: Option<(u8, f64)>,
    /// A hold of this finger is on: its taps aren't taps.
    holding: bool,
    /// Taps are ignored until then (a hold was just let go).
    quiet_until: f64,
}

impl Taps {
    fn finger(&mut self, finger: Finger) -> &mut FingerTaps { &mut self.fingers[finger as usize] }

    /// A single tap (`double`: the band's doubleTap). `max` is the profile's highest bound count for
    /// this finger. Returns a count to act on now.
    pub fn tap(&mut self, finger: Finger, double: bool, now: f64, max: u8) -> Option<u8> {
        let f = self.finger(finger);
        if max == 0 || f.holding || now < f.quiet_until { return None; }
        if f.count > 0 && now - f.last > TAP_WINDOW { f.count = 0; }
        if double {
            let counted = f.count >= 2 || f.emitted.is_some_and(|(n, at)| n >= 2 && now - at < TAP_WINDOW / 2.0);
            if counted || max < 2 { return None; }
            f.count = 2;
        } else {
            f.count += 1;
        }
        f.last = now;
        if f.count >= max {
            let count = f.count.min(max);
            f.count = 0;
            f.emitted = Some((count, now));
            return Some(count);
        }
        None
    }

    /// Counts whose window has passed.
    pub fn poll(&mut self, now: f64) -> Vec<(Finger, u8)> {
        let mut done = Vec::new();
        for finger in [Finger::Index, Finger::Middle] {
            let f = self.finger(finger);
            if f.count > 0 && now - f.last > TAP_WINDOW {
                done.push((finger, f.count));
                f.emitted = Some((f.count, now));
                f.count = 0;
            }
        }
        done
    }

    /// A hold of this finger began: what it tapped just before isn't a tap.
    pub fn hold(&mut self, finger: Finger) {
        let f = self.finger(finger);
        f.count = 0;
        f.holding = true;
    }

    /// The hold ended: nor is what the band reports as it lets go.
    pub fn release(&mut self, finger: Finger, now: f64) {
        let f = self.finger(finger);
        if std::mem::take(&mut f.holding) { f.quiet_until = now + 0.3; }
    }
}

/// A chain waits this long (s) after its last swipe for the next, like vim's `timeoutlen`.
pub const CHAIN_GAP: f64 = 0.8;

/// What thumb swipes came to (`Chains`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChainStep {
    /// The swipes so far start a bound chain: they wait for the next (`CHAIN_GAP`).
    Wait(Chain),
    /// A bound chain, swiped.
    Chain(Chain),
    /// A plain swipe: it starts no bound chain, or nothing followed it.
    Swipe(Gesture),
    /// Swipes that start a bound chain but stopped short of one, or went off it.
    Dead(Chain),
}

/// Thumb swipes into bound chains (`chain.uul`), the way vim reads key sequences. A swipe that
/// starts no bound chain is a plain swipe at once; one that does waits `CHAIN_GAP` for the next;
/// a whole chain no longer one goes on from runs at once.
#[derive(Debug, Default)]
pub struct Chains {
    so_far: Chain,
    /// When `so_far` began, and its last swipe.
    started: f64,
    last: f64,
}

impl Chains {
    /// The swipes waiting for the next, if any.
    pub fn pending(&self) -> Option<Chain> { (!self.so_far.is_empty()).then_some(self.so_far) }

    /// Seconds since the swipes waiting began.
    pub fn age(&self, now: f64) -> f64 { now - self.started }

    pub fn clear(&mut self) { self.so_far = Chain::default(); }

    /// One thumb swipe (`Gesture::SwipeUp` …), with the chains bound now. What it came to, in
    /// order: what was waiting, if this swipe went off every chain it started, then its own step.
    pub fn swipe(&mut self, swipe: Gesture, now: f64, bound: &[Chain]) -> Vec<ChainStep> {
        let starts = |chain: &Chain| bound.iter().any(|b| b.starts_with(*chain));
        let mut steps = Vec::new();
        let chain = match self.so_far.push(swipe).filter(starts) {
            Some(chain) => chain,
            None => {
                steps.extend(self.finish(bound));
                match Chain::default().push(swipe).filter(starts) {
                    Some(chain) => chain,
                    None => { steps.push(ChainStep::Swipe(swipe)); return steps; }
                }
            }
        };
        if self.so_far.is_empty() { self.started = now; }
        if bound.contains(&chain) && !bound.iter().any(|b| b.len() > chain.len() && b.starts_with(chain)) {
            self.clear();
            steps.push(ChainStep::Chain(chain));
        } else {
            self.so_far = chain;
            self.last = now;
            steps.push(ChainStep::Wait(chain));
        }
        steps
    }

    /// The swipes waiting, once `CHAIN_GAP` has passed with no other.
    pub fn poll(&mut self, now: f64, bound: &[Chain]) -> Option<ChainStep> {
        if self.so_far.is_empty() || now - self.last < CHAIN_GAP { return None; }
        self.finish(bound)
    }

    /// The swipes waiting, now: a bound chain, one plain swipe, or a dead end.
    pub fn finish(&mut self, bound: &[Chain]) -> Option<ChainStep> {
        let chain = std::mem::take(&mut self.so_far);
        if chain.is_empty() { return None; }
        Some(if bound.contains(&chain) { ChainStep::Chain(chain) }
             else if chain.len() == 1 { ChainStep::Swipe(chain.swipes().next().expect("one swipe")) }
             else { ChainStep::Dead(chain) })
    }
}

#[cfg(test)]
mod tests;
