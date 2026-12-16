//! Calibration for `tools/check_swift_rust_model_parity.py`.
//!
//! The companion to `swift_rust_model_parity.rs`, which proves the daemon can
//! read what the app writes. This file proves the GATE that keeps the two
//! models agreeing can actually go red.
//!
//! A parity gate is easy to write and easy to make vacuous: tune the
//! extractors until the two sides agree, and every later run reports green
//! whether or not it can tell a real disagreement from a renamed struct. Each
//! row of `DRIFTS` re-introduces one actual drift — the four that shipped, the
//! ways this gate was itself caught being blind, the tables the app renders —
//! and requires exit 1 AND the finding's own words in the output. Checking the exit code
//! alone would accept a gate that died of an exception, which is red without
//! having detected anything.
//!
//! Split from `swift_rust_model_parity.rs` for the file-length gate.

use house_lib::spawn::{command, Terminal};
use std::path::{Path, PathBuf};

const GATE: &str = "tools/check_swift_rust_model_parity.py";

/// The model files the gate reads, mirrored into a scratch tree.
///
/// Relative paths, because the gate takes a root through
/// `ANTIKNOB_PARITY_ROOT` — the seam that lets a test point it at a copy with
/// one thing deliberately broken. Without it none of this is testable, which
/// is the state these tests were written from.
const MODEL_FILES: &[&str] = &[
    "src/host/mod.rs",
    "src/host/gesture.rs",
    "src/host/virtual_layer.rs",
    "src/firmware.rs",
    "ui/Sources/AntiknobUI/Core/Models.swift",
    "ui/Sources/AntiknobUI/Core/LayerVariant.swift",
    "ui/Sources/AntiknobUI/Core/LedModes.swift",
    "ui/Sources/AntiknobUI/Core/Gesture.swift",
];

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).to_path_buf()
}

/// Copy the real model files into a fresh temp tree.
fn scratch(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("antiknob-parity-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    for rel in MODEL_FILES {
        let dst = dir.join(rel);
        if let Some(parent) = dst.parent() {
            std::fs::create_dir_all(parent).expect("scratch dirs");
        }
        std::fs::copy(repo_root().join(rel), &dst).expect("copy model file");
    }
    dir
}

/// One deliberate drift: an edit to one model file, and the finding id the
/// gate must print for it.
struct Drift {
    what: &'static str,
    target: &'static str,
    old: &'static str,
    new: &'static str,
    must_mention: &'static str,
}

const MODELS: &str = "ui/Sources/AntiknobUI/Core/Models.swift";

const DRIFTS: &[Drift] = &[
    // ── the four drifts that shipped ────────────────────────────────────
    Drift {
        what: "the app writes openURL",
        target: MODELS,
        old: r#"try c.encode("openUrl", forKey: .type)"#,
        new: r#"try c.encode("openURL", forKey: .type)"#,
        must_mention: "action-tags",
    },
    Drift {
        what: "the app writes bundleId",
        target: MODELS,
        old: "try c.encode(bundleId, forKey: .bundle_id)",
        new: "try c.encode(bundleId, forKey: .bundleId)",
        must_mention: "action-fields",
    },
    Drift {
        what: "the app writes delayMs",
        target: MODELS,
        old: "try c.encodeIfPresent(delayMs, forKey: .delay_ms)",
        new: "try c.encodeIfPresent(delayMs, forKey: .delayMs)",
        must_mention: "seqstep-keys",
    },
    Drift {
        what: "the app's LayerConfig has no variants key",
        target: MODELS,
        old: "        case variants\n",
        new: "",
        must_mention: "layer-keys",
    },
    // `Action`'s encoder delegates to `encode<Family>(into:)` helpers, and
    // the gate reads them with `encode(to:)`. Rename one so the extractor can
    // no longer see it and the tags it wrote go missing: that must be a red
    // run, never a quiet pass over half the encoder.
    Drift {
        what: "the target half of the encoder is unread",
        target: MODELS,
        old: "private func encodeTarget(into c:",
        new: "private func writeTarget(into c:",
        must_mention: "action-tags",
    },
    // ── the ways this gate was itself caught being blind ────────────────
    //
    // Each of these left the gate GREEN while a real disagreement existed.
    //
    // A declaration the extractor cannot find must FAIL, not pass. Renaming
    // `AuxKey` and leaving the regex unmatched produced a silent pass: a
    // report over an empty scope is indistinguishable from agreement.
    Drift {
        what: "AuxKey was renamed out from under the gate",
        target: "src/host/mod.rs",
        old: "pub enum AuxKey {",
        new: "pub enum AuxKeyRenamed {",
        must_mention: "EXTRACTOR FOUND NOTHING",
    },
    // `HostConfig`'s own top-level fields were compared by NOTHING: the arms
    // that existed only asked what the app could EXPRESS, which a wrong key
    // trivially can.
    Drift {
        what: "the app writes boundDeviceLayer",
        target: MODELS,
        old: "try c.encode(boundDeviceLayers, forKey: .boundDeviceLayers)",
        new: "try c.encode(boundDeviceLayers, forKey: .boundDeviceLayer)",
        must_mention: "config-keys-emitted",
    },
    // `case name, apps` declares TWO keys, and reading only the first made
    // `apps` look absent from the app's model -- a false drift. Removing it
    // is caught by the express/read arms; `variant-keys-emitted` stays green
    // because the encoder still writes `apps`.
    Drift {
        what: "the app's LayerVariant lost `apps`",
        target: "ui/Sources/AntiknobUI/Core/LayerVariant.swift",
        old: "        case name, apps\n",
        new: "        case name\n",
        must_mention: "variant-keys-accepted",
    },
    // ── the tables the app renders ──────────────────────────────────────
    Drift {
        what: "two LED modes swapped",
        target: "src/firmware.rs",
        old: r#""off", "red", "green", "ripple", "rainbow", "rgb""#,
        new: r#""off", "red", "green", "ripple", "rgb", "rainbow""#,
        must_mention: "led-modes",
    },
    Drift {
        what: "the vendor rainbow changed",
        target: "src/firmware.rs",
        old: "    (0xFF, 0x80, 0x30),\n",
        new: "    (0xFF, 0x80, 0x40),\n",
        must_mention: "vendor-rainbow",
    },
    Drift {
        what: "the app encodes an unknown aux key",
        target: MODELS,
        old: "    case mute\n",
        new: "    case mute\n    case eject\n",
        must_mention: "aux-keys",
    },
    Drift {
        what: "the daemon lost a gesture",
        target: "src/host/gesture.rs",
        old: "        Gesture::HoldTwistR,\n",
        new: "",
        must_mention: "gestures-count",
    },
];

