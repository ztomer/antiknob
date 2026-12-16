//! Rules about which source may do what, read from the source itself.
//!
//! Each rule pins ONE door: a thing that went wrong because a second path
//! did it without the check the first path carries. They read the tree once
//! between them, and each states its own scope.

use std::path::{Path, PathBuf};
use std::sync::LazyLock;

struct Source {
    rel: String,
    text: String,
}

impl Source {
    /// Lines whose code -- not their `//` comment -- contains `token`.
    fn calls(&self, token: &str) -> Vec<String> {
        self.text
            .lines()
            .enumerate()
            .filter(|(_, line)| line.split("//").next().unwrap_or("").contains(token))
            .map(|(n, _)| format!("{}:{}", self.rel, n + 1))
            .collect()
    }
}

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn read_tree(dir: &str, exts: &[&str]) -> Vec<Source> {
    let mut out = Vec::new();
    let mut stack = vec![root().join(dir)];
    while let Some(path) = stack.pop() {
        if path.is_dir() {
            if !path.ends_with(".build") {
                stack.extend(std::fs::read_dir(&path).unwrap().map(|e| e.unwrap().path()));
            }
        } else if path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| exts.contains(&e))
        {
            out.push(Source {
                rel: path.strip_prefix(root()).unwrap().display().to_string(),
                text: std::fs::read_to_string(&path).unwrap(),
            });
        }
    }
    out
}

/// Every Rust file under `src/`, both binaries and the unit tests included.
static RUST: LazyLock<Vec<Source>> = LazyLock::new(|| {
    let found = read_tree("src", &["rs"]);
    assert!(
        found.len() > 40 && found.iter().any(|s| s.rel.starts_with("src/bin/")),
        "the scan lost its subject: {} files",
        found.len()
    );
    found
});

fn source(rel: &str) -> &'static Source {
    RUST.iter()
        .find(|s| s.rel == rel)
        .unwrap_or_else(|| panic!("no {rel}"))
}

/// Every call of `token` outside `allowed`.
fn calls_outside(token: &str, allowed: &[&str]) -> Vec<String> {
    RUST.iter()
        .filter(|s| !allowed.contains(&s.rel.as_str()))
        .flat_map(|s| s.calls(token))
        .collect()
}

/// The `hidapi` crate is reachable only from `src/device/`.
///
/// Naming `device::HidDevice` in a signature is fine -- a handle can only be
/// *obtained* inside a `with_hid` / `with_device` job, because `HidApi::new`
/// and `open_device_on` live behind this wall. Reaching the crate directly
/// is what lets a caller build one on the wrong thread and resurrect the
/// crash class of `hid_thread_affinity.rs`, so that is what fails here
/// rather than in production.
#[test]
fn hidapi_is_confined_to_the_device_module() {
    let offenders: Vec<&str> = RUST
        .iter()
        .filter(|s| !Path::new(&s.rel).starts_with("src/device"))
        .filter(|s| {
            ["hidapi::", "use hidapi", "extern crate hidapi"]
                .iter()
                .any(|token| s.text.contains(token))
        })
        .map(|s| s.rel.as_str())
        .collect();
    assert!(
        offenders.is_empty(),
        "the hidapi crate must stay inside src/device/; \
         reach handles through device::with_hid / device::with_device: {offenders:?}"
    );
}

/// A second `.write(` would be a door `firmware::ensure_sendable` does not
/// stand in (`firmware_update_unsendable.rs`).
#[test]
fn the_only_hid_write_sits_behind_the_guard() {
    let mut doors = calls_outside("dev.write(", &[]);
    doors.extend(calls_outside("device.write(", &[]));
    assert_eq!(doors.len(), 1, "HID write sites: {doors:?}");
    let door = source("src/device/mod.rs");
    let at = |token| door.text.lines().position(|l| l.contains(token));
    let write = at("dev.write(").expect("the one write is send_report's");
    let guard = at("ensure_sendable(").expect("send_report must call ensure_sendable");
    assert!(guard < write, "the guard must come before the write");
}

/// Every LED write is read back.
///
/// `upload` and the daemon's keymap flash sent `send_led` packets after the
/// confirmed slot write and reported nothing about them; only `set_led` read
/// back. So there is ONE LED writer, `device::write_led`: init, write, read
/// the layer's mode back, compare. The raw send is private to it.
#[test]
fn only_the_confirming_writer_sends_led_packets() {
    let offenders = calls_outside("send_led(", &["src/device/led_state.rs"]);
    assert!(
        offenders.is_empty(),
        "LED packets sent outside device::write_led, so nothing reads them back: {offenders:?}"
    );
    let writer = &source("src/device/led_state.rs").text;
    assert!(
        writer.contains("pub fn write_led(") && writer.contains("led_verdict("),
        "the one LED writer must read the mode back and compare it"
    );
}

