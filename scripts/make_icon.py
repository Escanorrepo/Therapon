#!/usr/bin/env python3
"""Generate the Therapon app icon: transparent 8-tooth gear with service bars."""
import math
from pathlib import Path

from PIL import Image, ImageDraw, ImageFilter

ROOT = Path(__file__).resolve().parent.parent
ASSETS = ROOT / "assets"
ASSETS.mkdir(exist_ok=True)

SIZE = 1024
SS = 2  # supersampling factor
W = SIZE * SS
C = W / 2

# Build the alpha mask of an 8-tooth gear at supersampled size.
mask = Image.new("L", (W, W), 0)
draw = ImageDraw.Draw(mask)


def polar(r, deg):
    rad = math.radians(deg)
    return (C + r * math.cos(rad), C + r * math.sin(rad))


def gear_polygon(teeth=8, outer=450, root=365, tooth_w=0.46):
    pts = []
    step = 360 / teeth
    for i in range(teeth):
        base = i * step - 90
        half_root = step * (0.5 - tooth_w / 2)
        half_tooth = step * tooth_w / 2
        pts += [
            polar(root, base - step / 2 + 2),
            polar(root, base - half_tooth - 4),
            polar(outer, base - half_tooth),
            polar(outer, base + half_tooth),
            polar(root, base + half_tooth + 4),
            polar(root, base + step / 2 - 2),
        ]
    return pts


draw.polygon(gear_polygon(), fill=255)
# soft outer glow / shadow for texture
glow = mask.filter(ImageFilter.GaussianBlur(16 * SS))
mask = Image.fromarray(
    __import__("numpy").maximum(
        __import__("numpy").array(mask), (__import__("numpy").array(glow) * 0.35).astype("uint8")
    )
) if False else mask

# Gradient fill (blue -> teal) inside the gear mask.
grad = Image.new("RGBA", (W, W))
px = grad.load()
for y in range(W):
    for x in range(W):
        t = (x + y) / (2 * W)
        r = int(22 + (16 - 22) * t)
        g = int(108 + (150 - 108) * t)
        b = int(214 + (190 - 214) * t)
        px[x, y] = (r, g, b, 255)
grad.putalpha(mask)

# Punch a hole for the hub and draw three service bars.
draw_grad = ImageDraw.Draw(grad)
draw_grad.ellipse(
    [C - 270 * SS / 1, C - 270 * SS, C + 270 * SS, C + 270 * SS],
    fill=(0, 0, 0, 0),
)
# knockout mask for inner disc
inner_mask = Image.new("L", (W, W), 0)
im_draw = ImageDraw.Draw(inner_mask)
im_draw.ellipse(
    [C - 268 * SS, C - 268 * SS, C + 268 * SS, C + 268 * SS], fill=255
)
# inner disc as soft translucent white card
inner = Image.new("RGBA", (W, W), (255, 255, 255, 0))
idraw = ImageDraw.Draw(inner)
idraw.ellipse(
    [C - 268 * SS, C - 268 * SS, C + 268 * SS, C + 268 * SS],
    fill=(255, 255, 255, 235),
)
# bars
bar_color = (28, 112, 206, 255)
bar_x0, bar_x1 = C - 150 * SS, C + 150 * SS
for idx, (yy, length) in enumerate([(-92, 1.0), (0, 0.72), (92, 0.86)]):
    y = C + yy * SS
    x1 = bar_x0 + (bar_x1 - bar_x0) * length
    idraw.rounded_rectangle(
        [bar_x0, y - 22 * SS, x1, y + 22 * SS],
        radius=22 * SS,
        fill=bar_color,
    )
# status dot on first bar
idraw.ellipse(
    [bar_x1 - 78 * SS, C - 92 * SS - 20 * SS, bar_x1 - 38 * SS, C - 92 * SS + 20 * SS],
    fill=(16, 160, 120, 255),
)

combined = Image.alpha_composite(grad, inner)
# small highlight on top-left
hl = Image.new("RGBA", (W, W), (0, 0, 0, 0))
hdraw = ImageDraw.Draw(hl)
hdraw.arc(
    [C - 340 * SS, C - 340 * SS, C + 340 * SS, C + 340 * SS],
    start=205,
    end=300,
    fill=(255, 255, 255, 70),
    width=18 * SS,
)
combined = Image.alpha_composite(combined, hl)

icon = combined.resize((SIZE, SIZE), Image.LANCZOS)
icon.save(ASSETS / "icon-app.png")
icon.resize((256, 256), Image.LANCZOS).save(
    ASSETS / "icon-app.ico",
    sizes=[(16, 16), (24, 24), (32, 32), (48, 48), (64, 64), (128, 128), (256, 256)],
)
print("icon written:", ASSETS / "icon-app.png", ASSETS / "icon-app.ico")