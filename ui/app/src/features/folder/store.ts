// Open folder of the active tab. Rows are read from `listing` while drawing, without waiting.
import type { ErrorInfo, ListingOpened, ViewSpec } from "@goodfiles/contracts";
import { Listing } from "@goodfiles/contracts";
import { create } from "zustand";
import { call, HostError, on, onFrame } from "../../core/bridge";
import { markDrawn } from "../../core/perf";

interface FolderState {
  opened: ListingOpened | null;
  listing: Listing | null;
  /** Grows with every frame, so that drawing notices changes inside `listing`. */
  version: number;
  error: ErrorInfo | null;
  view: ViewSpec;
  /** Row with the keyboard focus. */
  current: number;
}

export const useFolder = create<FolderState>(() => ({
  opened: null,
  listing: null,
  version: 0,
  error: null,
  view: {
    sort: "name",
    descending: false,
    foldersFirst: true,
    showHidden: false,
    collation: "pinyin",
    filter: "",
  },
  current: 0,
}));

const { getState, setState } = useFolder;
let request = 0;
let openedAt = 0;
let opening = false;

export async function openFolder(path: string): Promise<void> {
  const mine = ++request;
  openedAt = performance.now();
  opening = true;
  try {
    const opened = await call("browse.open", { path, view: getState().view });
    if (mine !== request) {
      await call("browse.close", { listing: opened.listing });
      return;
    }
    const previous = getState().opened;
    const early = pending.filter((frame) => frame.listing === opened.listing);
    pending = [];
    opening = false;
    const listing = new Listing(opened.listing);
    for (const frame of early) listing.apply(frame);
    setState({ opened, listing, error: null, current: 0, version: getState().version + 1 });
    if (listing.rows > 0) markDrawn("folder:first-screen", openedAt);
    if (previous) await call("browse.close", { listing: previous.listing });
  } catch (error) {
    if (mine !== request) return;
    opening = false;
    pending = [];
    const info = error instanceof HostError ? error.info : { code: "internal" as const };
    const { opened } = getState();
    setState({ error: info, opened: null, listing: null });
    if (opened) await call("browse.close", { listing: opened.listing });
  }
}

/** Frames can arrive before the answer to `browse.open`. */
let pending: Parameters<Listing["apply"]>[0][] = [];

export function setup(): void {
  onFrame((frame) => {
    const { listing } = getState();
    if (!listing || frame.listing !== listing.id) {
      // Frames of a folder that was closed a moment ago are dropped.
      if (opening) pending.push(frame);
      return;
    }
    const wasEmpty = listing.rows === 0;
    if (!listing.apply(frame)) return;
    setState(({ version }) => ({ version: version + 1 }));
    if (wasEmpty && listing.rows > 0) markDrawn("folder:first-screen", openedAt);
  });
  on("browse.progress", ({ listing, error }) => {
    if (error && listing === getState().listing?.id) setState({ error });
  });
}

export function moveCurrent(to: number): void {
  const rows = getState().listing?.rows ?? 0;
  if (rows > 0) setState({ current: Math.min(Math.max(to, 0), rows - 1) });
}
