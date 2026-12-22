#!/usr/bin/env python3
"""The Mac, iPhone and Apple TV packages follow a release: what release-apple.yml decides and writes.

    plan --tag vX.Y.Z [--wait-for-tests]   what the release still lacks, and whether its Mac tests passed
    publish --tag vX.Y.Z --dir <folder>    uploads the built packages, their checksums and the release text
    body --version X.Y.Z --body <file>     adds "they follow" to a new release's text (release.yml)

`plan` without a tag takes the latest release. The tests ran in the Rubylight repository, where Nightjar is
developed: a tag's commit has the same files there as the commit it was mirrored from. A package that a
published release already has is never replaced.
"""
import argparse
import hashlib
import json
import os
import re
import subprocess
import sys
from pathlib import Path

SOURCE = "RamazanKara/Rubylight"
WORKFLOWS = {"nightjar-macos.yml": "Mac", "nightjar-ios.yml": "iPhone, iPad and Apple TV"}
TAG = re.compile(r"v([0-9]+\.[0-9]+\.[0-9]+)(-rc\.[0-9]+)?")
BEGIN, END = "<!-- apple -->", "<!-- /apple -->"
# Published with every stable release, so that AltStore's address keeps answering; only this one is replaced.
IOS_SOURCE = "nightjar-source.json"


def packages(version):
    """File name and what the release text calls it, by the job that builds it."""
    return {
        "mac": (f"nightjar-desktop-{version}-macos-universal.dmg", "macOS universal .dmg"),
        "ios": (f"nightjar-ios-{version}-arm64.ipa", "iOS/iPadOS .ipa"),
        "tvos": (f"nightjar-tvos-{version}-arm64.ipa", "Apple TV .ipa"),
    }


def sums_name(version):
    return f"SHA256SUMS-{version}-apple.txt"


def gh(*args):
    return subprocess.run(["gh", *args], check=True, capture_output=True, text=True, encoding="utf-8").stdout


def api(path):
    return json.loads(gh("api", path))


def text(version, present):
    """The release text's paragraph about the Apple packages, given the jobs whose package is there."""
    names = [label for job, (_, label) in packages(version).items() if job in present]
    parts = []
    if names:
        parts.append(f"{', '.join(names)}: ad-hoc signature, not notarized. "
                     f"SHA-256 hashes are in {sums_name(version)}.")
    waiting = [label for job, label in (("mac", "Mac"), ("ios", "iPhone/iPad"), ("tvos", "Apple TV"))
               if job not in present]
    if waiting:
        listed = waiting[0] if len(waiting) == 1 else f"{', '.join(waiting[:-1])} and {waiting[-1]}"
        parts.append(f"**{listed}:** the {version} download follows here as soon as it is built and tested. "
                     "Until then, the previous release has it.")
    return f"{BEGIN}\n" + "\n\n".join(parts) + f"\n{END}"


def with_text(body, version, present):
    """`body` with its Apple paragraph replaced, or added at the end when it has none."""
    block = text(version, present)
    start, end = body.find(BEGIN), body.find(END)
    if 0 <= start < end:
        return body[:start] + block + body[end + len(END):]
    return f"{body.rstrip()}\n\n{block}\n"


def source_commit(tree, commits, client_tree):
    """The Rubylight commit whose client/ folder is `tree`, or None."""
    return next((c["sha"] for c in commits if client_tree(c["commit"]["tree"]["sha"]) == tree), None)


def verdict(runs, contains):
    """passed, waiting or failed, from a workflow's push runs on main, newest first.

    The run that counts is the newest one whose commit the released commit contains: GitHub starts none for
    a push without Mac files. A newer push cancels a running one, whose next finished run tests both.
    """
    index = next((i for i, run in enumerate(runs) if contains(run["head_sha"])), None)
    if index is None:
        return "waiting"
    for run in reversed(runs[:index + 1]):
        if run["status"] != "completed":
            return "waiting"
        if run["conclusion"] != "cancelled":
            return "passed" if run["conclusion"] == "success" else "failed"
    return "waiting"


def tests(tag, rc):
    commit = api(f"repos/{os.environ['GITHUB_REPOSITORY']}/commits/{tag}")
    if rc:  # Its tag is one commit on top of main that only sets the version.
        commit = api(f"repos/{os.environ['GITHUB_REPOSITORY']}/commits/{commit['parents'][0]['sha']}")

    def client_tree(root):
        tree = api(f"repos/{SOURCE}/git/trees/{root}")["tree"]
        return next((entry["sha"] for entry in tree if entry["path"] == "client"), None)

    commits = api(f"repos/{SOURCE}/commits?sha=main&path=client&per_page=100")
    origin = source_commit(commit["commit"]["tree"]["sha"], commits, client_tree)
    if not origin:
        raise SystemExit(f"::error::no commit on {SOURCE}'s main has the files of {tag}")

    def contains(sha):
        return api(f"repos/{SOURCE}/compare/{sha}...{origin}")["status"] in ("ahead", "identical")

    results = {}
    for workflow in WORKFLOWS:
        found = api(f"repos/{SOURCE}/actions/workflows/{workflow}/runs?branch=main&event=push&per_page=60")
        results[workflow] = verdict(found["workflow_runs"], contains)
        print(f"{workflow} on {origin[:10]}: {results[workflow]}")
    return results


