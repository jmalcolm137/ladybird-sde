#!/usr/bin/env python3
# Mandatory live-web smoke test for Ladybird SDE builds.
#
# A build is not ready to publish until the engine host can:
#   * load https://en.wikipedia.org/wiki/Ladybird,
#   * click a link on that page and load the linked page,
#   * load https://news.ycombinator.com/,
#   * load https://lwn.net/.
#
# The test talks to the real engine host over its control socket, just like the
# LibGUI frontend does, so it exercises the engine, helpers, networking and
# renderer but needs no compositor or window.
#
#   scripts/test-web-smoke.py
#
# Set LADYBIRD_ENGINE_HOST to test an installed engine, for example:
#   LADYBIRD_ENGINE_HOST=/usr/lib/sde/bin/ladybird-engine-host scripts/test-web-smoke.py
import array
import json
import os
import socket
import subprocess
import sys
import tempfile
import time
import urllib.parse

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))


def find_engine():
    configured = os.environ.get("LADYBIRD_ENGINE_HOST")
    if configured:
        return configured
    for candidate in (
        os.path.join(ROOT, "Build/release/libexec/LadybirdEngine"),
        "/usr/lib/sde/libexec/LadybirdEngine",
        "/usr/local/libexec/LadybirdEngine",
    ):
        if os.access(candidate, os.X_OK):
            return candidate
    raise RuntimeError(
        "LadybirdEngine was not found; build the engine or set LADYBIRD_ENGINE_HOST"
    )


def find_resources(engine):
    if engine.startswith("/usr/lib/sde/"):
        return "/usr/lib/sde", "/usr/lib/sde/share/res"
    # Also support an extracted package tree used for pre-publish testing.
    marker = "/usr/lib/sde/libexec/"
    if marker in engine:
        prefix = engine.split(marker, 1)[0] + "/usr/lib/sde"
        return prefix, os.path.join(prefix, "share/res")
    return ROOT, os.environ.get(
        "SERENITY_RES_ROOT",
        os.path.join(ROOT, "..", "libgui-wayland", "serenity", "Base/res"),
    )


class Client:
    def __init__(self, stream):
        self.stream = stream
        self.buffer = b""
        self.fds = []

    def _receive(self, deadline):
        left = deadline - time.time()
        if left <= 0:
            return False
        self.stream.settimeout(max(0.01, left))
        try:
            chunk, ancdata, _flags, _addr = self.stream.recvmsg(
                65536, socket.CMSG_SPACE(16 * array.array("i").itemsize)
            )
        except socket.timeout:
            return False
        if not chunk:
            raise EOFError("engine closed the control socket")
        for cmsg_level, cmsg_type, cmsg_data in ancdata:
            if cmsg_level == socket.SOL_SOCKET and cmsg_type == socket.SCM_RIGHTS:
                received = array.array("i")
                received.frombytes(
                    cmsg_data[: len(cmsg_data) - (len(cmsg_data) % received.itemsize)]
                )
                self.fds.extend(received)
        self.buffer += chunk
        return True

    def read_event(self, deadline):
        while b"\n" not in self.buffer:
            if not self._receive(deadline):
                raise TimeoutError("timed out waiting for an engine event")
        line, self.buffer = self.buffer.split(b"\n", 1)
        event = json.loads(line)
        # The test does not consume rendered frames, but it must acknowledge
        # them so the engine's frame ring does not stall.
        if event.get("type") == "frame":
            self.send(
                {
                    "type": "frame_ack",
                    "tab": event.get("tab"),
                    "sequence": event.get("sequence"),
                }
            )
        self.close_fds()
        return event

    def read_event_or_none(self, deadline):
        try:
            return self.read_event(deadline)
        except TimeoutError:
            return None

    def send(self, event):
        self.stream.sendall(json.dumps(event).encode() + b"\n")

    def close_fds(self):
        for fd in self.fds:
            os.close(fd)
        self.fds.clear()


class TabState:
    def __init__(self):
        self.url = ""
        self.title = ""
        self.loading = False
        self.finish_count = 0
        self.crashed = False


def make_mouse(tab, kind, x, y, button="none", buttons=0, click_count=0):
    return {
        "type": "mouse",
        "tab": tab,
        "event": kind,
        "x": x,
        "y": y,
        "button": button,
        "buttons": buttons,
        "click_count": click_count,
    }


def update_tab_state(state, event):
    event_type = event.get("type")
    if event_type == "url":
        state.url = event.get("url", "")
    elif event_type == "title":
        state.title = event.get("title", "")
    elif event_type == "loading":
        state.loading = bool(event.get("loading"))
        if not state.loading:
            state.finish_count += 1
    elif event_type == "tab_crashed":
        state.crashed = True


