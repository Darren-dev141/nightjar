"""Tests for `client/decky/package_plugin.py`, with the rules Decky Loader and DeckyHub read a ZIP by."""

from __future__ import annotations

import json
import shutil
import sys
import tempfile
import unittest
import zipfile
from pathlib import Path

DECKY_DIR = Path(__file__).resolve().parents[1]
if str(DECKY_DIR) not in sys.path:
    sys.path.insert(0, str(DECKY_DIR))

import package_plugin  # noqa: E402


class PackageTests(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name).resolve()
        self.source = self.root / "client/decky"
        shutil.copytree(DECKY_DIR, self.source, ignore=shutil.ignore_patterns("node_modules", "dist", "out", "__pycache__"))
        shutil.copy(DECKY_DIR.parent / "LICENSE.txt", self.root / "client/LICENSE.txt")
        # Stand-ins for what `npm ci` and `npm run build` leave.
        (self.source / "dist").mkdir()
        (self.source / "dist/index.js").write_text("export default 1;\n", encoding="utf-8")
        for name in package_plugin.BUNDLED:
            package = self.source / "node_modules" / name
            package.mkdir(parents=True)
            (package / "package.json").write_text('{"version": "1.2.3", "license": "MIT"}', encoding="utf-8")
            (package / "LICENSE").write_text(f"licence of {name}", encoding="utf-8")

    def pack(self, name: str = "a.zip") -> Path:
        out = self.root / name
        package_plugin.write_zip(package_plugin.plugin_files(self.source, "8.0.2"), out)
        return out

    def test_zip_has_the_one_folder_decky_installs_from_an_address(self):
        with zipfile.ZipFile(self.pack()) as archive:
            names = archive.namelist()
            # backend/decky_loader/browser.py, _install() with version "dev".
            self.assertEqual([n for n in names if n.endswith("/plugin.json") and n.count("/") == 1], ["Nightjar/plugin.json"])
            self.assertEqual({n.split("/")[0] for n in names}, {"Nightjar"})
            plugin = json.loads(archive.read("Nightjar/plugin.json"))
            package = json.loads(archive.read("Nightjar/package.json"))
            notices = archive.read("Nightjar/THIRD_PARTY_LICENSES.txt").decode("utf-8")
            self.assertIn(b"GNU GENERAL PUBLIC LICENSE", archive.read("Nightjar/LICENSE"))
        self.assertEqual((plugin["name"], plugin["flags"], plugin["api_version"]), ("Nightjar", [], 1))
        self.assertEqual((package["version"], package["type"]), ("8.0.2", "module"))
        self.assertEqual(package["repository"], "https://github.com/RamazanKara/nightjar")
        self.assertNotIn("remote_binary", package)
        for name in package_plugin.BUNDLED:
            self.assertIn(f"licence of {name}", notices)

    def test_zip_holds_the_plugin_and_nothing_from_development(self):
        with zipfile.ZipFile(self.pack()) as archive:
            names = {n.removeprefix("Nightjar/") for n in archive.namelist()}
        modules = {p.relative_to(DECKY_DIR).as_posix() for p in (DECKY_DIR / "py_modules").rglob("*.py")}
        self.assertEqual(names, modules | {"LICENSE", "README.md", "THIRD_PARTY_LICENSES.txt", "dist/index.js",
                                           "main.py", "package.json", "plugin.json"})

    def test_same_sources_give_the_same_bytes(self):
        first = self.pack().read_bytes()
        for path in self.source.rglob("*"):
            path.touch()
        self.assertEqual(self.pack("b.zip").read_bytes(), first)

    def test_an_unbuilt_plugin_is_not_packed(self):
        (self.source / "dist/index.js").unlink()
        with self.assertRaises(FileNotFoundError):
            self.pack()

    def test_version_is_nightjars(self):
        self.assertRegex(package_plugin.nightjar_version(DECKY_DIR.parent / "app/build.gradle"), r"^\d+\.\d+\.\d+")

    def test_lockfile_matches_the_manifest(self):
        package = json.loads((DECKY_DIR / "package.json").read_text(encoding="utf-8"))
        lock = json.loads((DECKY_DIR / "package-lock.json").read_text(encoding="utf-8"))
        root = lock["packages"][""]
        for key in ("dependencies", "devDependencies"):
            self.assertEqual(root[key], package[key])
        for name, entry in lock["packages"].items():
            if name:
                self.assertTrue(entry["resolved"].startswith("https://registry.npmjs.org/"), name)
                self.assertTrue(entry["integrity"].startswith("sha512-"), name)


if __name__ == "__main__":
    unittest.main()
