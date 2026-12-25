#!/usr/bin/env python3
"""Assemble a private Windows x64 portable candidate from native build output.

Only the desktop and adjacent Rust sidecar, exact static UI, notices,
dependency inventory and verification records enter the archive. No runtime
state, configuration, signing material or account data is copied.
"""
import hashlib
import json
from pathlib import Path
import shutil
import stat
import struct
import sys
import zipfile

from importlib.util import spec_from_file_location, module_from_spec

PACKAGE = "winkterm-native-windows-x64-test"

def sha256(path):
    with path.open("rb") as handle:
        return hashlib.file_digest(handle, "sha256").hexdigest()

def linked(path):
    meta = path.lstat()
    return path.is_symlink() or bool(getattr(meta, "st_file_attributes", 0)
                                     & stat.FILE_ATTRIBUTE_REPARSE_POINT)

def regular(path):
    if not path.exists() or linked(path) or not path.is_file():
        raise ValueError(f"Required regular file missing: {path.name}")

def files(directory):
    if not directory.is_dir() or linked(directory):
        raise ValueError(f"Required real directory missing: {directory.name}")
    result = {}
    for path in directory.rglob("*"):
        if linked(path):
            raise ValueError("Linked resources are not accepted")
        if path.is_file():
            result[path.relative_to(directory).as_posix()] = sha256(path)
        elif not path.is_dir():
            raise ValueError("Non-file resource")
    return result

def assert_same_tree(a, b):
    if files(a) != files(b):
        raise ValueError(f"Resource bytes do not match: {a.name}")

def verify_pe(path):
    regular(path)
    with path.open("rb") as f:
        if f.read(2) != b"MZ":
            raise ValueError("Executable missing PE DOS signature")
        f.seek(0x3c)
        offset, = struct.unpack("<I", f.read(4))
        if offset < 0x40 or offset > 1 << 20:
            raise ValueError("Invalid PE header offset")
        f.seek(offset)
        if f.read(4) != b"PE\0\0":
            raise ValueError("Executable missing PE signature")
        machine, sections, _, _, _, size, flags = struct.unpack("<HHIIIHH", f.read(20))
        magic, = struct.unpack("<H", f.read(2))
        if (machine, magic) != (0x8664, 0x20b) or sections == 0 or size < 112 or not flags & 2 or flags & 0x2000:
            raise ValueError("Expected native Windows AMD64 PE32+ executable")

def copy_file(source, dest):
    regular(source)
    dest.parent.mkdir(parents=True, exist_ok=True)
    shutil.copy2(source, dest)

