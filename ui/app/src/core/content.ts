// Shows something else instead of a page for a while, such as new names instead of the files.
import type { ComponentType } from "react";
import { create } from "zustand";
import { activeTab, type Place, placeOf } from "./navigation";

/** By the step in the history of a tab, so that going back and other tabs are not affected. */
const useReplaced = create<{ all: ReadonlyMap<Place, ComponentType> }>(() => ({ all: new Map() }));

/** In the active tab, until it is called with `null` or another page is opened there. */
export function replaceContent(component: ComponentType | null): void {
  const place = placeOf(activeTab());
  const all = new Map(useReplaced.getState().all);
  if (component) all.set(place, component);
  else all.delete(place);
  useReplaced.setState({ all });
}

export const useReplacement = (place: Place) => useReplaced(({ all }) => all.get(place));