/// Runs the gate script as `__main__` once per row in ONE interpreter, each
/// time from a fresh import of its helper modules, and prints a JSON list of
/// `[exit status, stderr]`. A status of `null` is a gate that died of an
/// exception, which is red without having detected anything.
const DRIVER: &str = r#"
import contextlib, io, json, os, pathlib, runpy, sys, traceback
gate, rows = sys.argv[1], json.load(sys.stdin)
out = []
for root, target, text in rows:
    os.environ.pop("ANTIKNOB_PARITY_ROOT", None)
    if root:
        os.environ["ANTIKNOB_PARITY_ROOT"] = root
    victim = pathlib.Path(root, target) if target else None
    kept = victim.read_bytes() if victim else b""
    if victim:
        victim.write_text(text, encoding="utf-8")
    for name in [n for n in sys.modules if n.startswith("_parity")]:
        del sys.modules[name]
    said = io.StringIO()
    status = 0
    with contextlib.redirect_stderr(said), contextlib.redirect_stdout(said):
        try:
            runpy.run_path(gate, run_name="__main__")
        except SystemExit as e:
            status = e.code or 0
        except Exception:
            traceback.print_exc()
            status = None
    if victim:
        victim.write_bytes(kept)
    out.append([status, said.getvalue()])
print(json.dumps(out))
"#;

/// Every drift is red and names its finding, on a copy that is green without
/// the edit; the real tree is green.
///
/// The green rows are what make the red ones attributable to the edit. The
/// first copy row runs before any drift and the last after all of them, so a
/// drift that leaked into the next row would show there.
#[test]
fn the_gate_names_every_drift_and_passes_the_real_tree() {
    let dir = scratch("drifts");
    let root = dir.to_str().expect("utf-8 temp dir");
    let mut rows = vec![("", "", String::new()), (root, "", String::new())];
    for d in DRIFTS {
        let text = std::fs::read_to_string(repo_root().join(d.target)).expect("read model file");
        assert!(
            text.contains(d.old),
            "the anchor for {:?} no longer exists in {}: {:?}. A calibration row whose \
             anchor has rotted passes for the wrong reason, so it refuses to run.",
            d.what,
            d.target,
            d.old
        );
        rows.push((root, d.target, text.replacen(d.old, d.new, 1)));
    }
    rows.push((root, "", String::new()));

    let sent = dir.join("rows.json");
    std::fs::write(&sent, serde_json::to_vec(&rows).expect("rows")).expect("write the rows");
    let out = command("python3", Terminal::Handover)
        .expect("resolve python3")
        .args(["-c", DRIVER])
        .arg(repo_root().join(GATE))
        .stdin(std::fs::File::open(&sent).expect("read the rows"))
        .stderr(std::process::Stdio::inherit())
        .output()
        .expect("python3 is required: the parity gate is written in it");
    assert!(out.status.success(), "the driver itself failed");
    let ran: Vec<(Option<i32>, String)> =
        serde_json::from_slice(&out.stdout).expect("one answer per row");
    assert_eq!(ran.len(), DRIFTS.len() + 3, "a row was not run");

    let (first, rest) = ran.split_at(2);
    let (reds, last) = rest.split_at(DRIFTS.len());
    for (status, text) in first.iter().chain(last) {
        assert_eq!(*status, Some(0), "red on an unmodified tree:\n{text}");
        assert!(text.contains("allowlist EMPTY"), "{text}");
    }
    for (d, (status, text)) in DRIFTS.iter().zip(reds) {
        assert_eq!(
            *status,
            Some(1),
            "{}: a gate that cannot go red is a rug, not a ratchet\n{text}",
            d.what
        );
        assert!(
            text.contains(d.must_mention),
            "{}: red without naming {:?}, so it may have failed for another reason\n{text}",
            d.what,
            d.must_mention
        );
    }
    let _ = std::fs::remove_dir_all(&dir);
}