/// Every slot write is confirmed by a read-back.
///
/// `bind-slots` flashed fifteen slots and reported them flashed on the
/// strength of `hid_write` returning, which says nothing about what the slot
/// holds; the daemon's keymap flash did the same. So there is ONE writer,
/// `device::write_slots`: wipe, write, commit, read the whole table back,
/// compare. A slot write is not stored without the commit, so no source
/// outside that writer may send one.
#[test]
fn only_the_confirming_writer_commits_slot_writes() {
    // Defined in `device/mod.rs`, sent only by the writer.
    let offenders = calls_outside(
        "send_commit(",
        &["src/device/mod.rs", "src/device/slot_write.rs"],
    );
    assert!(
        offenders.is_empty(),
        "slot writes committed outside device::write_slots, so nothing reads them back: {offenders:?}"
    );
    let writer = &source("src/device/slot_write.rs").text;
    assert!(
        writer.contains("read_full_table(") && writer.contains("verify("),
        "the one writer must read the whole table back and compare it"
    );
}

/// Whoever reads the table after a write, or to detect a mode, reads ALL of
/// it.
///
/// The per-slot walk stopped at the declared layout's width, so a record past
/// it was invisible: `upload --verify` called a slot above the layout "not
/// seen", and `get_knob_mode` could only look where the declared button count
/// pointed. `read_full_table` is three queries instead of eighteen and
/// strictly more complete. `read-slots` keeps its exploratory walk through
/// `read_slot`, which this does not forbid.
#[test]
fn no_source_walks_the_table_at_a_layout_width() {
    let offenders: Vec<&str> = RUST
        .iter()
        .filter(|s| s.text.contains("read_slot_table"))
        .map(|s| s.rel.as_str())
        .collect();
    assert!(
        offenders.is_empty(),
        "per-slot walk still called in {offenders:?}"
    );
    for rel in [
        "src/bin/antiknob/cmds.rs",
        "src/api/dispatch.rs",
        "src/bin/antiknob/binding.rs",
        "src/bin/antiknob/probe.rs",
    ] {
        let text = &source(rel).text;
        // `device::write_slots` ends in the burst read.
        assert!(
            text.contains("read_full_table") || text.contains("write_slots("),
            "{rel} no longer reads the whole table"
        );
    }
}

/// The daemon's socket path has one source of truth per language.
///
/// The daemon serves the path `api::default_socket_path` names and used to
/// add a `/tmp` symlink "for easy discovery". `install.sh` asked the symlink
/// whether the tap was up, and the symlink was routinely absent -- every
/// `SocketServer` a test started deleted it -- so the installer reported a
/// running daemon as "not running". The symlink is gone; the shell asks the
/// CLI (`antiknob status --json`), and the Swift app spells the path once, in
/// `AppConstants.swift`.
#[test]
fn no_source_names_the_socket_path_but_its_one_owner_per_language() {
    let scripts = ["install.sh", "release.sh"].map(|rel| Source {
        rel: rel.to_string(),
        text: std::fs::read_to_string(root().join(rel)).unwrap(),
    });
    let tools = read_tree("tools", &["sh", "py"]);
    let swift = read_tree("ui/Sources", &["swift"]);
    assert!(
        tools.len() > 3 && swift.len() > 20,
        "the scan lost its subject: {} tools, {} Swift files",
        tools.len(),
        swift.len()
    );
    let owners = [
        "src/api/socket.rs",
        "ui/Sources/AntiknobUI/Core/AppConstants.swift",
    ];
    let mut offenders = Vec::new();
    for s in RUST.iter().chain(&scripts).chain(&tools).chain(&swift) {
        for (n, line) in s.text.lines().enumerate() {
            if line.contains("/tmp/antiknob.sock") {
                offenders.push(format!("{}:{} names the retired /tmp socket", s.rel, n + 1));
            } else if line.contains("\"antiknob.sock\"") && !owners.contains(&s.rel.as_str()) {
                offenders.push(format!("{}:{} spells the socket path itself", s.rel, n + 1));
            }
        }
    }
    assert!(offenders.is_empty(), "{offenders:#?}");
}

/// Apple's bash is 3.2. A script that runs on it fails far from the cause,
/// so each starts with goh's guard, before it changes anything: it runs
/// again under bash 5, or stops naming the fix.
#[test]
fn every_script_starts_with_the_bash_5_guard() {
    const START: [&str; 3] = [
        "set -euo pipefail",
        r#"GOH="${GOH_DIR:-${GOH:-$HOME/.local/share/goh/root}}""#,
        r#". "$GOH/lib/bash5.sh" || exit; goh_bash5 "$@""#,
    ];
    let mut scripts = read_tree("tools", &["sh"]);
    scripts.extend(read_tree("ui", &["sh"]));
    for entry in std::fs::read_dir(root()).unwrap() {
        let name = entry.unwrap().file_name().into_string().unwrap();
        if Path::new(&name).extension().is_some_and(|e| e == "sh") {
            scripts.extend(read_tree(&name, &["sh"]));
        }
    }
    // Sourced, so the script that sources it has run the guard.
    scripts.retain(|s| s.rel != "tools/quietly.sh");
    assert!(scripts.len() >= 8, "only {} scripts found", scripts.len());
    let unguarded: Vec<&str> = scripts
        .iter()
        .filter(|s| {
            !s.text
                .lines()
                .filter(|l| !l.is_empty() && !l.starts_with('#'))
                .take(START.len())
                .eq(START)
        })
        .map(|s| s.rel.as_str())
        .collect();
    assert!(unguarded.is_empty(), "no guard first in {unguarded:?}");
}
