"""Pinned upstream binary smoke test: version and empty-root login status.

No sign-in, installation into PATH, model invocation, or user secrets.
Run on disposable CI workers, not on a production host.
"""
import hashlib
import json
import os
from pathlib import Path, PurePosixPath
import platform
import re
import shutil
import signal
import subprocess
import tarfile
import tempfile
import time
import urllib.request

VERSION = "0.173.0"
TAG = "rust-v" + VERSION
ASSETS = {
    "x86_64-unknown-linux-musl": (
        "codex-x86_64-unknown-linux-musl.tar.gz",
        "9f2e6e3cc1979d74c262aab702db9c1140d3c7480594e7bc02955544ccd24619",
        119950327,
        "Linux",
    ),
    "x86_64-apple-darwin": (
        "codex-x86_64-apple-darwin.tar.gz",
        "3e12f3da9e9fadfabaf1985b27dc7fd6f320a015f5f807670d71cdc4d033f3db",
        125124562,
        "Darwin",
    ),
    "aarch64-apple-darwin": (
        "codex-aarch64-apple-darwin.tar.gz",
        "b86f5558ea21fbbbbd17bab6144484ef22988cc9cefb3e58e2d438b463ad949e",
        115316842,
        "Darwin",
    ),
    "x86_64-pc-windows-msvc": (
        "codex-x86_64-pc-windows-msvc.exe.tar.gz",
        "cab5be1737a9a030b0455953ba36a1fd779fed9869d726a32f2a9d3247d65540",
        132913148,
        "Windows",
    ),
}

def require(condition, message):
    if not condition:
        raise RuntimeError(message)

# Never echo arbitrary child output; only match complete fixed Rust error
# messages or bounded numeric OS/exit status fields.
def diagnostic_category(stderr):
    if len(stderr) > 8192:
        return "unclassified"
    try:
        message = stderr.decode("utf-8").strip()
    except UnicodeDecodeError:
        return "unclassified"
    fixed = {
        "Offline Codex probe timed out",
        "Offline Codex process cleanup failed",
        "Offline Codex process wait failed",
        "Offline Codex probe output limit exceeded",
        "Offline Codex probe output unavailable",
        "Offline Codex probe cancelled",
        "Offline Codex probe or cleanup failed",
        "Offline Codex supervisor unavailable",
        "Offline Codex supervisor failed",
        "Unrecognized Codex CLI version",
        "Codex diagnostic output limit exceeded",
        "Cannot create new offline Codex root",
        "Offline Codex root is not private",
        "Cannot prepare offline Codex directory",
        "Codex login status did not complete normally",
    }
    prefix = "Error: "
    if not message.startswith(prefix):
        return "unclassified"
    message = message[len(prefix):]
    if message in fixed or re.fullmatch(
        r"(?:Offline Codex version check failed \(exit code: |Cannot start offline Codex diagnostic \(OS error: )(?:None|Some\(-?[0-9]{1,10}\))\)",
        message,
    ):
        return message
    return "unclassified"

def require_probe_success(result, stage, started):
    if result.returncode != 0:
        print(json.dumps({
            "stage": stage,
            "returncode": result.returncode,
            "elapsed_seconds": round(time.monotonic() - started, 3),
            "stdout_bytes": len(result.stdout),
            "stderr_bytes": len(result.stderr),
            "category": diagnostic_category(result.stderr),
        }, sort_keys=True), flush=True)
        raise RuntimeError(f"Real Codex {stage} diagnostic failed")

def download(path, name, expected_hash, expected_size):
    url = f"https://github.com/openai/codex/releases/download/{TAG}/{name}"
    request = urllib.request.Request(url, headers={"User-Agent": "WinkTerm-Codex-Compat"})
    digest = hashlib.sha256()
    size = 0
    with urllib.request.urlopen(request, timeout=60) as response, path.open("xb") as out:
        while chunk := response.read(1024 * 1024):
            size += len(chunk)
            require(size <= expected_size, "Upstream archive size exceeded")
            digest.update(chunk)
            out.write(chunk)
    require(size == expected_size and digest.hexdigest() == expected_hash,
            "Upstream archive size or digest mismatch")

