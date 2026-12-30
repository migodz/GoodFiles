// Reads the binary folder frames written by crates/contracts/src/listing.rs, where the layout
// is documented. Columns are views over the received buffer: nothing is copied or decoded
// until a row is drawn.
import type { FileKind } from "./generated";

export const MAGIC = 0x314c4647; // "GFL1"
export const HEADER_LEN = 32;

/** In the order of the Rust enum's numbers. */
export const KINDS: readonly FileKind[] = [
  "folder",
  "other",
  "image",
  "video",
  "audio",
  "document",
  "spreadsheet",
  "presentation",
  "pdf",
  "text",
  "code",
  "archive",
  "font",
  "design",
  "application",
  "shortcut",
];

export const Attribute = {
  hidden: 1,
  system: 1 << 1,
  readOnly: 1 << 2,
  link: 1 << 3,
  cloudOnly: 1 << 4,
  compressed: 1 << 5,
  encrypted: 1 << 6,
  hasChildren: 1 << 7,
  alwaysKeep: 1 << 8,
  syncing: 1 << 9,
  syncError: 1 << 10,
  inSync: 1 << 11,
  shared: 1 << 12,
} as const;

interface FrameBase {
  listing: number;
  revision: number;
  count: number;
  complete: boolean;
}

export interface EntriesFrame extends FrameBase {
  type: "entries";
  first: number;
  size: Float64Array;
  modified: Float64Array;
  created: Float64Array;
  attributes: Uint32Array;
  nameOffset: Uint32Array;
  extensionLength: Uint16Array;
  kind: Uint8Array;
  names: Uint16Array;
}

export interface OrderFrame extends FrameBase {
  type: "order";
  totalEntries: number;
  order: Uint32Array;
}

export type Frame = EntriesFrame | OrderFrame;

export function decodeFrame(buffer: ArrayBuffer): Frame {
  const word = new Uint32Array(buffer, 0, HEADER_LEN / 4);
  const [magic, type, listing, revision, first, count, extra, flags] = word as unknown as number[];
  if (magic !== MAGIC || count === undefined || extra === undefined) {
    throw new Error("Unknown listing frame");
  }
  const base = {
    listing: listing ?? 0,
    revision: revision ?? 0,
    count,
    complete: ((flags ?? 0) & 1) !== 0,
  };
  let at = HEADER_LEN;
  const next = (bytes: number) => {
    const start = at;
    at = (at + bytes + 7) & ~7;
    return start;
  };
  if (type === 2) {
    return {
      ...base,
      type: "order",
      totalEntries: extra,
      order: new Uint32Array(buffer, next(count * 4), count),
    };
  }
  return {
    ...base,
    type: "entries",
    first: first ?? 0,
    size: new Float64Array(buffer, next(count * 8), count),
    modified: new Float64Array(buffer, next(count * 8), count),
    created: new Float64Array(buffer, next(count * 8), count),
    attributes: new Uint32Array(buffer, next(count * 4), count),
    nameOffset: new Uint32Array(buffer, next((count + 1) * 4), count + 1),
    extensionLength: new Uint16Array(buffer, next(count * 2), count),
    kind: new Uint8Array(buffer, next(count), count),
    names: new Uint16Array(buffer, next(extra * 2), extra),
  };
}

export interface Entry {
  /** Entry number, the `entry` of an `ItemRef`. */
  id: number;
  name: string;
  /** Includes the dot; empty when there is none. */
  extension: string;
  kind: FileKind;
  size: number | null;
  modifiedMs: number | null;
  createdMs: number | null;
  attributes: number;
}

const known = (value: number | undefined) =>
  value === undefined || Number.isNaN(value) ? null : value;

/** All frames of one open folder, readable by row. */
export class Listing {
  readonly id: number;
  #chunks: EntriesFrame[] = [];
  #order: OrderFrame | null = null;
  #revision = 0;
  #closed = false;

  constructor(id: number) {
    this.id = id;
  }

