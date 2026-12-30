// Drives and network locations, shared by the sidebar, the tabs and the first page.
import type { Location } from "@goodfiles/contracts";
import { create } from "zustand";
import { call, on } from "../../core/bridge";
import { pageOf } from "../../core/feature";
import { setStartPlace } from "../../core/navigation";

export const useLocations = create<{ items: readonly Location[]; loaded: boolean }>(() => ({
  items: [],
  loaded: false,
}));

function show(items: readonly Location[]): void {
  useLocations.setState({ items, loaded: true });
  const first = items.find((item) => item.online) ?? items[0];
  if (first && !pageOf("home")) setStartPlace({ kind: "folder", path: first.path });
}

export function loadLocations(): void {
  on("browse.locationsChanged", ({ items }) => show(items));
  call("browse.locations").then(
    ({ items }) => show(items),
    () => show([]),
  );
}
