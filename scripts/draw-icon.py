# Draws goldman's icon (crates/goldman/icons/icon.svg, drawn the same way) as icon.png
# and icon.ico, at 4x and downsampled. Needs Pillow: python3 scripts/draw-icon.py crates/goldman/icons
import sys
from PIL import Image, ImageDraw
S = 2048
k = S / 512
def grad(w, h, top, bottom, diagonal=False):
    g = Image.new("RGBA", (w, h))
    px = g.load()
    for y in range(h):
        for x in range(w):
            t = ((x + y) / (w + h)) if diagonal else y / h
            px[x, y] = tuple(int(a + (b - a) * t) for a, b in zip(top, bottom)) + (255,)
    return g
def hexrgb(h): return tuple(int(h[i:i+2], 16) for i in (1, 3, 5))
img = Image.new("RGBA", (S, S), (0, 0, 0, 0))
bg = grad(S // 8, S // 8, hexrgb("#292524"), hexrgb("#0c0a09"), True).resize((S, S))
mask = Image.new("L", (S, S), 0)
ImageDraw.Draw(mask).rounded_rectangle([16*k, 16*k, 496*k, 496*k], radius=108*k, fill=255)
img.paste(bg, (0, 0), mask)
gold = grad(4, 256, hexrgb("#fcd34d"), hexrgb("#d97706"))
for x, y, h in [(96, 276, 140), (212, 196, 220), (328, 116, 300)]:
    box = [int(x*k), int(y*k), int((x+88)*k), int((y+h)*k)]
    w, hh = box[2]-box[0], box[3]-box[1]
    m = Image.new("L", (w, hh), 0)
    ImageDraw.Draw(m).rounded_rectangle([0, 0, w-1, hh-1], radius=20*k, fill=255)
    img.paste(gold.resize((w, hh)), (box[0], box[1]), m)
out = sys.argv[1]
img.resize((512, 512), Image.LANCZOS).save(out + "/icon.png")
img.resize((256, 256), Image.LANCZOS).save(out + "/icon.ico", sizes=[(256,256),(128,128),(64,64),(48,48),(32,32),(16,16)])
