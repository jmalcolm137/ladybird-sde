# Ladybird for the Serenity Desktop Environment

A **LibGUI** frontend for the current Ladybird browser. The web engine is the
real Ladybird checkout from `LadybirdBrowser/ladybird`; only the chrome is
replaced. The result is a normal Serenity Desktop Environment application built
against the same LibGUI-for-Wayland (Lagom) stack as File Manager, Terminal, the
Taskbar, and the rest of the SDE.

This is a visual and interaction port, not a fork of the engine. Ladybird keeps
its Skia display-list compositor, its Rust components, its helper processes, and
its third-party dependencies.

## Architecture

```
┌──────────────────────────────┐        control socket        ┌──────────────────────────────┐
│ Ladybird (LibGUI frontend)   │◄────────────────────────────►│ LadybirdEngine               │
│                              │                              │                              │
│ LibGUI-lagom + LibWM         │   frame-ready + slot index   │ Ladybird UI process          │
│ Wayland toplevel             │◄─────────────────────────────│ LibWebView / HeadlessWebView │
│ Renders chrome with Serenity │                              │                              │
│ fonts, theme, widgets        │   POSIX shared-memory ring   │ WebContent / RequestServer / │
│                              │◄─────────────────────────────│ ImageDecoder / Compositor …  │
└──────────────────────────────┘                              └──────────────────────────────┘
```

The two processes exist because the LibGUI Wayland stack and modern Ladybird
have deliberately different C++ foundations:

* The frontend is Serenity userland on Linux: `AK`, `LibCore`, `LibGUI`, `LibGfx`
  software painting, the WindowServer protocol, and LibWM presenting a Wayland
  toplevel. It is the exact stack the SDE uses for every other application.
* The engine host is current Ladybird: `LibWeb`, `LibWebView`, the Rust display
  list, the Skia `Compositor` service, and the multi-process WebContent sandbox.
  It has no LibGUI and no Qt.

The process boundary keeps both halves honest instead of teaching either stack
the other's graphics types. It also preserves Ladybird's process isolation and
crash recovery. Frames are published in a **three-slot POSIX shared-memory ring**
per tab. The engine copies a completed frame into a free slot and sends a small
JSON message naming the slot; the frontend wraps that slot in a `Gfx::Bitmap`
and paints it. A slot remains in flight until the frontend acknowledges that it
has replaced the frame, so the engine cannot overwrite pixels still on screen;
when all slots are busy, intermediate paints are coalesced. In steady state only
the damaged region is copied, with full copies reserved for first frames,
resizes, and stale slots. Nothing is encoded, sent over the socket, or read back
from disk. Input and navigation are small control messages.

The frontend **does not** contain a web engine. The engine host **does not**
draw chrome. Replacing either half leaves the other intact.

## Building

Requirements are those of both projects:

* Ladybird's Linux build dependencies (see `Documentation/BuildInstructionsLadybird.md`)
* A LibGUI-for-Wayland Lagom build (`../libgui-wayland/build/lagom`). The rich
  clipboard needs the multi-format clipboard support from libgui-wayland
  (`patches/0085-libgui-multi-format-clipboard.patch` and the LibWM changes on
  its `main` branch).
* The SDE's `WindowServer` only for the headless test, not for normal use

```sh
scripts/build.sh            # engine host, then LibGUI frontend
scripts/install-live.sh     # snapshot the built browser/engine/helpers/libs
scripts/run.sh              # run the stable live snapshot
```

`scripts/install-live.sh` snapshots the browser, engine host, helper processes,
the libraries they map, and the engine's `share/Lagom` resources into
`build/live`, with `$ORIGIN`-relative library paths. `scripts/run.sh` prefers that snapshot. Rebuilding the build tree cannot
then replace a helper or library underneath a running session: an engine host
that is already running maps its old libraries, and a helper it restarts must
come from the same set. To pick up a rebuild, rerun `install-live.sh` and
restart the browser. Setting `LADYBIRD_BUILD` explicitly runs the build tree
directly (useful for one-off debugging, but not while rebuilding).

