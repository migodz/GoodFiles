"""Makes the files in this folder: python3 make.py. Needs Pillow with AVIF and WebP, and ffmpeg
with libx264, libx265, libvpx, libopus, libvorbis, libmp3lame and libaom.

The sound is quiet in its first half and loud in its second. The videos show red, green, blue,
white and black for an equal time each, so that a test can tell where a picture comes from.
"""

import io
import struct
import subprocess
import zlib
from pathlib import Path

from PIL import Image, ImageCms, PngImagePlugin
from PIL.TiffImagePlugin import IFDRational

HERE = Path(__file__).parent
QUIET, LOUD = 0.1, 0.8
COLORS = ["0xDC1E1E", "0x1EB43C", "0x1E3CDC", "0xF0F0F0", "0x101010"]
TAGS = {
    "title": "夜曲 Nocturne",
    "artist": "Example Ensemble",
    "album": "Test Album",
    "track": "3/12",
    "date": "2021-05-06",
    "genre": "Classical",
}


def ffmpeg(*args):
    quiet = ["ffmpeg", "-hide_banner", "-loglevel", "error", "-y"]
    exact = ["-fflags", "+bitexact", "-flags:v", "+bitexact", "-flags:a", "+bitexact"]
    *before, name = args
    subprocess.run([*quiet, *before, *exact, HERE / name], check=True)


def sound(seconds, rate=22050):
    half = f"if(lt(t\\,{seconds / 2})\\,{QUIET}\\,{LOUD})"
    return ["-f", "lavfi", "-i", f"aevalsrc=sin(2*PI*440*t)*{half}:d={seconds}:s={rate}"]


def picture(width, height, seconds, rate):
    each = seconds / len(COLORS)
    parts = "".join(f"color={c}:s={width}x{height}:d={each}:r={rate}[c{i}];" for i, c in enumerate(COLORS))
    names = "".join(f"[c{i}]" for i in range(len(COLORS)))
    return ["-f", "lavfi", "-i", f"{parts}{names}concat=n={len(COLORS)},drawbox=w=iw:h=16:color=gray:t=fill,format=yuv420p"]


def tags(tags=TAGS):
    return [part for key, value in tags.items() for part in ("-metadata", f"{key}={value}")]


def cover():
    path = HERE / "cover.png"
    Image.new("RGB", (60, 60), (30, 60, 220)).save(path)
    return path


def sounds():
    art = cover()
    with_cover = ["-i", art, "-map", "0:a", "-map", "1:v", "-c:v", "copy", "-disposition:v", "attached_pic"]
    ffmpeg(*sound(3), *with_cover, *tags(), "-c:a", "libmp3lame", "-b:a", "32k", "-ac", "1", "-id3v2_version", "3", "tagged.mp3")
    ffmpeg(*sound(3), *tags(), "-c:a", "libmp3lame", "-q:a", "9", "-ac", "2", "-id3v2_version", "4", "variable.mp3")
    # As old programs wrote them: no header, and a tag at the end in the encoding of the system.
    ffmpeg(*sound(3), "-c:a", "libmp3lame", "-b:a", "24k", "-write_xing", "0", "-id3v2_version", "0", "old.mp3")
    old = "".encode()
    for text, length in (("夜曲", 30), ("示例乐团", 30), ("测试专辑", 30), ("1998", 4), ("", 28)):
        old += text.encode("gbk").ljust(length, b"\0")
    old = b"TAG" + old + bytes([0, 7, 32])
    path = HERE / "old.mp3"
    path.write_bytes(path.read_bytes() + old)
    ffmpeg(*sound(3), *with_cover, *tags(), "-c:a", "aac", "-b:a", "32k", "tagged.m4a")
    ffmpeg(*sound(3), "-c:a", "aac", "-b:a", "32k", "-f", "adts", "plain.aac")
    ffmpeg(*sound(3, 8000), *with_cover, *tags(), "-c:a", "flac", "-sample_fmt", "s16", "tagged.flac")
    ffmpeg(*sound(3), *tags(), "-c:a", "libvorbis", "-q:a", "0", "tagged.ogg")
    ffmpeg(*sound(3, 48000), *tags(), "-c:a", "libopus", "-b:a", "16k", "tagged.opus")
    ffmpeg(*sound(3, 8000), *tags(), "-c:a", "adpcm_ima_wav", "packed.wav")
    ffmpeg(*sound(1, 8000), "-c:a", "pcm_s16le", "plain.wav")
    ffmpeg(*sound(3), *tags(), "-c:a", "wmav2", "-b:a", "32k", "tagged.wma")
    art.unlink()


