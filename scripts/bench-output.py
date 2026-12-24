#!/usr/bin/env python3
"""Measure the CPU octo uses while panes stream output (Linux only).

Usage: bench-output.py <octo-binary> [scenario...]

Runs a daemon and attached clients in 200x50 terminals, has the panes print, and
reports for each scenario (all of them by default):

  wall s        until the last pane had printed everything
  client CPU s  of all clients together
  daemon CPU s
  client bytes  written by all clients to their terminals
  daemon MiB    peak memory of the daemon
  resyncs       times a client fell behind and got every pane again

A client shows one pane; the others are hidden. The scenarios with 30 panes
print as much in total as those with 4, so the difference is what panes and
clients cost. Everything lives in a temporary directory and its own session.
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
from collections import namedtuple

ROWS, COLS = 50, 200
# How long the paced and idle scenarios last.
SECONDS = 10
# Lines per second and lines, over all panes.
PACED_RATE = 4000
FLOOD_LINES = 2_000_000
# Time for the last output to reach the client after the panes finish.
SETTLE = 1.0
TIMEOUT = 300

Scenario = namedtuple("Scenario", "mode panes clients")
SCENARIOS = {
    "paced": Scenario("paced", 4, 1),
    "flood": Scenario("flood", 4, 1),
    "idle": Scenario("idle", 30, 1),
    "paced-30": Scenario("paced", 30, 1),
    "paced-30x3": Scenario("paced", 30, 3),
    "flood-30": Scenario("flood", 30, 1),
    "flood-30x3": Scenario("flood", 30, 3),
}


def line(i):
    return f"{i:08d} the quick brown fox jumps over the lazy dog, again and again\n"


def emit(mode, panes, go, done):
    """What runs inside a pane: wait for `go`, print, create `done`, stay alive."""
    while not os.path.exists(go):
        time.sleep(0.01)
    if mode == "paced":
        start = time.monotonic()
        gap = panes / PACED_RATE
        for i in range(int(SECONDS / gap)):
            wait = start + i * gap - time.monotonic()
            if wait > 0:
                time.sleep(wait)
            os.write(1, line(i).encode())
    elif mode == "idle":
        time.sleep(SECONDS)
    else:
        for i in range(FLOOD_LINES // panes):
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


def peak_mib(pid):
    with open(f"/proc/{pid}/status") as f:
        for entry in f:
            if entry.startswith("VmHWM:"):
                return int(entry.split()[1]) / 1024
    raise RuntimeError("no peak memory in /proc")


def count_resyncs(log):
    with open(log, errors="replace") as f:
        return sum("client lagged" in entry for entry in f)


def attach(binary, octo, env):
    """Starts a client in a terminal of its own. Returns its pid and a list
    holding how many bytes it has written."""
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

    threading.Thread(target=drain, daemon=True).start()
    return client, written


def wait_for(what, ready):
    deadline = time.monotonic() + TIMEOUT
    while not ready():
        if time.monotonic() > deadline:
            raise RuntimeError(f"timed out waiting for {what}")
        time.sleep(0.01)


def run(binary, name):
    mode, panes, clients = SCENARIOS[name]
    with tempfile.TemporaryDirectory(prefix="ob-") as tmp:
        env = {k: v for k, v in os.environ.items() if not k.startswith("OCTO_")}
        env["TERM"] = "xterm-256color"
        for name in ("RUNTIME_DIR", "STATE_HOME", "CONFIG_HOME", "CACHE_HOME"):
            path = os.path.join(tmp, name.split("_")[0].lower())
            os.mkdir(path, 0o700)
            env[f"XDG_{name}"] = path
        session = f"bench-{os.getpid()}-{name}"
        octo = [binary, "--session", session]
        go = os.path.join(tmp, "go")
        done = [os.path.join(tmp, f"done-{i}") for i in range(panes)]
        socket = os.path.join(env["XDG_RUNTIME_DIR"], "octo", f"{session}.sock")

        # The daemon logs each resync.
        log = os.path.join(tmp, "log")
        with open(log, "w") as out:
            server = subprocess.Popen(
                octo + ["server"],
                env=env | {"OCTO_LOG": "warn,octo_server::connection=debug"},
                stdin=subprocess.DEVNULL,
                stdout=out,
                stderr=out,
            )
        attached = []
        try:
            wait_for("the daemon", lambda: os.path.exists(socket))
            for i in range(panes):
                pane = [sys.executable, os.path.abspath(__file__), "--emit", mode, str(panes), go, done[i]]
                subprocess.run(
                    octo + ["new", "--name", f"p{i}", "--cwd", tmp, "--"] + pane,
                    env=env,
                    check=True,
                    stdout=subprocess.DEVNULL,
                )

            for _ in range(clients):
                attached.append(attach(binary, octo, env))
            # The client probes the terminal before its first frame, which
            # takes a while here since nothing answers. Then let the pane
            # resizes pass before measuring.
            wait_for("the first frames", lambda: all(w[0] > 1000 for _, w in attached))
            time.sleep(SETTLE)
            for entry in attached:
                if os.waitpid(entry[0], os.WNOHANG)[0]:
                    attached.remove(entry)
                    raise RuntimeError("a client exited early")

            def totals():
                return (
                    sum(cpu_seconds(pid) for pid, _ in attached),
                    cpu_seconds(server.pid),
                    sum(w[0] for _, w in attached),
                    count_resyncs(log),
                )

            before = totals()
            start = time.monotonic()
            open(go, "w").close()
            wait_for("the panes", lambda: all(map(os.path.exists, done)))
            wall = time.monotonic() - start
            time.sleep(SETTLE)
            client, daemon, written, resyncs = (a - b for a, b in zip(totals(), before))
            return wall, client, daemon, written, peak_mib(server.pid), resyncs
        finally:
            for pid, _ in attached:
                os.kill(pid, signal.SIGKILL)
                os.waitpid(pid, 0)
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
    if len(sys.argv) == 6 and sys.argv[1] == "--emit":
        mode, panes, go, done = sys.argv[2:]
        emit(mode, int(panes), go, done)
    if len(sys.argv) < 2 or sys.argv[1].startswith("-"):
        sys.exit(__doc__)
    names = sys.argv[2:] or list(SCENARIOS)
    for name in names:
        if name not in SCENARIOS:
            sys.exit(f"no scenario {name}; there are: {', '.join(SCENARIOS)}")
    binary = shutil.which(sys.argv[1])
    if binary is None:
        sys.exit(f"not an executable: {sys.argv[1]}")
    binary = os.path.abspath(binary)
    # So that `finally` still stops the children.
    signal.signal(signal.SIGTERM, lambda *_: sys.exit(1))
    print(
        f"{'scenario':<12}{'panes':>6}{'clients':>8}{'wall s':>8}{'client CPU s':>14}"
        f"{'daemon CPU s':>14}{'client bytes':>14}{'daemon MiB':>12}{'resyncs':>9}"
    )
    for name in names:
        wall, client, daemon, written, mib, resyncs = run(binary, name)
        _, panes, clients = SCENARIOS[name]
        print(
            f"{name:<12}{panes:>6}{clients:>8}{wall:>8.2f}{client:>14.2f}"
            f"{daemon:>14.2f}{written:>14}{mib:>12.1f}{resyncs:>9}",
            flush=True,
        )


if __name__ == "__main__":
    main()