def load_page(client, url, request_id, timeout=120):
    client.send(
        {
            "type": "create_tab",
            "request": request_id,
            "width": 1280,
            "height": 900,
            "scale": 1,
            "url": url,
            "private": False,
        }
    )
    deadline = time.time() + timeout
    tab_id = None
    state = TabState()
    while time.time() < deadline:
        event = client.read_event(deadline)
        if event.get("type") == "tab_created" and event.get("request") == request_id:
            tab_id = event["tab"]
            continue
        if tab_id is None or event.get("tab") != tab_id:
            continue
        update_tab_state(state, event)
        if state.crashed:
            raise RuntimeError(f"tab crashed while loading {url}")
        if state.finish_count > 0 and not state.loading and state.url and state.title:
            return tab_id, state
    raise TimeoutError(f"timed out loading {url} (url={state.url!r}, title={state.title!r})")


def check_page(client, url, request_id, host_suffix, title_needle):
    tab_id, state = load_page(client, url, request_id)
    parsed = urllib.parse.urlparse(state.url)
    host = parsed.hostname or ""
    if not (host == host_suffix or host.endswith("." + host_suffix)):
        raise AssertionError(f"{url} ended at unexpected URL {state.url!r}")
    if title_needle.lower() not in state.title.lower():
        raise AssertionError(
            f"{url} loaded with unexpected title {state.title!r} (expected {title_needle!r})"
        )
    print(f"ok: {url} -> {state.title} [{state.url}]")
    return tab_id, state


def click_wikipedia_link(client, tab_id, state, timeout=120):
    initial_url = urllib.parse.urldefrag(state.url)[0]
    initial_title = state.title
    client.send({"type": "focus", "tab": tab_id, "focused": True})
    time.sleep(0.2)

    # Find a link in the article body by moving over it and observing the
    # engine's link_hover event, then click that point.
    chosen = None
    for y in range(240, 840, 12):
        for x in range(240, 1120, 16):
            client.send(make_mouse(tab_id, "move", x, y))
            probe_deadline = time.time() + 0.08
            while True:
                event = client.read_event_or_none(probe_deadline)
                if event is None:
                    break
                if event.get("type") == "link_hover" and event.get("tab") == tab_id:
                    hovered = event.get("url") or ""
                    if not hovered:
                        continue
                    parsed = urllib.parse.urlparse(hovered)
                    if parsed.scheme not in ("http", "https"):
                        continue
                    if parsed.hostname not in ("en.wikipedia.org", "wikipedia.org"):
                        continue
                    path = parsed.path
                    if not path.startswith("/wiki/"):
                        continue
                    article_name = path[len("/wiki/") :]
                    if ":" in article_name:
                        continue
                    if urllib.parse.urldefrag(hovered)[0] == initial_url:
                        continue
                    chosen = (x, y, hovered)
                    break
            if chosen is not None:
                break
        if chosen is not None:
            break
    if chosen is None:
        raise AssertionError("could not find an article link on the Wikipedia page to click")

    x, y, target_url = chosen
    client.send(make_mouse(tab_id, "move", x, y))
    time.sleep(0.1)
    client.send(make_mouse(tab_id, "down", x, y, "left", 1, 1))
    time.sleep(0.05)
    client.send(make_mouse(tab_id, "up", x, y, "left", 0, 1))
    print(f"ok: clicking Wikipedia link {target_url!r} at ({x}, {y})")

    finish_before = state.finish_count
    deadline = time.time() + timeout
    active_tab = tab_id
    active_state = state
    while time.time() < deadline:
        event = client.read_event(deadline)
        if event.get("type") == "tab_created" and event.get("parent") == tab_id:
            active_tab = event["tab"]
            active_state = TabState()
            continue
        if event.get("tab") != active_tab:
            continue
        update_tab_state(active_state, event)
        if active_state.crashed:
            raise RuntimeError("tab crashed after clicking the link")
        loaded = (
            active_state.finish_count > (0 if active_tab != tab_id else finish_before)
            and not active_state.loading
            and active_state.url
            and active_state.title
        )
        if not loaded:
            continue
        new_url = urllib.parse.urldefrag(active_state.url)[0]
        target_base = urllib.parse.urldefrag(target_url)[0]
        if new_url == initial_url:
            continue
        if new_url != target_base and not new_url.startswith("https://en.wikipedia.org/wiki/"):
            continue
        if active_state.title == initial_title and new_url == target_base:
            # The title can briefly retain the old value; wait for the target page title.
            continue
        parsed = urllib.parse.urlparse(active_state.url)
        if parsed.hostname != "en.wikipedia.org" or not parsed.path.startswith("/wiki/"):
            continue
        if active_state.title.lower() == "problem loading page":
            raise AssertionError(f"clicking {target_url!r} led to an error page")
        print(
            f"ok: clicked link loaded {active_state.title} [{active_state.url}]"
        )
        return active_tab, active_state
    raise TimeoutError(
        f"timed out waiting for clicked link {target_url!r} to load "
        f"(url={active_state.url!r}, title={active_state.title!r})"
    )