// ── ratchet, not rug ───────────────────────────────────────────────────────

/// A stale allowlist entry FAILS.
///
/// An allowlist nobody prunes becomes a permanent exemption, and the class it
/// was added to police goes back to being unpoliced while the list still reads
/// like coverage. The entry is seeded by rewriting the shipped `ALLOWLIST`
/// literal in a COPY of the gate rather than by adding an env knob to the real
/// one: this is a property of the gate's logic, so the test runs the real
/// logic. It is also the one row run as a process of its own, so the exit
/// status a caller sees is the one the script returns.
#[test]
fn a_stale_allowlist_entry_fails() {
    let dir = scratch("allowlist");
    let gate_src = std::fs::read_to_string(repo_root().join(GATE)).expect("read the gate");
    let literal = "ALLOWLIST: dict[str, str] = {}";
    assert!(
        gate_src.contains(literal),
        "the gate's ALLOWLIST is no longer the empty literal this test rewrites, so the \
         stale-entry path is untested. Re-point the test; do not delete it."
    );
    let seeded = gate_src.replacen(
        literal,
        "ALLOWLIST: dict[str, str] = {\n    \"action-tags\": \"seeded by the calibration test\",\n}",
        1,
    );
    // The seeded copy needs its siblings too. The gate imports its helper
    // modules (`tools/_*.py`: `_parity_extract`, `_parity_display`) from its own
    // directory, so a copy in the scratch tree cannot resolve them unless they
    // are copied alongside — which is how they ship. EVERY helper, read from the
    // directory, so a new split cannot leave this copy short of one.
    for entry in std::fs::read_dir(repo_root().join("tools")).expect("list tools/") {
        let path = entry.expect("tools/ entry").path();
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or_default();
        if name.starts_with('_')
            && std::path::Path::new(name)
                .extension()
                .is_some_and(|e| e == "py")
        {
            std::fs::copy(&path, dir.join(name))
                .expect("copy a gate helper module beside the seeded gate");
        }
    }
    let seeded_path = dir.join("seeded_gate.py");
    std::fs::write(&seeded_path, seeded).expect("write the seeded gate");

    let out = command("python3", Terminal::Handover)
        .expect("resolve python3")
        .arg(&seeded_path)
        .env("ANTIKNOB_PARITY_ROOT", &dir)
        .output()
        .expect("run the seeded gate");
    let text = [out.stdout, out.stderr].map(|b| String::from_utf8_lossy(&b).into_owned());
    let text = text.concat();
    assert!(
        !out.status.success(),
        "an allowlist entry matching nothing passed, so this allowlist is a rug.\n{text}"
    );
    assert!(
        text.contains("stale allowlist"),
        "the seeded entry did not fail as stale:\n{text}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// Every model file the gate reads must exist and be non-trivially large.
///
/// A file that silently became empty or stubbed would leave the gate comparing
/// nothing — the same failure as an unfindable declaration, and harder to
/// notice because nothing is missing.
#[test]
fn the_gate_has_a_real_subject_on_both_sides() {
    for rel in MODEL_FILES {
        let path = repo_root().join(rel);
        let text = std::fs::read_to_string(&path)
            .unwrap_or_else(|e| panic!("{} is missing: {e}", path.display()));
        assert!(
            text.len() > 200,
            "{} is {len} bytes; the gate reads it for declarations, so an empty or stub \
             file means it is checking nothing",
            path.display(),
            len = text.len()
        );
    }
}
