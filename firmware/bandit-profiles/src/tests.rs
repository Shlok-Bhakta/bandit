use super::*;

fn vectors(dir: &str) -> Vec<(String, String)> {
    let path = format!("{}/tests/{dir}", env!("CARGO_MANIFEST_DIR"));
    let mut files: Vec<_> = std::fs::read_dir(&path).unwrap().map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|e| e == "json")).collect();
    files.sort();
    files.into_iter().map(|p| (p.file_name().unwrap().to_string_lossy().into_owned(), std::fs::read_to_string(&p).unwrap())).collect()
}

#[test]
fn the_built_in_profiles_are_valid_and_do_what_the_dongle_did() {
    let set = ProfileSet::builtin();
    let ids: Vec<_> = set.profiles.iter().map(|p| p.id.as_str()).collect();
    assert_eq!(ids, ["media", "slides", "write", "copilot", "tv"]);
    let media = &set.profiles[0];
    assert_eq!(media.action(Gesture::MiddleDoubleTap, HostKind::Phone), Some(&Action::PhoneMute));
    assert_eq!(media.action(Gesture::MiddleDoubleTap, HostKind::Windows),
               Some(&Action::Key(Chord { modifiers: modifiers::GUI | modifiers::SHIFT, usage: 0x10 })));
    assert_eq!(media.action(Gesture::IndexHold, HostKind::Mac), Some(&Action::Menu));
    assert_eq!(media.action(Gesture::SwipeUp, HostKind::Mac), None);
    let write = &set.profiles[2];
    assert!(write.types(HostKind::Linux) && write.points(HostKind::Mac) && !write.types(HostKind::Phone));
    assert_eq!(write.action(Gesture::SwipeDown, HostKind::Mac), Some(&Action::Scroll(-4)));
    let copilot = &set.profiles[3];
    assert_eq!(copilot.action(Gesture::MiddleHold, HostKind::Mac), Some(&Action::Hold(Chord { modifiers: modifiers::ALT, usage: 0x2C })));
    assert_eq!(copilot.action(Gesture::SwipeRight, HostKind::Mac), Some(&Action::Key(Chord { modifiers: modifiers::GUI | modifiers::SHIFT, usage: 0x30 })));
    assert_eq!(copilot.action(Gesture::SwipeUp, HostKind::Mac), Some(&Action::Key(Chord { modifiers: modifiers::GUI, usage: 0x34 })));
    assert_eq!(set.start_for(HostKind::Tv), 4);
    assert_eq!(set.start_for(HostKind::Phone), 0);
    assert_eq!(set.menu.get(&'w'), Some(&Action::Profile(ProfileTarget::Index(2))));
    assert_eq!(set.menu.get(&'l'), Some(&Action::Host(HostTarget::Next)));
    assert!(!set.profiles[1].allows(HostKind::Phone));
    assert!(media.uses_motion(HostKind::Phone) && write.uses_motion(HostKind::Mac));
    // A flick sideways goes to the next or previous host from any profile (0.26): one pinch, not
    // home first. Where the pinch is the pointer, it points instead.
    let tv = &set.profiles[4];
    assert_eq!(tv.action(Gesture::FlickRight, HostKind::Tv), Some(&Action::Host(HostTarget::Next)));
    assert_eq!(copilot.action(Gesture::FlickLeft, HostKind::Mac), Some(&Action::Host(HostTarget::Previous)));
    assert!(tv.flicks(HostKind::Tv) && !write.flicks(HostKind::Mac));
}

#[test]
fn every_valid_vector_parses() {
    for (name, text) in vectors("valid") {
        ProfileSet::parse(&text).unwrap_or_else(|e| panic!("{name}: {e}"));
    }
}