def package(target, staged, raw_backend, output, repo):
    desktop = target / "winkterm-desktop.exe"
    backend = target / "winkterm-rust.exe"
    for path in (desktop, backend, raw_backend):
        verify_pe(path)
    if sha256(backend) != sha256(raw_backend):
        raise ValueError("The actual emitted sidecar differs from the compiled backend")
    for name in ("web", "notices"):
        assert_same_tree(target / name, staged / name)
    for path in ("web/index.html", "notices/LICENSE", "notices/MIT-prior-contributions.txt",
                 "notices/openssl-3.6.3-LICENSE.txt", "notices/libssh2-COPYING.txt", "notices/zlib-LICENSE.txt"):
        regular(target / path)
    assert_same_tree(target / "web/_next/static", repo / "frontend/out/_next/static")
    for source in (repo / "frontend/out").iterdir():
        if source.name in {"index.html", "index.txt", "404.html", "404.txt", "favicon.ico", "icon-16x16.png", "icon-32x32.png"}:
            regular(source)
            if sha256(target / "web" / source.name) != sha256(source):
                raise ValueError("Static frontend differs from actual production export")
    for name, original in {
        "LICENSE": repo / "LICENSE",
        "portable-pty-MIT.txt": repo / "LICENSES/portable-pty-MIT.txt",
        "MIT-prior-contributions.txt": repo / "LICENSES/MIT-prior-contributions.txt",
        "openssl-3.6.3-LICENSE.txt": repo / "desktop-rust/vendor-notices/macos/openssl-3.6.3-LICENSE.txt",
        "libssh2-COPYING.txt": repo / "desktop-rust/vendor-notices/macos/libssh2-COPYING.txt",
        "zlib-LICENSE.txt": repo / "desktop-rust/vendor-notices/macos/zlib-LICENSE.txt",
        "PROVENANCE.md": repo / "desktop-rust/vendor-notices/windows/PROVENANCE.md",
    }.items():
        if sha256(target / "notices" / name) != sha256(original):
            raise ValueError("Required legal notice differs from source")
    dest = output / PACKAGE
    archive = output / (PACKAGE + ".zip")
    extracted = output / "verified-extraction"
    for p in (dest, archive, extracted):
        if p.exists() or p.is_symlink():
            raise ValueError("Refusing to overwrite generated candidate; use fresh checkout")
    # Keep Tauri's Windows resource paths adjacent to the true native binaries.
    for src in (desktop, backend):
        copy_file(src, dest / src.name)
    for name in ("web", "notices"):
        for rel in files(target / name):
            copy_file(target / name / rel, dest / name / rel)
        assert_same_tree(target / name, dest / name)
    # Shared metadata inventory logic (no package download or credentials).
    spec = spec_from_file_location("native_package", Path(__file__).with_name("native-package.py"))
    module = module_from_spec(spec)
    spec.loader.exec_module(module)
    (dest / "dependency-inventory.json").write_text(
        json.dumps(module.inventory(output, repo / "frontend/package-lock.json"), indent=2, ensure_ascii=False)+"\n",
        encoding="utf-8")
    (dest / "SETUP.md").write_text(
        "# WinkTerm Windows x64 private test build\n\n"
        "Unsigned portable test ZIP (not an installer or public release). "
        "Windows x64 and Microsoft Edge WebView2 Runtime are required. "
        "Extract the entire package keeping both EXEs and resource folders together, "
        "then run winkterm-desktop.exe as your ordinary user. "
        "No real account or paid model inference was used to produce this test. "
        "Verify SHA256SUMS and retain standard Windows security protection.\n",
        encoding="utf-8")
    manifest = files(dest)
    (dest / "SHA256SUMS").write_text(
        "".join(f"{digest}  {name}\n" for name,digest in sorted(manifest.items())), encoding="utf-8")
    with zipfile.ZipFile(archive, "x", compression=zipfile.ZIP_DEFLATED, compresslevel=6) as z:
        for rel in sorted(files(dest)):
            z.write(dest / rel, PACKAGE + "/" + rel)
    # Verify extraction against the original staged package as well as real
    # sidecar and UI bytes, before the launcher acceptance gate runs on it.
    extracted.mkdir()
    with zipfile.ZipFile(archive) as z:
        expected = {PACKAGE+"/"+rel for rel in files(dest)}
        if set(z.namelist()) != expected or len(z.namelist()) != len(expected) or z.testzip():
            raise ValueError("Unexpected archive member or corrupt ZIP")
        z.extractall(extracted)
    assert_same_tree(extracted / PACKAGE, dest)
    for name in (desktop.name, backend.name):
        verify_pe(extracted / PACKAGE / name)
    digest = sha256(archive)
    archive.with_suffix(".zip.sha256").write_text(f"{digest}  {archive.name}\n", encoding="ascii")
    print(f"Private native Windows ZIP: {archive.stat().st_size} bytes; SHA256 {digest}")

if __name__ == "__main__":
    if len(sys.argv) != 6:
        raise SystemExit("Usage: native-windows-package.py <actual-target> <staged-resources> <release-sidecar> <output> <repo>")
    package(*(Path(p).resolve() for p in sys.argv[1:]))
