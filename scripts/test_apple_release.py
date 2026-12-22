#!/usr/bin/env python3
"""Tests for the Apple packages that follow a release."""

import contextlib
import io
import os
from pathlib import Path
import tempfile
import types
import unittest
from unittest import mock

import apple_release as apple

VERSION = "8.0.3"
DMG, IPA, TV = (name for name, _ in apple.packages(VERSION).values())
SUMS = "SHA256SUMS-8.0.3-apple.txt"


def run(sha, conclusion="success", status="completed"):
    return dict(head_sha=sha, status=status, conclusion=conclusion)


class TextTest(unittest.TestCase):
    def test_a_new_release_says_that_the_apple_packages_follow(self):
        body = apple.with_text("Notes\n\n---\nHashes.\n", VERSION, [])
        self.assertTrue(body.startswith("Notes\n\n---\nHashes.\n\n<!-- apple -->\n**Mac, iPhone/iPad and Apple TV:**"))
        self.assertNotIn(SUMS, body)

    def test_each_package_replaces_only_its_own_part(self):
        body = apple.with_text("Notes", VERSION, []) + "Added by hand.\n"
        body = apple.with_text(body, VERSION, ["ios"])
        self.assertIn("iOS/iPadOS .ipa: ad-hoc signature, not notarized. SHA-256 hashes are in " + SUMS, body)
        self.assertIn("**Mac and Apple TV:**", body)
        body = apple.with_text(body, VERSION, ["mac", "ios", "tvos"])
        self.assertNotIn("follows", body)
        self.assertEqual((body.count(apple.BEGIN), body.count(apple.END)), (1, 1))
        self.assertTrue(body.startswith("Notes\n"))
        self.assertTrue(body.endswith("Added by hand.\n"))


class VerdictTest(unittest.TestCase):
    def verdict(self, *runs, contained="abc"):
        return apple.verdict(list(runs), lambda sha: sha in contained)

    def test_the_newest_run_the_release_contains_decides(self):
        self.assertEqual(self.verdict(run("b"), run("a", "failure")), "passed")
        self.assertEqual(self.verdict(run("b", "failure"), run("a")), "failed")
        self.assertEqual(self.verdict(run("b", None, "in_progress"), run("a")), "waiting")
        self.assertEqual(self.verdict(), "waiting")
        # Newer commits, which the release doesn't have, change nothing.
        self.assertEqual(self.verdict(run("x", "failure"), run("b")), "passed")

    def test_a_cancelled_run_is_answered_by_the_next_finished_one(self):
        self.assertEqual(self.verdict(run("y"), run("x", "cancelled"), run("b", "cancelled")), "passed")
        self.assertEqual(self.verdict(run("x", "failure"), run("b", "cancelled")), "failed")
        self.assertEqual(self.verdict(run("x", None, "queued"), run("b", "cancelled")), "waiting")
        self.assertEqual(self.verdict(run("b", "cancelled"), run("a")), "waiting")


class PlanTest(unittest.TestCase):
    def plan(self, *assets, tag="v8.0.3", results=("passed", "passed"), wait=False, draft=False):
        found = dict(tagName=tag, isDraft=draft, assets=[dict(name=name) for name in assets])
        with tempfile.TemporaryDirectory() as folder, \
             mock.patch.object(apple, "release", return_value=found), \
             mock.patch.object(apple, "tests", return_value=dict(zip(apple.WORKFLOWS, results))) as tests, \
             mock.patch.dict(os.environ, GITHUB_OUTPUT=f"{folder}/out"), contextlib.redirect_stdout(io.StringIO()):
            apple.plan(types.SimpleNamespace(tag="", wait_for_tests=wait))
            self.tested = tests.call_args
            return dict(line.split("=", 1) for line in Path(folder, "out").read_text().splitlines())

    def test_only_what_the_release_lacks_is_built(self):
        self.assertEqual(self.plan(DMG), dict(tag="v8.0.3", version="8.0.3", mac="false", ios="true", tvos="true",
                                             any="true", cask="true"))
        self.assertEqual(self.tested.args, ("v8.0.3", False))
        full = self.plan(DMG, IPA, TV)
        self.assertEqual((full["any"], full["cask"], self.tested), ("false", "true", None))

    def test_candidates_and_drafts_never_reach_homebrew(self):
        self.assertEqual(self.plan(tag="v8.0.3-rc.4")["cask"], "false")
        self.assertEqual(self.tested.args, ("v8.0.3-rc.4", True))
        self.assertEqual(self.plan(draft=True)["cask"], "false")

    def test_nothing_is_built_before_the_mac_tests_passed(self):
        with self.assertRaisesRegex(SystemExit, "iPhone, iPad and Apple TV failed"):
            self.plan(results=("waiting", "failed"), wait=True)
        with self.assertRaisesRegex(SystemExit, "have not finished"):
            self.plan(results=("passed", "waiting"))
        self.assertEqual(self.plan(results=("passed", "waiting"), wait=True)["any"], "false")

    def test_a_foreign_tag_is_refused(self):
        with self.assertRaisesRegex(SystemExit, "no release tag"):
            self.plan(tag="nightly")


