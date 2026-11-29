"""Installed editor acceptance on the Windows CI desktop. Only PhotoCraft's own UI API is driven."""
import ctypes
from ctypes import wintypes
import json
import os
from pathlib import Path
import secrets
import socket
import struct
import subprocess
import sys
import tempfile
import time
import zlib

installed, evidence = map(Path, sys.argv[1:])
browser = "chatgptBrowser"
user32 = ctypes.WinDLL("user32", use_last_error=True)
window_callback = ctypes.WINFUNCTYPE(wintypes.BOOL, wintypes.HWND, wintypes.LPARAM)


def native(name, result, *args):
    fn = getattr(user32, name)
    fn.restype, fn.argtypes = result, args
    return fn


hwnd = wintypes.HWND
enum = native("EnumWindows", wintypes.BOOL, window_callback, wintypes.LPARAM)
process_id = native("GetWindowThreadProcessId", wintypes.DWORD, hwnd, ctypes.POINTER(wintypes.DWORD))
visible = native("IsWindowVisible", wintypes.BOOL, hwnd)
child = native("FindWindowExW", hwnd, hwnd, hwnd, wintypes.LPCWSTR, wintypes.LPCWSTR)
is_window = native("IsWindow", wintypes.BOOL, hwnd)
get_rect = native("GetWindowRect", wintypes.BOOL, hwnd, ctypes.POINTER(wintypes.RECT))
client = native("GetClientRect", wintypes.BOOL, hwnd, ctypes.POINTER(wintypes.RECT))
to_screen = native("ClientToScreen", wintypes.BOOL, hwnd, ctypes.POINTER(wintypes.POINT))
close = native("PostMessageW", wintypes.BOOL, hwnd, wintypes.UINT, wintypes.WPARAM, wintypes.LPARAM)
dpi = native("GetDpiForWindow", wintypes.UINT, hwnd)
native("SetProcessDpiAwarenessContext", wintypes.BOOL, ctypes.c_void_p)(-4)


def record(line):
    with evidence.open("a", encoding="utf-8") as out:
        print(line, file=out)
    print(f"::notice title=Installed editor::{line}" if os.environ.get("GITHUB_ACTIONS") == "true" else line, flush=True)


def until(probe, description, seconds=30):
    end = time.monotonic() + seconds
    while time.monotonic() < end:
        value = probe()
        if value:
            return value
        time.sleep(0.15)
    raise RuntimeError("Timed out: " + description)


def window_for(proc):
    if proc.poll() is not None:
        raise RuntimeError(f"Installed editor exited with code {proc.returncode}")
    matches = []

    @window_callback
    def visit(handle, unused):
        owner = wintypes.DWORD()
        process_id(handle, ctypes.byref(owner))
        if owner.value == proc.pid and visible(handle):
            matches.append(handle)
        return True

    enum(visit, 0)
    return next(iter(matches), None)


def panel_bounds(root):
    h = child(root, None, None, "PhotoCraft WebView2 Dock")
    if not h or not visible(h):
        return None
    area, body, origin = wintypes.RECT(), wintypes.RECT(), wintypes.POINT()
    if not (get_rect(h, ctypes.byref(area)) and client(root, ctypes.byref(body)) and to_screen(root, ctypes.byref(origin))):
        raise ctypes.WinError()
    left, top = area.left - origin.x, area.top - origin.y
    width, height = area.right - area.left, area.bottom - area.top
    if min(left, top) < 0 or left + width > body.right + 1 or top + height > body.bottom + 1:
        raise RuntimeError(f"Browser outside editor client: {(left, top, width, height)} vs {(body.right, body.bottom)}")
    return (left, top, width, height) if min(width, height) > 0 else None


def capture_editor(root):
    # Only an anonymous, disposable CI desktop is photographed. Crop to the editor client.
    if os.environ.get("GITHUB_ACTIONS") != "true":
        return
    bounds, origin = wintypes.RECT(), wintypes.POINT()
    if not (client(root, ctypes.byref(bounds)) and to_screen(root, ctypes.byref(origin))):
        return
    output = evidence.with_name("editor-online.png")
    env = dict(os.environ, POC_SCREENSHOT=str(output))
    script = f"""
      $ErrorActionPreference = 'Stop'
      Add-Type -AssemblyName System.Drawing
      $bmp = [Drawing.Bitmap]::new({bounds.right}, {bounds.bottom})
      $g = [Drawing.Graphics]::FromImage($bmp)
      try {{
        $g.CopyFromScreen({origin.x}, {origin.y}, 0, 0, $bmp.Size)
        $bmp.Save($env:POC_SCREENSHOT, [Drawing.Imaging.ImageFormat]::Png)
      }} finally {{ $g.Dispose(); $bmp.Dispose() }}
    """
    result = subprocess.run(["pwsh", "-NoProfile", "-Command", script], env=env, capture_output=True)
    if result.returncode == 0 and output.is_file():
        record(f"Anonymous editor screenshot {bounds.right}x{bounds.bottom}")
    else:
        record("The runner could not capture the desktop")


def sample(phase, controller='A'):
    try:
        output = subprocess.check_output(["pwsh", "-NoProfile", "-File", str(installed / "measure.ps1"),
                                          "-Phase", phase, "-Seconds", "5"], text=True, timeout=45)
    except (subprocess.TimeoutExpired, subprocess.CalledProcessError) as error:
        record(f"{phase} counters unavailable ({type(error).__name__})")
        return
    record(json.dumps(dict(json.loads(output), Controller=controller), ensure_ascii=True))


