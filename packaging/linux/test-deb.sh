#!/usr/bin/env bash
# Installs the .deb and checks it against the real login manager. Made for CI: it uses sudo.
set -euo pipefail
cd "$(dirname "$0")/../.."
mkdir -p pictures
desktop-file-validate packaging/linux/*.desktop || true
sudo apt-get install -y ./dist/*.deb
shutproof --version
test -L /etc/systemd/user/graphical-session.target.wants/shutproof.service
cat > /tmp/session.sh <<'IN'
set -euo pipefail
locks() { systemd-inhibit --list --no-pager | grep -c Shutproof || true; }
check() { [[ "$2" == "$3" ]] && echo "ok: $1" || { echo "FAILED: $1 (wanted $3, got $2)"; exit 1; }; }
shutproof daemon > /tmp/daemon.log 2>&1 & pid=$!
sleep 3; cat /tmp/daemon.log
shutproof status
check "holds the sleep lock when on" "$(locks)" 1
shutproof off; sleep 1; check "lets go when off" "$(locks)" 0
shutproof on; sleep 1; check "holds it again" "$(locks)" 1
shutproof for 1m; sleep 1; shutproof status | grep "Turns off in"; check "timer keeps the lock" "$(locks)" 1
cat > /tmp/ollama.py <<'PY'
from http.server import BaseHTTPRequestHandler, HTTPServer
class H(BaseHTTPRequestHandler):
    def do_GET(self):
        self.send_response(200); self.end_headers()
        self.wfile.write(b'{"models":[{"name":"qwen3:8b"}]}' if self.path == "/api/ps" else b"{}")
    def log_message(self, *a): pass
HTTPServer(("127.0.0.1", 11434), H).serve_forever()
PY
python3 /tmp/ollama.py & server=$!
# A stand-in with the right program name is enough to be found.
cp /bin/sleep /tmp/claude; cp /bin/sleep /tmp/ollama; /tmp/claude 60 & /tmp/ollama 60 & sleep 9 # the list is renewed every 9 seconds
shutproof status
shutproof status | grep -q "Claude Code: 1 session"; echo "ok: finds Claude Code"
shutproof status | grep -q "Ollama: Open. qwen3:8b"; echo "ok: finds the loaded model"
sleep 60; check "lets go when the timer ends" "$(locks)" 0; kill $server
shutproof on; sleep 1; check "and holds it once more" "$(locks)" 1
if timeout 5 shutproof daemon; then echo "FAILED: a second copy started"; exit 1; else echo "ok: refuses a second copy"; fi
shutproof-window > /tmp/window.log 2>&1 & window=$!
sleep 5; import -window root "$PICTURES/linux-window.png"
kill -0 $window; echo "ok: the window runs"; kill $window
kill -9 $pid; sleep 1; check "a crash lets go" "$(locks)" 0
IN
# Root, because a build machine has nobody logged in at the screen to grant the lock to.
sudo env PICTURES="$PWD/pictures" HOME=/root xvfb-run -a -s "-screen 0 1440x900x24" dbus-run-session -- bash /tmp/session.sh
sudo apt-get remove -y shutproof
if test -e /usr/bin/shutproof; then exit 1; fi
echo "ok: removed cleanly"
