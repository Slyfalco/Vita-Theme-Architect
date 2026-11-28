"""Draw stand-ins for the console's default (unthemed) app icons.

Original artwork from simple shapes, made to echo the look of the stock icons a
PS Vita shows when a theme doesn't replace them (as recorded on a console),
without copying them and without Sony's marks (no PlayStation logo or button
symbols). Used by the simulator for any icon a theme leaves unset, and by the
AI icon generator as one more built-in example set.

    python scripts/gen_sim_default_icons.py              # -> <temp>/vta_default_icons
    python scripts/gen_sim_default_icons.py --overwrite  # replace the shipped files

Writes Assets/SimIcons/icon_*.png (the simulator) and the same images to
Assets/IconExamples/vita_default/ (the AI generator's example sets).
"""
import json
import math
import os
import shutil
import sys
import tempfile

from PIL import Image, ImageDraw, ImageFilter, ImageFont

S = 512  # drawn large, saved at 256
ROOT = os.path.join(os.path.dirname(__file__), "..")
OVERWRITE = "--overwrite" in sys.argv[1:]
OUT = os.path.join(ROOT, "Assets", "SimIcons") if OVERWRITE else os.path.join(tempfile.gettempdir(), "vta_default_icons")
EXAMPLES = os.path.join(ROOT, "Assets", "IconExamples", "vita_default")


def font(size, bold=True):
    names = ("arialbd.ttf", "Arial Bold.ttf", "DejaVuSans-Bold.ttf") if bold else ("arial.ttf", "Arial.ttf", "DejaVuSans.ttf")
    for name in names:
        try:
            return ImageFont.truetype(name, size)
        except OSError:
            pass
    return ImageFont.load_default()


def vgrad(top, bottom, size=S):
    img = Image.new("RGBA", (size, size))
    d = ImageDraw.Draw(img)
    for y in range(size):
        k = y / (size - 1)
        d.line([(0, y), (size, y)], fill=tuple(int(top[i] + (bottom[i] - top[i]) * k) for i in range(3)) + (255,))
    return img


def rgrad(inner, outer, cx=S / 2, cy=S / 2, r=S * 0.72):
    img = Image.new("RGBA", (S, S))
    px = img.load()
    for y in range(S):
        for x in range(S):
            k = min(1.0, math.hypot(x - cx, y - cy) / r)
            px[x, y] = tuple(int(inner[i] + (outer[i] - inner[i]) * k) for i in range(3)) + (255,)
    return img


def mask():
    return Image.new("L", (S, S), 0)


def fill(img, m, color):
    img.paste(color if len(color) == 4 else color + (255,), (0, 0), m)