def videos():
    x264 = ["-c:v", "libx264", "-preset", "veryslow", "-crf", "35", "-g", "10"]
    aac = ["-c:a", "aac", "-b:a", "16k"]
    source = [*picture(96, 64, 5, 10), *sound(5)]
    ffmpeg(*source, *x264, *aac, "-movflags", "+faststart", "-metadata", "title=Colours", "upright.mp4")
    # Stored on its side, as phones do.
    ffmpeg("-display_rotation", "90", "-i", HERE / "upright.mp4", "-c", "copy", "turned.mp4")
    ffmpeg(*source, *x264, *aac, "-movflags", "+frag_keyframe+empty_moov", "fragments.mp4")
    ffmpeg(*picture(96, 64, 2, 25), "-c:v", "libx265", "-crf", "40", "-tag:v", "hvc1", "-x265-params", "log-level=none", "modern.mp4")
    vp9 = ["-c:v", "libvpx-vp9", "-crf", "50", "-b:v", "0", "-g", "10"]
    opus = ["-c:a", "libopus", "-b:a", "16k"]
    art = cover()
    attached = ["-attach", art, "-metadata:s:t", "mimetype=image/png"]
    ffmpeg(*source, *vp9, *opus, *tags(), *attached, "tagged.mkv")
    # Without a duration, as a browser records.
    ffmpeg(*source, *vp9, *opus, "-live", "1", "recorded.webm")
    art.unlink()
    ffmpeg(*picture(96, 64, 2, 25), "-c:v", "libaom-av1", "-crf", "50", "-cpu-used", "8", "newest.webm")
    old = ["-c:v", "mpeg4", "-q:v", "20", "-c:a", "libmp3lame", "-b:a", "24k", "-ar", "22050"]
    ffmpeg(*picture(96, 64, 5, 10), *sound(5), *old, "-metadata", "title=Colours", "old.avi")
    ffmpeg(*picture(96, 64, 5, 10), *sound(5), "-c:v", "wmv2", "-q:v", "20", "-c:a", "wmav2", "-b:a", "32k", *tags(), "old.wmv")


def subtitles():
    lines = "1\n00:00:01,000 --> 00:00:02,500\n<i>你好</i>，世界 &\n第二行\n\n2\n00:00:03,000 --> 00:00:04,000\n<font color=red>红色</font> 1 < 2\n"
    (HERE / "upright.zh-CN.srt").write_bytes(lines.encode("gbk"))
    (HERE / "upright.en.vtt").write_text("WEBVTT\n\nNOTE nothing\n\nintro\n00:01.000 --> 00:02.500 line:0\n<b>Hello</b>\n", "utf-8")
    script = """[Script Info]
Title: Test

[Events]
Format: Layer, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text
Dialogue: 0,0:00:03.00,0:00:04.00,Default,,0,0,0,,{\\i1}Second{\\i0}, with a comma\\Nand a line
Dialogue: 0,0:00:01.00,0:00:02.50,Default,,0,0,0,,{\\pos(1,2)}First
Dialogue: 0,0:00:05.00,0:00:06.00,Default,,0,0,0,,{\\p1}m 0 0 l 10 0{\\p0}
"""
    (HERE / "upright.ass").write_bytes(script.encode("utf-16"))


def box(kind, *contents):
    contents = b"".join(contents)
    return struct.pack(">I", 8 + len(contents)) + kind + contents


