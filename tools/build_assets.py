#!/usr/bin/env python3
"""LeafyUI asset pipeline.

Everything expensive (blur, transparency, palettes, font instancing, shapes) is
computed here, on the PC, once.  The console only copies pixels.

Outputs (under sdcard/.leafyui/res):
  fonts/*.ttf            static, subset instances of Google Sans Flex + Material Symbols
  splash.qoi             boot splash
  wallpaper-credits.txt  (the wallpapers themselves: sdcard/Wallpapers/*.jpg)
and src/icons_gen.h with icon codepoints.
"""
import math
import os
import random
import sys

import numpy as np
from PIL import Image, ImageDraw, ImageFilter, ImageFont
from fontTools import subset
from fontTools.ttLib import TTFont
from fontTools.varLib import instancer

sys.path.insert(0, os.path.dirname(__file__))
import qoi  # noqa: E402

from materialyoucolor.hct import Hct  # noqa: E402
from materialyoucolor.dynamiccolor.material_dynamic_colors import MaterialDynamicColors as MDC  # noqa: E402
from materialyoucolor.scheme.scheme_expressive import SchemeExpressive  # noqa: E402
from materialyoucolor.scheme.scheme_fruit_salad import SchemeFruitSalad  # noqa: E402
from materialyoucolor.scheme.scheme_tonal_spot import SchemeTonalSpot  # noqa: E402
from materialyoucolor.scheme.scheme_vibrant import SchemeVibrant  # noqa: E402
from materialyoucolor.scheme.scheme_rainbow import SchemeRainbow  # noqa: E402
from materialyoucolor.scheme.scheme_fidelity import SchemeFidelity  # noqa: E402
from materialyoucolor.scheme.scheme_content import SchemeContent  # noqa: E402
from materialyoucolor.scheme.scheme_neutral import SchemeNeutral  # noqa: E402
from materialyoucolor.scheme.scheme_monochrome import SchemeMonochrome  # noqa: E402

ROOT = os.path.abspath(os.path.join(os.path.dirname(__file__), ".."))
RES = os.path.join(ROOT, "sdcard", ".leafyui", "res")
ASSETS = os.path.join(ROOT, "assets")
W, H = 640, 480

VARIANTS = [
    ("expressive", "Ekspresyjny", SchemeExpressive),
    ("fruit_salad", "Sałatka owocowa", SchemeFruitSalad),
    ("tonal_spot", "Tonalny", SchemeTonalSpot),
    ("vibrant", "Żywy", SchemeVibrant),
    ("rainbow", "Tęcza", SchemeRainbow),
    ("fidelity", "Wierny", SchemeFidelity),
    ("content", "Z tapety", SchemeContent),
    ("neutral", "Neutralny", SchemeNeutral),
    ("monochrome", "Monochromatyczny", SchemeMonochrome),
]

ROLES = [
    "primary", "onPrimary", "primaryContainer", "onPrimaryContainer",
    "secondary", "onSecondary", "secondaryContainer", "onSecondaryContainer",
    "tertiary", "onTertiary", "tertiaryContainer", "onTertiaryContainer",
    "error", "onError", "errorContainer", "onErrorContainer",
    "surface", "onSurface", "onSurfaceVariant", "surfaceDim", "surfaceBright",
    "surfaceContainerLowest", "surfaceContainerLow", "surfaceContainer",
    "surfaceContainerHigh", "surfaceContainerHighest",
    "outline", "outlineVariant", "inverseSurface", "inverseOnSurface", "inversePrimary",
    "primaryFixed", "primaryFixedDim", "onPrimaryFixed",
    "tertiaryFixed", "tertiaryFixedDim", "onTertiaryFixed",
]

# Ready-made wallpapers (GNOME backgrounds, dark variants, CC-BY-SA 3.0).
# Palettes are extracted from them with Google's Monet pipeline (Celebi quantizer + Score).
WALLPAPERS = [
    ("pills", "Pigułki"), ("amber", "Bursztyn"), ("fold", "Fałdy"), ("glass-chip", "Szkło"),
    ("curvaturingster", "Krzywizny"), ("sheet", "Arkusz"), ("tarka", "Kulki"), ("blobs", "Fale"),
    ("drool", "Krople"), ("blendpills", "Mieszanka"), ("corner", "Narożnik"), ("curvy", "Grafit"),
]

