#!/usr/bin/env python3
"""A synthetic MPEG-TS clip with North American closed captions.

ffmpeg encodes a test pattern as H.264 (libx264, an access unit delimiter
before each frame, no B-frames); this script then puts an ATSC A/53 caption
SEI (user_data_registered_itu_t_t35, "GA94", cc_data) after each delimiter,
and ffmpeg copies the result into MPEG-TS. The captions are CEA-608 pop-on
text, all invented:

  CC1 (field 1, channel 1)  "SYNTHETIC CC1 CAPTION"
  CC3 (field 2, channel 1)  "SYNTHETIC CC3 CAPTION"

CC2 and CC4 carry nothing. Each caption shows for about a second, then the
screen clears, every two seconds, so a player that joins late still sees
one. The output is deterministic for a given ffmpeg.

  python3 -I tools/make-cc-fixture.py OUT.ts [--seconds 4]

The committed copy is crates/iptv-player-mpv/fixtures/cc608.ts (the
desktop player's test reads it; the Android host's device check serves it).
"""

import argparse
import os
import subprocess
import sys
import tempfile

FPS_NUM, FPS_DEN = 30000, 1001
PERIOD = 60  # frames between captions (about 2 s)
TEXT = {1: "SYNTHETIC CC1 CAPTION", 3: "SYNTHETIC CC3 CAPTION"}


def odd(byte):
    """`byte` (7 bits) with CEA-608's odd parity bit."""
    byte &= 0x7F
    return byte | (0x80 if bin(byte).count("1") % 2 == 0 else 0)


def pairs(field, text):
    """The byte pairs of one pop-on caption on channel 1 of `field`, then
    an erase: control codes doubled, as broadcasters send them."""
    misc = 0x14 if field == 1 else 0x15  # CEA-608: field 2 uses 0x15
    out = []
    for code in [(misc, 0x20), (misc, 0x2E), (0x14, 0x60)]:  # RCL; ENM; PAC row 15
        out += [code, code]
    padded = text + (" " if len(text) % 2 else "")
    out += [(ord(padded[i]), ord(padded[i + 1])) for i in range(0, len(padded), 2)]
    out += [(misc, 0x2F), (misc, 0x2F)]  # EOC: show it
    return out


def erase(field):
    misc = 0x14 if field == 1 else 0x15
    return [(misc, 0x2C), (misc, 0x2C)]  # EDM


def schedule(frames):
    """Per frame, the (field 1, field 2) byte pair to send; None pads."""
    plan = [[None, None] for _ in range(frames)]
    for start in range(0, frames, PERIOD):
        for index, field in ((0, 1), (1, 3)):
            show = pairs(1 if field == 1 else 2, TEXT[field])
            clear = erase(1 if field == 1 else 2)
            for i, pair in enumerate(show):
                if start + i < frames:
                    plan[start + i][index] = pair
            for i, pair in enumerate(clear):
                at = start + PERIOD // 2 + i
                if at < frames:
                    plan[at][index] = pair
    return plan


def sei(field1, field2):
    """An H.264 SEI NAL unit carrying one frame's cc_data (A/53 part 4)."""
    cc = bytearray([0x40 | 2, 0xFF])  # process_cc_data_flag, cc_count = 2; em_data
    for cc_type, pair in ((0, field1), (1, field2)):
        b1, b2 = pair if pair else (0x00, 0x00)
        cc += bytes([0xF8 | 0x04 | cc_type, odd(b1), odd(b2)])  # marker, cc_valid
    cc.append(0xFF)  # marker_bits
    payload = bytes([0xB5, 0x00, 0x31]) + b"GA94" + bytes([0x03]) + bytes(cc)
    rbsp = bytes([4, len(payload)]) + payload + bytes([0x80])  # T.35, size, trailing
    escaped = bytearray()
    zeros = 0
    for byte in rbsp:
        if zeros >= 2 and byte <= 3:
            escaped.append(3)
            zeros = 0
        escaped.append(byte)
        zeros = zeros + 1 if byte == 0 else 0
    return b"\x00\x00\x00\x01\x06" + bytes(escaped)


def nal_units(stream):
    """The Annex B `stream`'s NAL units, each with its start code."""
    starts = []
    i = 0
    while True:
        i = stream.find(b"\x00\x00\x01", i)
        if i < 0:
            break
        begin = i - 1 if i > 0 and stream[i - 1] == 0 else i
        starts.append((begin, i + 3))
        i += 3
    for n, (begin, header) in enumerate(starts):
        end = starts[n + 1][0] if n + 1 < len(starts) else len(stream)
        yield stream[begin:end], stream[header] & 0x1F


def main():
    parser = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    parser.add_argument("out")
    parser.add_argument("--seconds", type=float, default=4.0)
    args = parser.parse_args()
    frames = int(args.seconds * FPS_NUM / FPS_DEN)
    with tempfile.TemporaryDirectory() as tmp:
        raw = os.path.join(tmp, "plain.h264")
        captioned = os.path.join(tmp, "cc.h264")
        ffmpeg = ["ffmpeg", "-nostdin", "-loglevel", "error", "-y"]
        subprocess.run(
            ffmpeg
            + ["-f", "lavfi", "-i", f"smptebars=size=320x180:rate={FPS_NUM}/{FPS_DEN}"]
            + ["-frames:v", str(frames), "-c:v", "libx264", "-preset", "veryfast"]
            + ["-x264-params", "aud=1:keyint=30:bframes=0:threads=1"]
            + ["-pix_fmt", "yuv420p", "-f", "h264", raw],
            check=True,
        )
        with open(raw, "rb") as f:
            stream = f.read()
        plan = schedule(frames)
        out = bytearray()
        frame = 0
        for nal, kind in nal_units(stream):
            out += nal
            if kind == 9:  # access unit delimiter: this frame's SEI after it
                if frame < len(plan):
                    out += sei(*plan[frame])
                frame += 1
        if frame != frames:
            sys.exit(f"expected {frames} access units, found {frame}")
        with open(captioned, "wb") as f:
            f.write(out)
        subprocess.run(
            ffmpeg
            + ["-r", f"{FPS_NUM}/{FPS_DEN}", "-f", "h264", "-i", captioned]
            + ["-c", "copy", "-f", "mpegts", "-mpegts_flags", "+initial_discontinuity"]
            + ["-fflags", "+bitexact", "-metadata", "service_provider=Synthetic"]
            + ["-metadata", "service_name=Synthetic captions", args.out],
            check=True,
        )
    print(f"wrote {args.out}: {frames} frames, CC1 and CC3")


if __name__ == "__main__":
    main()