def extract_binary(archive, binary, asset):
    # Copy exactly one expected regular file; never extract archive paths,
    # symlinks, permissions, or unrelated bundled executables.
    names = {binary.name, asset.removesuffix(".tar.gz")}
    found = False
    with tarfile.open(archive, "r:gz") as package:
        for member in package:
            if PurePosixPath(member.name).name not in names:
                continue
            require(not found and member.isfile() and 0 < member.size <= 512 * 1024 * 1024,
                    "Invalid or ambiguous Codex executable in archive")
            with package.extractfile(member) as source, binary.open("xb") as destination:
                shutil.copyfileobj(source, destination)
            found = True
    require(found, "Expected Codex executable not present")
    if os.name != "nt":
        binary.chmod(0o700)

def readonly_macos_diagnostics(pid):
    # Only read the pinned executable and this test's direct child.
    # Never print raw samples, paths, addresses, signing output or arguments.
    try:
        result = subprocess.run(
            ["/usr/bin/sample", str(pid), "1", "10", "-file", "/dev/stdout"],
            stdin=subprocess.DEVNULL, capture_output=True, timeout=5, check=False,
        )
        markers = (b"_dyld_start", b"dyld4::", b"rosetta", b"__ulock_wait",
                   b"mach_msg", b"__psynch", b"codex_cli")
        print(json.dumps({"control": "readonly-process-sample",
                          "returncode": result.returncode,
                          "markers": [m.decode("ascii") for m in markers
                                      if m.lower() in result.stdout.lower()]},
                         sort_keys=True), flush=True)
    except (OSError, subprocess.TimeoutExpired):
        print(json.dumps({"control": "readonly-process-sample",
                          "unavailable": True}), flush=True)

def readonly_signature_check(binary):
    try:
        result = subprocess.run(
            ["/usr/bin/codesign", "--verify", "--strict", str(binary)],
            stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL,
            stderr=subprocess.DEVNULL, timeout=15, check=False,
        )
        print(json.dumps({"control": "readonly-codesign-verify",
                          "returncode": result.returncode}, sort_keys=True), flush=True)
    except (OSError, subprocess.TimeoutExpired):
        print(json.dumps({"control": "readonly-codesign-verify",
                          "unavailable": True}), flush=True)

def prepare_translated_binary(root, binary):
    # CI-only, mandatory translation preparation. The pinned executable
    # must answer correctly before the normal WinkTerm acceptance probes.
    # This is not a cold-start performance or native Intel guarantee.
    control = root / "translation-preparation"
    control.mkdir(mode=0o700)
    for name in ("home", "codex", "work", "tmp"):
        (control / name).mkdir(mode=0o700)
    env = {"PATH": "/usr/bin:/bin:/usr/sbin:/sbin",
           "HOME": str(control / "home"), "CODEX_HOME": str(control / "codex"),
           "TMPDIR": str(control / "tmp")}
    started = time.monotonic()
    with subprocess.Popen([str(binary), "--version"], cwd=control / "work",
                          env=env, stdin=subprocess.DEVNULL, stdout=subprocess.PIPE,
                          stderr=subprocess.PIPE, start_new_session=True) as child:
        try:
            stdout, stderr = child.communicate(timeout=90)
        except subprocess.TimeoutExpired:
            try:
                os.killpg(child.pid, signal.SIGKILL)
            except ProcessLookupError:
                pass
            child.kill()
            child.wait(timeout=5)
            print(json.dumps({"stage": "translation-preparation", "timeout": True,
                              "elapsed_seconds": round(time.monotonic() - started, 3)},
                             sort_keys=True), flush=True)
            raise RuntimeError("Translated Codex preparation timed out") from None
        valid = (child.returncode == 0 and len(stdout) <= 8192
                 and stdout.strip() == ("codex-cli " + VERSION).encode()
                 and not stderr)
        print(json.dumps({"stage": "translation-preparation",
                          "valid_version": valid, "returncode": child.returncode,
                          "stdout_bytes": len(stdout), "stderr_bytes": len(stderr),
                          "elapsed_seconds": round(time.monotonic() - started, 3)},
                         sort_keys=True), flush=True)
        require(valid, "Translated Codex preparation failed")
        require(not os.path.lexists(control / "codex" / "auth.json"),
                "Unexpected auth file in translation preparation")

