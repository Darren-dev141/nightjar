#!/usr/bin/env python3
"""Tests for gen_flatpak_repo_meta.py and AppStream metainfo.xml validity."""

from __future__ import annotations

import base64
import configparser
import re
import sys
import tempfile
import unittest
import xml.etree.ElementTree as ET
from pathlib import Path

SCRIPTS_DIR = Path(__file__).resolve().parent
CLIENT_DIR = SCRIPTS_DIR.parent
sys.path.insert(0, str(SCRIPTS_DIR))
import gen_flatpak_repo_meta  # noqa: E402


class GenFlatpakRepoMetaTest(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.root = Path(self.tmp.name)

    def tearDown(self):
        self.tmp.cleanup()

    def test_writes_valid_unsigned_flatpakref_and_flatpakrepo(self):
        ref_file, repo_file = gen_flatpak_repo_meta.write_meta(
            repo_url="https://ramazankara.github.io/nightjar/flatpak/repo",
            out_dir=self.root / "flatpak",
        )
        ref_text = ref_file.read_text(encoding="utf-8")
        repo_text = repo_file.read_text(encoding="utf-8")
        self.assertNotIn("\r", ref_text)
        self.assertNotIn("\r", repo_text)

        ref = configparser.ConfigParser(interpolation=None)
        ref.optionxform = str
        ref.read_string(ref_text)
        self.assertEqual(ref["Flatpak Ref"]["Name"], "io.github.ramazankara.nightjar")
        self.assertEqual(ref["Flatpak Ref"]["Branch"], "stable")
        self.assertEqual(ref["Flatpak Ref"]["Url"], "https://ramazankara.github.io/nightjar/flatpak/repo/")
        self.assertEqual(ref["Flatpak Ref"]["SuggestRemoteName"], "nightjar")
        self.assertEqual(ref["Flatpak Ref"]["RuntimeRepo"], "https://dl.flathub.org/repo/flathub.flatpakrepo")
        self.assertEqual(ref["Flatpak Ref"]["IsRuntime"], "false")
        self.assertNotIn("GPGKey", ref["Flatpak Ref"])

        repo = configparser.ConfigParser(interpolation=None)
        repo.optionxform = str
        repo.read_string(repo_text)
        self.assertEqual(repo["Flatpak Repo"]["Title"], "Nightjar")
        self.assertEqual(repo["Flatpak Repo"]["Url"], "https://ramazankara.github.io/nightjar/flatpak/repo/")
        self.assertNotIn("GPGKey", repo["Flatpak Repo"])

    def test_embeds_gpg_key_from_binary_file_and_base64(self):
        key_bytes = b"\x99\x01\x02dummy-openpgp-public-key"
        key_file = self.root / "pub.gpg"
        key_file.write_bytes(key_bytes)
        expected = base64.b64encode(key_bytes).decode("ascii")

        ref_file, repo_file = gen_flatpak_repo_meta.write_meta(
            repo_url="https://ramazankara.github.io/nightjar/flatpak/repo/",
            out_dir=self.root / "signed",
            gpg_key_file=key_file,
        )
        self.assertIn(f"GPGKey={expected}\n", ref_file.read_text(encoding="utf-8"))
        self.assertIn(f"GPGKey={expected}\n", repo_file.read_text(encoding="utf-8"))

        ref_text = gen_flatpak_repo_meta.render_flatpakref(
            repo_url="https://ramazankara.github.io/nightjar/flatpak/repo/",
            gpg_key=gen_flatpak_repo_meta.normalize_gpg_key(gpg_key_b64=f"  {expected[:8]}\n{expected[8:]}  "),
        )
        self.assertIn(f"GPGKey={expected}\n", ref_text)

    def test_rejects_insecure_url_or_invalid_gpg_key(self):
        with self.assertRaisesRegex(ValueError, "https://"):
            gen_flatpak_repo_meta.render_flatpakref(repo_url="http://example.com/repo/")
        with self.assertRaisesRegex(ValueError, "invalid base64"):
            gen_flatpak_repo_meta.normalize_gpg_key(gpg_key_b64="!!!not-base64!!!")

    def test_metainfo_xml_has_appstream_releases_and_screenshots(self):
        metainfo = CLIENT_DIR / "protocol" / "desktop" / "packaging" / "linux" / "io.github.ramazankara.nightjar.metainfo.xml"
        root = ET.parse(metainfo).getroot()
        self.assertEqual(root.tag, "component")
        self.assertEqual(root.findtext("id"), "io.github.ramazankara.nightjar")
        screenshots = root.findall("screenshots/screenshot")
        self.assertGreaterEqual(len(screenshots), 1)
        for shot in screenshots:
            img = shot.findtext("image")
            self.assertTrue(img and img.startswith("https://"), f"invalid screenshot URL: {img}")
            self.assertTrue(shot.findtext("caption"), "screenshot missing caption")
        releases = root.findall("releases/release")
        self.assertGreaterEqual(len(releases), 1)
        self.assertTrue(releases[0].attrib.get("date"))
        # Software centers show this list; tools/nightjar_notes.py adds each stable release to it.
        gradle = (CLIENT_DIR / "app" / "build.gradle").read_text(encoding="utf-8")
        version = re.search(r'(?m)^\s*versionName\s*=?\s*"([^"]+)"', gradle)
        if "-" not in version[1]:
            self.assertEqual(releases[0].attrib.get("version"), version[1])


if __name__ == "__main__":
    unittest.main()
