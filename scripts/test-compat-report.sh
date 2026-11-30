#!/usr/bin/env bash
# Compatibility-report UI regression test.
#
# Runs the LibGUI browser under the SDE headless compositor, opens
# Help -> Report Website Issue..., fills the description, and asserts that the
# dialog opens a prefilled GitHub issue in a new tab.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
SDE_ROOT="${SDE_ROOT:-$ROOT/../serenity-desktop-environment}"
LIBGUI_WAYLAND_ROOT="${LIBGUI_WAYLAND_ROOT:-$ROOT/../libgui-wayland}"
SERENITY="${SERENITY:-$LIBGUI_WAYLAND_ROOT/serenity}"
LAGOM="${LAGOM:-$LIBGUI_WAYLAND_ROOT/build/lagom}"
COMP="$SDE_ROOT/build/WindowServer/WindowServer"
VI="$SDE_ROOT/build/input-test/virtual-input-test"

[[ -x "$ROOT/build/chrome/Ladybird" ]] || { echo "error: build the frontend first" >&2; exit 1; }
[[ -x "$ROOT/Build/release/libexec/LadybirdEngine" ]] || { echo "error: build the engine first" >&2; exit 1; }
[[ -x "$COMP" && -x "$VI" ]] || { echo "SKIP: SDE compositor or virtual input is missing"; exit 0; }

RUNTIME="$(mktemp -d "${TMPDIR:-/tmp}/ladybird-report-test.XXXXXX")"
chmod 700 "$RUNTIME"
export XDG_RUNTIME_DIR="${XDG_RUNTIME_DIR:-/run/user/$(id -u)}"
export SDE_STATE_DIR="$RUNTIME"
export SDE_SESSION_DIR="$RUNTIME/session"
mkdir -p "$SDE_SESSION_DIR/portal" "$RUNTIME/data" "$RUNTIME/config"
SOCK="ladybird-report-test-$$"

cleanup() {
    kill "${CHROME_PID:-}" "${COMP_PID:-}" 2>/dev/null || true
    wait "${CHROME_PID:-}" "${COMP_PID:-}" 2>/dev/null || true
    rm -rf "$RUNTIME"
}
trap cleanup EXIT

env -u WAYLAND_DISPLAY -u DISPLAY \
    WLR_BACKENDS=headless WLR_HEADLESS_OUTPUTS=1 \
    XDG_DATA_HOME="$RUNTIME/data" \
    XDG_CONFIG_HOME="$RUNTIME/config" \
    LIBWM_WM_PORTAL_PATH="$RUNTIME/wm" \
    SERENITY_RES_ROOT="$SERENITY/Base/res" \
    LD_LIBRARY_PATH="$LAGOM/lib" \
    "$COMP" -n "$SOCK" >"$RUNTIME/compositor.log" 2>&1 &
COMP_PID=$!
for _ in $(seq 1 100); do [[ -e "$XDG_RUNTIME_DIR/$SOCK" ]] && break; sleep 0.1; done

env -u LD_LIBRARY_PATH WAYLAND_DISPLAY="$SOCK" \
    XDG_DATA_HOME="$RUNTIME/data" \
    XDG_CONFIG_HOME="$RUNTIME/config" \
    SERENITY_RES_ROOT="$SERENITY/Base/res" \
    SDE_APP_BIN_DIR="$LAGOM/bin" \
    LADYBIRD_SOURCE_DIR="$ROOT" \
    LADYBIRD_ENGINE_HOST="$ROOT/Build/release/libexec/LadybirdEngine" \
    LADYBIRD_SDE_PROFILE="report-test-$$" \
    LADYBIRD_SDE_DISABLE_SESSION_RESTORE=1 \
    LADYBIRD_SDE_TEST_LOG_NAVIGATION=1 \
    "$ROOT/build/chrome/Ladybird" "https://example.com/" >"$RUNTIME/chrome.log" 2>&1 &
CHROME_PID=$!

for _ in $(seq 1 150); do
    grep -q 'toplevel mapped' "$RUNTIME/compositor.log" 2>/dev/null && break
    sleep 0.1
done
# Let the page load; Report Website Issue is only enabled for a loaded http(s) page.
sleep 8