ICONS = """play_arrow more_horiz settings power_settings_new restart_alt bedtime light_mode
brightness_low volume_up volume_off volume_down animation blur_on wallpaper palette speed eco bolt
wifi wifi_off info delete star favorite sports_esports download folder_open sd_card memory timer
schedule check close arrow_back chevron_right chevron_left dark_mode contrast auto_awesome extension
error warning lock sort history sort_by_alpha rocket_launch hourglass_empty update description
stadia_controller joystick devices_fold energy_savings_leaf motion_mode auto_mode interests
deployed_code package_2 inventory_2 add_circle videogame_asset gamepad battery_android_full
battery_android_bolt keyboard_arrow_up keyboard_arrow_down rounded_corner format_paint
brightness_7 vibration headphones speaker check_circle radio_button_unchecked circle
landscape image tune swap_horiz category apps grid_view view_carousel sell
bluetooth bluetooth_connected bluetooth_disabled bluetooth_searching network_wifi_1_bar network_wifi_2_bar
network_wifi_3_bar signal_wifi_4_bar lock_open music_note library_music queue_music skip_next skip_previous
pause play_circle shuffle repeat repeat_one lyrics equalizer graphic_eq keyboard backspace keyboard_return
space_bar arrow_upward keyboard_capslock language translate font_download text_fields view_list view_agenda
dashboard opacity brightness_6 water_drop motion_photos_on slow_motion_video battery_alert notifications
visibility visibility_off align_horizontal_left align_horizontal_center align_horizontal_right home logout
exit_to_app devices refresh sync radio_button_checked add remove help photo_library folder spa texture grain
lens_blur light filter_drama ac_unit grid_on waves blur_circular deblur album person format_list_bulleted
new_releases trending_up stars bar_chart show_chart layers gradient flare auto_fix_high routine
brightness_auto colors format_color_fill text_format flip_to_front swap_vert vertical_align_bottom
vertical_align_top percent screen_rotation crop_square photo_camera pin password pets cookie download_done storefront""".split()


def log(*a):
    print(*a, flush=True)


# --------------------------------------------------------------------------- fonts

TEXT_UNICODES = (
    list(range(0x20, 0x7F)) + list(range(0xA0, 0x180)) +
    [0x2013, 0x2014, 0x2018, 0x2019, 0x201A, 0x201C, 0x201D, 0x201E, 0x2022, 0x2026,
     0x00B7, 0x2190, 0x2191, 0x2192, 0x2193, 0x2715, 0x2212, 0x00D7, 0x2122, 0x00AE, 0x00A9,
     0x2116, 0x20AC]
)

FONT_INSTANCES = {
    # name: axes   (Google Sans Flex: opsz, wdth, wght, ROND, slnt)
    "display": dict(opsz=48, wdth=100, wght=760, ROND=100, slnt=0),
    "headline": dict(opsz=28, wdth=100, wght=680, ROND=100, slnt=0),
    "title": dict(opsz=20, wdth=100, wght=600, ROND=60, slnt=0),
    "body": dict(opsz=16, wdth=100, wght=440, ROND=30, slnt=0),
    "label": dict(opsz=14, wdth=100, wght=620, ROND=60, slnt=0),
    "numeric": dict(opsz=12, wdth=90, wght=760, ROND=80, slnt=0),
}


def subset_font(tt: TTFont, unicodes, out):
    opts = subset.Options()
    opts.layout_features = ["kern", "liga", "calt", "ccmp", "locl", "mark", "mkmk"]
    opts.name_IDs = ["*"]
    opts.notdef_outline = True
    opts.hinting = False
    opts.desubroutinize = True
    s = subset.Subsetter(opts)
    s.populate(unicodes=unicodes)
    s.subset(tt)
    tt.save(out)


def build_fonts():
    out = os.path.join(RES, "fonts")
    os.makedirs(out, exist_ok=True)
    src = os.path.join(ASSETS, "fonts", "GoogleSansFlex.ttf")
    for name, axes in FONT_INSTANCES.items():
        f = TTFont(src)
        inst = instancer.instantiateVariableFont(f, axes, updateFontNames=False)
        subset_font(inst, TEXT_UNICODES, os.path.join(out, name + ".ttf"))
        log("font", name, os.path.getsize(os.path.join(out, name + ".ttf")))

    cps = {}
    for line in open(os.path.join(ASSETS, "icons", "MaterialSymbolsRounded.codepoints")):
        n, c = line.split()
        cps[n] = int(c, 16)
    missing = [n for n in ICONS if n not in cps]
    if missing:
        raise SystemExit("missing icons: %s" % missing)
    uni = sorted({cps[n] for n in ICONS})
    isrc = os.path.join(ASSETS, "icons", "MaterialSymbolsRounded.ttf")
    for name, fill in (("icons", 1), ("icons_line", 0)):
        f = TTFont(isrc)
        inst = instancer.instantiateVariableFont(f, dict(FILL=fill, wght=500, GRAD=0, opsz=24))
        subset_font(inst, uni, os.path.join(out, name + ".ttf"))
        log("font", name, os.path.getsize(os.path.join(out, name + ".ttf")))

    gen_icons_rs(cps)
    for lic in ("fonts/OFL-GoogleSansFlex.txt", "icons/LICENSE-MaterialSymbols.txt"):
        with open(os.path.join(ASSETS, lic), "rb") as a, open(os.path.join(out, os.path.basename(lic)), "wb") as b:
            b.write(a.read())


