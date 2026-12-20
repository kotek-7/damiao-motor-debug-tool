import ctypes as C
import os
import re
import subprocess
import time
from pathlib import Path

import gi

gi.require_version("Atspi", "2.0")
from gi.repository import Atspi, GLib

x = C.CDLL("libX11.so.6")
xt = C.CDLL("libXtst.so.6")
x.XOpenDisplay.argtypes = [C.c_char_p]
x.XOpenDisplay.restype = C.c_void_p
d = x.XOpenDisplay(None)
x.XKeysymToKeycode.argtypes = [C.c_void_p, C.c_ulong]
x.XStringToKeysym.argtypes = [C.c_char_p]
x.XStringToKeysym.restype = C.c_ulong
xt.XTestFakeKeyEvent.argtypes = [C.c_void_p, C.c_uint, C.c_int, C.c_ulong]
x.XFlush.argtypes = [C.c_void_p]


def key(name, down=None):
    code = x.XKeysymToKeycode(d, x.XStringToKeysym(name.encode()))
    for state in [1, 0] if down is None else [down]:
        xt.XTestFakeKeyEvent(d, code, state, 0)
    x.XFlush(d)
    time.sleep(0.12)


def tree():
    names = []

    def walk(a):
        if a is None:
            return
        name = a.get_name() or ""
        names.append(
            (
                a.get_role_name(),
                name,
                a.get_state_set().contains(Atspi.StateType.FOCUSED),
                a,
            )
        )
        for i in range(a.get_child_count()):
            walk(a.get_child_at_index(i))

    try:
        walk(Atspi.get_desktop(0))
    except GLib.Error:
        pass
    return names


def wait(name, timeout=20, prefix=False):
    until = time.monotonic() + timeout
    while time.monotonic() < until:
        rows = tree()
        if any(n.startswith(name) if prefix else n == name for _, n, _, _ in rows):
            return
        time.sleep(0.1)
    raise AssertionError(("no label", name, [(r, n) for r, n, _, _ in rows][:50]))


def tab(name, activate=True):
    for i in range(120):
        if any(n == name and f for _, n, f, _ in tree()):
            if activate:
                key("Return")
            return
        key("Tab")
    raise AssertionError(("no tab focus", name, [(r, n) for r, n, f, _ in tree() if f]))


def wait_spoken(message):
    log = Path(os.environ["DM_SPEECH_BASE"]) / "orca.log"
    until = time.monotonic() + 20
    with log.open(errors="replace") as stream:
        while time.monotonic() < until:
            if any("SPEECH OUTPUT:" in line and message in line for line in stream):
                return
            time.sleep(0.15)
    raise AssertionError(f"Orca did not speak {message!r}")


