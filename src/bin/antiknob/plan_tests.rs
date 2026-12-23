//! What a command does before it opens a device.
//!
//! No test here may reach one: a plan is built by a function that has no
//! device in it, and a command run whole is one its input refuses first.

use super::call::{control_key, parse, run, Call};
use super::{binding, cmds, diag};
use antiknob::device::verify::{SlotAddr, SlotVerdict};
use antiknob::firmware::SLOT_MAX_KEY_ID;
use std::path::PathBuf;

/// A directory of one test's own, gone with it.
struct Dir(PathBuf);

impl Dir {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("antiknob-plan-{tag}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn layout(tag: &str, text: &str) -> (Dir, Option<PathBuf>) {
    let dir = Dir::new(tag);
    let path = dir.0.join("layout.yaml");
    std::fs::write(&path, text).unwrap();
    (dir, Some(path))
}

fn words(list: &[&str]) -> Vec<String> {
    list.iter().map(ToString::to_string).collect()
}

const TWO_LAYERS: &str = r#"
rows: 1
columns: 3
knobs: 1
layers:
  - buttons: [["a", "b", "c"]]
    knobs: [{ccw: "volumedown", press: "mute", cw: "volumeup"}]
    led: "red"
  - buttons: [["d", "e", "f"]]
    knobs: [{ccw: "volumedown", press: "mute", cw: "volumeup"}]
"#;

#[test]
fn an_upload_is_planned_whole_and_a_layer_alone() {
    let (_dir, file) = layout("upload", TWO_LAYERS);
    let whole = cmds::plan_upload(file.clone(), None, false).unwrap();
    assert_eq!((whole.slots.len(), whole.leds.len()), (12, 1));
    // Bytes 2 and 3 of a record are its key and its layer, counted from 1.
    let second = cmds::plan_upload(file.clone(), Some(1), false).unwrap();
    let at: Vec<(u8, u8)> = second.slots.iter().map(|p| (p[2], p[3])).collect();
    assert_eq!(at, [(1, 2), (2, 2), (3, 2), (4, 2), (5, 2), (6, 2)]);
    assert_eq!(second.leds.len(), 0);
    let refused = cmds::plan_upload(file, Some(2), false).err().unwrap();
    assert_eq!(
        refused.to_string(),
        "Layer 2 out of range (config has 2 layers)"
    );
}

#[test]
fn the_slot_plan_is_five_gestures_a_layer_past_the_buttons() {
    let plan = binding::slot_plan(3, &[0, 2]).unwrap();
    let at: Vec<(u8, u8)> = plan.iter().map(|p| (p[2], p[3])).collect();
    assert_eq!(at.len(), 10);
    assert_eq!(at[0], (4, 1));
    assert_eq!(at[5], (4, 3));
}

#[test]
fn a_sequence_waits_before_every_step_but_the_first() {
    let (packet, steps) = binding::sequence_plan(5, 0, 120, &words(&["cmd-a", "cmd-c"])).unwrap();
    assert_eq!(steps, 2);
    assert_eq!((packet[2], packet[3]), (5, 1));
    assert_eq!(packet[6], 4, "a chord takes an entry for its modifier too");
    let now = binding::sequence_plan(5, 0, 0, &words(&["cmd-a", "cmd-c"])).unwrap();
    assert_ne!(packet, now.0, "the wait is in no record");
    let one = |wait| binding::sequence_plan(5, 0, wait, &words(&["cmd-a"])).unwrap();
    assert_eq!(one(120), one(0), "a wait before the first step");
}

#[test]
fn a_probe_watches_the_key_named_or_the_first_past_the_buttons() {
    let (_dir, file) = layout("probe", TWO_LAYERS);
    assert_eq!(control_key(Some(9), None).unwrap(), 9);
    assert_eq!(control_key(None, file).unwrap(), 4);
}

#[test]
fn a_slot_read_asks_for_the_layouts_groups_or_the_wide_sweep() {
    assert_eq!(diag::slot_read_plan(6, false), (vec![6], 18));
    let (groups, _) = diag::slot_read_plan(6, true);
    assert!(groups.len() > 1, "{groups:?}");
}

#[test]
fn listen_reads_every_filter_or_names_the_bad_one() {
    let two = words(&["514c:8850", "25a7:fa11"]);
    assert_eq!(diag::listen_filters(&two).unwrap().len(), 2);
    assert_eq!(diag::listen_filters(&[]).unwrap().len(), 0);
}

#[test]
fn a_flash_is_reported_by_what_read_back() {
    let slot = |key_id, verdict| (SlotAddr { key_id, layer: 1 }, verdict);
    let good = slot(1, SlotVerdict::Confirmed);
    assert_eq!(
        cmds::flash_report(std::slice::from_ref(&good)),
        "✓ Configuration written and read back: 1 of 1 slot confirmed."
    );
    let advice = "Check the device's button count";
    let unseen = cmds::flash_report(&[good, slot(2, SlotVerdict::NotSeen)]);
    let first = "⚠ Wrote 2 slots; only 1 read back as expected.\n        1 of 2 slots did not";
    assert!(unseen.starts_with(first), "{unseen}");
    // A slot the dump never showed says nothing about the layout.
    assert!(!unseen.contains(advice), "{unseen}");
    let wrong = cmds::flash_report(&[good, slot(2, SlotVerdict::Mismatched)]);
    assert!(
        wrong.contains("key 2 layer 1\n        Check the device's button count"),
        "{wrong}"
    );
}

#[test]
fn presets_are_written_once_and_never_over_a_file_unasked() {
    let dir = Dir::new("presets");
    let path = dir.0.join("host.json");
    let import = |force| {
        run(Call::ImportPresets {
            out: Some(path.clone()),
            force,
        })
        .unwrap();
        std::fs::read_to_string(&path).unwrap()
    };
    let written = import(false);
    assert!(antiknob::host::HostConfig::try_load_json(&written).is_some());
    let mine = r#"{"layers": [{"name": "Mine"}]}"#;
    std::fs::write(&path, mine).unwrap();
    assert_eq!(import(false), mine);
    assert_eq!(import(true), written);
    let kept = std::fs::read_to_string(dir.0.join("host.json.1")).unwrap();
    assert_eq!(kept, mine, "--force must leave a way back");
}

#[test]
fn status_says_when_the_daemon_does_not_have_the_settings() {
    let mut daemon = serde_json::json!({
        "socket": "/s", "answering": true, "tap_active": true,
        "tap_error": null, "settings_error": null
    });
    let fine = cmds::daemon_text(&daemon);
    assert_eq!(fine, "✓ Daemon answering at /s; keyboard tap active.");
    daemon["settings_error"] = "host.json is damaged.".into();
    let said = cmds::daemon_text(&daemon);
    let warning = "\n⚠ The daemon does not have your settings: host.json is damaged.";
    assert_eq!(said, fine + warning);

    daemon["settings_error"] = serde_json::Value::Null;
    daemon["tap_active"] = false.into();
    let off = cmds::daemon_text(&daemon);
    assert_eq!(
        off,
        "⚠ Daemon answering at /s, but its keyboard tap is off."
    );
    daemon["tap_error"] = "no grant".into();
    assert_eq!(cmds::daemon_text(&daemon), off + "\n        no grant");
    daemon["answering"] = false.into();
    assert_eq!(cmds::daemon_text(&daemon), "→ No daemon answering at /s.");
    cmds::print_daemon(&daemon);
}

/// `--force` replaces settings, never a file nobody could read, and a link
/// whose target is away is there even though it leads nowhere.
#[test]
fn presets_never_replace_what_cannot_be_read() {
    let dir = Dir::new("presets-unreadable");
    let path = dir.0.join("host.json");
    let import = |force| {
        run(Call::ImportPresets {
            out: Some(path.clone()),
            force,
        })
    };
    std::fs::write(&path, "{").unwrap();
    assert!(import(true).is_err());
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "{");
    std::fs::remove_file(&path).unwrap();

