import tokens from "@goodfiles/tokens/tokens.json";
import { useEffect, useRef } from "react";
import { boxOf, placeAt } from "./floating";
import { keysText } from "./keys";
import { play } from "./motion";
import css from "./tooltip.module.css";

interface TipOptions {
  /** A shortcut such as `Ctrl+N`. */
  keys?: string | undefined;
  /** Only while the text in the element does not fit. */
  cut?: boolean;
}

/** Gives an element a tooltip: `<span {...tip(path, { cut: true })}>`. */
export const tip = (text: string | undefined, { keys, cut = false }: TipOptions = {}) => ({
  "data-tip": text,
  "data-tip-keys": keys,
  "data-tip-cut": cut || undefined,
});

const DELAY_MS = Number.parseInt(tokens.delay.tooltip, 10);
/** So soon after one was seen, the next appears at once. */
const NEXT_MS = 300;

const isCut = (element: Element) =>
  [element, ...element.querySelectorAll("*")].some((each) => each.scrollWidth > each.clientWidth);

/**
 * One element shows the tooltips of the whole window, so that buttons and rows cost nothing.
 * They say what screen readers know already, and are hidden from them.
 */
export function Tooltips() {
  const box = useRef<HTMLDivElement>(null);
  const text = useRef<HTMLSpanElement>(null);
  const keys = useRef<HTMLSpanElement>(null);

  useEffect(() => {
    let target: HTMLElement | null = null;
    let timer: ReturnType<typeof setTimeout> | undefined;
    let seen = Number.NEGATIVE_INFINITY;

    const show = () => {
      const element = box.current;
      if (!element || !target?.isConnected || !text.current || !keys.current) return;
      const { tip: words, tipKeys, tipCut } = target.dataset;
      if (!words || target.ariaExpanded === "true" || (tipCut && !isCut(target))) return;
      text.current.textContent = words;
      keys.current.textContent = tipKeys ? keysText(tipKeys) : "";
      element.showPopover();
      placeAt(element, boxOf(target), { side: "below", align: "center", gap: 6 });
      if (performance.now() - seen > NEXT_MS) play(element, { opacity: 0 });
    };
    const hide = () => {
      clearTimeout(timer);
      if (!box.current?.matches(":popover-open")) return;
      box.current.hidePopover();
      seen = performance.now();
    };
    const goTo = (next: Element | null | undefined) => {
      if (next === target) return;
      hide();
      target = (next as HTMLElement | null) ?? null;
      if (target) timer = setTimeout(show, performance.now() - seen < NEXT_MS ? 0 : DELAY_MS);
    };
    const tipAt = ({ target: at }: Event) =>
      at instanceof Element ? at.closest("[data-tip]") : null;

    const listeners: Record<string, (event: Event) => void> = {
      pointerover: (event) => {
        if ((event as PointerEvent).pointerType === "mouse") goTo(tipAt(event));
      },
      focusin: (event) => {
        const next = tipAt(event);
        if (next?.matches(":focus-visible")) goTo(next);
      },
      focusout: () => goTo(null),
      // The press says enough. It comes back when the pointer has been elsewhere.
      pointerdown: hide,
      keydown: hide,
      scroll: hide,
      blur: hide,
    };
    const options = { capture: true, passive: true };
    for (const [name, listen] of Object.entries(listeners)) addEventListener(name, listen, options);
    const left = () => goTo(null);
    document.documentElement.addEventListener("pointerleave", left);
    return () => {
      hide();
      for (const [name, listen] of Object.entries(listeners)) {
        removeEventListener(name, listen, options);
      }
      document.documentElement.removeEventListener("pointerleave", left);
    };
  }, []);

  return (
    <div ref={box} popover="manual" aria-hidden="true" className={css.tooltip}>
      <span ref={text} />
      <span ref={keys} className={css.keys} />
    </div>
  );
}
