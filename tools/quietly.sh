#!/usr/bin/env bash
# Sourced by release.sh. quietly CMD...: run a step whose output matters only
# when it fails, show all of it then, and return the step's own status.
quietly() {
  local said status=0
  said="$("$@" 2>&1)" || status=$?
  if [ "${status}" -ne 0 ]; then printf '%s\n' "${said}" >&2; fi
  return "${status}"
}
