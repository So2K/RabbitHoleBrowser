#!/usr/bin/env python3
"""Check one Android lab launch, stop, rejected bind and successful reload."""

import argparse
import re
import sys
from pathlib import Path


def verify(lines):
    # Correlate the PID in the threadtime prefix with the reported identifiers.
    # Ignore unrelated tags.
    rows = []
    for line in lines:
        match = re.match(r"\S+\s+\S+\s+(\d+)\s+\d+\s+\w\s+(?:RHIsolation|RabbitHole)\s*:\s*(.*)", line)
        if match:
            rows.append((int(match[1]), match[2]))
    boots = [(n, pid) for n, (pid, text) in enumerate(rows) if "lab app pid=" in text]
    if not boots:
        raise ValueError("No lab launch in the threadtime log")
    boot, app = boots[-1]

    def find(pattern, start, pid=app, end=None):
        for i in range(start, len(rows) if end is None else end):
            source, message = rows[i]
            if source == pid and (match := re.search(pattern, message)):
                return i, match
        raise ValueError(f"Missing event from pid {pid} after row {start}: {pattern}")

    _, launch = find(rf"lab app pid={app} mode=isolated network control OK port=\d+ bytes=(\d+)", boot)
    size = int(launch[1])
    start = boots[-2][0] + 1 if len(boots) > 1 else 0
    find(r"lab IPC checks OK payload_limit=67108864 fd_limit=8 truncation CLOEXEC EOF", start, end=boot)
    find(r"lab shared memory OK size snapshot reuse budget; shrink refused:", start, end=boot)

    def check_frame(start):
        bind, identity = find(rf"Binder id=(\d+) slot=\d+ app pid={app} uid=(\d+) renderer pid=(\d+) uid=(\d+)", start)
        key, uid, child, child_uid = map(int, identity.groups())
        if uid == child_uid or app == child or child <= 0:
            raise ValueError("Browser and service must have distinct PIDs and UIDs")
        find(rf"Private file control OK id={key} before app pid={app} uid={uid}\b", start, end=bind)
        native, _ = find(rf"isolation id={key} native pid={child} uid={child_uid}\b", bind, child)
        private, _ = find(r"isolation direct private file (?:DENIED .*os error (?:1|13)\)|.*os error 2\); app data directory errno=Some\((?:1|2|13)\))", native, child)
        tcp, _ = find(r"isolation direct loopback TCP DENIED .*os error (?:1|13)\)", private, child)
        post, _ = find(rf"Private file control OK id={key} after app pid={app} uid={uid}\b", tcp)
        ready, _ = find(rf"isolation id={key} Hello -> Sandbox verified", post)
        nav, route = find(rf"isolation id={key} broker request \d+ for lab site=127\.0\.0\.1 navigation=Some\(\((\d+), (\d+)\)\)", ready)
        served, _ = find(rf"lab loopback site=A path=/ status=200 OK bytes={size}\b", nav)
        frame, grant = find(rf"isolation id={key} tab={route[1]} epoch={route[2]} first shared frame grant=[1-9]\d* bytes=([1-9]\d*)", served)
        ui, _ = find("lab UI received first frame", frame)
        return ui, (key, uid, child, child_uid, int(grant[1]))

    first, (key, uid, child, child_uid, size1) = check_frame(boot)
    stop, _ = find(rf"Stopping test renderer pid={child} id={key}\b", first)
    unbound, _ = find(rf"Unbound id={key} pid={child} ready=true", stop)
    panel, _ = find("Recovery panel: Renderer stopped", stop)
    rejected, attempt = find(r"Test rejection before socket handoff id=(\d+)", max(panel, unbound))
    failed, _ = find(rf"Unbound id={attempt[1]} pid=0 ready=false", rejected)
    panel, _ = find("Recovery panel: Isolation failed", rejected)
    if any(pid == app and ("Binder id=" in msg or "lab UI received first frame" in msg)
           for pid, msg in rows[stop:max(failed, panel) + 1]):
        raise ValueError("Unexpected renderer or frame while recovery was pending")
    _, (new_key, new_uid, new_child, new_child_uid, size2) = check_frame(max(failed, panel))
    if new_uid != uid or new_child == child or len({key, int(attempt[1]), new_key}) != 3:
        raise ValueError("Expected the same app, three distinct bindings and a fresh renderer")
    return (f"PASS app {app}/{uid}, renderer {child}/{child_uid} -> {new_child}/{new_child_uid}, "
            f"shared frames {size1} and {size2} bytes")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("log", type=Path, help="adb logcat -v threadtime capture")
    args = parser.parse_args()
    try:
        with args.log.open(encoding="utf-8", errors="replace") as log:
            print(verify(log))
    except (ValueError, OSError) as exc:
        sys.exit(f"FAIL {exc}")


if __name__ == "__main__":
    main()
