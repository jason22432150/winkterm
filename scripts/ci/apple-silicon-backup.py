#!/usr/bin/env python3
"""Operator-only backup smoke test. Run inside a disposable macOS 15 ARM64 VM."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import platform
import re
import signal
import selectors
import time
import subprocess
import sys
import tempfile
from datetime import datetime, timezone

REPO = "https://github.com/jason22432150/winkterm.git"
TOOLCHAIN = "1.100.1"
TARGET = "aarch64-apple-darwin"
REVIEWED_COMMITS = frozenset({"70108b34001071a5274486bfa24135fe1bd74dce"})
LOG_LIMIT = 16 * 1024 * 1024



def parse_rust_toolchain(output):
    """Fail closed unless rustc reports the pinned release and native ARM64 host."""
    if len(output) > 4096:
        raise ValueError("Rust toolchain output is too large")
    try:
        lines = output.decode("utf-8").splitlines()
    except UnicodeDecodeError as exc:
        raise ValueError("Invalid Rust toolchain output") from exc
    if not lines or not re.fullmatch(r"rustc 1\\.100\\.1 \\([^()\\r\\n]+\\)", lines[0]):
        raise ValueError("Expected pinned rustc 1.100.1 banner")
    fields = {}
    for line in lines[1:]:
        if line.startswith("host: ") or line.startswith("release: "):
            key, value = line.split(": ", 1)
            if key in fields:
                raise ValueError("Duplicate Rust toolchain metadata")
            fields[key] = value
    if fields != {"host": TARGET, "release": TOOLCHAIN}:
        raise ValueError("Expected Rust 1.100.1 for aarch64-apple-darwin")
    return fields

def parse_xcode_16_2(output):
    """Require the selected macOS 15-compatible backup Xcode baseline."""
    if len(output) > 4096:
        raise ValueError("Xcode version output is too large")
    try:
        lines = output.decode("utf-8").splitlines()
    except UnicodeDecodeError as exc:
        raise ValueError("Invalid Xcode version output") from exc
    if (len(lines) != 2
            or lines[0] != "Xcode 16.2"
            or not re.fullmatch(r"Build version [A-Za-z0-9]+", lines[1])):
        raise ValueError("Xcode 16.2 with build identifier is required")
    return {"version": lines[0], "build": lines[1]}


def validate_request(commit, confirmed):
    if not confirmed or not re.fullmatch(r"[0-9a-f]{40}", commit):
        raise ValueError("Explicit disposable VM confirmation and full lowercase commit SHA required")
    if commit not in REVIEWED_COMMITS:
        raise ValueError("Commit is not in the reviewed backup allowlist")
    if platform.system() != "Darwin" or platform.machine() != "arm64" or platform.mac_ver()[0].split(".")[0] != "15":
        raise ValueError("Native macOS 15 ARM64 required")
    if os.geteuid() == 0:
        raise ValueError("Do not run as root")


def execute(command, cwd, env, stream, timeout):
    deadline = time.monotonic() + timeout
    with subprocess.Popen(command, cwd=cwd, env=env, stdin=subprocess.DEVNULL,
                          stdout=subprocess.PIPE, stderr=subprocess.STDOUT,
                          start_new_session=True) as process:
        try:
            total = 0
            with selectors.DefaultSelector() as selector:
                selector.register(process.stdout, selectors.EVENT_READ)
                while True:
                    remaining = deadline - time.monotonic()
                    if remaining <= 0 or not selector.select(remaining):
                        raise subprocess.TimeoutExpired(command, timeout)
                    chunk = os.read(process.stdout.fileno(), 65536)
                    if not chunk:
                        break
                    total += len(chunk)
                    if total > LOG_LIMIT:
                        raise RuntimeError("Step log exceeded limit")
                    stream.write(chunk)
            return process.wait(timeout=max(0, deadline - time.monotonic()))
        except BaseException:
            try:
                os.killpg(process.pid, signal.SIGKILL)
            except ProcessLookupError:
                pass
            process.wait()
            raise


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--commit", required=True)
    parser.add_argument("--evidence", required=True, type=Path)
    parser.add_argument("--confirm-disposable-vm", action="store_true")
    args = parser.parse_args()
    try:
        validate_request(args.commit, args.confirm_disposable_vm)
    except ValueError as exc:
        parser.error(str(exc))
    out = args.evidence.resolve()
    out.mkdir(mode=0o700, parents=False, exist_ok=False)
    evidence = {"schema": 1, "commit": args.commit, "target": TARGET,
                "macos": platform.mac_ver()[0], "runner": "operator-disposable-vm",
                "vm_isolation": "operator-attested-not-machine-verified",
                "started": datetime.now(timezone.utc).isoformat(),
                "toolchain": TOOLCHAIN, "status": "failed", "steps": []}
    try:
        with tempfile.TemporaryDirectory(prefix="winkterm-arm64-") as temp:
            root = Path(temp)
            home = root / "home"
            home.mkdir(mode=0o700)
            tmp = root / "tmp"
            tmp.mkdir(mode=0o700)
            # Only a dedicated guest's preinstalled Rust toolchain is reused.
            # No inherited tokens, Git config, proxy, agent sockets, or Codex home.
            rustup = Path.home() / ".rustup"
            cargo = Path.home() / ".cargo"
            env = {"HOME": str(home), "TMPDIR": str(tmp),
                   "PATH": str(cargo / "bin") + ":/opt/homebrew/bin:/usr/bin:/bin:/usr/sbin:/sbin",
                   "RUSTUP_HOME": str(rustup), "CARGO_HOME": str(root / "cargo"),
                   "GIT_CONFIG_NOSYSTEM": "1", "GIT_CONFIG_GLOBAL": "/dev/null",
                   "GIT_TERMINAL_PROMPT": "0", "CI": "true",
                   "CODEX_COMPAT_TARGET": TARGET, "LANG": "en_US.UTF-8"}
            def run(name, command, cwd, timeout):
                log = out / (name + ".log")
                step = {"name": name, "status": "failed"}
                evidence["steps"].append(step)
                try:
                    with log.open("xb") as stream:
                        exit_code = execute(command, cwd, env, stream, timeout)
                    step["exit_code"] = exit_code
                    if exit_code:
                        raise RuntimeError(name + " failed")
                    step["status"] = "success"
                finally:
                    if log.exists():
                        with log.open("rb") as source:
                            step["log_sha256"] = hashlib.file_digest(source, "sha256").hexdigest()
            checkout = root / "repo"
            run("clone", ["/usr/bin/git", "clone", "--no-checkout", REPO, str(checkout)], root, 600)
            run("checkout", ["/usr/bin/git", "checkout", "--detach", args.commit], checkout, 120)
            actual = subprocess.check_output(["/usr/bin/git", "rev-parse", "HEAD"],
                                             cwd=checkout, env=env, timeout=30, text=True).strip()
            if actual != args.commit:
                raise RuntimeError("Commit mismatch")
            run("rust-version", ["rustup", "run", TOOLCHAIN, "rustc", "-vV"], checkout, 30)
            rust_policy = {"name": "rust-1.100.1-arm64-policy", "status": "failed"}
            evidence["steps"].append(rust_policy)
            with (out / "rust-version.log").open("rb") as source:
                evidence["rust"] = parse_rust_toolchain(source.read(4097))
            rust_policy["status"] = "success"
            run("xcode-version", ["/usr/bin/xcodebuild", "-version"], checkout, 30)
            xcode_policy = {"name": "xcode-16.2-policy", "status": "failed"}
            evidence["steps"].append(xcode_policy)
            with (out / "xcode-version.log").open("rb") as source:
                evidence["xcode"] = parse_xcode_16_2(source.read(4097))
            xcode_policy["status"] = "success"
            run("build", ["rustup", "run", TOOLCHAIN, "cargo", "build", "--locked", "--bin", "winkterm-rust"],
                checkout / "backend-rust", 1800)
            run("codex-native", [sys.executable, str(checkout / ".github/scripts/check-codex-native.py")],
                checkout, 480)
            evidence["status"] = "success"
    finally:
        evidence["finished"] = datetime.now(timezone.utc).isoformat()
        with (out / "result.json").open("x", encoding="utf-8") as stream:
            json.dump(evidence, stream, indent=2, sort_keys=True)
            stream.write("\n")
    print("Supplemental evidence only:", out / "result.json")

if __name__ == "__main__":
    main()
