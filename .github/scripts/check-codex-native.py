"""Pinned upstream binary smoke test: only WinkTerm's offline --version probe.

No authentication, installation into PATH, model invocation, or user secrets.
Run on disposable CI workers, not on a production host.
"""
import hashlib
import json
import os
from pathlib import Path, PurePosixPath
import platform
import shutil
import subprocess
import tarfile
import tempfile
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

def main():
    target = os.environ["CODEX_COMPAT_TARGET"]
    asset, digest, size, system = ASSETS[target]
    require(platform.system() == system and platform.machine().lower() in ("amd64", "x86_64"),
            "Unexpected runner OS or architecture")
    suffix = ".exe" if os.name == "nt" else ""
    winkterm = (Path(__file__).resolve().parents[2] / "backend-rust" / "target"
                / "debug" / ("winkterm-rust" + suffix))
    require(winkterm.is_file(), "WinkTerm diagnostic executable missing")
    with tempfile.TemporaryDirectory(prefix="winkterm-codex-real-") as temp:
        root = Path(temp).resolve()
        archive = root / "codex.tar.gz"
        binary = root / ("codex" + suffix)
        download(archive, asset, digest, size)
        extract_binary(archive, binary, asset)
        # The actual diagnostic must create this root, not the test.
        result = subprocess.run(
            [str(winkterm), "codex-check", "--binary", str(binary),
             "--offline-root", str(root / "diagnostic")],
            stdin=subprocess.DEVNULL, capture_output=True, timeout=90, check=False,
        )
        require(result.returncode == 0, "Real Codex version-only diagnostic failed")
        require(len(result.stdout) <= 8192 and not result.stderr,
                "Unexpected diagnostic output")
        expected = {"cli_version": VERSION, "credentials_checked": False,
                    "inference_verified": False}
        require(json.loads(result.stdout) == expected, "Unexpected diagnostic result")
        print(json.dumps({"target": target, "verified_archive": True, **expected}, sort_keys=True))

if __name__ == "__main__":
    main()