def translated_failure_controls(root, binary, native_winkterm):
    # Failure-only comparison. A successful control must never replace the
    # original translated WinkTerm acceptance result. Use separate roots.
    started = time.monotonic()
    try:
        result = subprocess.run(
            [str(native_winkterm), "codex-check", "--binary", str(binary),
             "--offline-root", str(root / "native-control")],
            stdin=subprocess.DEVNULL, capture_output=True, timeout=45, check=False,
        )
        expected = {"cli_version": VERSION, "credentials_checked": False,
                    "inference_verified": False}
        try:
            valid = (result.returncode == 0 and not result.stderr
                     and len(result.stdout) <= 8192 and json.loads(result.stdout) == expected)
        except (ValueError, UnicodeError):
            valid = False
        print(json.dumps({"control": "native-arm64-supervisor-x86_64-child",
                          "valid_version": valid, "returncode": result.returncode,
                          "category": diagnostic_category(result.stderr),
                          "elapsed_seconds": round(time.monotonic() - started, 3)},
                         sort_keys=True), flush=True)
    except subprocess.TimeoutExpired:
        print(json.dumps({"control": "native-arm64-supervisor-x86_64-child",
                          "outer_timeout": True}), flush=True)
    # Direct launch from native Python, with a fresh private environment and
    # no inherited credentials. Only a pinned version query; no login.
    control = root / "direct-control"
    control.mkdir(mode=0o700)
    for name in ("home", "codex", "work", "tmp"):
        (control / name).mkdir(mode=0o700)
    env = {"PATH": "/usr/bin:/bin:/usr/sbin:/sbin",
           "HOME": str(control / "home"), "CODEX_HOME": str(control / "codex"),
           "TMPDIR": str(control / "tmp")}
    readonly_signature_check(binary)
    started = time.monotonic()
    with subprocess.Popen([str(binary), "--version"], cwd=control / "work",
                          env=env, stdin=subprocess.DEVNULL, stdout=subprocess.PIPE,
                          stderr=subprocess.PIPE, start_new_session=True) as child:
        try:
            try:
                stdout, stderr = child.communicate(timeout=15)
            except subprocess.TimeoutExpired:
                # Observe the live hang without changing the executable or
                # execution policy. Keep the original direct-probe budget.
                readonly_macos_diagnostics(child.pid)
                stdout, stderr = child.communicate(
                    timeout=max(0, 30 - (time.monotonic() - started)))
        except subprocess.TimeoutExpired:
            # Do not treat a timeout as successful; terminate the private
            # group before reaping its direct child. Disposable CI only.
            try:
                os.killpg(child.pid, signal.SIGKILL)
            except ProcessLookupError:
                pass
            child.kill()
            child.wait(timeout=5)
            print(json.dumps({"control": "direct-x86_64-version",
                              "timeout": True,
                              "elapsed_seconds": round(time.monotonic() - started, 3)}),
                  flush=True)
            return
        print(json.dumps({"control": "direct-x86_64-version",
                          "returncode": child.returncode,
                          "valid_version": (child.returncode == 0 and
                                            stdout.strip() == ("codex-cli " + VERSION).encode()
                                            and len(stderr) <= 8192),
                          "stdout_bytes": len(stdout), "stderr_bytes": len(stderr),
                          "elapsed_seconds": round(time.monotonic() - started, 3)},
                         sort_keys=True), flush=True)

