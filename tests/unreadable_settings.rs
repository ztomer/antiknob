//! A settings file the daemon cannot read is never replaced by an edit
//! (AK.DEFAULTSOVERWRITE).
//!
//! The daemon ran on its defaults over such a file and said nothing, so the
//! app showed the defaults and the next edit saved them over settings that
//! only needed a comma, a permission or a mounted disk. Every test plants a
//! file in a directory of its own.

use antiknob::api::{execute_command, ApiContext, Command};
use antiknob::host::device_binding::record_bound_layers;
use antiknob::host::tap::TapEngine;
use antiknob::host::HostConfig;
use serde_json::{json, Value};
use std::fs;
use std::os::unix::fs::{symlink, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

/// A directory of one test's own, gone with it.
struct Dir(PathBuf);

impl Dir {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("antiknob_{tag}_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    fn settings(&self) -> PathBuf {
        self.0.join("host.json")
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn named(name: &str) -> HostConfig {
    let mut cfg = HostConfig::default_config();
    cfg.layers.truncate(1);
    cfg.layers[0].name = name.to_string();
    cfg
}

/// What is at `path` without following it: a link's target, or the bytes.
fn at(path: &Path) -> String {
    fs::read_link(path).map_or_else(
        |_| fs::read_to_string(path).unwrap(),
        |target| target.display().to_string(),
    )
}

fn call(ctx: &mut ApiContext, cmd: Command) -> Result<Value, String> {
    execute_command(ctx, cmd).map_err(|e| format!("{e:#}"))
}

/// Every way in is refused with the reason, and the file is as it was.
fn refuses(path: &Path, engine: bool, why: &str) {
    let before = at(path);
    let running = HostConfig::default_config();
    let tap = engine.then(|| Arc::new(Mutex::new(TapEngine::new(running.clone()))));
    let mut ctx = ApiContext::new(path.to_path_buf(), tap.clone());

    let edit = Command::SetConfig {
        config: named("Edited"),
    };
    let refusal = call(&mut ctx, edit).expect_err("an edit was saved over it");
    assert!(refusal.contains(why), "{refusal}");
    let read = call(&mut ctx, Command::GetConfig {}).expect_err("defaults handed out as settings");
    assert!(read.contains(why), "{read}");
    let status = call(&mut ctx, Command::GetStatus {}).unwrap();
    let said = status["settings_error"].as_str().unwrap_or_default();
    assert!(said.contains(why), "status: {said}");
    let record = record_bound_layers(path, &[1]).expect_err("a record was saved over it");
    assert!(format!("{record:#}").contains(why), "{record:#}");

    assert_eq!(at(path), before);
    if let Some(tap) = tap {
        assert_eq!(*tap.lock().unwrap().config(), running, "a refused edit ran");
    }
    let beside = fs::read_dir(path.parent().unwrap()).unwrap().count();
    assert_eq!(
        beside, 1,
        "a refused edit left a backup or a half-written file"
    );
}

#[test]
fn an_edit_never_replaces_settings_that_do_not_decode() {
    let layer = |action: Value| json!({"layers": [{"name": "Mine", "press": action}]}).to_string();
    let planted = [
        (r#"{"layers": [{"name": "Mine", "#.to_string(), "EOF"),
        (
            r#"{"layers": "none of these"}"#.to_string(),
            "expected a sequence",
        ),
        (r#"{"layers": []}"#.to_string(), "no layers"),
        (String::new(), "EOF"),
        (layer(json!({"type": "teleport"})), "teleport"),
        (layer(json!({"type": "launchApp"})), "bundle_id"),
    ];
    let dir = Dir::new("undecodable");
    for (text, why) in planted {
        fs::write(dir.settings(), text).unwrap();
        for engine in [true, false] {
            refuses(&dir.settings(), engine, why);
        }
    }
}

#[test]
fn an_edit_never_replaces_settings_it_may_not_read_or_cannot_reach() {
    let dir = Dir::new("unreachable");
    let path = dir.settings();
    symlink("/nowhere/antiknob/host.json", &path).unwrap();
    refuses(&path, true, "link");
    fs::remove_file(&path).unwrap();

    fs::write(&path, named("Mine").to_json_pretty()).unwrap();
    let mode = |m| fs::set_permissions(&path, fs::Permissions::from_mode(m)).unwrap();
    mode(0o200);
    let tap = Arc::new(Mutex::new(TapEngine::new(HostConfig::default_config())));
    let mut ctx = ApiContext::new(path.clone(), Some(tap));
    let edit = |name: &str| Command::SetConfig {
        config: named(name),
    };
    let refusal = call(&mut ctx, edit("Edited")).expect_err("an edit was saved over it");
    assert!(refusal.contains("ermission"), "{refusal}");
    mode(0o600);
    assert_eq!(at(&path), named("Mine").to_json_pretty());

    // It reads again: the settings handed out are the file's, before the
    // daemon's own timer has taken them, and edits are saved once more.
    let read = call(&mut ctx, Command::GetConfig {}).unwrap();
    assert_eq!(read["layers"][0]["name"], "Mine");
    let status = call(&mut ctx, Command::GetStatus {}).unwrap();
    assert_eq!(status["settings_error"], Value::Null);
    call(&mut ctx, edit("Edited")).unwrap();
    assert_eq!(at(&path), named("Edited").to_json_pretty());

    // Gone is not unreadable: what runs is handed out, and an edit makes the
    // file.
    fs::remove_file(&path).unwrap();
    let read = call(&mut ctx, Command::GetConfig {}).unwrap();
    assert_eq!(read["layers"][0]["name"], "Edited");
    call(&mut ctx, edit("Again")).unwrap();
    assert_eq!(at(&path), named("Again").to_json_pretty());
}

/// An edit that could not be saved is not run either, so what the daemon
/// does and what the file says stay one thing.
#[test]
fn an_edit_that_cannot_be_saved_is_not_run() {
    let dir = Dir::new("unsaved");
    fs::write(dir.0.join("file"), "").unwrap();
    let running = named("Running");
    let tap = Arc::new(Mutex::new(TapEngine::new(running.clone())));
    let mut ctx = ApiContext::new(dir.0.join("file/host.json"), Some(tap.clone()));
    let edit = Command::SetConfig {
        config: named("Edited"),
    };
    call(&mut ctx, edit).expect_err("saved inside a file");
    assert_eq!(*tap.lock().unwrap().config(), running);
}