def connect(port):
    try:
        return socket.create_connection(("127.0.0.1", port), 1)
    except OSError:
        return None


def request(f, method, **params):
    f.write((json.dumps({"id": 1, "method": method, "params": params}) + "\n").encode())
    f.flush()
    reply = json.loads(f.readline())
    if not reply["ok"]:
        raise RuntimeError(f"{method}: {reply.get('error')}")
    return reply["result"]


def session(mode, picture):
    # The installer isolates the editor under this exact path. Preselect it so the
    # returned process handle identifies the real editor rather than its first-launch stub.
    config = Path(os.environ["LOCALAPPDATA"]) / "PhotoCraft-WebView2-PoC" / "Editor"
    token = secrets.token_hex(32)
    env = dict(os.environ, PHOTOCRAFT_CONFIG_DIR=str(config), PHOTOCRAFT_CONTROL_TOKEN=token,
               PHOTOCRAFT_POC_TEST=mode)
    with socket.socket() as reserved:
        reserved.bind(("127.0.0.1", 0))
        port = reserved.getsockname()[1]
    trace = Path(tempfile.gettempdir()) / f"photocraft-poc-{mode}.txt"
    trace.unlink(missing_ok=True)
    proc = subprocess.Popen([str(installed / "PhotoCraft-WebView2.exe"), "--control", str(port), str(picture)], env=env)
    root = None
    try:
        record(f"Starting installed editor for {mode}")
        root = until(lambda: window_for(proc), "editor window", 75)
        sock = until(lambda: connect(port), "PhotoCraft control listener")
        with sock, sock.makefile("rwb") as f:
            sock.settimeout(70)
            request(f, "auth", token=token)
            record(f"Editor ready for {mode} window checks")

            def command(name, **params):
                request(f, "ui.menu.invoke", id="window.panel." + name, params=params)

            def active():
                return until(lambda: panel_bounds(root), "visible dock HWND")

            if mode == "blank":
                if child(root, None, None, "PhotoCraft WebView2 Dock"):
                    raise RuntimeError("Unexpected browser in fresh baseline")
                record(f"Editor DPI={dpi(root)}")
                sample("baseline")
                request(f, "ui.menu.invoke", id="window.panel.chatgptBrowser")
                initial = active()
                record(f"Dock inside installed editor {initial}")
                until(lambda: trace.exists() and trace.stat().st_size, "local WebView2 navigation", 60)
                status = trace.read_text(encoding="utf-8-sig")
                record("Initial blank " + status)
                if "success=True" not in status:
                    raise RuntimeError("Local navigation failed")
                sample("blank")
                command("close", panel=browser)
                until(lambda: not panel_bounds(root), "hidden HWND")
                sample("hidden")
                command("activate", panel=browser)
                active()
                sample("reopened")
                command("float", panel=browser, x=100, y=110, width=460, height=330)
                until(lambda: (r := panel_bounds(root)) and r[2:] != initial[2:], "resized floating body")
                record(f"In-window float and resize {active()}")
                command("dock", panel=browser, anchor="layers", zone="tab")
                command("activate", panel="layers")
                until(lambda: not panel_bounds(root), "inactive tab hidden")
                command("activate", panel=browser)
                record(f"Redocked beside Layers {active()}")
            elif mode == "composition-blank":
                initial = active()
                until(lambda: trace.exists() and trace.stat().st_size, "composition navigation", 60)
                status = trace.read_text(encoding="utf-8-sig")
                record(f"Composition inside installed editor {initial}: {status}")
                if "mode=B" not in status or "success=True" not in status:
                    raise RuntimeError("Installed composition controller failed to navigate")
                sample("blank", "B")
                command("float", panel=browser, x=60, y=75, width=420, height=310)
                until(lambda: (r := panel_bounds(root)) and r[2:] != initial[2:], "resized composition surface")
                command("close", panel=browser)
                until(lambda: not panel_bounds(root), "hidden composition HWND")
                sample("hidden", "B")
                command("activate", panel=browser)
                record(f"Restored composition surface {active()}")
            else:
                # This is ordinary startup navigation. Never touch the page or its login UI.
                record(f"Restored selected panel after restarting editor {active()}")
                if not trace.exists():
                    try:
                        until(lambda: trace.exists() and trace.stat().st_size, "initial official navigation", 90)
                    except RuntimeError:
                        record("Initial official navigation did not complete within 90 seconds")
                if trace.exists():
                    record("Initial official navigation " + trace.read_text(encoding="utf-8-sig"))
                sample("loaded")
                capture_editor(root)
            panel = child(root, None, None, "PhotoCraft WebView2 Dock")
        close(root, 0x0010, 0, 0)
        if proc.wait(timeout=25) != 0:
            raise RuntimeError("Editor closed abnormally")
        until(lambda: not is_window(panel), "child destroyed")
        record(f"{mode} editor exit and child destruction OK")
    finally:
        if proc.poll() is None:
            proc.terminate()
            proc.wait(timeout=10)


def chunk(tag, data):
    return struct.pack(">I", len(data)) + tag + data + struct.pack(">I", zlib.crc32(tag + data))


with tempfile.TemporaryDirectory() as temp:
    picture = Path(temp) / "dock-runner.png"
    picture.write_bytes(b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", 2, 2, 8, 2, 0, 0, 0))
                        + chunk(b"IDAT", zlib.compress(bytes(14))) + chunk(b"IEND", b""))
    for mode in ("blank", "online", "composition-blank"):
        session(mode, picture)
