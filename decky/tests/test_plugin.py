"""The plugin's backend with a stand-in Nightjar (`fake_nightjar.py`), installed as an AppImage."""

from __future__ import annotations

import asyncio
import json
import subprocess
import sys
import tempfile
import time
import unittest
from pathlib import Path
from unittest import mock

DECKY_DIR = Path(__file__).resolve().parents[1]
if str(DECKY_DIR) not in sys.path:
    sys.path.insert(0, str(DECKY_DIR))

import main as decky_main  # noqa: E402
from nightjar_decky import nightjar  # noqa: E402
from nightjar_decky.copies import Copy  # noqa: E402

FAKE = Path(__file__).with_name("fake_nightjar.py")


def run(argv, env, timeout):
    """The real programs' stand-ins: no Flatpak here, and a Python script for the AppImage."""
    if argv[0] == "flatpak":
        raise FileNotFoundError("flatpak")
    return subprocess.run([sys.executable, *argv], env=dict(env), timeout=timeout, capture_output=True, text=True, check=False)


@unittest.skipIf(sys.platform == "win32", "the plugin runs on SteamOS")
class PluginTests(unittest.TestCase):
    def setUp(self) -> None:
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.home = Path(temp.name).resolve()
        self.image = self.home / "Applications" / "Nightjar.AppImage"
        self.image.parent.mkdir()
        self.image.write_text(FAKE.read_text(encoding="utf-8"), encoding="utf-8")
        self.image.chmod(0o755)
        self.env = {"FAKE_NIGHTJAR": str(self.home), "PYTHONIOENCODING": "utf-8"}
        self.plugin = self.new()

    def new(self, **env: str) -> decky_main.Plugin:
        return decky_main.Plugin(home=self.home, env={**self.env, **env}, settings_dir=self.home / "settings", runner=run)

    def call(self, method: str, *args):
        return asyncio.run(getattr(self.plugin, method)(*args))

    def calls(self) -> list[list[str]]:
        lines = (self.home / "calls").read_text(encoding="utf-8").splitlines()
        return [json.loads(line) for line in lines]

    def test_pcs_and_their_state_come_from_nightjar(self) -> None:
        self.assertEqual(self.call("get_nightjar")["copy"], {"kind": "appimage", "version": "8.0.2"})
        hosts = self.call("get_hosts")
        self.assertTrue(hosts["ok"])
        self.assertEqual([h["state"] for h in hosts["hosts"]], ["playing", "away"])
        self.assertEqual(self.call("wake_host", "u2")["ok"], True)
        self.assertEqual(self.calls()[-2:], [["json", "hosts"], ["json", "wake", "u2"]])

    def test_no_nightjar_and_an_old_one_are_told_apart(self) -> None:
        self.plugin = self.new(FAKE_OLD="1")
        self.assertEqual(self.call("get_hosts")["error"]["code"], "too_old")
        self.image.unlink()
        self.plugin = self.new()
        self.assertEqual(self.call("get_hosts")["error"]["code"], "not_installed")
        self.assertIsNone(self.call("get_nightjar")["copy"])
        self.assertEqual(self.call("watch_state")["error"]["code"], "not_installed")
        self.assertEqual(self.call("get_shortcut", "u1", "app-7")["error"]["code"], "not_installed")

    def test_answers_that_are_none_are_errors(self) -> None:
        copy = self.plugin._nightjar()

        def says(stdout: str, code: int = 0):
            return lambda *_: subprocess.CompletedProcess([], code, stdout, "first\nlast words\n")

        for stdout, code in (("", "failed"), ("no json\n", "failed"), ('{"ok": 1}\n', "failed"), ('{"interface": 2, "ok": true}\n', "too_new")):
            answer = nightjar.ask(copy, {}, ["hosts"], runner=says(stdout))
            self.assertEqual((answer["ok"], answer["error"]["code"]), (False, code), stdout)
        self.assertEqual(nightjar.ask(copy, {}, ["hosts"], runner=says("", 1))["error"]["message"], "last words")

        def slow(*_):
            raise subprocess.TimeoutExpired("nightjar", 1)

        self.assertEqual(nightjar.ask(copy, {}, ["hosts"], runner=slow)["error"]["code"], "timeout")
        refused = self.call("wake_host", "u2"), self.call("get_games", "nobody")
        self.assertEqual([r["ok"] for r in refused], [True, False])
        self.assertEqual(refused[1]["error"]["code"], "no_such_host")

    def test_games_carry_their_steam_entry_and_only_their_covers_are_read(self) -> None:
        secret = self.home / "identity.json"
        secret.write_bytes(b"\x89PNG not a cover")
        self.assertIsNone(self.call("get_cover", str(secret))["url"])
        self.assertEqual(self.call("save_shortcut", "u1/app-7", 3_000_000_000), {"ok": True})
        self.call("save_shortcut", "u1/Eight", 5)
        games = self.call("get_games", "u1", True)["games"]
        self.assertEqual(self.calls()[-1], ["json", "games", "u1", "--covers"])
        self.assertEqual([g["steam_app_id"] for g in games], [3_000_000_000, 5])
        self.assertTrue(self.call("get_cover", games[0]["cover"])["url"].startswith("data:image/png;base64,"))
        self.assertIsNone(self.call("get_cover", str(secret))["url"])

    def test_settings_go_to_nightjar_in_its_words(self) -> None:
        for change, words in (
            ({"width": 1280, "height": 800}, ["--resolution=1280x800"]),
            ({"width": 0, "height": 0, "fps": 0, "bitrate_kbps": 0}, ["--resolution=native", "--fps=display", "--bitrate=auto"]),
            ({"fps": 90, "bitrate_kbps": 30000, "hdr": False}, ["--fps=90", "--bitrate=30000", "--no-hdr"]),
            ({}, []),
        ):
            self.assertEqual(self.call("set_settings", change)["change"], words)
        self.assertEqual(self.call("get_settings")["settings"]["fps"], 90)

    def test_leaving_and_quitting(self) -> None:
        self.call("disconnect")
        self.assertTrue(self.call("quit_game", "u1", "app-7")["ok"])
        self.assertEqual(self.calls()[-2:], [["json", "disconnect"], ["json", "quit", "u1", "app-7"]])
        self.assertEqual(self.call("quit_game", "u1", "8")["error"]["code"], "other_game")

    def test_live_state_comes_as_events_from_one_process_until_the_panel_leaves(self) -> None:
        heard = []

        async def emit(event, state):
            heard.append((event, state["stream"]["live"]["shown_fps"]))

        async def panel():
            with mock.patch.object(decky_main.decky, "emit", emit), mock.patch.object(
                decky_main.Copy, "argv", lambda copy, *args: [sys.executable, str(copy.path), *args]
            ):
                self.plugin._copy = self.plugin._copies.find()
                for _ in range(3):
                    self.assertTrue((await self.plugin.watch_state())["ok"])
                until = time.monotonic() + 20
                while len(heard) < 3 and time.monotonic() < until:
                    await asyncio.sleep(0.01)
                process = self.plugin._watch._process
                await self.plugin.unwatch_state()
                await asyncio.to_thread(process.wait, 10)

        with mock.patch.dict(self.plugin._env, self.env):
            asyncio.run(panel())
        self.assertEqual(heard[:3], [("nightjar_state", 60.0), ("nightjar_state", 61.0), ("nightjar_state", 62.0)])
        self.assertEqual(self.calls().count(["json", "state", "--watch"]), 1)

    def test_a_panel_that_went_away_without_a_word_lets_the_watch_run_out(self) -> None:
        told = []
        watch = nightjar.StateWatch(told.append)
        watch.LEASE = 0.2
        copy = mock.Mock(argv=lambda *args: [sys.executable, str(self.image), *args])
        watch.renew(copy, {**self.env})
        process = watch._process
        self.assertIsNotNone(process)
        process.wait(timeout=20)
        until = time.monotonic() + 5
        while watch._process is not None and time.monotonic() < until:
            time.sleep(0.01)
        self.assertIsNone(watch._process)

    def test_shortcut_of_a_game_and_of_the_panel(self) -> None:
        image = str(self.image)
        panel = self.call("get_shortcut", "u1", "app-7")
        self.assertEqual(
            (panel["key"], panel["shortcut_name"], panel["exe"], panel["launch_options"], panel["managed_app_id"]),
            (None, "Nightjar (Decky)", image, "stream u1 app-7", None),
        )
        own = self.call("get_shortcut", "u1", "It's 2", "It's 2")
        self.assertEqual((own["key"], own["shortcut_name"]), ("u1/It's 2", "It's 2"))
        self.assertEqual(own["launch_options"], "stream u1 'It'\"'\"'s 2'")
        self.assertEqual(self.call("get_shortcut", "u1")["launch_options"], "--host=u1")
        self.assertEqual(self.call("get_shortcut", "u1", "-x")["launch_options"], "--host=u1 --app=-x --quit-on-exit")
        self.assertEqual(self.call("get_shortcut")["launch_options"], "")

        self.assertTrue(self.call("save_shortcut", None, 7)["ok"])
        self.assertTrue(self.call("save_shortcut", own["key"], 8)["ok"])
        self.assertFalse(self.call("save_shortcut", None, -1)["ok"])
        self.plugin = self.new()
        self.assertEqual(self.call("get_shortcut", "u1", "app-7")["managed_app_id"], 7)
        self.assertEqual(self.call("get_shortcut", "u1", "It's 2", "It's 2")["managed_app_id"], 8)
        self.call("save_shortcut", own["key"], None)
        self.assertIsNone(self.call("get_shortcut", "u1", "It's 2", "It's 2")["managed_app_id"])

    def test_a_games_entry_that_starts_another_copy_is_told(self) -> None:
        def moved() -> str | None:
            return self.call("get_shortcut", "u1", "app-7")["moved_entry"]

        self.assertIsNone(moved(), "it has no entry")
        self.call("save_shortcut", "u1/app-7", 8)
        self.plugin = self.new()
        self.assertIsNone(moved())
        self.assertIsNone(self.call("get_shortcut", "u1")["moved_entry"])

        # The player went from the AppImage to the Flatpak.
        self.plugin._copy = Copy("flatpak", "8.0.3", branch="stable")
        self.assertEqual(moved(), "u1/app-7")
        self.assertEqual(self.call("get_shortcut", "u1", "app-7")["exe"], "/usr/bin/flatpak")
        self.call("save_shortcut", moved(), 8)
        self.assertIsNone(moved())
        self.assertEqual(self.call("get_shortcut", "u1", "app-7", "Seven")["managed_app_id"], 8)

        # An id kept without its copy is set right once.
        (self.home / "settings" / "steam_games.json").write_text('{"u1/app-7": 8}\n', encoding="utf-8")
        self.assertEqual(moved(), "u1/app-7")

    def test_the_shortcut_id_of_older_plugins_is_kept(self) -> None:
        (self.home / "settings").mkdir()
        (self.home / "settings" / "managed_shortcut.json").write_text('{"app_id": 2774512345}\n', encoding="utf-8")
        self.assertEqual(self.call("get_shortcut")["managed_app_id"], 2774512345)


if __name__ == "__main__":
    unittest.main()
