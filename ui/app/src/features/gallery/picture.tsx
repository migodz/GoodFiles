// The picture of one item. Its place is there from the beginning and never changes with it.
import type { VisualInfo } from "@goodfiles/contracts";
import { type SyntheticEvent, useEffect, useRef, useState } from "react";
import { call } from "../../core/bridge";
import css from "./picture.module.css";

/** Widths that are asked for, so that a small change of the window needs no other pictures. */
const STEP = 64;

export function addressOf({ url, width, height }: VisualInfo, across: number, high: number) {
  if (url === null) return null;
  // Where the place has another shape, the picture is larger than what can be seen of it.
  const needed = height > 0 ? Math.max(across, (high * width) / height) : across;
  return `${url}?w=${Math.ceil((needed * devicePixelRatio) / STEP) * STEP}`;
}

const released = new Set<string>();

/** The host stops decoding what has left the screen. All of one frame go together. */
function release(address: string): void {
  if (released.size === 0) {
    queueMicrotask(() => {
      const urls = [...released];
      released.clear();
      call("media.release", { urls }).catch(() => undefined);
    });
  }
  released.add(address);
}

interface Props {
  info: VisualInfo;
  width: number;
  height: number;
  /** The whole picture as on paper, and not up to the edges. */
  whole: boolean;
  /** Asks for another address, once. */
  again: () => void;
  /** It cannot be shown. */
  failed: () => void;
}

/** With another `key` for another file. */
export function Picture({ info, width, height, whole, again, failed }: Props) {
  const address = addressOf(info, width, height);
  const image = useRef<HTMLImageElement>(null);
  /** The information with which it did not work. */
  const [broken, setBroken] = useState<VisualInfo | null>(null);
  const [tries, setTries] = useState(0);
  /** Address of the picture that is there. */
  const loaded = useRef<string>(undefined);

  useEffect(() => {
    // One from the memory is there at once, and does not fade in.
    if (image.current?.complete && image.current.naturalWidth > 0) {
      image.current.dataset.loaded = "at-once";
      loaded.current = address ?? undefined;
    }
    return () => {
      if (address && loaded.current !== address) release(address);
    };
  }, [address]);

  if (!address || broken === info) return null;
  const small = info.width > 0 && info.width * 2 < width * devicePixelRatio;
  return (
    <img
      // Another element, because one with the same address would not load again.
      key={tries}
      ref={image}
      className={css.picture}
      data-whole={whole || undefined}
      data-small={small || undefined}
      style={whole ? { width, height } : undefined}
      src={address}
      alt=""
      draggable={false}
      decoding="async"
      onLoad={(event: SyntheticEvent<HTMLImageElement>) => {
        loaded.current = address;
        event.currentTarget.dataset.loaded ??= "later";
      }}
      onError={() => {
        loaded.current = address;
        setBroken(info);
        setTries(tries + 1);
        if (tries > 0) failed();
        else again();
      }}
    />
  );
}
