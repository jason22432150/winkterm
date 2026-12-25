import importlib.util
import io
import json
from pathlib import Path
import struct
import tempfile
import runpy
import subprocess
import sys
from unittest.mock import patch
import unittest
import zipfile

spec = importlib.util.spec_from_file_location("native_windows_package", Path(__file__).with_name("native-windows-package.py"))
m = importlib.util.module_from_spec(spec)
spec.loader.exec_module(m)

class WindowsGateTests(unittest.TestCase):
    def test_metadata_preserves_bytes_and_argv_with_spaces(self):
        # PowerShell passes only filenames to Python; no nested native argv
        # quoting and no UTF-16 text redirection anywhere in the export.
        helper = Path(__file__).with_name("cargo-metadata.py")
        raw = '{"package":"測試"}'.encode()
        with tempfile.TemporaryDirectory(prefix="CI fixture ") as d:
            out = Path(d) / "build metadata.json"
            manifest = str(Path(d) / "crate one" / "Cargo.toml")
            with patch.object(sys, "argv", [str(helper), str(out), manifest]), patch.object(
                    subprocess, "check_output", return_value=raw) as check:
                runpy.run_path(str(helper), run_name="__main__")
            check.assert_called_once_with(["cargo", "metadata", "--locked", "--format-version", "1",
                "--filter-platform", "x86_64-pc-windows-msvc", "--manifest-path", manifest])
            self.assertEqual(out.read_bytes(), raw)

    def test_preflight_does_not_depend_on_powershell_native_quote_mode(self):
        ps = Path(__file__).with_name("native-windows.ps1").read_text()
        self.assertIn("node --version", ps)
        self.assertNotIn("split(", ps)
        self.assertNotIn("SetEnvironmentVariable(", ps)
        self.assertIn('Remove-Item -LiteralPath "Env:$var"', ps)
        self.assertIn('Require (-not (Test-Path "Env:$var"))', ps)
        self.assertEqual(ps.count("python ci/cargo-metadata.py"), 2)

    def test_architecture_rejects_non_pe_non_native_and_dll(self):
        with tempfile.TemporaryDirectory() as temp:
            path = Path(temp) / "candidate.exe"
            for machine, magic, flags, success in ((0x8664,0x20b,2,True),
                                                 (0x14c,0x10b,2,False),
                                                 (0xaa64,0x20b,2,False),
                                                 (0x8664,0x20b,0x2002,False)):
                # Synthetic PE header only, never executed.
                header = b"MZ"+bytes(0x3a)+struct.pack("<I",0x40)+b"PE\0\0"
                header += struct.pack("<HHIIIHHH",machine,1,0,0,0,0xf0,flags,magic)
                path.write_bytes(header)
                if success:
                    m.verify_pe(path)
                else:
                    with self.assertRaises(ValueError):
                        m.verify_pe(path)
            path.write_bytes(b"not a PE")
            with self.assertRaises(ValueError):
                m.verify_pe(path)

    def test_resources_reject_changed_omitted_and_extra_file(self):
        with tempfile.TemporaryDirectory() as temp:
            a = Path(temp) / "a"
            b = Path(temp) / "b"
            a.mkdir(); b.mkdir()
            (a/"index.html").write_bytes(b"expected")
            (b/"index.html").write_bytes(b"expected")
            m.assert_same_tree(a,b)
            (b/"index.html").write_bytes(b"changed")
            with self.assertRaises(ValueError):
                m.assert_same_tree(a,b)
            (b/"index.html").unlink()
            with self.assertRaises(ValueError):
                m.assert_same_tree(a,b)
            (b/"index.html").write_bytes(b"expected")
            (b/"extra").write_bytes(b"unknown")
            with self.assertRaises(ValueError):
                m.assert_same_tree(a,b)
    def test_portable_assembly_preserves_exact_files_and_rejects_rebuild(self):
        with tempfile.TemporaryDirectory() as temp:
            root = Path(temp)
            target, staged, output, repo = (root/k for k in ("target", "staged", "output", "repo"))
            output.mkdir()
            def write(base, rel, data):
                path = base/rel
                path.parent.mkdir(parents=True,exist_ok=True)
                path.write_bytes(data)
                return path
            pe = (b"MZ"+bytes(0x3a)+struct.pack("<I",0x40)+b"PE\0\0"+
                  struct.pack("<HHIIIHHH",0x8664,1,0,0,0,0xf0,2,0x20b))
            raw = write(root,"raw.exe",pe)
            write(target,"winkterm-desktop.exe",pe)
            write(target,"winkterm-rust.exe",pe)
            for name, data in (("index.html",b"index"),("_next/static/main.js",b"chunk")):
                write(repo,"frontend/out/"+name,data)
                for base in (staged,target):
                    write(base,"web/"+name,data)
            for name, rel in {
                "LICENSE":"LICENSE",
                "portable-pty-MIT.txt":"LICENSES/portable-pty-MIT.txt",
                "MIT-prior-contributions.txt":"LICENSES/MIT-prior-contributions.txt",
                "openssl-3.6.3-LICENSE.txt":"desktop-rust/vendor-notices/macos/openssl-3.6.3-LICENSE.txt",
                "libssh2-COPYING.txt":"desktop-rust/vendor-notices/macos/libssh2-COPYING.txt",
                "zlib-LICENSE.txt":"desktop-rust/vendor-notices/macos/zlib-LICENSE.txt",
                "PROVENANCE.md":"desktop-rust/vendor-notices/windows/PROVENANCE.md",
            }.items():
                data = rel.encode()
                write(repo,rel,data)
                for base in (staged,target):
                    write(base,"notices/"+name,data)
            for name in ("backend-cargo-metadata.json","desktop-cargo-metadata.json"):
                meta = {"resolve": {"nodes": [{"id": "crate"}]}, "packages": [{
                    "id": "crate", "name": "demo", "version": "1", "license": "MIT",
                    "authors": ["Emilio Cobos Álvarez"], "source": "path+file:///測試"}]}
                write(output,name,json.dumps(meta, ensure_ascii=False).encode("utf-8"))
            write(repo,"frontend/package-lock.json",
                  '{"packages":{"node_modules/套件":{"version":"1"}}}'.encode("utf-8"))
            write(target,"not-for-export.json",b"synthetic private config")
            # Exercise the production CLI with cp1252 as the implicit text
            # encoding even when this test runs on a UTF-8 Linux host.
            with patch.object(io, "text_encoding", lambda enc=None, *args: enc or "cp1252"), patch.object(
                    sys, "argv", [m.__file__, *map(str, (target, staged, raw, output, repo))]):
                runpy.run_path(m.__file__, run_name="__main__")
            archive=output/(m.PACKAGE+".zip")
            self.assertEqual((output/(archive.name+".sha256")).read_text().split()[0],m.sha256(archive))
            with zipfile.ZipFile(archive) as z:
                inventory = json.loads(z.read(m.PACKAGE+"/dependency-inventory.json").decode("utf-8"))
                self.assertEqual(inventory["cargo"][0]["source"], "path+file:///測試")
                self.assertEqual(inventory["npm"][0]["name"], "套件")
                self.assertEqual(z.read(m.PACKAGE+"/winkterm-rust.exe"),pe)
                self.assertEqual(z.read(m.PACKAGE+"/web/_next/static/main.js"),b"chunk")
                self.assertNotIn(m.PACKAGE+"/not-for-export.json",z.namelist())
            with self.assertRaisesRegex(ValueError,"overwrite"):
                m.package(target,staged,raw,output,repo)
            write(target,"winkterm-rust.exe",pe+b"changed")
            with self.assertRaisesRegex(ValueError,"differs"):
                m.package(target,staged,raw,output,repo)

if __name__=="__main__":
    unittest.main()
