// Drives and network locations, shared by the sidebar, the tabs and the pages.
import type { ErrorInfo, Location } from "@goodfiles/contracts";
import { create } from "zustand";
import { call, HostError, on } from "./bridge";
import { pageOf } from "./feature";
import { setStartPlace } from "./navigation";

interface Locations {
  items: readonly Location[];
  loaded: boolean;
  /** Why the list could not be read. */
  error: ErrorInfo | null;
}

export const useLocations = create<Locations>(() => ({ items: [], loaded: false, error: null }));

function show(items: readonly Location[]): void {
  useLocations.setState({ items, loaded: true, error: null });
  const first = items.find((item) => item.online) ?? items[0];
  if (first && !pageOf("home")) setStartPlace({ kind: "folder", path: first.path });
}

/** Reads the list, also again after a failure. */
export async function loadLocations(): Promise<void> {
  try {
    show((await call("browse.locations")).items);
  } catch (error) {
    const info = error instanceof HostError ? error.info : { code: "internal" as const };
    useLocations.setState({ loaded: true, error: info });
  }
}

export function followLocations(): void {
  on("browse.locationsChanged", ({ items }) => show(items));
  void loadLocations();
}

/** Windows ignores the letter case of paths. The end marks where a name stops. */
const comparable = (path: string) => `${path.replace(/\\+$/, "")}\\`.toLowerCase();

/** The location whose root this is. */
export const locationAt = (path: string, items: readonly Location[]): Location | undefined =>
  items.find((item) => comparable(item.path) === comparable(path));

/** The innermost location that contains this folder. */
export const locationOf = (path: string, items: readonly Location[]): Location | undefined =>
  items
    .filter((item) => comparable(path).startsWith(comparable(item.path)))
    .toSorted((a, b) => b.path.length - a.path.length)[0];

/** Name to show for the root of a location, such as "Data (D:)"; `null` for other folders. */
export const useLocationName = (path: string): string | null =>
  useLocations(({ items }) => locationAt(path, items)?.label ?? null);