def gen_icons_rs(cps=None):
    if cps is None:
        cps = {}
        for line in open(os.path.join(ASSETS, "icons", "MaterialSymbolsRounded.codepoints")):
            n, c = line.split()
            cps[n] = int(c, 16)
    with open(os.path.join(ROOT, "src", "icons.rs"), "w") as fh:
        fh.write("// generated by tools/build_assets.py — Material Symbols Rounded codepoints\n#![allow(dead_code)]\n")
        for n in ICONS:
            fh.write("pub const %s: char = '\\u{%X}';\n" % (n.upper(), cps[n]))


# --------------------------------------------------------------------------- color

def scheme_roles(seed, cls):
    s = cls(Hct.from_int(0xFF000000 | seed), True, 0.0)
    roles = {}
    for r in ROLES:
        attr = getattr(MDC, r)
        roles[r] = attr.get_argb(s) & 0xFFFFFF if hasattr(attr, "get_argb") else attr.get_hct(s).to_int() & 0xFFFFFF
    return roles


def rgb(c):
    return ((c >> 16) & 255, (c >> 8) & 255, c & 255)


# --------------------------------------------------------------------------- shapes

def polar_shape(kind, n=9, depth=0.12):
    """Return function r(theta) in [0..1] for M3-like radial shapes."""
    if kind == "circle":
        return lambda t: 1.0
    if kind == "cookie":
        return lambda t: 1.0 - depth * (0.5 - 0.5 * math.cos(n * t))
    if kind == "flower":
        return lambda t: 1.0 - depth * abs(math.sin(n * t / 2)) ** 1.6
    if kind == "sunny":
        return lambda t: 1.0 - depth * (abs(math.sin(n * t / 2)) ** 0.7)
    if kind == "clover":
        return lambda t: 1.0 - depth * (abs(math.sin(n * t / 2)) ** 2.4)
    raise ValueError(kind)


def shape_polygon(cx, cy, R, rfun, rot=0.0, steps=720):
    pts = []
    for i in range(steps):
        t = 2 * math.pi * i / steps
        r = R * rfun(t)
        pts.append((cx + r * math.cos(t + rot), cy + r * math.sin(t + rot)))
    return pts


def superellipse_rrect_mask(w, h, r, n=5.0, ss=4):
    """Smooth ("Apple-like") rounded rect mask using superellipse corners."""
    W2, H2 = w * ss, h * ss
    m = np.zeros((H2, W2), np.float32)
    yy, xx = np.mgrid[0:H2, 0:W2].astype(np.float32)
    xx = (xx + 0.5) / ss
    yy = (yy + 0.5) / ss
    s = r * 1.6
    dx = np.maximum(0, np.maximum(s - xx, xx - (w - s))) / s
    dy = np.maximum(0, np.maximum(s - yy, yy - (h - s))) / s
    inside = (dx ** n + dy ** n) <= 1.0
    m[inside] = 1
    m = m.reshape(h, ss, w, ss).mean(axis=(1, 3))
    return Image.fromarray((m * 255).astype(np.uint8), "L")


# --------------------------------------------------------------------------- wallpapers

def lerp(a, b, t):
    return tuple(int(a[i] + (b[i] - a[i]) * t) for i in range(3))


def gradient(w, h, c1, c2, angle=90):
    a = math.radians(angle)
    yy, xx = np.mgrid[0:h, 0:w].astype(np.float32)
    d = (xx * math.cos(a) + yy * math.sin(a))
    d = (d - d.min()) / max(1e-6, (d.max() - d.min()))
    c1 = np.array(c1, np.float32)
    c2 = np.array(c2, np.float32)
    img = c1[None, None, :] * (1 - d[..., None]) + c2[None, None, :] * d[..., None]
    return Image.fromarray(img.clip(0, 255).astype(np.uint8), "RGB")


