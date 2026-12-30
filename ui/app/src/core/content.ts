// Shows something else instead of a page for a while, such as new names instead of the files.
import type { ComponentType } from "react";
import { create } from "zustand";
import { activeTab, type Place, placeOf } from "./navigation";

/** By the step in the history of a tab, so that going back and other tabs are not affected. */
const useReplaced = create<{ all: ReadonlyMap<Place, ComponentType> }>(() => ({ all: new Map() }));

/**
 * In the active tab, until another page is opened there or the returned function is called, which
 * says whether the page can be seen again.
 */
export function replaceContent(component: ComponentType): () => boolean {
  const place = placeOf(activeTab());
  const change = (to: ComponentType | null) => {
    const all = new Map(useReplaced.getState().all);
    if (to) all.set(place, to);
    else all.delete(place);
    useReplaced.setState({ all });
  };
  change(component);
  return () => {
    const wasShown = useReplaced.getState().all.get(place) === component;
    if (wasShown) change(null);
    return wasShown && placeOf(activeTab()) === place;
  };
}

export const useReplacement = (place: Place) => useReplaced(({ all }) => all.get(place));
