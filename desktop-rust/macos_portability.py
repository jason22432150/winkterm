#!/usr/bin/env python3
"""Fail-closed Apple Silicon private-test portability and ad-hoc signing gate.

No Developer ID, notarization, Gatekeeper or quarantine changes. The current
Tauri app uses exactly two Mach-O executables and system dylibs. Bundling a
new framework/relative library requires explicit packaging review.
"""
from pathlib import Path, PurePosixPath
import hashlib
import os
import plistlib
import re
import subprocess
import sys

LIPO = "/usr/bin/lipo"
OTOOL = "/usr/bin/otool"
CODESIGN = "/usr/bin/codesign"
MACHO = {bytes.fromhex(x) for x in (
    "feedface","cefaedfe","feedfacf","cffaedfe",
    "cafebabe","bebafeca","cafebabf","bfbafeca",
)}

def run(*args):
    return subprocess.check_output(args, stderr=subprocess.STDOUT, text=True,
                                   env={**os.environ, "LANG":"C", "LC_ALL":"C"})

def sha(path):
    with path.open("rb") as f:
        return hashlib.file_digest(f, "sha256").hexdigest()

def ordinary_tree(root):
    if root.is_symlink() or not root.is_dir():
        raise ValueError("Symlink or missing bundle/resource directory")
    result={}
    for p in sorted(root.rglob("*")):
        if p.is_symlink():
            raise ValueError(f"Symlink in bundle/resource: {p.relative_to(root)}")
        if p.is_dir():
            continue
        if not p.is_file():
            raise ValueError(f"Non-regular bundle/resource entry: {p.relative_to(root)}")
        result[p.relative_to(root).as_posix()]=p
    return result

def compare_tree(expected, actual):
    left,right=ordinary_tree(expected),ordinary_tree(actual)
    if left.keys()!=right.keys():
        raise ValueError(f"Resource inventory mismatch: {actual.name}")
    for name,p in left.items():
        if sha(p)!=sha(right[name]):
            raise ValueError(f"Resource content mismatch: {actual.name}/{name}")

def is_macho(path):
    with path.open("rb") as f:
        return f.read(4) in MACHO

def system_path(path):
    # Only system locations, not /usr/local, Homebrew, SDK build paths, a
    # developer's /Users home or path traversal under an apparent prefix.
    return (path.startswith(("/usr/lib/", "/System/Library/"))
            and ".." not in PurePosixPath(path).parts
            and "//" not in path)

def check_rpaths(output, binary, bundle):
    waiting=False
    for line in output.splitlines():
        if line.strip().startswith("cmd "):
            if waiting:
                raise ValueError(f"Malformed LC_RPATH in {binary.name}")
            waiting=line.strip()=="cmd LC_RPATH"
            continue
        if waiting and line.lstrip().startswith("path "):
            m=re.fullmatch(r"\s*path (.+) \(offset \d+\)\s*",line)
            if not m:
                raise ValueError(f"Malformed LC_RPATH in {binary.name}")
            path=m[1]
            waiting=False
            if system_path(path):
                continue
            # Standard in-bundle Frameworks rpaths are harmless; any actual
            # non-system dependency is still forbidden below.
            if bundle is not None and path.startswith(("@loader_path/","@executable_path/")):
                base=binary.parent if path.startswith("@loader_path/") else bundle/"Contents/MacOS"
                candidate=(base/path.split("/",1)[1]).resolve()
                if candidate.is_relative_to(bundle.resolve()):
                    continue
            raise ValueError(f"Non-system/out-of-bundle RPATH in {binary.name}: {path}")
    if waiting:
        raise ValueError(f"Malformed LC_RPATH in {binary.name}")

