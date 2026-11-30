#!/usr/bin/env bash
# Measure the frontend's tabs-menu rebuild work at startup with many tabs.
set -uo pipefail
ROOT=/home/jmalcolm/Projects/ladybird-sde
SDE_ROOT=$ROOT/../serenity-desktop-environment
LAGOM=$ROOT/../libgui-wayland/build/lagom
SERENITY=$ROOT/../libgui-wayland/serenity
COMP=$SDE_ROOT/build/WindowServer/WindowServer
W=$(mktemp -d /tmp/ladybird-perf.XXXXXX)
SOCK=ladybird-perf-$$
mkdir -p "$W/data" "$W/config" "$W/session/portal" "$W/rt"
export XDG_RUNTIME_DIR="$W/rt"

env -u WAYLAND_DISPLAY -u DISPLAY WLR_BACKENDS=headless WLR_HEADLESS_OUTPUTS=1 \
    LIBWM_WM_PORTAL_PATH="$W/wm" SERENITY_RES_ROOT="$SERENITY/Base/res" \
    LD_LIBRARY_PATH="$LAGOM/lib" "$COMP" -n "$SOCK" >"$W/comp.log" 2>&1 &
COMP_PID=$!
for _ in $(seq 1 100); do [[ -e "$XDG_RUNTIME_DIR/$SOCK" ]] && break; sleep 0.1; done

URLS=()
for _ in $(seq 1 "${TABS:-40}"); do URLS+=("about:blank"); done

START=$(date +%s%N)
env -u LD_LIBRARY_PATH WAYLAND_DISPLAY="$SOCK" XDG_RUNTIME_DIR="$XDG_RUNTIME_DIR" \
    XDG_DATA_HOME="$W/data" XDG_CONFIG_HOME="$W/config" \
    SERENITY_RES_ROOT="$SERENITY/Base/res" SDE_APP_BIN_DIR="$LAGOM/bin" \
    LADYBIRD_SOURCE_DIR="$ROOT" LADYBIRD_ENGINE_HOST="$ROOT/Build/release/libexec/LadybirdEngine" \
    LADYBIRD_SDE_PROFILE="perf-$$" LADYBIRD_SDE_DISABLE_SESSION_RESTORE=1 \
    LADYBIRD_SDE_PERF=1 LIBWM_TRACE=1 \
    "$ROOT/build/chrome/Ladybird" "${URLS[@]}" >"$W/chrome.log" 2>&1 &
CHROME_PID=$!

for _ in $(seq 1 400); do
    grep -q "toplevel mapped" "$W/comp.log" 2>/dev/null && break
    sleep 0.05
done
MAP_NS=$(date +%s%N)
sleep 6
END_NS=$(date +%s%N)
kill "$CHROME_PID" 2>/dev/null
wait "$CHROME_PID" 2>/dev/null
kill "$COMP_PID" 2>/dev/null

COUNT=$(grep -c 'perf: rebuild_tabs_menu' "$W/chrome.log")
TOTAL=$(grep -o 'perf: rebuild_tabs_menu #[0-9]* [0-9]*' "$W/chrome.log" | awk '{s+=$4} END {print s+0}')
MAX=$(grep -o 'perf: rebuild_tabs_menu #[0-9]* [0-9]*' "$W/chrome.log" | awk '{if ($4>m) m=$4} END {print m+0}')
echo "tabs=${TABS:-40} window_ms=$(( (MAP_NS-START)/1000000 )) run_ms=$(( (END_NS-START)/1000000 ))"
echo "rebuild_tabs_menu: calls=$COUNT total_us=$TOTAL max_us=$MAX"
if [[ "${KEEP:-0}" == 1 ]]; then echo "kept $W"; else rm -rf "$W"; fi
