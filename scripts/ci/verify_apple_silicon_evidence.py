#!/usr/bin/env python3
"""Read-only consistency check of exported Apple Silicon backup evidence.

This does NOT authenticate evidence or prove VM isolation, native execution,
or the integrity of the GitHub Actions required check.
"""
import argparse
import hashlib
import json
from pathlib import Path
import re
import stat

TARGET = "aarch64-apple-darwin"
TOOLCHAIN = "1.100.1"
REVIEWED_SHA = "70108b34001071a5274486bfa24135fe1bd74dce"
COMMANDS = ("clone", "checkout", "rust-version", "xcode-version", "build", "codex-native")
STEPS = ("clone", "checkout", "rust-version", "rust-1.100.1-arm64-policy",
         "xcode-version", "xcode-16.2-policy", "build", "codex-native")
LOG_LIMIT = 16 * 1024 * 1024
JSON_LIMIT = 128 * 1024


def check_regular_file(path, limit):
    info = path.lstat()
    if not stat.S_ISREG(info.st_mode) or info.st_size > limit:
        raise ValueError(f"Not a bounded regular file: {path.name}")


def verify(directory, expected_commit):
    if expected_commit != REVIEWED_SHA:
        raise ValueError("Expected reviewed R07 commit only")
    directory = Path(directory)
    if not directory.is_dir() or directory.is_symlink():
        raise ValueError("Evidence must be a real directory")
    result = directory / "result.json"
    check_regular_file(result, JSON_LIMIT)
    with result.open("rb") as stream:
        record = json.load(stream)
    if not isinstance(record, dict):
        raise ValueError("Invalid evidence object")
    expected = {"schema": 1, "commit": expected_commit, "target": TARGET,
                "toolchain": TOOLCHAIN, "status": "success",
                "runner": "operator-disposable-vm",
                "vm_isolation": "operator-attested-not-machine-verified"}
    for name, value in expected.items():
        if record.get(name) != value or type(record.get(name)) is not type(value):
            raise ValueError(f"Invalid evidence field: {name}")
    if not isinstance(record.get("macos"), str) or not re.fullmatch(r"15(?:\.\d+){1,3}", record["macos"]):
        raise ValueError("Expected macOS 15 guest")
    if record.get("rust") != {"host": TARGET, "release": TOOLCHAIN}:
        raise ValueError("Incorrect native Rust toolchain")
    xcode = record.get("xcode")
    if not isinstance(xcode, dict) or xcode.get("version") != "Xcode 16.2" or not re.fullmatch(r"Build version [A-Za-z0-9]+", str(xcode.get("build", ""))):
        raise ValueError("Incorrect guest Xcode")
    steps = record.get("steps")
    if not isinstance(steps, list) or tuple(s.get("name") if isinstance(s, dict) else None for s in steps) != STEPS:
        raise ValueError("Missing, reordered or unexpected evidence step")
    for step in steps:
        if step.get("status") != "success":
            raise ValueError(f"Failed evidence step: {step.get('name')}")
        name = step["name"]
        if name not in COMMANDS:
            continue
        if type(step.get("exit_code")) is not int or step["exit_code"] != 0:
            raise ValueError(f"Nonzero or missing exit code: {name}")
        actual_digest = step.get("log_sha256")
        if not isinstance(actual_digest, str) or not re.fullmatch(r"[a-f0-9]{64}", actual_digest):
            raise ValueError(f"Invalid log digest: {name}")
        log = directory / (name + ".log")
        check_regular_file(log, LOG_LIMIT)
        with log.open("rb") as stream:
            digest = hashlib.file_digest(stream, "sha256").hexdigest()
        if digest != actual_digest:
            raise ValueError(f"Log digest mismatch: {name}")
    return {"commit": expected_commit, "evidence_consistent": True,
            "native_execution_verified": False, "vm_isolation_verified": False,
            "github_required_check_satisfied": False}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--evidence", required=True, type=Path)
    parser.add_argument("--commit", required=True)
    args = parser.parse_args()
    try:
        print(json.dumps(verify(args.evidence, args.commit), sort_keys=True))
    except (OSError, ValueError, json.JSONDecodeError) as exc:
        parser.exit(1, f"Evidence validation failed: {exc}\n")


if __name__ == "__main__":
    main()
