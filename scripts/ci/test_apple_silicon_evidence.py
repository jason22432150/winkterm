import hashlib
import importlib.util
import json
from pathlib import Path
import tempfile
import unittest

spec = importlib.util.spec_from_file_location("verifier", Path(__file__).with_name("verify_apple_silicon_evidence.py"))
verifier = importlib.util.module_from_spec(spec)
spec.loader.exec_module(verifier)


class EvidenceTests(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.addCleanup(self.temp.cleanup)
        self.root = Path(self.temp.name)
        self.document = {
            "schema": 1, "commit": verifier.REVIEWED_SHA,
            "target": verifier.TARGET, "toolchain": verifier.TOOLCHAIN,
            "runner": "operator-disposable-vm",
            "vm_isolation": "operator-attested-not-machine-verified",
            "status": "success", "macos": "15.7.3",
            "rust": {"host": verifier.TARGET, "release": verifier.TOOLCHAIN},
            "xcode": {"version": "Xcode 16.2", "build": "Build version 16C5032a"},
            "steps": [],
        }
        for name in verifier.STEPS:
            step = {"name": name, "status": "success"}
            if name in verifier.COMMANDS:
                data = (name + "\n").encode()
                (self.root / (name + ".log")).write_bytes(data)
                step.update(exit_code=0, log_sha256=hashlib.sha256(data).hexdigest())
            self.document["steps"].append(step)
        self.save()

    def save(self):
        (self.root / "result.json").write_text(json.dumps(self.document), encoding="utf-8")

    def test_valid_fixture_is_consistent_but_not_native_verified(self):
        output = verifier.verify(self.root, verifier.REVIEWED_SHA)
        self.assertTrue(output["evidence_consistent"])
        self.assertFalse(output["native_execution_verified"])
        self.assertFalse(output["github_required_check_satisfied"])

    def test_rejects_unreviewed_commit_and_wrong_os(self):
        with self.assertRaises(ValueError):
            verifier.verify(self.root, "a" * 40)
        self.document["macos"] = "26.0"
        self.save()
        with self.assertRaises(ValueError):
            verifier.verify(self.root, verifier.REVIEWED_SHA)

    def test_rejects_missing_or_failed_steps(self):
        self.document["steps"].pop()
        self.save()
        with self.assertRaises(ValueError):
            verifier.verify(self.root, verifier.REVIEWED_SHA)
        self.document["steps"].append({"name": "codex-native", "status": "failed"})
        self.save()
        with self.assertRaises(ValueError):
            verifier.verify(self.root, verifier.REVIEWED_SHA)

    def test_rejects_changed_log_and_symlink(self):
        log = self.root / "build.log"
        log.write_bytes(b"tampered")
        with self.assertRaises(ValueError):
            verifier.verify(self.root, verifier.REVIEWED_SHA)
        log.unlink()
        log.symlink_to(self.root / "clone.log")
        with self.assertRaises(ValueError):
            verifier.verify(self.root, verifier.REVIEWED_SHA)

    def test_rejects_oversized_or_symlinked_manifest(self):
        manifest = self.root / "result.json"
        manifest.write_bytes(b"x" * (verifier.JSON_LIMIT + 1))
        with self.assertRaises(ValueError):
            verifier.verify(self.root, verifier.REVIEWED_SHA)
        manifest.unlink()
        manifest.symlink_to(self.root / "clone.log")
        with self.assertRaises(ValueError):
            verifier.verify(self.root, verifier.REVIEWED_SHA)


if __name__ == "__main__":
    unittest.main()
