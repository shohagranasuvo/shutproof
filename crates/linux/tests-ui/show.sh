#!/usr/bin/env bash
# Shows the window in a browser at http://127.0.0.1:<8080+display> with fake data.
# Usage: show.sh <display> <light|dark> '<snapshot tuple>'
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
export GDK_BACKEND=broadway BROADWAY_DISPLAY=":$1" GSK_RENDERER=broadway GTK_A11Y=none
[[ "$2" == dark ]] && export ADW_DEBUG_COLOR_SCHEME=prefer-dark || export ADW_DEBUG_COLOR_SCHEME=prefer-light
gtk4-broadwayd --address 127.0.0.1 ":$1" &
trap 'kill $(jobs -p) 2>/dev/null' EXIT
sleep 1
dbus-run-session -- bash -c 'python3 "$0/fake_daemon.py" "$1" & sleep 1; "$0/../../../target/debug/shutproof-window"; kill %1' "$here" "$3"