click() {
    WAYLAND_DISPLAY="$SOCK" "$VI" --move "$1" "$2" --sleep 200 --button 0x110 press --sleep 60 --button 0x110 release --sleep 500 >/dev/null 2>&1
}
type_text() {
    local text="$1"
    local args=()
    local i ch code
    declare -A keys=([a]=30 [b]=48 [c]=46 [d]=32 [e]=18 [f]=33 [g]=34 [h]=35 [i]=23 [j]=36 [k]=37 [l]=38 [m]=50 [n]=49 [o]=24 [p]=25 [q]=16 [r]=19 [s]=31 [t]=20 [u]=22 [v]=47 [w]=17 [x]=45 [y]=21 [z]=44 [1]=2 [2]=3 [3]=4 [4]=5 [5]=6 [6]=7 [7]=8 [8]=9 [9]=10 [0]=11 [.]=52 [/]=53 [-]=12 [\ ]=57)
    for ((i = 0; i < ${#text}; i++)); do
        ch="${text:i:1}"
        code="${keys[$ch]:-}"
        [[ -n "$code" ]] || continue
        args+=(--key "$code" press --sleep 40 --key "$code" release --sleep 40)
    done
    WAYLAND_DISPLAY="$SOCK" "$VI" "${args[@]}" >/dev/null 2>&1
}

# Help -> Report Website Issue…, driven from the keyboard: where menu items land
# on screen depends on how the compositor places and scales the main window.
# Alt+H opens History (it shares H with Help), so move right twice. Click the
# tab strip first: the address bar holds the keyboard focus otherwise.
POSITION="$(grep -o "placed new window 'New Tab - Ladybird' at [0-9]*,[0-9]*" "$RUNTIME/compositor.log" | tail -1)"
WIN_X=100
WIN_Y=100
if [[ -n "$POSITION" ]]; then
    COORDS="${POSITION##* at }"
    WIN_Y="${COORDS##*,}"
    WIN_X="${COORDS%%,*}"
fi
MENU_ARGS=(--extent 1280 720 --move "$((WIN_X + 200))" "$((WIN_Y + 82))" --sleep 200 --button 0x110 press --sleep 60 --button 0x110 release --sleep 300
    --key 56 press --sleep 60 --key 35 press --sleep 60 --key 35 release --sleep 60 --key 56 release --sleep 600)
for _ in 1 2; do
    MENU_ARGS+=(--key 106 press --sleep 40 --key 106 release --sleep 60)
done
for _ in 1 2; do
    MENU_ARGS+=(--key 108 press --sleep 40 --key 108 release --sleep 60)
done
MENU_ARGS+=(--key 28 press --sleep 60 --key 28 release --sleep 600)
WAYLAND_DISPLAY="$SOCK" "$VI" "${MENU_ARGS[@]}" >/dev/null 2>&1 || true

for _ in $(seq 1 200); do
    grep -q "placed new window 'Report Website Issue" "$RUNTIME/compositor.log" 2>/dev/null && break
    sleep 0.1
done
sleep 1

# The dialog's placement is up to the compositor; click relative to it.
DIALOG_POS="$(grep -o "placed new window 'Report Website Issue[^']*' at [0-9]*,[0-9]*" "$RUNTIME/compositor.log" | tail -1)"
DX=106
DY=130
if [[ -n "$DIALOG_POS" ]]; then
    COORDS="${DIALOG_POS##* at }"
    DY="${COORDS##*,}"
    DX="${COORDS%%,*}"
fi

# Description field, then Open GitHub Issue.
click "$((DX + 294))" "$((DY + 170))"
type_text "broken page"
sleep 1
click "$((DX + 564))" "$((DY + 377))"

# The dialog opens a prefilled issue in a new tab; the issue itself is created
# on GitHub by the user.
for _ in $(seq 1 100); do
    grep -q 'url event tab=.*github\.com' "$RUNTIME/chrome.log" 2>/dev/null && break
    sleep 0.2
done
if grep -q 'url event tab=.*github\.com' "$RUNTIME/chrome.log"; then
    echo "  ok: Open GitHub Issue opens a prefilled issue tab"
else
    echo "  FAIL: no GitHub issue tab was opened"
    grep -viE 'fontconfig' "$RUNTIME/chrome.log" | tail -30
    exit 1
fi
if grep -qiE "VERIFICATION FAILED|ASSERTION FAILED|Segmentation fault|SIGSEGV" "$RUNTIME/chrome.log" "$RUNTIME/compositor.log"; then
    echo "  FAIL: a process faulted"
    exit 1
fi
echo "==> compatibility-report test PASSED"
