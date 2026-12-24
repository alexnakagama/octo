#!/usr/bin/env python3
"""Measure the CPU octo uses while panes stream output (Linux only).

Usage: bench-output.py <octo-binary>

Runs a daemon and an attached client in a 200x50 terminal, has 4 panes print,
and reports the CPU time of both processes and the bytes the client wrote to
its terminal. Everything lives in a temporary directory and its own session.
"""

import fcntl
import os
import pty
import shutil
import signal
import struct
import subprocess
import sys
import tempfile
import termios
import threading
import time

PANES = 4
ROWS, COLS = 50, 200
PACED_SECONDS = 10
PACED_LINE_GAP = 0.001
FLOOD_LINES = 500_000
# Time for the last output to reach the client after the panes finish.
SETTLE = 1.0
TIMEOUT = 300


def line(i):
    return f"{i:08d} the quick brown fox jumps over the lazy dog, again and again\n"


def emit(mode, go, done):
    """What runs inside a pane: wait for `go`, print, create `done`, stay alive."""
    while not os.path.exists(go):
        time.sleep(0.01)
    if mode == "paced":
        start = time.monotonic()
        for i in range(int(PACED_SECONDS / PACED_LINE_GAP)):
            wait = start + i * PACED_LINE_GAP - time.monotonic()
            if wait > 0:
                time.sleep(wait)
            os.write(1, line(i).encode())
    else:
        for i in range(FLOOD_LINES):
            sys.stdout.write(line(i))
        sys.stdout.flush()
    open(done, "w").close()
    while True:
        time.sleep(3600)


def cpu_seconds(pid):
    with open(f"/proc/{pid}/stat") as f:
        # The command name may hold spaces, so split after it.
        fields = f.read().rsplit(")", 1)[1].split()
    return (int(fields[11]) + int(fields[12])) / os.sysconf("SC_CLK_TCK")


def wait_for(what, ready):
    deadline = time.monotonic() + TIMEOUT
    while not ready():
        if time.monotonic() > deadline:
            raise RuntimeError(f"timed out waiting for {what}")
        time.sleep(0.01)


def run(binary, mode):
    with tempfile.TemporaryDirectory(prefix="ob-") as tmp:
        env = {k: v for k, v in os.environ.items() if not k.startswith("OCTO_")}
        env["TERM"] = "xterm-256color"
        for name in ("RUNTIME_DIR", "STATE_HOME", "CONFIG_HOME", "CACHE_HOME"):
            path = os.path.join(tmp, name.split("_")[0].lower())
            os.mkdir(path, 0o700)
            env[f"XDG_{name}"] = path
        session = f"bench-{os.getpid()}-{mode}"
        octo = [binary, "--session", session]
        go = os.path.join(tmp, "go")
        done = [os.path.join(tmp, f"done-{i}") for i in range(PANES)]
        socket = os.path.join(env["XDG_RUNTIME_DIR"], "octo", f"{session}.sock")

        server = subprocess.Popen(
            octo + ["server"],
            env=env,
            stdin=subprocess.DEVNULL,
            stdout=subprocess.DEVNULL,
            stderr=subprocess.DEVNULL,
        )
        client = None
        try:
            wait_for("the daemon", lambda: os.path.exists(socket))
            for i in range(PANES):
                pane = [sys.executable, os.path.abspath(__file__), "--emit", mode, go, done[i]]
                subprocess.run(
                    octo + ["new", "--name", f"p{i}", "--cwd", tmp, "--"] + pane,
                    env=env,
                    check=True,
                    stdout=subprocess.DEVNULL,
                )

            client, master = pty.fork()
            if client == 0:
                size = struct.pack("HHHH", ROWS, COLS, 0, 0)
                fcntl.ioctl(0, termios.TIOCSWINSZ, size)
                os.execve(binary, octo + ["--notify", "off", "attach"], env)

            written = [0]

            def drain():
                while True:
                    try:
                        data = os.read(master, 65536)
                    except OSError:
                        return
                    if not data:
                        return
                    written[0] += len(data)

            reader = threading.Thread(target=drain, daemon=True)
            reader.start()
            # The client probes the terminal before its first frame, which
            # takes a while here since nothing answers. Then let the pane
            # resizes pass before measuring.
            wait_for("the first frame", lambda: written[0] > 1000)
            time.sleep(SETTLE)
            if os.waitpid(client, os.WNOHANG)[0]:
                client = None
                raise RuntimeError("the client exited early")

            before = (cpu_seconds(client), cpu_seconds(server.pid), written[0])
            open(go, "w").close()
            wait_for("the panes", lambda: all(map(os.path.exists, done)))
            time.sleep(SETTLE)
            after = (cpu_seconds(client), cpu_seconds(server.pid), written[0])
            return [a - b for a, b in zip(after, before)]
        finally:
            if client:
                os.kill(client, signal.SIGKILL)
                os.waitpid(client, 0)
            # Stops the panes too, which killing the daemon alone would not.
            subprocess.run(
                octo + ["kill-server", "--forget"],
                env=env,
                stdout=subprocess.DEVNULL,
                stderr=subprocess.DEVNULL,
            )
            try:
                server.wait(timeout=10)
            except subprocess.TimeoutExpired:
                server.kill()
                server.wait()


def main():
    if len(sys.argv) == 5 and sys.argv[1] == "--emit":
        emit(*sys.argv[2:])
    if len(sys.argv) != 2:
        sys.exit(__doc__)
    binary = shutil.which(sys.argv[1])
    if binary is None:
        sys.exit(f"not an executable: {sys.argv[1]}")
    binary = os.path.abspath(binary)
    # So that `finally` still stops the children.
    signal.signal(signal.SIGTERM, lambda *_: sys.exit(1))
    print(f"{'run':<8}{'client CPU s':>14}{'daemon CPU s':>14}{'client bytes':>16}")
    for mode in ("paced", "flood"):
        client, daemon, written = run(binary, mode)
        print(f"{mode:<8}{client:>14.2f}{daemon:>14.2f}{written:>16}")


if __name__ == "__main__":
    main()
