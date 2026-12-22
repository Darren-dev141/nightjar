"""``shlex.join`` for Decky's frozen plugin Python.

Decky Loader runs plugin backends on its own PyInstaller Python, which does not include
``shlex`` (nightjar#340). Use the real module when it exists.
"""

from __future__ import annotations

import re

try:
    from shlex import join as shlex_join
except ImportError:  # Decky's frozen Python has no shlex.
    _UNSAFE_RE = re.compile(r"[^\w@%+=:,./-]", re.ASCII)

    def _quote(arg: str) -> str:
        if not arg:
            return "''"
        if _UNSAFE_RE.search(arg) is None:
            return arg
        return "'" + arg.replace("'", "'\"'\"'") + "'"

    def shlex_join(args) -> str:  # type: ignore[no-untyped-def]
        return " ".join(_quote(str(arg)) for arg in args)
