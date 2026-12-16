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