def soft_shadow(img, m, offset=(0, 8), blur=10, alpha=90):
    sh = Image.new("RGBA", (S, S), (0, 0, 0, 0))
    sh.putalpha(m.point(lambda v: v * alpha // 255))
    img.alpha_composite(sh.filter(ImageFilter.GaussianBlur(blur)), offset)


def text_center(d, xy, s, f, color):
    w = d.textlength(s, font=f)
    bbox = f.getbbox(s)
    d.text((xy[0] - w / 2, xy[1] - (bbox[1] + bbox[3]) / 2), s, font=f, fill=color)


# ---- the icons


def videos():
    """A strip of film: dark sprocket band on the left, red frames."""
    img = vgrad((236, 46, 36), (190, 20, 18))
    d = ImageDraw.Draw(img)
    d.rectangle([0, 0, 150, S], fill=(24, 28, 48, 255))
    for y in range(20, S, 92):
        d.rounded_rectangle([46, y, 104, y + 58], radius=12, fill=(240, 240, 246, 255))
    for y in (150, 330):
        d.rectangle([150, y, S, y + 26], fill=(20, 16, 20, 255))
    d.ellipse([300, 190, 420, 310], outline=(255, 120, 96, 120), width=6)
    return img


def music():
    """A white beamed note on a violet disc."""
    img = rgrad((214, 96, 236), (128, 34, 196))
    d = ImageDraw.Draw(img)
    d.ellipse([60, 60, 452, 452], outline=(236, 170, 250, 140), width=6)
    note = mask()
    n = ImageDraw.Draw(note)
    n.polygon([(198, 120), (388, 86), (388, 140), (198, 174)], fill=255)  # beam
    n.rectangle([198, 120, 226, 352], fill=255)                          # stems
    n.rectangle([360, 86, 388, 318], fill=255)
    n.ellipse([126, 318, 230, 396], fill=255)                            # heads
    n.ellipse([288, 284, 392, 362], fill=255)
    soft_shadow(img, note, (0, 6), 8, 70)
    fill(img, note, (255, 255, 255))
    return img


def photos():
    """A black camera in front of a wall of coloured photos."""
    img = Image.new("RGBA", (S, S), (240, 240, 240, 255))
    d = ImageDraw.Draw(img)
    colors = [(120, 200, 90), (250, 200, 60), (90, 170, 240), (240, 110, 150), (160, 120, 220), (250, 150, 70)]
    k = 0
    for y in range(0, S, 128):
        for x in range(0, S, 128):
            d.rectangle([x + 8, y + 8, x + 120, y + 120], fill=colors[k % len(colors)] + (255,))
            k += 1
    cam = mask()
    c = ImageDraw.Draw(cam)
    c.rounded_rectangle([96, 170, 416, 400], radius=40, fill=255)
    c.rounded_rectangle([170, 120, 300, 190], radius=20, fill=255)
    soft_shadow(img, cam, (0, 10), 12, 110)
    body = vgrad((70, 70, 74), (12, 12, 14))
    img.paste(body, (0, 0), cam)
    d = ImageDraw.Draw(img)
    d.ellipse([186, 216, 326, 356], fill=(60, 60, 64, 255))
    d.ellipse([206, 236, 306, 336], fill=(150, 150, 156, 255))
    d.ellipse([228, 258, 284, 314], fill=(30, 30, 34, 255))
    d.ellipse([236, 262, 256, 282], fill=(230, 230, 236, 255))
    return img


def email():
    """An airmail envelope: red and blue chevrons round a white face."""
    img = Image.new("RGBA", (S, S), (246, 246, 248, 255))
    d = ImageDraw.Draw(img)
    for i, x in enumerate(range(-S, 2 * S, 70)):
        col = (220, 40, 46, 255) if i % 2 == 0 else (30, 60, 160, 255)
        d.polygon([(x, 0), (x + 40, 0), (x + 40 - S, S), (x - S, S)], fill=col)
    d.rounded_rectangle([70, 70, 442, 442], radius=26, fill=(250, 250, 252, 255))
    # A light blue stamp, top left.
    d.rectangle([70, 70, 220, 230], fill=(110, 178, 236, 255))
    d.rectangle([82, 82, 208, 218], outline=(255, 255, 255, 200), width=5)
    d.ellipse([110, 110, 180, 180], outline=(255, 255, 255, 220), width=5)
    # The envelope flap.
    d.line([(230, 250), (300, 300), (430, 200)], fill=(196, 200, 210, 255), width=8, joint="curve")
    return img


def calendar():
    """A gold top with a big white 12, and coloured shapes below."""
    img = Image.new("RGBA", (S, S), (250, 244, 226, 255))
    top = vgrad((232, 196, 110), (178, 134, 52))
    img.paste(top.crop((0, 0, S, 250)), (0, 0))
    d = ImageDraw.Draw(img)
    d.line([(0, 250), (S, 250)], fill=(150, 112, 40, 255), width=6)
    text_center(d, (256, 132), "12", font(210), (255, 255, 255, 255))
    # Simple shapes (not the PlayStation symbols).
    shapes = [("diamond", (110, 330), (70, 176, 120)), ("circle", (220, 330), (236, 120, 60)),
              ("star", (330, 330), (96, 140, 220)), ("heart", (430, 330), (226, 120, 160)),
              ("circle", (160, 430), (236, 120, 60)), ("star", (270, 430), (96, 140, 220)), ("diamond", (380, 430), (70, 176, 120))]
    for kind, (x, y), col in shapes:
        c = col + (255,)
        if kind == "diamond":
            d.polygon([(x, y - 38), (x + 34, y), (x, y + 38), (x - 34, y)], fill=c)
        elif kind == "circle":
            d.ellipse([x - 32, y - 32, x + 32, y + 32], fill=c)
        elif kind == "star":
            pts = [(x + (38 if i % 2 == 0 else 16) * math.sin(math.pi * i / 5), y - (38 if i % 2 == 0 else 16) * math.cos(math.pi * i / 5)) for i in range(10)]
            d.polygon(pts, fill=c)
        else:  # heart
            d.ellipse([x - 34, y - 30, x + 2, y + 6], fill=c)
            d.ellipse([x - 2, y - 30, x + 34, y + 6], fill=c)
            d.polygon([(x - 33, y - 8), (x + 33, y - 8), (x, y + 34)], fill=c)
    return img


def content_manager():
    """Black glass with a row of small coloured media symbols."""
    img = rgrad((40, 44, 56), (4, 4, 8))
    d = ImageDraw.Draw(img)
    d.ellipse([136, 136, 376, 376], fill=(26, 30, 42, 255))
    # gamepad (cyan)
    x, y = 120, 256
    d.rounded_rectangle([x - 40, y - 22, x + 40, y + 22], radius=20, fill=(60, 200, 230, 255))
    d.ellipse([x - 48, y - 6, x - 16, y + 30], fill=(60, 200, 230, 255))
    d.ellipse([x + 16, y - 6, x + 48, y + 30], fill=(60, 200, 230, 255))
    # camera (orange)
    x = 214
    d.rounded_rectangle([x - 34, y - 22, x + 34, y + 28], radius=8, fill=(246, 130, 40, 255))
    d.rectangle([x - 14, y - 32, x + 10, y - 20], fill=(246, 130, 40, 255))
    d.ellipse([x - 14, y - 10, x + 14, y + 18], fill=(26, 30, 42, 255))
    # note (pink)
    x = 304
    d.rectangle([x + 4, y - 38, x + 12, y + 20], fill=(240, 110, 200, 255))
    d.ellipse([x - 20, y + 6, x + 12, y + 30], fill=(240, 110, 200, 255))
    d.polygon([(x + 4, y - 38), (x + 34, y - 26), (x + 34, y - 14), (x + 12, y - 22)], fill=(240, 110, 200, 255))
    # film (red)
    x = 392
    d.rectangle([x - 34, y - 26, x + 34, y + 26], fill=(226, 48, 48, 255))
    for yy in (y - 20, y - 4, y + 12):
        d.rectangle([x - 30, yy, x - 22, yy + 8], fill=(26, 30, 42, 255))
        d.rectangle([x + 22, yy, x + 30, yy + 8], fill=(26, 30, 42, 255))
    return img


def near():
    """Dark-brown "near" over cream, with radar rings and little faces."""
    img = rgrad((246, 236, 212), (206, 186, 146))
    d = ImageDraw.Draw(img)
    for cx, cy in ((120, 120), (380, 400)):
        for r in (30, 56, 82):
            d.ellipse([cx - r, cy - r, cx + r, cy + r], outline=(150, 126, 90, 255), width=5)
    for cx, cy in ((150, 92), (96, 160), (400, 110), (350, 430), (430, 370)):
        d.rounded_rectangle([cx - 22, cy - 22, cx + 22, cy + 22], radius=8, fill=(120, 96, 64, 255))
        d.ellipse([cx - 11, cy - 8, cx - 4, cy - 1], fill=(246, 236, 212, 255))
        d.ellipse([cx + 4, cy - 8, cx + 11, cy - 1], fill=(246, 236, 212, 255))
        d.arc([cx - 10, cy - 4, cx + 10, cy + 12], 20, 160, fill=(246, 236, 212, 255), width=3)
    # A little house, top right.
    d.polygon([(256, 66), (296, 102), (216, 102)], fill=(96, 72, 44, 255))
    d.rectangle([228, 102, 284, 140], fill=(96, 72, 44, 255))
    text_center(d, (256, 262), "near", font(150), (70, 46, 24, 255))
    return img


def remote_play():
    """A screen, a dotted link and a handheld below, on black glass."""
    img = rgrad((46, 48, 56), (6, 6, 8))
    d = ImageDraw.Draw(img)
    d.rectangle([186, 70, 330, 200], fill=(120, 122, 128, 255))
    d.rectangle([200, 84, 316, 186], fill=(86, 88, 94, 255))
    for y in (234, 270, 306):
        d.ellipse([248, y, 268, y + 20], fill=(230, 230, 236, 255))
    d.rounded_rectangle([130, 346, 386, 446], radius=40, fill=(236, 236, 240, 255))
    d.rounded_rectangle([196, 362, 320, 430], radius=8, fill=(40, 42, 48, 255))
    d.ellipse([150, 384, 178, 412], fill=(150, 150, 156, 255))
    d.ellipse([338, 384, 366, 412], fill=(150, 150, 156, 255))
    return img


def settings():
    """A cream toolbox on olive green."""
    img = rgrad((128, 160, 48), (60, 92, 16))
    box = mask()
    b = ImageDraw.Draw(box)
    b.rounded_rectangle([96, 196, 416, 392], radius=26, fill=255)
    b.rounded_rectangle([190, 130, 322, 210], radius=24, fill=255)
    soft_shadow(img, box, (0, 10), 12, 90)
    fill(img, box, (238, 230, 196))
    d = ImageDraw.Draw(img)
    d.rounded_rectangle([218, 156, 294, 196], radius=12, fill=(100, 132, 34, 255))   # handle hole
    d.rectangle([96, 262, 416, 280], fill=(196, 186, 146, 255))                       # lid line
    d.rounded_rectangle([228, 248, 284, 296], radius=8, fill=(100, 132, 34, 255))     # clasp
    return img


# ---- from the stock look as remembered (not in the reference recording)


def browser():
    """Steel-blue globe: rows of white dots and a silver "WWW" across the middle."""
    img = rgrad((110, 160, 210), (30, 70, 130), cx=230, cy=200)
    d = ImageDraw.Draw(img)
    for y, xs in ((110, (190, 256, 322)), (150, (120, 200, 312, 392)), (362, (120, 200, 312, 392)), (402, (190, 256, 322))):
        for x in xs:
            d.ellipse([x - 9, y - 9, x + 9, y + 9], fill=(235, 242, 250, 255))
    t = mask()
    text_center(ImageDraw.Draw(t), (256, 258), "WWW", font(140), 255)
    soft_shadow(img, t, (0, 5), 5, 90)
    img.paste(vgrad((255, 255, 255), (176, 190, 206)), (0, 0), t)
    return img


def trophies():
    """A gold cup on black glass."""
    img = rgrad((50, 50, 56), (0, 0, 0))
    cup = mask()
    c = ImageDraw.Draw(cup)
    c.pieslice([136, 70, 376, 330], 0, 180, fill=255)
    c.rectangle([136, 70, 376, 200], fill=255)
    c.arc([66, 96, 196, 256], 90, 270, fill=255, width=30)
    c.arc([316, 96, 446, 256], 270, 90, fill=255, width=30)
    c.rectangle([226, 300, 286, 380], fill=255)
    c.rounded_rectangle([156, 372, 356, 440], radius=12, fill=255)
    img.paste(vgrad((255, 232, 120), (196, 150, 20)), (0, 0), cup)
    d = ImageDraw.Draw(img)
    d.ellipse([170, 96, 214, 140], fill=(255, 250, 220, 160))
    return img


def friends():
    """Two face tiles on white: red behind, blue in front."""
    img = rgrad((255, 255, 255), (214, 222, 236))
    for (x, y, top, bottom) in ((300, 190, (236, 70, 70), (170, 20, 24)), (200, 300, (80, 120, 230), (30, 60, 170))):
        tile = mask()
        ImageDraw.Draw(tile).rounded_rectangle([x - 100, y - 100, x + 100, y + 100], radius=34, fill=255)
        soft_shadow(img, tile, (0, 8), 10, 90)
        img.paste(vgrad(top, bottom), (0, 0), tile)
        d = ImageDraw.Draw(img)
        d.ellipse([x - 48, y - 34, x - 24, y - 10], fill=(255, 255, 255, 230))
        d.ellipse([x + 24, y - 34, x + 48, y - 10], fill=(255, 255, 255, 230))
        d.arc([x - 50, y - 20, x + 50, y + 54], 20, 160, fill=(255, 255, 255, 230), width=12)
    return img


def messages():
    """A glossy white speech bubble on deep blue."""
    img = rgrad((70, 60, 210), (14, 10, 110))
    b = mask()
    bd = ImageDraw.Draw(b)
    bd.rounded_rectangle([86, 120, 426, 320], radius=96, fill=255)
    bd.polygon([(170, 300), (150, 420), (250, 310)], fill=255)
    soft_shadow(img, b, (0, 10), 12, 110)
    img.paste(vgrad((255, 255, 255), (206, 214, 232)), (0, 0), b)
    return img


def party():
    """A cheerful headset-wearing figure with two friends behind, on white."""
    img = rgrad((255, 255, 255), (220, 228, 240))
    d = ImageDraw.Draw(img)
    d.pieslice([-40, -60, 552, 300], 180, 360, fill=(220, 50, 50, 255))           # red top
    for x, col in ((60, (100, 140, 80)), (452, (90, 120, 200))):                     # friends behind
        d.ellipse([x - 90, 150, x + 90, 330], fill=col + (255,))
        d.ellipse([x - 60, 190, x + 60, 300], fill=(240, 220, 190, 255))
    d.ellipse([140, 330, 372, 560], fill=(250, 210, 40, 255))                        # yellow body
    d.ellipse([150, 90, 362, 330], fill=(250, 238, 222, 255))                        # face
    d.pieslice([140, 70, 372, 260], 180, 360, fill=(30, 30, 34, 255))                 # hair
    d.polygon([(226, 120), (286, 120), (256, 190)], fill=(250, 238, 222, 255))      # parting
    d.ellipse([200, 196, 226, 228], fill=(60, 40, 30, 255))
    d.ellipse([286, 196, 312, 228], fill=(60, 40, 30, 255))
    d.chord([212, 236, 300, 296], 0, 180, fill=(200, 60, 60, 255))                 # mouth
    d.arc([120, 60, 392, 330], 190, 350, fill=(30, 30, 34, 255), width=22)           # headset band
    d.rounded_rectangle([110, 190, 160, 290], radius=20, fill=(30, 30, 34, 255))
    d.rounded_rectangle([352, 190, 402, 290], radius=20, fill=(30, 30, 34, 255))
    d.line([(380, 280), (330, 380), (290, 400)], fill=(30, 30, 34, 255), width=18, joint="curve")  # mic
    return img

def ps4_link():
    """A blue controller outline with link dots, on black glass."""
    img = rgrad((40, 44, 56), (4, 4, 8))
    d = ImageDraw.Draw(img)
    for y in (90, 130, 170):
        d.ellipse([246, y, 266, y + 20], fill=(90, 170, 255, 255))
    pad = [(120, 250), (392, 250), (440, 400), (390, 430), (330, 360), (182, 360), (122, 430), (72, 400)]
    d.line(pad + [pad[0]], fill=(90, 170, 255, 255), width=18, joint="curve")
    return img


def parental():
    """A white shield with a keyhole, on teal."""
    img = rgrad((80, 200, 200), (20, 110, 120))
    sh = mask()
    s = ImageDraw.Draw(sh)
    s.polygon([(256, 70), (410, 130), (390, 310), (256, 440), (122, 310), (102, 130)], fill=255)
    soft_shadow(img, sh, (0, 8), 10, 90)
    fill(img, sh, (255, 255, 255))
    d = ImageDraw.Draw(img)
    d.ellipse([222, 190, 290, 258], fill=(20, 110, 120, 255))
    d.polygon([(240, 240), (272, 240), (284, 330), (228, 330)], fill=(20, 110, 120, 255))
    return img


def power():
    """A white power symbol on deep red."""
    img = rgrad((236, 70, 60), (150, 16, 16))
    d = ImageDraw.Draw(img)
    d.arc([126, 126, 386, 386], -60, 240, fill=(255, 255, 255, 255), width=34)
    d.rounded_rectangle([239, 86, 273, 250], radius=16, fill=(255, 255, 255, 255))
    return img


ICONS = {
    "icon_web.png": browser,
    "icon_trophy.png": trophies,
    "icon_friend.png": friends,
    "icon_message.png": messages,
    "icon_party.png": party,
    "icon_ps4link.png": ps4_link,
    "icon_parental.png": parental,
    "icon_power.png": power,
    "icon_video.png": videos,
    "icon_music.png": music,
    "icon_photos.png": photos,
    "icon_email.png": email,
    "icon_calendar.png": calendar,
    "icon_cma.png": content_manager,
    "icon_near.png": near,
    "icon_ps3link.png": remote_play,
    "icon_settings.png": settings,
}


if __name__ == "__main__":
    os.makedirs(OUT, exist_ok=True)
    for name, fn in ICONS.items():
        fn().convert("RGB").resize((256, 256), Image.LANCZOS).save(os.path.join(OUT, name))
    if OVERWRITE:
        os.makedirs(EXAMPLES, exist_ok=True)
        for name in ICONS:
            img = Image.open(os.path.join(OUT, name)).resize((128, 128), Image.LANCZOS)
            img.save(os.path.join(EXAMPLES, name))
        with open(os.path.join(EXAMPLES, "source.json"), "w", encoding="utf-8") as f:
            json.dump({"title": "PS Vita default look (VitaTheme Architect stand-ins)", "author": "VitaTheme Architect"}, f)
    print("wrote", os.path.abspath(OUT))
