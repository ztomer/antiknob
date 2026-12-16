use crate::firmware::GESTURES_PER_KNOB;
use anyhow::{anyhow, Result};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KnobEvent {
    RotateCCW,
    Press,
    RotateCW,
    HoldTwistL,
    HoldTwistR,
}

impl KnobEvent {
    /// Every gesture, in slot order.
    pub const ALL: [KnobEvent; GESTURES_PER_KNOB] = [
        KnobEvent::RotateCCW,
        KnobEvent::Press,
        KnobEvent::RotateCW,
        KnobEvent::HoldTwistL,
        KnobEvent::HoldTwistR,
    ];

    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::RotateCCW => "ccw",
            Self::Press => "press",
            Self::RotateCW => "cw",
            Self::HoldTwistL => "hold_twist_l",
            Self::HoldTwistR => "hold_twist_r",
        }
    }
}

/// Slots one knob occupies. FIVE, not three.
///
/// Measured with `probe-gestures --map` on a VK01: distinct markers on keys
/// 1-6, all five gestures performed in a stated order, and the device named
/// them 2, 3, 4, 5, 6 for CCW, press, CW, hold-left, hold-right. Key 1 was
/// never driven.
///
/// The count lives in the firmware map; the gesture order that must match
/// it lives here.

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    Key {
        modifiers: u8,
        code: u8,
    },
    Media(u16),
    MouseClick {
        button: u8, // 1=left, 2=right, 4=middle
    },
    MouseWheel {
        delta: i8, // 1=up, -1=down
    },
    /// A touch gesture on the knob's surface: 1 swipe left, 2 right, 3 up,
    /// 4 down, 5 like. A device-only record: the vendor writes it as a mouse
    /// page record with byte 5 = 04 and the code at byte 9, and the host
    /// daemon has no equivalent to run.
    Touch {
        gesture: u8,
    },
}

impl Action {
    /// # Errors
    ///
    /// Fails when the string is not a known action name or chord.
    pub fn parse(s: &str) -> Result<Self> {
        let s = s.trim();

        // 1. Mouse Wheel
        if s.eq_ignore_ascii_case("wheelup") {
            return Ok(Action::MouseWheel { delta: 1 });
        }
        if s.eq_ignore_ascii_case("wheeldown") {
            return Ok(Action::MouseWheel { delta: -1 });
        }

        // 2. Mouse Clicks
        if s.eq_ignore_ascii_case("click") || s.eq_ignore_ascii_case("lclick") {
            return Ok(Action::MouseClick { button: 1 });
        }
        if s.eq_ignore_ascii_case("rclick") {
            return Ok(Action::MouseClick { button: 2 });
        }
        if s.eq_ignore_ascii_case("mclick") {
            return Ok(Action::MouseClick { button: 4 });
        }

        // 2b. Touch gestures (before keys: `swipe-left` has a `-`, which
        // the chord splitter below would read as a modifier).
        if let Some(gesture) = crate::vocabulary::touch_gesture(&s.to_ascii_lowercase()) {
            return Ok(Action::Touch { gesture });
        }

        // 3. Media Keys
        let media_code = crate::vocabulary::media_usage(&s.to_ascii_lowercase());
        if let Some(code) = media_code {
            return Ok(Action::Media(code));
        }

        // 4. Keyboard keys with modifiers (e.g., "cmd+c", "ctrl-alt-del", "a", "f5")
        let mut modifiers = 0u8;
        let parts: Vec<&str> = s.split(['+', '-']).collect();

        let Some((key_part, modifier_parts)) = parts.split_last() else {
            return Err(anyhow!("Empty action name"));
        };
        for part in modifier_parts {
            match crate::vocabulary::modifier_mask(&part.to_ascii_lowercase()) {
                Some(mask) => modifiers |= mask,
                None => return Err(anyhow!("Unknown modifier '{part}' in '{s}'")),
            }
        }

        let key_str = key_part.to_ascii_lowercase();
        let code =
            parse_keycode(&key_str).ok_or_else(|| anyhow!("Unknown key '{key_str}' in '{s}'"))?;

        Ok(Action::Key { modifiers, code })
    }

