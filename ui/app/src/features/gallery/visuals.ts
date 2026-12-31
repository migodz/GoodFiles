// Sizes and addresses of the pictures of a folder, asked for near the visible part first.
import { Attribute, type Listing, type VisualInfo } from "@goodfiles/contracts";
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

/** Entries that are compared with what is known in one go. The others follow in the next task. */
const READ_AT_ONCE = 500;
/** While more than `AHEAD` rows pass in this time, nothing is asked for. */
const CALM_MS = 100;

/**
 * Ratios of a folder that was seen lately, for the way back to the same position. By name as long
 * as it is small, and then also right when files were added. To look for all names of a large one
 * takes too long.
 */
interface Visit {
  names: Map<string, number>;
  spans: Map<number, Span>;
}
const FOLDERS_KEPT = 8;
const visits = new Map<string, Visit>();

/**
 * Ratios of `SPAN` entry numbers in a row. They still belong to the same files when the first and
 * the last name do: a file that comes or goes changes the numbers of all that follow.
 */
interface Span {
  ends: readonly [string | undefined, string | undefined];
  ratios: Float32Array;
}
const SPAN = 100;

const endsOf = (listing: Listing, span: number): Span["ends"] => [
  listing.entry(span * SPAN)?.name,
  listing.entry(span * SPAN + SPAN - 1)?.name,
];

function visitOf(path: string): Visit {
  const visit = visits.get(path) ?? { names: new Map(), spans: new Map() };
  visits.delete(path);
  visits.set(path, visit);
  const [oldest] = visits.keys();
  if (visits.size > FOLDERS_KEPT && oldest !== undefined) visits.delete(oldest);
  return visit;
}

interface Known {
  info: VisualInfo;
  /** Of the file when it was asked for. */
  modifiedMs: number | null;
  size: number | null;
  /** Pictures that are only online often have no thumbnail. */
  online: boolean;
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
/** No file is the same as this. */
const NOTHING: Known = {
  info: NONE,
  modifiedMs: Number.NaN,
  size: null,
  online: false,
  checked: -1,
};

/** 0 when it is not known. */
const ratio = ({ width, height }: VisualInfo) => (width > 0 && height > 0 ? width / height : 0);
const isOnline = ({ attributes }: Entry) => (attributes & Attribute.cloudOnly) !== 0;

export interface VisualsOptions {
  listing: Listing;
  path: string;
  /** Reading much of a slow location costs more than it helps. */
  slow: boolean;
  /**
   * Answers are there for these rows, and their sizes after `use`. Only the arrangements `rows`
   * and `masonry` depend on them.
   */
  arrived: (rows: readonly number[]) => void;
}

export class Visuals {
  readonly #options: VisualsOptions;
  readonly #known = new Map<number, Known>();
  /** Entry numbers of each request. Rows may be others when the answer comes. */
  readonly #asked = new Map<AbortController, ReadonlySet<number>>();
  /** Being asked for, by entry number. */
  readonly #waiting = new Set<number>();
  /** For the next visit, and from the one before. */
  readonly #visit: Visit;
  /** From the visit before, and not in use yet. */
  readonly #spans: Map<number, Span>;
  #recalls: boolean;
  /** Too large for names. Stays so while it is filtered. */
  #large = false;
  /** In use, by entry number. 0 when it is not known. */
  #ratios = new Float32Array();
  /** Their sizes are known, but not used before `use` is called. */
  readonly #withheld = new Set<number>();
  #version = 0;
  #from = 0;
  #to = 0;
  #folders = 0;
  /** `version` of the folder for which everything is known. */
  #complete = -1;
  #closed = true;
  /** When many rows passed at once for the last time. */
  #jumped = Number.NEGATIVE_INFINITY;
  /** Passing rows are counted from this one, since then. */
  #start = { row: 0, time: Number.NEGATIVE_INFINITY };
  /** Goes on asking. */
  #later: ReturnType<typeof setTimeout> | undefined;

  constructor(options: VisualsOptions) {
    this.#options = options;
    this.#visit = visitOf(options.path);
    this.#spans = new Map(this.#visit.spans);
    this.#recalls = this.#spans.size > 0;
  }

