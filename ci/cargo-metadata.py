"""Record raw UTF-8 cargo metadata without PowerShell 5 quote/encoding changes."""
from pathlib import Path
import subprocess
import sys

if __name__ == "__main__":
    output, manifest = sys.argv[1:]
    data = subprocess.check_output([
        "cargo", "metadata", "--locked", "--format-version", "1",
        "--filter-platform", "x86_64-pc-windows-msvc", "--manifest-path", manifest,
    ])
    Path(output).write_bytes(data)
