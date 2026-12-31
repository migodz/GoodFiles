"""Makes the pictures in this folder: python3 make.py. Needs Pillow with AVIF and WebP.

They carry what cameras and programs write besides the pixels. The colours are flat, so that a
test can compare them after compression.
"""

import io
import struct
import sys
from pathlib import Path

from PIL import Image

HERE = Path(__file__).parent
sys.path.insert(0, str(HERE.parent / "pictures"))

from make import as_stored, profile, quarters  # noqa: E402

ASCII, SHORT, LONG, RATIONAL, UNDEFINED = 2, 3, 4, 5, 7
XMP = (
    '<?xpacket begin="" id="W5M0MpCehiHzreSzNTczkc9d"?><x:xmpmeta xmlns:x="adobe:ns:meta/">'
    '<rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#"><rdf:Description'
    ' xmlns:tiff="http://ns.adobe.com/tiff/1.0/" xmlns:dc="http://purl.org/dc/elements/1.1/"'
    ' tiff:Orientation="{}"><dc:title><rdf:Alt><rdf:li xml:lang="x-default">Four colours'
    "</rdf:li></rdf:Alt></dc:title></rdf:Description></rdf:RDF></x:xmpmeta><?xpacket end=\"w\"?>"
)


def small_copy():
    out = io.BytesIO()
    as_stored(quarters(80, 120)).save(out, "JPEG", quality=70)
    return out.getvalue()


def exif(width, height, orientation, copy=b""):
    """In the order of Motorola, as most cameras write it."""
    data = bytearray(b"MM\0*\0\0\0\x08")

    def pack(kind, value):
        if kind == ASCII:
            value = value.encode() + b"\0"
        if kind in (ASCII, UNDEFINED):
            return len(value), value
        if kind == RATIONAL:
            return len(value) // 2, struct.pack(f">{len(value)}I", *value)
        return len(value), struct.pack(f">{len(value)}{'H' if kind == SHORT else 'I'}", *value)

    def directory(entries):
        """Returns where the position of the next one belongs."""
        start = len(data)
        data.extend(struct.pack(">H", len(entries)) + bytes(12 * len(entries) + 4))
        places = {}
        for number, (tag, kind, value) in enumerate(sorted(entries, key=lambda entry: entry[0])):
            count, value = pack(kind, value)
            at = start + 2 + 12 * number
            struct.pack_into(">HHI", data, at, tag, kind, count)
            places[tag] = at + 8
            if len(value) <= 4:
                data[at + 8 : at + 8 + len(value)] = value
            else:
                struct.pack_into(">I", data, at + 8, len(data))
                data.extend(value + bytes(len(value) % 2))
        return start + 2 + 12 * len(entries), places

    following, places = directory(
        [
            (0x10F, ASCII, "Example"),
            (0x110, ASCII, "Camera One"),
            (0x112, SHORT, (orientation,)),
            (0x11A, RATIONAL, (300, 1)),
            (0x11B, RATIONAL, (300, 1)),
            (0x128, SHORT, (2,)),
            (0x132, ASCII, "2026:05:04 10:20:30"),
            (0x8298, ASCII, "CC0"),
            (0x8769, LONG, (0,)),
            (0x8825, LONG, (0,)),
        ]
    )
    struct.pack_into(">I", data, places[0x8769], len(data))
    directory(
        [
            (0x829A, RATIONAL, (1, 250)),
            (0x829D, RATIONAL, (28, 10)),
            (0x8827, SHORT, (100,)),
            (0x9003, ASCII, "2026:05:04 10:20:30"),
            (0x927C, UNDEFINED, b"Example notes of the maker"),
            (0xA002, LONG, (width,)),
            (0xA003, LONG, (height,)),
        ]
    )
    struct.pack_into(">I", data, places[0x8825], len(data))
    directory([(1, ASCII, "N"), (2, RATIONAL, (47, 1, 33, 1, 0, 1)), (3, ASCII, "E"), (4, RATIONAL, (7, 1, 35, 1, 0, 1))])
    if copy:
        struct.pack_into(">I", data, following, len(data))
        _, places = directory([(0x103, SHORT, (6,)), (0x201, LONG, (0,)), (0x202, LONG, (len(copy),))])
        struct.pack_into(">I", data, places[0x201], len(data))
        data.extend(copy)
    return bytes(data)


def photo():
    """A photo of a camera held on its side, with everything that a file can say."""
    out = io.BytesIO()
    as_stored(quarters(400, 600)).save(out, "JPEG", quality=92, subsampling=0)
    picture = out.getvalue()
    title = b"\x1c\x02\x05" + struct.pack(">H", 12) + b"Four colours"
    title += bytes(len(title) % 2)
    parts = (
        (0xE1, b"Exif\0\0" + exif(600, 400, 6, small_copy())),
        (0xE1, b"http://ns.adobe.com/xap/1.0/\0" + XMP.format(6).encode()),
        (0xE2, b"ICC_PROFILE\0\1\1" + profile()),
        (0xED, b"Photoshop 3.0\0" + b"8BIM\x04\x04\0\0" + struct.pack(">I", len(title)) + title),
        (0xFE, b"A comment"),
    )
    head = b"".join(struct.pack(">BBH", 0xFF, kind, len(part) + 2) + part for kind, part in parts)
    # Behind the first segment, which the encoder has written.
    first = 4 + struct.unpack(">H", picture[4:6])[0] - 2 + 2
    return picture[:first] + head + picture[first:]


def main():
    (HERE / "photo.jpg").write_bytes(photo())
    small = quarters(60, 40)
    described = {"exif": exif(60, 40, 1), "xmp": XMP.format(1).encode(), "icc_profile": profile()}
    small.save(HERE / "described.avif", **described)
    small.save(HERE / "described.webp", **described)
    pages = [quarters(30, 20), quarters(30, 20)]
    pages[0].save(HERE / "pages.tif", save_all=True, append_images=pages[1:])


if __name__ == "__main__":
    main()
