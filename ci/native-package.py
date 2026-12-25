#!/usr/bin/env python3
"""Package the private, native Linux test from actual tauri-build output.

No system libraries are redistributed. Include lock-resolved dependency
inventory (not a legal approval or a complete standards-certified SBOM).
"""
import hashlib
import json
import os
from pathlib import Path
import shutil
import sys
import tarfile

PRODUCT = "WinkTerm Rust Desktop"
BUNDLE = "winkterm-native-linux-x86_64-test"
LIMIT = 64 * 1024 * 1024

def sha256(path):
    with path.open("rb") as handle:
        return hashlib.file_digest(handle, "sha256").hexdigest()

def copy_file(src, dst):
    if src.is_symlink() or not src.is_file():
        raise ValueError(f"Required regular native artifact missing: {src.name}")
    dst.parent.mkdir(parents=True, exist_ok=True)
    shutil.copy2(src, dst)

def copy_tree(src, dst):
    if src.is_symlink() or not src.is_dir():
        raise ValueError(f"Native resource directory missing: {src.name}")
    for p in sorted(src.rglob("*")):
        if p.is_symlink():
            raise ValueError("Native resource tree must not contain links.")
        if p.is_file():
            copy_file(p, dst / p.relative_to(src))

def inventory(output, frontend_lock):
    packages = {}
    for filename in ("desktop-cargo-metadata.json", "backend-cargo-metadata.json"):
        data = json.loads((output / filename).read_text(encoding="utf-8"))
        resolved = {n["id"] for n in data["resolve"]["nodes"]}
        for p in data["packages"]:
            if p["id"] not in resolved:
                continue
            info = {"name": p["name"], "version": p["version"],
                    "license": p.get("license") or "NOASSERTION",
                    "license_file_present": bool(p.get("license_file")),
                    "source": p.get("source") or "workspace"}
            packages[(info["name"], info["version"], info["source"])] = info
    npm = []
    for name, p in json.loads(frontend_lock.read_text(encoding="utf-8"))["packages"].items():
        if name and p.get("version"):
            npm.append({"name": name.removeprefix("node_modules/"),
                        "version": p["version"], "license": p.get("license") or "NOASSERTION",
                        "integrity": p.get("integrity")})
    return {"scope": "private debug test; Cargo Linux-resolved dependency metadata and frontend lockfile entries",
            "not_a_complete_sbom": True,
            "cargo": [packages[k] for k in sorted(packages)], "npm": npm}

def assemble(target, output, frontend_lock):
    dest = output / BUNDLE
    if dest.exists():
        raise ValueError("Refusing to overwrite existing native package staging.")
    dest.mkdir()
    for name in ("winkterm-desktop", "winkterm-rust"):
        src = target / name
        # Reject unexpected native layout before packaging. ELF/x86_64/ldd
        # verification is required separately in the CI build script.
        if not os.access(src, os.X_OK):
            raise ValueError(f"Native artifact not executable: {name}")
        copy_file(src, dest / "bin" / name)
    resource = dest / "lib" / PRODUCT
    copy_tree(target / "web", resource / "web")
    copy_tree(target / "notices", resource / "notices")
    for name in ("web/index.html", "notices/LICENSE", "notices/MIT-prior-contributions.txt"):
        if not (resource / name).is_file():
            raise ValueError(f"Native resource missing: {name}")
    copy_file(output / "native-runtime-dependencies.tsv", dest / "native-runtime-dependencies.tsv")
    (dest / "dependency-inventory.json").write_text(
        json.dumps(inventory(output, frontend_lock), ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
    (dest / "SETUP.md").write_text(
        "# WinkTerm native Linux x86_64 test\n\n"
        "Private unsigned native debug candidate (not an installer or release). "
        "Requires Debian 13 compatible runtime libraries and a graphical desktop. "
        "Keep bin and lib together; run ./bin/winkterm-desktop. "
        "The Rust backend is adjacent; the exact Tauri product-name resource directory "
        "contains the static UI and the original MITNC-1.0 / prior MIT notices. "
        "No GTK/WebKit system libraries or account data are bundled.\n", encoding="utf-8")
    manifest = []
    for p in sorted(dest.rglob("*")):
        if p.is_file():
            manifest.append(f"{sha256(p)}  {p.relative_to(dest).as_posix()}")
    (dest / "SHA256SUMS").write_text("\n".join(manifest) + "\n", encoding="utf-8")
    archive = output / (BUNDLE + ".tar.gz")
    with tarfile.open(archive, "w:gz") as tf:
        tf.add(dest, arcname=BUNDLE)
    if archive.stat().st_size > LIMIT:
        raise ValueError("Native test archive exceeds Origin's per-file artifact limit.")
    sha = sha256(archive)
    archive.with_suffix(".gz.sha256").write_text(f"{sha}  {archive.name}\n", encoding="ascii")
    print(f"Native test archive: {archive.stat().st_size} bytes SHA256 {sha}")
    return archive

if __name__ == "__main__":
    if len(sys.argv) != 3:
        raise SystemExit("Usage: native-package.py <actual tauri target/debug> <native output>")
    assemble(Path(sys.argv[1]), Path(sys.argv[2]), Path("frontend/package-lock.json"))
