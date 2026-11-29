"""Linux process-only PTY/WS resource baseline. No third-party packages."""
import hashlib
import json
import os
import pathlib
import platform
import statistics
import threading
import time

from ws_live import http, issue, upgrade, verify_local_input


def snapshot(pid):
    root = pathlib.Path("/proc") / str(pid)
    fields = {}
    for line in (root / "status").read_text().splitlines():
        if ":" in line:
            key, value = line.split(":", 1)
            fields[key] = value.strip()
    # comm can contain spaces and parentheses. Parse from its final ')'.
    stat = (root / "stat").read_text().rsplit(")", 1)[1].split()
    ticks = int(stat[11]) + int(stat[12])
    return {
        "monotonic_s": time.monotonic(),
        "cpu_s": ticks / os.sysconf("SC_CLK_TCK"),
        "rss_kib": int(fields["VmRSS"].split()[0]),
        "threads": int(fields["Threads"]),
        "fds": len(list((root / "fd").iterdir())),
    }


def phase_summary(samples):
    first, last = samples[0], samples[-1]
    duration = last["monotonic_s"] - first["monotonic_s"]
    cpu = last["cpu_s"] - first["cpu_s"]
    return {
        "duration_s": round(duration, 3),
        "samples": len(samples),
        "cpu_seconds": round(cpu, 3),
        "cpu_percent_one_core": round(100 * cpu / duration, 2) if duration > 0 else None,
        **{key: {"first": first[key], "peak": max(s[key] for s in samples), "last": last[key]}
           for key in ("rss_kib", "threads", "fds")},
    }


def latency_summary(values):
    ordered = sorted(values)
    # Nearest-rank p95; small samples are intentionally descriptive only.
    rank = (95 * len(ordered) + 99) // 100
    return {
        "count": len(ordered),
        "median_ms": round(statistics.median(ordered), 3),
        "p95_ms": round(ordered[rank - 1], 3),
        "max_ms": round(ordered[-1], 3),
    }


class Sampler:
    def __init__(self, pid):
        self.pid = pid
        self.lock = threading.Lock()
        self.stop = threading.Event()
        self.samples = {}
        self.phase = None
        self.error = None
        self.thread = threading.Thread(target=self.run, daemon=True)

    def run(self):
        try:
            while not self.stop.wait(0.1):
                with self.lock:
                    if self.phase is not None:
                        self.samples[self.phase].append(snapshot(self.pid))
        except Exception as error:
            self.error = error

    def start_phase(self, phase):
        with self.lock:
            if self.phase is not None:
                self.samples[self.phase].append(snapshot(self.pid))
            self.phase = phase
            self.samples[phase] = [snapshot(self.pid)]

    def finish(self):
        self.stop.set()
        self.thread.join(timeout=5)
        assert not self.thread.is_alive(), "Sampler did not exit"
        if self.error:
            raise self.error
        with self.lock:
            if self.phase is not None:
                self.samples[self.phase].append(snapshot(self.pid))


def exercise_metrics(port, tokens, pid, report_path, binary, profile):
    assert profile in ("debug", "release")
    executable = pathlib.Path(binary)
    assert executable.parent.name == profile, "Executable path/profile mismatch"
    with executable.open("rb") as stream:
        binary_sha256 = hashlib.file_digest(stream, "sha256").hexdigest()
    binary_bytes = executable.stat().st_size
    sampler = Sampler(pid)
    sockets, sessions = [], []
    health, listings, commands, upgrades = [], [], [], []
    recovered = False
    failure = None
    sampler.thread.start()

    def timed(values, operation):
        start = time.monotonic()
        value = operation()
        values.append((time.monotonic() - start) * 1000)
        return value

    try:
        sampler.start_phase("baseline_idle")
        time.sleep(2)
        baseline = snapshot(pid)
        sampler.start_phase("opening")
        for owner in range(8):
            for index in range(2):
                session = f"metrics-{owner}-{index}"
                sessions.append(session)
                for _ in range(2):
                    status, sock = timed(upgrades, lambda: upgrade(
                        port, issue(port, tokens[owner], session), session))
                    assert status == 101, f"Upgrade returned {status}"
                    sockets.append(sock)
        assert len(sockets) == 32
        visible = http(port, "/api/sessions", tokens[0])["sessions"]
        assert {entry["id"] for entry in visible} == set(sessions)

        sampler.start_phase("loaded_idle")
        time.sleep(3)
        sampler.start_phase("interactive")
        for sock in sockets[::2]:
            timed(commands, lambda: verify_local_input(sock))
        for _ in range(20):
            timed(health, lambda: http(port, "/health"))
            timed(listings, lambda: http(port, "/api/sessions", tokens[0]))

        sampler.start_phase("recovery")
        for sock in sockets:
            sock.close()
        for session in sessions:
            http(port, f"/api/sessions/{session}", tokens[0], method="DELETE")
        assert not http(port, "/api/sessions", tokens[0])["sessions"]
        # Tokio's blocking threads can remain cached; require recovery of
        # PTY resources, not byte-for-byte allocator or pool reclamation.
        deadline = time.monotonic() + 15
        while True:
            current = snapshot(pid)
            if current["fds"] <= baseline["fds"] + 4 and current["threads"] <= baseline["threads"] + 8:
                recovered = True
                break
            assert time.monotonic() < deadline, "PTY descriptors or threads did not recover"
            time.sleep(0.1)
        time.sleep(1)
        # Structural budgets, deliberately not hardware-specific latency/CPU
        # performance gates. Sampling measures peaks, not exact high-water marks.
        peak_fds = max(s["fds"] for group in sampler.samples.values() for s in group)
        peak_threads = max(s["threads"] for group in sampler.samples.values() for s in group)
        assert peak_fds <= baseline["fds"] + 160, "Unexpected descriptor growth"
        assert peak_threads <= baseline["threads"] + 64, "Unexpected thread growth"
    except BaseException as error:
        failure = type(error).__name__
        raise
    finally:
        try:
            sampler.finish()
        finally:
            report = {
                "schema_version": 1,
                "scope": "Linux Rust server process only; excludes PTY children, kernel socket memory and test client",
                "build_profile": profile,
                "binary_bytes": binary_bytes,
                "binary_sha256": binary_sha256,
                "platform": platform.system(),
                "machine": platform.machine(),
                "logical_cpus_visible": os.cpu_count(),
                "planned_load": {"pty_sessions": 16, "websockets": 32, "owners": 8},
                "opened_sockets": len(sockets),
                "recovered": recovered,
                "failure_type": failure,
                "phases": {name: phase_summary(samples) for name, samples in sampler.samples.items()},
                "latency": {name: latency_summary(values) for name, values in (
                    ("health", health), ("authenticated_session_list", listings),
                    ("terminal_command_roundtrip", commands), ("ticket_and_upgrade", upgrades)) if values},
            }
            pathlib.Path(report_path).write_text(json.dumps(report, indent=2) + "\n")
            print("RESOURCE_BASELINE " + json.dumps(report, sort_keys=True), flush=True)
            for sock in sockets:
                sock.close()
            # On failure attempt cleanup too. The isolated fixture process
            # is always terminated by ws_live.main even if cleanup fails.
            if not recovered:
                for session in sessions:
                    try:
                        http(port, f"/api/sessions/{session}", tokens[0], method="DELETE")
                    except OSError:
                        pass