Atspi.init()
app = subprocess.Popen([os.environ["DM_UI_BIN"], "gui"], cwd=os.environ["DM_SPEECH_BASE"])
try:
    wait("vcan0", timeout=30)
    windows = subprocess.check_output(["xwininfo", "-root", "-tree"], text=True)
    print(windows, flush=True)
    win = int(re.search(r'(0x[0-9a-f]+) "DAMIAO Motor Debug Tool"', windows)[1], 16)
    x.XSetInputFocus.argtypes = [C.c_void_p, C.c_ulong, C.c_int, C.c_ulong]
    x.XResizeWindow.argtypes = [C.c_void_p, C.c_ulong, C.c_uint, C.c_uint]
    x.XResizeWindow(d, win, 650, 850)
    x.XSetInputFocus(d, win, 2, 0)
    x.XFlush(d)
    time.sleep(0.2)
    tab("vcan0")
    tab("Connect")
    wait("Connected")
    tab("Raw CAN queue")
    tab("Append row")
    tab("Increase ID each pass")
    tab("Write pass number into data")
    tab("Send queue")
    wait("Queue completed")
    tab("Queue completed", activate=False)
    wait_spoken("Queue completed")
    tab("Disconnect")
    wait("Disconnected by operator", prefix=True)
    tab("vcan0")
    tab("Connect")
    wait("Connected")
    tab("Two motors, separate master IDs")
    tab("Start virtual motors")
    wait("Virtual motors running: Two motors, separate master IDs")
    tab("Discover")
    wait("ESC 001 batch: 37 complete, 2 failed, 0 skipped")
    tab("ESC 011 · Master 003")
    wait("ESC 011 batch: 37 complete, 2 failed, 0 skipped")
    tab("Inspect failed registers")
    wait("RID 0x27 KP_MAX", prefix=True)

    def edit(label, value):
        tab(label, False)
        key("Control_L", 1)
        key("a")
        key("Control_L", 0)
        for c in value:
            key({".": "period"}.get(c, c))

    def shown(name):
        return any(n == name for _, n, _, _ in tree())

    edit("New I_BW", "1500")
    edit("New KP_ASR", "4")
    tab("Write and verify 2 changes")
    wait("ESC 011 batch: 2 complete, 0 failed, 0 skipped")
    assert shown("1500"), "the written value is not shown"
    tab("ESC 001 · Master 002")
    assert not shown("1500"), "another motor's registers are shown"
    tab("ESC 011 · Master 003")
    tab("Drive and waveforms")
    tab("Enable")
    wait("Enabled")
    tab("rpm")
    tab("Velocity (rpm)", False)
    for _ in range(4):
        key("Right")
    tab("Start periodic transmission")
    wait("Periodic transmission active")
    tab("Stop periodic transmission")
    wait("Periodic transmission stopped")
    tab("Disable")
    wait("Disabled")
    tab("Disabled", activate=False)

    def sample_frame():
        return next(n for _, n, _, _ in tree() if n.startswith("Sample RX · ID "))

    latest = sample_frame()
    assert latest.startswith("Sample RX · ID 003")
    tab("Previous sample")
    assert sample_frame() != latest
    tab("Next sample")
    tab("ESC 001 · Master 002")
    wait("No feedback received")
    tab("ESC 011 · Master 003")
    assert sample_frame() == latest
    tab("Mark this sample as point A")
    tab("Previous sample")
    wait("A ", prefix=True)
    tab("Waveform file")
    edit("CSV path", "wave.csv")
    tab("Save samples")
    wait("Saved 2 samples")
    tab("Open waveform file")
    wait("wave.csv")
    tab("Close waveform file")
    tab("Disconnect")
    wait("Disconnected by operator", prefix=True)
    tab("vcan0")
    tab("Connect")
    wait("Connected")
    tab("Two CANopen nodes and a motor")
    tab("Start virtual motors")
    wait("Virtual motors running: Two CANopen nodes and a motor")
    tab("CANopen")
    tab("Read EDS from node")
    wait("Loaded 33 objects from node 2 (0x1021)")
    tab("PDO mapping")
    tab("Read from node")
    wait("TPDO1 of node 2: enabled, 1 entries, 16 bits")
    edit("Filter", "606")
    for _ in range(2):
        tab("6064  Position actual value")
        tab("Add selected entry")
    assert any("80 bits mapped" in n for _, n, _, _ in tree()), "no reason before sending"
    tab("Remove 1")
    tab("Apply to node")
    applied = "TPDO1 of node 2 applied and read back: enabled, 2 entries, 64 bits"
    wait(applied)
    tab(applied, activate=False)
    tab("Disconnect")
    wait("Disconnected by operator", prefix=True)
    time.sleep(1.4)
    tab("Reference")
    tab("State E: Overload", activate=False)
    # Orca handles a focus change after the next event and writes its log
    # late; test-orca.sh checks this row after exit.
    key("Tab")
    time.sleep(5)
    print(
        "keyboard register edits + driving + waveform files + CANopen PDO + reference passed",
        flush=True,
    )
finally:
    app.terminate()
    app.wait(timeout=8)
