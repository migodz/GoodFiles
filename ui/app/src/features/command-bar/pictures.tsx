// Small pictures of images in the list. The type icon stands there until they are ready.
import type { VisualInfo } from "@goodfiles/contracts";
import { type ReactNode, useLayoutEffect, useState } from "react";
import { create } from "zustand";
import { call } from "../../core/bridge";
import { askUntil } from "../../core/requests";
import type { Item } from "./items";
import css from "./pictures.module.css";

/** By path, `null` for a file without a picture. Read anew each time that the bar opens. */
const usePictures = create<Record<string, VisualInfo | null>>(() => ({}));

export const forgetPictures = (): void => usePictures.setState({}, true);

/** Addresses of pictures that are being loaded. */
const pending = new Set<string>();
export const pictureAsked = (address: string): void => void pending.add(address);
export const pictureSettled = (address: string): void => void pending.delete(address);

/** The host stops decoding what nobody is waiting for: all of them, or only this one. */
export function releasePictures(addresses: readonly string[] = [...pending]): void {
  const urls = addresses.filter((address) => pending.delete(address));
  if (urls.length > 0) call("media.release", { urls }).catch(() => undefined);
}

/** `left`: by then the list is another one, or the bar is closed. */
export async function loadPictures(items: readonly Item[], left: AbortSignal): Promise<void> {
  const known = usePictures.getState();
  const paths = items.flatMap((item) =>
    item.kind === "file" && item.type === "image" && !(item.path in known) ? [item.path] : [],
  );
  if (paths.length === 0) return;
  // They are an extra. Without them the icons stay.
  const found = await askUntil(
    left,
    (request) =>
      call("media.visuals", { items: paths.map((path) => ({ kind: "path", path })), request }),
    (request) => call("media.cancelPreview", { request }),
  ).catch(() => null);
  if (!found || left.aborted) return;
  usePictures.setState(
    Object.fromEntries(paths.map((path, index) => [path, found.items[index] ?? null])),
  );
}

/** Asks for as many pixels as a square of this size needs that the picture fills. */
function addressOf({ url, width, height }: VisualInfo, size: number): string {
  const wide = height > 0 ? Math.max(width / height, 1) : 1;
  return `${url}?w=${Math.ceil(size * wide * devicePixelRatio)}`;
}

export function Picture(props: { path: string; size: number; children: ReactNode }) {
  const { path, size, children } = props;
  const visual = usePictures((pictures) => pictures[path]);
  const address = visual?.url ? addressOf(visual, size) : null;
  return address ? (
    <Loading key={address} address={address} size={size}>
      {children}
    </Loading>
  ) : (
    children
  );
}

function Loading(props: { address: string; size: number; children: ReactNode }) {
  const { address, size, children } = props;
  const [state, setState] = useState<"loading" | "ready" | "failed">("loading");
  useLayoutEffect(() => {
    pictureAsked(address);
    return () => releasePictures([address]);
  }, [address]);
  const settle = (next: "ready" | "failed") => {
    pictureSettled(address);
    setState(next);
  };
  return (
    <span className={css.place}>
      {state !== "ready" && children}
      {state !== "failed" && (
        <img
          className={css.picture}
          data-ready={state === "ready" || undefined}
          style={{ width: size, height: size }}
          src={address}
          alt=""
          draggable={false}
          onLoad={() => settle("ready")}
          onError={() => settle("failed")}
        />
      )}
    </span>
  );
}
