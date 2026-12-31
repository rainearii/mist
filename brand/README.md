# M\*st artwork

![The M*st icon](../desktop/icons/icon.png)

The gold asterisk stands for the wildcard in M\*. Read the pale blue M first,
then the asterisk and the rust-colored s and t down the right. Use the literal
spelling `M*st` in text.

These files, the [badges](badges), the copies in `desktop/icons/` and the banner `docs/banner.png` are not covered by the GPL. You
may copy and share them unchanged as part of Mist, or to refer to it. A changed
version of Mist must use its own icon.

- **App icon** — `icon.png` is the approved 1254 × 1254 raster master. Preserve the black background and the mist extending beyond the letters. The lettering is part of the picture, so no font file is needed.
- **Windows** — `icon.ico` and `../desktop/icons/icon.ico` are identical. Each contains RGBA PNGs at 16, 20, 24, 32, 40, 48, 64, 96, 128 and 256 px. Each is resized directly from the master.
- **Desktop** — `../desktop/icons/icon.png` is the same 128 px RGBA PNG embedded in the Windows icon.
- **Web console** — `icon-small.svg` wraps the 128 px PNG as a data URI for the favicon and the About window.

After changing `icon.png` or the script, run `python3 brand/build.py`
to make every other file again. It needs Pillow.
