import io
import sys
import unittest
import xml.etree.ElementTree as ET
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))

try:
    from PIL import Image
except ImportError as missing:
    raise unittest.SkipTest("the icons need Pillow") from missing

import make_icons as icons  # noqa: E402

ANDROID = "{http://schemas.android.com/apk/res/android}"


class CommittedIconsTest(unittest.TestCase):
    def test_android_drawings_follow_the_bird(self):
        for path, text in icons.android_drawings().items():
            self.assertEqual(path.read_text(encoding="utf-8"), text, f"{path.name}: run scripts/make_icons.py")

    def test_every_picture_is_the_bird_on_its_ground(self):
        for path, picture in icons.pictures():
            with self.subTest(path.name), Image.open(path) as committed:
                self.assertEqual((committed.size, committed.mode), (picture.size, picture.mode))
                # Fonts and zlib differ a little between machines: compare what is seen.
                small = [image.convert("RGBa").resize((16, 16), Image.Resampling.BOX).tobytes()
                         for image in (committed, picture)]
                worst = max(abs(a - b) for a, b in zip(*small, strict=True))
                self.assertLessEqual(worst, 6, f"{path}: run scripts/make_icons.py")

    def test_the_windows_icon_holds_each_size(self):
        with Image.open(io.BytesIO((icons.DESKTOP / "nightjar.ico").read_bytes())) as icon:
            self.assertEqual(icon.info["sizes"], {(size, size) for size in icons.ICO_SIZES})

    def test_android_and_the_apple_tv_use_the_same_ground(self):
        colours = ET.parse(icons.RES / "values/brand_colors.xml").getroot()
        named = {colour.get("name"): colour.text for colour in colours}
        self.assertEqual(named["brand_night"], icons.GROUND)
        packager = (icons.ROOT / "protocol/desktop/package-ios.py").read_text(encoding="utf-8")
        red, green, blue = (f"0x{icons.GROUND[at:at + 2]}" for at in (1, 3, 5))
        self.assertIn(f"BACKGROUND_RGB = ({red}, {green}, {blue})", packager)


class SafeZoneTest(unittest.TestCase):
    def test_no_launcher_mask_cuts_the_bird(self):
        for name in ("ic_nightjar_foreground.xml", "ic_nightjar_monochrome.xml"):
            group = ET.parse(icons.RES / "drawable" / name).getroot().find("group")
            unit, left, top = (float(group.get(ANDROID + key)) for key in ("scaleX", "translateX", "translateY"))
            for x, y in icons.OUTLINE:
                self.assertLessEqual(((left + x * unit - 54) ** 2 + (top + y * unit - 54) ** 2) ** 0.5, 33)


class OneColourTest(unittest.TestCase):
    def test_a_covered_face_gives_way(self):
        # The tail's dark fold lies on its bright one.
        self.assertEqual(icons.without_later(6), [(24, 39), (36, 45), (4, 61), (25, 45)])
        self.assertEqual(icons.without_later(1), list(icons.FACES[1][1]))


if __name__ == "__main__":
    unittest.main()
