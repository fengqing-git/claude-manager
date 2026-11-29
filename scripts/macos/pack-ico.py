"""Packs square RGBA PNG files into a Windows .ico, one PNG-compressed image per size.

Usage: pack-ico.py <output.ico> <image.png>...
"""

import struct
import sys

PNG_SIGNATURE = b"\x89PNG\r\n\x1a\n"


def icon_size(data, path):
    if data[:8] != PNG_SIGNATURE or data[12:16] != b"IHDR":
        sys.exit(f"{path} is not a PNG file")
    width, height, depth, color = struct.unpack(">IIBB", data[16:26])
    if width != height or not 1 <= width <= 256:
        sys.exit(f"{path} is {width}x{height}; icon images are square and 256 px at most")
    if (depth, color) != (8, 6):
        sys.exit(f"{path} is not 8-bit RGBA")
    return width


def main():
    if len(sys.argv) < 3:
        sys.exit("usage: pack-ico.py <output.ico> <image.png>...")
    output, paths = sys.argv[1], sys.argv[2:]
    images = []
    for path in paths:
        with open(path, "rb") as file:
            data = file.read()
        images.append((icon_size(data, path), data))
    images.sort(key=lambda image: image[0])
    sizes = [size for size, _ in images]
    if len(set(sizes)) != len(sizes):
        sys.exit(f"more than one image of the same size: {sizes}")

    header = struct.pack("<HHH", 0, 1, len(images))
    offset = len(header) + 16 * len(images)
    entries = []
    for size, data in images:
        # A width or height of 0 means 256.
        entries.append(struct.pack("<BBBBHHII", size % 256, size % 256, 0, 0, 1, 32, len(data), offset))
        offset += len(data)
    with open(output, "wb") as file:
        file.write(header + b"".join(entries) + b"".join(data for _, data in images))


if __name__ == "__main__":
    main()
