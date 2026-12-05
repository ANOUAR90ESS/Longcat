"""Draws the Google Play listing's graphics into store/graphics:

    python3 store/make_graphics.py

  - icon-512.png: the app icon Play shows, 512 x 512, full bleed (Play
    rounds the corners itself), the launcher icon's gradient and mark
    (assets/longcut_icon.py);
  - feature-graphic.png: the banner over the listing, 1024 x 500, the mark
    and the name on the same gradient.
"""
import pathlib
from PIL import Image, ImageDraw

HERE = pathlib.Path(__file__).resolve().parent
OUT = HERE / "graphics"
FONTS = HERE.parent / "src/crates/concat-text/fonts"
TOP, MID, BOT = (38, 24, 92), (112, 56, 240), (255, 92, 122)


def lerp(a, b, t):
    t = max(0.0, min(1.0, t))
    return tuple(round(a[i] + (b[i] - a[i]) * t) for i in range(3))


def gradient(w, h):
    """The icon's gradient, from deep violet at the top left to coral."""
    img = Image.new("RGB", (w, h))
    px = img.load()
    for y in range(h):
        for x in range(w):
            t = (x / w) * 0.35 + (y / h) * 0.65
            px[x, y] = lerp(TOP, MID, t / 0.55) if t < 0.55 else lerp(MID, BOT, (t - 0.55) / 0.45)
    return img


def mark(draw, x0, y0, size):
    """The mark, as the launcher icon draws it on 1024: an L whose foot is
    the timeline, and three clips above it, each longer than the one
    above. Drawn into the square at (x0, y0) of side `size`."""
    k = size / 1024
    def box(a, b, c, d, r, fill):
        draw.rounded_rectangle([x0 + a * k, y0 + b * k, x0 + c * k, y0 + d * k], radius=r * k, fill=fill)
    white, clip = (255, 255, 255, 255), (255, 255, 255, 200)
    box(240, 220, 360, 800, 60, white)
    box(240, 680, 800, 800, 60, white)
    box(420, 240, 610, 320, 40, clip)
    box(420, 380, 700, 460, 40, clip)
    box(420, 520, 800, 600, 40, clip)


def icon():
    big = gradient(1024, 1024).convert("RGBA")
    mark(ImageDraw.Draw(big, "RGBA"), 0, 0, 1024)
    big.resize((512, 512), Image.LANCZOS).save(OUT / "icon-512.png")


def feature():
    from PIL import ImageFont
    w, h = 1024, 500
    img = gradient(w, h).convert("RGBA")
    d = ImageDraw.Draw(img, "RGBA")
    mark(d, 40, 40, 420)
    title = ImageFont.truetype(str(FONTS / "HankenGrotesk-Bold.ttf"), 112)
    line = ImageFont.truetype(str(FONTS / "HankenGrotesk-SemiBold.ttf"), 38)
    d.text((470, 120), "LongCut", font=title, fill=(255, 255, 255, 255))
    d.text((476, 265), "Your idea, a finished video.", font=line, fill=(255, 255, 255, 235))
    d.text((476, 318), "Script · voice · pictures · edit", font=line, fill=(255, 255, 255, 190))
    img.convert("RGB").save(OUT / "feature-graphic.png")


if __name__ == "__main__":
    OUT.mkdir(exist_ok=True)
    icon()
    feature()
    print("store/graphics: icon-512.png, feature-graphic.png")
