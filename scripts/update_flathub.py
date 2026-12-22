#!/usr/bin/env python3
"""Moves a checkout of Nightjar's Flathub repository to a new release.

Usage: update_flathub.py <tag> <checkout> --cargo-generator <flatpak-cargo-generator.py>

Sets `tag` and `commit` of the nightjar git source in io.github.ramazankara.nightjar.yml and
writes cargo-sources.json from that commit's Cargo.lock with Flathub's own generator. Nothing
else in the manifest changes: it lists the files behind the other modules that differ between the
two releases, for the maintainer to compare by hand. It never commits, pushes or opens anything.
The generator needs aiohttp and tomlkit; run this script with a Python that has them.
"""

from __future__ import annotations

import argparse
import re
import subprocess
import sys
import tempfile
import urllib.error
import urllib.request
from pathlib import Path
from typing import Callable

MANIFEST = "io.github.ramazankara.nightjar.yml"
REPO = "https://github.com/RamazanKara/nightjar"
RAW = "https://raw.githubusercontent.com/RamazanKara/nightjar"
LOCK = "protocol/Cargo.lock"
RELEASE = ".github/workflows/release.yml"
# What the manifest's other modules, build commands and permissions follow.
WATCHED = (
    RELEASE,
    ".gitmodules",
    "protocol/desktop-media/build.rs",
    "protocol/desktop-media/ffmpeg-decode-only.sh",
    "protocol/desktop-media/ffmpeg-deps-linux.sh",
    "protocol/desktop-media/pyrowave-sdk.pin",
    "protocol/desktop/package-linux.sh",
    "protocol/desktop/packaging/linux/flatpak/io.github.ramazankara.nightjar.yml.in",
    "scripts/build-pyrowave-sdk.sh",
)


def check_tag(tag: str) -> str:
    """Flathub's stable repository takes stable releases only."""
    if not re.fullmatch(r"v\d+\.\d+\.\d+", tag):
        raise ValueError(f"{tag!r} is not a stable release tag such as v8.0.3")
    return tag


def tag_commit(ls_remote: str, tag: str) -> str:
    """The commit of `tag` in `git ls-remote` output; an annotated tag's own object is not it."""
    refs = {ref: sha for sha, ref in (line.split("\t") for line in ls_remote.splitlines())}
    commit = refs.get(f"refs/tags/{tag}^{{}}") or refs.get(f"refs/tags/{tag}")
    if not commit or not re.fullmatch(r"[0-9a-f]{40}", commit):
        raise ValueError(f"{REPO} has no tag {tag}")
    return commit


def set_source(manifest: str, tag: str, commit: str) -> tuple[str, str]:
    """The manifest with the nightjar source at `tag` and `commit`, and the commit it had."""
    lines = manifest.splitlines(keepends=True)
    url = re.compile(rf"^(\s*)(- )?url:\s*['\"]?{re.escape(REPO)}(\.git)?['\"]?\s*$", re.IGNORECASE)
    found = [(i, m) for i, line in enumerate(lines) if (m := url.match(line))]
    if len(found) != 1:
        raise ValueError(f"expected one git source with url {REPO}, found {len(found)}")
    at, match = found[0]
    # The column of the source's keys; its first key follows the list item's "- ".
    column = len(match[1]) + len(match[2] or "")
    first = " " * (column - 2) + "- "

    def inside(line: str) -> bool:
        return not line.strip() or line.startswith(" " * column)

    start = at
    while not lines[start].startswith(first):
        start -= 1
        if start < 0 or not (inside(lines[start]) or lines[start].startswith(first)):
            raise ValueError("the nightjar source is not a list item")
    end = at + 1
    while end < len(lines) and inside(lines[end]):
        end += 1

    old = {}
    for key, value in (("tag", tag), ("commit", commit)):
        entry = re.compile(rf"^((?: {{{column}}}|{re.escape(first)}){key}:\s*)(\S+)[ \t]*(\r?\n?)$")
        hits = [(i, m) for i in range(start, end) if (m := entry.match(lines[i]))]
        if len(hits) != 1:
            raise ValueError(f"the nightjar source needs one `{key}`, found {len(hits)}")
        i, m = hits[0]
        old[key] = m[2].strip("'\"")
        lines[i] = m[1] + value + m[3]
    return "".join(lines), old["commit"]


def fetch(commit: str, path: str) -> bytes | None:
    """`path` at `commit` of the public repository, None where that commit does not have it."""
    try:
        with urllib.request.urlopen(f"{RAW}/{commit}/{path}", timeout=60) as answer:
            return answer.read()
    except urllib.error.HTTPError as error:
        if error.code == 404:
            return None
        raise


def relevant(path: str, text: bytes | None) -> object:
    """Of the release workflow only the host revisions, which PyroWave patch 0002 comes from."""
    if path == RELEASE and text is not None:
        return re.findall(rb"(?m)^\s*RUBYLIGHT_SHA:\s*(\S+)", text)
    return text


def changed(old: str, new: str, get: Callable[[str, str], bytes | None] = fetch) -> list[str]:
    return [path for path in WATCHED if relevant(path, get(old, path)) != relevant(path, get(new, path))]


def main() -> int:
    parser = argparse.ArgumentParser(description=(__doc__ or "").splitlines()[0])
    parser.add_argument("tag")
    parser.add_argument("checkout", type=Path)
    parser.add_argument("--cargo-generator", type=Path, required=True, help="flatpak-cargo-generator.py from flatpak/flatpak-builder-tools")
    args = parser.parse_args()
    try:
        tag = check_tag(args.tag)
        manifest = args.checkout / MANIFEST
        listed = subprocess.run(["git", "ls-remote", REPO, f"refs/tags/{tag}", f"refs/tags/{tag}^{{}}"], check=True, capture_output=True, text=True).stdout
        commit = tag_commit(listed, tag)
        text, old = set_source(manifest.read_text(encoding="utf-8"), tag, commit)
        lock = fetch(commit, LOCK)
        if lock is None:
            raise ValueError(f"{tag} has no {LOCK}")
        with tempfile.TemporaryDirectory() as folder:
            source, sources = Path(folder, "Cargo.lock"), Path(folder, "cargo-sources.json")
            source.write_bytes(lock)
            subprocess.run([sys.executable, args.cargo_generator, source, "-o", sources], check=True)
            crates = sources.read_bytes()
        review = changed(old, commit)
    except (OSError, ValueError, subprocess.CalledProcessError) as error:
        print(f"error: {error}", file=sys.stderr)
        return 1
    # Only now, so that a failure above leaves the checkout as it was.
    (args.checkout / "cargo-sources.json").write_bytes(crates)
    manifest.write_text(text, encoding="utf-8", newline="")
    print(f"{MANIFEST}: {tag} ({commit}), before {old}")
    for path in review:
        print(f"changed since then, compare the manifest by hand: {REPO}/compare/{old}...{commit} {path}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
