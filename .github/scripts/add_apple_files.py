#!/usr/bin/env python3
"""Add the Mac, iPhone/iPad and Apple TV packages to a stable release that went out without them.

They come from a release.yml dry run of the tag's own commit. Nothing the release has is replaced
except its checksum list, which keeps every line and gets the new ones. Without --publish it only
checks and prints what it would do.
"""

import argparse
import hashlib
import json
from pathlib import Path
import re
import subprocess
import sys
import tempfile
import time

sys.path.insert(0, str(Path(__file__).resolve().parents[2] / "scripts"))
from gen_ios_source import build_source  # noqa: E402

SOURCE = "nightjar-source.json"


def gh(*args: str) -> str:
    return subprocess.run(["gh", *args], check=True, stdout=subprocess.PIPE, text=True).stdout


def fail(message: str):
    raise SystemExit(f"::error::{message}")


def sha256(path: Path) -> str:
    with path.open("rb") as file:
        return hashlib.file_digest(file, "sha256").hexdigest()


def release_assets(repo: str, tag: str) -> dict[str, str]:
    """The release's files and their SHA-256, as GitHub computed them."""
    release = json.loads(gh("release", "view", tag, "-R", repo, "--json", "isDraft,isPrerelease,assets"))
    if release["isDraft"] or release["isPrerelease"]:
        fail(f"{tag} is not a published stable release")
    assets = {}
    for asset in release["assets"]:
        if asset["state"] != "uploaded" or not re.fullmatch(r"sha256:[0-9a-f]{64}", asset["digest"] or ""):
            fail(f"{asset['name']} on {tag} is incomplete: delete it there, then run this again")
        assets[asset["name"]] = asset["digest"].removeprefix("sha256:")
    return assets


def check_run(repo: str, tag: str, run_id: str) -> dict:
    commit = json.loads(gh("api", f"repos/{repo}/commits/tags/{tag}"))["sha"]
    run = json.loads(gh("api", f"repos/{repo}/actions/runs/{run_id}"))
    expected = dict(path=".github/workflows/release.yml", event="workflow_dispatch", head_sha=commit,
                    status="completed", conclusion="success")
    for key, value in expected.items():
        if (run[key] or "").split("@")[0] != value:
            fail(f"run {run_id} has {key} {run[key]!r}, expected {value!r}")
    if run["head_branch"] not in (tag, "main"):
        fail(f"run {run_id} is from {run['head_branch']!r}, expected {tag} or main")
    return run


def fetch(repo: str, run_id: str, version: str, folder: Path) -> dict[str, Path]:
    """The Apple packages of the run, by file name. Only the one for Apple TV may be missing."""
    listed = json.loads(gh("api", f"repos/{repo}/actions/runs/{run_id}/artifacts?per_page=100"))
    if listed["total_count"] != len(listed["artifacts"]):
        fail(f"run {run_id} has more artifacts than one page lists")
    names = [a["name"] for a in listed["artifacts"] if not a["expired"]]
    files = {}
    for artifact, file, required in (
            ("desktop-macos-universal", f"nightjar-desktop-{version}-macos-universal.dmg", True),
            ("ios-release", f"nightjar-ios-{version}-arm64.ipa", True),
            ("tvos-release", f"nightjar-tvos-{version}-arm64.ipa", False)):
        count = names.count(artifact)
        if count == 0 and not required:
            print(f"::warning::run {run_id} has no {artifact}: a later run can still add it")
            continue
        if count != 1:
            fail(f"run {run_id} has {count} usable artifacts named {artifact}, expected 1")
        target = folder / artifact
        target.mkdir()
        gh("run", "download", run_id, "-R", repo, "-n", artifact, "-D", str(target))
        if [p.name for p in target.iterdir()] != [file]:
            fail(f"{artifact} holds {sorted(p.name for p in target.iterdir())}, expected only {file}")
        path = target / file
        if path.is_symlink() or not path.is_file() or path.stat().st_size == 0:
            fail(f"{file} is not a usable file")
        files[file] = path
    return files


def read_sums(repo: str, tag: str, name: str, assets: dict[str, str], folder: Path) -> str:
    if name not in assets:
        fail(f"{tag} has no {name}; if an earlier run stopped while replacing it, upload that run's checksums artifact")
    gh("release", "download", tag, "-R", repo, "-p", name, "-D", str(folder))
    path = folder / name
    if sha256(path) != assets[name]:
        fail(f"{name} does not match the release's digest")
    return path.read_text(encoding="utf-8")