def draw_shape(canvas, poly, c1, c2, angle=60, shadow=True, S=2):
    w, h = canvas.size
    mask = Image.new("L", (w, h), 0)
    ImageDraw.Draw(mask).polygon(poly, fill=255)
    if shadow:
        sh = mask.filter(ImageFilter.GaussianBlur(18 * S))
        dark = Image.new("RGB", (w, h), (0, 0, 0))
        sh = sh.point(lambda v: int(v * 0.45))
        canvas.paste(dark, (0, 14 * S), sh)
    canvas.paste(gradient(w, h, c1, c2, angle), (0, 0), mask)


def make_wallpaper(wid, seed, comp):
    S = 2
    w, h = W * S, H * S
    ro = scheme_roles(seed, SchemeTonalSpot)
    rx = scheme_roles(seed, SchemeExpressive)
    bg1 = rgb(ro["surfaceContainerLowest"])
    bg2 = rgb(ro["surfaceContainer"])
    img = gradient(w, h, bg1, bg2, 70)
    rnd = random.Random(seed)

    # soft mesh-gradient blobs
    blob = Image.new("RGB", (w, h), (0, 0, 0))
    bm = Image.new("L", (w, h), 0)
    bd = ImageDraw.Draw(bm)
    for _ in range(3):
        cx, cy = rnd.uniform(0, w), rnd.uniform(0, h)
        r = rnd.uniform(0.35, 0.6) * w
        bd.ellipse((cx - r, cy - r, cx + r, cy + r), fill=70)
    bm = bm.filter(ImageFilter.GaussianBlur(120 * S))
    blob.paste(Image.new("RGB", (w, h), rgb(rx["primaryContainer"])), (0, 0))
    img = Image.composite(blob, img, bm)

    P, PC = rgb(rx["primary"]), rgb(rx["primaryContainer"])
    T, TC = rgb(rx["tertiary"]), rgb(rx["tertiaryContainer"])
    SC = rgb(rx["secondaryContainer"])
    Sx = rgb(rx["secondary"])

    def shape(kind, cx, cy, R, c1, c2, rot=0, n=9, depth=0.12, ang=60, sh=True):
        poly = shape_polygon(cx * S, cy * S, R * S, polar_shape(kind, n, depth), rot)
        draw_shape(img, poly, c1, c2, ang, sh, S)

    def pill(x, y, pw, ph, c1, c2, rot=0, ang=0):
        m = superellipse_rrect_mask(int(pw * S), int(ph * S), ph * S / 2 / 1.6, 2.2, 2)
        big = Image.new("L", (w, h), 0)
        m = m.rotate(rot, expand=True, resample=Image.BICUBIC)
        big.paste(m, (int(x * S - m.size[0] / 2), int(y * S - m.size[1] / 2)))
        sh = big.filter(ImageFilter.GaussianBlur(18 * S)).point(lambda v: int(v * 0.45))
        img.paste(Image.new("RGB", (w, h), (0, 0, 0)), (0, 14 * S), sh)
        img.paste(gradient(w, h, c1, c2, ang), (0, 0), big)

    if comp == "cookie":
        shape("cookie", 520, 400, 230, PC, P, 0.1, 9, 0.10)
        pill(110, 70, 330, 120, TC, T, -28, 30)
        shape("sunny", 560, 70, 60, SC, Sx, 0.2, 8, 0.16)
    elif comp == "flower":
        shape("flower", 120, 380, 260, PC, P, 0.3, 8, 0.22)
        shape("circle", 540, 120, 110, TC, T)
        shape("cookie", 470, 400, 70, SC, Sx, 0, 6, 0.14)
    elif comp == "clover":
        shape("clover", 500, 330, 250, PC, P, math.pi / 4, 4, 0.34)
        pill(140, 110, 300, 110, SC, Sx, 35, 120)
        shape("circle", 90, 400, 70, TC, T)
    elif comp == "sun":
        shape("sunny", 320, 560, 330, TC, PC, 0, 12, 0.10, 90)
        shape("cookie", 320, 560, 210, P, TC, 0.2, 9, 0.09, 90, False)
        pill(120, 90, 200, 70, SC, Sx, -10)
        pill(520, 140, 160, 60, SC, Sx, 15)
    elif comp == "burst":
        shape("sunny", 470, 230, 260, PC, P, 0.0, 16, 0.12)
        shape("flower", 110, 390, 140, TC, T, 0.4, 6, 0.30)
        shape("circle", 120, 90, 50, SC, Sx)
    elif comp == "night":
        shape("circle", 470, 180, 170, PC, P, 0, ang=120)
        shape("circle", 400, 130, 150, bg1, bg2, 0, sh=False)
        for (x, y, r) in ((110, 90, 22), (190, 210, 14), (90, 330, 18), (260, 70, 11), (560, 400, 20)):
            shape("sunny", x, y, r, T, TC, 0.3, 4, 0.55, sh=False)
        pill(260, 420, 460, 90, SC, Sx, -6)
    elif comp == "slices":
        for (x, y, r, a) in ((150, 140, 150, 0.2), (470, 330, 200, 0.5), (560, 60, 80, 0.1)):
            shape("cookie", x, y, r, TC, T, a, 12, 0.07)
            shape("flower", x, y, r * 0.78, PC, P, a, 12, 0.35, sh=False)
    elif comp == "pills":
        pill(200, 150, 420, 130, PC, P, -30, 40)
        pill(440, 330, 420, 130, SC, Sx, -30, 40)
        shape("cookie", 560, 90, 60, TC, T, 0, 4, 0.2)
    img = img.resize((W, H), Image.LANCZOS)
    return img


