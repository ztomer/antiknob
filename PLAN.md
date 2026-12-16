# Antiknob Plan (forward-looking)

Shipped work lives in git history and in the release notes on each tag; this
file carries only what is still open. Phases 0, 0b, 1 and 1b are closed, and so
are the finished halves of phase 2: how each got there, with its measurements
and commits, is `git show bb5e4ba:PLAN.md` (and `git show 061e1b0:PLAN.md`
before that). The protocol itself is in [VENDOR_UI_MAP.md](VENDOR_UI_MAP.md),
which is measurement rather than plan and does not get pruned.

Reference docs (not plans, not pruned): `VENDOR_UI_MAP.md` (protocol
measurements), `REFERENCES.md` (where facts come from), `FIRMWARE_REVIEW.md`
(2026-09-11 wire audit, all eight findings resolved the same day; its one
residual question is item H.4), `BATTERY_RESEARCH.md` (research; its open
questions are item D.4), `FINDINGS.md` (historical feasibility study, marked
as such at its top).

## Context

* Hardware: Anticater VK01 knob, VID `0x514C` (LQKJ), PID `0x8850`,
  vendor usage page `0xFF00`, report `0x03`.
  2.4GHz receivers (`0x25A7:0xFA11`) and Bluetooth are detected too (see
  `SUPPORTED_DEVICES`). Device writes need the USB-C wired link; `antiknob
  raw` refuses over the receiver.
* Zero-sudo IOHIDManager access. MIT OR Apache-2.0, native arm64, macOS 26+.
* **The knob is five gestures at keys 2-6** -- CCW, press, CW, hold+twist
  left, hold+twist right -- and this device has at most ONE button, at key 1.
  Measured with `antiknob probe-gestures --map`; see `key_id_for_knob`.
* **Slot chords are `ctrl-alt-shift-F16..F20`**, written by `bind-slots` as
  `0xFD` chains (one entry per modifier, then the keycode). Flashed on all
  three device layers and working on hardware since 2026-09-08.
* Architecture: the GUI and CLI stay TCC-free (device flashing, presets, LED,
  YAML). The daemon alone needs Accessibility / Input Monitoring for host-side
  translation. `host.json` is the contract between them, and `set_config`
  keeps five rotated backups (`host.json.1..5`).
* **The backlight follows the ACTIVE HOST LAYER**, done by the daemon
  (`host::led_sync`), not offered by the firmware, which stores one mode per
  DEVICE layer. A layer with no mode leaves the light alone.
* **An `FA` read-back proves the device STORED bytes, never that it ACTS on
  them**, and an instrument that cannot fail is worse than none. Before
  believing a negative result, make the instrument produce a positive one
  (type a key, write a mode you can see). Anything a command PRINTS about
  what it did must be derived from what it did.
* All hidapi work re-enumerates the bus before every job, and all hidapi
  calls are marshalled onto one thread by `device::with_hid` /
  `device::with_device`; nothing outside `src/device/` may reach `hidapi`
  (`tests/source_rules.rs`).
* Every command is declared once in `src/api/registry.rs`; the CLI's clap
  tree and the MCP tool list are both generated from it.
* The Swift app is an SPM package (`ui/Package.swift`): `AntiknobUI` holds
  views, models and store, with `Core/` the half with no view declarations
  and its own coverage floor; `Antiknob` holds only `@main`. Settings app is
  four tabs: General, Layers, Hardware, Services.
* Coverage floors live in `.gatesrc` (`GOH_COV_FLOOR_RUST`), `ui/.gatesrc`
  (`GOH_SWIFT_COV_MIN`) and `ui/coverage-floors.json` (`AntiknobUI/Core`).
  They are ratchets set just under the measured figure; this file does not
  restate the numbers. `ConfigStore(inMemory:)` is the store's test seam --
  the plain `init()` loads and WRITES the user's real `host.json`, and a test
  that used it once destroyed a working configuration.

## Rulings

* **The virtual layer rides whichever device layer is bound to slot
  chords.** Media and Navigate stay hardware layers with their no-daemon
  property. No device-layer switching: the knob has no spare button and a
  calibrated 512-query sweep found nothing that reports or sets the active
  layer.
* Device writes (flash, LED) on the owner's knob need the owner's go-ahead
  in the session; approval is per session (granted 2026-09-07 for one).

## Phases

Size: S = under one session, M = one session, L = several.

### Phase 2 -- one wired hardware session -- size S, needs the knob on USB-C and a person

Goal: every question that only the device can answer, batched into one
sitting (owner item OW.78, "the knob session"). The software half is in the
tree; what is left needs hands on the knob or eyes on it, and every write in it
needs the owner's go-ahead in that session.

