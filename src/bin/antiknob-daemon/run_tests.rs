//! The host config, read again while the daemon runs.

use super::*;

/// A directory of one test's own, gone with it.
struct Dir(PathBuf);

impl Dir {
    fn new(tag: &str) -> Self {
        let dir =
            std::env::temp_dir().join(format!("antiknob-daemon-{tag}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn config_with(layers: usize) -> HostConfig {
    let mut cfg = HostConfig::default_config();
    let layer = cfg.layers[0].clone();
    cfg.layers = vec![layer; layers];
    cfg
}

/// The watch takes an edit once, and a file it cannot read leaves the
/// layers it had: a half-written edit must not reset the knob.
#[test]
fn an_edit_is_taken_once_and_a_broken_one_keeps_the_last_good() {
    let dir = Dir::new("reload");
    let path = dir.0.join("host.json");
    let mut tap = TapEngine::new(config_with(1));
    // No file yet, so its first appearance is the edit.
    let mut watch = ConfigWatch::new(&path);
    maybe_reload(&mut tap, &mut watch);
    assert_eq!(tap.config().layers.len(), 1);

    std::fs::write(&path, config_with(3).to_json_pretty()).unwrap();
    maybe_reload(&mut tap, &mut watch);
    assert_eq!(tap.config().layers.len(), 3);
    tap.apply_config(config_with(2));
    maybe_reload(&mut tap, &mut watch);
    assert_eq!(tap.config().layers.len(), 2, "an unchanged file was read");

    std::fs::write(&path, "{").unwrap();
    maybe_reload(&mut tap, &mut watch);
    assert_eq!(tap.config().layers.len(), 2);

    // The tray's Reload reads the file whether it changed or not.
    let tray = |tap: &mut TapEngine| apply_tray_action(&TrayAction::ReloadNow, tap, &path, false);
    assert!(!tray(&mut tap), "a reload must not end the daemon");
    assert_eq!(tap.config().layers.len(), 2);
    std::fs::write(&path, config_with(4).to_json_pretty()).unwrap();
    assert!(!tray(&mut tap));
    assert_eq!(tap.config().layers.len(), 4);
}

/// A file the daemon cannot read is not a reason to stop, and never one to
/// write the defaults there.
#[test]
fn a_start_over_settings_it_cannot_read_leaves_them() {
    use std::os::unix::fs::{symlink, PermissionsExt};
    let dir = Dir::new("start");
    let path = dir.0.join("host.json");
    let defaults = HostConfig::default_config();

    let away = dir.0.join("away.json");
    symlink(&away, &path).unwrap();
    assert_eq!(load_or_default(&path), defaults);
    assert!(!away.exists(), "the defaults were written through the link");
    std::fs::remove_file(&path).unwrap();

    std::fs::write(&path, "{").unwrap();
    assert_eq!(load_or_default(&path), defaults);
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "{");

    // Put right by a permission alone: the contents did not change, and the
    // running daemon takes them.
    std::fs::write(&path, config_with(3).to_json_pretty()).unwrap();
    let mode = |m| std::fs::set_permissions(&path, std::fs::Permissions::from_mode(m)).unwrap();
    mode(0o200);
    let mut tap = TapEngine::new(load_or_default(&path));
    let mut watch = ConfigWatch::new(&path);
    maybe_reload(&mut tap, &mut watch);
    assert_eq!(*tap.config(), defaults);
    mode(0o600);
    maybe_reload(&mut tap, &mut watch);
    assert_eq!(tap.config().layers.len(), 3);
    assert_eq!(load_or_default(&path).layers.len(), 3);

    // Put right before the watch began.
    let mut late = TapEngine::new(defaults.clone());
    maybe_reload(&mut late, &mut ConfigWatch::new(&path));
    assert_eq!(late.config().layers.len(), 3);

    // Gone: the running daemon keeps what it has, and a start makes the file,
    // or runs without one in a directory it may not write.
    std::fs::remove_file(&path).unwrap();
    maybe_reload(&mut tap, &mut watch);
    assert_eq!(tap.config().layers.len(), 3);
    let closed = |m| std::fs::set_permissions(&dir.0, std::fs::Permissions::from_mode(m)).unwrap();
    closed(0o500);
    let without = load_or_default(&path);
    closed(0o700);
    assert_eq!(without, defaults);
    assert!(!path.exists());
    assert_eq!(load_or_default(&path), defaults);
    let written = std::fs::read_to_string(&path).unwrap();
    assert_eq!(written, defaults.to_json_pretty());
}
