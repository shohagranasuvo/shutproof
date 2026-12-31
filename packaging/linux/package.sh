#!/usr/bin/env bash
# Makes the .deb and .tar.gz in ./dist from target/release. Usage: package.sh <version>
set -euo pipefail
cd "$(dirname "$0")/../.."
version="$1" id=io.github.shohagranasuvo.Shutproof here=packaging/linux
mkdir -p dist
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT

# --- .tar.gz for any distribution
tree="$work/shutproof-$version-linux-x86_64"
install -Dm755 -t "$tree/bin" target/release/shutproof target/release/shutproof-window
install -Dm644 -t "$tree/share" "$here/$id.desktop" "$here/shutproof.service"
install -Dm644 -t "$tree/assets" assets/icon.svg
install -m644 -t "$tree" README.md LICENSE
install -m755 -t "$tree" install.sh
tar czf "dist/$(basename "$tree").tar.gz" -C "$work" --owner=0 --group=0 "$(basename "$tree")"

# --- .deb for Ubuntu and Debian
deb="$work/deb"
install -Dm755 -t "$deb/usr/bin" target/release/shutproof target/release/shutproof-window
install -Dm644 assets/icon.svg "$deb/usr/share/icons/hicolor/scalable/apps/$id.svg"
install -Dm644 LICENSE "$deb/usr/share/doc/shutproof/copyright"
mkdir -p "$deb/usr/share/applications" "$deb/usr/lib/systemd/user" "$deb/DEBIAN"
sed "s|@BIN@|/usr/bin/shutproof|" "$here/$id.desktop" > "$deb/usr/share/applications/$id.desktop"
sed "s|@BIN@|/usr/bin/shutproof|" "$here/shutproof.service" > "$deb/usr/lib/systemd/user/shutproof.service"
cat > "$deb/DEBIAN/control" <<CONTROL
Package: shutproof
Version: $version
Architecture: amd64
Maintainer: Shohag Rana <94190576+shohagranasuvo@users.noreply.github.com>
Installed-Size: $(du -sk "$deb/usr" | cut -f1)
Depends: libc6 (>= 2.39), libgtk-4-1 (>= 4.14), libadwaita-1-0 (>= 1.5), systemd
Recommends: power-profiles-daemon
Section: utils
Priority: optional
Homepage: https://github.com/shohagranasuvo/shutproof
Description: Keep your laptop working with the lid closed
 Shut the lid and your terminals, builds, downloads and AI agents such as
 Claude Code keep running. Shows every AI tool that is running, has a timer,
 lowers the power when the laptop gets hot and lets it sleep on low battery.
CONTROL
cat > "$deb/DEBIAN/postinst" <<'POST'
#!/bin/sh
set -e
if [ "$1" = configure ]; then
  # Start at login for every user; opening the app also starts it right away.
  systemctl --global enable shutproof.service >/dev/null 2>&1 || true
fi
POST
cat > "$deb/DEBIAN/prerm" <<'PRE'
#!/bin/sh
set -e
if [ "$1" = remove ]; then
  systemctl --global disable shutproof.service >/dev/null 2>&1 || true
  pkill -TERM -x shutproof || true
fi
PRE
chmod 755 "$deb/DEBIAN/postinst" "$deb/DEBIAN/prerm" "$deb"
dpkg-deb --root-owner-group --build "$deb" "dist/shutproof_${version}_amd64.deb"
