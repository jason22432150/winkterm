"""Exercise the real native staging entry point in a disposable directory."""
from pathlib import Path
import os
import platform
import shutil
import subprocess
import sys
import tempfile
import unittest

SCRIPT = Path(__file__).resolve().parents[1] / "prepare.py"

class NativeStage(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.addCleanup(self.temp.cleanup)
        self.repo = Path(self.temp.name)
        self.script = self.repo / "desktop-rust/prepare.py"
        self.output = self.script.parent / "src-tauri"
        self.output.mkdir(parents=True)
        shutil.copyfile(SCRIPT, self.script)
        self.host = next(x.split(": ", 1)[1] for x in
            subprocess.check_output(["rustc", "-vV"], text=True).splitlines()
            if x.startswith("host: "))
        for path, data in {
            "frontend/out/index.html": b"static",
            "frontend/out/_next/static/test.js": b"chunk",
            "LICENSE": b"license",
            "LICENSES/portable-pty-MIT.txt": b"Portable PTY notice",
            "LICENSES/MIT-prior-contributions.txt": b"prior notice",
            "frontend/assets/icon-only.png": b"png",
            "assets/logo.ico": b"ico",
            "assets/logo.icns": b"icns",
            "desktop-rust/vendor-notices/macos/openssl-3.6.3-LICENSE.txt": b"openssl-3.6.3-LICENSE.txt",
            "desktop-rust/vendor-notices/macos/libssh2-COPYING.txt": b"libssh2-COPYING.txt",
            "desktop-rust/vendor-notices/macos/zlib-LICENSE.txt": b"zlib-LICENSE.txt",
            "desktop-rust/vendor-notices/macos/PROVENANCE.md": b"PROVENANCE.md",
            "desktop-rust/vendor-notices/windows/PROVENANCE.md": b"WINDOWS-PROVENANCE.md",
        }.items():
            self.write(path, data)

    def write(self, name, data):
        target = self.repo / name
        target.parent.mkdir(parents=True, exist_ok=True)
        target.write_bytes(data)
        return target

    def run_stage(self, *args, env_override=None):
        env = dict(os.environ)
        if env_override: env.update(env_override)
        env.pop("CARGO_TARGET_DIR", None)
        return subprocess.run([sys.executable, str(self.script), *args],
                              capture_output=True, text=True, env=env)

    @unittest.skipUnless(sys.platform.startswith("linux") and platform.machine() == "x86_64", "Origin is Linux x86_64")
    def test_origin_debug_artifact_not_mislabeled_as_release(self):
        self.assertEqual(self.host, "x86_64-unknown-linux-gnu")
        self.write("ci-out/rust/winkterm-rust", b"CI debug artifact")
        result = self.run_stage("--ci-test")
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual((self.output/"binaries"/f"winkterm-rust-{self.host}").read_bytes(),
                         b"CI debug artifact")
        self.assertEqual((self.output/"web/index.html").read_bytes(), b"static")
        self.assertEqual((self.output/"notices/LICENSE").read_bytes(), b"license")
        self.assertIn("test artifact", result.stdout)
        self.assertFalse((self.repo/"backend-rust/target").exists())
        self.assertFalse((self.output/"web/notices").exists())

    def test_normal_mode_demands_native_release_artifact(self):
        suffix = ".exe" if "windows" in self.host else ""
        self.write(f"backend-rust/target/{self.host}/release/winkterm-rust{suffix}", b"release")
        result = self.run_stage()
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual((self.output/"binaries"/f"winkterm-rust-{self.host}{suffix}").read_bytes(), b"release")
        if suffix:
            self.assertEqual((self.output/"notices"/"PROVENANCE.md").read_bytes(), b"WINDOWS-PROVENANCE.md")
            for name in ("openssl-3.6.3-LICENSE.txt", "libssh2-COPYING.txt", "zlib-LICENSE.txt"):
                self.assertEqual((self.output/"notices"/name).read_bytes(), name.encode())

    @unittest.skipIf(sys.platform == "win32", "fixture uses a POSIX shim")
    def test_macos_adds_only_locked_vendored_crypto_notices(self):
        compiler = self.write("tool-bin/rustc", b"#!/bin/sh\nprintf 'host: aarch64-apple-darwin\\n'\n")
        compiler.chmod(0o755)
        self.write("backend-rust/target/aarch64-apple-darwin/release/winkterm-rust", b"release")
        names = ("openssl-3.6.3-LICENSE.txt", "libssh2-COPYING.txt", "zlib-LICENSE.txt", "PROVENANCE.md")
        result = self.run_stage(env_override={"PATH": str(compiler.parent)+os.pathsep+os.environ["PATH"]})
        self.assertEqual(result.returncode, 0, result.stderr)
        for name in names:
            self.assertEqual((self.output/"notices"/name).read_bytes(), name.encode())

    @unittest.skipUnless(sys.platform.startswith("linux") and platform.machine() == "x86_64", "Origin is Linux x86_64")
    def test_ci_linked_sidecar_rejected_before_stage(self):
        artifact = self.repo / "ci-out/rust/winkterm-rust"
        artifact.parent.mkdir(parents=True)
        artifact.symlink_to(self.write("foreign", b"bad"))
        result = self.run_stage("--ci-test")
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("Build the native backend", result.stderr)
        self.assertFalse((self.output/"binaries").exists())

if __name__ == "__main__":
    unittest.main()
