/** Reads and writes icon files of Windows. */

import { crc32, deflateSync, inflateSync } from "node:zlib";
import type { Picture } from "./draw.ts";

const HEADER = 6;
const ENTRY = 16;
const BITMAP_HEADER = 40;
const PNG_START = Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]);

/** Small pictures are bitmaps, which everything in Windows reads; only the largest is a PNG. */
export function writeIcon(pictures: Picture[]): Buffer {
  const images = pictures.map((picture) => ({
    size: picture.size,
    data: (picture.size < 256 ? bitmap : png)(picture),
  }));
  const header = Buffer.alloc(HEADER);
  header.writeUInt16LE(1, 2);
  header.writeUInt16LE(pictures.length, 4);
  let offset = HEADER + ENTRY * pictures.length;
  const entries = images.map(({ size, data }) => {
    const entry = Buffer.alloc(ENTRY);
    // 256 is written as 0.
    entry.writeUInt8(size % 256, 0);
    entry.writeUInt8(size % 256, 1);
    entry.writeUInt16LE(1, 4);
    entry.writeUInt16LE(32, 6);
    entry.writeUInt32LE(data.length, 8);
    entry.writeUInt32LE(offset, 12);
    offset += data.length;
    return entry;
  });
  return Buffer.concat([header, ...entries, ...images.map(({ data }) => data)]);
}

export function readIcon(file: Buffer): Picture[] {
  return Array.from({ length: file.readUInt16LE(4) }, (_, index) => {
    const entry = file.subarray(HEADER + ENTRY * index);
    const offset = entry.readUInt32LE(12);
    const image = file.subarray(offset, offset + entry.readUInt32LE(8));
    const size = entry.readUInt8(0) || 256;
    const isPng = image.subarray(0, 8).equals(PNG_START);
    return { size, pixels: (isPng ? readPng : readBitmap)(image, size) };
  });
}

/** Rows from the bottom, blue first, then one bit for each pixel that is fully transparent. */
function bitmap({ size, pixels }: Picture): Buffer {
  const header = Buffer.alloc(BITMAP_HEADER);
  header.writeUInt32LE(BITMAP_HEADER, 0);
  header.writeInt32LE(size, 4);
  header.writeInt32LE(size * 2, 8);
  header.writeUInt16LE(1, 12);
  header.writeUInt16LE(32, 14);
  const colors = Buffer.alloc(size * size * 4);
  const maskRow = Math.ceil(size / 32) * 4;
  const mask = Buffer.alloc(maskRow * size);
  for (let y = 0; y < size; y++) {
    for (let x = 0; x < size; x++) {
      const from = ((size - 1 - y) * size + x) * 4;
      const [red = 0, green = 0, blue = 0, alpha = 0] = pixels.subarray(from, from + 4);
      colors.set([blue, green, red, alpha], (y * size + x) * 4);
      const byte = y * maskRow + (x >> 3);
      if (alpha === 0) mask.writeUInt8(mask.readUInt8(byte) | (0x80 >> (x & 7)), byte);
    }
  }
  return Buffer.concat([header, colors, mask]);
}

function readBitmap(image: Buffer, size: number): Uint8Array {
  const pixels = new Uint8Array(size * size * 4);
  for (let y = 0; y < size; y++) {
    for (let x = 0; x < size; x++) {
      const from = BITMAP_HEADER + ((size - 1 - y) * size + x) * 4;
      const [blue = 0, green = 0, red = 0, alpha = 0] = image.subarray(from, from + 4);
      pixels.set([red, green, blue, alpha], (y * size + x) * 4);
    }
  }
  return pixels;
}

export function png({ size, pixels }: Picture): Buffer {
  const rows = Buffer.alloc((size * 4 + 1) * size);
  for (let y = 0; y < size; y++) {
    rows.set(pixels.subarray(y * size * 4, (y + 1) * size * 4), y * (size * 4 + 1) + 1);
  }
  const header = Buffer.alloc(13);
  header.writeUInt32BE(size, 0);
  header.writeUInt32BE(size, 4);
  // 8 bits for each of four channels.
  header.set([8, 6], 8);
  const chunks: [string, Buffer][] = [
    ["IHDR", header],
    ["IDAT", deflateSync(rows, { level: 9 })],
    ["IEND", Buffer.alloc(0)],
  ];
  return Buffer.concat([PNG_START, ...chunks.map(([name, data]) => chunk(name, data))]);
}

function chunk(name: string, data: Buffer): Buffer {
  const body = Buffer.concat([Buffer.from(name), data]);
  const length = Buffer.alloc(4);
  length.writeUInt32BE(data.length);
  const check = Buffer.alloc(4);
  check.writeUInt32BE(crc32(body));
  return Buffer.concat([length, body, check]);
}

/** Only what `png` writes. */
function readPng(image: Buffer, size: number): Uint8Array {
  const start = image.indexOf("IDAT");
  const rows = inflateSync(image.subarray(start + 4, start + 4 + image.readUInt32BE(start - 4)));
  const pixels = new Uint8Array(size * size * 4);
  for (let y = 0; y < size; y++) {
    const from = y * (size * 4 + 1) + 1;
    pixels.set(rows.subarray(from, from + size * 4), y * size * 4);
  }
  return pixels;
}
