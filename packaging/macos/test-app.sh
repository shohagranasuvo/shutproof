#!/usr/bin/env bash
# Installs from the .dmg and checks the real power setting. Made for CI: it uses sudo.
set -euo pipefail
cd "$(dirname "$0")/../.."
mkdir -p pictures
check() { if [[ "$2" == "$3" ]]; then echo "ok: $1"; else echo "FAILED: $1 (wanted '$3', got '$2')"; exit 1; fi; }
disabled() { pmset -g | awk '/SleepDisabled/ {print $2}' | grep . || echo 0; }
# How many normal windows of ours are on the screen (the menu bar icon is on another layer).
cat > /tmp/windows.swift <<'SWIFT'
import CoreGraphics
let all = CGWindowListCopyWindowInfo([.optionOnScreenOnly], kCGNullWindowID) as? [[String: Any]] ?? []
print(all.filter { $0["kCGWindowOwnerName"] as? String == "Shutproof" && $0["kCGWindowLayer"] as? Int == 0 }.count)
SWIFT
swiftc -o /tmp/windows /tmp/windows.swift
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
check "window is open" "$(/tmp/windows)" 1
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

open /Applications/Shutproof.app --args --background
sleep 8
check "runs at login" "$(running)" 1
check "starts hidden at login" "$(/tmp/windows)" 0
check "and protects" "$(disabled)" 1
open -n /Applications/Shutproof.app
sleep 5
check "opening it again does not start a second copy" "$(running)" 1
check "opening it again shows the window" "$(/tmp/windows)" 1
pkill -9 -x Shutproof; sleep 2
"$exe" --restore
check "sleep works again at the end" "$(disabled)" 0
