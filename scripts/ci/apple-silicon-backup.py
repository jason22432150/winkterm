#!/usr/bin/env python3
"""Operator-only backup smoke test. Run inside a disposable macOS 15 ARM64 VM."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import platform
import re
import subprocess
import sys
import tempfile
from datetime import datetime, timezone

REPO = "https://github.com/jason22432150/winkterm.git"
TOOLCHAIN = "1.100.1"
TARGET = "aarch64-apple-darwin"

def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--commit", required=True)
    parser.add_argument("--evidence", required=True, type=Path)
    parser.add_argument("--confirm-disposable-vm", action="store_true")
    args = parser.parse_args()
    if not args.confirm_disposable_vm or not re.fullmatch(r"[0-9a-f]{40}", args.commit):
        parser.error("Explicit disposable VM confirmation and full lowercase commit SHA required")
    if platform.system() != "Darwin" or platform.machine() != "arm64" or platform.mac_ver()[0].split(".")[0] != "15":
        parser.error("Native macOS 15 ARM64 required")
    if os.geteuid() == 0:
        parser.error("Do not run as root")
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
                        result = subprocess.run(command, cwd=cwd, env=env,
                                                stdin=subprocess.DEVNULL, stdout=stream,
                                                stderr=subprocess.STDOUT, timeout=timeout)
                    step["exit_code"] = result.returncode
                    if result.returncode:
                        raise RuntimeError(name + " failed")
                    step["status"] = "success"
                finally:
                    if log.exists():
                        step["log_sha256"] = hashlib.file_digest(log.open("rb"), "sha256").hexdigest()
            checkout = root / "repo"
            run("clone", ["/usr/bin/git", "clone", "--no-checkout", REPO, str(checkout)], root, 600)
            run("checkout", ["/usr/bin/git", "checkout", "--detach", args.commit], checkout, 120)
            actual = subprocess.check_output(["/usr/bin/git", "rev-parse", "HEAD"],
                                             cwd=checkout, env=env, timeout=30, text=True).strip()
            if actual != args.commit:
                raise RuntimeError("Commit mismatch")
            run("rust-version", ["rustup", "run", TOOLCHAIN, "rustc", "-vV"], checkout, 30)
            run("xcode-version", ["/usr/bin/xcodebuild", "-version"], checkout, 30)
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
