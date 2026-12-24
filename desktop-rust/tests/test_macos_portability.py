"""Exercise the real bundle gate using recorded Mach-O tool outputs.

On Linux these fixtures test the actual filesystem policy and tool sequencing,
not macOS Mach-O signing or native execution.
"""
from pathlib import Path
import importlib.util
import plistlib
import subprocess
import tempfile
import unittest

MODULE = Path(__file__).resolve().parents[1] / "macos_portability.py"
spec = importlib.util.spec_from_file_location("macos_portability", MODULE)
gate = importlib.util.module_from_spec(spec)
spec.loader.exec_module(gate)

SYSTEM = "/usr/lib/libSystem.B.dylib (compatibility version 1.0.0, current version 1351.0.0)"
HOMEBREW = "/opt/homebrew/opt/openssl@3/lib/libssl.3.dylib (compatibility version 3.0.0, current version 3.0.0)"

class MacPackageGate(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.addCleanup(self.temp.cleanup)
        self.root = Path(self.temp.name)
        self.app = self.root / "WinkTerm Rust Desktop.app"
        self.macos = self.app / "Contents/MacOS"
        self.macos.mkdir(parents=True)
        self.main = self.macos / "winkterm-desktop"
        self.sidecar = self.macos / "winkterm-rust"
        for path in (self.main,self.sidecar):
            path.write_bytes(b"\xcf\xfa\xed\xfe" + b"fixture")
            path.chmod(0o755)
        plist = self.app / "Contents/Info.plist"
        plist.write_bytes(plistlib.dumps({
            "CFBundleExecutable": "winkterm-desktop",
            "CFBundleIdentifier": "com.winkterm.rustdesktop",
        }))
        self.web = self.root / "web"
        self.notices = self.root / "notices"
        self.resource = self.app / "Contents/Resources"
        for name, data in {
            "web/index.html": b"exact UI",
            "web/_next/static/a.js": b"chunk",
            "notices/LICENSE": b"original MITNC",
            "notices/MIT-prior-contributions.txt": b"prior MIT",
            "notices/openssl-3.6.3-LICENSE.txt": b"exact OpenSSL license",
            "notices/libssh2-COPYING.txt": b"exact libssh2 notice",
            "notices/zlib-LICENSE.txt": b"exact zlib license",
            "notices/PROVENANCE.md": b"locked source provenance",
        }.items():
            for path in (self.root/name, self.resource/name):
                path.parent.mkdir(parents=True, exist_ok=True)
                path.write_bytes(data)
        self.commands = []
        self.links = {}
        self.rpaths = {}
        self.reject_verify = False
        self.sealed = True

    def fake_run(self, *args):
        self.commands.append(args)
        tool=Path(args[0]).name
        path=Path(args[-1])
        if tool == "lipo":
            return "arm64\n"
        if tool == "otool" and args[1] == "-L":
            deps = self.links.get(path, [SYSTEM])
            return str(path) + ":\n" + "\n".join("\t"+x for x in deps) + "\n"
        if tool == "otool" and args[1] == "-l":
            return "\n".join("Load command 1\n          cmd LC_RPATH\n      cmdsize 32\n         path "+p+" (offset 12)" for p in self.rpaths.get(path,[]))
        if tool == "codesign" and "--verify" in args and self.reject_verify:
            raise subprocess.CalledProcessError(1, args, "code has no resources but signature indicates they must be present")
        if tool == "codesign" and "--display" in args:
            return "Signature=adhoc\nSealed Resources version=2 rules=13 files=7\n" if self.sealed else "Signature=adhoc\nSealed Resources=none\n"
        assert tool == "codesign", args
        return ""

    def test_sign_nested_first_then_app_then_strict_verify(self):
        gate.sign_and_verify(self.app,self.web,self.notices,self.fake_run)
        signing=[a for a in self.commands if Path(a[0]).name=="codesign" and "--sign" in a]
        self.assertEqual([Path(a[-1]) for a in signing], [self.sidecar,self.app])
        self.assertTrue(all(a[a.index("--sign")+1]=="-" for a in signing))
        checks=[a for a in self.commands if Path(a[0]).name=="codesign" and "--verify" in a]
        self.assertTrue(any("--deep" in a and "--strict" in a and Path(a[-1])==self.app for a in checks))

    def test_reject_observed_homebrew_dependency_before_signing(self):
        self.links[self.sidecar]=[SYSTEM,HOMEBREW]
        with self.assertRaisesRegex(ValueError,"Non-system"):
            gate.sign_and_verify(self.app,self.web,self.notices,self.fake_run)
        self.assertFalse(any("--sign" in a for a in self.commands))

    def test_reject_non_system_rpath_and_undeclared_relative_dylib(self):
        self.rpaths[self.main]=["/opt/homebrew/lib"]
        with self.assertRaisesRegex(ValueError,"RPATH"):
            gate.inspect_bundle(self.app,self.web,self.notices,self.fake_run)
        self.rpaths.clear()
        self.links[self.main]=[SYSTEM,"@rpath/libssl.3.dylib (compatibility version 3.0.0, current version 3.0.0)"]
        with self.assertRaisesRegex(ValueError,"Non-system"):
            gate.inspect_bundle(self.app,self.web,self.notices,self.fake_run)

    def test_strict_verify_failure_is_fatal(self):
        self.reject_verify=True
        with self.assertRaises(subprocess.CalledProcessError):
            gate.sign_and_verify(self.app,self.web,self.notices,self.fake_run)

    def test_adhoc_without_resource_seal_is_fatal(self):
        self.sealed=False
        with self.assertRaisesRegex(ValueError,"resource seal"):
            gate.sign_and_verify(self.app,self.web,self.notices,self.fake_run)

    def test_changed_static_asset_rejected_even_if_index_matches(self):
        (self.resource/"web/_next/static/a.js").write_bytes(b"changed")
        with self.assertRaisesRegex(ValueError,"Resource"):
            gate.inspect_bundle(self.app,self.web,self.notices,self.fake_run)

    def test_other_embedded_macho_and_symlinks_cannot_evade_gate(self):
        extra = self.resource/"unexpected.dylib"
        extra.write_bytes(b"\xcf\xfa\xed\xfeextra")
        self.links[extra]=[HOMEBREW]
        with self.assertRaises(ValueError):
            gate.inspect_bundle(self.app,self.web,self.notices,self.fake_run)
        extra.unlink()
        (self.resource/"linked").symlink_to(self.sidecar)
        with self.assertRaisesRegex(ValueError,"Symlink"):
            gate.inspect_bundle(self.app,self.web,self.notices,self.fake_run)

    def test_wrong_identifier_and_arm64_gate(self):
        plist = self.app/"Contents/Info.plist"
        plist.write_bytes(plistlib.dumps({"CFBundleExecutable":"winkterm-desktop","CFBundleIdentifier":"unexpected"}))
        with self.assertRaisesRegex(ValueError,"identifier"):
            gate.inspect_bundle(self.app,self.web,self.notices,self.fake_run)
        plist.write_bytes(plistlib.dumps({"CFBundleExecutable":"winkterm-desktop","CFBundleIdentifier":"com.winkterm.rustdesktop"}))
        run=self.fake_run
        def wrong(*args):
            if Path(args[0]).name=="lipo":
                return "x86_64 arm64\n"
            return run(*args)
        with self.assertRaisesRegex(ValueError,"arm64"):
            gate.inspect_bundle(self.app,self.web,self.notices,wrong)

if __name__ == "__main__":
    unittest.main()