`scripts/build-engine.sh` drives `Meta/ladybird.py build --preset Release
LadybirdEngine`. If the host cannot launch Ladybird's sandbox, set
`LADYBIRD_SDE_DISABLE_SANDBOX=1`; the frontend forwards `--disable-sandbox` to
the engine host.

The tree stays on upstream's pinned Rust 1.98 spelling (`Atomic::fetch_update`),
so it builds with both the host toolchain and the Freedesktop SDK's 1.98
extension. Newer hosts warn that the method was renamed to `try_update`. The
engine uses the `libgui` Ladybird profile by default so it
does not contend with a running Qt Ladybird; set `LADYBIRD_SDE_PROFILE=default`
to share the default Ladybird profile, or name another profile. The first build configures Ladybird and builds its helper
processes and resources. `scripts/build-chrome.sh` compiles `UI/LibGUI` against
the LibGUI-lagom tree. `Meta/ladybird.py build -DLADYBIRD_BUILD_QT_UI=OFF
LadybirdEngine` builds the engine host without the Qt UI; the Flatpak build uses
that configuration, so it does not need Qt in the SDK.

Window decorations, the menubar, and dropdown menus come from the LibGUI/LibWM
stack in `../libgui-wayland`. Menubar menus are xdg popups; LibWM anchors them
to the content top when the menubar is a direct subsurface, and to the menubar
rect when the fallback composed path is used. That logic lives in
`src/WindowServerConnection.cpp` / `src/MenuController.cpp`. Running from this
build tree (`scripts/run.sh`) uses the rebuilt local framework. For an installed
SDE, rebuild the framework and reinstall it into the SDE prefix (see the SDE's
`scripts/install-framework.sh`) so newly started applications pick up the fix.

## Installing into the SDE

```sh
sudo scripts/install-sde.sh                 # /usr/lib/sde-next
SDE_PREFIX=/usr/lib/sde sudo scripts/install-sde.sh
```

The install places:

* `bin/Ladybird` — the LibGUI frontend (plus a `.real` binary and a small
  `LD_LIBRARY_PATH` wrapper)
* `libexec/LadybirdEngine` and Ladybird's helper processes
* `lib/ladybird` — Ladybird's shared libraries
* `share/Lagom` — Ladybird's fonts, themes, and internal pages
* `share/applications/ladybird.desktop` — the Taskbar/menu entry
* `share/res/apps/Ladybird.af` — the SDE app file the Taskbar menu and quick
  launch resolve

## Flatpak

Releases are built from source inside the Freedesktop 26.08 SDK by
`.github/workflows/flatpak-release.yml`. Dispatching the workflow with a
version, a ref, and whether to publish fetches the pinned LibGUI and Serenity
sources, builds the engine and the LibGUI frontend with `flatpak-builder`, and
attaches `LadybirdSDE-<version>-x86_64.flatpak` to a GitHub release.

To run the same build locally:

```sh
scripts/fetch-flatpak-sources.sh
flatpak install --user flathub \
    org.freedesktop.Platform//26.08 org.freedesktop.Sdk//26.08 \
    org.freedesktop.Sdk.Extension.llvm22//26.08 \
    org.freedesktop.Sdk.Extension.rust-stable//26.08
flatpak-builder --user --force-clean --install-deps-from=flathub \
    --repo=build/flatpak-repo --default-branch=stable \
    build/flatpak-build Meta/CMake/flatpak/io.github.jmalcolm137.LadybirdSDE.json
flatpak build-bundle --runtime-repo=https://flathub.org/repo/flathub.flatpakrepo \
    build/flatpak-repo LadybirdSDE-x86_64.flatpak \
    io.github.jmalcolm137.LadybirdSDE stable
```

The app id, menu name, icon, and desktop entry are private to this port, so the
bundle installs next to the upstream `org.ladybird.Ladybird` Flatpak. The two
keep separate profiles, caches, and menu entries.

`scripts/make-flatpak.sh 2026.11.24` is still available for quickly packaging an
existing host build. It is not used for releases, because its binaries are built
against the host toolchain rather than the SDK.

## Testing without the engine

```sh
scripts/run-headless-test.sh [out.png]
```

This runs the real LibGUI frontend under the SDE's headless `WindowServer`,
using `Tools/fake-engine.py` as a stand-in engine. It exercises the window,
tabs, toolbar, URL bar, menus, shared-memory frame path, and screenshot capture
without waiting for a Ladybird build.