def release(tag):
    fields = "tagName,isDraft,isPrerelease,body,assets"
    return json.loads(gh("release", "view", *([tag] if tag else []), "--json", fields))


def output(**values):
    with open(os.environ["GITHUB_OUTPUT"], "a", encoding="utf-8") as file:
        for name, value in values.items():
            file.write(f"{name}={str(value).lower() if isinstance(value, bool) else value}\n")


def plan(args):
    found = release(args.tag)
    tag = found["tagName"]
    match = TAG.fullmatch(tag)
    if not match:
        raise SystemExit(f"::error::{tag} is no release tag")
    version = tag[1:]
    have = {asset["name"] for asset in found["assets"]}
    missing = {job: name not in have for job, (name, _) in packages(version).items()}
    if any(missing.values()):
        results = tests(tag, bool(match[2]))
        failed = [WORKFLOWS[name] for name, result in results.items() if result == "failed"]
        if failed:
            raise SystemExit(f"::error::the tests for {' and '.join(failed)} failed on {tag}'s code: fix them on "
                             "main and release the fix. Nothing was built.")
        if "waiting" in results.values():
            if not args.wait_for_tests:
                raise SystemExit(f"::error::the Mac tests of {tag}'s code have not finished in {SOURCE}")
            # The mirror starts this workflow again when they pass.
            print(f"::notice::the Mac tests of {tag}'s code have not finished; they start the builds when they pass")
            missing = dict.fromkeys(missing, False)
    else:
        print(f"::notice::{tag} already has every Apple package")
    output(tag=tag, version=version, **missing, any=any(missing.values()),
           cask=not match[2] and not found["isDraft"])


def digest(path):
    with open(path, "rb") as file:
        return hashlib.file_digest(file, "sha256").hexdigest()


def publish(args):
    version = args.tag[1:]
    found = release(args.tag)
    have = {asset["name"]: (asset.get("digest") or "").removeprefix("sha256:") for asset in found["assets"]}
    upload, sums, present = [], {}, []
    for job, (name, _) in packages(version).items():
        path = args.dir / name
        if name in have:
            # A rerun of a failed job runs this one again with the files the first attempt published.
            if path.is_file() and digest(path) != have[name]:
                print(f"::warning::{args.tag} keeps the {name} it has")
            sums[name] = have[name]
        elif path.is_file():
            upload.append(path)
            sums[name] = digest(path)
        else:
            continue
        present.append(job)
    if not upload:
        raise SystemExit("::error::no new Apple package to publish")
    if any(not re.fullmatch(r"[0-9a-f]{64}", value) for value in sums.values()):
        raise SystemExit("::error::GitHub gave no SHA-256 for a package that is already published")
    listing = args.dir / sums_name(version)
    listing.write_text("".join(f"{value}  {name}\n" for name, value in sums.items()), encoding="utf-8")
    gh("release", "upload", args.tag, *map(str, upload))
    replaced = [listing]
    source = args.dir / IOS_SOURCE
    if source.is_file() and not found["isPrerelease"]:
        replaced.append(source)
    gh("release", "upload", args.tag, "--clobber", *map(str, replaced))
    # Read again: the text may have been edited while the packages were built.
    body = args.dir / "body.md"
    body.write_text(with_text(release(args.tag)["body"], version, present), encoding="utf-8")
    gh("release", "edit", args.tag, "--notes-file", str(body))
    print(f"::notice::{args.tag} now has {', '.join(sums)}")


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    commands = parser.add_subparsers(dest="command", required=True)
    command = commands.add_parser("plan")
    command.add_argument("--tag", default="")
    command.add_argument("--wait-for-tests", action="store_true")
    command = commands.add_parser("publish")
    command.add_argument("--tag", required=True)
    command.add_argument("--dir", type=Path, required=True)
    command = commands.add_parser("body")
    command.add_argument("--version", required=True)
    command.add_argument("--body", type=Path, required=True)
    args = parser.parse_args()
    if args.command == "plan":
        plan(args)
    elif args.command == "publish":
        publish(args)
    else:
        args.body.write_text(with_text(args.body.read_text(encoding="utf-8"), args.version, []), encoding="utf-8")


if __name__ == "__main__":
    try:
        main()
    except subprocess.CalledProcessError as error:
        sys.exit(f"::error::{' '.join(error.cmd[:4])} failed: {error.stderr.strip()}")
