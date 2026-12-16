#!/usr/bin/env bash
# Layer 3: the checks that are genuinely local to this repo.
#
# NO `cargo test` here (CIP.ANTIKNOB, 2026-11-29). It was added when the house
# rust gate ran fmt/clippy/lints but not the suite, which is how an intermittent
# SIGTRAP in the daemon's socket path (hidapi off its thread) survived green
# pushes. Since `.gatesrc` set GOH_COV_FLOOR_RUST, goh's rust_gate.sh (layer 1)
# runs every lib, bin and test target in its coverage step -- instrumented, or
# plain when the measurement is reused or a land asks (GOH_RUST_COVERAGE=plain)
# -- so this second, uninstrumented build and run was 39.8 s of a 151 s gate
# (load 17-23 on 16 cores) for no new verdict. tests/gate_runs_suite_once.rs
# pins it: no suite re-run here, the floor set, and no example or bench target
# that only `--all-targets` would reach.
#
# NO `cargo audit` here (GOH.AUDITONCE, 2026-11-17): goh's rust_gate.sh
# (layer 1, tools/gate.sh) already audits this repo's Cargo.lock through
# goh's advisory-db wrapper, with the deny list on its command line, this
# repo's `.cargo/audit.toml` ignore ratchet, and goh's shared advisory
# rulings. A second, raw audit here judged the same lock without the shared
# rulings and refused the v0.130.0 pin push on RUSTSEC-2026-0543 (chrono via
# rmcp), which the gate's own audit had passed.
set -euo pipefail
GOH="${GOH_DIR:-${GOH:-$HOME/.local/share/goh/root}}"
# bash >= 5, never Apple's 3.2 (goh lib/bash5.sh): re-execs under one, or dies naming the fix.
# shellcheck source=/dev/null
. "$GOH/lib/bash5.sh" || exit; goh_bash5 "$@"
# shellcheck source=/dev/null
. "$GOH/tui/lib.sh"

here="${BASH_SOURCE[0]%/*}"; [[ "${here}" != "${BASH_SOURCE[0]}" ]] || here=.
cd "${here}/.."

section "repo gates"

info "Swift and the daemon agree on the host.json model"
# A PYTHON gate, and the first one this repo had. The class is real and
# measured: the app's `Action`/`LayerConfig` and the daemon's
# `HostAction`/`HostLayer` are two implementations of one JSON schema in two
# languages, and they had drifted in four places — two of which made a
# GUI-written host.json undecodable, so `load_json` silently replaced the
# user's configuration with the defaults.
#
# It lives in `tools/` and runs from here rather than from the shared
# `structural.sh` because it knows about THIS repo's two model files. Its own
# calibration is `tests/swift_rust_parity_gate_calibration.rs`, which
# re-introduces each drift and requires this script to go red and say why.
if python3 tools/check_swift_rust_model_parity.py; then
    ok "Swift/Rust model parity"
else
    die "the Swift app and the daemon disagree about host.json (the daemon is ground truth)"
fi

info "status lines print through the house TUI"
# No seed: antiknob's 113 hand-rolled markers were all converted, so a
# reintroduced `[ ==> ]` / `[ Ok  ]` or a raw colour escape is a finding, not a
# ratchet entry. The scan judges its own floor (GOH_STATUS_MARKERS_MIN_FILES).
if "$GOH/gates/goh.sh" status-markers; then
    ok "no hand-rolled status markers"
else
    die "a status line bypasses the house TUI: print through tui/lib.sh or goh_tui (Rust)"
fi

ok "all repo gates passed"