def main():
    engine = find_engine()
    if not os.path.exists(engine):
        print(f"error: engine host not found at {engine}", file=sys.stderr)
        return 1
    source_dir, serenity_res = find_resources(engine)

    tmp = tempfile.mkdtemp(prefix="ladybird-web-smoke-")
    frames = os.path.join(tmp, "frames")
    runtime = os.path.join(tmp, "runtime")
    os.makedirs(frames)
    os.makedirs(runtime, mode=0o700)
    listener = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
    socket_path = os.path.join(tmp, "engine.sock")
    listener.bind(socket_path)
    listener.listen(1)

    env = dict(os.environ)
    env["SERENITY_RES_ROOT"] = serenity_res
    env["LADYBIRD_SOURCE_DIR"] = source_dir
    env["XDG_CONFIG_HOME"] = os.path.join(tmp, "config")
    env["XDG_CACHE_HOME"] = os.path.join(tmp, "cache")
    env["XDG_DATA_HOME"] = os.path.join(tmp, "data")
    env["XDG_RUNTIME_DIR"] = runtime
    env["LADYBIRD_SDE_DISABLE_SESSION_RESTORE"] = "1"
    for key in ("LD_LIBRARY_PATH", "WAYLAND_DISPLAY", "DISPLAY"):
        env.pop(key, None)

    command = [
        engine,
        "--engine-socket",
        socket_path,
        "--frame-directory",
        frames,
        "--profile",
        "web-smoke",
    ]
    if os.environ.get("LADYBIRD_WEB_SMOKE_DISABLE_SANDBOX"):
        command.append("--disable-sandbox")

    engine_log_path = os.path.join(tmp, "engine.log")
    engine_log = open(engine_log_path, "wb")
    engine_proc = subprocess.Popen(
        command, env=env, stdout=engine_log, stderr=subprocess.STDOUT
    )
    client = None
    try:
        listener.settimeout(30)
        stream, _ = listener.accept()
        stream.settimeout(30)
        client = Client(stream)

        deadline = time.time() + 30
        while True:
            event = client.read_event(deadline)
            if event.get("type") == "hello":
                break

        wikipedia_tab, wikipedia_state = check_page(
            client,
            "https://en.wikipedia.org/wiki/Ladybird",
            1,
            "wikipedia.org",
            "Wikipedia",
        )
        click_wikipedia_link(client, wikipedia_tab, wikipedia_state)
        check_page(
            client,
            "https://news.ycombinator.com/",
            2,
            "news.ycombinator.com",
            "Hacker News",
        )
        check_page(
            client,
            "https://lwn.net/",
            3,
            "lwn.net",
            "LWN.net",
        )

        client.send({"type": "quit"})
        client = None
        try:
            return_code = engine_proc.wait(timeout=15)
        except subprocess.TimeoutExpired:
            raise TimeoutError("engine did not exit after quit command")
        if return_code != 0:
            raise AssertionError(f"engine exited with status {return_code}")

        crash_reports = []
        for root, _dirs, files in os.walk(os.path.join(tmp, "data")):
            for name in files:
                if name.endswith(".txt") and "CrashReports" in root:
                    crash_reports.append(os.path.join(root, name))
        if crash_reports:
            raise AssertionError(f"engine produced crash reports: {crash_reports}")
        print("PASS: live web smoke test passed")
        return 0
    except Exception as error:
        print(f"FAIL: {error}", file=sys.stderr)
        engine_log.flush()
        try:
            with open(engine_log_path, errors="replace") as log:
                lines = log.read().splitlines()
            print("--- engine log (tail) ---", file=sys.stderr)
            for line in lines[-80:]:
                print(line, file=sys.stderr)
        except OSError:
            pass
        return 1
    finally:
        if client is not None:
            client.close_fds()
            try:
                client.send({"type": "quit"})
            except OSError:
                pass
            try:
                client.stream.close()
            except OSError:
                pass
        if engine_proc.poll() is None:
            engine_proc.terminate()
            try:
                engine_proc.wait(timeout=5)
            except subprocess.TimeoutExpired:
                engine_proc.kill()
        engine_log.close()
        listener.close()


if __name__ == "__main__":
    try:
        sys.exit(main())
    except Exception as error:
        print(f"FAIL: {error}", file=sys.stderr)
        sys.exit(1)
