#!/usr/bin/env bash
# Installs Shutproof for the current user. No sudo needed.
#   ./install.sh              install or update
#   ./install.sh --uninstall  remove everything
# In a release download this uses the included programs; in the source it builds them.
set -euo pipefail
cd "$(dirname "$0")"
id=io.github.shohagranasuvo.Shutproof
bin="$HOME/.local/bin/shutproof"
data="${XDG_DATA_HOME:-$HOME/.local/share}"
config="${XDG_CONFIG_HOME:-$HOME/.config}"
desktop="$data/applications/$id.desktop"
icon="$data/icons/hicolor/scalable/apps/$id.svg"
unit="$config/systemd/user/shutproof.service"
window=shutproof-windo # Linux keeps only 15 letters of a program's name

if [[ "${1:-}" == "--uninstall" ]]; then
  systemctl --user disable --now shutproof.service || true
  pkill -u "$UID" -x "$window" || true
  rm -f "$bin" "$bin-window" "$desktop" "$icon" "$unit" "$config/shutproof/settings"
  systemctl --user daemon-reload
  echo "Shutproof removed."
  exit
fi

if [[ -x bin/shutproof ]]; then
  built=bin files=share
else
  packaging/linux/sysroot.sh
  cargo build --release -p shutproof-linux
  built=target/release files=packaging/linux
fi
missing="$(ldd "$built/shutproof-window" | awk '/not found/ {print $1}')"
if [[ -n "$missing" ]]; then
  echo "Missing system libraries: $missing" >&2
  echo "Install GTK 4.14+ and libadwaita 1.5+ (Ubuntu: sudo apt install libadwaita-1-0)." >&2
  exit 1
fi
install -Dm755 "$built/shutproof" "$bin"
install -Dm755 "$built/shutproof-window" "$bin-window"
install -Dm644 assets/icon.svg "$icon"
mkdir -p "$(dirname "$desktop")" "$(dirname "$unit")"
sed "s|@BIN@|$bin|" "$files/$id.desktop" > "$desktop"
sed "s|@BIN@|$bin|" "$files/shutproof.service" > "$unit"
update-desktop-database "$(dirname "$desktop")" 2>/dev/null || true
if [[ -e "$data/icons/hicolor/icon-theme.cache" ]]; then gtk-update-icon-cache -qtf "$data/icons/hicolor" || true; fi
systemctl --user daemon-reload
systemctl --user enable shutproof.service
# If the lid is closed right now, the short gap of a restart would put the laptop to sleep.
systemd-inhibit --what=sleep:handle-lid-switch --who=Shutproof --why="Updating" \
  sh -c 'systemctl --user restart shutproof.service && sleep 3' ||
  systemctl --user restart shutproof.service
# An open window is still the old version, and the app icon would only bring that one back.
if pkill -u "$UID" -x "$window"; then
  sleep 1
  systemd-run --user --quiet --collect "$bin-window" || true
fi
echo "Shutproof is installed and running. Open it from your apps."