To run the same test with the real engine host after building it:

```sh
LADYBIRD_ENGINE_HOST="$PWD/Build/release/libexec/LadybirdEngine" \
LADYBIRD_TEST_URL="file://$PWD/Tools/test-page.html" \
    scripts/run-headless-test.sh real-engine.png
```

The real-engine run loads the page, renders it in WebContent through Ladybird's
Skia compositor, publishes the frame through shared memory, and captures the
LibGUI window with the page visible. `LADYBIRD_TEST_URL` is optional; without
it the frontend opens `about:newtab`. `Tools/ui-test-page.html` additionally
exercises the select dropdown, file picker, and download UI. This path is
verified in this tree, including clicking a link in the rendered page and
navigating the real engine.

The browser-feature regression set covers the newer chrome work:

```sh
scripts/test-browser-features.sh
```

It runs the engine-side User-Agent/navigator-mode/inline-completion/drag
protocol tests, the native spoofing dialogs, the address-bar inline-completion
behaviour, the native drag source, an end-to-end compatibility-report
submission against a local report service, the crash-report notification and
review flow, and the Process Manager, plus the mandatory live web smoke test.

### Mandatory live web smoke test

Every build of Ladybird SDE must pass the live web smoke test before publishing:

```sh
scripts/test-web-smoke.py
```

The test drives the real engine host and requires it to load the Wikipedia page
for Ladybird, click a link on that page and load the resulting page, and load
both `https://news.ycombinator.com/` and `https://lwn.net/` successfully. It is
run by CI (`ladybird-sde.yml`) and must also be run against each Flatpak and
Halcyon package build. For an installed or extracted engine:

```sh
LADYBIRD_ENGINE_HOST=/usr/lib/sde/bin/ladybird-engine-host scripts/test-web-smoke.py
```

Never publish a build that skips or fails this test; fix the page-loading
problem first.

`scripts/test-install.sh` installs into a disposable prefix with no `sudo` and
asserts the frontend, engine, resources, app file, icon, and desktop entry.

## Performance

The chrome must never stall on work the user did not ask for. Two rules the
frontend follows:

* Menus that mirror browser state are updated, not rebuilt. The Tabs menu keeps
  one `GUI::Action` per tab and changes only that action's text when a title
  changes, so a title update reaches the compositor as one menu-item update
  instead of a full menu rebuild (which mirrored every tab, twice).
* State-dependent menus that are only read on demand are built when they are
  opened. The site/settings menu is constructed when its toolbar button is
  clicked, not on every URL change.
* Restored tabs are built lazily. A background tab in a restored session keeps
  only its tab-strip widget; its toolbar, address bar, find bar and page view are
  created the first time it is selected. Adding a batch of tabs also defers the
  window layout and Tabs-menu rebuild to the end, so restoring 40 tabs builds
  them in about 7 ms instead of a few hundred milliseconds.
* Each tab's bookmarks bar is built only when that tab can show it. A bookmarks
  update used to create one button and one overflow-menu entry per bookmark for
  every open tab, even though only the active tab's chrome is in the window.
* Text boxes do not read the clipboard while being constructed. The paste
  action starts enabled for editable editors and follows clipboard change
  notifications, so opening tabs never waits on a slow clipboard owner.

Set `LADYBIRD_SDE_PERF=1` to have the frontend log work that could be felt as a
stall: engine events taking more than 20 ms, engine writes blocked more than
5 ms, paints over 8 ms, slow tab additions, the duration of every Tabs-menu
rebuild, and the time to build a restored session.

Two benchmarks exercise the paths that matter:

```sh
TABS=40 scripts/perf-tabs.sh      # startup with N tabs: window time, rebuild cost
scripts/perf-session.sh           # heavy local page: tab switching and scrolling
```

Frames from the engine are opaque, so they are wrapped as `BGRx8888`. As BGRA,
every frame took `Painter::blit`'s per-pixel alpha-blending path: ~10 ms for a
632x241 frame. As BGRx the same blit is a straight copy, and the frontend's CPU
on a fully animated page (4,000 animated elements) dropped from ~54% of a core
to ~7%, leaving the UI thread free for input and chrome work.

