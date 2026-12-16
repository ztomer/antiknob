#!/usr/bin/env bash
# Photograph the settings window OFFSCREEN: every tab, light and dark.
#
#   tools/capture_ui.sh [output-dir]      # default "$GOH_CAPTURE_OUT"
#
# This is antiknob's GOH_CAPTURE (.gatesrc; goh GOH.CAPTUREDECLARED). It
# builds the Swift package and runs `Antiknob --capture DIR`, which draws
# each tab into a window that is never ordered on screen and composites its
# layers in-process (ui/Sources/AntiknobUI/UICapture.swift, LayerSnapshot.swift),
# and the menu-bar menu as menu-light/menu-dark (MenuCapture.swift). No Screen Recording,
# no desktop takeover, no daemon: every frame is drawn over an in-memory
# fixture config, never the owner's host.json, and nothing reaches a knob.
#
# WHAT IT DOES NOT SHOW: the menu's own window (an NSMenu draws only while it
# tracks on screen); its items are the real menu's, its row chrome is drawn.
set -euo pipefail
GOH="${GOH_DIR:-${GOH:-$HOME/.local/share/goh/root}}"
# bash >= 5, never Apple's 3.2 (goh lib/bash5.sh): re-execs under one, or dies naming the fix.
# shellcheck source=/dev/null
. "$GOH/lib/bash5.sh" || exit; goh_bash5 "$@"
# shellcheck source=/dev/null # goh's tui/lib.sh: outside this repo; gates_of_heck lints it
. "$GOH/tui/lib.sh"

here="${BASH_SOURCE[0]%/*}"; [[ "${here}" != "${BASH_SOURCE[0]}" ]] || here=.
cd "${here}/.."; root="$PWD"; cd "$OLDPWD"   # [output-dir] is relative to the caller
out="${1:-${GOH_CAPTURE_OUT:-}}"
[[ -n "$out" ]] || die "name an output directory (or set GOH_CAPTURE_OUT)"

info "building the settings UI"
swift build --package-path "$root/ui" --product Antiknob >/dev/null
bin="$(swift build --package-path "$root/ui" --show-bin-path)/Antiknob"

mkdir -p "$out"
"$bin" --capture "$out" </dev/null
ok "captured $(find "$out" -maxdepth 1 -name '*.png' | wc -l | tr -d ' ') frames into $out"
