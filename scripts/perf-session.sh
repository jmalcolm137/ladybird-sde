#!/usr/bin/env bash
# Exercise the LibGUI frontend on local pages and report slow engine events,
# slow IPC writes, and slow tabs-menu rebuilds (LADYBIRD_SDE_PERF).
set -uo pipefail
ROOT=/home/jmalcolm/Projects/ladybird-sde
SDE_ROOT=$ROOT/../serenity-desktop-environment
LAGOM=$ROOT/../libgui-wayland/build/lagom
SERENITY=$ROOT/../libgui-wayland/serenity
COMP=$SDE_ROOT/build/WindowServer/WindowServer
VI=$SDE_ROOT/build/input-test/virtual-input-test
W=$(mktemp -d /tmp/ladybird-perfrun.XXXXXX)
SOCK=ladybird-perfrun-$$
mkdir -p "$W/data" "$W/config" "$W/session/portal" "$W/rt" "$W/site"
export XDG_RUNTIME_DIR="$W/rt"

# A page with enough nodes and animation to keep the engine rendering.
{
    echo '<!doctype html><title>Heavy</title><style>'
    echo '.a{width:8px;height:8px;background:#456;display:inline-block;margin:1px;animation:p 2s infinite alternate}'
    echo '@keyframes p{from{opacity:.3}to{opacity:1}}'
    echo '</style><body>'
    for i in $(seq 1 4000); do echo -n '<div class=a></div>'; done
    echo '<script>let n=0;setInterval(()=>{document.title="Heavy "+(++n)},250)</script></body>'
} >"$W/site/heavy.html"
echo '<!doctype html><title>Plain</title><h1>Plain</h1>' >"$W/site/plain.html"

cat >"$W/server.py" <<'PY'
import http.server, socketserver, sys
class H(http.server.SimpleHTTPRequestHandler):
    def __init__(self, *a, **k): super().__init__(*a, directory=sys.argv[2], **k)
    def log_message(self, *a): pass
with socketserver.ThreadingTCPServer(("127.0.0.1", 0), H) as s:
    open(sys.argv[1], "w").write(str(s.server_address[1])); s.serve_forever()
PY
python3 "$W/server.py" "$W/port" "$W/site" >"$W/server.out" 2>&1 &
SRV_PID=$!
for _ in $(seq 1 100); do [[ -s "$W/port" ]] && break; sleep 0.1; done
PORT=$(cat "$W/port")
BASE="http://127.0.0.1:$PORT"

env -u WAYLAND_DISPLAY -u DISPLAY WLR_BACKENDS=headless WLR_HEADLESS_OUTPUTS=1 \
    LIBWM_WM_PORTAL_PATH="$W/wm" SERENITY_RES_ROOT="$SERENITY/Base/res" \
    LD_LIBRARY_PATH="$LAGOM/lib" "$COMP" -n "$SOCK" >"$W/comp.log" 2>&1 &
COMP_PID=$!
for _ in $(seq 1 100); do [[ -e "$XDG_RUNTIME_DIR/$SOCK" ]] && break; sleep 0.1; done

env -u LD_LIBRARY_PATH WAYLAND_DISPLAY="$SOCK" XDG_RUNTIME_DIR="$XDG_RUNTIME_DIR" \
    XDG_DATA_HOME="$W/data" XDG_CONFIG_HOME="$W/config" \
    SERENITY_RES_ROOT="$SERENITY/Base/res" SDE_APP_BIN_DIR="$LAGOM/bin" \
    LADYBIRD_SOURCE_DIR="$ROOT" LADYBIRD_ENGINE_HOST="$ROOT/Build/release/libexec/LadybirdEngine" \
    LADYBIRD_SDE_PROFILE="perfrun-$$" LADYBIRD_SDE_DISABLE_SESSION_RESTORE=1 \
    LADYBIRD_SDE_PERF=1 \
    "$ROOT/build/chrome/Ladybird" "$BASE/heavy.html" "$BASE/plain.html" >"$W/chrome.log" 2>&1 &
CHROME_PID=$!
sleep 8

POS=$(grep -o "placed new window '[^']*' at [0-9]*,[0-9]*" "$W/comp.log" | tail -1)
WIN_X=100; WIN_Y=100
if [[ -n "$POS" ]]; then C="${POS##* at }"; WIN_Y="${C##*,}"; WIN_X="${C%%,*}"; fi

# Switch tabs a few times (Ctrl+PageDown / Ctrl+PageUp).
for _ in 1 2 3 4; do
    env WAYLAND_DISPLAY="$SOCK" XDG_RUNTIME_DIR="$XDG_RUNTIME_DIR" "$VI" \
        --move "$((WIN_X + 400))" "$((WIN_Y + 200))" --sleep 80 \
        --key 29 press --sleep 30 --key 117 press --sleep 30 --key 117 release --sleep 30 --key 29 release --sleep 400 >/dev/null 2>&1
done
# Return to the heavy tab and scroll it (wheel).
for _ in 1 2 3 4 5; do
    env WAYLAND_DISPLAY="$SOCK" XDG_RUNTIME_DIR="$XDG_RUNTIME_DIR" "$VI" \
        --move "$((WIN_X + 400))" "$((WIN_Y + 260))" --sleep 40 --wheel 0 -120 --sleep 120 >/dev/null 2>&1
done
sleep 4

kill "$CHROME_PID" 2>/dev/null
wait "$CHROME_PID" 2>/dev/null
kill "$COMP_PID" "$SRV_PID" 2>/dev/null

echo "--- slow events/writes/rebuilds ---"
grep -E 'perf: (slow|rebuild)' "$W/chrome.log" | sort -t' ' -k4 -n | tail -12
echo "counts: slow-events=$(grep -c 'perf: slow engine event' "$W/chrome.log") slow-writes=$(grep -c 'perf: slow engine write' "$W/chrome.log") rebuilds=$(grep -c 'perf: rebuild_tabs_menu' "$W/chrome.log")"
echo "kept $W"
