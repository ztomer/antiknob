//! From what a user writes to the bytes the knob gets, through the crate's
//! public API: the layout YAML, the action and LED vocabularies, the slot a
//! gesture lands in and the read-back that confirms it. The encoders' own
//! corner cases are in `src/protocol.rs` and `src/led_tests.rs`.

use antiknob::config::DeviceConfig;
use antiknob::device::verify::{verify, SlotVerdict};
use antiknob::presets::ALL_PRESETS;
use antiknob::protocol::{build_led_packet, key_id_for_button, key_id_for_knob, Action, KnobEvent};

#[test]
fn every_action_family_parses_to_its_usage() {
    let key = |modifiers, code| Action::Key { modifiers, code };
    for (text, want) in [
        ("a", key(0, 0x04)),
        ("space", key(0, 0x2C)),
        // `+` joins a chord as `-` does.
        ("cmd+shift+z", key(0x08 | 0x02, 0x1D)),
        ("volumeup", Action::Media(0x00E9)),
        ("mute", Action::Media(0x00E2)),
        ("play", Action::Media(0x00CD)),
        ("lclick", Action::MouseClick { button: 1 }),
        ("rclick", Action::MouseClick { button: 2 }),
        ("wheelup", Action::MouseWheel { delta: 1 }),
    ] {
        assert_eq!(Action::parse(text).unwrap(), want, "{text}");
    }
    for text in ["invalid_unknown_key_xyz", "cmd+invalid_key", ""] {
        assert!(Action::parse(text).is_err(), "{text:?}");
    }
}

/// The knob follows however many buttons the device declares: a VK01 with
/// three buttons reads its knob from slots 4/5/6, so bindings written to the
/// 16-18 a 15-key pad uses were accepted, stored, and ignored.
#[test]
fn the_knob_slots_follow_the_declared_buttons() {
    assert_eq!(key_id_for_button(0).unwrap(), 1);
    assert_eq!(key_id_for_button(1).unwrap(), 2);
    for (buttons, want) in [(3, [4, 5, 6]), (15, [16, 17, 18])] {
        let ids = [KnobEvent::RotateCCW, KnobEvent::Press, KnobEvent::RotateCW]
            .map(|e| key_id_for_knob(buttons, 0, e).unwrap());
        assert_eq!(ids, want, "{buttons} buttons");
    }
}

const LAYOUT: &str = r#"
model: Anticater VK01
orientation: normal
rows: 1
columns: 1
knobs: 1
layers:
  - buttons:
      - ["space"]
    knobs:
      - ccw: volumedown
        press: rclick
        cw: volumeup
    led: "backlight white"
  - buttons:
      - ["cmd+shift+z"]
    knobs:
      - ccw: left
        press: mute
        cw: right
    led: "mode3 blue"
"#;

/// One layout, every family it can name, to the bytes of each record.
#[test]
fn a_layout_becomes_the_records_the_firmware_runs() {
    let config: DeviceConfig = antiknob::yaml::from_str(LAYOUT).unwrap();
    assert_eq!(config.model, "Anticater VK01");
    assert_eq!(config.layers.len(), 2);

    let record = |layer: usize, gesture: KnobEvent| {
        let l = &config.layers[layer];
        let buttons: usize = l.buttons.iter().map(Vec::len).sum();
        let k = &l.knobs[0];
        let binding = match gesture {
            KnobEvent::RotateCCW => &k.ccw,
            KnobEvent::Press => &k.press,
            _ => &k.cw,
        };
        let id = key_id_for_knob(buttons, 0, gesture).unwrap();
        binding
            .as_ref()
            .unwrap()
            .to_packet(id, u8::try_from(layer).unwrap())
            .unwrap()
    };
    // 0xFD is the one encoder that writes an entry count; 0xFE records were
    // stored by the device and never executed. Then key id, layer + 1, kind.
    let down = record(0, KnobEvent::RotateCCW);
    assert_eq!(down.len(), 64);
    assert_eq!(&down[..5], &[0x03, 0xFD, 2, 1, 2]);
    assert_eq!((down[6], down[9]), (2, 0xEA), "{down:02x?}");
    let click = record(0, KnobEvent::Press);
    assert_eq!(&click[..5], &[0x03, 0xFD, 3, 1, 3]);
    let right = record(1, KnobEvent::RotateCW);
    assert_eq!(&right[..5], &[0x03, 0xFD, 4, 2, 1]);
    assert_eq!((right[6], right[9]), (1, 0x4F), "{right:02x?}");

    let button = Action::parse(&config.layers[0].buttons[0][0])
        .unwrap()
        .to_packet(key_id_for_button(0).unwrap(), 0);
    assert_eq!(&button[..5], &[0x03, 0xFD, 1, 1, 1]);
    assert_eq!(button[6], 1, "one entry: space has no modifiers");
    assert_eq!(button[9], 0x2C, "the HID usage for space, in entry 0");

    // Layer, mode, base colour.
    for (layer, want) in [
        (0u8, [0xB0, 0, 1, 255, 255, 255]),
        (1, [0xB0, 1, 3, 0, 0, 255]),
    ] {
        let spec = config.layers[usize::from(layer)].led.as_ref().unwrap();
        let led = build_led_packet(layer, spec).unwrap();
        assert_eq!(led.len(), 64);
        assert_eq!(&led[..2], &[0x03, 0xFE], "{spec}");
        assert_eq!(&led[2..8], &want, "{spec}");
    }
}

