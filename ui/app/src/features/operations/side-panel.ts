// Whether the panel on the right of a page can be seen, until core provides one for every page.
import { useEffect, useSyncExternalStore } from "react";
import { create } from "zustand";
import { focusPage } from "../../core/focus";

/** `rules`: the page is of no use without it, so it only floats when there is no room at all. */
export type PanelKind = "preview" | "rules";

interface Panel {
  /** What the page on screen has. */
  kind: PanelKind | null;
  /** The reader has not closed it. Wide windows only. */
  docked: boolean;
  /** Open above the content, in a narrow window. */
  floating: boolean;
}

export const usePanel = create<Panel>(() => ({ kind: null, docked: true, floating: false }));
const { getState, setState } = usePanel;

/** Below that, a panel beside the content would leave less than 480 px for it. */
const FLOATS: Record<PanelKind, MediaQueryList> = {
  preview: matchMedia("(max-width: 1099px)"),
  rules: matchMedia("(max-width: 875px)"),
};

function watch(changed: () => void): () => void {
  for (const query of Object.values(FLOATS)) query.addEventListener("change", changed);
  return () => {
    for (const query of Object.values(FLOATS)) query.removeEventListener("change", changed);
  };
}

const floats = (kind: PanelKind | null): boolean => kind !== null && FLOATS[kind].matches;

/** `null` while it is closed. */
export function usePanelPlace(kind: PanelKind | null): "docked" | "floating" | null {
  const isFloating = useSyncExternalStore(watch, () => floats(kind));
  const { docked, floating } = usePanel();
  useEffect(() => {
    setState({ kind, floating: kind === "rules" });
    return () => setState({ kind: null, floating: false });
  }, [kind]);
  if (kind === null) return null;
  if (isFloating) return floating ? "floating" : null;
  return docked || kind === "rules" ? "docked" : null;
}

export const openPanel = (): void =>
  setState(floats(getState().kind) ? { floating: true } : { docked: true });

export function closePanel(): void {
  const { activeElement } = document;
  setState(floats(getState().kind) ? { floating: false } : { docked: false });
  // The button that closes it goes with it.
  if (activeElement?.closest("aside")) focusPage();
}

export const isPanelFloating = (): boolean => floats(getState().kind) && getState().floating;

export function togglePanel(): void {
  const { kind, docked, floating } = getState();
  if (floats(kind) ? floating : docked) closePanel();
  else openPanel();
}

/** The rules stay where they are as long as there is room for them. */
export const canToggle = (): boolean => {
  const { kind } = getState();
  return kind === "preview" || floats(kind);
};