  /**
   * Returns false for a frame that is older than what is shown, or that comes after `close`.
   * The listing owns the frames that it takes, and frees them.
   */
  apply(frame: Frame): boolean {
    if (this.#closed || frame.listing !== this.id) return false;
    if (frame.type === "order") {
      if (this.#order && frame.revision < this.#order.revision) return false;
      this.#order = frame;
    } else {
      const replaces = (a: EntriesFrame, b: EntriesFrame) =>
        a.revision >= b.revision && a.first <= b.first && a.first + a.count >= b.first + b.count;
      if (this.#chunks.some((chunk) => chunk.revision > frame.revision && replaces(chunk, frame))) {
        return false;
      }
      const kept = this.#chunks.filter((chunk) => !replaces(frame, chunk));
      const gone = this.#chunks.filter((chunk) => !kept.includes(chunk) && chunk !== frame);
      this.#chunks = [...kept, frame].sort((a, b) => a.revision - b.revision);
      gone.forEach(free);
    }
    this.#revision = Math.max(this.#revision, frame.revision);
    return true;
  }

  /** Gives the memory back. The rows keep their numbers, but have no entries any more. */
  close(): void {
    this.#closed = true;
    const gone = this.#chunks;
    this.#chunks = [];
    gone.forEach(free);
  }

  get revision(): number {
    return this.#revision;
  }

  /** Number of rows after filtering. */
  get rows(): number {
    return this.#order?.count ?? 0;
  }

  get complete(): boolean {
    return this.#order?.complete ?? false;
  }

  entryAt(row: number): Entry | null {
    const id = this.idAt(row);
    return id === null ? null : this.entry(id);
  }

  /** Entry number of a row. */
  idAt(row: number): number | null {
    return this.#order?.order[row] ?? null;
  }

  /** Row that shows an entry, -1 when it is not shown. */
  rowOf(id: number): number {
    return this.#order?.order.indexOf(id) ?? -1;
  }

  /** Entry numbers of the rows from `first` up to, not including, `end`. */
  ids(first = 0, end = this.rows): Uint32Array {
    return this.#order?.order.subarray(first, end) ?? new Uint32Array();
  }

  entry(id: number): Entry | null {
    const chunk = this.#chunkOf(id);
    return chunk ? read(chunk, id - chunk.first, id) : null;
  }

  /** Names of many entries at once, without reading the entries one by one. */
  names(ids: Uint32Array): Set<string> {
    const names = new Set<string>();
    for (const id of ids) {
      const chunk = this.#chunkOf(id);
      if (!chunk) continue;
      const i = id - chunk.first;
      names.add(textOf(chunk).slice(chunk.nameOffset[i], chunk.nameOffset[i + 1]));
    }
    return names;
  }

  /** The kinds among many entries, without reading the entries one by one. */
  kinds(ids: Uint32Array): Set<FileKind> {
    const kinds = new Set<FileKind>();
    for (const id of ids) {
      const chunk = this.#chunkOf(id);
      if (chunk) kinds.add(KINDS[chunk.kind[id - chunk.first] ?? 1] ?? "other");
    }
    return kinds;
  }

  /** Size of these entries together, as far as it is known; folders have none. */
  bytes(ids: Uint32Array): number {
    let sum = 0;
    for (const id of ids) {
      const chunk = this.#chunkOf(id);
      if (chunk) sum += known(chunk.size[id - chunk.first]) ?? 0;
    }
    return sum;
  }

  /** Entry numbers of the items that are shown and have one of these names. */
  find(names: ReadonlySet<string>): Uint32Array {
    const found = new Set<number>();
    const lengths = new Set(Array.from(names, (name) => name.length));
    for (const chunk of this.#chunks) {
      const { first, count, nameOffset } = chunk;
      const text = textOf(chunk);
      let start = 0;
      for (let i = 0; i < count; i++) {
        const end = nameOffset[i + 1] ?? start;
        const same = lengths.has(end - start) && names.has(text.slice(start, end));
        if (same && this.#chunkOf(first + i) === chunk) found.add(first + i);
        start = end;
      }
    }
    return found.size > 0 ? this.ids().filter((id) => found.has(id)) : new Uint32Array();
  }

  /** Whether an item that is shown has this name, whatever the letter case. */
  has(name: string): boolean {
    const wanted = name.toLowerCase();
    for (const chunk of this.#chunks) {
      const { first, count, nameOffset } = chunk;
      const text = lowerOf(chunk);
      let start = 0;
      for (let i = 0; i < count; i++) {
        const end = nameOffset[i + 1] ?? start;
        const isSame =
          text === null
            ? textOf(chunk).slice(start, end).toLowerCase() === wanted
            : end - start === wanted.length && text.startsWith(wanted, start);
        if (isSame && this.#chunkOf(first + i) === chunk && this.rowOf(first + i) >= 0) return true;
        start = end;
      }
    }
    return false;
  }

  /** Later chunks replace earlier ones, so search from the end. */
  #chunkOf(id: number): EntriesFrame | undefined {
    for (let i = this.#chunks.length - 1; i >= 0; i--) {
      const chunk = this.#chunks[i];
      if (chunk && id >= chunk.first && id < chunk.first + chunk.count) return chunk;
    }
    return undefined;
  }
}

/**
 * Gives the memory of a frame back at once. The garbage collector hardly notices it: it sees
 * a small object that refers to several megabytes, and with every refresh there is another one.
 */
function free({ names }: EntriesFrame): void {
  (names.buffer as ArrayBuffer).transfer(0);
}

const decoder = new TextDecoder("utf-16le", { ignoreBOM: true });
const texts = new WeakMap<EntriesFrame, string>();

/** All names of a chunk as one text, which takes far less time than one text for each. */
function textOf(chunk: EntriesFrame): string {
  let text = texts.get(chunk);
  if (text === undefined) {
    text = decoder.decode(chunk.names);
    texts.set(chunk, text);
  }
  return text;
}

const lowers = new WeakMap<EntriesFrame, string | null>();

/** The same in lower case, `null` when that has moved the names to other places. */
function lowerOf(chunk: EntriesFrame): string | null {
  let lower = lowers.get(chunk);
  if (lower === undefined) {
    const text = textOf(chunk);
    lower = text.toLowerCase();
    if (lower.length !== text.length) lower = null;
    lowers.set(chunk, lower);
  }
  return lower;
}

function read(chunk: EntriesFrame, i: number, id: number): Entry {
  const start = chunk.nameOffset[i] ?? 0;
  const end = chunk.nameOffset[i + 1] ?? start;
  const name = String.fromCharCode(...chunk.names.subarray(start, end));
  const extension = chunk.extensionLength[i] ?? 0;
  return {
    id,
    name,
    extension: extension > 0 ? name.slice(-extension) : "",
    kind: KINDS[chunk.kind[i] ?? 1] ?? "other",
    size: known(chunk.size[i]),
    modifiedMs: known(chunk.modified[i]),
    createdMs: known(chunk.created[i]),
    attributes: chunk.attributes[i] ?? 0,
  };
}
