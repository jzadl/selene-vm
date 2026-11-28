#!/usr/bin/env python3
"""Capture a PNG screenshot from a running QEMU instance via QMP screendump."""
import json
import socket
import sys
import time
from pathlib import Path


def main():
    if len(sys.argv) < 3:
        print("usage: qmp-screendump.py <qmp.sock> <out.png>", file=sys.stderr)
        sys.exit(2)
    sock_path, out_png = sys.argv[1], sys.argv[2]
    Path(out_png).parent.mkdir(parents=True, exist_ok=True)
    s = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
    s.settimeout(10)
    s.connect(sock_path)
    s.recv(4096)  # QMP greeting
    s.sendall(b'{"execute":"qmp_capabilities"}\n')
    s.recv(4096)
    cmd = json.dumps({
        "execute": "screendump",
        "arguments": {"filename": out_png, "format": "png"},
    }) + "\n"
    s.sendall(cmd.encode())
    time.sleep(0.5)
    resp = s.recv(4096).decode(errors="replace")
    s.close()
    print(f"QMP screendump -> {out_png}: {resp.strip()}")


if __name__ == "__main__":
    main()
