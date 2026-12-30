// Writes listing frames for sample data and tests. The host has the real encoder.
import type { FileKind } from "./generated";
import { HEADER_LEN, KINDS, MAGIC } from "./listing";

export interface SampleEntry {
  name: string;
  kind: FileKind;
  size?: number;
  modifiedMs?: number;
  createdMs?: number;
  attributes?: number;
}

type Head = [type: number, listing: number, revision: number, first: number, count: number];

function pack(head: Head, extra: number, complete: boolean, columns: ArrayBufferView[]) {
  const padded = (bytes: number) => (bytes + 7) & ~7;
  const total = columns.reduce((sum, column) => sum + padded(column.byteLength), HEADER_LEN);
  const out = new Uint8Array(total);
  new Uint32Array(out.buffer, 0, HEADER_LEN / 4).set([MAGIC, ...head, extra, complete ? 1 : 0]);
  let at = HEADER_LEN;
  for (const column of columns) {
    out.set(new Uint8Array(column.buffer, column.byteOffset, column.byteLength), at);
    at += padded(column.byteLength);
  }
  return out.buffer;
}

export function encodeEntries(
  listing: number,
  revision: number,
  first: number,
  entries: readonly SampleEntry[],
): ArrayBuffer {
  const offsets = new Uint32Array(entries.length + 1);
  entries.forEach(({ name }, i) => {
    offsets[i + 1] = (offsets[i] ?? 0) + name.length;
  });
  const names = new Uint16Array(offsets[entries.length] ?? 0);
  entries.forEach(({ name }, i) => {
    const start = offsets[i] ?? 0;
    for (let c = 0; c < name.length; c++) names[start + c] = name.charCodeAt(c);
  });
  const extension = ({ name, kind }: SampleEntry) => {
    const dot = name.lastIndexOf(".");
    return kind === "folder" || dot <= 0 ? 0 : name.length - dot;
  };
  return pack([1, listing, revision, first, entries.length], names.length, false, [
    Float64Array.from(entries, (e) => e.size ?? Number.NaN),
    Float64Array.from(entries, (e) => e.modifiedMs ?? Number.NaN),
    Float64Array.from(entries, (e) => e.createdMs ?? Number.NaN),
    Uint32Array.from(entries, (e) => e.attributes ?? 0),
    offsets,
    Uint16Array.from(entries, extension),
    Uint8Array.from(entries, (e) => KINDS.indexOf(e.kind)),
    names,
  ]);
}

export function encodeOrder(
  listing: number,
  revision: number,
  totalEntries: number,
  order: Uint32Array,
  complete: boolean,
): ArrayBuffer {
  return pack([2, listing, revision, 0, order.length], totalEntries, complete, [order]);
}
