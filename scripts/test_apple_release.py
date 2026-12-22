#!/usr/bin/env python3
"""Tests for the Apple packages that follow a release."""

import contextlib
import io
import json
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
    return dict(head_sha=sha, status=status, conclusion=conclusion, html_url="https://example.org")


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
        with contextlib.redirect_stdout(io.StringIO()):
            return apple.verdict(iter(runs), lambda sha: sha in contained)

    def test_the_newest_run_the_release_contains_decides(self):
        self.assertEqual(self.verdict(run("b"), run("a", "failure")), "passed")
        self.assertEqual(self.verdict(run("b", "failure"), run("a")), "failed")
        self.assertEqual(self.verdict(run("b", None, "in_progress"), run("a")), "waiting")
        self.assertEqual(self.verdict(), "waiting")
        # Newer commits, which the release doesn't have, change nothing.
        self.assertEqual(self.verdict(run("x", "failure"), run("b")), "passed")

    def test_newer_code_never_answers_for_a_cancelled_run(self):
        self.assertEqual(self.verdict(run("x"), run("b", "cancelled"), run("a")), "failed")
        self.assertEqual(self.verdict(run("b"), run("b", "cancelled")), "passed")


class PlanTest(unittest.TestCase):
    def plan(self, *assets, tag="v8.0.3", results=("passed", "passed"), wait=False, draft=False, body=""):
        found = dict(tagName=tag, isDraft=draft, body=body, assets=[dict(name=name) for name in assets])
        with tempfile.TemporaryDirectory() as folder, \
             mock.patch.object(apple, "release", return_value=found), \
             mock.patch.object(apple, "tests", return_value=dict(zip(apple.WORKFLOWS, results))) as tests, \
             mock.patch.dict(os.environ, GITHUB_OUTPUT=f"{folder}/out"), contextlib.redirect_stdout(io.StringIO()):
            apple.plan(types.SimpleNamespace(tag="", wait_for_tests=wait))
            self.tested = tests.call_args
            return dict(line.split("=", 1) for line in Path(folder, "out").read_text().splitlines())

    def test_only_what_the_release_lacks_is_built(self):
        self.assertEqual(self.plan(DMG), dict(tag="v8.0.3", version="8.0.3", mac="false", ios="true", tvos="true",
                                             repair="false", cask="true"))
        self.assertEqual(self.tested.args, ("v8.0.3", False))
        full = self.plan(DMG, IPA, TV)
        self.assertEqual((full["mac"], full["cask"], self.tested), ("false", "true", None))

    def test_a_publish_that_broke_off_is_repeated(self):
        done = apple.with_text("Notes", VERSION, ["mac", "ios"]).replace("\n", "\r\n")
        self.assertEqual(self.plan(DMG, IPA, body=done)["repair"], "false")
        self.assertEqual(self.plan(DMG, IPA, TV, body=done)["repair"], "true")
        self.assertEqual(self.plan(body=apple.with_text("Notes", VERSION, []))["repair"], "false")
        # A release from before this workflow keeps its text.
        self.assertEqual(self.plan(DMG, IPA, TV, body="Notes")["repair"], "false")

    def test_candidates_and_drafts_never_reach_homebrew(self):
        self.assertEqual(self.plan(tag="v8.0.3-rc.4")["cask"], "false")
        self.assertEqual(self.tested.args, ("v8.0.3-rc.4", True))
        self.assertEqual(self.plan(draft=True)["cask"], "false")

    def test_nothing_is_built_before_the_mac_tests_passed(self):
        with self.assertRaisesRegex(SystemExit, "iPhone, iPad and Apple TV did not pass"):
            self.plan(results=("waiting", "failed"), wait=True)
        with self.assertRaisesRegex(SystemExit, "have not finished"):
            self.plan(results=("passed", "waiting"))
        self.assertEqual(self.plan(results=("passed", "waiting"), wait=True)["ios"], "false")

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
        # Everything but the packages again, after a publish that broke off.
        calls, sums, body = self.publish([IPA, apple.IOS_SOURCE], [(DMG, "sha256:" + "a" * 64), (IPA, "sha256:" + "b" * 64)])
        self.assertEqual([call[3] for call in calls], ["--clobber", "--notes-file"])
        self.assertIn(f"{'b' * 64}  {IPA}\n", sums)
        self.assertIn("**Apple TV:**", body)
        with self.assertRaisesRegex(SystemExit, "no Apple package to publish"):
            self.publish([])
        with self.assertRaisesRegex(SystemExit, "no SHA-256"):
            self.publish([IPA], [(DMG, None)])

    def test_a_candidate_leaves_the_altstore_source_alone(self):
        calls, _, _ = self.publish([IPA, apple.IOS_SOURCE], prerelease=True)
        self.assertEqual(calls[1], ["release", "upload", "v8.0.3", "--clobber", SUMS])


