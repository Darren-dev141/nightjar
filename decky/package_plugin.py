#!/usr/bin/env python3
"""Packs the built Decky plugin as nightjar-decky.zip, the file Decky Loader and DeckyHub install.

Usage: package_plugin.py [--version 8.0.2] [--out <dir>]   (after `npm ci` and `npm run build`)

Decky's "Install Plugin from URL" wants exactly one top folder with plugin.json in it, and reads
the version from package.json. DeckyHub also compares that version with the release tag, so the
version is Nightjar's own (versionName in app/build.gradle), written into the packed package.json.
Files are stored in a fixed order with fixed times and modes, not compressed, so the same sources
give the same bytes on every PC.
"""

import argparse
import json
import re
import zipfile
from pathlib import Path

DECKY = Path(__file__).resolve().parent
ASSET = "nightjar-decky.zip"
# Also the name of Decky's settings folder for the plugin: renaming it loses the saved shortcut.
FOLDER = "Nightjar"
# npm packages whose code or artwork ends up in dist/index.js. @decky/ui comes from Decky itself.
BUNDLED = ("@decky/api", "react-icons")


def nightjar_version(gradle: Path) -> str:
    match = re.search(r'^\s*versionName\s+"([^"]+)"', gradle.read_text(encoding="utf-8"), re.MULTILINE)
    if not match:
        raise RuntimeError(f"no versionName in {gradle}")
    return match.group(1)


def third_party(modules: Path) -> bytes:
    parts = ["dist/index.js contains code or icons from these packages.\n"]
    for name in BUNDLED:
        package = modules / name
        meta = json.loads((package / "package.json").read_text(encoding="utf-8"))
        text = (package / "LICENSE").read_text(encoding="utf-8").strip()
        parts.append(f"\n{'=' * 72}\n{name} {meta['version']} ({meta['license']})\n{'=' * 72}\n\n{text}\n")
    return "".join(parts).encode("utf-8")


def plugin_files(source: Path, version: str) -> dict[str, bytes]:
    """The plugin folder's content by path. A missing file stops the packaging."""
    package = json.loads((source / "package.json").read_text(encoding="utf-8"))
    package["version"] = version
    files = {
        "LICENSE": (source.parent / "LICENSE.txt").read_bytes(),
        "THIRD_PARTY_LICENSES.txt": third_party(source / "node_modules"),
        "package.json": (json.dumps(package, indent=2, ensure_ascii=False) + "\n").encode("utf-8"),
    }
    for name in ("README.md", "main.py", "plugin.json", "dist/index.js"):
        files[name] = (source / name).read_bytes()
    for path in (source / "py_modules/nightjar_decky").glob("*.py"):
        files[path.relative_to(source).as_posix()] = path.read_bytes()
    return files


def write_zip(files: dict[str, bytes], out: Path) -> None:
    out.parent.mkdir(parents=True, exist_ok=True)
    with zipfile.ZipFile(out, "w", zipfile.ZIP_STORED) as archive:
        for name in sorted(files):
            info = zipfile.ZipInfo(f"{FOLDER}/{name}", (2010, 1, 1, 0, 0, 0))
            info.create_system = 3
            info.external_attr = 0o100644 << 16
            archive.writestr(info, files[name])


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--version", help="default: versionName in app/build.gradle")
    parser.add_argument("--out", type=Path, default=DECKY / "out")
    args = parser.parse_args()
    version = args.version or nightjar_version(DECKY.parent / "app/build.gradle")
    out = args.out / ASSET
    write_zip(plugin_files(DECKY, version), out)
    print(f"{out} ({version}, {out.stat().st_size} bytes)")


if __name__ == "__main__":
    main()
