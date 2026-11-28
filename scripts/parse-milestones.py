#!/usr/bin/env python3
"""Parse QEMU serial log for Linux/Android boot milestones."""
import json
import sys
from pathlib import Path

MILESTONES = [
    ("kernel_start", ["Booting Linux on physical CPU", "Linux version "]),
    ("init_first_stage", ["init first stage started", "/init", "Run /init as init process"]),
    ("init_second_stage", ["init second stage started", "init: init second stage"]),
    ("service_start", ["starting service ", "init: starting service", "healthd", "adbd"]),
]

def main():
    if len(sys.argv) < 3:
        print("usage: parse-milestones.py <serial.log> <out.json>", file=sys.stderr)
        sys.exit(2)
    log_path = Path(sys.argv[1])
    out_path = Path(sys.argv[2])
    text = log_path.read_text(errors="replace") if log_path.is_file() else ""
    lines = text.splitlines()
    results = {}
    for key, patterns in MILESTONES:
        hit = None
        for idx, line in enumerate(lines, 1):
            if any(p in line for p in patterns):
                hit = {"line": idx, "text": line[:200]}
                break
        results[key] = hit
    out_path.parent.mkdir(parents=True, exist_ok=True)
    out_path.write_text(json.dumps({
        "log_file": str(log_path),
        "total_lines": len(lines),
        "milestones": results,
    }, indent=2) + "\n")
    print(f"Wrote {out_path} ({len(lines)} lines)")

if __name__ == "__main__":
    main()
