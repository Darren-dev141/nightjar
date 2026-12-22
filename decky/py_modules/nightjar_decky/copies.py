"""The Nightjar on this device: finding it, installing it, and keeping it up to date.

Two kinds work: the Flatpak from Nightjar's own repository, and the AppImage from its GitHub
releases in ``~/Applications``. The Flatpak is used when both are there. Nothing here needs root.
"""

from __future__ import annotations

import hashlib
import json
import os
import re
import subprocess
from dataclasses import dataclass
from pathlib import Path
from typing import Any, Callable, Mapping, Sequence

try:
    import pwd
except ImportError:
    pwd = None  # type: ignore[assignment]

FLATPAK_APP_ID = "io.github.ramazankara.nightjar"
FLATPAK_REMOTE = "nightjar"
FLATPAK_REPO = "https://ramazankara.github.io/nightjar/flatpak/repo/"
FLATHUB_REPO = "https://dl.flathub.org/repo/flathub.flatpakrepo"
LATEST_RELEASE = "https://api.github.com/repos/RamazanKara/nightjar/releases/latest"
RELEASE_FILES = "https://github.com/RamazanKara/nightjar/releases/download/"

# The first install brings the freedesktop runtime along.
INSTALL_TIMEOUT = 1800.0
CHECK_TIMEOUT = 30.0
LOCAL_TIMEOUT = 10.0

Runner = Callable[[Sequence[str], Mapping[str, str], float], "subprocess.CompletedProcess[str]"]

# Decky Loader runs plugins inside a PyInstaller environment that breaks the system's programs.
_DECKYS_OWN = ("LD_LIBRARY_PATH", "LD_PRELOAD", "PYTHONHOME", "PYTHONPATH", "PYTHONNOUSERSITE")


class CopyError(Exception):
    """An install or update that did not work, in words for the player."""


def session_env(home: Path, user: str | None, base: Mapping[str, str]) -> dict[str, str]:
    """The player's own session for the programs the plugin starts.

    Decky's service may hand on root's home and runtime folder and has no session bus. Flatpak
    needs all three to be the player's.
    """
    env = {key: value for key, value in base.items() if key not in _DECKYS_OWN}
    env["HOME"] = str(home)
    # flatpak's words are read below.
    env.update(LC_ALL="C", LANG="C")
    env.pop("LANGUAGE", None)
    uid = None
    if user and user != "root" and pwd is not None:
        try:
            uid = pwd.getpwnam(user).pw_uid
        except KeyError:
            pass
    if uid is None:
        try:
            uid = home.stat().st_uid
        except OSError:
            uid = 0
    runtime = f"/run/user/{uid}"
    if uid > 0 and os.path.isdir(runtime):
        env["XDG_RUNTIME_DIR"] = runtime
        env["DBUS_SESSION_BUS_ADDRESS"] = f"unix:path={runtime}/bus"
    return env


def run(argv: Sequence[str], env: Mapping[str, str], timeout: float) -> "subprocess.CompletedProcess[str]":
    return subprocess.run(
        list(argv),
        stdin=subprocess.DEVNULL,
        capture_output=True,
        text=True,
        encoding="utf-8",
        errors="replace",
        env=dict(env),
        timeout=timeout,
        check=False,
    )


@dataclass(frozen=True)
class Copy:
    """One installed Nightjar."""

    kind: str
    version: str | None
    # A Flatpak's branch and whether it is the player's own or the system's.
    branch: str | None = None
    scope: str | None = None
    origin: str | None = None
    path: Path | None = None

    @property
    def from_a_file(self) -> bool:
        """An AppImage, or a Flatpak installed from a downloaded file: no repository updates it."""
        return self.kind == "appimage" or (self.origin or "").endswith("-origin")

    def argv(self, *args: str) -> list[str]:
        if self.path is not None:
            return [str(self.path), *args]
        branch = [f"--branch={self.branch}"] if self.branch else []
        return ["/usr/bin/flatpak", "run", *branch, FLATPAK_APP_ID, *args]

    def to_dict(self) -> dict[str, Any]:
        return {"kind": self.kind, "version": self.version}


