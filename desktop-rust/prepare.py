#!/usr/bin/env python3
"""Stage only the known native build and static export into Tauri bundle inputs."""
import os
from pathlib import Path
import shutil
import subprocess
import sys

HERE = Path(__file__).resolve().parent
REPO = HERE.parent
TAURI = HERE / "src-tauri"
SUPPORTED = {"x86_64-unknown-linux-gnu", "aarch64-unknown-linux-gnu",
             "aarch64-apple-darwin", "x86_64-apple-darwin", "x86_64-pc-windows-msvc"}

def file(source: Path, destination: Path):
    if source.is_symlink() or not source.is_file():
        raise SystemExit(f"Required regular build file missing: {source}")
    destination.parent.mkdir(parents=True, exist_ok=True)
    shutil.copy2(source, destination)

def stage(name):
    output = TAURI / name
    if output.exists() or output.is_symlink():
        # Refuse rather than deleting an unexpected directory. These are
        # documented generated-only paths, never personal app state.
        raise SystemExit(f"Generated staging directory already exists: {output}; inspect and remove only this directory before restaging.")
    output.mkdir()
    return output

def main():
    text = subprocess.check_output(["rustc", "-vV"], text=True)
    target = next(line.split(": ", 1)[1] for line in text.splitlines() if line.startswith("host: "))
    if target not in SUPPORTED:
        raise SystemExit(f"Native target not in alpha test matrix: {target}")
    ci_test = sys.argv[1:] == ["--ci-test"]
    if sys.argv[1:] and not ci_test:
        raise SystemExit("No target overrides; run on the native target OS/architecture.")
    if ci_test and target != "x86_64-unknown-linux-gnu":
        raise SystemExit("CI test artifacts are Linux x86_64 only.")
    if os.environ.get("CARGO_TARGET_DIR"):
        raise SystemExit("Unset CARGO_TARGET_DIR for the documented native build and staging workflow.")
    suffix = ".exe" if "windows" in target else ""
    backend = REPO / "backend-rust" / "target" / target / "release" / ("winkterm-rust" + suffix)
    if ci_test:
        # Origin's already-built and tested debug sidecar, deliberately not
        # copied to or described as the normal release artifact.
        backend = REPO / "ci-out" / "rust" / "winkterm-rust"
    web = REPO / "frontend" / "out"
    index=web / "index.html"
    if backend.is_symlink() or not backend.is_file() or index.is_symlink() or not index.is_file():
        raise SystemExit("Build the native backend and frontend static export before staging.")
    for name in ("web","binaries","notices","icons"):
        if (TAURI / name).exists() or (TAURI / name).is_symlink():
            raise SystemExit(f"Generated staging directory already exists: {TAURI / name}; inspect/remove that directory before restaging.")
    binaries=stage("binaries")
    file(backend,binaries/("winkterm-rust-"+target+suffix))
    web_dest=stage("web")
    for name in ("index.html","index.txt","404.html","404.txt","favicon.ico","icon-16x16.png","icon-32x32.png"):
        source=web/name
        if source.exists() or source.is_symlink(): file(source,web_dest/name)
    chunks=web/"_next"/"static"
    if chunks.is_symlink() or (web/"_next").is_symlink() or not chunks.is_dir():
        raise SystemExit("Static Next export missing or linked.")
    for path in chunks.rglob("*"):
        if path.is_symlink():
            raise SystemExit("Static export must not contain symlinks.")
        if path.is_file():
            file(path,web_dest/"_next"/"static"/path.relative_to(chunks))
    notices=stage("notices")
    file(REPO/"LICENSE",notices/"LICENSE")
    file(REPO/"LICENSES"/"portable-pty-MIT.txt",notices/"portable-pty-MIT.txt")
    file(REPO/"LICENSES"/"MIT-prior-contributions.txt",notices/"MIT-prior-contributions.txt")
    if target.endswith("-apple-darwin") or target.endswith("-windows-msvc"):
        # Both native targets link these same Cargo.lock-pinned vendored C libraries.
        for name in ("openssl-3.6.3-LICENSE.txt", "libssh2-COPYING.txt", "zlib-LICENSE.txt"):
            file(HERE/"vendor-notices"/"macos"/name, notices/name)
        platform = "windows" if target.endswith("-windows-msvc") else "macos"
        file(HERE/"vendor-notices"/platform/"PROVENANCE.md", notices/"PROVENANCE.md")
    icons=stage("icons")
    file(REPO/"frontend"/"assets"/"icon-only.png",icons/"icon.png")
    file(REPO/"assets"/"logo.ico",icons/"icon.ico")
    file(REPO/"assets"/"logo.icns",icons/"icon.icns")
    print("Staged target:", target, "(CI test artifact only)" if ci_test else "(native release input)", "(generated files only; no personal configuration)")

if __name__=="__main__":
    main()