* **H.1 The GUI's knob-mode line.** The socket and MCP `get_knob_mode` report
  `host-translate` from the device's own records (VENDOR_UI_MAP, "2026-11-01
  wired session"); the settings app reads the same answer, and nobody has
  looked at it with the knob attached.
  Done when: a person has read `host-translate` there after `bind-slots`.
* **H.2 The five gestures, with no other app reacting.** Shift-less chords
  collided with Claude desktop's shortcut on the knob. **Ruling: keep shift**
  (the unshifted chord collides). Its Quick Entry also opened on the shifted
  chord, because each chord's modifiers leaked as an Option tap; the grab tap
  now holds them up to `MOD_HOLD_MS` and swallows them with the chord
  (`a_slot_chord_never_leaves_the_tap`). Changing the chord touches
  `SLOT_SPECS`, `host::gesture::SLOT_MODS` and their pinning tests together.
  Done when: the daemon logs FIRED for all five gestures on the real knob, and
  hold+twist CW and twist CW leave Quick Entry shut with Claude running.
* **H.3 Vendor encodings, proven on the device.** The records were read out of
  the vendor's app and never run (VENDOR_UI_MAP "STATIC READING OF
  ANTICATER.app", `tests/fixtures/vendor_static.json`).
  *Open, each needing one owner-approved wired write (owner item OW.78, the
  knob session; none is proven on the device yet):*
  (1) does the knob RUN the mouse record: `bind-seq` a `click`, then a
  scroll, to the press slot, press it, see the click / scroll;
  (2) X/Y at bytes 15/18: write byte 15 = `0a`, watch the pointer move;
  (3) does the knob RUN a touch-gesture record: `bind-seq swipe-left` on a
  slot (the `like` record is the same class, byte 9 differs);
  (4) per-key LED: `led 0 rgb keys=vendor`, read `03 FA B0` back and
  compare with what was sent;
  (5) which layout of the LED's 48 colour bytes the knob reads (VENDOR_UI_MAP
  (e) disagreement with the plain modes; whether zeros change modes 0-5).
  Done when: each of the five has its answer in VENDOR_UI_MAP, with the
  positive control that shows the instrument could have said no.
* **H.4 A mode stored on device layers 3-15: does it ever render?** Storage is
  measured (FIRMWARE_REVIEW #7), rendering is not. Nothing switches the knob
  past its three layers, so `SET_LED_LAYER_MAX` refuses those layers today.
  Done when: a person has watched for it as checklist step 3 says, and the cap
  stays or is lifted on what they saw.

### Phase 3 -- design and hardware we do not have -- parked

* **D.1 What the virtual layer should DO.** The mechanism and the
  frontmost-app driver work; nothing has been designed for it to mean.
  Blocked on an owner design decision; size M once decided.
  Done when: the owner has said what it should mean, and a host layer does it.
* **D.2 Bluetooth transport, unconfirmed in life.** `classify_device` is a
  pure function pinned by 7 tests; no Anticater has been paired over BT
  here, so the BT branch and its power text are unverified and no battery
  query is known. *Unblock:* pair the knob over BT and run `antiknob status
  --json`.
  Done when: that reply, taken over Bluetooth, is recorded and the BT branch
  matches it.
* **D.3 The 0x1189 CH57x family.** The gesture-to-key-id mapping is applied
  to every VID/PID in `SUPPORTED_DEVICES`, but no CH57x capture exists.
  *Unblock:* a CH57x device on the bench, or narrow `SUPPORTED_DEVICES` to
  what has been measured -- an owner call.
  Done when: a CH57x capture pins the mapping, or the family has left
  `SUPPORTED_DEVICES`.
* **D.4 Battery questions** (BATTERY_RESEARCH.md section 6): sleep current
  and delay per mode, whether wired mode powers down RF, whether the vendor
  `DelaySetting` persists and is worth exposing. Needs a USB power meter;
  only DelaySetting has a software deliverable.
  Done when: each question in section 6 has a measured answer beside it.

## The knob session, step by step

**Person-only checklist (knob on USB-C, daemon running):**

1. H.2: `for i in 2 3 4 5 6; do antiknob bind-seq --key $i ctrl-alt-f$((14+i)); done`,
   then perform CCW, press, CW, hold+twist L, hold+twist R; watch the daemon
   log for five FIRED lines and every other app for a reaction. Restore with
   `antiknob bind-slots`.
2. H.1: open Antiknob.app and check its knob-mode line reads host-translate.
3. H.4: `antiknob led 0 ripple` and watch; store a mode on layers 3-15 the
   way FIRMWARE_REVIEW #7 did (`led` takes 0-2), switch to them, and record
   whether anything renders.