Reference numbers on this machine (headless compositor, 40 tabs): the window
maps in about 0.3 s, the Tabs-menu rebuilds cost ~12 ms in total, and restoring
a 40-tab session builds the tabs in ~7 ms. Before the action-reuse and
lazy-menu changes the same startup took ~1.2-1.5 s to show the window and one
rebuild blocked the UI for a full second while the compositor caught up; before
lazy tab chrome a restore spent a few hundred milliseconds building every tab
(several seconds when a platform text box's clipboard fetch stalled).

## Implemented in this milestone

* A real SDE LibGUI window with Serenity window decorations, menus, toolbar,
  tab bar, URL bar, status bar, and app icon.
* Tabbed browsing: new/close/activate tabs, titles, favicons, per-tab history
  state, drag reordering (LibGUI `TabWidget`), pinning, mute/audio state, move to
  a new window, close-tabs-to-the-right, tab pin/mute/audio icons, a Tabs menu
  listing every tab, and an icon-only Tabs button in the toolbar. Toolbar rule:
  the site indicator is always immediately left of the address bar, and
  window-level controls such as the tab list sit to its left. Both controls use
  the Qt chrome glyphs and tooltips: a chevron labelled "Show All Tabs", and the
  sliders "Site settings" icon (a warning triangle plus "Not secure" on HTTP,
  and "Site information" on local or browser pages). The chrome can also move a
  tab to a new window and close tabs to the right.
* Navigation: load/search from the URL bar, back, forward, reload (with cache
  bypass support in the protocol), stop, zoom in/out/reset.
* Find in page: Ctrl+F, incremental search, next/previous, and close.
* Bookmarks: Ctrl+D toggle, filled/contour star, a bookmarks bar fed by
  Ladybird's real `BookmarkStore`, add/edit/remove dialogs for the current page,
  a manager window for adding bookmarks and folders, editing, deleting, and
  moving items up or down, and a show/hide action.
* Page dialogs: alert, confirm, and prompt are shown as LibGUI dialogs and
  answered back to the engine.
* Page-initiated fullscreen and F11 window fullscreen.
* Link hover URLs in the status bar, page cursor changes, loading state, and
  window titles.
* Edit menu with undo/redo, cut/copy/paste through the SDE clipboard, select all,
  and find-in-page.
* Rich clipboard: WebContent's copy path is used while the page has focus, so
  text/HTML selections and images keep their representations. The frontend
  stores the whole representation list in the SDE clipboard through the
  multi-format clipboard portal, so text/plain, text/html, and images coexist
  on one clipboard item; other applications pick the type they understand.
  Images cross the engine boundary as `image/png`, and page-initiated clipboard
  reads see the desktop clipboard. A read of data another origin wrote shows a
  local “Clipboard Access” Allow/Block prompt; the engine closes it if the page
  goes away before the user answers.
* DevTools: Tools → Enable DevTools, or start the browser with
  `--devtools[=port]`. A banner shows the listening port; Tools → Open DevTools
  Client launches the same Firefox client as the Qt frontend, and
  `Ctrl+Shift+I` / `F12` toggles the server.
* New window and new private window (`--private`), with the private window's
  tabs created in a private browsing session in the engine. Every normal window
  in one frontend process shares the same engine host and profile, so tabs,
  bookmarks, settings, history, and downloads are shared. A window is a view
  over its own subset of the engine's tabs; each window keeps its own active tab
  visible while the other windows continue to render.
* Page, link, image, and media context menus. The engine builds the menu model
  (including spelling, text editing, open/copy/download actions); the frontend
  renders it as a native LibGUI menu.
* Tab context menu: new, reload, duplicate, close, and close other tabs.
* Native downloads window with live progress, open/show-in-folder, pause,
  resume, cancel, and clear-completed actions. The window filters to the active
  window's session (normal or private), and clearing only prunes that session.
* Permission prompts for page requests such as the microphone.
* File picker for `<input type=file>` and native `<select>` dropdowns.
* Find-in-page match count, a match-case toggle, all-matches highlighting, and
  Escape to close the find bar.
* A click-to-reload crash overlay for a crashed WebContent process, and an
  unresponsive-page banner that hard-reloads a renderer spinning without
  presenting frames.
* History menu with the most recent entries, search results in a native window,
  clear-history confirmation, and the full history page.
* Help → Report Website Issue… builds a web-compatibility report with the page
  metadata, a screenshot, and optional layout/paint dumps, reviewed in a native
  window before it is sent to the Ladybird report service.
* Site information includes the permission decisions made for the current site,
  a Forget action, and certificate details for HTTPS pages (subject, issuer,
  validity, serial, SHA-256 fingerprint, TLS version and cipher). Decisions can
  be remembered per origin; remembered permissions are stored in the profile,
  applied without prompting on later requests, and can be forgotten from the
  site menu.
* Session restore uses the engine host's native `SessionStore` and
  `SessionHistorySnapshot` data, not a URL-only frontend list. Every normal
  window reopens with its tabs, full session history, size, position,
  maximized state, and active tab. Restored background tabs are lazy: they do
  not create an engine view or start loading until selected. The “Restore
  previous windows and tabs” setting is honored. Set
  `LADYBIRD_SDE_DISABLE_SESSION_RESTORE=1` to disable this (the headless test
  does).
* View Source (`Ctrl+U`).
* Internal pages from the Ladybird engine: `about:settings`, `about:history`,
  `about:bookmarks`, `about:downloads`.
* Frame delivery through shared memory with no per-frame socket payload.

## Parity with the Qt frontend

The Qt frontend remains the reference for behaviour and options. The LibGUI
frontend uses the SerenityOS Browser's chrome layout (a toolbar per tab, a
status bar, and Serenity menus) because that is what "a LibGUI application"
looks like in the SDE, while the engine and the available options come from the
same Ladybird checkout as Qt.

