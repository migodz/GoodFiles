// Sizes and addresses of the pictures of a folder, asked for near the visible part first.
import type { Listing, VisualInfo } from "@goodfiles/contracts";
import { call } from "../../core/bridge";
import { askUntil } from "../../core/requests";

export type Entry = NonNullable<ReturnType<Listing["entryAt"]>>;

/** For one request. */
const BATCH = 100;
const AT_ONCE = 2;
/** Rows before and after the visible ones that are asked for as well. */
const AHEAD = 200;
/** In folders with at most this many items everything is read, so that nothing moves later. */
const ALL = 5000;

/** Ratios of folders that were seen lately, for the way back to the same position. */
const FOLDERS_KEPT = 8;
const seen = new Map<string, Map<string, number>>();

function ratiosOf(path: string): Map<string, number> {
  const ratios = seen.get(path) ?? new Map<string, number>();
  seen.delete(path);
  seen.set(path, ratios);
  const [oldest] = seen.keys();
  if (seen.size > FOLDERS_KEPT && oldest !== undefined) seen.delete(oldest);
  return ratios;
}

interface Known {
  info: VisualInfo;
  /** Of the file when it was asked for. */
  modifiedMs: number | null;
  size: number | null;
  /** `version` of the folder in which the file was compared last. */
  checked: number;
}

/** Without a picture, or when its size cannot be read. */
const NONE: VisualInfo = {
  url: null,
  width: 0,
  height: 0,
  durationMs: null,
  approximate: false,
};

const ratio = ({ width, height }: VisualInfo) =>
  width > 0 && height > 0 ? width / height : undefined;

export interface VisualsOptions {
  listing: Listing;
  path: string;
  /** Reading much of a slow location costs more than it helps. */
  slow: boolean;
  /** Sizes are there for these rows, see `use`. */
  arrived: (rows: readonly number[]) => void;
}

export class Visuals {
  readonly #options: VisualsOptions;
  readonly #known = new Map<number, Known>();
  readonly #asked = new Map<AbortController, readonly number[]>();
  /** Being asked for, by entry number. */
  readonly #waiting = new Set<number>();
  /** By name, for the next visit. */
  readonly #remembered: Map<string, number>;
  /** Names that were known when the folder was opened, and the sizes of their entries. */
  readonly #names: ReadonlySet<string>;
  readonly #earlier = new Map<number, number>();
  #recalled = -1;
  /** Their sizes are known, but not used before `use` is called. */
  readonly #withheld = new Set<number>();
  #version = 0;
  #from = 0;
  #to = 0;
  #folders = 0;
  /** `version` of the folder for which everything is known. */
  #complete = -1;
  #closed = true;

  constructor(options: VisualsOptions) {
    this.#options = options;
    this.#remembered = ratiosOf(options.path);
    this.#names = new Set(this.#remembered.keys());
  }

  open(): void {
    this.#closed = false;
  }

