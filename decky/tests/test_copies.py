"""Finding, installing and updating Nightjar, with stand-ins for flatpak and curl."""

from __future__ import annotations

import hashlib
import json
import os
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path
from unittest import mock

PY_MODULES = Path(__file__).resolve().parents[1] / "py_modules"
if str(PY_MODULES) not in sys.path:
    sys.path.insert(0, str(PY_MODULES))

from nightjar_decky import copies  # noqa: E402
from nightjar_decky.copies import FLATPAK_APP_ID, Copies, Copy, CopyError, session_env  # noqa: E402

INFO = """
Nightjar - Game streaming

          ID: io.github.ramazankara.nightjar
         Ref: app/io.github.ramazankara.nightjar/x86_64/stable
      Branch: stable
     Version: 8.0.1
      Origin: {origin}
Installation: {scope}
"""


class System:
    """Answers command lines by their first words, and remembers them."""

    def __init__(self, **answers) -> None:
        self.answers = answers
        self.calls: list[list[str]] = []

    def __call__(self, argv, env, timeout):
        self.calls.append(list(argv))
        name = Path(argv[0]).name
        answer = self.answers.get(argv[1].replace("-", "_") if name == "flatpak" else name.replace(".", "_"))
        if callable(answer):
            answer = answer(argv)
        if answer is None:
            raise FileNotFoundError(name)
        code, out = answer if isinstance(answer, tuple) else (0, answer)
        return subprocess.CompletedProcess(argv, code, out if code == 0 else "", "" if code == 0 else out)


