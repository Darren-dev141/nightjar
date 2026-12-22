"""Decky Loader plugin backend entrypoint for Nightjar on SteamOS and other handhelds."""

from __future__ import annotations

import asyncio
import base64
import logging
import os
import sys
import threading
from pathlib import Path
from typing import Any, Callable, Mapping

# Ensure bundled `py_modules/` is importable when loaded directly by Decky or tests.
_PY_MODULES = Path(__file__).resolve().parent / "py_modules"
if str(_PY_MODULES) not in sys.path:
    sys.path.insert(0, str(_PY_MODULES))

try:
    import decky  # type: ignore[import-not-found]
except ImportError:
    class _NoDecky:
        """What the tests run with."""

        DECKY_USER_HOME = str(Path.home())
        logger = logging.getLogger("nightjar-decky")

        @staticmethod
        async def emit(event: str, *args: Any) -> None:
            pass

    decky = _NoDecky()

from nightjar_decky.copies import Copies, Copy, CopyError, Runner, run, session_env  # noqa: E402
from nightjar_decky.nightjar import (  # noqa: E402
    COVERS_TIMEOUT,
    QUIT_TIMEOUT,
    StateWatch,
    ask,
    refusal,
)
from nightjar_decky.steam import Shortcuts  # noqa: E402

STATE_EVENT = "nightjar_state"
# Larger than any cover Nightjar keeps.
MAX_COVER_BYTES = 8 * 1024 * 1024
_PICTURES = {b"\x89PNG": "image/png", b"\xff\xd8\xff": "image/jpeg", b"RIFF": "image/webp", b"BM": "image/bmp"}


