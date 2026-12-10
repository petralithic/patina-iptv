"""Check service discovery and rendering in a candidate desktop libmpv."""

import argparse
import ctypes as C
from pathlib import Path
import time

from smoke import Runtime

FIXTURES = Path(__file__).resolve().parents[2] / "crates/iptv-player-mpv/fixtures"


def check(runtime, file, services, selected):
    dll = runtime.dll
    handle = dll.mpv_create()
    if not handle:
        raise RuntimeError("mpv_create returned null")
    options = {"config": "no", "vo": "null", "ao": "null", "sid": "no", "hwdec": "no", "idle": "yes",
               "keep-open": "yes", "terminal": "no", "autoload-files": "no", "speed": "2"}
    try:
        for name, value in options.items():
            runtime.check(dll.mpv_set_option_string(handle, name.encode(), value.encode()), name)
        runtime.check(dll.mpv_initialize(handle), "initialize")
        load = (C.c_char_p * 3)(b"loadfile", str(file.resolve()).encode(), None)
        runtime.check(dll.mpv_command(handle, load), "load synthetic captions")
        deadline = time.monotonic() + 10
        found = {}
        caption = ""
        chosen = False
        expected_text = f"SYNTHETIC {selected} CAPTION" if selected else ""
        while time.monotonic() < deadline:
            dll.mpv_wait_event(handle, 0.025)
            count = int(runtime.text(handle, "track-list/count") or 0)
            found = {
                runtime.text(handle, f"track-list/{index}/title"): runtime.text(handle, f"track-list/{index}/id")
                for index in range(count)
                if runtime.text(handle, f"track-list/{index}/type") == "sub"
            }
            if set(found) != services:
                continue
            if not chosen and selected:
                if runtime.text(handle, "sid") != "no" or runtime.text(handle, "sub-text"):
                    raise RuntimeError("Closed captions played before selection")
                runtime.check(dll.mpv_set_property_string(handle, b"sid", found[selected].encode()), selected)
                chosen = True
            caption = (runtime.text(handle, "sub-text") or "").strip()
            if caption == expected_text and (selected or (runtime.position(handle) or 0) >= 1):
                print(f"PASS {file.name}: {sorted(found)}, selected {selected or 'Off'}")
                return
        raise RuntimeError(f"{file.name}: expected {sorted(services)} and {expected_text!r}, got {found} and {caption!r}")
    finally:
        dll.mpv_terminate_destroy(handle)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--library", type=Path, required=True)
    args = parser.parse_args()
    runtime = Runtime(args.library)
    all_services = {"CC1", "CC2", "CC3", "CC4"}
    for service in sorted(all_services):
        check(runtime, FIXTURES / "cc608-all.ts", all_services, service)
    check(runtime, FIXTURES / "cc608.ts", {"CC1", "CC3"}, "CC3")
    check(runtime, Path(__file__).with_name("smoke-h264.mp4"), set(), None)


if __name__ == "__main__":
    main()
