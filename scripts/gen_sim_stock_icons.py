"""Draw the simulator's stand-ins for the two stock bubbles a theme can't change:
Welcome Park and PS Store (Assets/SimIcons/*.png).

Original artwork, drawn here from simple shapes so the app ships none of Sony's:
they only echo the console's look (Welcome Park: orange "123" with a pointing
hand; PS Store: a blue shopping bag with an orange handle; the PlayStation
button symbols are left off). The simulator wraps them onto its glossy sphere.

    python scripts/gen_sim_stock_icons.py              # -> <temp>/vta_sim_icons
    python scripts/gen_sim_stock_icons.py --overwrite  # replace the shipped files
"""
import os
import sys
import tempfile

from PIL import Image, ImageDraw, ImageFilter, ImageFont

S = 512  # drawn large, saved at 256
SHIPPED = os.path.join(os.path.dirname(__file__), "..", "Assets", "SimIcons")
OUT = SHIPPED if "--overwrite" in sys.argv[1:] else os.path.join(tempfile.gettempdir(), "vta_sim_icons")

ORANGE = (243, 146, 38)
ORANGE_DARK = (214, 110, 18)
WHITE_BG = [(252, 253, 255), (226, 232, 240)]


def base():
    """A soft white disc background (the sphere adds the gloss)."""
    img = Image.new("RGBA", (S, S))
    d = ImageDraw.Draw(img)
    for y in range(S):
        k = y / (S - 1)
        c = tuple(int(WHITE_BG[0][i] + (WHITE_BG[1][i] - WHITE_BG[0][i]) * k) for i in range(3))
        d.line([(0, y), (S, y)], fill=c + (255,))
    return img


def font(size):
    for name in ("arialbd.ttf", "Arial Bold.ttf", "DejaVuSans-Bold.ttf"):
        try:
            return ImageFont.truetype(name, size)
        except OSError:
            pass
    return ImageFont.load_default()


def shadow_under(img, shape, offset=(0, 8), blur=10, alpha=70):
    """A soft drop shadow for `shape` (an L mask), composited under it."""
    sh = Image.new("RGBA", img.size, (0, 0, 0, 0))
    sh.putalpha(shape.point(lambda v: v * alpha // 255))
    sh = sh.filter(ImageFilter.GaussianBlur(blur))
    img.alpha_composite(sh, offset)


def welcome_park():
    img = base()
    # "1 2 3" across the top, in orange with a darker rim.
    f = font(124)
    text = Image.new("L", (S, S), 0)
    td = ImageDraw.Draw(text)
    for ch, x in (("1", 150), ("2", 262), ("3", 374)):
        w = td.textlength(ch, font=f)
        td.text((x - w / 2, 64), ch, font=f, fill=255)
    rim = text.filter(ImageFilter.MaxFilter(9))
    img.paste(ORANGE_DARK + (255,), (0, 0), rim)
    img.paste(ORANGE + (255,), (0, 0), text)

    # Tap ripples round the fingertip, under the "1".
    ripples = Image.new("RGBA", (S, S), (0, 0, 0, 0))
    d = ImageDraw.Draw(ripples)
    tip = (158, 196)
    for r, a in ((46, 170), (70, 110)):
        d.arc([tip[0] - r, tip[1] - r, tip[0] + r, tip[1] + r], 200, 340, fill=ORANGE + (a,), width=9)
    img.alpha_composite(ripples)

    # A pointing hand: index finger up, the other fingers folded, thumb out.
    hand = Image.new("L", (S, S), 0)
    h = ImageDraw.Draw(hand)
    h.rounded_rectangle([118, 196, 198, 420], radius=40, fill=255)        # index finger
    h.rounded_rectangle([96, 320, 372, 560], radius=80, fill=255)         # palm
    for x, y in ((202, 306), (268, 322), (326, 348)):                      # folded fingers
        h.rounded_rectangle([x, y, x + 74, y + 112], radius=37, fill=255)
    h.polygon([(100, 410), (16, 352), (2, 392), (92, 482)], fill=255)     # thumb
    h.ellipse([-2, 344, 58, 404], fill=255)
    hand = hand.filter(ImageFilter.GaussianBlur(1.2))
    shadow_under(img, hand)
    edge = hand.filter(ImageFilter.MaxFilter(11))
    img.paste(ORANGE_DARK + (255,), (0, 0), edge)
    img.paste(ORANGE + (255,), (0, 0), hand)
    # Knuckle creases and a nail, for shape.
    d = ImageDraw.Draw(img)
    for x in (268, 326):
        d.line([(x + 2, 336), (x + 2, 410)], fill=ORANGE_DARK + (255,), width=7)
    d.rounded_rectangle([136, 210, 180, 256], radius=18, fill=(250, 196, 120, 255))
    return img


def ps_store():
    img = base()
    # The orange handle: a thick arch over the bag.
    handle = Image.new("L", (S, S), 0)
    hd = ImageDraw.Draw(handle)
    hd.arc([176, 40, 336, 230], 180, 360, fill=255, width=30)
    hd.rectangle([176, 132, 206, 170], fill=255)
    hd.rectangle([306, 132, 336, 170], fill=255)
    img.paste(ORANGE_DARK + (255,), (0, 0), handle.filter(ImageFilter.MaxFilter(7)))
    img.paste(ORANGE + (255,), (0, 0), handle)

    # The bag: a slightly flared blue body, darker toward the bottom.
    bag = Image.new("L", (S, S), 0)
    ImageDraw.Draw(bag).rounded_rectangle([58, 150, 454, 560], radius=30, fill=255)
    shadow_under(img, bag, offset=(0, 10), blur=12, alpha=60)
    body = Image.new("RGBA", (S, S))
    bd = ImageDraw.Draw(body)
    for y in range(S):
        k = min(1.0, max(0.0, (y - 150) / 320))
        c = (int(46 + (10 - 46) * k), int(132 + (70 - 132) * k), int(232 + (170 - 232) * k))
        bd.line([(0, y), (S, y)], fill=c + (255,))
    img.paste(body, (0, 0), bag)
    d = ImageDraw.Draw(img)
    # The top fold, a light edge, and the handle's rivets.
    d.rectangle([58, 150, 454, 176], fill=(30, 104, 210, 255))
    d.line([(62, 180), (450, 180)], fill=(120, 182, 245, 255), width=3)
    for x in (191, 321):
        d.ellipse([x - 12, 188, x + 12, 212], fill=(255, 255, 255, 230))

    # A white outlined star on the front (not the PlayStation symbols).
    import math
    cx, cy, ro, ri = 256, 346, 104, 45
    pts = [(cx + (ro if i % 2 == 0 else ri) * math.sin(math.pi * i / 5), cy - (ro if i % 2 == 0 else ri) * math.cos(math.pi * i / 5)) for i in range(10)]
    d.line(pts + [pts[0]], fill=(255, 255, 255, 255), width=14, joint="curve")
    return img


if __name__ == "__main__":
    os.makedirs(OUT, exist_ok=True)
    for name, fn in (("welcome_park.png", welcome_park), ("ps_store.png", ps_store)):
        fn().resize((256, 256), Image.LANCZOS).save(os.path.join(OUT, name))
    print("wrote", os.path.abspath(OUT))