    /// The packet that flashes ONE action to one slot.
    ///
    /// Keyboard and media go out as `0xFD`, which is not an optimisation but
    /// the only correct encoding this repo has. The `0xFE` record built here
    /// for years had NO entry count at byte 6 and put its payload at bytes
    /// 10-12, where the firmware never looks:
    ///
    /// ```text
    /// firmware default (runs): 03 fa 07 01 | 01 01 01 | 00 00 0a
    /// what this wrote:         03 fa 02 01 | 01 00 00 | 00 00 00 | 01 05 6b
    ///                                             ^len=0    ^empty   ^payload, unread
    /// ```
    ///
    /// The device STORED that record and returned it verbatim, so every
    /// read-back "confirmed" the write -- while executing zero entries. It
    /// is the same instrument failure as the LED read-back one layer down:
    /// a reply that proves storage was read as proof of effect. The symptom
    /// on hardware was a knob that had lost its old bindings and emitted
    /// nothing at all, with a slot table that looked perfect.
    ///
    /// Measured 2026-09-08: `bind-seq` (this encoder) writes
    /// `03 fd 03 01 01 00 01 00 00 04` and the knob types `a`; `bind-slots`
    /// (the old one) wrote the record above and the knob did nothing.
    ///
    /// Mouse goes out as `0xFD` too, in the record the vendor's own builder
    /// writes for this knob (`Widget::SetMousePage` @0x1000477f0, read
    /// statically; `tests/fixtures/vendor_static.json`). It used to be the
    /// last kind left on `0xFE` -- a command the vendor binary never sends
    /// for a slot record at all: its only `0xFE` packet is the LED write.
    ///
    /// # Panics
    ///
    /// Never for an action `Action::parse` produced: each fits one slot
    /// record, which is the only way `build_packet` refuses a single step.
    #[must_use]
    pub fn to_packet(&self, key_id: u8, layer: u8) -> Vec<u8> {
        crate::fd::build_packet(
            key_id,
            layer,
            std::slice::from_ref(&crate::fd::Step::now(self.clone())),
        )
        .expect("every action `Action::parse` produces fits a single slot")
    }
}

/// # Errors
///
/// Fails when the index does not fit the device's key-ID space.
pub fn key_id_for_button(button_index: usize) -> Result<u8> {
    button_index
        .checked_add(1)
        .and_then(crate::firmware::slot_key)
        .ok_or_else(|| anyhow!("button index {button_index} is past the addressable slots"))
}

/// Slot key ID for one knob gesture.
///
/// Knob slots continue the 1-based key-ID space after the buttons, so the
/// base is `button_count + 1` -- NOT a constant. A knob occupies FIVE slots,
/// not three: CCW, press, CW, hold-twist-left, hold-twist-right.
///
/// Fallible on purpose: the arithmetic is `u8` and the inputs arrive from
/// a layout file or a JSON parameter, so an absurd count must refuse with
/// the numbers quoted back rather than wrap onto someone else's slot in
/// release or trap in debug. Both failure shapes have shipped here as
/// "a flash that changed nothing, reported as success".
///
/// Measured 2026-09-08 with `probe-gestures --map`, which puts a distinct
/// marker on keys 1-6, asks for all five gestures in a stated order, and
/// reports which key each one drove. On this VK01:
///
/// ```text
/// key 1  never driven          <- at most one button, and it is not a gesture
/// key 2  twist CCW
/// key 3  press
/// key 4  twist CW
/// key 5  hold + twist LEFT
/// key 6  hold + twist RIGHT
/// ```
///
/// Two earlier models were wrong. A hardcoded base of 16 sent every knob
/// binding to slots the firmware never reads. Replacing it with
/// `button_count + 1` and a stride of THREE was closer but still wrong on
/// two counts: a knob spans five slots, and this device's layout declared
/// three buttons it does not have -- so `ccw` was written to key 4, which is
/// the CW gesture, and the declared buttons landed on keys 1-3, putting
/// `prev` on CCW and `next` on press. The knob did something for every
/// gesture, which is exactly why it went unnoticed.
///
/// Since keys 2-6 are all gestures, this device has AT MOST ONE button.
/// A layout that declares more pushes every gesture off by that many.
///
/// # Errors
///
/// Fails when the button count or knob index puts the key outside the key-ID space.
pub fn key_id_for_knob(button_count: usize, knob_index: usize, event: KnobEvent) -> Result<u8> {
    let offset = match event {
        KnobEvent::RotateCCW => 0,
        KnobEvent::Press => 1,
        KnobEvent::RotateCW => 2,
        KnobEvent::HoldTwistL => 3,
        KnobEvent::HoldTwistR => 4,
    };
    let base = button_count
        .checked_add(1)
        .and_then(|b| {
            knob_index
                .checked_mul(GESTURES_PER_KNOB)
                .and_then(|s| b.checked_add(s))
        })
        .and_then(|b| b.checked_add(offset));
    match base {
        Some(id) => crate::firmware::slot_key(id).ok_or_else(|| {
            anyhow!(
                "knob slot for {event:?} sits past the addressable slots \
                 (buttons {button_count}, knob {knob_index}, event offset {offset})"
            )
        }),
        None => Err(anyhow!(
            "knob slot arithmetic overflowed (buttons {button_count}, knob {knob_index})"
        )),
    }
}

