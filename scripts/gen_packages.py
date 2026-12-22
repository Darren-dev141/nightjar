#!/usr/bin/env python3
"""Writes Nightjar's package descriptions from a release's own SHA256SUMS file.

  gen_packages.py --version 8.0.1 --sha256sums SHA256SUMS-8.0.1.txt --out packages

Makes winget, Scoop, Chocolatey and nixpkgs files and an Obtainium link. It only writes files:
packaging/README.md says who submits them where. rust/release/packages.py does the same for the
Rubylight host and shares this module's writers.
"""

from __future__ import annotations

import argparse
import base64
import json
import re
from datetime import date
from pathlib import Path
from urllib.parse import quote

from gen_homebrew_cask import _iter_sha256sums, validate_sha256

PACKAGING = Path(__file__).resolve().parent.parent / "packaging"
REPOSITORY = "https://github.com/RamazanKara/nightjar"
STABLE = re.compile(r"[0-9]+\.[0-9]+\.[0-9]+")
PLACEHOLDER = re.compile(r"@[A-Z][A-Z0-9_]*@")
# What microsoft/winget-pkgs asks for in its pull request template.
WINGET_SCHEMA = "1.28.0"
SUMMARY = "Moonlight-protocol game-streaming client"
DESCRIPTION = (
    "Nightjar plays games from a PC that runs Rubylight, Sunshine, Apollo or another "
    "Moonlight-compatible host, with hardware decoding, HDR, variable refresh rate, controllers, "
    "keyboard and mouse."
)
TAGS = ["game-streaming", "moonlight", "sunshine", "remote-play", "hdr"]
# AppId in protocol/desktop/packaging/windows/nightjar.iss.
WINDOWS_PRODUCT = "{6A3C8F12-5E7B-4D2A-9C41-7B0E8D3F2A65}_is1"


class Release:
    """One stable release: its version and the checksums it published."""

    def __init__(self, version: str, digests: dict[str, str], repository: str):
        if not STABLE.fullmatch(version):
            raise ValueError(f"packages are made for stable releases only, not {version!r}")
        self.version = version
        self.digests = digests
        self.repository = repository

    @classmethod
    def read(cls, version: str, sums: Path, repository: str) -> Release:
        return cls(version, _iter_sha256sums(sums), repository)

    def sha256(self, name: str) -> str:
        if name not in self.digests:
            raise ValueError(f"the release's checksums do not list {name}")
        return validate_sha256(self.digests[name], name)

    def url(self, name: str) -> str:
        return f"{self.repository}/releases/download/v{self.version}/{name}"


def yaml(value, indent: int = 0) -> str:
    """The YAML subset winget manifests need. Strings are quoted, so none is read as a number."""
    pad = "  " * indent
    lines = []
    if isinstance(value, dict):
        for key, item in value.items():
            if isinstance(item, (dict, list)):
                lines.append(f"{pad}{key}:\n{yaml(item, indent + 1 if isinstance(item, dict) else indent)}")
            else:
                lines.append(f"{pad}{key}: {json.dumps(item, ensure_ascii=False)}\n")
    else:
        for item in value:
            if isinstance(item, dict):
                body = yaml(item, indent + 1)
                lines.append(f"{pad}- {body[len(pad) + 2:]}")
            else:
                lines.append(f"{pad}- {json.dumps(item, ensure_ascii=False)}\n")
    return "".join(lines)


def winget(identifier: str, version: str, installer: dict, locale: dict) -> dict[str, str]:
    """The three files of a winget-pkgs version folder, by path in that repository."""
    publisher, name = identifier.split(".", 1)
    folder = f"winget/manifests/{publisher[0].lower()}/{publisher}/{name}/{version}/{identifier}"
    head = {"PackageIdentifier": identifier, "PackageVersion": version}
    parts = {
        ".installer.yaml": ("installer", installer),
        ".locale.en-US.yaml": ("defaultLocale", {"PackageLocale": "en-US", **locale}),
        ".yaml": ("version", {"DefaultLocale": "en-US"}),
    }
    files = {}
    for suffix, (kind, body) in parts.items():
        text = yaml({**head, **body, "ManifestType": kind, "ManifestVersion": WINGET_SCHEMA})
        schema = f"https://aka.ms/winget-manifest.{kind}.{WINGET_SCHEMA}.schema.json"
        files[folder + suffix] = f"# yaml-language-server: $schema={schema}\n{text}"
    return files


def fill(template: Path, values: dict[str, str]) -> str:
    text = template.read_text(encoding="utf-8")
    for key, value in values.items():
        text = text.replace(f"@{key}@", value)
    left = PLACEHOLDER.search(text)
    if left:
        raise ValueError(f"{template.name}: nothing fills in {left.group()}")
    return text


def folder(templates: Path, target: str, values: dict[str, str]) -> dict[str, str]:
    """Every *.in file below `templates`, filled in."""
    return {
        f"{target}/{path.relative_to(templates).as_posix().removesuffix('.in')}": fill(path, values)
        for path in sorted(templates.rglob("*.in"))
    }


def scoop(manifest: dict) -> str:
    return json.dumps(manifest, indent=4, ensure_ascii=False) + "\n"


def write(files: dict[str, str], out: Path) -> None:
    for name, text in files.items():
        path = out / name
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(text, encoding="utf-8", newline="\n")
        print(f"Wrote {path}")