def wallpaper_seed(img):
    from materialyoucolor.quantize import QuantizeCelebi
    from materialyoucolor.score.score import Score
    small = img.convert("RGB").resize((128, 96), Image.BILINEAR)
    pixels = [(r << 16) | (g << 8) | b | 0xFF000000 for (r, g, b) in small.getdata()]
    q = QuantizeCelebi(pixels, 128)
    ranked = Score.score(q)
    return ranked[0] & 0xFFFFFF


def build_wallpapers():
    """Built-in wallpapers go to the card's Wallpapers folder like any user
    picture: 640x480 JPEG (q90, ~30-60 KB each). The console makes the
    thumbnail and seed color itself on first start."""
    wdir = os.path.join(ROOT, "sdcard", "Wallpapers")
    os.makedirs(wdir, exist_ok=True)
    for wid, name in WALLPAPERS:
        img = Image.open(os.path.join(ASSETS, "walls_dl", wid + ".png")).convert("RGB")
        img = img.resize((W, H), Image.LANCZOS) if img.size != (W, H) else img
        img.save(os.path.join(wdir, wid + ".jpg"), quality=90, optimize=True)
        log("wallpaper", wid)
    with open(os.path.join(RES, "wallpaper-credits.txt"), "w") as f:
        f.write("Built-in wallpapers: GNOME Project, gnome-backgrounds (dark variants), CC-BY-SA 3.0\n")


# --------------------------------------------------------------------------- splash

def build_splash():
    S = 2
    seed = 0x6750A4
    rx = scheme_roles(seed, SchemeExpressive)
    img = Image.new("RGB", (W * S, H * S), rgb(rx["surfaceContainerLowest"]))
    cx, cy = W * S // 2, int(H * S * 0.42)
    poly = shape_polygon(cx, cy, 84 * S, polar_shape("cookie", 9, 0.12), 0.1)
    draw_shape(img, poly, rgb(rx["primaryContainer"]), rgb(rx["primary"]), 60, True, S)
    poly = shape_polygon(cx, cy, 40 * S, polar_shape("sunny", 8, 0.18), 0.0)
    draw_shape(img, poly, rgb(rx["tertiary"]), rgb(rx["tertiaryContainer"]), 60, False, S)
    font = ImageFont.truetype(os.path.join(RES, "fonts", "display.ttf"), 46 * S)
    d = ImageDraw.Draw(img)
    txt = "LeafyUI"
    bb = d.textbbox((0, 0), txt, font=font)
    d.text((cx - (bb[2] - bb[0]) // 2 - bb[0], int(H * S * 0.68)), txt, font=font, fill=rgb(rx["onSurface"]))
    img = img.resize((W, H), Image.LANCZOS)
    qoi.save(os.path.join(RES, "splash.qoi"), img)
    img.save(os.path.join(ROOT, "build", "tmp", "splash.png"))
    log("splash")


if __name__ == "__main__":
    os.makedirs(os.path.join(ROOT, "build", "tmp"), exist_ok=True)
    what = sys.argv[1:] or ["fonts", "walls", "splash"]
    if "fonts" in what:
        build_fonts()
    if "walls" in what:
        build_wallpapers()
    if "splash" in what:
        build_splash()
    if "icons" in what:
        gen_icons_rs()