/// Look up a key name in the shared vocabulary.
///
/// The table used to BE this function's match arms, which meant the names
/// the CLI printed were a third, hand-kept copy that had already drifted.
fn parse_keycode(s: &str) -> Option<u8> {
    crate::vocabulary::keycode(s)
}

// Re-exported so the many `protocol::build_led_packet` call sites keep
// working after the split; the implementation lives in `crate::led`.
pub use crate::firmware::LED_MODE_NAMES;
pub use crate::led::{build_led_packet, led_mode_number};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_key_with_modifiers() {
        let action = Action::parse("cmd-c").unwrap();
        assert_eq!(
            action,
            Action::Key {
                modifiers: 0x08,
                code: 0x06
            }
        );

        let combo = Action::parse("ctrl-alt-del").unwrap();
        assert_eq!(
            combo,
            Action::Key {
                modifiers: 0x01 | 0x04,
                code: 0x4C
            }
        );
    }

    #[test]
    fn test_parse_media() {
        let vol_down = Action::parse("volumedown").unwrap();
        assert_eq!(vol_down, Action::Media(0x00EA));

        let mute = Action::parse("mute").unwrap();
        assert_eq!(mute, Action::Media(0x00E2));
    }

    #[test]
    fn test_parse_mouse() {
        let wheel = Action::parse("wheelup").unwrap();
        assert_eq!(wheel, Action::MouseWheel { delta: 1 });

        let click = Action::parse("click").unwrap();
        assert_eq!(click, Action::MouseClick { button: 1 });
    }

    #[test]
    fn test_parse_extended_function_keys() {
        // USB HID: F13=0x68 .. F24=0x73.
        for (i, name) in ["f13", "f14", "f15", "f16", "f17", "f18", "f19", "f20"]
            .iter()
            .enumerate()
        {
            let action = Action::parse(name).unwrap();
            assert_eq!(
                action,
                Action::Key {
                    modifiers: 0,
                    code: 0x68 + u8::try_from(i).unwrap()
                },
                "keycode for {name}"
            );
        }
        // The host-translate slot chord.
        let slot = Action::parse("ctrl-alt-f16").unwrap();
        assert_eq!(
            slot,
            Action::Key {
                modifiers: 0x01 | 0x04,
                code: 0x6B
            }
        );
    }

    #[test]
    fn test_packet_structure() {
        let action = Action::parse("volumedown").unwrap();
        let packet = action.to_packet(
            key_id_for_knob(15, 0, KnobEvent::RotateCCW).expect("small counts address"),
            0,
        );
        assert_eq!(packet.len(), 64);
        assert_eq!(packet[0], 0x03);
        // 0xFD, not 0xFE. This assertion said 0xFE for as long as the
        // encoder wrote records the firmware stored and never ran: no entry
        // count at byte 6, payload at bytes 10-12 where nothing reads it.
        // The test passed throughout, because it checked the bytes the
        // encoder happened to write rather than the ones the device obeys.
        assert_eq!(packet[1], 0xFD);
        assert_eq!(packet[2], 16); // Knob 0 CCW after 15 buttons
        assert_eq!(packet[3], 1); // Layer 0 + 1
        assert_eq!(packet[4], 2); // Media kind
                                  // The half that was missing, and the reason the knob went silent:
                                  // a record MUST declare how many entries the firmware should run,
                                  // and they must live in the entry array from byte 7.
        assert_eq!(packet[6], 2, "a media action is two entries");
        assert_eq!(&packet[7..13], &[0, 0, 0xEA, 0, 0, 0x00]);
    }

    /// The class-level gate: no encoder may emit a record that declares
    /// nothing to run.
    ///
    /// One assertion covers every keyboard and media action the CLI accepts.
    /// The defect it guards had no test at all -- the suite checked byte
    /// offsets an encoder wrote, never that the firmware would act on them,
    /// and a read-back "confirming" the write was mistaken for proof for
    /// months. Calibrated by restoring the old `packet[10..12]` body, which
    /// turns this red for every action.
    #[test]
    fn every_executable_record_declares_its_entry_count() {
        for name in [
            "ctrl-alt-shift-f16",
            "ctrl-alt-shift-f20",
            "a",
            "cmd-c",
            "volumeup",
            "volumedown",
            "mute",
            "play",
        ] {
            let packet = Action::parse(name).unwrap().to_packet(2, 0);
            let len = packet[6] as usize;
            assert!(
                len > 0,
                "{name} flashes a record declaring zero entries: the device \
                 stores it, reads it back verbatim, and runs nothing"
            );
            // The first entry must carry a value: a counted-but-empty
            // payload is the same defect wearing a different number. Only
            // the first, because a media usage below 0x100 has a zero HIGH
            // byte and that zero is real data (`volumeup` is `e9 00`).
            assert_ne!(
                packet[crate::firmware::FD_HEADER_LEN + 2],
                0,
                "{name} counts entries but the first one is empty"
            );
        }
    }

    /// The measured map. `probe-gestures --map` put a distinct marker on
    /// keys 1-6 of a real VK01, all five gestures were performed in order,
    /// and the device named 2, 3, 4, 5, 6. Key 1 was never driven.
    ///
    /// This is the layout the device HAS, so the test states it as the
    /// device answered rather than as the old three-button model assumed.
    #[test]
    fn the_five_gestures_are_keys_two_through_six_on_a_vk01() {
        let ids = KnobEvent::ALL.map(|e| key_id_for_knob(1, 0, e).expect("small counts address"));
        assert_eq!(ids, [2, 3, 4, 5, 6]);
    }

    /// A knob spans five slots, so the next one starts five later. The old
    /// stride of three overlapped a second knob onto the first one's
    /// hold-twist gestures.
    #[test]
    fn a_second_knob_starts_five_slots_after_the_first() {
        let ccw = |b, k| key_id_for_knob(b, k, KnobEvent::RotateCCW).expect("small counts address");
        assert_eq!(ccw(1, 1), 7);
        assert_eq!(
            key_id_for_knob(1, 1, KnobEvent::HoldTwistR).expect("small counts address"),
            11
        );
        // Every gesture of knob 0 and knob 1 is distinct.
        let a: Vec<u8> = KnobEvent::ALL
            .iter()
            .map(|e| key_id_for_knob(1, 0, *e).expect("small counts address"))
            .collect();
        let b: Vec<u8> = KnobEvent::ALL
            .iter()
            .map(|e| key_id_for_knob(1, 1, *e).expect("small counts address"))
            .collect();
        assert!(a.iter().all(|k| !b.contains(k)), "{a:?} overlaps {b:?}");
    }

    /// The base still follows the declared buttons, so a layout that
    /// declares buttons the device does not have pushes every gesture off.
    /// That is how `ccw` came to be written to key 4 -- the CW gesture.
    #[test]
    fn a_wrongly_declared_button_count_shifts_every_gesture() {
        let id = |b, e| key_id_for_knob(b, 0, e).expect("small counts address");
        assert_eq!(id(3, KnobEvent::RotateCCW), 4);
        assert_eq!(id(1, KnobEvent::RotateCW), 4);
        // Same slot, different gesture: the whole defect in one line.
        assert_eq!(id(3, KnobEvent::RotateCCW), id(1, KnobEvent::RotateCW));
    }

    /// Buttons and knobs must never claim the same slot, whatever the layout.
    #[test]
    fn button_and_knob_slots_never_collide() {
        for buttons in 0..20usize {
            let last_button = (0..buttons)
                .map(key_id_for_button)
                .collect::<Result<Vec<_>, _>>()
                .expect("small button counts address")
                .into_iter()
                .max();
            let first_knob =
                key_id_for_knob(buttons, 0, KnobEvent::RotateCCW).expect("small counts address");
            assert!(
                last_button.is_none_or(|b| b < first_knob),
                "{buttons} buttons: last button {last_button:?} collides with knob {first_knob}"
            );
        }
    }

    /// Absurd counts refuse with the numbers quoted, rather than wrapping
    /// onto someone else's slot in release or trapping in debug.
    #[test]
    fn absurd_counts_refuse_rather_than_wrap() {
        assert!(key_id_for_knob(usize::MAX, 0, KnobEvent::RotateCCW).is_err());
        assert!(key_id_for_knob(300, 0, KnobEvent::RotateCCW).is_err());
        assert!(key_id_for_knob(1, usize::MAX, KnobEvent::RotateCCW).is_err());
        assert!(key_id_for_button(usize::MAX).is_err());
        assert!(key_id_for_button(300).is_err());
        // Past key 40 byte 2 is a subcommand; these used to be handed out.
        assert_eq!(key_id_for_button(39).unwrap(), 40);
        assert!(key_id_for_button(40).is_err());
        assert_eq!(key_id_for_knob(35, 0, KnobEvent::HoldTwistR).unwrap(), 40);
        assert!(key_id_for_knob(36, 0, KnobEvent::HoldTwistR).is_err());
    }

    #[test]
    fn test_led_packet() {
        let packet = build_led_packet(0, "backlight white").unwrap();
        assert_eq!(packet.len(), 64);
        assert_eq!(packet[0], 0x03);
        assert_eq!(packet[1], 0xFE);
        assert_eq!(packet[2], 0xB0);
        assert_eq!(packet[4], 1); // Backlight mode
        assert_eq!(packet[5], 255); // R
        assert_eq!(packet[6], 255); // G
        assert_eq!(packet[7], 255); // B
    }
}