class TestedCommitTest(unittest.TestCase):
    """main: 1 (older code), 2 (the release), 3 (only docs outside client/), 4 (newer code)."""

    TREES = {"1": "old", "2": "T", "3": "T", "4": "new"}

    def check(self, tag="v8.0.3", rc=False, tree="T", runs=()):
        self.asked = []

        def gh(*args):
            path = args[1]
            self.asked.append(path)
            if path == "graphql":
                values = dict(arg.split("=", 1) for arg in args[3::2])
                if "sha" in values:
                    return json.dumps(dict(data=dict(repository=dict(object=dict(file=dict(oid=self.TREES[values["sha"]]))))))
                nodes = [dict(oid=sha, file=dict(oid=self.TREES[sha])) for sha in ("42" if "after" not in values else "1")]
                history = dict(nodes=nodes, pageInfo=dict(hasNextPage="after" not in values, endCursor="next"))
                return json.dumps(dict(data=dict(repository=dict(ref=dict(target=dict(history=history))))))
            if "/compare/" in path:
                base, _, head = path.rsplit("/", 1)[1].partition("...")
                return json.dumps(dict(status="identical" if base == head else "ahead" if base < head else "behind"))
            if "/runs?" in path:
                page = int(path.rsplit("=", 1)[1])
                return json.dumps(dict(workflow_runs=list(runs)[(page - 1) * 100:page * 100]))
            commit = "RC" if rc and "commits/v" in path else tree
            return json.dumps(dict(commit=dict(tree=dict(sha=commit)), parents=[dict(sha="parent")]))

        with mock.patch.object(apple, "gh", side_effect=gh), contextlib.redirect_stdout(io.StringIO()), \
             mock.patch.dict(os.environ, GITHUB_REPOSITORY="RamazanKara/nightjar"):
            results = set(apple.tests(tag, rc).values())
        self.assertEqual(len(results), 1)
        return results.pop()

    def test_the_run_on_the_released_code_decides(self):
        self.assertEqual(self.check(runs=[run("4", "failure"), run("2"), run("1", "failure")]), "passed")
        self.assertEqual(self.check(runs=[run("4"), run("2", "cancelled"), run("1")]), "failed")
        # No run of its own: the push had no Mac files.
        self.assertEqual(self.check(runs=[run("4"), run("1")]), "passed")

    def test_a_push_that_ends_with_a_commit_outside_the_client_counts(self):
        self.assertEqual(self.check(runs=[run("3", "failure"), run("1")]), "failed")
        self.assertEqual(self.check(runs=[run("3", None, "in_progress"), run("1")]), "waiting")

    def test_a_release_that_waited_behind_many_commits_and_runs_is_found(self):
        self.assertEqual(self.check(tree="old", runs=[run("4", "failure")] * 230 + [run("1")]), "passed")

    def test_a_candidate_is_judged_by_the_commit_below_its_own(self):
        self.assertEqual(self.check("v8.0.3-rc.4", True, runs=[run("2")]), "passed")
        self.assertIn("repos/RamazanKara/nightjar/commits/parent", self.asked)
        with self.assertRaisesRegex(SystemExit, "no commit on"):
            self.check(tree="other")


if __name__ == "__main__":
    unittest.main()
