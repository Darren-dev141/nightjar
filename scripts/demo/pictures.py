#!/usr/bin/env python3
"""Builds every picture of the app in the README and on both websites from one folder of screenshots.

    python scripts/demo/pictures.py <screenshots> [readme] [guides] [site] [showcase] [film] [--partial]

<screenshots> and the folders in it hold what the apps' own tests draw, without a device or a PC: the demo library on
the real screens. Android's are `DesignShotsTest` and `OverlayShotsTest`, the desktop's `scene_screenshots`,
`work_screenshots`, `radial_wheel_screenshots`, `pc_keyboard_visual_check_screenshots` and
`mcp_takeover_screenshots`. A picture here names its screenshot; `--list` prints all of them. A missing one stops the
run before anything is written, `--partial` builds the rest.

    docs/assets/readme/   the READMEs of Nightjar and Rubylight, Rubylight's website, the stores and the trailer
    docs/assets/shots/    the guides
    site/assets/app/      Nightjar's website; `node scripts/demo/social-card.mjs` afterwards takes its card from it

PICTURES_OUT names another folder to write below, for a trial. What shows simulated figures gets a DEMO mark.
The film is a desktop scene saved frame by frame (`film` in scenes.txt), as tour-0000.png and on. Needs Pillow, and
FFmpeg for the film.
"""
import json
import os
import subprocess
import sys
from pathlib import Path

from PIL import Image, ImageDraw, ImageFilter, ImageFont

ROOT = Path(__file__).resolve().parents[2]
OUT = Path(os.environ.get('PICTURES_OUT', ROOT)).resolve()
README = OUT / 'docs/assets/readme'
GUIDES = OUT / 'docs/assets/shots'
SITE = OUT / 'site/assets/app'
BACKDROP = ROOT / 'app/src/debug/assets/demo/wide/2.jpg'
FONT = ROOT / 'site/assets/Figtree-700.ttf'
TOKENS = json.loads((ROOT / 'design/tokens.json').read_text(encoding='utf-8'))

DESKTOP, WIDE, PHONE = (1600, 1000), (1600, 900), (824, 1830)
FRAME_RATE = 20

# The README's name of a picture, the scene it comes from, its size, and whether its figures are simulated.
# `-light` is the same screen by day. Whatever stands over a stream is dark in every theme.
README_PICTURES = [
    ('desktop-home', 'desktop-home', DESKTOP, False),
    ('desktop-game', 'desktop-game', DESKTOP, False),
    ('desktop-game-light', 'desktop-game-light', DESKTOP, False),
    ('desktop-pcs', 'desktop-pcs', DESKTOP, False),
    ('desktop-pcs-light', 'desktop-pcs-light', DESKTOP, False),
    ('desktop-settings', 'desktop-settings', DESKTOP, False),
    ('desktop-settings-light', 'desktop-settings-light', DESKTOP, False),
    ('desktop-controls', 'desktop-controls', DESKTOP, False),
    ('desktop-controls-light', 'desktop-controls-light', DESKTOP, False),
    ('desktop-work', 'state-active', DESKTOP, False),
    ('desktop-work-light', 'day-active', DESKTOP, False),
    ('desktop-center', 'desktop-center', DESKTOP, True),
    ('desktop-radial-wheel', 'radial-wheel-night-selected', WIDE, False),
    ('desktop-pc-keyboard', 'pc-keyboard-check-dark-gamepad', WIDE, False),
    ('desktop-mcp-active', 'desktop-mcp-active-dark', WIDE, True),
    ('phone-home', 'phone-home', PHONE, False),
    ('phone-game', 'phone-game', PHONE, False),
    ('phone-settings', 'phone-settings', PHONE, False),
    ('phone-center', 'cc-quick-phone-dark-en-1-game', PHONE, True),
    ('tablet-home', 'tablet-home', DESKTOP, False),
    ('handheld-home', 'handheld-home', WIDE, False),
    ('handheld-light', 'handheld-home-light', WIDE, False),
    ('tv-home', 'tv-home', WIDE, False),
    ('control-center', 'cc-picture-handheld-dark-en-1-game', WIDE, True),
]


