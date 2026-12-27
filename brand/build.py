"""Rebuild the smaller icons from icon.png.

Needs Pillow. icon.png is the master and is never written.
"""
import base64
import io
from pathlib import Path
import struct

from PIL import Image

HERE = Path(__file__).resolve().parent
ROOT = HERE.parent
ICON = Image.open(HERE / "icon.png").convert("RGB")
SIZES = (16, 20, 24, 32, 40, 48, 64, 96, 128, 256)


def png(image):
    out = io.BytesIO()
    image.save(out, "PNG", optimize=True)
    return out.getvalue()


def icons():
    images = {n: png(ICON.resize((n, n), Image.LANCZOS).convert("RGBA")) for n in SIZES}
    header, offset = struct.pack("<3H", 0, 1, len(SIZES)), 6 + 16 * len(SIZES)
    for n, data in images.items():
        header += struct.pack("<4B2H2I", n % 256, n % 256, 0, 0, 1, 32, len(data), offset)
        offset += len(data)
    ico = header + b"".join(images.values())
    (HERE / "icon.ico").write_bytes(ico)
    (ROOT / "desktop/icons/icon.ico").write_bytes(ico)
    (ROOT / "desktop/icons/icon.png").write_bytes(images[128])
    wrap("icon-small.svg", images[128], 128, 128, 32, 32)


def wrap(name, data, width, height, shown_width, shown_height):
    """Save a PNG inside an SVG, which the client serves as text."""
    (HERE / name).write_text(
        f'<svg width="{shown_width}" height="{shown_height}" xmlns="http://www.w3.org/2000/svg" '
        f'xmlns:xlink="http://www.w3.org/1999/xlink" viewBox="0 0 {width} {height}">'
        f'<image width="{width}" height="{height}" xlink:href="data:image/png;base64,'
        f'{base64.b64encode(data).decode()}"/></svg>\n', encoding="utf-8")


if __name__ == "__main__":
    icons()
