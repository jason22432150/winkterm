"""Ensure CI's npm tarball hosts match its restricted official registry egress."""
import json, sys
from pathlib import Path
from urllib.parse import urlsplit
for name in (sys.argv[1:] or ["frontend/package-lock.json", "scripts/package-lock.json", "cli/package-lock.json"]):
    lock=json.loads(Path(name).read_text())
    count=0
    for package,meta in lock["packages"].items():
        resolved=meta.get("resolved")
        if not resolved:continue
        url=urlsplit(resolved)
        if url.scheme!="https" or url.netloc!="registry.npmjs.org" or not meta.get("integrity"):
            raise SystemExit(f"{name}: unpinned or non-official registry tarball: {package}")
        count+=1
    print(f"{name}: {count} integrity-pinned official npm tarballs")
