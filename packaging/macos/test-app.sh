#!/usr/bin/env bash
# Installs from the .dmg and checks the real power setting. Made for CI: it uses sudo.
set -euo pipefail
cd "$(dirname "$0")/../.."
mkdir -p pictures
check() { if [[ "$2" == "$3" ]]; then echo "ok: $1"; else echo "FAILED: $1 (wanted '$3', got '$2')"; exit 1; fi; }
disabled() { pmset -g | awk '/SleepDisabled/ {print $2}' | grep . || echo 0; }
running() { pgrep -x Shutproof | wc -l | tr -d ' '; }

hdiutil attach dist/*.dmg -mountpoint /tmp/dmg -nobrowse -quiet
cp -R /tmp/dmg/Shutproof.app /Applications/
hdiutil detach /tmp/dmg -quiet
exe=/Applications/Shutproof.app/Contents/MacOS/Shutproof
check "universal app" "$(lipo -archs "$exe")" "x86_64 arm64"
"$exe" --version
"$exe" --self-test
check "self-test leaves sleep alone" "$(disabled)" 0

open /Applications/Shutproof.app
sleep 12
check "running" "$(running)" 1
check "sleep is switched off" "$(disabled)" 1
check "idle sleep is stopped too" "$(pgrep -x caffeinate | wc -l | tr -d ' ')" 1
screencapture -x pictures/macos-window.png || echo "no permission for a picture"
test -f ~/Library/LaunchAgents/Shutproof.plist && echo "ok: starts at login"
ps -o rss=,time= -p "$(pgrep -x Shutproof)"

pkill -9 -x Shutproof; sleep 3
check "caffeinate ends with a crash" "$(pgrep -x caffeinate | wc -l | tr -d ' ')" 0
check "a crash leaves sleep off" "$(disabled)" 1
"$exe" --restore
check "and restore puts it back" "$(disabled)" 0
