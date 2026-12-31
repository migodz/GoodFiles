// Small pictures of the files that get a new name. The icon stands there until they are ready.
import type { ProposedChange, VisualInfo } from "@goodfiles/contracts";
import { FileGlyph } from "@goodfiles/kit";
import { createContext, use, useEffect, useMemo, useState } from "react";
import { call } from "../../core/bridge";
import { askUntil } from "../../core/requests";
import css from "./thumbs.module.css";

/** The host takes no more at once. */
const MOST = 200;
/** The room for one, in pixels of the page. */
const [WIDTH, HEIGHT] = [44, 34];

interface Pictures {
  known: ReadonlyMap<string, VisualInfo>;
  /** Addresses of those that are being loaded. */
  pending: Set<string>;
}
export const Thumbs = createContext<Pictures>({ known: new Map(), pending: new Set() });

/** For the `value` of `Thumbs`. */
export function useThumbs(changes: readonly ProposedChange[]): Pictures {
  const [known, setKnown] = useState<ReadonlyMap<string, VisualInfo>>(new Map());
  const [pending] = useState(() => new Set<string>());
  useEffect(() => {
    const left = new AbortController();
    const paths = changes
      .filter(({ change, kind }) => change.kind === "rename" && kind === "image")
      .map(({ path }) => path);
    const read = async () => {
      for (let from = 0; from < paths.length && !left.signal.aborted; from += MOST) {
        const part = paths.slice(from, from + MOST);
        const { items } = await askUntil(
          left.signal,
          (request) =>
            call("media.visuals", { items: part.map((path) => ({ kind: "path", path })), request }),
          (request) => call("media.cancelPreview", { request }),
        );
        if (left.signal.aborted) return;
        const found = part.flatMap((path, at) => {
          const visual = items[at];
          return visual?.url ? [[path, visual] as const] : [];
        });
        setKnown((before) => new Map([...before, ...found]));
      }
    };
    // They are an extra. Without them the icons stay.
    read().catch(() => undefined);
    return () => {
      left.abort();
      if (pending.size > 0) call("media.release", { urls: [...pending] }).catch(() => undefined);
    };
  }, [changes, pending]);
  return useMemo(() => ({ known, pending }), [known, pending]);
}

/** Asks for as many pixels as the room needs that the picture fills. */
function addressOf({ url, width, height }: VisualInfo): string {
  const wide = height > 0 ? Math.max((HEIGHT * width) / height, WIDTH) : WIDTH;
  return `${url}?w=${Math.ceil(wide * devicePixelRatio)}`;
}

export function Thumb({ change: { path, kind } }: { change: ProposedChange }) {
  const { known, pending } = use(Thumbs);
  const visual = known.get(path);
  const [state, setState] = useState<"loading" | "ready" | "failed">("loading");
  const address = visual && state !== "failed" ? addressOf(visual) : null;
  useEffect(() => {
    if (address && state === "loading") pending.add(address);
  }, [address, state, pending]);
  const settle = (next: "ready" | "failed") => {
    if (address) pending.delete(address);
    setState(next);
  };
  return (
    <span className={css.room}>
      {state !== "ready" && <FileGlyph kind={kind} size={22} />}
      {address && (
        <img
          className={css.picture}
          data-ready={state === "ready" || undefined}
          src={address}
          alt=""
          // Those further down only when they come near.
          loading="lazy"
          draggable={false}
          onLoad={() => settle("ready")}
          onError={() => settle("failed")}
        />
      )}
    </span>
  );
}
