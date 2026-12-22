#!/usr/bin/env python3
"""A stand-in for the installed Nightjar: answers `nightjar json` as docs/json-interface.md says.

`FAKE_NIGHTJAR` names a folder; every command line it gets is appended to `calls` in there.
"""

import json
import os
import sys
import time
from pathlib import Path

HOSTS = [
    {"id": "u1", "name": "Gaming PC", "state": "playing", "can_wake": True,
     "running": {"id": 7, "uuid": "app-7", "name": "Hades II"}},
    {"id": "u2", "name": "Den", "state": "away", "can_wake": True, "running": None},
]


def say(**fields):
    ok = "error" not in fields
    print(json.dumps({"interface": 1, "nightjar": "8.0.2", "ok": ok, **fields}), flush=True)
    return 0 if ok else 1


def main(args):
    folder = Path(os.environ["FAKE_NIGHTJAR"])
    with (folder / "calls").open("a", encoding="utf-8") as calls:
        calls.write(json.dumps(args) + "\n")
    print("nightjar: a line for the log", file=sys.stderr)
    if args == ["--version"]:
        print("Nightjar 8.0.2")
        return 0
    if args[:1] != ["json"] or os.environ.get("FAKE_OLD"):
        print("nightjar: unknown argument json", file=sys.stderr)
        return 64
    match args[1:]:
        case ["hosts"]:
            return say(hosts=HOSTS)
        case ["games", "u1", *_]:
            cover = folder / "7.img"
            cover.write_bytes(b"\x89PNG picture")
            game = {"id": 7, "uuid": "app-7", "name": "Hades II", "running": True, "favourite": False,
                    "hidden": False, "last_played": None, "cover": str(cover)}
            return say(host="u1", live=True, games=[game, {**game, "id": 8, "uuid": "", "name": "Eight", "cover": None}])
        case ["state", *watch]:
            for second in range(600 if watch else 1):
                live = {"shown_fps": 60.0 + second // 2}
                say(open=True, starting=False, stream={"host": "u1", "game": "app-7", "game_id": 7, "game_name": "Hades II", "live": live})
                if watch:
                    time.sleep(0.02)
            return 0
        case ["settings", *change]:
            return say(settings={"width": 0, "height": 0, "native_scale": 100, "fps": 90, "bitrate_kbps": 0, "hdr": True}, change=change)
        case ["quit", "u1", game] if game not in ("app-7", "7"):
            return say(error={"code": "other_game", "message": "another game runs now; nothing was quit"})
        case ["wake" | "disconnect" | "quit", *_]:
            return say()
        case [_, host, *_]:
            return say(error={"code": "no_such_host", "message": f"no saved PC is named {host}"})
    return 64


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
