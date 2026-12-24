#!/usr/bin/env bash
# Invoked only by the disposable CI xvfb-run wrapper, never on a real desktop.
set -euo pipefail
umask 077
fixture="$1"
test -n "${DISPLAY:-}"
test -n "${XAUTHORITY:-}"
test -d "$fixture"
desktop_pid=""
vnc_pid=""
cleanup() {
  for pid in "$vnc_pid" "$desktop_pid"; do
    if [ -n "$pid" ]; then kill "$pid" 2>/dev/null || true; wait "$pid" 2>/dev/null || true; fi
  done
  rm -f "$fixture/vnc-passwd"
}
trap cleanup EXIT
export E2E_VNC_DESKTOP=1
export E2E_VNC_FIXTURE="$fixture"
export E2E_VNC_PASSWORD="$(openssl rand -hex 4)"
echo "::add-mask::$E2E_VNC_PASSWORD"
# x11vnc's legacy password is at most eight characters; this is an
# ephemeral fixture, never an example of a production password policy.
x11vnc -storepasswd "$E2E_VNC_PASSWORD" "$fixture/vnc-passwd" > "$fixture/vnc-password.log" 2>&1
chmod 600 "$fixture/vnc-passwd"
export E2E_VNC_PORT="$(python3 - <<'PY'
import socket
for port in range(5900, 6000):
    with socket.socket() as sock:
        try:
            sock.bind(("127.0.0.1", port))
        except OSError:
            continue
        print(port)
        break
else:
    raise SystemExit("No free loopback VNC port")
PY
)"
[[ "$E2E_VNC_PORT" =~ ^59[0-9][0-9]$ ]]
/usr/bin/python3 scripts/rust-vnc-desktop-fixture.py "$fixture/desktop.ready" > "$fixture/desktop.log" 2>&1 &
desktop_pid=$!
for attempt in $(seq 1 50); do
  if [ -s "$fixture/desktop.ready" ]; then break; fi
  kill -0 "$desktop_pid"
  sleep 0.2
done
test -s "$fixture/desktop.ready"
x11vnc -display "$DISPLAY" -localhost -no6 -rfbport "$E2E_VNC_PORT" \
  -rfbauth "$fixture/vnc-passwd" -forever -shared -noxdamage \
  > "$fixture/x11vnc.log" 2>&1 &
vnc_pid=$!
# Check the specific listener without connecting (no synthetic failed auth).
ready=0
for attempt in $(seq 1 50); do
  kill -0 "$desktop_pid" "$vnc_pid"
  if ss -H -ltn "sport = :$E2E_VNC_PORT" | awk -v p="$E2E_VNC_PORT" '$4 == "127.0.0.1:" p {found=1} END {exit !found}'; then
    ready=1
    break
  fi
  sleep 0.2
done
test "$ready" = 1
# Fail if any listener on the selected port is not IPv4/IPv6 loopback.
ss -H -ltn "sport = :$E2E_VNC_PORT" | awk -v p="$E2E_VNC_PORT" '$4 != "127.0.0.1:" p && $4 != "[::1]:" p {bad=1} END {exit bad}'
timeout 180s node scripts/rust-vnc-browser-e2e.mjs
kill -0 "$desktop_pid" "$vnc_pid"