def main():
    target = os.environ["CODEX_COMPAT_TARGET"]
    asset, digest, size, system = ASSETS[target]
    machines = ("arm64", "aarch64") if target.startswith("aarch64-") else ("amd64", "x86_64")
    translated = os.environ.get("CODEX_COMPAT_TRANSLATED") == "true"
    if translated:
        require(target == "x86_64-apple-darwin" and platform.system() == "Darwin"
                and platform.machine().lower() == "arm64",
                "Unexpected Rosetta host or target")
        subprocess.run(["/usr/bin/arch", "-x86_64", "/usr/bin/true"], check=True, timeout=30)
    else:
        require(platform.system() == system and platform.machine().lower() in machines,
                "Unexpected runner OS or architecture")
    suffix = ".exe" if os.name == "nt" else ""
    target_dir = Path(__file__).resolve().parents[2] / "backend-rust" / "target"
    if translated:
        target_dir = target_dir / target
    winkterm = target_dir / "debug" / ("winkterm-rust" + suffix)
    require(winkterm.is_file(), "WinkTerm diagnostic executable missing")
    with tempfile.TemporaryDirectory(prefix="winkterm-codex-real-") as temp:
        root = Path(temp).resolve()
        archive = root / "codex.tar.gz"
        binary = root / ("codex" + suffix)
        download(archive, asset, digest, size)
        extract_binary(archive, binary, asset)
        if translated:
            for executable in (winkterm, binary):
                arches = subprocess.check_output(["/usr/bin/lipo", "-archs", str(executable)],
                                                 text=True, timeout=30).strip()
                require(arches == "x86_64", "Unexpected translated executable architecture")
            print("x86_64 diagnostic via Rosetta on ARM64; not native Intel acceptance")
            prepare_translated_binary(root, binary)
            print("Translation-prepared compatibility; cold-start latency not certified", flush=True)
        # The actual diagnostic must create this root, not the test.
        started = time.monotonic()
        result = subprocess.run(
            [str(winkterm), "codex-check", "--binary", str(binary),
             "--offline-root", str(root / "diagnostic")],
            stdin=subprocess.DEVNULL, capture_output=True, timeout=90, check=False,
        )
        if translated and result.returncode != 0:
            # Preserve the original elapsed time before the comparison.
            try:
                require_probe_success(result, "version-only", started)
            finally:
                translated_failure_controls(root, binary,
                                            target_dir.parent / "debug" / "winkterm-rust")
        require_probe_success(result, "version-only", started)
        require(len(result.stdout) <= 8192 and not result.stderr,
                "Unexpected diagnostic output")
        expected = {"cli_version": VERSION, "credentials_checked": False,
                    "inference_verified": False}
        require(json.loads(result.stdout) == expected, "Unexpected diagnostic result")
        print(json.dumps({"target": target, "verified_archive": True,
                          "elapsed_seconds": round(time.monotonic() - started, 3),
                          **expected}, sort_keys=True))

        # A newly created private diagnostic root is intentionally unauthenticated.
        # Pin file-mode auth for this disposable test to avoid OS keyring lookup.
        # Never create auth.json, use synthetic tokens, or sign in to an account.
        diagnostic = root / "diagnostic"
        codex_home = diagnostic / "codex"
        # Real Codex --version may initialize its home. The root was newly
        # created by WinkTerm, so those entries are not pre-existing account
        # data. Do not delete them or assume the entire home remains empty.
        # Reject any auth file (including a dangling symlink) and any existing
        # config; the exclusive config creation below also rejects collisions.
        require(not os.path.lexists(codex_home / "auth.json"),
                "Unexpected auth file before login diagnostic")
        require(not os.path.lexists(codex_home / "config.toml"),
                "Unexpected existing Codex configuration")
        require(not any((diagnostic / "work").iterdir()), "Unexpected work directory contents")
        with (codex_home / "config.toml").open("x", encoding="utf-8") as config:
            config.write('cli_auth_credentials_store = "file"\ncheck_for_update_on_startup = false\n')
        started = time.monotonic()
        result = subprocess.run(
            [str(winkterm), "codex-check", "--binary", str(binary),
             "--login-root", str(diagnostic)],
            stdin=subprocess.DEVNULL, capture_output=True, timeout=90, check=False,
        )
        require_probe_success(result, "empty-root login", started)
        require(len(result.stdout) <= 8192 and not result.stderr,
                "Unexpected login diagnostic output")
        expected = {"cli_version": VERSION, "credentials_checked": True,
                    "credentials_present": None, "inference_verified": False}
        # Codex exit 1 means either absent credentials or an error. The
        # adapter must preserve that ambiguity; this is not proof of logout.
        require(json.loads(result.stdout) == expected, "Unexpected empty-root login result")
        require(not os.path.lexists(codex_home / "auth.json"), "Unexpected auth file created")
        print(json.dumps({"target": target, "empty_root_login_probe": True,
                          "elapsed_seconds": round(time.monotonic() - started, 3),
                          **expected}, sort_keys=True))

if __name__ == "__main__":
    main()
