import importlib.util
import pathlib
import subprocess
import sys
import tempfile
import unittest
from unittest.mock import patch

spec = importlib.util.spec_from_file_location("backup", pathlib.Path(__file__).with_name("apple-silicon-backup.py"))
backup = importlib.util.module_from_spec(spec)
spec.loader.exec_module(backup)
SHA = next(iter(backup.REVIEWED_COMMITS))


class BackupTests(unittest.TestCase):
    def test_request(self):
        with patch.object(backup.platform, "system", return_value="Darwin"), patch.object(backup.platform, "machine", return_value="arm64"), patch.object(backup.platform, "mac_ver", return_value=("15.7", (), "")), patch.object(backup.os, "geteuid", return_value=501):
            backup.validate_request(SHA, True)
            for commit, confirmed in [(SHA, False), ("a"*40, True), ("bad", True)]:
                with self.assertRaises(ValueError):
                    backup.validate_request(commit, confirmed)
            with patch.object(backup.os, "geteuid", return_value=0):
                with self.assertRaises(ValueError):
                    backup.validate_request(SHA, True)
            with patch.object(backup.platform, "machine", return_value="x86_64"):
                with self.assertRaises(ValueError):
                    backup.validate_request(SHA, True)
            with patch.object(backup.platform, "mac_ver", return_value=("26.0", (), "")):
                with self.assertRaises(ValueError):
                    backup.validate_request(SHA, True)


    def test_rust_toolchain_policy(self):
        valid = (b"rustc 1.100.1 (e64379e5e 2025-09-18)\\n"
                 b"binary: rustc\\nhost: aarch64-apple-darwin\\n"
                 b"release: 1.100.1\\nLLVM version: 20.1.7\\n")
        self.assertEqual(backup.parse_rust_toolchain(valid),
                         {"host": backup.TARGET, "release": backup.TOOLCHAIN})
        invalid = (
            valid.replace(b"host: aarch64-apple-darwin", b"host: x86_64-apple-darwin"),
            valid.replace(b"release: 1.100.1", b"release: 1.100.0"),
            valid.replace(b"rustc 1.100.1", b"rustc 1.100.0"),
            valid + b"host: aarch64-apple-darwin\\n",
            valid.replace(b"host: aarch64-apple-darwin\\n", b""),
            b"\\xff",
            b"x" * 4097,
        )
        for output in invalid:
            with self.subTest(output=output[:60]), self.assertRaises(ValueError):
                backup.parse_rust_toolchain(output)

    def test_xcode_16_2_policy(self):
        output = b"Xcode 16.2\nBuild version 16C5032a\n"
        self.assertEqual(backup.parse_xcode_16_2(output),
                         {"version": "Xcode 16.2", "build": "Build version 16C5032a"})
        invalid = (
            b"Xcode 15.4\nBuild version 15F31d\n",
            b"Xcode 16.1\nBuild version 16B40\n",
            b"Xcode 16.4\nBuild version 16F6\n",
            b"Xcode 26.0\nBuild version 17A1\n",
            b"Xcode 16.2\n",
            b"Xcode 16.2\nBuild version 16C5032a\nextra\n",
            b"Xcode 16.2-beta\nBuild version 16C5032a\n",
            b"Xcode 16.2\nBuild version invalid identifier\n",
            b"\xff",
            b"x" * 4097,
        )
        for output in invalid:
            with self.subTest(output=output[:60]), self.assertRaises(ValueError):
                backup.parse_xcode_16_2(output)

    def execute(self, code, timeout=5):
        with tempfile.TemporaryFile() as log:
            result = backup.execute([sys.executable, "-c", code], ".", {}, log, timeout)
            log.seek(0)
            return result, log.read()

    def test_success(self):
        self.assertEqual(self.execute("print('ok')"), (0, b"ok\n"))

    def test_nonzero(self):
        self.assertEqual(self.execute("raise SystemExit(7)")[0], 7)

    def test_timeout(self):
        with self.assertRaises(subprocess.TimeoutExpired):
            self.execute("import time; time.sleep(30)", timeout=0.2)

    def test_log_limit(self):
        with patch.object(backup, "LOG_LIMIT", 1024):
            with self.assertRaisesRegex(RuntimeError, "log exceeded"):
                self.execute("print('x'*4096)")

if __name__ == "__main__":
    unittest.main()
