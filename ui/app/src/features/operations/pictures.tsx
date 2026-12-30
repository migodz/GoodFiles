// Small pictures of files. Asked for together, and only for those that stay on screen.
import type { FileKind, ItemRef, VisualInfo } from "@goodfiles/contracts";
import { FileGlyph } from "@goodfiles/kit";
import { useCallback, useEffect, useSyncExternalStore } from "react";
import { call } from "../../core/bridge";
import css from "./pictures.module.css";

/** What a picture is asked for by. */
export interface Pictured {
  item: ItemRef;
  /** Its path, or another text that belongs to no other item. */
  id: string;
  kind: FileKind;
  modifiedMs: number;
}

/** A list that scrolls quickly does not ask for rows that are gone before this time. */
const PATIENCE_MS = 40;
const MOST_AT_ONCE = 200;
const MOST_KEPT = 2000;
const NONE: VisualInfo = { url: null, width: 0, height: 0, durationMs: null };

/** Oldest first. */
const known = new Map<string, VisualInfo>();
const listeners = new Map<string, Set<() => void>>();
const wanted = new Map<string, ItemRef>();
/** The next question is on its way. */
let scheduled = false;

const keyOf = ({ id, modifiedMs }: Pictured) => `${modifiedMs}|${id}`;

function schedule(ms: number): void {
  if (scheduled) return;
  scheduled = true;
  setTimeout(askForWanted, ms);
}

async function askForWanted(): Promise<void> {
  scheduled = false;
  const all = [...wanted].slice(0, MOST_AT_ONCE);
  for (const [key] of all) wanted.delete(key);
  if (wanted.size > 0) schedule(0);
  const { items } = await call("media.visuals", { items: all.map(([, item]) => item) }).catch(
    () => ({ items: [] }),
  );
  all.forEach(([key], i) => {
    known.set(key, items[i] ?? NONE);
    for (const changed of listeners.get(key) ?? []) changed();
  });
  for (const key of known.keys()) {
    if (known.size <= MOST_KEPT) break;
    if (!listeners.has(key)) known.delete(key);
  }
}

function follow(key: string, item: ItemRef, changed: () => void): () => void {
  const own = listeners.get(key) ?? new Set();
  listeners.set(key, own.add(changed));
  if (!known.has(key)) {
    wanted.set(key, item);
    schedule(PATIENCE_MS);
  }
  return () => {
    own.delete(changed);
    if (own.size > 0) return;
    listeners.delete(key);
    wanted.delete(key);
  };
}

const PICTURED = new Set<FileKind>(["image", "video", "pdf", "design"]);

interface Props {
  of: Pictured;
  width: number;
  height: number;
  /** Of the icon for what has no picture. */
  glyph: number;
}

export function Picture({ of, width, height, glyph }: Props) {
  const key = keyOf(of);
  const has = PICTURED.has(of.kind);
  // biome-ignore lint/correctness/useExhaustiveDependencies: the key stands for the item
  const subscribe = useCallback(
    (changed: () => void) => (has ? follow(key, of.item, changed) : () => undefined),
    [key, has],
  );
  const visual = useSyncExternalStore(subscribe, () => known.get(key));
  const url = visual?.url && addressOf(visual, visual.url, width, height);
  return (
    <span className={css.picture} style={{ width, height }}>
      {url ? (
        <Loaded key={url} url={url} />
      ) : (
        (!has || visual) && <FileGlyph kind={of.kind} size={glyph} />
      )}
    </span>
  );
}

/** As wide as it must be to cover the box on this screen. */
function addressOf({ width, height }: VisualInfo, url: string, toWidth: number, toHeight: number) {
  const covering = height > 0 ? Math.max(toWidth, (toHeight * width) / height) : toWidth;
  return `${url}?w=${Math.ceil(covering * devicePixelRatio)}`;
}

function Loaded({ url }: { url: string }) {
  useEffect(() => {
    const image = document.querySelector<HTMLImageElement>(`img[src="${CSS.escape(url)}"]`);
    return () => {
      // The host cannot know by itself that nobody waits for it any more.
      if (image && !image.complete) void call("media.release", { urls: [url] }).catch(() => null);
    };
  }, [url]);
  return <img src={url} alt="" decoding="async" draggable={false} />;
}