class Copies:
    """Finds, installs and updates Nightjar for one player."""

    def __init__(self, home: Path, env: Mapping[str, str], runner: Runner = run) -> None:
        self._home = home
        self._env = env
        self._run = runner

    def _output(self, argv: Sequence[str], timeout: float) -> str | None:
        """What a program printed, or None when it is not there or failed."""
        try:
            done = self._run(argv, self._env, timeout)
        except (OSError, subprocess.TimeoutExpired):
            return None
        return done.stdout if done.returncode == 0 else None

    def _must(self, what: str, argv: Sequence[str], timeout: float) -> str:
        try:
            done = self._run(argv, self._env, timeout)
        except subprocess.TimeoutExpired:
            raise CopyError(f"{what} took too long. Try again.") from None
        except OSError as error:
            raise CopyError(f"{what} did not start: {error}") from None
        if done.returncode != 0:
            words = (done.stderr or done.stdout or "").strip().splitlines()
            raise CopyError(f"{what} failed: {words[-1] if words else 'no reason given'}")
        return done.stdout

    def find(self) -> Copy | None:
        return self._flatpak() or self._appimage()

    def _flatpak(self) -> Copy | None:
        info = self._output(["flatpak", "info", FLATPAK_APP_ID], LOCAL_TIMEOUT)
        if info is None:
            return None
        fields: dict[str, str] = {}
        for line in info.splitlines():
            key, colon, value = line.partition(":")
            if colon and value.strip():
                fields.setdefault(key.strip().lower(), value.strip())
        return Copy(
            kind="flatpak",
            version=fields.get("version"),
            branch=fields.get("branch"),
            origin=fields.get("origin"),
            scope="user" if "user" in fields.get("installation", "").lower() else "system",
        )

    @property
    def appimage_path(self) -> Path:
        return self._home / "Applications" / "Nightjar.AppImage"

    def _appimage(self) -> Copy | None:
        folder = self.appimage_path.parent
        # The plugin's own file first, then one the player put there under its release's name.
        named = sorted(folder.glob("nightjar-desktop-*.AppImage"), key=_version_in, reverse=True)
        for path in (self.appimage_path, *named):
            if path.is_file() and os.access(path, os.X_OK):
                said = self._output([str(path), "--version"], LOCAL_TIMEOUT) or ""
                words = said.split()
                if words[:1] == ["Nightjar"] and len(words) > 1:
                    return Copy(kind="appimage", version=words[1], path=path)
        return None

    def newer(self, copy: Copy) -> str | None:
        """The version an update would bring, or None when this one is the latest."""
        if copy.from_a_file:
            latest = self._release()["tag_name"].removeprefix("v")
            return latest if _parts(latest) > _parts(copy.version or "0") else None
        rows = self._must(
            "The update check",
            ["flatpak", "remote-ls", "--updates", "--app", f"--{copy.scope}", "--columns=application,branch,version"],
            CHECK_TIMEOUT,
        )
        for row in rows.splitlines():
            app, branch, version = (row.split("\t") + ["", ""])[:3]
            if app.strip() == FLATPAK_APP_ID and branch.strip() == (copy.branch or branch.strip()):
                return version.strip() or "a new version"
        return None

    def update(self, copy: Copy) -> None:
        if copy.kind == "appimage":
            assert copy.path is not None
            self._fetch_appimage(copy.path)
            return
        if copy.from_a_file:
            # From here on the repository updates it, Discover too. Settings and PCs stay.
            self.install("flatpak")
            return
        target = f"{FLATPAK_APP_ID}//{copy.branch}" if copy.branch else FLATPAK_APP_ID
        self._must(
            "The update",
            ["flatpak", "update", f"--{copy.scope}", "-y", "--noninteractive", target],
            INSTALL_TIMEOUT,
        )

    def install(self, kind: str) -> None:
        if kind == "appimage":
            self._fetch_appimage(self.appimage_path)
            return
        # The steps of docs/steam-deck.md. Flathub has the runtime that Nightjar's own repository
        # does not carry.
        add = ["flatpak", "remote-add", "--user", "--if-not-exists"]
        self._must("Adding Flathub", [*add, "flathub", FLATHUB_REPO], CHECK_TIMEOUT)
        self._must(
            "Adding Nightjar's repository",
            [*add, "--no-gpg-verify", FLATPAK_REMOTE, FLATPAK_REPO],
            CHECK_TIMEOUT,
        )
        self._must(
            "The installation",
            ["flatpak", "install", "--user", "--reinstall", "-y", "--noninteractive", FLATPAK_REMOTE, FLATPAK_APP_ID],
            INSTALL_TIMEOUT,
        )

    def _release(self) -> dict[str, Any]:
        text = self._must("The update check", [*_curl(20), LATEST_RELEASE], CHECK_TIMEOUT)
        try:
            release = json.loads(text)
            if re.fullmatch(r"v\d+(\.\d+)+", release["tag_name"]):
                return release
        except (ValueError, KeyError, TypeError):
            pass
        raise CopyError("GitHub's answer about the latest Nightjar could not be read.")

    def _fetch_appimage(self, path: Path) -> None:
        """Puts the latest release's AppImage at `path`, once its SHA-256 is right."""
        release = self._release()
        name = f"nightjar-desktop-{release['tag_name'].removeprefix('v')}-{os.uname().machine}.AppImage"
        asset = next((a for a in release.get("assets", []) if a.get("name") == name), None)
        if asset is None:
            raise CopyError("The latest release has no AppImage for this device.")
        digest = str(asset.get("digest") or "")
        url = str(asset.get("browser_download_url") or "")
        if not digest.startswith("sha256:") or not url.startswith(RELEASE_FILES):
            raise CopyError("GitHub names no checksum for the AppImage, so it was not installed.")
        path.parent.mkdir(parents=True, exist_ok=True)
        part = path.with_name(path.name + ".part")
        try:
            self._must("The download", [*_curl(INSTALL_TIMEOUT), "-o", str(part), url], INSTALL_TIMEOUT)
            if _sha256(part) != digest.removeprefix("sha256:").lower():
                raise CopyError("The download is damaged (its checksum is wrong). Try again.")
            part.chmod(0o755)
            # A running Nightjar keeps the old file until it closes.
            part.replace(path)
        except OSError as error:
            raise CopyError(f"The AppImage could not be saved: {error}") from None
        finally:
            part.unlink(missing_ok=True)


def _curl(seconds: float) -> list[str]:
    return ["curl", "-fsSL", "--proto", "=https", "--retry", "2", "--max-time", str(int(seconds))]


def _sha256(path: Path) -> str:
    digest = hashlib.sha256()
    with path.open("rb") as file:
        while block := file.read(1 << 20):
            digest.update(block)
    return digest.hexdigest()


def _parts(version: str) -> tuple[int, ...]:
    return tuple(int(part) for part in re.findall(r"\d+", version.split("-", 1)[0]))


def _version_in(path: Path) -> tuple[int, ...]:
    match = re.search(r"\d+(\.\d+)+", path.name)
    return _parts(match.group()) if match else ()