def parse_sums(text: str) -> dict[str, str]:
    sums = {}
    for line in text.splitlines():
        match = re.fullmatch(r"([0-9a-f]{64})  ([^/\\\s]+)", line)
        if not match or match[2] in sums:
            fail(f"unexpected line in the checksum list: {line!r}")
        sums[match[2]] = match[1]
    if not sums or not text.endswith("\n"):
        fail("the checksum list is empty or cut off")
    return sums


def plan(files: dict[str, Path], assets: dict[str, str], sums: dict[str, str]) -> tuple[list[str], list[str]]:
    """The files to upload, and those the checksum list lacks."""
    upload, unlisted = [], []
    for name, path in files.items():
        if name in assets and name in sums:
            if assets[name] != sums[name]:
                fail(f"{name} on the release does not match the checksum list")
            print(f"{name} is already there and stays as it is")
        elif name in sums:
            fail(f"the checksum list has {name}, but the release does not")
        elif name in assets:
            # Uploaded by a run that stopped before the checksum list.
            if assets[name] != sha256(path):
                fail(f"{name} on the release is from another build and has no checksum: delete it there, then run this again")
            unlisted.append(name)
        else:
            upload.append(name)
            unlisted.append(name)
    return upload, unlisted


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--repo", required=True)
    parser.add_argument("--tag", required=True)
    parser.add_argument("--run-id", required=True)
    parser.add_argument("--sums-out", type=Path, required=True, help="where to keep the new checksum list")
    parser.add_argument("--publish", action="store_true")
    args = parser.parse_args()
    repo, tag, run_id = args.repo, args.tag, args.run_id
    if not re.fullmatch(r"v[0-9]+\.[0-9]+\.[0-9]+", tag) or not re.fullmatch(r"[0-9]+", run_id):
        fail("expected a stable tag such as v1.2.3 and the number of a run")
    version = tag[1:]
    sums_name = f"SHA256SUMS-{version}.txt"

    run = check_run(repo, tag, run_id)
    assets = release_assets(repo, tag)
    with tempfile.TemporaryDirectory() as tmp:
        folder = Path(tmp)
        old_sums = read_sums(repo, tag, sums_name, assets, folder)
        sums = parse_sums(old_sums)
        files = fetch(repo, run_id, version, folder)

        ipa = files[f"nightjar-ios-{version}-arm64.ipa"]
        # The update source names the IPA's size, so it must describe the IPA that players get.
        if assets.get(ipa.name, sha256(ipa)) == sha256(ipa):
            source = folder / SOURCE
            # The run's date, not today's: a second attempt then builds the same file.
            content = build_source(ipa, version, repo, run["created_at"][:10])
            source.write_text(json.dumps(content, indent=2) + "\n", encoding="utf-8")
            files[SOURCE] = source
        elif SOURCE not in assets or SOURCE not in sums:
            fail(f"{ipa.name} on the release is from another build, so {SOURCE} can't be made from this run")

        upload, unlisted = plan(files, assets, sums)
        if not unlisted:
            print(f"::notice::{tag} already has every Apple file of run {run_id}")
            return
        new_sums = old_sums + "".join(f"{sha256(files[name])}  {name}\n" for name in unlisted)
        args.sums_out.parent.mkdir(parents=True, exist_ok=True)
        args.sums_out.write_text(new_sums, encoding="utf-8")
        for name in unlisted:
            print(f"{'add' if name in upload else 'list'} {name} ({files[name].stat().st_size} bytes) sha256={sha256(files[name])}")
        if not args.publish:
            print(f"::notice::check only: {tag} would get {', '.join(unlisted)}; nothing was published")
            return

        for name in upload:
            gh("release", "upload", tag, str(files[name]), "-R", repo)
        now = release_assets(repo, tag)
        for name in unlisted:
            if now.get(name) != sha256(files[name]):
                fail(f"{name} did not arrive intact")
        if now.get(sums_name) != assets[sums_name]:
            fail(f"{sums_name} changed meanwhile: run this again")
        # The list goes last, so it never names a file that is not there yet.
        listed = folder / "new" / sums_name
        listed.parent.mkdir()
        listed.write_text(new_sums, encoding="utf-8")
        for attempt in range(5):
            try:
                gh("release", "upload", tag, str(listed), "-R", repo, "--clobber")
                break
            except subprocess.CalledProcessError:
                if attempt == 4:
                    fail(f"{sums_name} was not replaced: upload this run's checksums artifact as {sums_name} at once")
                time.sleep(3)
        if release_assets(repo, tag).get(sums_name) != sha256(listed):
            fail(f"{sums_name} did not arrive intact")
        print(f"::notice::{tag} now has {', '.join(unlisted)}. Homebrew follows with release.yml on main, "
              "refresh_repositories on and dry_run off.")


if __name__ == "__main__":
    main()
