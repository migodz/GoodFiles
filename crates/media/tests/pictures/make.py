"""Makes the pictures in this folder: python3 make.py. Needs Pillow with AVIF and WebP, and
ffmpeg.

Colours are flat, so that a test can compare them after scaling and compression.
"""

import io
import struct
import subprocess
import tempfile
import zipfile
import zlib
from pathlib import Path

from PIL import Image

HERE = Path(__file__).parent
RED, GREEN, BLUE, WHITE = (220, 30, 30), (30, 180, 60), (30, 60, 220), (240, 240, 240)
QUARTER_TURN = 6


def quarters(width, height, mode="RGB"):
    """Red, green, blue and white from the top left to the bottom right."""
    picture = Image.new(mode, (width, height))
    for i, color in enumerate((RED, GREEN, BLUE, WHITE)):
        x, y = i % 2 * (width // 2), i // 2 * (height // 2)
        picture.paste(color, (x, y, x + width // 2, y + height // 2))
    return picture


def turned():
    exif = Image.Exif()
    exif[0x0112] = QUARTER_TURN
    return exif


def as_stored(picture):
    """What a camera held on its side stores, so that a clockwise turn shows `picture`."""
    return picture.transpose(Image.Transpose.ROTATE_90)


def profile():
    """Like sRGB, but with red and blue exchanged: whoever ignores it shows wrong colours."""

    def xyz(*values):
        return b"XYZ \0\0\0\0" + b"".join(struct.pack(">i", round(v * 65536)) for v in values)

    text = b"Exchanged"
    curve = b"curv\0\0\0\0" + struct.pack(">IH", 1, round(2.2 * 256)) + b"\0\0"
    tags = {
        b"desc": b"desc\0\0\0\0" + struct.pack(">I", len(text) + 1) + text + bytes(1 + 78),
        b"cprt": b"text\0\0\0\0CC0\0",
        b"wtpt": xyz(0.9505, 1, 1.0891),
        b"rXYZ": xyz(0.1431, 0.0606, 0.7141),
        b"gXYZ": xyz(0.3851, 0.7169, 0.0971),
        b"bXYZ": xyz(0.4361, 0.2225, 0.0139),
        b"rTRC": curve,
        b"gTRC": curve,
        b"bTRC": curve,
    }
    table, data = b"", b""
    start = 128 + 4 + 12 * len(tags)
    for name, value in tags.items():
        table += name + struct.pack(">II", start + len(data), len(value))
        data += value + bytes(-len(value) % 4)
    head = struct.pack(">I4sI4s4s4s", start + len(data), b"\0\0\0\0", 0x02100000, b"mntr", b"RGB ", b"XYZ ")
    head += struct.pack(">6H", 2026, 1, 1, 0, 0, 0) + b"acsp" + bytes(28)
    head += b"".join(struct.pack(">i", round(v * 65536)) for v in (0.9642, 1, 0.8249))
    return head.ljust(128, b"\0") + struct.pack(">I", len(tags)) + table + data


def deep_png(width, height, color):
    """16 bits for each colour, which Pillow does not write."""

    def chunk(kind, data):
        return struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data))

    line = b"\0" + b"".join(struct.pack(">H", v * 257) for v in color) * width
    head = struct.pack(">2I5B", width, height, 16, 2, 0, 0, 0)
    return (
        b"\x89PNG\r\n\x1a\n"
        + chunk(b"IHDR", head)
        + chunk(b"IDAT", zlib.compress(line * height, 9))
        + chunk(b"IEND", b"")
    )


def moving_gif():
    """An animation whose first picture covers only a part of the whole."""
    frames = [Image.new("RGB", (16, 16), color) for color in (RED, BLUE)]
    out = io.BytesIO()
    frames[0].save(out, "GIF", save_all=True, append_images=frames[1:], duration=200, loop=0)
    data = bytearray(out.getvalue())
    struct.pack_into("<2H", data, 6, 48, 32)
    first = data.index(b"\x2c\0\0\0\0\x10\0\x10\0")
    struct.pack_into("<2H", data, first + 1, 24, 8)
    return bytes(data)


def camera_raw():
    """A DNG as cameras write it: a tiny picture, the data of the sensor and a preview."""
    preview = io.BytesIO()
    as_stored(quarters(800, 1200)).save(preview, "JPEG", quality=80)
    preview = preview.getvalue()
    # Not a picture, but its header is that of lossless JPEG with the size of the sensor.
    sensor = b"\xff\xd8\xff\xc3" + struct.pack(">HBHHB", 11, 14, 1208, 1808, 1) + b"\1\x11\0"
    SHORT, LONG = 3, 4

    def directory(entries, following=0):
        body = struct.pack("<H", len(entries))
        for tag, kind, count, value in sorted(entries):
            body += struct.pack("<HHII", tag, kind, count, value)
        return body + struct.pack("<I", following)

    def size(count):
        return 2 + 12 * count + 4

    main, subs = 8, 8 + size(4)
    raw = subs + 8
    shown = raw + size(6)
    data = shown + size(6)
    out = b"II*\0" + struct.pack("<I", main)
    out += directory([(0x100, LONG, 1, 160), (0x101, LONG, 1, 106), (0x112, SHORT, 1, QUARTER_TURN), (0x14A, LONG, 2, subs)])
    out += struct.pack("<2I", raw, shown)
    for kind, width, height, start, length in (
        (0, 1808, 1208, data, len(sensor)),
        (1, 1200, 800, data + len(sensor), len(preview)),
    ):
        out += directory([(0xFE, LONG, 1, kind), (0x100, LONG, 1, width), (0x101, LONG, 1, height), (0x103, SHORT, 1, 7), (0x111, LONG, 1, start), (0x117, LONG, 1, length)])
    return out + sensor + preview


def photoshop(big):
    """Layers of every kind over a merged picture. `big` makes the format for large documents,
    with 16 bits and without compression, which keeps its layers in another place."""

    def sized(data, wide=False):
        return struct.pack(">Q" if big and wide else ">I", len(data)) + data

    def block(key, data=bytes(4)):
        data += bytes(-len(data) % 4)
        return b"8BIM" + key + sized(data, key == b"Lr16")

    def divider(kind):
        return block(b"lsct", struct.pack(">I", kind))

    def unicode_name(name):
        text = name.encode("utf-16-be")
        return block(b"luni", struct.pack(">I", len(text) // 2) + text)

    def packed(line):
        """Each line as runs of up to 128 equal bytes."""
        out, at = b"", 0
        while at < len(line):
            run = 1
            while run < 128 and line[at + run : at + run + 1] == line[at : at + 1]:
                run += 1
            out += bytes([(257 - run) % 256 if run > 1 else 0, line[at]])
            at += run
        return out

    # From the bottom to the top, as the format has them.
    layers = [
        (b"Background", b""),
        (b"</Layer group>", divider(3)),
        (b"shape", unicode_name("形状") + block(b"SoCo") + block(b"vmsk") + block(b"vscg")),
        (b"text", unicode_name("标题") + block(b"TySh")),
        (b"group", unicode_name("分组") + divider(1)),
        (b"curves", unicode_name("曲线") + block(b"curv")),
        (b"object", unicode_name("嵌入") + block(b"SoLd")),
    ]
    records, pixels = b"", b""
    for name, blocks in layers:
        channel = bytes(2 + 1)
        length = struct.pack(">Q" if big else ">I", len(channel))
        records += struct.pack(">4IHh", 0, 0, 1, 1, 1, 0) + length + b"8BIMnorm\xff\0\0\0"
        name = bytes([len(name)]) + name
        records += sized(sized(b"") + sized(b"") + name + bytes(-len(name) % 4) + blocks)
        pixels += channel
    layers = struct.pack(">h", len(layers)) + records + pixels
    layers += bytes(-len(layers) % 4)
    if big:
        layers = sized(b"", True) + sized(b"") + block(b"Lr16", layers)
    else:
        layers = sized(layers) + sized(b"")

    width, height = 48, 32
    planes = [plane.tobytes() for plane in quarters(width, height).split()]
    if big:
        merged = b"\0\0" + b"".join(bytes([value, 0]) for plane in planes for value in plane)
    else:
        lines = [packed(plane[at : at + width]) for plane in planes for at in range(0, len(plane), width)]
        lengths = b"".join(struct.pack(">H", len(line)) for line in lines)
        merged = b"\0\1" + lengths + b"".join(lines)
    depth = 16 if big else 8
    head = b"8BPS" + struct.pack(">H6x", 2 if big else 1)
    head += struct.pack(">H2I2H", 3, height, width, depth, 3)
    return head + sized(b"") + sized(b"") + sized(layers, True) + merged


def ffmpeg(name, *arguments):
    same_every_time = ("-map_metadata", "-1", "-fflags", "+bitexact", "-flags", "+bitexact")
    command = ("ffmpeg", "-v", "error", "-y", *arguments, *same_every_time, HERE / name)
    subprocess.run(command, check=True)


def recordings():
    """Two seconds of video, and a sound with the cover of an album."""
    with tempfile.TemporaryDirectory() as folder:
        frame, cover = Path(folder) / "frame.png", Path(folder) / "cover.png"
        quarters(320, 180).save(frame)
        quarters(200, 200).save(cover)
        looks = ("-c:v", "libx264", "-profile:v", "baseline", "-pix_fmt", "yuv420p", "-r", "10")
        ffmpeg("video.mp4", "-loop", "1", "-t", "2", "-i", frame, *looks, "-movflags", "+faststart")
        silence = ("-f", "lavfi", "-t", "1", "-i", "anullsrc=r=22050:cl=mono", "-i", cover)
        tags = ("-id3v2_version", "3", "-metadata:s:v", "comment=Cover (front)")
        ffmpeg("album.mp3", *silence, "-map", "0", "-map", "1", "-c:a", "libmp3lame", "-b:a", "32k", "-c:v", "mjpeg", "-pix_fmt", "yuvj420p", "-disposition:v", "attached_pic", *tags)


def document():
    """A text document that contains a picture of its first page."""
    office = "http://schemas.openxmlformats.org"
    head = '<?xml version="1.0" encoding="UTF-8" standalone="yes"?>'
    types = "application/vnd.openxmlformats-"
    word = f"{office}/wordprocessingml/2006/main"
    page = io.BytesIO()
    quarters(200, 260).save(page, "JPEG", quality=80)
    parts = {
        "[Content_Types].xml": f'{head}<Types xmlns="{office}/package/2006/content-types">'
        f'<Default Extension="rels" ContentType="{types}package.relationships+xml"/>'
        '<Default Extension="jpeg" ContentType="image/jpeg"/><Override PartName="/word/document.xml"'
        f' ContentType="{types}officedocument.wordprocessingml.document.main+xml"/></Types>',
        "_rels/.rels": f'{head}<Relationships xmlns="{office}/package/2006/relationships">'
        f'<Relationship Id="rId1" Type="{office}/officeDocument/2006/relationships/officeDocument"'
        ' Target="word/document.xml"/>'
        f'<Relationship Id="rId2" Type="{office}/package/2006/relationships/metadata/thumbnail"'
        ' Target="docProps/thumbnail.jpeg"/></Relationships>',
        "word/document.xml": f'{head}<w:document xmlns:w="{word}"><w:body><w:p><w:r><w:t>Page</w:t></w:r></w:p>'
        "</w:body></w:document>",
        "docProps/thumbnail.jpeg": page.getvalue(),
    }
    with zipfile.ZipFile(HERE / "report.docx", "w") as file:
        for name, contents in parts.items():
            file.writestr(zipfile.ZipInfo(name), contents, zipfile.ZIP_DEFLATED)


def main():
    recordings()
    document()
    quarters(2400, 1600).save(HERE / "large.jpg", quality=80)
    as_stored(quarters(200, 300)).save(HERE / "turned.jpg", quality=90, exif=turned())
    quarters(300, 200).save(HERE / "exchanged.jpg", quality=90, icc_profile=profile())
    Image.new("CMYK", (96, 64), (0, 255, 255, 0)).save(HERE / "cmyk.jpg", quality=90)

    as_stored(quarters(20, 40)).save(HERE / "turned.png", exif=turned())
    clear = quarters(400, 200).convert("RGBA")
    clear.paste((0, 0, 0, 0), (0, 0, 200, 200))
    clear.save(HERE / "clear.png", optimize=True)
    quarters(400, 200).convert("RGBA").save(HERE / "opaque.png", optimize=True)
    (HERE / "deep.png").write_bytes(deep_png(96, 64, GREEN))

    (HERE / "moving.gif").write_bytes(moving_gif())
    small = quarters(40, 20)
    small.save(HERE / "simple.webp")
    small.save(HERE / "exact.webp", lossless=True)
    small.save(HERE / "turned.webp", exif=turned())
    small.save(HERE / "turned.avif", exif=turned())
    small.save(HERE / "simple.bmp")
    quarters(64, 64).save(HERE / "sizes.ico", sizes=[(16, 16), (32, 32), (64, 64)])
    as_stored(quarters(40, 60)).save(HERE / "turned.tif", compression="tiff_lzw", exif=turned())
    first, second = (Image.new("RGB", (20, 10), color) for color in (RED, BLUE))
    for name in ("pages.tif", "moving.png", "moving.webp"):
        first.save(HERE / name, save_all=True, append_images=[second])
    (HERE / "camera.dng").write_bytes(camera_raw())
    (HERE / "layers.psd").write_bytes(photoshop(big=False))
    (HERE / "layers.psb").write_bytes(photoshop(big=True))


if __name__ == "__main__":
    main()