def nightjar(release: Release, released: str) -> dict[str, str]:
    version = release.version
    desktop = f"nightjar-desktop-{version}"
    setups = {"x64": f"{desktop}-windows-x86_64-setup.exe", "arm64": f"{desktop}-windows-arm64-setup.exe"}
    zips = {"64bit": f"{desktop}-windows-x86_64.zip", "arm64": f"{desktop}-windows-arm64.zip"}
    archives = {arch: f"{desktop}-linux-{arch}.tar.gz" for arch in ("x86_64", "aarch64")}

    files = winget(
        "RamazanKara.Nightjar",
        version,
        {
            "MinimumOSVersion": "10.0.0.0",
            "InstallerType": "inno",
            "Scope": "user",
            "InstallModes": ["interactive", "silent", "silentWithProgress"],
            # Setup keeps the word, so Nightjar can name the command that updates it.
            "InstallerSwitches": {"Custom": "/INSTALLEDBY=winget"},
            "UpgradeBehavior": "install",
            "Protocols": ["rubylight"],
            "ProductCode": WINDOWS_PRODUCT,
            "ReleaseDate": released,
            "Installers": [
                {
                    "Architecture": arch,
                    "InstallerUrl": release.url(name),
                    "InstallerSha256": release.sha256(name).upper(),
                }
                for arch, name in setups.items()
            ],
        },
        {
            "Publisher": "RamazanKara",
            "PublisherUrl": "https://github.com/RamazanKara",
            "PublisherSupportUrl": f"{REPOSITORY}/issues",
            "PackageName": "Nightjar",
            "PackageUrl": REPOSITORY,
            "License": "GPL-3.0-only",
            "LicenseUrl": f"{REPOSITORY}/blob/v{version}/LICENSE.txt",
            "ShortDescription": SUMMARY,
            "Description": DESCRIPTION,
            "Moniker": "nightjar",
            "Tags": TAGS,
            "ReleaseNotesUrl": f"{REPOSITORY}/releases/tag/v{version}",
        },
    )
    files["scoop/nightjar.json"] = scoop(
        {
            "version": version,
            "description": SUMMARY,
            "homepage": REPOSITORY,
            "license": "GPL-3.0-only",
            "notes": "Settings and paired PCs are in %APPDATA%\\Nightjar. Pairing links from a browser need the installer.",
            "architecture": {
                arch: {"url": release.url(name), "hash": release.sha256(name)} for arch, name in zips.items()
            },
            "bin": "nightjar.exe",
            "shortcuts": [["nightjar.exe", "Nightjar"]],
            "checkver": "github",
            "autoupdate": {
                "architecture": {
                    arch: {"url": release.url(name).replace(version, "$version")} for arch, name in zips.items()
                },
                "hash": {"url": "$baseurl/SHA256SUMS-$version.txt"},
            },
        }
    )
    files |= folder(
        PACKAGING / "chocolatey",
        "chocolatey/nightjar",
        {
            "VERSION": version,
            "SUMMARY": SUMMARY,
            "DESCRIPTION": DESCRIPTION,
            "TAGS": " ".join(TAGS),
            "URL_X64": release.url(setups["x64"]),
            "SHA256_X64": release.sha256(setups["x64"]),
            "URL_ARM64": release.url(setups["arm64"]),
            "SHA256_ARM64": release.sha256(setups["arm64"]),
        },
    )
    # A release may go out without its ARM64 Linux packages (release.yml). Only nixpkgs waits then.
    if archives["aarch64"] in release.digests:
        files |= folder(
            PACKAGING / "nix",
            "nixpkgs/pkgs/by-name/ni/nightjar-desktop",
            {
                "VERSION": version,
                **{
                    f"HASH_{arch.upper()}": "sha256-"
                    + base64.b64encode(bytes.fromhex(release.sha256(name))).decode()
                    for arch, name in archives.items()
                },
            },
        )
    else:
        print(f"::warning::no nixpkgs file: the release has no {archives['aarch64']}")
    # A release carries the same APK under two names; without the filter Obtainium asks for one.
    release.sha256("nightjar.apk")
    app = {
        "id": "com.butterpollo.client",
        "url": REPOSITORY,
        "author": "RamazanKara",
        "name": "Nightjar",
        "additionalSettings": json.dumps({"apkFilterRegEx": r"^nightjar\.apk$"}),
    }
    link = quote(json.dumps(app, separators=(",", ":")), safe="")
    files["obtainium/link.txt"] = f"obtainium://app/{link}\n"
    return files


def arguments(description: str) -> argparse.Namespace:
    parser = argparse.ArgumentParser(description=description)
    parser.add_argument("--version", required=True, help="stable release version, without the leading v")
    parser.add_argument("--sha256sums", required=True, type=Path, help="the release's SHA256SUMS file")
    parser.add_argument("--date", type=date.fromisoformat, default=date.today(), help="release date (YYYY-MM-DD)")
    parser.add_argument("--out", required=True, type=Path, help="folder to write into")
    return parser.parse_args()


def main() -> None:
    args = arguments(__doc__.splitlines()[0])
    release = Release.read(args.version, args.sha256sums, REPOSITORY)
    write(nightjar(release, args.date.isoformat()), args.out)


if __name__ == "__main__":
    main()
