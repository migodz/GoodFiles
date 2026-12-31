// The licences of everything that ships with the application. `installer/licenses` makes the file,
// which stands beside the page. It is read when somebody opens the list.
import { inHost } from "../../core/host";

export interface LicensedItem {
  name: string;
  version: string;
  /** Such as `MIT OR Apache-2.0`. */
  license: string;
  /** Positions in `texts`. */
  text: readonly number[];
  /** Not in the installer. */
  onDemand?: boolean;
}

export interface Licenses {
  /** Each once, although many share it. */
  texts: readonly string[];
  items: readonly LicensedItem[];
}

async function read(): Promise<Licenses> {
  if (__MOCK__ && !inHost) return (await import("./mock-licenses")).default();
  const answer = await fetch("licenses.json");
  if (!answer.ok) throw new Error(`licenses.json: ${answer.status}`);
  return answer.json();
}

let reading: Promise<Licenses> | null = null;

/** Kept, except for a failure. */
export function readLicenses(): Promise<Licenses> {
  reading ??= read().catch((error) => {
    reading = null;
    throw error;
  });
  return reading;
}

/** Rows that stand together, and the opened one that they end with. */
export interface Part {
  /** Changes when anything above opens or closes, because the rows are somewhere else then. */
  key: string;
  first: number;
  count: number;
  /** The text of the last row follows. */
  opened: boolean;
}

export function partsOf(count: number, opened: ReadonlySet<number>): Part[] {
  const ends = [...opened].toSorted((a, b) => a - b);
  const parts = ends.map((end, i) => {
    const first = (ends[i - 1] ?? -1) + 1;
    return { key: ends.slice(0, i).join(), first, count: end - first + 1, opened: true };
  });
  const first = (ends.at(-1) ?? -1) + 1;
  if (first < count || count === 0) {
    parts.push({ key: ends.join(), first, count: count - first, opened: false });
  }
  return parts;
}