    let away = dir.0.join("away.json");
    std::os::unix::fs::symlink(&away, &path).unwrap();
    import(false).unwrap();
    assert!(import(true).is_err());
    assert!(!away.exists(), "the presets were written through the link");
}

/// Each command, given what it cannot use, says which, and stops there.
#[test]
fn a_command_refuses_its_input_before_it_opens_a_device() {
    let missing = || Some(PathBuf::from("/nonexistent/layout.yaml"));
    let calls = [
        (Call::Validate { file: missing() }, "layout.yaml"),
        (
            Call::Upload {
                file: missing(),
                layer: None,
                knob_only: false,
            },
            "layout.yaml",
        ),
        (
            Call::SetLed {
                layer: 0,
                mode: words(&["no-such-mode"]),
            },
            "no-such-mode",
        ),
        (
            // The plan refuses as well, so no slip of the dry run writes.
            Call::BindSlots {
                config: None,
                buttons: Some(SLOT_MAX_KEY_ID.into()),
                layer: Some(0),
                dry_run: true,
            },
            "knob slot out of range",
        ),
        (
            Call::BindSequence {
                key: 1,
                layer: 9,
                dry_run: true,
                delay_ms: 0,
                actions: words(&["a"]),
            },
            "layer 9 does not exist",
        ),
        (
            Call::Listen {
                timeout_secs: 0,
                devices: words(&["nonsense"]),
            },
            "expected VID:PID",
        ),
        (
            Call::ReadSlots {
                config: missing(),
                wide: false,
            },
            "layout.yaml",
        ),
        (
            Call::ProbeGestures {
                control: None,
                config: missing(),
                candidates: vec![1],
                layer: 0,
                capture_secs: 0,
                devices: vec![],
            },
            "layout.yaml",
        ),
        (
            Call::Raw {
                bytes: words(&["zz"]),
                read: false,
                reads: 0,
            },
            "Bad hex byte 'zz'",
        ),
        (
            // Past the slots byte 2 of the record is a subcommand.
            Call::BindSequence {
                key: 41,
                layer: 0,
                dry_run: true,
                delay_ms: 0,
                actions: words(&["no-such-key"]),
            },
            "key 41 is not a slot (1 to 40)",
        ),
    ];
    for (call, names) in calls {
        let shown = format!("{call:?}");
        let refused = format!("{:#}", run(call).expect_err(&shown));
        assert!(refused.contains(names), "{shown}: {refused}");
    }
}

/// The two listings need no device, and say so by not failing without one.
#[test]
fn the_listings_run_with_no_device() {
    run(Call::ShowKeys).unwrap();
    run(Call::ListApps).unwrap();
}

#[test]
fn a_command_the_registry_names_and_nothing_handles_is_an_error() {
    let refused = parse("no-such-command", &clap::ArgMatches::default()).unwrap_err();
    assert!(
        refused.to_string().contains("'no-such-command'"),
        "{refused}"
    );
}
