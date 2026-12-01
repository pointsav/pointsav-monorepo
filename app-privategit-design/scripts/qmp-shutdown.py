#!/usr/bin/env python3
# SPDX-License-Identifier: Apache-2.0
# SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.
#
# qmp-shutdown.py — send a QEMU Machine Protocol `system_powerdown` request
# over a QMP unix socket.
#
# Ported verbatim (2026-08-06) from project-totebox's
# app-orchestration-command/scripts/qmp-shutdown.py — mechanism is fully
# generic (socket path is a CLI arg, nothing product-specific in the QMP
# exchange itself). Same limitation applies here, not re-tested separately:
# this guest's client_vm/linux.dts (shared across os-totebox/
# app-orchestration-slm/app-orchestration-command builds) declares no
# ACPI/power-button/GPIO device, so QEMU has nothing to deliver
# `system_powerdown` to inside the guest. The command below succeeds at the
# QMP protocol level but the guest's own SIGTERM handler never fires.
# Kept as a real, working QMP client (useful building block for a future
# real fix) — not as a claim that running this achieves graceful shutdown
# today.
#
# Usage: qmp-shutdown.py /run/app-privategit-design/qmp.sock [timeout_seconds]
#
# Exit 0 once the QMP handshake + system_powerdown command both succeed.
# This does NOT wait for the guest to actually finish shutting down — the
# caller (systemd's ExecStop, via TimeoutStopSec) owns that wait, matching
# systemd's own stop-then-verify convention.

import json
import socket
import sys

sock_path = sys.argv[1]
timeout = float(sys.argv[2]) if len(sys.argv) > 2 else 5.0

s = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
s.settimeout(timeout)
s.connect(sock_path)

def read_json(sock):
    buf = b""
    while not buf.endswith(b"\r\n") and b"}\n" not in buf and b"}\r\n" not in buf:
        chunk = sock.recv(4096)
        if not chunk:
            break
        buf += chunk
    return buf

# QMP handshake: server sends a greeting first, then expects capabilities negotiation.
greeting = read_json(s)
if b"QMP" not in greeting:
    sys.stderr.write(f"qmp-shutdown: unexpected greeting: {greeting!r}\n")
    sys.exit(1)

s.sendall(json.dumps({"execute": "qmp_capabilities"}).encode() + b"\n")
cap_reply = read_json(s)
if b"return" not in cap_reply:
    sys.stderr.write(f"qmp-shutdown: capabilities negotiation failed: {cap_reply!r}\n")
    sys.exit(1)

s.sendall(json.dumps({"execute": "system_powerdown"}).encode() + b"\n")
powerdown_reply = read_json(s)
if b"return" not in powerdown_reply:
    sys.stderr.write(f"qmp-shutdown: system_powerdown rejected: {powerdown_reply!r}\n")
    sys.exit(1)

s.close()
print("qmp-shutdown: system_powerdown accepted")
