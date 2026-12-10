#!/usr/bin/env python3
"""A synthetic MPEG-TS clip with North American closed captions.

ffmpeg encodes a test pattern as H.264 (libx264, an access unit delimiter
before each frame, no B-frames); this script then puts an ATSC A/53 caption
SEI (user_data_registered_itu_t_t35, "GA94", cc_data) after each delimiter,
and ffmpeg copies the result into MPEG-TS. The captions are CEA-608 pop-on
text, all invented:

  CC1 (field 1, channel 1)  "SYNTHETIC CC1 CAPTION"
  CC3 (field 2, channel 1)  "SYNTHETIC CC3 CAPTION"

By default CC2 and CC4 carry nothing. Pass `--channels 1,2,3,4` to exercise
both services in each field. The captions repeat every two seconds so a
player joining late still sees them. Output is deterministic for a given ffmpeg.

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


def odd(byte):
    """`byte` (7 bits) with CEA-608's odd parity bit."""
    byte &= 0x7F
    return byte | (0x80 if bin(byte).count("1") % 2 == 0 else 0)


def caption_pairs(channel):
    """Repeated pop-on controls and printable pairs for one 608 service."""
    channel_bit = 0x08 if channel % 2 == 0 else 0
    misc = (0x14 if channel <= 2 else 0x15) | channel_bit
    out = []
    for code in [(misc, 0x20), (misc, 0x2E), (0x14 | channel_bit, 0x60)]:
        out += [code, code]
    text = f"SYNTHETIC CC{channel} CAPTION "
    out += [(ord(text[i]), ord(text[i + 1])) for i in range(0, len(text), 2)]
    out += [(misc, 0x2F), (misc, 0x2F)]  # EOC: show it
    return out, [(misc, 0x2C), (misc, 0x2C)]


def schedule(frames, channels):
    """The two fields can carry one pair each per frame."""
    plan = [[None, None] for _ in range(frames)]
    for field, numbers in enumerate(((1, 2), (3, 4))):
        services = [channel for channel in numbers if channel in channels]
        for slot, channel in enumerate(services):
            show, clear = caption_pairs(channel)
            # Send the first caption, then the second. Each erase addresses
            # its own service even after the field switched.
            clear_at = 30 if len(services) == 1 else 40 + 16 * slot
            for start in range(0, frames, PERIOD):
                for offset, pairs in ((20 * slot, show), (clear_at, clear)):
                    for i, pair in enumerate(pairs, start + offset):
                        if i < frames:
                            plan[i][field] = pair
    return plan


def channels_arg(value):
    try:
        channels = {int(part) for part in value.split(",")}
    except ValueError as error:
        raise argparse.ArgumentTypeError("expected comma-separated CC numbers") from error
    if not channels <= {1, 2, 3, 4}:
        raise argparse.ArgumentTypeError("caption channels range from 1 to 4")
    return sorted(channels)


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
    parser.add_argument("--channels", type=channels_arg, default=[1, 3])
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
        plan = schedule(frames, args.channels)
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
    print(f"wrote {args.out}: {frames} frames, " + ", ".join(f"CC{n}" for n in args.channels))


if __name__ == "__main__":
    main()