class PublishTest(unittest.TestCase):
    def publish(self, built, assets=(), prerelease=False):
        """The gh commands, the checksum file and the release text that publishing `built` leaves."""
        with tempfile.TemporaryDirectory() as folder, contextlib.redirect_stdout(io.StringIO()):
            folder = Path(folder)
            for name in built:
                (folder / name).write_text(name)
            found = dict(isPrerelease=prerelease, body=apple.with_text("Notes", VERSION, []),
                         assets=[dict(name=name, digest=digest) for name, digest in assets])
            with mock.patch.object(apple, "release", return_value=found), mock.patch.object(apple, "gh") as gh:
                apple.publish(types.SimpleNamespace(tag="v8.0.3", dir=folder))
            calls = [[arg.removeprefix(f"{folder}/") for arg in call.args] for call in gh.call_args_list]
            return calls, (folder / SUMS).read_text(), (folder / "body.md").read_text()

    def test_what_was_built_is_published_with_its_checksums(self):
        calls, sums, body = self.publish([IPA, apple.IOS_SOURCE])
        self.assertEqual(calls, [
            ["release", "upload", "v8.0.3", IPA],
            ["release", "upload", "v8.0.3", "--clobber", SUMS, apple.IOS_SOURCE],
            ["release", "edit", "v8.0.3", "--notes-file", "body.md"],
        ])
        self.assertRegex(sums, rf"^[0-9a-f]{{64}}  {IPA}\n$")
        self.assertIn("**Mac and Apple TV:**", body)

    def test_a_published_package_is_never_replaced(self):
        calls, sums, body = self.publish([DMG, IPA], [(DMG, "sha256:" + "a" * 64)])
        self.assertEqual(calls[0], ["release", "upload", "v8.0.3", IPA])
        self.assertNotIn("--clobber", calls[0])
        self.assertIn(f"{'a' * 64}  {DMG}\n", sums)
        self.assertIn("**Apple TV:**", body)
        with self.assertRaisesRegex(SystemExit, "no new Apple package"):
            self.publish([DMG], [(DMG, "sha256:" + "a" * 64)])
        with self.assertRaisesRegex(SystemExit, "no SHA-256"):
            self.publish([IPA], [(DMG, None)])

    def test_a_candidate_leaves_the_altstore_source_alone(self):
        calls, _, _ = self.publish([IPA, apple.IOS_SOURCE], prerelease=True)
        self.assertEqual(calls[1], ["release", "upload", "v8.0.3", "--clobber", SUMS])


class TestedCommitTest(unittest.TestCase):
    def check(self, tag, rc, origin_tree="T", runs=()):
        self.asked = []

        def api(path):
            self.asked.append(path)
            for part, reply in {
                "nightjar/commits/v": dict(commit=dict(tree=dict(sha="RC" if rc else "T")), parents=[dict(sha="parent")]),
                "nightjar/commits/parent": dict(commit=dict(tree=dict(sha="T")), parents=[]),
                "Rubylight/commits?": [dict(sha=sha * 40, commit=dict(tree=dict(sha=f"root-{sha}"))) for sha in "21"],
                "git/trees/root-2": dict(tree=[dict(path="client", sha="newer")]),
                "git/trees/root-1": dict(tree=[dict(path="rust", sha="T"), dict(path="client", sha=origin_tree)]),
                "/compare/": dict(status="identical"),
                "/runs?": dict(workflow_runs=list(runs)),
            }.items():
                if part in path:
                    return reply
            raise AssertionError(path)

        with mock.patch.object(apple, "api", side_effect=api), contextlib.redirect_stdout(io.StringIO()), \
             mock.patch.dict(os.environ, GITHUB_REPOSITORY="RamazanKara/nightjar"):
            return apple.tests(tag, rc)

    def test_a_tag_is_matched_by_its_files(self):
        self.assertEqual(self.check("v8.0.3", False, runs=[run("a")]), dict.fromkeys(apple.WORKFLOWS, "passed"))
        self.assertIn(f"repos/RamazanKara/Rubylight/compare/a...{'1' * 40}", self.asked)
        # A candidate's own commit only sets the version: its parent was mirrored.
        self.check("v8.0.3-rc.4", True, runs=[run("a")])
        self.assertIn("repos/RamazanKara/nightjar/commits/parent", self.asked)
        with self.assertRaisesRegex(SystemExit, "no commit on"):
            self.check("v8.0.3", False, origin_tree="other")


if __name__ == "__main__":
    unittest.main()
