#!/usr/bin/env python3
"""Render the Android TV banner for Google Play in the launcher icon's look.

    python scripts/demo/brand.py [--out DIR]

writes fastlane .../images/tvBanner.png (1280x720): the mark and the wordmark only, so it still reads at the size of
a launcher tile. pictures.py makes the store's header and the wide banner, social-card.mjs the website's link preview.
"""
import argparse
import os

from trailer import CREAM, REPO, Background, blit, glow, mark, text_img

TARGET = os.path.join(REPO, "fastlane", "metadata", "android", "en-US", "images", "tvBanner.png")


def tv_banner():
    W, H = 1280, 720
    cv = Background(W, H, noise=False).render((0.5, 0.5))
    ms, size, gap = 250, 184, 52
    word = text_img("Nightjar", size, CREAM)
    x = (W - ms - gap - word.size[0]) / 2
    y = (H - ms) / 2
    blit(cv, glow(ms * 4, ms * 4, 0.10), x + ms / 2 - ms * 2, y + ms / 2 - ms * 2)
    blit(cv, mark(ms), x, y)
    blit(cv, word, x + ms + gap, y + ms / 2 - word.size[1] / 2 - size * 0.12)
    return cv


def main():
    ap = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    ap.add_argument("--out", help="write it here instead of its place in the repository")
    a = ap.parse_args()
    path = os.path.join(a.out, os.path.basename(TARGET)) if a.out else TARGET
    tv_banner().convert("RGB").save(path, optimize=True)
    print(path)


if __name__ == "__main__":
    main()
