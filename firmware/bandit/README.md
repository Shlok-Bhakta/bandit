# bandit (Rust, ESP32-S3)

Your Meta Neural Band without a phone app. An M5Stack Cardputer ADV (an ESP32-S3 with a screen
and a keyboard; any ESP32-S3 with 8 MB of flash runs it headless, like the Seeed XIAO it started
on) connects to the band as its owner
using **band-core** (air-gestures' Rust protocol core, vendored in `../band-core` with fixes for
updated band firmware). It shows up as one Bluetooth device, **Bandit**, that an iPhone and
a laptop can both be paired with. Gestures go to **one active host at a time**, never mirrored. It
works system-wide, in any app and on the lock screen. No software on the laptop.

```
Band ──BLE + L2CAP, encrypted, owner key──▶ Cardputer (ESP32-S3) ──BLE HID──▶ the active host (iPhone or laptop)
                                                  ▲          screen + keyboard
                    Bandit app ── control service: status, routing, logs, signed updates
```

## The Cardputer (v0.18)

The screen shows the band (a breathing green dot while it's live, its battery), the active
profile big on a card in its colour (the app's `color`, or the built-in profiles' own), which
device it's on, and each gesture as it happens (`Index tap  >  Play/Pause`). An open pairing window
shows at the bottom with its seconds left, and an update its progress on the card. The LED glows faintly in the
profile's colour and flashes with each gesture. The Cardputer's own battery is at the top right.
The screen goes dark 10 s after the last key or G0 press (0.18.1); the next key only wakes it (in
keyboard mode it's typed too).

| Key | Does |
|---|---|
| `,` `/` | Previous / next profile (the arrows' keys) |
| `1`–`9` | That profile |
| `tab` (`shift tab`) | Next (previous) device |
| `space` | Play/pause; `;` `.` volume up/down; `[` `]` previous/next track |
| `P` (or **G0**) | Release the band for the phone app, and take it back; hold G0 2 s to pair a computer |
| `B` | Buzz the band (find it) |
| `A` / `I` | Open a pairing window for a computer / a phone (`` ` `` closes it) |
| `fn K` (or `K`) | Keyboard mode: what you type goes to the active computer (`opt` is ⌘, `fn ; , . /` the arrows, `fn 1`… F1…); `fn K` again ends it. Typed keys aren't logged |
| `W` | The swipe lab: prompts words to swipe eyes-free, for labelled logs (below); `space` skips one, any other key stops |
| `H` | The list of keys |

It's recognised by its keyboard controller (a TCA8418 on G8/G9). Without one (a XIAO, or a
Cardputer v1.1, whose keyboard is a plain matrix) the same firmware runs headless. The screen is
drawn in five 27-row bands (3 KB, not a 16 KB frame), and only when what it shows changes.

**Swipe typing's keyboard (experimental).** In a profile whose `middle.hold` is `swipe`, on a
computer, while wrist motion streams (60 s after a word or a middle pinch), the home screen is a
QWERTY keyboard with a dot the wrist moves over it like a mouse: 3.5° of turn a key, so the
keyboard is 35° across and 10.5° high, and the dot stops at its edges (push past one and come back
to recentre; after 2 s without motion it starts on G). Pinching the middle finger puts the pen
down where the dot is and draws the trail; letting go types the word, the guesses below it (an
index tap within 3 s types the next one). Only the dot, the trail's new segment and the key under
the dot are redrawn as it moves, in small windows of the screen.

**Eyes-free.** The keyboard needn't be looked at: a small wave of the hand over one imagined (a
few degrees across) types too. The trace is the pen's own way from where it went down, never held
at the keyboard's edges (the dot still is), every sample counted however slow, a radio gap up to
0.15 s still moving it, and the gyro's offset isn't learnt while the pen is down (a stroke's slow
corners would drift the rest). It's decoded `Decoder::glanced`: shape first, and where it ran on
the keyboard only a soft prior (it helps a trace drawn over the keys, and costs a blind one
nothing). Headless, by shape alone. Each word typed and not backed out (no other gesture before the
next swipe, e.g. Lab's `middle.doubleTap`, alt+backspace) teaches the decoder the hand's keyboard
(`swipe::Habits`: its size, squash and turn; no calibration). One firm tick says the decoder was
sure; two light ticks, unsure: check it, and an index tap within 3 s swaps in the next guess. A
trace under 0.6° across (a pinch held still) types nothing. firmware/swipe's BENCH.md has the
numbers.

**The swipe lab** (`W`) collects labelled swipes for tuning: it shows a common word (not the
keyboard) and the score so far. Swipe it eyes-free, and it logs `SWIPE label: <word>` before the
trace lines, scores the guess (right, guess n, missed), learns from it, and shows the next. It types
nothing. It needs a profile whose `middle.hold` is `swipe`, on a computer. With the dongle on the
logging host, `make log SECS=900 > swipes.log` (in firmware/bandit), then in firmware/swipe `cargo
run --release --example replay -- swipes.log` prints top-1/3/5 and MRR by word length (the real-data
metric). Every swiped word is logged as `SWIPE trace` lines in key widths, labelled or not.

### Moving the dongle to another board

The band and every paired host know the dongle by its Bluetooth address, and the owner key,
pairings and profiles live in NVS. So a new board takes the old one's place by taking both. The
key never leaves the two boards and the machine they're plugged into:

1. Flash v0.18 or later onto the old board (`make flash`; NVS is kept), then on its serial
   `IDENTITY <its MAC>` (`IDENTITY` alone shows it): it now carries its address in NVS.
2. Copy its NVS, leaving it in its bootloader so it goes quiet:
   `espflash read-flash --after no-reset 0x9000 0x6000 nvs.bin` (keep the file private: it holds the key).
3. Flash the new board, then `espflash write-bin 0x9000 nvs.bin`. It boots as the old one: the band
   is live in seconds and the hosts reconnect, nothing re-paired.
4. Unplug the old board and don't power it again as it is: two dongles with one address fight
   over the band. (`IDENTITY clear` and `FORGET` on it first, if you want to reuse it.)

## Games (v0.25; Rocks v0.25.1)

Eight games on the Cardputer's screen, played with the band alone: a demo of what it senses. Open
them with the `games` action, the letter menu's `g` (unless the set binds `g` to something else),
or the Cardputer's `J`. While they're open the dongle sends nothing to any host. Swipe or turn the
pinch dial to choose, tap index to thumb to play, hold the middle finger to go back (and, from the
list, to leave).

| Game | The band's sense | How |
|---|---|---|
| Rocks | Wrist roll, pinch, tap | The ship turns as the wrist rolls (a quarter turn each way points it anywhere); hold the index pinch to thrust, feeling the engine, tap the middle finger to fire. Swipe down: hyperspace; up: straight up is where the wrist is; sideways: swap the turn |
| Flap | Tap | Each index tap flies up through the gaps |
| 2048 | Thumb swipes | Slide the tiles; the band ticks for a merge, harder for bigger ones |
| Chomp | Thumb swipes | A maze, four ghosts; a swipe waits until the maze lets it turn |
| Safe | Pinch dial, haptics | Every number ticks on the wrist and the combination's clunks; let go of the pinch on it |
| Pool | Pinch dial, tap | Turn to aim (swipes nudge a degree), tap to swing the power, tap to strike; knocks buzz |
| Echo | Haptics | One buzz is the index finger, two the middle: tap the sequence back. Swipe up: eyes shut |
| Slalom | Wrist tilt | Roll the wrist to steer through gates; a middle tap re-centres, a swipe swaps the way |

The Cardputer's keys stand in for the band: `;` `,` `.` `/` swipe, space taps the index finger, `m`
the middle, `[` `]` turn the dial, esc goes back. The games are their own crate
(`../bandit-games`), tested and drawn on a computer (`cargo run --example preview -- DIR`). Best
scores last until the dongle restarts.

## Hosts: up to five at once

| Type | Gets | Notes |
|---|---|---|
| **Phone** (iPhone, Android) | Media keys, Apple's microphone key, a headset's phone-mute button | No keyboard, on purpose: while one is connected, iOS hides its on-screen keyboard |
| **Mac** | Keyboard and mouse too: slides, Teams' ⌘⇧M, write mode, the Copilot app | |
| **Windows**, **Linux** | The same, with Ctrl wherever a Mac gets ⌘ (Teams' Ctrl+Shift+M, the Copilot app's Ctrl shortcuts) | Apple's microphone key may do nothing there |
| **TV** (Google/Android TV, Fire TV, most smart TVs that take a Bluetooth keyboard) | Swipes = arrow keys, index double tap = OK (Enter), middle double tap = Back (Escape), pinch-turn = volume, middle hold = voice | Modes don't apply |

All of them see the **band's** battery as Bandit's (the Battery Service, read every 2
minutes while the band is connected; the last reading is kept over a reboot, 0% before the first).

Each host reads its own report map when it pairs and caches it: phones one without a keyboard (media keys,
and a mouse since 0.16), everything else the keyboard and mouse one. So a Mac, PC or TV can be relabelled later (the app: touch and hold
the host; or `kind <h> windows`), but a phone ↔ anything else needs pairing again. New devices pair
as phones. To pair anything else, plug the dongle into it (a Mac pairing window is open for 2
minutes after power-up), or open a window: the app's "Pair a computer or TV", the Cardputer's `A`
(or holding G0 2 s: a Mac), or `make cmd C='pair windows'` (`phone|mac|windows|linux|tv`). Then
connect **Bandit** in its Bluetooth settings within 2 minutes. A device that just paired becomes the active host. Pairing is closed otherwise: an unknown device that
pairs outside a window is disconnected and its pairing deleted. (Pairings from before v0.6 were
adopted as phones.)

The first host to connect becomes active; the dongle remembers your last choice. Switch from any
profile with one pinch (v0.26, the built-in set's `everywhere`): pinch, hold and flick the wrist
right for the next host, left for the previous; flick again before letting go to go further. Or
the letter menu (below): `p` for the previous host, `l` (or `1`) for the next; or tap the host in
the app. Hosts come in the order they were first paired, whichever connected first today, and the
band buzzes the host's number: one short buzz for the first, two for the second, and so on (a long
one: no host to switch to). Each host comes back in its own last profile. When the active host
leaves, gestures move to another one and come back when it returns.

**Two TVs.** Each TV remembers its own profile: the app's New profile menu has Samsung TV (Tizen:
Esc is Back, F5 Home, F9 and F10 the volume) and TCL TV (Google TV: Esc is Back, Alt+Esc Home,
the media volume keys); switch each TV to its own once. A Roku TCL takes no Bluetooth keyboard.

## USB: a keyboard and mouse with no pairing (v0.26)

`usb device` (CONTROL.md) makes the USB-C port a USB device called **Bandit**: a keyboard, mouse
and media keys (the computer report map, the same reports as over Bluetooth) and a serial console
(the same commands and logs). Plug it into anyone's computer, or a TV's USB port, and it's one more
host, handle 256, with nothing to pair, which gets the gestures at once. It's a host only while a
computer is using the port: unplugged, on a charger or with the computer asleep it's off the host
list and out of `host:next`'s ring. The computer the dongle starts on (one it lives on, like kiwi:
power and the console) isn't a host either, until the cable is plugged in again. It's a computer
(⌘ shortcuts) until told otherwise (`kind 256 windows`), and remembered like a paired one.

The port is one or the other: the device replaces the chip's USB-serial, and espflash needs that.
`usb serial` gives it back, `usb download` puts the chip in the ROM's download mode, and updates
work over the device's console as over any port (`make ota-test REMOTE_PORT=<its port>`: on kiwi,
/dev/serial/by-id/usb-Bandit_Bandit_<chip MAC>-if00; opening it doesn't reset the chip). A new
`usb device` runs on trial: with no line on its console within 2 minutes it gives the port back
and restarts, so a device a computer can't talk to never locks the console out. It uses Espressif's
USB vendor ID with TinyUSB's product ID for a console and a HID (303a:4005), so an ESP32 udev rule
covers it. The C side is components/bandit_usb (esp_tinyusb 1.7.6, fetched by the IDF component
manager on the first build).

## Connecting fast (v0.10.1)

Plugged in with the band on, the band is live about **2.9 s** after power reaches the dongle; a
band that turns on (or comes back in range) is caught by its first advertisement and is live about
2 s later. What it takes, measured with `make connect-bench`:

| Step | Time |
| --- | --- |
| Dongle boot to its first scan | ~0.75 s (the self-test now runs 30 s later, in the background) |
| Link, encryption, L2CAP channel | ~0.25 s |
| Session handshake | ~1.8 s: the band's own key exchange and signature are ~1.45 s of it, the dongle's ~0.3 s |

- The dongle **scans continuously** while it has no band (it's on USB power), and matches the
  band's saved address as well as its name and service.
- The link starts **fast** (7.5–15 ms, no skipped events) for the handshake's round trips and moves
  to the low-power one once the band is live.
- The band's L2CAP PSM is saved after the first connect, so there's no GATT lookup (read again if
  it stops working). The CPU runs at 240 MHz and the P-256 code is built for speed.
- Host advertising pauses for the quarter second the band's link takes: a computer connecting at
  the same moment made it fail (0x3e) for seconds. With no computer connected it advertises every
  20–30 ms for 30 s, then every 100–150 ms.
- After a session that worked, it goes straight back to scanning; a band that keeps failing is
  retried after 0.5, 2, then 5 s.

Each connect logs `CONNECTED: … ms from seeing the band (link, encryption, L2CAP, handshake; band-core
… ms of it)`. `make connect-bench [ROUNDS=5]` releases and reclaims the band that many times;
`MODE=reboot` restarts the dongle each round instead (like plugging it in) and also times the first
computer.

## Battery (v0.10)

The band is worn all day, so the dongle keeps it as quiet as it can:

- **Wrist motion** (gyro and orientation, ~70 messages a second) streams only while a pinch hold
  uses it: the volume dial, Copilot's answer options, write mode's pointer. The rest of the time
  only gestures come through.
- **Handwriting** (the band's `hw_` model) runs only in write mode on a computer, or while the letter
  menu waits for a letter, and **sleeps after 90 s** with nothing written (one buzz). Any write-mode
  gesture wakes it (two buzzes). Turning it off also puts back the two standby settings turning it
  on disables, so the band can save power again.
- **The link** lets the band skip up to 4 connection events (15 ms each: the band keeps 15 ms) while
  it has nothing to send; it still sends a gesture at the next one. The band takes that back now and
  then (around handwriting turning on or off), which cost it 1–2.5 mA idle until the next
  reconnect: the dongle checks every 30 s and asks again. Battery reads every 2 minutes, a
  quiet-link check every 5 s.
- Nothing else is asked for: no raw EMG, no orientation without motion.

**Measuring it:** `make power PHASES='wait:180 auto:15 motion:15 writing:15'` (dongle on USB, band
worn) waits until the band is off its charger, runs each state for that many minutes and writes
`target/power/<time>/summary.txt`: the band's own current draw (mA, from its battery reply, read
every 15 s while measuring) and voltage, its battery %/hour (1 % steps, so slow), and its radio
traffic (SDUs and bytes a second, gyro samples a second). `power
motion|writing on|auto` forces a state by hand; the dongle also logs the band's whole battery
reply (`band-core: battery reply: …`).

**What the band draws (0.24.4, measured on the desk, off its charger, `power sample 15`):**

| State | mA |
| --- | --- |
| Active, idle, link skipping up to 4 events (as bandit runs it) | 8.0 |
| The same, asked to skip up to 19 (the band takes it, then puts back 15 ms and 4 within a second) | 8.0 |
| `ConfigReq` field 13 = 1 (one of the two settings handwriting turns off) | 8.0 |
| Standby (`deviceState` 1 or 3: the wake model, `ia_od_…`) | **6.0** |
| Active again after standby: the band asks for no skipped events after every update of ours, until a reconnect | 9.5–10 |
| Wrist motion streaming | ~15 |

Worn and in use it draws about 1–2 mA more (kiwi's logs: 9–10 mA), so a charge (~140 mAh) lasts 14–15 h.
In standby the band streams nothing bandit uses (`host requested standby mode` in its own log), so
`power nap` is off until a gesture is found that brings it back. The skipped events are the band's
own choice: its link layer (`mconn`) has an RX throughput mode, fast (none skipped) or slow (4),
and goes slow about 28 s after a connection. Waking from standby claims a "throughput lease" that
nothing releases, so it stays fast (and asks for none skipped after every update of ours) until it
reconnects.

## Profiles (v0.11)

What every gesture does is a **profile**, and the profiles live in one JSON file: the format,
every gesture and every action are in [PROFILES.md](../bandit-profiles/PROFILES.md). The **Bandit**
app edits, imports, exports and sends it. Without a file of yours the dongle uses the built-in
set ([default.json](../bandit-profiles/profiles/default.json)): `media`, `slides`, `write`, `copilot`
and `tv`, which do what the modes below always did.

- **Each host has its own profile.** The phone starts in media, a computer in media, a TV in tv.
  Each host remembers what you last chose: the Mac in write, the TV in tv, and switching between
  them brings each back. Computers start in the mode earlier firmware had for all of them.
- **More gestures:** single and triple taps of either finger (`index.tap`, `middle.tripleTap`…)
  are bindable as well as doubles. A single tap waits 0.4 s for a second one only when the
  profile binds the double too, so double taps alone have no delay.
- **Any action on any gesture:** media keys, any key chord (`key:cmd+shift+m`), push-to-talk
  (`hold:alt+space` on `middle.hold`), typed text, clicks and scrolling, switching profile or host,
  and the letter menu. Each can be different per kind of host.
- **Battery:** wrist motion streams during a pinch hold only in a profile that uses it (the dial or
  the pointer), and handwriting only in a `typing` profile.
- **Handwriting on demand (v0.12):** the `write` action (on `index.tripleTap`, say) turns
  handwriting on with two buzzes; each typed letter restarts a 10 s timer, and one buzz says it
  went off.
- **Profiles that follow the app in front (v0.12):** with
  [bandit-mac](https://github.com/Shlok-Bhakta/homebrew-bandit) on a Mac (`brew install
  shlok-bhakta/bandit/bandit-mac`), a profile's `apps` (bundle ids) switch that Mac to it while one of
  them is in front, and any other app switches it back.
- **Every gesture, flicks and buzz patterns (v0.15):** profiles can bind `flick.up/down/left/right`
  (pinch, hold, flick the wrist: repeatable within one pinch, so `apps:next` on a flick walks the
  ⌘Tab switcher) and any raw band event (`band.thumb.swipeIn`, `band.index.click`, …). Every buzz
  is a pattern: the set's `buzzes` define them, `feedback` says which one each moment plays (an
  alert, a ringing call, a host switch …), a binding may have its own, and `buzz:<name>` plays one.
  `lab on` logs everything the band says, for the app's Gesture lab ([PROFILES.md](../bandit-profiles/PROFILES.md)).
- **Phone calls on an iPhone (v0.14):** the dongle reads the iPhone's notifications (Apple's ANCS,
  the way a watch does), so a ringing call buzzes the band (two long pulses every 3 s) and
  `call:answer` / `call:end` answer, decline or hang up. iOS asks once to share notifications.
- **Memory (v0.15.1):** it no longer runs out while the band streams wrist motion (a pinch, the
  gesture lab): one record of motion was hundreds of events in one 22–45 KB allocation, and every
  buffer from the band is now bounded (a band that floods the dongle is reconnected instead).
  Lowest free heap 63 → 137 KB, largest free block 31 → 90 KB; the log's `memory:` lines show
  where it goes (pools, each task's unused stack), and `make capture-cmd C='...'` sends a command
  through a running capture without resetting the dongle.
- **The air mouse as a mode (v0.16.2):** the pointer and flicks read the wrist's roll from the
  band's orientation instead of assuming palm down, so a turn left or right moves sideways however
  the palm faces (it went diagonal holding a phone). Switching to a `pointer` profile starts the
  gyro right away, and it stops 10 s after the last pinch (was 30), for the band's battery: a
  pointer profile you switch into and out of is the air mouse's mode.
- **No crash when a band session ends (v0.16.3):** the dongle no longer closes the band's L2CAP
  channel itself, only drops the link. When the band closed its end at the same moment, NimBLE
  freed the channel twice and the dongle crashed (LoadProhibited in `ble_hs_conn_delete_chan`),
  rebooted and did it again on the next session, every few seconds.
- **Straight air mouse and flicks (v0.16.4):** the pointer and flicks read the forearm's turn
  (left/right) and tilt (up/down) directly. They went through handwriting's frame, 37.7° off
  those axes: a turn left or right moved the pointer diagonally, and a clean swing never counted
  as a flick (it has to be 1.8× more one way than the other).
- **A volume dial that keeps up (v0.16.5):** a gap in the band's motion stream no longer drops the
  pinch (band-core's dial let go ~170 ms into most holds and stayed dead until the next pinch);
  6° a step (was 9°), steps up to ~16 a second, and a fast turn keeps its steps. Motion stays on
  45 s after a pinch in a profile with the dial or flicks (10 s in a pointer profile), so a turn
  doesn't wait ~0.8 s for it to start.
- **Smooth scrolling (v0.24.6):** `mouse:scrollUp/Down:<n>` (now 1–100) glides like a flicked
  trackpad instead of one wheel report: its first step at once, the rest decaying over ~0.25 s
  (`src/scroll.rs`). A swipe the same way while it glides adds on, so two or three swipes go a long
  way; one the other way turns it round, and a pinch stops it. The dial bound to a scroll is a
  free-spinning wheel instead of 6° steps: n steps per 6° turned slowly, up to 8× more per degree
  the faster it turns, and a turn let go faster than 120°/s glides on. Page Up/Down went to the
  focused text box in apps like Copilot; the wheel scrolls what the pointer is over. An iPhone takes
  it with AssistiveTouch on. `scroll …` on the serial port tunes it (CONTROL.md).
- **Room for twice the profiles (v0.24.7):** the set is stored LZ4-compressed (`src/profiles.rs`:
  "Work apps", 4915 bytes, packs to 1875), so a set may be 12 KB (was 6 KB, held there by NVS's
  24 KB, which also keeps the owner key and the pairings, and a save writes the new copy before the
  old one goes). Uploads, `profiles show` and the hash are still the JSON text; a set stored by older
  firmware still reads. Firmware older than 0.24.7 can't read a packed set (it runs the built-in one
  until the set is sent again). lz4_flex is vendored without its hash table's `#[repr(align(64))]`,
  which `make build`'s stack check refused (the update crash's flaw, below).
- **Modes (v0.17.0):** profiles stack like modes. `profile:back` returns to the profile this one
  was entered from (home if none; at home it buzzes home again), `profile:home` goes straight
  home (the host's start profile), and `profile:app` goes up into the profile of the computer's
  app in front, the same one the app's own switch picks. Up to two levels are remembered. A set's
  `everywhere` bindings work in every profile (they win over its own): big gestures, flicks, for
  getting around, the fingers for the profile itself. `call:toggle` answers a ringing call or
  hangs up the one in progress, and `mouse:point` on `middle.hold` is the air mouse only while
  held (an index tap in the next 3 s clicks).
- **Siri on an iPhone (v0.16.1):** `media:voice` on `middle.hold` keeps Apple's voice key down on
  a phone while the finger is (at least 0.8 s), the way the side button starts Siri; 0.16.0 and
  earlier pressed it for 15 ms, which iOS ignored outside CarPlay. Computers still get a tap
  (dictation on a Mac).
- **A mouse for the iPhone (v0.16.0):** the phone's report map has the mouse now (still no
  keyboard, so the on-screen keyboard stays), with eight buttons instead of three. With
  AssistiveTouch on (Settings › Accessibility › Touch), a `pointer` profile's pinch-and-move points
  on the iPhone, `mouse:click` taps, and `mouse:button4`…`button8` do whatever AssistiveTouch's
  Devices screen gives them: Home, App Switcher, Control Center, Screenshot, a Shortcut... The
  phone's link is asked for 15 ms like a computer's. **A phone paired before 0.16 keeps its old
  map:** forget Bandit on it and pair again.
- **Memory (v0.23.8, experimental):** 36 KB more heap with the band live (137 → 174 KB free,
  largest block 119 → 139 KB): the update writer runs only while updating, swipes decode on a task
  of their own (the main task 28 → 20 KB), most of the log ring sits in RTC memory, profiles'
  bindings are one sorted allocation each (12 → 7 KB), and the unused flash vendors' drivers are
  out of IRAM. App commands run on FreeRTOS tasks: a std thread kept ~170 B after it ended, ~5 KB an
  hour on a charger. **Serial updates corrupted memory in most later layouts** (0.23.4, 0.23.9–0.23.21:
  a free() of a pointer outside the heap, or a double exception, in the serial thread): fixed in
  v0.24.5, below.
- **The update crash (v0.24.5):** std's `sync_channel` keeps 64-byte-aligned counters, and
  where it was inlined (into `Updater::submit`, which every update line goes through, in most
  builds since 0.23.4) LLVM's Xtensa backend realigned the stack after `entry` with a plain `add`,
  not `movsp`. An interrupt in those few instructions spilled `serial_update`'s registers where its
  return didn't look for them, so it went on with a wrong stack pointer: a stale pointer freed, or
  a return to address 0. It crashed 6 self-updates in 7, over USB and the UART, with the band
  paused, the update's waits blocking, or the serial thread pinned to one core. The update writer
  and the profiles worker now use a plain mutex-and-condvar queue (`src/queue.rs`), and `make
  build` refuses a build with any such realignment (`tools/check_stack.py`). Profile uploads from
  the app (`profiles::enqueue`) had the same flaw.
- **Speed and links before RAM (v0.15.3):** 0.15.2's Bluetooth buffer cuts ran out in real use
  (volume swipes with wrist motion on: the band's credits couldn't be sent and the session
  dropped), so msys is 48+24 and ACL 24 again, and FreeRTOS, the heap and the Bluetooth controller
  are back in IRAM. The flash speed, compact crypto, stack and log-ring changes stay.
- **Memory and speed (v0.15.2):** free heap 159 → 239 KB, largest free block 92 → 209 KB, lowest
  free (self-test, a profile upload, `logs`, `profiles show`) 139 → 200 KB. Code the chip kept in
  RAM (FreeRTOS, the heap, the flash driver, the Bluetooth controller: 92 → 46 KB) runs from
  flash, Bluetooth's buffers live in the small RAM regions the heap otherwise only falls back to,
  and the log streams straight out of its ring. Flash is read 4x faster (QIO at 80 MHz: `make
  flash` used to leave it at 40), and the hashes and AES are built compact: a motion packet takes
  2 ms of the dongle, not 8 (`bench`), and the self-test 0.9 s, not 2.

## The letter menu (v0.8; letters from the profile set since v0.11)

**Pinch, hold until the band calls it a hold, then let go without turning** (within 3 s): that's
`index.hold`, bound to `menu` in the built-in profiles. Two buzzes: write **one letter** on any
surface within about 6 s. The built-in letters:

| Letter | Does | Buzz |
|---|---|---|
| `p` | Previous host | Once: phone, twice: computer |
| `l` (or `1`, `i`) | Next host | Once: phone, twice: computer |
| `m` | Media profile | Once |
| `s` | Slides profile | Twice |
| `w` | Write profile | Three times |
| `c` | Copilot profile | Four times |
| `t` | TV profile | Once |
| anything else, or nothing | Nothing changes | One long |

A file's `menu` maps any letter or digit to any action. A profile switch buzzes that profile's
`buzz` count, so you can tell where you landed without looking.

With two hosts, `p` and `l` both switch to the other one. Taps and pinches while the menu is open
are ignored (writing makes them). The band's handwriting is on only while the menu waits (in write
mode it's on anyway). If handwriting can't start, the pinch hold just switches to the next host.
Pinch, hold and **turn** is still volume (Copilot: answer options; write mode: the pointer).
Leaving write mode turns the band's handwriting off.

## Gestures: the built-in profiles

| Gesture | Phone | Computer: media | Computer: slides | Computer: write |
|---|---|---|---|---|
| Index **double** tap | Play / Pause | Play / Pause | Next slide (→) | Click |
| Thumb swipe right / left | Next / previous track | Next / previous track | Next / previous slide | Space / Backspace |
| Pinch, hold, **turn wrist** | Volume (9° per step) | Volume | Volume | Moves the pointer |
| Pinch, hold, let go (no turn) | Letter menu | Letter menu | Letter menu | Letter menu |
| Middle **hold** | Voice (Siri) | Voice (dictation) | Voice (dictation) | Voice (dictation) |
| Middle **double** tap | Phone mute (headset button) | Teams mute (⌘⇧M) | Teams mute (⌘⇧M) | Enter |
| Write with a finger | | | | Typed (lowercase; o/0 as "o") |
| Thumb swipe up / down | Nothing: scrolling a phone triggers them | Nothing | Nothing | Scroll |

### The copilot profile (v0.7, the GitHub Copilot app)

Shortcuts are the app's defaults, read out of GitHub Copilot app 1.3.0 (its command catalog).

| Gesture | Does | Key |
|---|---|---|
| Middle **hold** | Dictate into the prompt while held (push-to-talk; a buzz: speak) | ⌥Space held (set the app's dictation shortcut to it) |
| Middle **double** tap | Voice control: say a button on screen, a command, or an answer to the agent's question; tap again to stop listening | ⌃⇧Space (Settings › Experimental › Voice control) |
| Index **double** tap | Send the prompt / confirm the highlighted answer | Enter |
| Thumb swipe right / left | Next / previous session | ⌘⇧] / ⌘⇧[ |
| Thumb swipe up | Go to the agent's question | ⌘' |
| Thumb swipe down | Next unread session (the next agent that needs you) | ⌘U |
| Pinch, hold, turn | Move through the answer options | ↓ / ↑ |
| Pinch, hold, let go | Letter menu (`p`/`l` host, `m`/`s`/`w`/`c` mode) | |

### The write profile (v0.9.1: typing and an air mouse)

| Gesture | Does |
|---|---|
| Write with a finger | Typed (lowercase; o/0 as "o") |
| Pinch, **hold**, move the wrist | Moves the pointer (only while held: let go to stop) |
| Pinch, hold, let go without moving | Letter menu, as always |
| Index **double** tap | Click |
| Middle **double** tap | Enter |
| Thumb swipe up / down | Scroll |
| Thumb swipe right / left | Space / Backspace |
| Middle **hold** | Voice (dictation) |

The pointer reads the gyro the way band-core's drawing does, mirrored up/down on a left wrist
(v0.12.3), with its resting offset learned while you aren't pinching. Since v0.12.3 the gyro stays
on for 30 s after a pinch in a pointer profile, so the next pinch moves at once, and the dongle
asks each computer for a 15 ms link with no skipped events (macOS's own choice let it skip up to
22, a third of a second); the log's `links to hosts` line shows what each computer gave. The app's Air mouse section (shown in
write mode) sets speed, flips either axis (a left wrist may need it) and turns typing off.
**Unverified:** whether the band keeps sending wrist motion while it reads handwriting; if the
pointer stops with typing on, turn typing off.

Voice control covers the rest, PR review included ("go to review changes", "open pull request
review", "approve"...). Other defaults worth knowing: ⌘K command palette, ⌘\ review changes, ⌘⇧\
PR overview, ⌘⇧↩ open PR review, ⌘1–9 session by number, ⌘N new session.

Slides mode works in PowerPoint, Keynote and Google Slides (arrow keys). Write mode turns the band's
handwriting on only while a computer in write mode is the active host (it costs band battery); two
buzzes when it starts. Switch in the app, from the letter menu, or with `make cmd C='profile write'`. Teams' ⌘⇧M works
while Teams is the front window.

## Updates without a cable

The flash holds two app slots (`partitions.csv`). The app's **Dongle** screen checks
`https://<release host>/dongle/latest.json` (published by `make release`; the host is the app's
`DONGLE_RELEASES_HOST` build setting) and streams the
package over Bluetooth ([CONTROL.md](CONTROL.md)). The dongle:

1. checks the package's **ECDSA P-256 signature** before writing anything (the key is on the machine
   that signs, in `~/.config/bandit/dongle-signing.key`; `dongle-pack keygen` made it, and
   only its public half is in `src/ota.rs`),
2. writes the spare slot, checks the image's SHA-256 and ESP-IDF's image check, switches slots,
3. boots the new image **on probation**: it confirms itself after 2 minutes of running; a crash or reboot
   before then makes the bootloader go back to the old slot.

With `RELEASE_HOST = kiwi` in config.mk, `make release` builds here, signs there (the key never
leaves it) and publishes to `~/Services/bandit-releases/dist`, which any HTTPS server there can
serve as `/dongle/`. Without it, this machine signs into `../dist`, and `make serve` serves that
from a Mac over Tailscale.

Fallback without Bluetooth: each release also has a self-contained **Chrome flasher** page (Web
Serial, esptool-js inlined, works offline). The app shares it (AirDrop it to the laptop); open it in
desktop Chrome or Edge with the dongle plugged in over USB. It writes the bootloader, partition
table, a blank otadata and the app, and leaves NVS (owner key, pairings) alone. The ROM bootloader
it talks to can't be broken by bad firmware (if the port doesn't show up: hold BOOT while plugging in).

## After a band firmware update: pair again

A band firmware update clears the band's Bluetooth pairings, so the dongle's saved keys stop working
("encryption timed out"). After two of those in a row the dongle forgets its pairing by itself
(or send `UNPAIR`). Then:

1. Disconnect the band from the phone app (the band talks to one device at a time).
2. Put the band in pairing mode. The dongle pairs within seconds and connects with the same owner
   key (the update keeps ownership; there's nothing to re-provision).
3. Updated firmware negotiates encryption scheme 26, whose rules are guessed: the dongle tries
   guess 0 (the one verified by air-gestures) and moves on by itself if a guess authenticates nothing,
   keeping the one that works.

A phone paired with v5 keeps working with v0.6 (same phone layout). If a host acts up after an
update, forget **Bandit** on it and pair again (in a pairing window).

## Verified

- v4 (2026-11-11, old band firmware): handshake, owner trust, reconnects, media keys, heap stable over
  10 forced reconnects. See git history for the details.
- v5 (2026-11-12): pairs with the updated band (firmware 1054928927) found by scan (it advertises
  FD5F from a new address in pairing mode), scheme 26 guess 0 authenticates, owner trust accepted,
  battery and hand read, and it reconnects by itself after a reboot. **Not yet verified:** the voice
  key (dictation / Siri) and the phone-mute button.
- v0.6 (2026-11-12): the two-slot layout flashed over USB keeps the owner key and pairings; the
  band comes back as owner. A signed package pushed through the update path (`make ota-test`, the
  app's protocol over serial) was signature-checked, written to `ota_1`, SHA-checked, booted on
  probation, reconnected to the band and confirmed itself after 60 s; a package with a flipped
  signature bit was refused before any flash write (`make ota-tamper-test`); a corrupted image
  failed the SHA check and the slot didn't change. **Not yet verified:** the Bluetooth transport
  from the app, a second host (laptop), per-host report maps, the pinch-hold switch, slides keys.

- v0.18.0 (2026-11-16): on a Cardputer ADV, with the XIAO's NVS and address (above): band live 6.7 s
  after boot, iPhone and Mac reconnected without pairing, the same owner fingerprint and profile
  set, self-test passed. Heap while streaming: 149 KB free, 132 KB lowest, 129 KB largest block
  (the XIAO on 0.17: 161, 145, 147). The same image on the XIAO runs headless and the band is live.
  **Not yet verified:** what the screen looks like, the keys, the LED (no one had looked yet).

## Build, flash, serial

```sh
cd firmware/bandit
make setup                # once: espup, espflash, ldproxy (or point config.mk at your toolchain)
make help                 # all targets
make serve                # once: serve releases from this Mac to your tailnet (not with a RELEASE_HOST)
make flash                # build + flash over USB (first build ~45 min: ESP-IDF + Rust std)
make release NOTES='...'  # build, sign, publish for the app's update button
make status               # status JSON over serial;  make log SECS=60 for the log
make profiles-get          # the dongle's profile set into target/profiles.json (FILE=… for another)
make profiles-put          # that file onto the dongle; the phone app then: Get the dongle's set
make cmd C='key playpause'
make ota-test             # push the published package over serial through the real update path
```

### The dongle on another machine

The firmware builds on this Mac (or another machine, below), and the dongle can be plugged into
any Linux box you can ssh to. With `REMOTE = kiwi` in config.mk (or `make … REMOTE=kiwi`), `make
flash` copies the images there and flashes with espflash, and `log`, `status`, `cmd`,
`profiles-get`/`-put`, `connect-bench` and the OTA tests run there too (`power` doesn't: it
keeps its results here). Once:

```sh
make remote-setup                        # espflash (the same version as here) and the tools, in ~/bandit
ssh -t kiwi sudo sh bandit/setup-access.sh   # lets you open the port; ModemManager leaves it alone
```

`make release` doesn't need the dongle at all: the phone app installs it over the air.

### The back header's serial port (v0.24.2)

A 3.3 V USB-serial adapter (a CP2102) on the 14-pin EXT header gets the same log lines as the
USB port and takes the same commands, so the USB-C port can be busy, unplugged or wedged.
Three wires: the adapter's **GND** to GND, its **TXD** to **G13** (the dongle's receive), its
**RXD** to **G15** (the dongle's send); its 3V3 and 5V pins stay empty. 921600 baud, 8N1 (the
tools use it; the USB port ignores the rate). Only the firmware's own log lines come out there,
not the bootloader's or ESP-IDF's C logs. Point any tool at it with `REMOTE_PORT`:

```sh
make profiles-get REMOTE_PORT=/dev/serial/by-id/usb-Silicon_Labs_CP2102_USB_to_UART_Bridge_Controller_0001-if00-port0
```

An update over it takes about 40 s (`make ota-test REMOTE_PORT=…`). A full reflash (`make
flash`) still needs the USB-C port.

### Building on another machine

The build is mostly disk-bound (ESP-IDF is thousands of small files), so it can run on a Linux box
with a fast internal disk. With `BUILD_HOST = crabcake` in config.mk, `make build` sends git's
files (committed or not) to `~/bandit-build/repo` there, builds, and brings the ELF and bootloader
back, so `flash`, `release` and addr2line work as before. Once, on that machine (no sudo needed):

```sh
curl -LsSf https://astral.sh/uv/install.sh | sh && uv python install 3.12   # a python3 with venv
mkdir -p ~/bandit-build/bin && ln -s "$(uv python find 3.12)" ~/bandit-build/bin/python3 && ln -s python3 ~/bandit-build/bin/python
cargo install espup ldproxy --locked
espup install --toolchain-version 1.97.0.0 --targets esp32s3 --export-file ~/bandit-build/export-esp.sh
```

Serial commands (type a line, then Enter):

| Command | Effect |
|---|---|
| `OWNER <base64>` | Store the owner key, the `owner_key` field of air-gestures-band.json (NVS, never compiled in) |
| `FORGET` | Delete the stored owner key (and the scheme-26 guess) |
| `PAUSE` / `RESUME` | Release or reclaim the band (same as G0, the BOOT button) |
| `UNPAIR` | Forget the Bluetooth pairing with the band (put the band in pairing mode to pair again) |
| `IDENTITY` | Show the address the dongle answers as. `IDENTITY <aa:bb:cc:dd:ee:ff>` answers as that base MAC from the next boot (taking another dongle's place, above); `IDENTITY clear`, the chip's own again |
| anything else | An app control command ([CONTROL.md](CONTROL.md)): `status`, `target next`, `profile slides`, `pair computer`, `key teamsmute`, ... |

## Security notes

- The band's Bluetooth address is learned when it first connects (and saved in NVS), not compiled in.
- The owner key sits in NVS **unencrypted** in this dev build, so anyone holding the dongle could read it. Before carrying it around, enable flash encryption plus NVS encryption.
- Hosts pair with "Just Works" (no passkey), but only inside a pairing window (or while no host is known).
- Updates must carry this dongle's signature; the private key never leaves the build Mac.
- The bond with the band and the owner key survive reflashing. They're erased only by `FORGET` or `espflash erase-flash`.
- `IDENTITY` is serial only (the dongle in hand), never the control service: a phone can't make the dongle answer as something else.