@unittest.skipIf(sys.platform == "win32", "the plugin runs on SteamOS")
class CopiesTests(unittest.TestCase):
    def setUp(self) -> None:
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.home = Path(temp.name).resolve()
        self.apps = self.home / "Applications"

    def image(self, name: str) -> Path:
        self.apps.mkdir(exist_ok=True)
        path = self.apps / name
        path.write_bytes(b"old")
        path.chmod(0o755)
        return path

    def release(self, content: bytes, **changed) -> str:
        name = f"nightjar-desktop-8.0.2-{os.uname().machine}.AppImage"
        asset = {
            "name": name,
            "digest": "sha256:" + hashlib.sha256(content).hexdigest(),
            "browser_download_url": f"https://github.com/RamazanKara/nightjar/releases/download/v8.0.2/{name}",
            **changed,
        }
        return json.dumps({"tag_name": "v8.0.2", "assets": [asset]})

    def curl(self, content: bytes, **changed):
        def answer(argv):
            if "-o" not in argv:
                return self.release(content, **changed)
            Path(argv[argv.index("-o") + 1]).write_bytes(content)
            return ""

        return answer

    def test_flatpak_is_found_and_started_by_its_branch(self) -> None:
        system = System(info=INFO.format(origin="nightjar", scope="user"))
        copy = Copies(self.home, {}, system).find()
        self.assertEqual(copy, Copy("flatpak", "8.0.1", "stable", "user", "nightjar"))
        self.assertEqual(
            copy.argv("json", "hosts"),
            ["/usr/bin/flatpak", "run", "--branch=stable", FLATPAK_APP_ID, "json", "hosts"],
        )

    def test_appimages_in_applications_are_found_newest_first(self) -> None:
        self.assertIsNone(Copies(self.home, {}, System()).find())
        self.image("nightjar-desktop-8.0.1-x86_64.AppImage")
        new = self.image("nightjar-desktop-8.0.10-x86_64.AppImage")
        system = System(**{new.name.replace(".", "_"): "Nightjar 8.0.10\n"})
        self.assertEqual(Copies(self.home, {}, system).find(), Copy("appimage", "8.0.10", path=new))
        own = self.image("Nightjar.AppImage")
        system.answers["Nightjar_AppImage"] = "Nightjar 8.0.2\n"
        self.assertEqual(Copies(self.home, {}, system).find().path, own)
        system.answers["Nightjar_AppImage"] = "something else\n"
        self.assertEqual(Copies(self.home, {}, system).find().path, new, "not a Nightjar")

    def test_flatpak_update(self) -> None:
        rows = f"org.other.App\tstable\t1\n{FLATPAK_APP_ID}\tmaster\t9\n{FLATPAK_APP_ID}\tstable\t8.0.2\n"
        system = System(remote_ls=rows, update="")
        nightjar = Copies(self.home, {}, system)
        copy = Copy("flatpak", "8.0.1", "stable", "system", "nightjar")
        self.assertEqual(nightjar.newer(copy), "8.0.2")
        self.assertIn("--system", system.calls[-1])
        nightjar.update(copy)
        self.assertEqual(
            system.calls[-1],
            ["flatpak", "update", "--system", "-y", "--noninteractive", f"{FLATPAK_APP_ID}//stable"],
        )
        system.answers["remote_ls"] = ""
        self.assertIsNone(nightjar.newer(copy))
        system.answers["update"] = (1, "warning: x\nerror: No space left\n")
        with self.assertRaisesRegex(CopyError, "The update failed: error: No space left"):
            nightjar.update(copy)

    def test_a_flatpak_from_a_file_moves_to_the_repository(self) -> None:
        system = System(curl=self.curl(b""), remote_add="", install="")
        nightjar = Copies(self.home, {}, system)
        copy = Copy("flatpak", "8.0.1", "stable", "user", "nightjar-origin")
        self.assertEqual(nightjar.newer(copy), "8.0.2")
        nightjar.update(copy)
        self.assertEqual([call[1] for call in system.calls[1:]], ["remote-add", "remote-add", "install"])
        self.assertTrue(all("--user" in call for call in system.calls[1:]))
        self.assertEqual(system.calls[-1][-2:], ["nightjar", FLATPAK_APP_ID])

    def test_appimage_is_installed_and_updated_only_with_the_right_checksum(self) -> None:
        system = System(curl=self.curl(b"new"))
        nightjar = Copies(self.home, {}, system)
        nightjar.install("appimage")
        path = self.apps / "Nightjar.AppImage"
        self.assertEqual(path.read_bytes(), b"new")
        self.assertTrue(os.access(path, os.X_OK))
        self.assertTrue(all("=https" in call for call in system.calls))

        path.write_bytes(b"kept")
        copy = Copy("appimage", "8.0.1", path=path)
        self.assertEqual(nightjar.newer(copy), "8.0.2")
        self.assertIsNone(nightjar.newer(Copy("appimage", "8.0.2", path=path)))
        for changed, words in (
            ({"digest": "sha256:" + "0" * 64}, "damaged"),
            ({"digest": None}, "no checksum"),
            ({"browser_download_url": "https://example.org/x"}, "no checksum"),
            ({"name": "other"}, "no AppImage"),
        ):
            system.answers["curl"] = self.curl(b"new", **changed)
            with self.assertRaisesRegex(CopyError, words):
                nightjar.update(copy)
            self.assertEqual([p.name for p in self.apps.iterdir()], ["Nightjar.AppImage"])
            self.assertEqual(path.read_bytes(), b"kept")
        system.answers["curl"] = "<html>"
        with self.assertRaisesRegex(CopyError, "could not be read"):
            nightjar.newer(copy)

    def test_the_players_session_replaces_deckys(self) -> None:
        base = {"HOME": "/root", "LD_LIBRARY_PATH": "/tmp/_MEI", "PYTHONHOME": "x", "LANGUAGE": "de", "PATH": "/usr/bin",
                "XDG_RUNTIME_DIR": "/run/user/0", "DBUS_SESSION_BUS_ADDRESS": "unix:path=/run/user/0/bus"}
        with mock.patch.object(copies, "pwd", mock.Mock(getpwnam=lambda name: mock.Mock(pw_uid=1000))), mock.patch.object(
            copies.os.path, "isdir", lambda path: path == "/run/user/1000"
        ):
            env = session_env(self.home, "deck", base)
        self.assertEqual(
            env,
            {"HOME": str(self.home), "PATH": "/usr/bin", "LC_ALL": "C", "LANG": "C", "XDG_RUNTIME_DIR": "/run/user/1000",
             "DBUS_SESSION_BUS_ADDRESS": "unix:path=/run/user/1000/bus"},
        )


if __name__ == "__main__":
    unittest.main()
