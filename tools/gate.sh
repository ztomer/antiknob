#!/usr/bin/env bash
# Per-repo gate entry point. Declares which toolchains this repo contains and
# delegates; it holds no gate logic of its own.
#   --staged : pre-commit scope (fast) — layer 1 only
#   --full   : pre-push scope — every layer
set -euo pipefail
GOH="${GOH_DIR:-${GOH:-$HOME/.local/share/goh/root}}"
# bash >= 5, never Apple's 3.2 (goh lib/bash5.sh): re-execs under one, or dies naming the fix.
# shellcheck source=/dev/null
. "$GOH/lib/bash5.sh" || exit; goh_bash5 "$@"

# Informational flags never reach the gates below.
case "${1:-}" in
  -h|--help)
    echo "usage: gate.sh [--staged | --full | --doctor [repo] | --help]"
    exit 0 ;;
  --doctor)  exec bash "$GOH/gates/doctor.sh" "${2:-$PWD}" ;;
esac

"$GOH/gates/structural.sh" "$@"

case "${1:-}" in
  --full)
    # Add per-language layers for what this repo actually contains:
    #
    # The lockfile is an INPUT to the gate, never an OUTPUT. rust_gate.sh
    # (gates_of_heck >= v0.20.0) resolves `cargo metadata --locked` first,
    # passes --locked to every resolving cargo call and fails if any step
    # rewrote Cargo.lock; our own steps pass --locked themselves. That made
    # this repo's tools/lock_guard.sh redundant, and it was retired
    # 2026-10-06 after the upstream gate was shown refusing a lock-changing
    # manifest edit with the lockfile left untouched.
    "$GOH/gates/rust_gate.sh"  .
    #   "$GOH/gates/py_gate.sh"    .
    # Ruff check + format + noqa parity over EVERY tracked .py (tools/ helpers have no pytest
    # suite, so py_gate.sh never reads them; a ruff bump's new verdicts would go unread).
    "$GOH/gates/py_staged.sh" --all .
    # The Swift half is its own SPM package under ui/, with its own .gatesrc.
    "$GOH/gates/swift_gate.sh" ./ui
    # Layer 3: genuinely local checks (the suite and the audit are layer 1's).
    ./tools/repo_gates.sh
    ;;
esac
