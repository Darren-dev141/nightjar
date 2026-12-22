"""Regression test for Decky's frozen Python (nightjar#340).

Decky runs plugin backends on a PyInstaller Python without `xml.etree` or `shlex`, so the plugin
once crashed at import time. This loads the whole plugin in a fresh interpreter that lacks them.
"""

from __future__ import annotations

import subprocess
import sys
import unittest
from pathlib import Path

SCRIPT = r"""
import sys

class Blocker:
    BLOCKED = {"xml.etree", "xml.etree.ElementTree", "shlex"}

    def find_spec(self, fullname, path=None, target=None):
        if fullname in self.BLOCKED:
            raise ImportError(f"blocked in Decky-like Python: {fullname}")
        return None

sys.meta_path.insert(0, Blocker())
for name in list(sys.modules):
    if name == "shlex" or name.startswith("xml.etree"):
        del sys.modules[name]

sys.path.insert(0, sys.argv[1])
import main

assert main.Plugin is not None
from nightjar_decky._compat import shlex_join

joined = shlex_join(["flatpak", "run", "--host=My PC", "it's", ""])
assert joined == "flatpak run '--host=My PC' 'it'\"'\"'s' ''", joined
print("compat-ok")
"""


class CompatTests(unittest.TestCase):
    def test_the_plugin_loads_without_the_modules_decky_lacks(self) -> None:
        plugin = str(Path(__file__).resolve().parents[1])
        res = subprocess.run([sys.executable, "-c", SCRIPT, plugin], capture_output=True, text=True, timeout=60)
        self.assertEqual(res.returncode, 0, f"stdout:\n{res.stdout}\nstderr:\n{res.stderr}")
        self.assertIn("compat-ok", res.stdout)


if __name__ == "__main__":
    unittest.main()