  close(): void {
    this.#closed = true;
    for (const asked of this.#asked.keys()) asked.abort();
  }

  info(id: number): VisualInfo | undefined {
    return this.#known.get(id)?.info;
  }

  /** Width divided by height of the picture in a row, when it is known. */
  ratioOf = (row: number): number | undefined => {
    const id = this.#options.listing.idAt(row);
    if (id === null) return undefined;
    const info = this.#known.get(id)?.info;
    if (info && !this.#withheld.has(id)) return ratio(info);
    return this.#earlier.get(id);
  };

  /** Looks up the sizes from an earlier visit. For every `version` of the folder. */
  recall(version: number): void {
    if (this.#names.size === 0 || version === this.#recalled) return;
    this.#recalled = version;
    this.#earlier.clear();
    const { listing } = this.#options;
    for (const id of listing.find(this.#names)) {
      const known = this.#remembered.get(listing.entry(id)?.name ?? "");
      if (known !== undefined) this.#earlier.set(id, known);
    }
  }

  /** From now on `ratioOf` tells what has arrived for these rows, or for all. */
  use(rows?: readonly number[]): void {
    const { listing } = this.#options;
    const ids = rows ? rows.map((row) => listing.idAt(row)) : [...this.#withheld];
    for (const id of ids) {
      const info = id !== null && this.#withheld.delete(id) && this.#known.get(id)?.info;
      const known = info && ratio(info);
      const name = known && listing.entry(id)?.name;
      if (name) this.#remembered.set(name, known);
    }
  }

  /** An answer has come for every file in these rows, or there was none to wait for. */
  answered(from: number, to: number): boolean {
    for (let row = from; row < Math.min(to, this.#options.listing.rows); row++) {
      const id = this.#options.listing.idAt(row);
      if (id !== null && !this.#known.has(id) && !this.#isFolder(row)) return false;
    }
    return true;
  }

  /** Where these rows stand will hardly change any more. */
  placed(from: number, to: number): boolean {
    const { listing } = this.#options;
    if (to === 0) return false;
    for (let row = from; row < Math.min(to, listing.rows); row++) {
      const entry = listing.entryAt(row);
      if (!entry || entry.kind === "folder" || this.#known.has(entry.id)) continue;
      if (!this.#earlier.has(entry.id)) return false;
    }
    return true;
  }

  #isFolder(row: number): boolean {
    return row < this.#folders || this.#options.listing.entryAt(row)?.kind === "folder";
  }

  /** The rows that are visible now. `folders` rows at the beginning are folders. */
  want(from: number, to: number, version: number, folders: number): void {
    this.#from = from;
    this.#to = to;
    this.#version = version;
    this.#folders = folders;
    this.#next();
  }

  /** Asks again for one whose address does not work any more. */
  again(id: number): void {
    const known = this.#known.get(id);
    if (!known) return;
    // Like a file that has changed.
    known.modifiedMs = Number.NaN;
    known.checked = -1;
    this.#complete = -1;
    this.#next();
  }

  #needs(row: number): boolean {
    const id = this.#options.listing.idAt(row);
    if (id === null || this.#waiting.has(id)) return false;
    const known = this.#known.get(id);
    if (known?.checked === this.#version) return false;
    const entry = this.#options.listing.entry(id);
    if (!entry || entry.kind === "folder") return false;
    if (known?.modifiedMs === entry.modifiedMs && known.size === entry.size) {
      known.checked = this.#version;
      return false;
    }
    return true;
  }

  get #readsAll(): boolean {
    return this.#options.listing.rows <= ALL && !this.#options.slow;
  }

  /** Visible rows, then those after and before them, then the rest. Some come twice. */
  *#inOrder(): Generator<number> {
    const { rows } = this.#options.listing;
    const [from, to] = [Math.max(this.#from, this.#folders), Math.min(this.#to, rows)];
    for (let row = from; row < to; row++) yield row;
    // In whole batches, or while scrolling every row would be a request of its own.
    const edge = (row: number, round: (value: number) => number) =>
      this.#folders + round((row - this.#folders) / BATCH) * BATCH;
    const [first, end] = [edge(from - AHEAD, Math.floor), edge(to + AHEAD, Math.ceil)];
    for (let row = Math.max(to, from); row < Math.min(end, rows); row++) yield row;
    for (let row = from - 1; row >= Math.max(first, this.#folders); row--) yield row;
    if (!this.#readsAll) return;
    for (let row = this.#folders; row < rows; row++) yield row;
  }

  #next(): void {
    if (this.#closed || this.#complete === this.#version) return;
    this.#giveUp();
    if (this.#asked.size >= AT_ONCE) return;
    const batch = new Set<number>();
    for (const row of this.#inOrder()) {
      if (this.#needs(row)) batch.add(row);
      if (batch.size === BATCH) break;
    }
    if (batch.size === 0) {
      if (this.#asked.size === 0 && this.#readsAll) this.#complete = this.#version;
      return;
    }
    void this.#ask([...batch]);
    this.#next();
  }

  /** Requests for what was passed long ago make room when something visible is missing. */
  #giveUp(): void {
    if (this.#asked.size < AT_ONCE) return;
    let missing = false;
    for (let row = this.#from; row < this.#to && !missing; row++) missing = this.#needs(row);
    if (!missing) return;
    const near = (row: number) => row >= this.#from - AHEAD && row < this.#to + AHEAD;
    for (const [asked, rows] of this.#asked) if (!rows.some(near)) asked.abort();
  }

  async #ask(rows: readonly number[]): Promise<void> {
    const { listing } = this.#options;
    const entries = rows.map((row) => listing.entryAt(row)).filter((entry) => entry !== null);
    const left = new AbortController();
    this.#asked.set(left, rows);
    for (const { id } of entries) this.#waiting.add(id);
    const version = this.#version;
    const over = () => {
      if (!this.#asked.delete(left)) return;
      for (const { id } of entries) this.#waiting.delete(id);
    };
    // Room for another one at once. What still comes is taken all the same.
    left.signal.addEventListener("abort", over);
    const items = entries.map(({ id }) => ({
      kind: "entry" as const,
      listing: listing.id,
      entry: id,
    }));
    const found = await askUntil(
      left.signal,
      (request) => call("media.visuals", { items, request }),
      (request) => call("media.cancelPreview", { request }),
    ).then(
      (answer) => answer.items,
      () => null,
    );
    const given = !left.signal.aborted;
    over();
    if (this.#closed) return;
    // Without an answer the type icons stay; asked again when the folder is read anew.
    if (found || given) this.#take(entries, found, version);
    this.#next();
  }

  #take(entries: readonly Entry[], found: readonly VisualInfo[] | null, version: number): void {
    entries.forEach(({ id, modifiedMs, size }, i) => {
      const info = found?.[i] ?? NONE;
      this.#known.set(id, { info, modifiedMs, size, checked: version });
      this.#withheld.add(id);
    });
    const ids = new Set(entries.map(({ id }) => id));
    // The order may have changed while the answer was on its way.
    const rows: number[] = [];
    const { listing } = this.#options;
    for (let row = 0; row < listing.rows && rows.length < ids.size; row++) {
      const id = listing.idAt(row);
      if (id !== null && ids.has(id)) rows.push(row);
    }
    this.#options.arrived(rows);
  }
}
