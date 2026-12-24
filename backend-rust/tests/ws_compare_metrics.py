"""Compare successful paired Linux resource baselines from the same CI job."""
import json
import pathlib
import sys

PHASES = ("baseline_idle", "opening", "loaded_idle", "interactive", "recovery")
LATENCIES = {
    "health": 20,
    "authenticated_session_list": 20,
    "terminal_command_roundtrip": 16,
    "ticket_and_upgrade": 32,
}


def load_report(path, profile):
    report = json.loads(pathlib.Path(path).read_text())
    assert report["schema_version"] == 1
    assert report["build_profile"] == profile
    assert report["recovered"] and report["failure_type"] is None
    assert report["opened_sockets"] == 32
    assert report["planned_load"] == {"pty_sessions": 16, "websockets": 32, "owners": 8}
    assert report["binary_bytes"] > 0
    assert len(report["binary_sha256"]) == 64
    assert set(report["phases"]) == set(PHASES)
    for key, count in LATENCIES.items():
        assert report["latency"][key]["count"] == count
    return report


def delta(debug, release):
    return {
        "debug": debug,
        "release": release,
        "absolute_change": round(release - debug, 4),
        # A negative percentage means a decrease, not necessarily an
        # improvement (e.g. thread counts or CPU utilization).
        "percent_change": round(100 * (release - debug) / debug, 2) if debug else None,
    }


def compare(debug, release):
    for key in ("scope", "platform", "machine", "logical_cpus_visible", "planned_load"):
        assert debug[key] == release[key], f"Unmatched comparison field: {key}"
    assert debug["binary_sha256"] != release["binary_sha256"], "Identical build binaries"
    phases = {}
    for phase in PHASES:
        before, after = debug["phases"][phase], release["phases"][phase]
        phases[phase] = {
            key: delta(before[key], after[key])
            for key in ("duration_s", "cpu_seconds", "cpu_percent_one_core")
            if before[key] is not None and after[key] is not None
        }
        for key in ("rss_kib", "threads", "fds"):
            phases[phase][key] = {
                measure: delta(before[key][measure], after[key][measure])
                for measure in ("first", "peak", "last")
            }
    return {
        "schema_version": 1,
        "scope": debug["scope"],
        "method": "Sequential paired runs on one Linux CI runner; one observation per profile",
        "planned_load": debug["planned_load"],
        "binary_bytes": delta(debug["binary_bytes"], release["binary_bytes"]),
        "binary_sha256": {profile: report["binary_sha256"]
                          for profile, report in (("debug", debug), ("release", release))},
        "phases": phases,
        "latency": {
            name: {key: delta(debug["latency"][name][key], release["latency"][name][key])
                   for key in ("median_ms", "p95_ms", "max_ms")}
            for name in LATENCIES
        },
        "notes": [
            "Percent change uses debug as denominator; null when debug is zero.",
            "Sampled RSS peaks and short CPU phases are approximate.",
            "Runner scheduling, cache effects and fixed execution order can bias results.",
            "No hardware-specific performance pass/fail thresholds.",
        ],
    }


def main():
    debug_path, release_path, output_path = sys.argv[1:]
    result = compare(load_report(debug_path, "debug"), load_report(release_path, "release"))
    pathlib.Path(output_path).write_text(json.dumps(result, indent=2) + "\n")
    print("RESOURCE_COMPARISON " + json.dumps(result, sort_keys=True), flush=True)


if __name__ == "__main__":
    main()
