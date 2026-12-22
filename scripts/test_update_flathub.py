#!/usr/bin/env python3
"""Tests for update_flathub.py."""

from __future__ import annotations

import unittest

import update_flathub as flathub

OLD, NEW = "a" * 40, "b" * 40
MANIFEST = f"""modules:
  - name: other
    sources:
      - type: git
        url: https://example.org/other.git
        tag: v1
        commit: {"c" * 40}
  - name: nightjar
    sources:
      - type: git
        url: https://github.com/RamazanKara/nightjar.git
        tag: v8.0.1
        commit: {OLD}
      - cargo-sources.json
      - type: file
        tag: v0
"""


class UpdateFlathub(unittest.TestCase):
    def test_only_the_nightjar_source_moves(self):
        text, old = flathub.set_source(MANIFEST, "v8.0.3", NEW)
        self.assertEqual(old, OLD)
        self.assertEqual(text, MANIFEST.replace("v8.0.1", "v8.0.3").replace(OLD, NEW))

    def test_the_url_may_be_the_first_key_and_the_last_line(self):
        manifest = f"sources:\n  - tag: 'v8.0.1'\n    commit: {OLD}\n    url: https://github.com/RamazanKara/nightjar"
        text, old = flathub.set_source(manifest, "v8.0.3", NEW)
        self.assertEqual(old, OLD)
        self.assertEqual(text, f"sources:\n  - tag: v8.0.3\n    commit: {NEW}\n    url: https://github.com/RamazanKara/nightjar")

    def test_a_manifest_it_does_not_understand_is_refused(self):
        for manifest in (
            "modules: []\n",
            MANIFEST.replace(f"        commit: {OLD}\n", ""),
            MANIFEST + MANIFEST,
            "url: https://github.com/RamazanKara/nightjar\n",
        ):
            with self.subTest(manifest=manifest[:40]), self.assertRaises(ValueError):
                flathub.set_source(manifest, "v8.0.3", NEW)

    def test_an_annotated_tag_gives_its_commit(self):
        listed = f"{OLD}\trefs/tags/v8.0.3\n{NEW}\trefs/tags/v8.0.3^{{}}\n"
        self.assertEqual(flathub.tag_commit(listed, "v8.0.3"), NEW)
        self.assertEqual(flathub.tag_commit(f"{OLD}\trefs/tags/v8.0.3\n", "v8.0.3"), OLD)
        with self.assertRaises(ValueError):
            flathub.tag_commit("", "v8.0.3")

    def test_only_stable_tags(self):
        self.assertEqual(flathub.check_tag("v8.0.3"), "v8.0.3")
        for tag in ("8.0.3", "v8.0.3-rc.1", "main", "v8.0"):
            with self.subTest(tag=tag), self.assertRaises(ValueError):
                flathub.check_tag(tag)

    def test_changed_names_files_that_differ_or_are_gone(self):
        files = {(OLD, ".gitmodules"): b"1", (NEW, ".gitmodules"): b"2", (OLD, "scripts/build-pyrowave-sdk.sh"): b"1"}
        self.assertEqual(flathub.changed(OLD, NEW, lambda commit, path: files.get((commit, path))), [".gitmodules", "scripts/build-pyrowave-sdk.sh"])

    def test_of_the_release_workflow_only_the_host_revision_counts(self):
        def after(workflow: bytes) -> list[str]:
            files = {OLD: b"name: Release\n    env:\n      RUBYLIGHT_SHA: 1a\n", NEW: workflow}
            return flathub.changed(OLD, NEW, lambda commit, path: files[commit] if path == flathub.RELEASE else None)

        self.assertEqual(after(b"name: Publish\n    env:\n      RUBYLIGHT_SHA: 2b\n"), [flathub.RELEASE])
        self.assertEqual(after(b"name: Publish\n    env:\n      RUBYLIGHT_SHA: 1a\n"), [])


if __name__ == "__main__":
    unittest.main()