  open(): void {
    this.#closed = false;
  }

  close(): void {
    this.#closed = true;
    clearTimeout(this.#later);
    this.#later = undefined;
    for (const asked of this.#asked.keys()) asked.abort();
  }

  info(id: number): VisualInfo | undefined {
    return this.#known.get(id)?.info;
  }

  /** Width divided by height of the picture in a row, when it is known. */
  ratioOf = (row: number): number | undefined => {
    const id = this.#options.listing.idAt(row);
    return id === null ? undefined : this.#ratios[id] || undefined;
  };

  #setRatio(id: number, value: number): void {
    if (id >= this.#ratios.length) {
      const longer = new Float32Array(Math.max(id + 1, this.#ratios.length * 2, 1024));
      longer.set(this.#ratios);
      this.#ratios = longer;
    }
    this.#ratios[id] = value;
  }

  /** Looks up the sizes from an earlier visit, until the folder has been read. */
  recall(): void {
    if (!this.#recalls) return;
    const { listing } = this.#options;
    this.#recalls = !listing.complete;
    this.#large ||= listing.rows > ALL;
    const { names } = this.#visit;
    if (this.#large || !listing.complete) this.#recallSpans();
    if (this.#large || names.size === 0) return;
    for (const id of listing.find(new Set(names.keys()))) {
      this.#recallRatio(id, names.get(listing.entry(id)?.name ?? "") ?? 0);
    }
  }

  #recallSpans(): void {
    for (const [span, before] of this.#spans) {
      const now = endsOf(this.#options.listing, span);
      if (now[0] !== before.ends[0] || now[1] !== before.ends[1]) continue;
      this.#spans.delete(span);
      before.ratios.forEach((known, i) => {
        this.#recallRatio(span * SPAN + i, known);
      });
      if (this.#visit.spans.get(span) !== before) this.#remember(span);
    }
  }

  #remember(span: number): void {
    const ratios = this.#ratios.slice(span * SPAN, (span + 1) * SPAN);
    this.#visit.spans.set(span, { ends: endsOf(this.#options.listing, span), ratios });
  }

  /** What has been found out in this visit counts more. */
  #recallRatio(id: number, known: number): void {
    if (known && (!this.#known.has(id) || this.#withheld.has(id))) this.#setRatio(id, known);
  }

  /** From now on `ratioOf` tells what has arrived for these rows, or for all. */
  use(rows?: readonly number[]): void {
    const { listing } = this.#options;
    const { names } = this.#visit;
    this.#large ||= listing.rows > ALL;
    if (this.#large) names.clear();
    const changed = new Set<number>();
    const ids = rows ? rows.map((row) => listing.idAt(row)) : [...this.#withheld];
    for (const id of ids) {
      const info = id !== null && this.#withheld.delete(id) && this.#known.get(id)?.info;
      if (!info || id === null) continue;
      const known = ratio(info);
      this.#setRatio(id, known);
      changed.add(Math.floor(id / SPAN));
      const name = !this.#large && listing.entry(id)?.name;
      if (!name) continue;
      if (known) names.set(name, known);
      else names.delete(name);
    }
    for (const span of changed) this.#remember(span);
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
      if (!this.#ratios[entry.id]) return false;
    }
    return true;
  }

  #isFolder(row: number): boolean {
    return row < this.#folders || this.#options.listing.entryAt(row)?.kind === "folder";
  }

  /** The rows that are visible now. `folders` rows at the beginning are folders. */
  want(from: number, to: number, version: number, folders: number): void {
    const now = performance.now();
    if (Math.abs(from - this.#start.row) >= AHEAD) {
      const calm = now - this.#jumped >= CALM_MS;
      this.#jumped = now;
      this.#start = { row: from, time: now };
      clearTimeout(this.#later);
      this.#later = calm ? undefined : this.#after(CALM_MS);
    } else if (now - this.#start.time >= CALM_MS) {
      this.#start = { row: from, time: now };
    }
    this.#from = from;
    this.#to = to;
    this.#version = version;
    this.#folders = folders;
    this.#next();
  }

  #after(ms: number): ReturnType<typeof setTimeout> {
    return setTimeout(() => {
      this.#later = undefined;
      this.#next();
    }, ms);
  }

  /**
   * Asks again for one whose address does not work any more. The new one may not work either, so
   * whoever shows the picture has to limit how often.
   */
  again(id: number): void {
    const known = this.#known.get(id);
    if (!known) return;
    // Like a file that has changed.
    known.modifiedMs = Number.NaN;
    known.checked = -1;
    this.#complete = -1;
    this.#next();
  }

  /** There is nothing to find out about this row any more. */
  #isChecked(row: number): boolean {
    const id = this.#options.listing.idAt(row);
    if (id === null || this.#waiting.has(id)) return true;
    return this.#known.get(id)?.checked === this.#version;
  }

  #needs(row: number): boolean {
    const id = this.#options.listing.idAt(row);
    if (id === null || this.#isChecked(row)) return false;
    const known = this.#known.get(id);
    const entry = this.#options.listing.entry(id);
    if (!entry) return false;
    if (entry.kind === "folder") {
      this.#known.set(id, { ...NOTHING, checked: this.#version });
      return false;
    }
    const same =
      known?.modifiedMs === entry.modifiedMs &&
      known.size === entry.size &&
      known.online === isOnline(entry);
    if (same) {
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
    if (this.#closed || this.#later !== undefined || this.#complete === this.#version) return;
    this.#giveUp();
    if (this.#asked.size >= AT_ONCE) return;
    const batch = new Set<number>();
    let read = 0;
    for (const row of this.#inOrder()) {
      if (this.#isChecked(row)) continue;
      if (this.#needs(row)) batch.add(row);
      // Not read yet.
      else if (!this.#isChecked(row)) continue;
      if (batch.size === BATCH) break;
      if (++read === READ_AT_ONCE) {
        this.#later = this.#after(0);
        break;
      }
    }
    // What is out of sight waits until there is enough for a request.
    const isSeen = (row: number) => row >= this.#from && row < this.#to;
    if (this.#later !== undefined && batch.size < BATCH && ![...batch].some(isSeen)) return;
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
    const { listing } = this.#options;
    const near = listing.ids(Math.max(this.#from - AHEAD, 0), this.#to + AHEAD);
    for (const [asked, ids] of this.#asked) {
      if (!near.some((id) => ids.has(id))) asked.abort();
    }
  }

  async #ask(rows: readonly number[]): Promise<void> {
    const { listing } = this.#options;
    const entries = rows.map((row) => listing.entryAt(row)).filter((entry) => entry !== null);
    const left = new AbortController();
    this.#asked.set(left, new Set(entries.map(({ id }) => id)));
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
    if (found) this.#take(rows, entries, found, version);
    else if (given) this.#fail(entries, version);
    this.#next();
  }

  #take(
    asked: readonly number[],
    entries: readonly Entry[],
    found: readonly VisualInfo[],
    version: number,
  ): void {
    entries.forEach((entry, i) => {
      const { id, modifiedMs, size } = entry;
      const info = found[i] ?? NONE;
      // The request was given up, and another one has been answered since.
      if ((this.#known.get(id)?.checked ?? version) > version) return;
      this.#known.set(id, { info, modifiedMs, size, online: isOnline(entry), checked: version });
      this.#withheld.add(id);
    });
    const { listing } = this.#options;
    const ids = new Set(entries.map(({ id }) => id));
    let rows = asked.filter((row) => ids.has(listing.idAt(row) ?? -1));
    // The order has changed while the answer was on its way.
    if (rows.length < ids.size) {
      rows = [];
      listing.ids().forEach((id, row) => {
        if (ids.has(id)) rows.push(row);
      });
    }
    this.#options.arrived(rows);
  }

  /** What is known stays, and otherwise the type icon. Asked again when the folder changes. */
  #fail(entries: readonly Entry[], version: number): void {
    for (const { id } of entries) {
      const info = this.#known.get(id)?.info ?? NONE;
      this.#known.set(id, { ...NOTHING, info, checked: version });
    }
    this.#options.arrived([]);
  }
}