class Plugin:
    """The methods the Quick Access panel calls. Each answers with an object that has `ok`."""

    def __init__(
        self,
        *,
        home: Path | None = None,
        env: Mapping[str, str] | None = None,
        settings_dir: Path | None = None,
        runner: Runner = run,
    ) -> None:
        home = home or Path(getattr(decky, "DECKY_USER_HOME", None) or Path.home())
        user = getattr(decky, "DECKY_USER", None)
        self._env = dict(env) if env is not None else session_env(home, user, os.environ)
        self._runner = runner
        self._copies = Copies(home, self._env, runner)
        folder = settings_dir or getattr(decky, "DECKY_PLUGIN_SETTINGS_DIR", None)
        self._shortcuts = Shortcuts(Path(folder) if folder else home / ".config" / "nightjar-decky")
        self._copy: Copy | None = None
        self._copy_lock = threading.Lock()
        self._covers: set[str] = set()
        self._watch: StateWatch | None = None

    async def _main(self) -> None:
        decky.logger.info("Nightjar plugin loaded")

    async def _unload(self) -> None:
        if self._watch is not None:
            self._watch.stop()

    def _nightjar(self, look_again: bool = False) -> Copy | None:
        """The installed Nightjar. Looked for once; an install or update looks again."""
        with self._copy_lock:
            if self._copy is None or look_again:
                self._copy = self._copies.find()
            return self._copy

    def _ask(self, *args: str, **limits: float) -> dict[str, Any]:
        return ask(self._nightjar(), self._env, args, runner=self._runner, **limits)

    async def _json(self, *args: str, **limits: float) -> dict[str, Any]:
        return await asyncio.to_thread(self._ask, *args, **limits)

    # Nightjar itself

    async def get_nightjar(self) -> dict[str, Any]:
        copy = await asyncio.to_thread(self._nightjar, True)
        return {"ok": True, "copy": copy.to_dict() if copy else None}

    async def _change(self, work: Callable[[], str | None]) -> dict[str, Any]:
        """Runs an install, an update or its check, and says what came of it."""

        def changed() -> dict[str, Any]:
            try:
                newer = work()
            except CopyError as error:
                return refusal("failed", str(error))
            finally:
                copy = self._nightjar(look_again=True)
            return {"ok": True, "copy": copy.to_dict() if copy else None, "newer": newer}

        return await asyncio.to_thread(changed)

    async def check_update(self) -> dict[str, Any]:
        def check() -> str | None:
            copy = self._nightjar()
            return self._copies.newer(copy) if copy else None

        return await self._change(check)

    async def update_nightjar(self) -> dict[str, Any]:
        def update() -> None:
            copy = self._nightjar()
            if copy is None:
                raise CopyError("Nightjar is not installed yet.")
            self._copies.update(copy)

        return await self._change(update)

    async def install_nightjar(self, kind: str) -> dict[str, Any]:
        return await self._change(lambda: self._copies.install("appimage" if kind == "appimage" else "flatpak"))

    # PCs and games

    async def get_hosts(self) -> dict[str, Any]:
        return await self._json("hosts")

    async def wake_host(self, host: str) -> dict[str, Any]:
        return await self._json("wake", host)

    async def get_games(self, host: str, covers: bool = False) -> dict[str, Any]:
        answer = await self._json(
            "games", host, *(["--covers"] if covers else []), **({"timeout": COVERS_TIMEOUT} if covers else {})
        )
        entries = self._shortcuts.games()
        for game in answer.get("games", []):
            game["steam_app_id"] = entries.get(Shortcuts.key(host, game["uuid"] or game["name"]))
            if game["cover"]:
                self._covers.add(game["cover"])
        return answer

    async def get_cover(self, path: str) -> dict[str, Any]:
        """A cover as a data URL. Only files Nightjar named as covers are read."""

        def read() -> str | None:
            if path not in self._covers:
                return None
            try:
                with open(path, "rb") as file:
                    picture = file.read(MAX_COVER_BYTES + 1)
            except OSError:
                return None
            kind = next((kind for magic, kind in _PICTURES.items() if picture.startswith(magic)), None)
            if kind is None or len(picture) > MAX_COVER_BYTES:
                return None
            return f"data:{kind};base64,{base64.b64encode(picture).decode('ascii')}"

        return {"ok": True, "url": await asyncio.to_thread(read)}

    # The stream

    async def get_state(self) -> dict[str, Any]:
        return await self._json("state")

    async def watch_state(self) -> dict[str, Any]:
        """Sends `nightjar_state` events for a while; the panel renews it while it is on screen."""
        loop = asyncio.get_running_loop()
        copy = await asyncio.to_thread(self._nightjar)
        if copy is None:
            return refusal("not_installed", "Nightjar is not installed yet.")
        if self._watch is None:
            self._watch = StateWatch(
                lambda state: void(asyncio.run_coroutine_threadsafe(decky.emit(STATE_EVENT, state), loop))
            )
        try:
            await asyncio.to_thread(self._watch.renew, copy, self._env)
        except OSError as error:
            return refusal("failed", str(error))
        return {"ok": True}

    async def unwatch_state(self) -> dict[str, Any]:
        if self._watch is not None:
            self._watch.stop()
        return {"ok": True}

    async def disconnect(self) -> dict[str, Any]:
        return await self._json("disconnect")

    async def quit_game(self, host: str, game: str) -> dict[str, Any]:
        """Quits the game the panel showed, and nothing when the PC runs another one by now."""
        return await self._json("quit", host, game, timeout=QUIT_TIMEOUT)

    async def get_settings(self) -> dict[str, Any]:
        return await self._json("settings")

    async def set_settings(self, change: dict[str, Any]) -> dict[str, Any]:
        args = []
        if "width" in change and "height" in change:
            size = (int(change["width"]), int(change["height"]))
            args.append(f"--resolution={'native' if 0 in size else '{}x{}'.format(*size)}")
        if "fps" in change:
            args.append(f"--fps={int(change['fps']) or 'display'}")
        if "bitrate_kbps" in change:
            args.append(f"--bitrate={int(change['bitrate_kbps']) or 'auto'}")
        if "hdr" in change:
            args.append("--hdr" if change["hdr"] else "--no-hdr")
        return await self._json("settings", *args)

    # Steam

    async def get_shortcut(
        self, host: str | None = None, game: str | None = None, name: str | None = None
    ) -> dict[str, Any]:
        """What the Steam shortcut that starts this must say; with `name`, the game's own one."""
        copy = await asyncio.to_thread(self._nightjar)
        if copy is None:
            return refusal("not_installed", "Nightjar is not installed yet.")
        return self._shortcuts.spec(copy, host, game, name)

    async def save_shortcut(self, key: str | None, app_id: int | None) -> dict[str, Any]:
        copy = await asyncio.to_thread(self._nightjar)
        return {"ok": await asyncio.to_thread(self._shortcuts.save, key, app_id, copy)}


def void(_: object) -> None:
    """Drops a result nobody waits for."""
