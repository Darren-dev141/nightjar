#!/usr/bin/env python3
"""Tests for gen_packages.py over the real file list of Nightjar 8.0.1."""

from __future__ import annotations

import base64
import contextlib
import io
import json
import re
import sys
import unittest
from pathlib import Path
from urllib.parse import unquote
from xml.etree import ElementTree

SCRIPTS_DIR = Path(__file__).resolve().parent
sys.path.insert(0, str(SCRIPTS_DIR))
import gen_packages  # noqa: E402

SUMS = SCRIPTS_DIR / "fixtures" / "SHA256SUMS-8.0.1.txt"
DESKTOP = SCRIPTS_DIR.parent / "protocol" / "desktop"
WINGET = "winget/manifests/r/RamazanKara/Nightjar/8.0.1/RamazanKara.Nightjar"


def release():
    return gen_packages.Release.read("8.0.1", SUMS, gen_packages.REPOSITORY)


class GenPackagesTest(unittest.TestCase):
    def setUp(self):
        self.files = gen_packages.nightjar(release(), "2026-12-21")
        self.published = release().digests

    def test_every_address_is_a_published_file_with_its_own_checksum(self):
        address = re.compile(r"releases/download/v8\.0\.1/([^\"'\s]+)")
        digest = re.compile(r"\b[0-9a-fA-F]{64}\b")
        # winget and Scoop put the checksum after its address, Chocolatey on the next line.
        for name in (f"{WINGET}.installer.yaml", "scoop/nightjar.json",
                     "chocolatey/nightjar/tools/chocolateyinstall.ps1"):
            text = self.files[name]
            found = list(address.finditer(text))
            self.assertEqual(2, len(found), name)
            for match in found:
                expected = self.published[match.group(1)]
                self.assertEqual(expected, digest.search(text, match.end()).group().lower(), match.group(1))

    def test_winget_ties_the_package_to_the_setups_entry(self):
        installer = self.files[f"{WINGET}.installer.yaml"]
        self.assertIn(f'ProductCode: "{gen_packages.WINDOWS_PRODUCT}"\n', installer)
        setup = (DESKTOP / "packaging" / "windows" / "nightjar.iss").read_text(encoding="utf-8")
        self.assertIn("AppId={" + gen_packages.WINDOWS_PRODUCT.removesuffix("_is1"), setup)
        self.assertIn('PackageVersion: "8.0.1"\n', installer)
        self.assertIn('- Architecture: "x64"\n  InstallerUrl: ', installer)
        self.assertEqual(3, sum(name.startswith("winget/") for name in self.files))

    def test_windows_packages_name_themselves_to_the_setup(self):
        package = (DESKTOP / "src" / "self_update" / "package.rs").read_text(encoding="utf-8")
        for file, name in (
            (f"{WINGET}.installer.yaml", "winget"),
            ("chocolatey/nightjar/tools/chocolateyinstall.ps1", "Chocolatey"),
        ):
            self.assertIn(f"/INSTALLEDBY={name.lower()}", self.files[file])
            self.assertIn(f'name: "{name}"', package)

    def test_scoop_updates_itself_from_the_releases_checksums(self):
        manifest = json.loads(self.files["scoop/nightjar.json"])
        self.assertEqual("nightjar.exe", manifest["bin"])
        for arch, now in manifest["architecture"].items():
            later = manifest["autoupdate"]["architecture"][arch]["url"]
            self.assertEqual(now["url"], later.replace("$version", "8.0.1"))
        self.assertEqual("$baseurl/SHA256SUMS-$version.txt", manifest["autoupdate"]["hash"]["url"])

    def test_chocolatey_metadata_is_well_formed(self):
        root = ElementTree.fromstring(self.files["chocolatey/nightjar/nightjar.nuspec"])
        space = {"n": "http://schemas.microsoft.com/packaging/2015/06/nuspec.xsd"}
        self.assertEqual("nightjar", root.findtext("n:metadata/n:id", None, space))
        self.assertEqual("8.0.1", root.findtext("n:metadata/n:version", None, space))

    def test_nix_hashes_are_the_checksums_in_base64(self):
        text = self.files["nixpkgs/pkgs/by-name/ni/nightjar-desktop/package.nix"]
        for arch in ("x86_64", "aarch64"):
            encoded = re.search(rf'arch = "{arch}";\s+hash = "sha256-([^"]+)"', text).group(1)
            self.assertEqual(
                self.published[f"nightjar-desktop-8.0.1-linux-{arch}.tar.gz"],
                base64.b64decode(encoded).hex(),
            )

    def test_the_obtainium_filter_picks_one_file(self):
        app = json.loads(unquote(self.files["obtainium/link.txt"].strip().removeprefix("obtainium://app/")))
        wanted = re.compile(json.loads(app["additionalSettings"])["apkFilterRegEx"])
        self.assertEqual(["nightjar.apk"], [name for name in self.published if wanted.search(name)])

    def test_a_release_without_arm_linux_only_lacks_the_nix_file(self):
        without = {k: v for k, v in self.published.items() if "linux-aarch64" not in k}
        with contextlib.redirect_stdout(io.StringIO()) as said:
            files = gen_packages.nightjar(gen_packages.Release("8.0.1", without, gen_packages.REPOSITORY), "2026-12-21")
        self.assertEqual({name: text for name, text in self.files.items() if not name.startswith("nixpkgs/")}, files)
        self.assertIn("::warning::no nixpkgs file", said.getvalue())

    def test_nothing_is_made_for_a_prerelease_or_a_missing_file(self):
        with self.assertRaisesRegex(ValueError, "stable releases only"):
            gen_packages.Release("8.0.2-rc.1", self.published, gen_packages.REPOSITORY)
        without = {k: v for k, v in self.published.items() if "arm64-setup" not in k}
        with self.assertRaisesRegex(ValueError, "windows-arm64-setup.exe"):
            gen_packages.nightjar(
                gen_packages.Release("8.0.1", without, gen_packages.REPOSITORY), "2026-12-21"
            )


if __name__ == "__main__":
    unittest.main()
