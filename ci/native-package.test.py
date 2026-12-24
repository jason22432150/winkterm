"""Contract tests for the native package layout; fixture binaries are never executed."""
import hashlib
import importlib.util
import json
import os
from pathlib import Path
import tarfile
import tempfile
import unittest

spec = importlib.util.spec_from_file_location("native_package", Path(__file__).with_name("native-package.py"))
module = importlib.util.module_from_spec(spec)
spec.loader.exec_module(module)

class NativePackage(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.addCleanup(self.temp.cleanup)
        root = Path(self.temp.name)
        self.target = root / "target"
        self.output = root / "output"
        self.output.mkdir()
        for name, contents in {
            "winkterm-desktop": b"native-test", "winkterm-rust": b"sidecar-test",
            "web/index.html": b"react", "web/_next/static/a.js": b"chunk",
            "notices/LICENSE": b"MITNC", "notices/MIT-prior-contributions.txt": b"MIT",
        }.items():
            p = self.target / name
            p.parent.mkdir(parents=True, exist_ok=True)
            p.write_bytes(contents)
            if name.startswith("winkterm-"):
                p.chmod(0o755)
        meta = {"resolve": {"nodes": [{"id": "crate/1"}]},
                "packages": [{"id": "crate/1", "name": "crate", "version": "1",
                              "license": "MIT", "source": "registry+https://github.com/rust-lang/crates.io-index"}]}
        for name in ("desktop-cargo-metadata.json", "backend-cargo-metadata.json"):
            (self.output/name).write_text(json.dumps(meta))
        (self.output/"native-runtime-dependencies.tsv").write_text("glib\t2.84.4\n")
        self.lock = root/"package-lock.json"
        self.lock.write_text('{"packages":{"node_modules/ui":{"version":"1","license":"MIT"}}}')

    def test_actual_layout_and_manifest(self):
        archive = module.assemble(self.target, self.output, self.lock)
        base = module.BUNDLE
        with tarfile.open(archive, "r:gz") as tf:
            self.assertEqual(tf.extractfile(base+"/bin/winkterm-rust").read(), b"sidecar-test")
            self.assertEqual(tf.extractfile(base+"/lib/WinkTerm Rust Desktop/web/index.html").read(), b"react")
            self.assertEqual(tf.extractfile(base+"/lib/WinkTerm Rust Desktop/notices/LICENSE").read(), b"MITNC")
            inv = json.load(tf.extractfile(base+"/dependency-inventory.json"))
            self.assertEqual(len(inv["cargo"]), 1)
            self.assertEqual(inv["cargo"][0]["license"], "MIT")
            self.assertTrue(inv["not_a_complete_sbom"])
            for line in tf.extractfile(base+"/SHA256SUMS").read().decode().splitlines():
                digest, path = line.split("  ", 1)
                self.assertEqual(hashlib.sha256(tf.extractfile(base+"/"+path).read()).hexdigest(), digest)
        self.assertIn(hashlib.sha256(archive.read_bytes()).hexdigest(),
                      archive.with_suffix(".gz.sha256").read_text())

    def test_no_license_no_package(self):
        (self.target/"notices/LICENSE").unlink()
        with self.assertRaisesRegex(ValueError, "resource missing"):
            module.assemble(self.target, self.output, self.lock)
        self.assertFalse((self.output/(module.BUNDLE+".tar.gz")).exists())

    @unittest.skipIf(os.name == "nt", "link privileges")
    def test_reject_linked_resources(self):
        (self.target/"web/linked").symlink_to(self.lock)
        with self.assertRaisesRegex(ValueError, "must not contain links"):
            module.assemble(self.target, self.output, self.lock)

if __name__ == "__main__":
    unittest.main()