#[test]
fn every_invalid_vector_fails_where_expected() {
    let expected = std::fs::read_to_string(format!("{}/tests/invalid/expected.tsv", env!("CARGO_MANIFEST_DIR"))).unwrap();
    let expected: BTreeMap<&str, &str> = expected.lines().filter_map(|l| l.split_once('\t')).collect();
    let files = vectors("invalid");
    assert_eq!(files.len(), expected.len(), "every invalid vector has an expected path");
    for (name, text) in files {
        let error = ProfileSet::parse(&text).expect_err(&name);
        assert_eq!(error.path, expected[name.as_str()], "{name}: {error}");
    }
}

#[test]
fn the_everything_vector_resolves_by_host() {
    let set = ProfileSet::parse(&vectors("valid").into_iter().find(|(n, _)| n == "everything.json").unwrap().1).unwrap();
    let music = &set.profiles[0];
    assert_eq!(music.action(Gesture::MiddleHold, HostKind::Phone), Some(&Action::Media(Media::Voice)));
    assert_eq!(music.action(Gesture::MiddleHold, HostKind::Windows), Some(&Action::Hold(Chord { modifiers: modifiers::ALT, usage: 0x2C })));
    // An exact kind beats "computer".
    assert_eq!(music.action(Gesture::MiddleHold, HostKind::Mac),
               Some(&Action::Hold(Chord { modifiers: modifiers::GUI | modifiers::SHIFT, usage: 0x2C })));
    // "none" as the default: a TV gets nothing.
    assert_eq!(music.action(Gesture::MiddleHold, HostKind::Tv), None);
    assert_eq!(music.action(Gesture::MiddleTripleTap, HostKind::Mac), None);
    assert_eq!(music.max_taps(Finger::Index, HostKind::Mac), 3);
    assert_eq!(music.action(Gesture::SwipeUp, HostKind::Phone), Some(&Action::Call(Call::Answer)));
    assert_eq!(music.action(Gesture::SwipeDown, HostKind::Phone), Some(&Action::Call(Call::End)));
    assert_eq!(music.action(Gesture::SwipeUp, HostKind::Mac), None);
    assert_eq!(music.max_taps(Finger::Middle, HostKind::Mac), 2, "middle.tripleTap is bound to none");
    let desk = &set.profiles[1];
    assert_eq!(desk.action(Gesture::SwipeUp, HostKind::Mac), Some(&Action::Scroll(10)));
    assert_eq!(desk.action(Gesture::MiddleTap, HostKind::Mac), Some(&Action::Key(Chord { modifiers: modifiers::GUI | modifiers::SHIFT, usage: 0x2E })));
    assert_eq!(desk.action(Gesture::IndexTap, HostKind::Mac), Some(&Action::Key(Chord { modifiers: 0, usage: 0x45 })));
    assert_eq!(set.start_for(HostKind::Linux), 1);
    assert_eq!(set.step(1, true, HostKind::Phone), Some(0), "desk isn't for a phone, music is");
    assert_eq!(set.menu.get(&'5'), Some(&Action::Type("hello".into())));
    assert_eq!(desk.action(Gesture::IndexTripleTap, HostKind::Mac), Some(&Action::Write(15)));
    assert_eq!(set.menu.get(&'w'), Some(&Action::Write(WRITE_SECONDS)));
    // Apps: any case; only for a host the profile allows.
    assert_eq!(set.for_app("com.google.chrome", HostKind::Mac), Some(1));
    assert_eq!(set.for_app("org.mozilla.firefox", HostKind::Phone), None);
    assert_eq!(set.for_app("com.apple.Notes", HostKind::Mac), None);
}

#[test]
fn chords() {
    assert_eq!(parse_chord("cmd+shift+]"), Ok(Chord { modifiers: modifiers::GUI | modifiers::SHIFT, usage: 0x30 }));
    assert_eq!(parse_chord("ctrl+alt+delete"), Ok(Chord { modifiers: modifiers::CTRL | modifiers::ALT, usage: 0x4C }));
    assert_eq!(parse_chord("+"), Ok(Chord { modifiers: modifiers::SHIFT, usage: 0x2E }));
    assert_eq!(parse_chord("Option+F5"), Ok(Chord { modifiers: modifiers::ALT, usage: 0x3E }));
    assert_eq!(parse_chord("A"), Ok(Chord { modifiers: modifiers::SHIFT, usage: 0x04 }));
    assert!(parse_chord("cmd+").is_err());
    assert!(parse_chord("hyper+a").is_err());
    assert!(parse_chord("f13").is_err());
}