/// Nothing in antiknob writes YAML, so the round trip writes JSON, which is
/// YAML 1.2 -- the loader `upload` reads with must give it back unchanged.
#[test]
fn a_layout_written_out_loads_back_unchanged() {
    let dir = std::env::temp_dir().join(format!("antiknob_layout_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("layout.yaml");
    let original: DeviceConfig = antiknob::yaml::from_str(LAYOUT).unwrap();
    let text = serde_json::to_string(&original).unwrap();
    std::fs::write(&file, &text).unwrap();
    let loaded = DeviceConfig::load_from_file(&file).unwrap();
    assert_eq!(serde_json::to_string(&loaded).unwrap(), text);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn every_bundled_preset_is_valid() {
    for preset in ALL_PRESETS {
        for action in [preset.ccw, preset.press, preset.cw, preset.button] {
            assert!(Action::parse(action).is_ok(), "{}: {action}", preset.id);
        }
        let led = format!("mode{} {}", preset.led_mode, preset.led_color);
        assert!(build_led_packet(0, &led).is_ok(), "{}: {led}", preset.id);
    }
}

#[test]
fn the_bundled_config_is_valid() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("config.yaml");
    let config = DeviceConfig::load_from_file(&path).unwrap();
    assert_eq!(config.layers.len(), 3);
    for (i, layer) in config.layers.iter().enumerate() {
        for knob in &layer.knobs {
            // A sequence validates as a whole: it has to fit one record and
            // its actions have to be one kind.
            for binding in [&knob.ccw, &knob.press, &knob.cw].into_iter().flatten() {
                binding.validate().expect("knob binding");
            }
        }
        for button in layer.buttons.iter().flatten() {
            if button != "none" && !button.is_empty() {
                assert!(Action::parse(button).is_ok(), "{button}");
            }
        }
        if let Some(led) = &layer.led {
            assert!(build_led_packet(u8::try_from(i).unwrap(), led).is_ok());
        }
    }
}

#[test]
fn an_led_spec_nothing_names_is_refused() {
    for spec in ["unknown_mode", "mode1 ultraviolet"] {
        assert!(build_led_packet(0, spec).is_err(), "{spec}");
    }
}

/// A write re-framed as the reply the device gives for it.
fn as_reply(mut packet: Vec<u8>) -> Vec<u8> {
    packet[1] = antiknob::firmware::SLOT_TABLE_QUERY_CMD;
    packet
}

/// Key 16 sits above a one-button layout's six slots. A record there is
/// seen when the table holds it, and unseen when the table stopped short.
#[test]
fn a_record_above_the_layout_width_is_seen_in_the_full_table() {
    let above = Action::parse("ctrl-alt-shift-f16")
        .unwrap()
        .to_packet(16, 0);
    let in_range = Action::parse("mute").unwrap().to_packet(3, 0);
    let written = vec![above.clone(), in_range.clone()];

    let full = vec![as_reply(in_range.clone()), as_reply(above)];
    let walked = vec![as_reply(in_range)];

    let verdicts: Vec<SlotVerdict> = verify(&written, &full).iter().map(|(_, v)| *v).collect();
    assert_eq!(verdicts, vec![SlotVerdict::Confirmed; 2]);

    let verdicts: Vec<SlotVerdict> = verify(&written, &walked).iter().map(|(_, v)| *v).collect();
    assert_eq!(
        verdicts,
        vec![SlotVerdict::NotSeen, SlotVerdict::Confirmed],
        "the walk's table is what hid the slot"
    );
}