GUIDE_PICTURES = [
    ('tv-game-page', 'tv-game-page', WIDE, False),
    ('tv-home-stores', 'tv-home-stores-2', WIDE, False),
    ('tv-away-from-home', 'tv-away-from-home', WIDE, False),
    ('session-and-graphics', 'session-night', (1600, 1250), True),
    ('desktop-files', 'desktop-files', DESKTOP, False),
    ('desktop-help', 'desktop-help', DESKTOP, False),
]


def site_pictures():
    """Nightjar's website shows its pictures in its two languages."""
    for language in ('en', 'de'):
        end = '' if language == 'en' else '-de'
        for look, day in (('', ''), ('-light', '-day')):
            yield f'desktop{day}-{language}', f'desktop-home{look}{end}', (1920, 1200), False
            yield f'phone{day}-{language}', f'phone-home{look}{end}', PHONE, False
            yield f'pcs{day}-{language}', f'phone-pcs{look}{end}', PHONE, False
        yield f'stream-{language}', f'desktop-center{end}', DESKTOP, True
        yield f'stream-phone-{language}', f'cc-quick-phone-dark-{language}-1-game', PHONE, True


# The README's first picture, in both themes: Home on a computer and on a phone.
SHOWCASE = {'showcase': ('desktop-home', 'phone-home'), 'showcase-light': ('desktop-home-light', 'phone-home-light')}


def colour(name):
    return TOKENS[name][:7]


def cover_crop(image, size, at=(0.5, 0.42)):
    """Fills `size` with the image, cropped around `at`."""
    scale = max(size[0] / image.width, size[1] / image.height)
    image = image.resize((round(image.width * scale), round(image.height * scale)), Image.LANCZOS)
    left, top = round((image.width - size[0]) * at[0]), round((image.height - size[1]) * at[1])
    return image.crop((left, top, left + size[0], top + size[1]))


def rounded(size, radius):
    """An antialiased rounded rectangle, as a mask."""
    mask = Image.new('L', (size[0] * 4, size[1] * 4), 0)
    ImageDraw.Draw(mask).rounded_rectangle((0, 0, size[0] * 4 - 1, size[1] * 4 - 1), radius=radius * 4, fill=255)
    return mask.resize(size, Image.LANCZOS)