#[test]
fn mouse_buttons_four_to_eight_and_a_phone_pointer() {
    assert_eq!(parse_action("mouse:button4", &[], "x"), Ok(Action::Click(Button::Extra(4))));
    assert_eq!(parse_action("mouse:button8", &[], "x"), Ok(Action::Click(Button::Extra(8))));
    for wrong in ["mouse:button3", "mouse:button9", "mouse:button4:2", "mouse:button"] {
        assert!(parse_action(wrong, &[], "x").is_err(), "{wrong}");
    }
    let set = ProfileSet::parse(r#"{"format":"bandit-profiles","version":1,"name":"t","profiles":[{"id":"p","name":"P","pointer":true,"gestures":{"flick.up":"media:next"}}]}"#).unwrap();
    let pointer = &set.profiles[0];
    assert!(pointer.points(HostKind::Phone) && pointer.points(HostKind::Mac) && !pointer.points(HostKind::Tv));
    assert!(!pointer.flicks(HostKind::Phone) && pointer.flicks(HostKind::Tv), "the pinch points where it can, flicks elsewhere");
}

#[test]
fn files_over_the_limit_are_refused() {
    let big = format!("{{\"format\":\"bandit-profiles\",\"version\":1,\"name\":\"{}\",\"profiles\":[]}}", " ".repeat(MAX_BYTES));
    assert!(ProfileSet::parse(&big).unwrap_err().message.contains("too big"));
}

#[test]
fn files_nested_too_deep_are_refused_before_parsing() {
    let deep = format!("{{\"format\":\"bandit-profiles\",\"version\":1,\"name\":\"x\",\"profiles\":[{}1{}]}}", "[".repeat(120), "]".repeat(120));
    assert!(ProfileSet::parse(&deep).unwrap_err().message.contains("nested"));
    // Brackets in strings don't count.
    let quoted = format!("{{\"format\":\"bandit-profiles\",\"version\":1,\"name\":\"{}\\\"{}\",\"profiles\":[]}}", "[".repeat(40), "{".repeat(40));
    assert!(!ProfileSet::parse(&quoted).unwrap_err().message.contains("nested"));
    assert!(nesting(DEFAULT_JSON) <= 5);
}

#[test]
fn a_double_tap_with_only_doubles_bound_acts_at_once() {
    let mut taps = Taps::default();
    // The band: singleTap, then singleTap and doubleTap together.
    assert_eq!(taps.tap(Finger::Index, false, 0.0, 2), None);
    assert_eq!(taps.tap(Finger::Index, false, 0.25, 2), Some(2));
    assert_eq!(taps.tap(Finger::Index, true, 0.25, 2), None, "the band's doubleTap is the same tap");
    assert!(taps.poll(1.0).is_empty());
}

#[test]
fn a_lone_doubletap_message_still_counts() {
    let mut taps = Taps::default();
    assert_eq!(taps.tap(Finger::Middle, true, 5.0, 2), Some(2));
}

#[test]
fn a_single_tap_waits_when_doubles_are_bound_too() {
    let mut taps = Taps::default();
    assert_eq!(taps.tap(Finger::Index, false, 0.0, 2), None);
    assert!(taps.poll(0.3).is_empty());
    assert_eq!(taps.poll(0.5), vec![(Finger::Index, 1)]);
}

#[test]
fn triple_taps() {
    let mut taps = Taps::default();
    assert_eq!(taps.tap(Finger::Index, false, 0.0, 3), None);
    assert_eq!(taps.tap(Finger::Index, false, 0.25, 3), None);
    assert_eq!(taps.tap(Finger::Index, true, 0.25, 3), None);
    assert_eq!(taps.tap(Finger::Index, false, 0.5, 3), Some(3));
    // Two taps with a triple bound: the double comes once the window passes.
    assert_eq!(taps.tap(Finger::Middle, false, 2.0, 3), None);
    assert_eq!(taps.tap(Finger::Middle, false, 2.2, 3), None);
    assert_eq!(taps.tap(Finger::Middle, true, 2.2, 3), None);
    assert_eq!(taps.poll(2.7), vec![(Finger::Middle, 2)]);
}

#[test]
fn single_taps_alone_act_at_once_and_fingers_are_separate() {
    let mut taps = Taps::default();
    assert_eq!(taps.tap(Finger::Index, false, 0.0, 1), Some(1));
    assert_eq!(taps.tap(Finger::Index, false, 0.2, 1), Some(1));
    assert_eq!(taps.tap(Finger::Index, true, 0.2, 1), None);
    assert_eq!(taps.tap(Finger::Middle, false, 0.3, 0), None, "nothing bound");
}

#[test]
fn a_hold_is_not_a_tap() {
    let mut taps = Taps::default();
    assert_eq!(taps.tap(Finger::Index, false, 0.0, 2), None);
    taps.hold(Finger::Index);
    assert_eq!(taps.tap(Finger::Index, false, 0.5, 2), None, "while held");
    taps.release(Finger::Index, 2.0);
    assert_eq!(taps.tap(Finger::Index, false, 2.1, 1), None, "as it lets go");
    assert!(taps.poll(3.0).is_empty());
    assert_eq!(taps.tap(Finger::Index, false, 3.0, 1), Some(1));
}

#[test]
fn buzz_patterns() {
    assert_eq!(parse_pattern("250 _200 250*90"), Ok(vec![
        Pulse { at_ms: 0, ms: 250, strength: DEFAULT_STRENGTH }, Pulse { at_ms: 450, ms: 250, strength: 90 }]));
    assert_eq!(pattern_ms(&parse_pattern("250 _200 250*90").unwrap()), 700);
    assert_eq!(Pulse { at_ms: 0, ms: 1, strength: 100 }.amplitude(), 255);
    assert_eq!(Pulse { at_ms: 0, ms: 1, strength: 63 }.amplitude(), 161);
    for bad in ["", "_100 200", "200 _100", "200 _100 _100 200", "10", "2001", "200*0", "200*101", "200x", "-5", "200 _5000 200",
                "2000 _100 2000 _100 2000 _100 2000 _100 2000"] {
        assert!(parse_pattern(bad).is_err(), "{bad:?}");
    }
    for (name, text) in BUILTIN_BUZZES { assert!(parse_pattern(text).is_ok(), "{name}"); }
}

#[test]
fn band_events_name_what_the_band_says() {
    let swipe_in = Gesture::from_name("band.thumb.swipeIn").unwrap();
    assert_eq!(swipe_in.name(), "band.thumb.swipeIn");
    let Gesture::Band(event) = swipe_in else { panic!() };
    assert!(event.matches("thumb", "swipeIn", "unknown"));
    assert!(!event.matches("index", "swipeIn", "unknown"));
    assert_eq!(Gesture::from_name("band.wake").unwrap().name(), "band.wake");
    assert!(Gesture::from_name("band.pinky.tap").is_none() && Gesture::from_name("band.index.squeeze").is_none());
    let names: Vec<String> = BandEvent::of_message("index", "tap", "singleTap").into_iter().map(|e| Gesture::Band(e).name()).collect();
    assert_eq!(names, ["band.index.tap", "band.index.singleTap", "band.tap", "band.singleTap"]);
    assert_eq!(BandEvent::of_message("notApplicable", "wake", "unknown").len(), 1);
}

#[test]
fn the_buzzes_vector_resolves() {
    let set = ProfileSet::parse(&vectors("valid").into_iter().find(|(n, _)| n == "buzzes-and-flicks.json").unwrap().1).unwrap();
    let zap = parse_pattern("40*100 _60 40*100").unwrap();
    assert_eq!(set.feedback(Feedback::AlertQuestion), Some(&zap));
    assert_eq!(set.feedback(Feedback::Connected), None, "none is silent");
    // A file's pattern replaces the built-in one of the same name, everywhere it's used.
    assert_eq!(set.feedback(Feedback::AlertDone), Some(&parse_pattern("120 _80 120 _80 300*95").unwrap()));
    assert_eq!(set.feedback(Feedback::Refused), set.pattern("long").as_ref());
    assert_eq!(set.feedback(Feedback::Gesture), set.pattern("tick").as_ref());
    assert_eq!(set.menu.get(&'z'), Some(&Action::Buzz(zap.clone())));
    let car = &set.profiles[0];
    assert_eq!(car.buzz, set.pattern("rise").unwrap());
    assert_eq!(car.action(Gesture::FlickUp, HostKind::Phone), Some(&Action::Media(Media::VolumeUp)));
    assert_eq!(car.action(Gesture::FlickUp, HostKind::Mac), None);
    assert_eq!(car.buzz(Gesture::FlickLeft, HostKind::Phone), Some(&zap));
    assert_eq!(car.buzz(Gesture::FlickRight, HostKind::Phone), None);
    assert!(car.uses_motion(HostKind::Phone) && car.flicks(HostKind::Phone));
    assert_eq!(car.band_events().count(), 4);
    assert_eq!(car.action(Gesture::from_name("band.wake").unwrap(), HostKind::Phone), None);
    let desk = &set.profiles[1];
    assert_eq!(desk.buzz, set.pattern("triple").unwrap());
    assert_eq!(desk.action(Gesture::FlickRight, HostKind::Mac), Some(&Action::Apps(true)));
    assert!(!desk.flicks(HostKind::Mac), "a pointer profile's pinch moves the pointer");
    assert_eq!(set.profiles[2].buzz, set.pattern("tap").unwrap(), "null is the default");
}

#[test]
fn modes_everywhere_bindings_win_for_the_kinds_they_cover() {
    let set = ProfileSet::parse(&vectors("valid").into_iter().find(|(n, _)| n == "modes.json").unwrap().1).unwrap();
    let (home, copilot) = (&set.profiles[0], &set.profiles[1]);
    for profile in [home, copilot] {
        assert_eq!(profile.action(Gesture::FlickDown, HostKind::Mac), Some(&Action::Profile(ProfileTarget::Back)));
        assert_eq!(profile.action(Gesture::MiddleTripleTap, HostKind::Phone), Some(&Action::Call(Call::Toggle)));
        assert_eq!(profile.action(Gesture::FlickUp, HostKind::Mac), Some(&Action::Profile(ProfileTarget::App)));
    }
    // Everywhere's flick.up is for computers: the phone keeps home's own.
    assert_eq!(home.action(Gesture::FlickUp, HostKind::Phone), Some(&Action::Click(Button::Extra(7))));
    assert_eq!(home.action(Gesture::FlickDown, HostKind::Phone), Some(&Action::Profile(ProfileTarget::Back)), "everywhere beats home's own");
    assert_eq!(home.action(Gesture::MiddleHold, HostKind::Mac), Some(&Action::Point));
    assert!(copilot.flicks(HostKind::Mac), "everywhere's flicks count as the profile's");
    assert_eq!(copilot.max_taps(Finger::Middle, HostKind::Mac), 3, "middle taps wait for call:toggle's third");
    assert_eq!(set.menu.get(&'h'), Some(&Action::Profile(ProfileTarget::Home)));
    assert_eq!(home.buzz, set.pattern("home").unwrap());
    assert_eq!(copilot.focus, Some(Chord { modifiers: modifiers::ALT, usage: 0x13 }));
    assert_eq!(home.focus, None);
}

#[test]
fn the_apps_colour_is_read_and_anything_else_there_ignored() {
    let json = |color: &str| format!(r#"{{"format":"bandit-profiles","version":1,"profiles":[{{"id":"a","name":"A","color":{color}}}]}}"#);
    assert_eq!(ProfileSet::parse(&json("\"#ff616b\"")).unwrap().profiles[0].color, Some(0xff616b));
    for other in ["\"red\"", "\"#fff\"", "3", "null"] {
        assert_eq!(ProfileSet::parse(&json(other)).unwrap().profiles[0].color, None, "{other}");
    }
}

#[test]
fn sets_saved_before_the_rename_still_read() {
    let set = ProfileSet::parse(r#"{"format":"np-profiles","version":1,"profiles":[{"id":"a","name":"A"}]}"#).unwrap();
    assert_eq!(set.profiles[0].id, "a");
}

#[test]
fn palm_gestures() {
    let up_tap = Gesture::from_name("palmUp.index.tap").unwrap();
    assert_eq!(up_tap, Gesture::IndexTap.with_palm(Facing::Up).unwrap());
    assert_eq!(up_tap.name(), "palmUp.index.tap");
    assert_eq!(up_tap.plain(), Gesture::IndexTap);
    assert_eq!(Gesture::from_name("palmSide.middle.hold").unwrap().plain(), Gesture::MiddleHold);
    // The dial and flicks turn the wrist: no palm way.
    assert!(Gesture::from_name("palmUp.dial.cw").is_none() && Gesture::from_name("palmUp.flick.up").is_none());
    assert!(Gesture::from_name("palmBack.index.tap").is_none());
    let set = ProfileSet::parse(r#"{"format": "bandit-profiles", "version": 1, "profiles": [
        {"id": "a", "name": "A", "gestures": {"index.tap": "media:playPause", "palmUp.index.doubleTap": "media:next", "palmDown.middle.hold": "hold:alt+space"}}]}"#).unwrap();
    let profile = &set.profiles[0];
    assert!(profile.palms(HostKind::Mac));
    // A palm-up double tap makes a single tap wait for the second.
    assert_eq!(profile.max_taps(Finger::Index, HostKind::Mac), 2);
    assert_eq!(profile.action(Gesture::from_name("palmUp.index.doubleTap").unwrap(), HostKind::Mac), Some(&Action::Media(Media::Next)));
}

fn chain(letters: &str) -> Chain {
    letters.chars().fold(Chain::default(), |chain, l| chain.push(Chain::LETTERS.iter().find(|(x, _)| *x == l).unwrap().1).unwrap())
}

#[test]
fn chains_read_and_name() {
    let uul = Gesture::from_name("chain.uul").unwrap();
    assert_eq!(uul, Gesture::Chain(chain("uul")));
    assert_eq!(uul.name(), "chain.uul");
    assert_eq!(chain("uul").swipes().collect::<Vec<_>>(), [Gesture::SwipeUp, Gesture::SwipeUp, Gesture::SwipeLeft]);
    assert!(chain("uul").starts_with(chain("uu")) && chain("uul").starts_with(chain("uul")) && !chain("uul").starts_with(chain("ul")));
    assert_eq!(Gesture::from_name("chain.rdlur").unwrap().name(), "chain.rdlur");
    for bad in ["chain.u", "chain.uuuuuu", "chain.", "chain.uxl", "chain.UU", "palmUp.chain.uu"] { assert!(Gesture::from_name(bad).is_none(), "{bad}"); }
    let set = ProfileSet::parse(r#"{"format": "bandit-profiles", "version": 1, "everywhere": {"chain.dd": "profile:back"}, "profiles": [
        {"id": "a", "name": "A", "gestures": {"swipe.up": "key:up", "chain.uul": "key:cmd+w", "chain.ur": {"mac": "key:cmd+t"}}}]}"#).unwrap();
    let profile = &set.profiles[0];
    let names = |kind| profile.chains(kind).into_iter().map(Chain::letters).collect::<Vec<_>>();
    assert_eq!(names(HostKind::Mac), ["dd", "ur", "uul"]);
    assert_eq!(names(HostKind::Phone), ["dd", "uul"]);
    // Like a swipe: nothing held.
    let held = ProfileSet::parse(r#"{"format": "bandit-profiles", "version": 1, "profiles": [{"id": "a", "name": "A", "gestures": {"chain.uu": "hold:alt+space"}}]}"#).unwrap_err();
    assert_eq!(held.path, "profiles[0].gestures.chain.uu");
    let bad = ProfileSet::parse(r#"{"format": "bandit-profiles", "version": 1, "profiles": [{"id": "a", "name": "A", "gestures": {"chain.ux": "key:a"}}]}"#).unwrap_err();
    assert_eq!(bad.message, "a chain is 2–5 thumb swipes, each u, d, l or r (up, down, left, right), like chain.uul");
}

#[test]
fn chains_resolve_like_vim() {
    use ChainStep::{Chain as Whole, Dead, Swipe, Wait};
    let (up, down, left, right) = (Gesture::SwipeUp, Gesture::SwipeDown, Gesture::SwipeLeft, Gesture::SwipeRight);
    let bound = [chain("uu"), chain("uul"), chain("dr")];
    let mut chains = Chains::default();
    // A swipe that starts no chain: at once.
    assert_eq!(chains.swipe(left, 0.0, &bound), [Swipe(left)]);
    // One that does waits, and alone after the gap is the plain swipe.
    assert_eq!(chains.swipe(up, 1.0, &bound), [Wait(chain("u"))]);
    assert_eq!(chains.poll(1.0 + CHAIN_GAP - 0.01, &bound), None);
    assert_eq!(chains.poll(1.0 + CHAIN_GAP, &bound), Some(Swipe(up)));
    // uu is whole but uul goes on from it: it waits, then runs.
    assert_eq!(chains.swipe(up, 3.0, &bound), [Wait(chain("u"))]);
    assert_eq!(chains.swipe(up, 3.5, &bound), [Wait(chain("uu"))]);
    assert_eq!(chains.pending(), Some(chain("uu")));
    assert_eq!(chains.poll(4.0, &bound), None);
    assert_eq!(chains.poll(4.35, &bound), Some(Whole(chain("uu"))));
    // uul: nothing goes on from it, so at once.
    chains.swipe(up, 5.0, &bound);
    chains.swipe(up, 5.3, &bound);
    assert_eq!(chains.swipe(left, 5.6, &bound), [Whole(chain("uul"))]);
    assert_eq!(chains.pending(), None);
    // uu then d: uu runs, and d starts dr.
    chains.swipe(up, 7.0, &bound);
    chains.swipe(up, 7.3, &bound);
    assert_eq!(chains.swipe(down, 7.6, &bound), [Whole(chain("uu")), Wait(chain("d"))]);
    assert_eq!(chains.swipe(right, 7.9, &bound), [Whole(chain("dr"))]);
    // u then d: u was the plain swipe; d waits. Then l: d alone is the plain swipe, l starts nothing.
    chains.swipe(up, 9.0, &bound);
    assert_eq!(chains.swipe(down, 9.3, &bound), [Swipe(up), Wait(chain("d"))]);
    assert_eq!(chains.swipe(left, 9.6, &bound), [Swipe(down), Swipe(left)]);
    // Two of a longer chain, then off it: a dead end, and the new swipe on its own.
    let bound = [chain("uuld")];
    chains.swipe(up, 11.0, &bound);
    chains.swipe(up, 11.3, &bound);
    assert_eq!(chains.swipe(right, 11.6, &bound), [Dead(chain("uu")), Swipe(right)]);
    chains.swipe(up, 13.0, &bound);
    chains.swipe(up, 13.3, &bound);
    chains.swipe(left, 13.6, &bound);
    assert_eq!(chains.age(14.0), 1.0);
    assert_eq!(chains.poll(14.4, &bound), Some(Dead(chain("uul"))));
    // Another gesture ends what waits.
    chains.swipe(up, 15.0, &bound);
    assert_eq!(chains.finish(&bound), Some(Swipe(up)));
    assert_eq!(chains.finish(&bound), None);
    // Five long: whole at once.
    let bound = [chain("udlru")];
    let steps: Vec<_> = chain("udlru").swipes().flat_map(|swipe| chains.swipe(swipe, 16.0, &bound)).collect();
    assert_eq!(steps, [Wait(chain("u")), Wait(chain("ud")), Wait(chain("udl")), Wait(chain("udlr")), Whole(chain("udlru"))]);
}

#[test]
fn a_latch_is_a_chord_on_any_gesture() {
    let set = ProfileSet::parse(r#"{"format":"bandit-profiles","version":1,"profiles":[{"id":"a","name":"A","gestures":{"middle.doubleTap":"latch:alt+space"}}]}"#).unwrap();
    assert_eq!(set.profiles[0].action(Gesture::MiddleDoubleTap, HostKind::Mac), Some(&Action::Latch(Chord { modifiers: modifiers::ALT, usage: 0x2C })));
    assert!(parse_action("latch:", &[], "x").is_err());
}

#[test]
fn the_samsung_tv_profile_sends_its_remote_keys_at_once() {
    let (_, text) = vectors("valid").into_iter().find(|(name, _)| name == "samsung-tv.json").unwrap();
    let set = ProfileSet::parse(&text).unwrap();
    let tv = &set.profiles[set.start_for(HostKind::Tv)];
    let key = |usage| Some(Action::Key(Chord { modifiers: 0, usage }));
    // Samsung reads Esc as Back, F5 as Home, F10 and F9 as the volume.
    assert_eq!(tv.action(Gesture::MiddleTap, HostKind::Tv).cloned(), key(0x29));
    assert_eq!(tv.action(Gesture::MiddleHold, HostKind::Tv).cloned(), key(0x3E));
    assert_eq!(tv.action(Gesture::DialCw, HostKind::Tv).cloned(), key(0x43));
    assert_eq!(tv.action(Gesture::DialCcw, HostKind::Tv).cloned(), key(0x42));
    // No double taps bound: OK and Back go at the first tap.
    assert_eq!(tv.max_taps(Finger::Index, HostKind::Tv), 1);
    assert_eq!(tv.max_taps(Finger::Middle, HostKind::Tv), 1);
    assert!(tv.uses_motion(HostKind::Tv), "the dial");
}

#[test]
fn the_tcl_google_tv_profile_uses_android_keys() {
    let (_, text) = vectors("valid").into_iter().find(|(name, _)| name == "tcl-google-tv.json").unwrap();
    let set = ProfileSet::parse(&text).unwrap();
    let tv = &set.profiles[set.start_for(HostKind::Tv)];
    // Android reads Esc as Back and Alt+Esc as Home (its keyboards' fallback keys), and the media
    // volume keys as the volume (Samsung's Tizen wants F9 and F10 instead).
    assert_eq!(tv.action(Gesture::MiddleTap, HostKind::Tv).cloned(), Some(Action::Key(Chord { modifiers: 0, usage: 0x29 })));
    assert_eq!(tv.action(Gesture::MiddleHold, HostKind::Tv).cloned(), Some(Action::Key(Chord { modifiers: modifiers::ALT, usage: 0x29 })));
    assert_eq!(tv.action(Gesture::DialCw, HostKind::Tv).cloned(), Some(Action::Media(Media::VolumeUp)));
    assert_eq!(tv.max_taps(Finger::Index, HostKind::Tv), 1);
}
