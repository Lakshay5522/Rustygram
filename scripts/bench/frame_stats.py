#!/usr/bin/env python3
"""Summarise `adb shell dumpsys gfxinfo <pkg> framestats` into frame-time stats.

Usage: frame_stats.py <framestats.txt> [--json]

Columns are located by header name, so this works across Android versions that
add or remove fields. Frame duration is (FrameCompleted - IntendedVsync) in ms,
which is what the user actually experiences as latency for that frame.

Exit code is non-zero when no frame data is present, so a benchmark run that
silently collected nothing cannot be reported as a result.
"""

import json
import re
import sys

JANK_MS = 16.67  # 60 Hz budget; use 8.33 for 120 Hz panels


def parse(path):
    header = None
    frames = []
    with open(path, encoding="utf-8", errors="replace") as handle:
        for raw in handle:
            line = raw.strip()
            if header is None:
                if line.startswith("Flags,"):
                    header = line.split(",")
                continue
            if not line or not re.match(r"^-?\d", line):
                if frames:
                    break
                continue
            parts = line.split(",")
            if len(parts) != len(header):
                continue
            row = dict(zip(header, parts))
            try:
                start = int(row["IntendedVsync"])
                end = int(row["FrameCompleted"])
            except (KeyError, ValueError):
                continue
            if start <= 0 or end <= 0 or end < start:
                continue
            frames.append((end - start) / 1e6)
    return frames


def percentile(sorted_values, pct):
    if not sorted_values:
        return 0.0
    index = min(len(sorted_values) - 1, int(round((pct / 100.0) * (len(sorted_values) - 1))))
    return sorted_values[index]


def main():
    if len(sys.argv) < 2:
        print("usage: frame_stats.py <framestats.txt> [--json]", file=sys.stderr)
        return 2

    frames = parse(sys.argv[1])
    if not frames:
        print("no frame data found in", sys.argv[1], file=sys.stderr)
        return 1

    ordered = sorted(frames)
    stats = {
        "frames": len(ordered),
        "jank_pct": round(100.0 * sum(1 for f in ordered if f > JANK_MS) / len(ordered), 2),
        "mean_ms": round(sum(ordered) / len(ordered), 2),
        "p50_ms": round(percentile(ordered, 50), 2),
        "p90_ms": round(percentile(ordered, 90), 2),
        "p95_ms": round(percentile(ordered, 95), 2),
        "p99_ms": round(percentile(ordered, 99), 2),
        "max_ms": round(ordered[-1], 2),
    }

    if "--json" in sys.argv:
        print(json.dumps(stats))
        return 0

    print(f"frames      : {stats['frames']}")
    print(f"jank >16.7ms: {stats['jank_pct']}%")
    print(f"mean        : {stats['mean_ms']} ms")
    print(f"p50 / p90   : {stats['p50_ms']} / {stats['p90_ms']} ms")
    print(f"p95 / p99   : {stats['p95_ms']} / {stats['p99_ms']} ms")
    print(f"max         : {stats['max_ms']} ms")
    return 0


if __name__ == "__main__":
    sys.exit(main())
