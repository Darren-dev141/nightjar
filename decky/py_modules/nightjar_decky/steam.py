"""The Steam shortcuts the plugin made, and what they start."""

from __future__ import annotations

import json
from pathlib import Path
from typing import Any

from ._compat import shlex_join
from .copies import Copy

# The plugin's own shortcut, pointed at whatever is started from the panel.
PANEL_NAME = "Nightjar (Decky)"
_PANEL_FILE = "managed_shortcut.json"
# Games the player put into the Steam library.
_GAMES_FILE = "steam_games.json"


def launch_args(host: str | None, game: str | None) -> list[str]:
    """Nightjar's command line for a game, a PC's library, or its Home."""
    if not host:
        return []
    if not game:
        return [f"--host={host}"]
    # A word that starts with a dash is no PC or game to `stream <host> <app>`.
    if host.startswith("-") or game.startswith("-"):
        return [f"--host={host}", f"--app={game}", "--quit-on-exit"]
    return ["stream", host, game]


def _app_id(value: Any) -> int | None:
    whole = isinstance(value, int) and not isinstance(value, bool)
    return value if whole and 0 < value <= 0xFFFFFFFF else None


class Shortcuts:
    """Steam's app ids of the plugin's shortcuts, kept in Decky's settings folder."""

    def __init__(self, folder: Path) -> None:
        self._folder = folder

    def _read(self, name: str) -> dict[str, Any]:
        try:
            value = json.loads((self._folder / name).read_text(encoding="utf-8"))
        except (OSError, ValueError):
            return {}
        return value if isinstance(value, dict) else {}

    def _write(self, name: str, value: dict[str, Any]) -> bool:
        part = self._folder / f"{name}.part"
        try:
            self._folder.mkdir(parents=True, exist_ok=True)
            part.write_text(json.dumps(value, sort_keys=True) + "\n", encoding="utf-8")
            part.replace(self._folder / name)
            return True
        except OSError:
            return False

    @staticmethod
    def key(host: str, game: str) -> str:
        return f"{host}/{game}"

    def _entries(self) -> dict[str, dict[str, Any]]:
        """The games' entries: their id, and the start of the copy's command line they were made with."""
        entries = {}
        for key, value in self._read(_GAMES_FILE).items():
            entry = value if isinstance(value, dict) else {"app_id": value}
            if app := _app_id(entry.get("app_id")):
                entries[key] = {"app_id": app, "copy": entry.get("copy")}
        return entries

    def games(self) -> dict[str, int]:
        return {key: entry["app_id"] for key, entry in self._entries().items()}

    def panel(self) -> int | None:
        return _app_id(self._read(_PANEL_FILE).get("app_id"))

    def save(self, key: str | None, app_id: int | None, copy: Copy | None = None) -> bool:
        """Keeps the id of a game's shortcut, which now starts `copy`, or of the panel's own (no key);
        None forgets it."""
        if app_id is not None and _app_id(app_id) is None:
            return False
        if key is None:
            return self._write(_PANEL_FILE, {"app_id": app_id} if app_id else {})
        entries = self._entries()
        entries.pop(key, None)
        if app_id is not None:
            entries[key] = {"app_id": app_id, "copy": shlex_join(copy.argv()) if copy else None}
        return self._write(_GAMES_FILE, entries)

    def _moved(self, copy: Copy, host: str | None, game: str | None) -> str | None:
        """The key of the game's own entry when it starts another copy than `copy`: the player went
        from the Flatpak to the AppImage or back."""
        key = self.key(host, game) if host and game else None
        entry = self._entries().get(key) if key else None
        return key if entry and entry["copy"] != shlex_join(copy.argv()) else None

    def spec(self, copy: Copy, host: str | None, game: str | None, name: str | None) -> dict[str, Any]:
        """What the shortcut that starts this must say. `name`: the game gets one of its own."""
        exe, *options = copy.argv(*launch_args(host, game))
        key = self.key(host, game) if name and host and game else None
        return {
            "ok": True,
            "key": key,
            "shortcut_name": name if key else PANEL_NAME,
            "exe": exe,
            "start_dir": str(Path(exe).parent),
            "launch_options": shlex_join(options),
            "managed_app_id": self.games().get(key) if key else self.panel(),
            "moved_entry": self._moved(copy, host, game),
        }
