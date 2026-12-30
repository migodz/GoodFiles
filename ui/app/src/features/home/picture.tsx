// Pictures of files. The host makes them in the size that is asked for.
import type { VisualInfo } from "@goodfiles/contracts";
import { type CSSProperties, type ReactNode, useLayoutEffect, useState } from "react";
import { call } from "../../core/bridge";
import css from "./picture.module.css";

/** In few widths, so that a window that is being resized does not ask for each of them. */
const WIDTHS = [48, 96, 160, 240, 320, 480, 640, 960, 1280];
/** More addresses than this are forgotten. Their pictures only show the type icon once more. */
const REMEMBERED = 2000;

/** What the browser has already, and what is still on its way. */
const loaded = new Set<string>();
const pending = new Set<string>();
let released: string[] = [];

/** The host stops making what nobody is waiting for. */
function release(address: string): void {
  if (!pending.delete(address)) return;
  if (released.length === 0) {
    queueMicrotask(() => {
      call("media.release", { urls: released }).catch(() => undefined);
      released = [];
    });
  }
  released.push(address);
}

interface Props {
  visual: VisualInfo | undefined;
  /** Width in which it is drawn. */
  width: number;
  className?: string | undefined;
  style?: CSSProperties;
  /** Stands there until the picture is ready, and stays when there is none. */
  children?: ReactNode;
}

export function Picture({ visual, width, className = "", style, children }: Props) {
  const pixels = width * devicePixelRatio;
  const step = WIDTHS.find((each) => each >= pixels) ?? WIDTHS.at(-1);
  const address = visual?.url ? `${visual.url}?w=${step}` : null;
  // Another size of it keeps the old one on screen until the new one has come.
  const [ready, setReady] = useState(() => address !== null && loaded.has(address));
  const [failed, setFailed] = useState<string | null>(null);
  useLayoutEffect(() => {
    if (address === null || loaded.has(address)) return;
    pending.add(address);
    return () => release(address);
  }, [address]);
  if (address === null || failed === address) return children;
  return (
    <>
      {!ready && children}
      <img
        className={`${css.picture} ${className}`}
        data-ready={ready || undefined}
        style={style}
        src={address}
        alt=""
        draggable={false}
        onLoad={() => {
          pending.delete(address);
          if (loaded.size > REMEMBERED) loaded.clear();
          loaded.add(address);
          setReady(true);
        }}
        onError={() => {
          pending.delete(address);
          setFailed(address);
        }}
      />
    </>
  );
}
