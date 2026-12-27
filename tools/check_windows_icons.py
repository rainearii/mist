"""Check the icons users see in a Windows ZIP and after a versioned update."""
import argparse
from pathlib import Path
import struct
import zipfile


def check(archive, root):
    icon = (root / "brand/icon.ico").read_bytes()
    if icon != (root / "desktop/icons/icon.ico").read_bytes():
        raise ValueError("Windows and brand ICO files differ")
    sizes = (16, 20, 24, 32, 40, 48, 64, 96, 128, 256)
    if struct.unpack_from("<HHH", icon) != (0, 1, len(sizes)):
        raise ValueError("Unexpected Windows icon directory")
    images = {}
    for index in range(len(sizes)):
        width, height, _, _, _, _, count, offset = struct.unpack_from("<4B2H2I", icon, 6 + index * 16)
        side = width or 256
        data = icon[offset:offset + count]
        if side not in sizes or side in images or width != height or len(data) != count:
            raise ValueError(f"Invalid ICO entry {index}")
        if not data.startswith(b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR") or struct.unpack_from(">IIBB", data, 16) != (side, side, 8, 6):
            raise ValueError(f"Expected an RGBA PNG at {side}px")
        images[side] = data
    if images[128] != (root / "desktop/icons/icon.png").read_bytes():
        raise ValueError("Desktop PNG differs from the 128px ICO image")
    with zipfile.ZipFile(archive) as bundle:
        for filename in ("mist.exe", "mist-desktop.exe"):
            paths = [p for p in bundle.namelist() if p.endswith("/" + filename)]
            if len(paths) != 1:
                raise ValueError(f"Expected exactly one {filename}")
            executable = bundle.read(paths[0])
            for side, data in images.items():
                if data not in executable:
                    raise ValueError(f"{filename} missing {side}px icon")
            print(f"{filename} contains all {len(images)} icon sizes")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("archive", type=Path)
    check(parser.parse_args().archive, Path(__file__).resolve().parents[1])
