# Rasterizes crates/goldman/icons/icon.svg to icon.png and icon.ico beside it.
# Needs ImageMagick and Pillow: python3 scripts/draw-icon.py crates/goldman/icons
import io
import subprocess
import sys

from PIL import Image

out = sys.argv[1]
png = subprocess.run(
    ["magick", "-background", "none", "-density", "400", f"{out}/icon.svg",
     "-resize", "512x512", "png32:-"],
    check=True, capture_output=True,
).stdout
img = Image.open(io.BytesIO(png)).convert("RGBA")
img.save(f"{out}/icon.png")
img.resize((256, 256), Image.LANCZOS).save(
    f"{out}/icon.ico", sizes=[(n, n) for n in (256, 128, 64, 48, 32, 16)]
)