def inspect_binary(binary, runner=run, bundle=None):
    if binary.is_symlink() or not binary.is_file() or not is_macho(binary):
        raise ValueError(f"Expected regular Mach-O binary: {binary.name}")
    if runner(LIPO,"-archs",str(binary)).strip()!="arm64":
        raise ValueError(f"Native arm64-only binary required: {binary.name}")
    output=runner(OTOOL,"-L",str(binary))
    count=0
    for line in output.splitlines():
        if not line[:1].isspace():
            continue
        m=re.fullmatch(r"\s*(.+?) \(compatibility version [^,]+, current version [^)]+\)\s*",line)
        if not m:
            raise ValueError(f"Unrecognized Mach-O dependency in {binary.name}")
        count+=1
        if not system_path(m[1]):
            raise ValueError(f"Non-system Mach-O dependency in {binary.name}: {m[1]}")
    if count==0:
        raise ValueError(f"Missing Mach-O dependency output: {binary.name}")
    check_rpaths(runner(OTOOL,"-l",str(binary)),binary,bundle)
    print(f"Native arm64, system-only dependencies: {binary.name}")

def inspect_bundle(app, web, notices, runner=run):
    files=ordinary_tree(app)
    info=plistlib.loads(files["Contents/Info.plist"].read_bytes())
    if info.get("CFBundleIdentifier")!="com.winkterm.rustdesktop":
        raise ValueError("Unexpected bundle identifier")
    if info.get("CFBundleExecutable")!="winkterm-desktop":
        raise ValueError("Unexpected main executable")
    expected={"Contents/MacOS/winkterm-desktop","Contents/MacOS/winkterm-rust"}
    actual={name for name,p in files.items() if is_macho(p)}
    for name in sorted(actual):
        inspect_binary(files[name],runner,app)
    if actual!=expected:
        raise ValueError("Unexpected or missing embedded Mach-O; explicit packaging review required")
    for name in expected:
        if not os.access(files[name],os.X_OK):
            raise ValueError(f"Non-executable Mach-O: {name}")
    for required in ("LICENSE","MIT-prior-contributions.txt","openssl-3.6.3-LICENSE.txt","libssh2-COPYING.txt","zlib-LICENSE.txt","PROVENANCE.md"):
        if not (notices/required).is_file():
            raise ValueError(f"Required Resource notice missing: {required}")
    compare_tree(web,app/"Contents/Resources/web")
    compare_tree(notices,app/"Contents/Resources/notices")
    return files["Contents/MacOS/winkterm-desktop"],files["Contents/MacOS/winkterm-rust"]

def verify(app, web, notices, runner=run):
    _,sidecar=inspect_bundle(app,web,notices,runner)
    runner(CODESIGN,"--verify","--strict",str(sidecar))
    # The designated main executable's signature contains bundle resources,
    # so verify it in its .app context, not as an isolated file.
    runner(CODESIGN,"--verify","--deep","--strict",str(app))
    signature=runner(CODESIGN,"--display","--verbose=4",str(app))
    if "Signature=adhoc" not in signature.splitlines():
        raise ValueError("Expected explicit ad-hoc signature, not release signing")
    if not re.search(r"^Sealed Resources version=\d+ .*\bfiles=[1-9][0-9]*\b",signature,re.M):
        raise ValueError("Missing app resource seal")
    print("Ad-hoc bundle signature and resource seal verified (not notarized).")

def sign_and_verify(app, web, notices, runner=run):
    _,sidecar=inspect_bundle(app,web,notices,runner)
    # Sign inside-out after all copies/resources are staged. Signing the app
    # signs its designated main executable and generates CodeResources.
    # Never use --deep for signing or add entitlements/signing credentials.
    runner(CODESIGN,"--force","--sign","-","--timestamp=none",str(sidecar))
    runner(CODESIGN,"--force","--sign","-","--timestamp=none",str(app))
    verify(app,web,notices,runner)

def main():
    if sys.platform!="darwin":
        raise SystemExit("Native macOS tools required; fixture tests are not native verification.")
    if len(sys.argv)==3 and sys.argv[1]=="binary":
        inspect_binary(Path(sys.argv[2]))
    elif len(sys.argv)==5 and sys.argv[1] in ("sign","verify"):
        args=[Path(p) for p in sys.argv[2:]]
        (sign_and_verify if sys.argv[1]=="sign" else verify)(*args)
    else:
        raise SystemExit("Usage: macos_portability.py binary <Mach-O> | sign/verify <app> <staged web> <staged notices>")

if __name__=="__main__":
    main()