def place(canvas, picture, at, radius, bezel, edge):
    """A screen with a black bezel, a line around it in the colour `edge` and a soft shadow."""
    outer = (picture.width + 2 * bezel, picture.height + 2 * bezel)
    x, y = at
    shadow = Image.new('L', canvas.size, 0)
    shadow.paste(rounded(outer, radius + bezel), (x, y + 18))
    canvas.paste('#000000', (0, 0), shadow.filter(ImageFilter.GaussianBlur(28)).point(lambda value: value * 7 // 10))
    canvas.paste(edge, (x - 1, y - 1), rounded((outer[0] + 2, outer[1] + 2), radius + bezel + 1))
    canvas.paste('#000000', (x, y), rounded(outer, radius + bezel))
    canvas.paste(picture, (x + bezel, y + bezel), rounded(picture.size, radius))


def demo_mark(image, at, fill, ink, scale=1):
    """Says that a picture shows simulated figures."""
    width, height = round(118 * scale), round(44 * scale)
    image.paste(fill, at, rounded((width, height), height // 2))
    ImageDraw.Draw(image).text((at[0] + width / 2, at[1] + height / 2 + 1), 'DEMO',
                               font=ImageFont.truetype(str(FONT), round(22 * scale)), fill=ink, anchor='mm')


def save(image, target, quality=88):
    target.parent.mkdir(parents=True, exist_ok=True)
    image.save(target, 'WEBP', quality=quality, method=6)
    print(f'{target.relative_to(OUT)}  {image.width}x{image.height}  {round(target.stat().st_size / 1000)} KB')


def picture(shot, size, demo, line):
    """A screenshot at its size. It may be a little narrower or lower than that, never of another shape."""
    image = Image.open(shot).convert('RGB')
    if abs(image.width / image.height - size[0] / size[1]) > 0.02 * size[0] / size[1]:
        sys.exit(f'{shot.name} is {image.width}x{image.height}, not of the shape {size[0]}x{size[1]}')
    image = image.resize(size, Image.LANCZOS)
    if demo:
        demo_mark(image, (32, 32), colour('color.surface'), colour('color.label'))
    if line:
        ImageDraw.Draw(image).rectangle((0, 0, size[0] - 1, size[1] - 1), outline=line)
    return image


def showcase(name, computer, phone):
    light = name.endswith('-light')
    size = (1800, 1000)
    canvas = cover_crop(Image.open(BACKDROP).convert('RGB'), size).filter(ImageFilter.GaussianBlur(26))
    canvas = Image.blend(canvas, Image.new('RGB', size, colour('day.color.canvas' if light else 'color.canvas')), .62 if light else .34)
    edge = colour('day.tint.separator' if light else 'color.surfaceBright')
    place(canvas, Image.open(computer).convert('RGB').resize((1312, 820), Image.LANCZOS), (78, 78), 16, 12, edge)
    screen = Image.open(phone).convert('RGB')
    place(canvas, screen.resize((330, round(screen.height * 330 / screen.width)), Image.LANCZOS), (1372, 180), 34, 12, edge)
    demo_mark(canvas, (1604, 78), colour('day.color.surface' if light else 'color.surface'),
              colour('day.color.label' if light else 'color.label'))
    save(canvas, README / f'{name}.webp', 90)


def film(frames):
    """The tour through the desktop app."""
    target = README / 'nightjar-tour.mp4'
    target.parent.mkdir(parents=True, exist_ok=True)
    subprocess.run(['ffmpeg', '-hide_banner', '-loglevel', 'error', '-y', '-framerate', str(FRAME_RATE),
                    '-i', str(frames / 'tour-%04d.png'), '-pix_fmt', 'yuv420p', '-c:v', 'libx264', '-preset', 'slow',
                    '-crf', '20', '-movflags', '+faststart', '-an', str(target)], check=True)
    print(f'{target.relative_to(OUT)}  {round(target.stat().st_size / 1000)} KB')


def main():
    arguments = [a for a in sys.argv[1:] if not a.startswith('--')]
    wanted = arguments[1:] or ['readme', 'guides', 'site', 'showcase', 'film']
    jobs = [(README, *row) for row in README_PICTURES if 'readme' in wanted]
    jobs += [(GUIDES, *row) for row in GUIDE_PICTURES if 'guides' in wanted]
    jobs += [(SITE, *row) for row in site_pictures() if 'site' in wanted]
    showcases = SHOWCASE if 'showcase' in wanted else {}
    tour = {'tour-0000'} if 'film' in wanted else set()
    scenes = tour | {row[2] for row in jobs} | {scene for pair in showcases.values() for scene in pair}
    if '--list' in sys.argv:
        print('\n'.join(sorted(scenes)))
        return
    if not arguments:
        sys.exit(__doc__)
    shots = Path(arguments[0])
    found = {path.stem: path for path in sorted(shots.rglob('*.png'))}
    missing = sorted(scenes - set(found))
    if missing:
        print('missing in', shots, '\n  ' + '\n  '.join(missing), file=sys.stderr)
        if '--partial' not in sys.argv:
            sys.exit(1)
    for folder, name, scene, size, demo in jobs:
        if scene in missing:
            continue
        # The websites draw their own frame. A picture on GitHub's page needs a line to end on.
        light = name.endswith('-light')
        line = colour('day.tint.separator' if light else 'color.surfaceHighest') if folder != SITE else None
        save(picture(found[scene], size, demo, line), folder / f'{name}.webp')
    for name, pair in showcases.items():
        if not set(pair) & set(missing):
            showcase(name, *(found[scene] for scene in pair))
    if tour - set(missing):
        film(found['tour-0000'].parent)


if __name__ == '__main__':
    main()