The remaining UI work is tracked in
[`docs/UI-ROADMAP.md`](docs/UI-ROADMAP.md). Recent additions are address-bar
autocomplete and search suggestions, reopen-closed-tab, tab search, bookmark
folders and overflow, a site indicator/popover, a visible zoom percentage,
certificate details, persisted permissions, HiDPI web content, IME
composition through the desktop's text-input-v3 input method, address-bar inline
completion, drops of text, URLs, and files into page drop targets, dragging page
content out to other applications, a User-Agent override, and a Navigator
Compatibility Mode under Tools. Accessibility follows. GPU/zero-copy frame sharing is deliberately shelved because it
destabilized scrolling and resizing; the stable rendering path is the
acknowledged shared-memory ring with damage-only copies.

The control protocol is deliberately small and append-only so each of these can
be added without touching the other half. Navigation commands are serialized:
if a tab is still loading, the engine queues the latest requested navigation
and starts it when the current load finishes, rather than letting the UI and
WebContent session-history mirrors race.

`scripts/compare-frontends.sh [url]` runs the same URL through the upstream Qt
frontend and the LibGUI frontend headlessly and fails on a crash signature. It
is a regression smoke test, not a pixel comparison.

## Protocol

The wire format is one JSON object per line over a Unix socket. The engine
creates a POSIX shared-memory object per tab and announces it with
`frame_buffer`; each `frame` event names a slot and the live dimensions. The
frontend sends commands such as `create_tab`, `navigate`, `autocomplete`,
`resize`, `mouse`, `wheel`, `key`, `find`, `find_next`, `toggle_bookmark`,
`context_menu_action`, `permission_response`, `file_picker_response`,
`select_dropdown_closed`, `download_action`, and `quit`. The engine also emits
`zoom_changed` and `autocomplete_results`; the bookmark list is a tree of
bookmarks and folders.

The shared constants are in `Shared/EngineProtocol.h`; the protocol version is
checked by the frontend.

## Source map

| Path | Role |
|---|---|
| `UI/LibGUI/` | The LibGUI frontend: window, tabs, engine client, page widget |
| `UI/LadybirdEngine/` | The headless Ladybird UI process and protocol server |
| `Shared/EngineProtocol.h` | Constants shared by both halves |
| `Tools/fake-engine.py` | Protocol/frame test double |
| `scripts/` | Build, run, install, and headless test entry points |
