//! The daemon and the app read the same files (AK.DEFAULTSOVERWRITE).
//!
//! The Swift half is ui/Tests/AntiknobUITests/SettingsAgreementTests.swift,
//! over the same list.

use antiknob::host::HostConfig;
use serde_json::Value;

#[test]
fn every_listed_file_is_read_or_refused_as_listed() {
    let rows: Vec<Value> =
        serde_json::from_str(include_str!("fixtures/settings_agreement.json")).unwrap();
    assert!(rows.len() > 30);
    let wrong: Vec<&str> = rows
        .iter()
        .filter(|row| {
            let read = HostConfig::try_load_json(&row["settings"].to_string()).is_some();
            Some(read) != row["readable"].as_bool()
        })
        .filter_map(|row| row["name"].as_str())
        .collect();
    assert!(wrong.is_empty(), "disagrees with the list: {wrong:#?}");
}

/// Read is not enough: an old spelling nobody knows is dropped without a
/// word, and the next save makes the loss permanent.
#[test]
fn the_old_spellings_keep_their_values() {
    let read = |text: &str| HostConfig::parse(text).unwrap();
    let old = read(
        r#"{"layers": [{"name": "Mine", "press":
            {"type": "sequence", "steps": [{"key": 8, "delayMs": 40}]}}],
            "double_tap_switch": false, "double_tap_window": 0.5,
            "layer_hotkey": {"key": 1, "mods": []}, "layer_hotkey_back": {"key": 2, "mods": []},
            "scroll_lines_per_detent": 5, "bound_device_layers": [1]}"#,
    );
    let new = read(
        r#"{"layers": [{"name": "Mine", "press":
            {"type": "sequence", "steps": [{"key": 8, "delay_ms": 40}]}}],
            "doubleTapSwitch": false, "doubleTapWindow": 0.5,
            "layerHotkey": {"key": 1, "mods": []}, "layerHotkeyBack": {"key": 2, "mods": []},
            "scrollLinesPerDetent": 5, "boundDeviceLayers": [1]}"#,
    );
    assert_eq!(old, new);
    assert_eq!(old.scroll_lines_per_detent, 5);
}
