#!/usr/bin/env python3
"""Small advisory report for the public, locked Rust dependency graph.

Uses only Python's standard library and OSV's public batch endpoint.
Exit 1 means advisories were found; a network/response error is not clean.
"""
import json
import sys
import tomllib
from pathlib import Path
from urllib.request import Request, urlopen

LOCK = Path(__file__).resolve().parents[2] / "backend-rust" / "Cargo.lock"
API = "https://api.osv.dev/v1/querybatch"


def main():
    packages = tomllib.loads(LOCK.read_text(encoding="utf-8"))["package"]
    queries = []
    for item in packages:
        if item["name"] == "winkterm-rust" and "source" not in item:
            continue
        if item.get("source") != "registry+https://github.com/rust-lang/crates.io-index":
            raise ValueError("Unsupported dependency source; review manually")
        queries.append({"package": {"ecosystem": "crates.io", "name": item["name"]},
                        "version": item["version"]})
    if not queries:
        raise ValueError("No registry dependencies found")
    print(f"Checking {len(queries)} locked crate versions")
    matches = set()
    pending = queries
    # Follow pagination without silently dropping any result. Keep the
    # whole report bounded by CI's step timeout and a finite page limit.
    for _ in range(10):
        if not pending:
            break
        next_pending = []
        for offset in range(0, len(pending), 100):
            batch = pending[offset:offset + 100]
            request = Request(API, data=json.dumps({"queries": batch}).encode(),
                              headers={"Content-Type": "application/json"})
            with urlopen(request, timeout=20) as response:
                results = json.load(response)["results"]
            if len(results) != len(batch):
                raise ValueError("Incomplete advisory response")
            for query, result in zip(batch, results, strict=True):
                for vuln in result.get("vulns", []):
                    matches.add((query["package"]["name"], query["version"], vuln["id"]))
                if result.get("next_page_token"):
                    next_pending.append({**query, "page_token": result["next_page_token"]})
        pending = next_pending
    if pending:
        raise ValueError("Advisory pagination limit reached")
    for name, version, advisory in sorted(matches):
        print(f"{name} {version}: https://osv.dev/vulnerability/{advisory}")
    print(f"{len(matches)} package/advisory matches; aliases may describe the same issue")
    return 1 if matches else 0


if __name__ == "__main__":
    try:
        sys.exit(main())
    except Exception as error:
        print(f"Advisory scan incomplete: {error}", file=sys.stderr)
        sys.exit(2)