def exif(zone=True):
    data = Image.Exif()
    data[0x010F], data[0x0110] = "Example", "Example Camera 1"
    data[0x0112] = 6
    data[0x011A] = data[0x011B] = 300.0
    data[0x0128] = 2
    data[0x013B] = "Example Author"
    data[0x4746] = 4
    data[0x9C9B] = "雪山 Peak\0".encode("utf-16-le")
    details = data.get_ifd(0x8769)
    details[0x829A] = IFDRational(1, 250)
    details[0x829D] = IFDRational(28, 10)
    details[0x8827] = 400
    details[0x9003] = "2024:07:01 18:30:15"
    if zone:
        details[0x9011] = "+08:00"
    details[0x920A] = IFDRational(35, 1)
    details[0xA001] = 1
    details[0xA434] = "Example 35mm F2.8"
    place = data.get_ifd(0x8825)
    place[1], place[2] = "S", (33.0, 51.0, 24.0)
    place[3], place[4] = "E", (151.0, 12.0, 36.0)
    return data


XMP = b"""<?xpacket begin='' id='W5M0MpCehiHzreSzNTczkc9d'?>
<x:xmpmeta xmlns:x='adobe:ns:meta/'><rdf:RDF xmlns:rdf='http://www.w3.org/1999/02/22-rdf-syntax-ns#'>
<rdf:Description xmlns:xmp='http://ns.adobe.com/xap/1.0/' xmlns:dc='http://purl.org/dc/elements/1.1/' xmp:Rating='5'>
<dc:title><rdf:Alt><rdf:li xml:lang='x-default'>Harbour &amp; Sea</rdf:li></rdf:Alt></dc:title>
<dc:creator><rdf:Seq><rdf:li>First Author</rdf:li><rdf:li>Second Author</rdf:li></rdf:Seq></dc:creator>
</rdf:Description></rdf:RDF></x:xmpmeta>
<?xpacket end='w'?>"""


def photos():
    photo = Image.new("RGB", (60, 40), (30, 180, 60))
    profile = ImageCms.ImageCmsProfile(ImageCms.createProfile("sRGB")).tobytes()
    photo.save(HERE / "photo.jpg", exif=exif())
    photo.save(HERE / "local.jpg", exif=exif(zone=False), icc_profile=profile, xmp=XMP)
    photo.save(HERE / "photo.webp", exif=exif(), icc_profile=profile, xmp=XMP)
    photo.save(HERE / "photo.avif", exif=exif(), xmp=XMP)
    photo.save(HERE / "photo.tif", exif=exif(), compression="tiff_lzw")
    text = PngImagePlugin.PngInfo()
    text.add_text("Title", "Harbour")
    text.add_text("Author", "Example Author")
    photo.save(HERE / "photo.png", exif=exif(), pnginfo=text, icc_profile=profile, dpi=(144, 144))
    canon()


def canon():
    """The parts of a CR3 file that tell about the picture; its sensor data is left out."""

    def directory(entries):
        later, values = b"", b""
        start = 8 + 2 + 12 * len(entries) + 4
        for tag, kind, count, value in entries:
            if len(value) > 4:
                place = struct.pack("<I", start + len(later))
                later += value + bytes(len(value) % 2)
                value = place
            values += struct.pack("<HHI", tag, kind, count) + value.ljust(4, b"\0")
        return b"II*\0" + struct.pack("<IH", 8, len(entries)) + values + bytes(4) + later

    text = lambda tag, value: (tag, 2, len(value) + 1, value.encode() + b"\0")
    camera = directory([text(0x010F, "Example"), text(0x0110, "Example Mirrorless")])
    details = directory([
        (0x829A, 5, 1, struct.pack("<II", 1, 30)),
        (0x8827, 3, 1, struct.pack("<H", 800)),
        text(0x9003, "2024:07:01 18:30:15"),
        text(0x9011, "+02:00"),
    ])
    place = directory([
        text(1, "N"), (2, 5, 3, struct.pack("<6I", 48, 1, 30, 1, 0, 1)),
        text(3, "W"), (4, 5, 3, struct.pack("<6I", 2, 1, 15, 1, 0, 1)),
    ])
    canon = bytes.fromhex("85c0b687820f11e08111f4ce462b6a48")
    parts = [box(b"CMT1", camera), box(b"CMT2", details), box(b"CMT4", place)]
    file = box(b"ftyp", b"crx \0\0\0\1crx isom") + box(b"moov", box(b"uuid", canon, *parts))
    (HERE / "photo.cr3").write_bytes(file)


if __name__ == "__main__":
    sounds()
    videos()
    subtitles()
    photos()
