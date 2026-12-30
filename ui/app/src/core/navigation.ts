// What each tab shows, with its own history.
import { create } from "zustand";

export type Place =
  | { kind: "home" }
  | { kind: "folder"; path: string }
  | { kind: "tag"; tag: string }
  /** All tags, to change them. */
  | { kind: "tags" }
  | { kind: "search"; text: string }
  | { kind: "recent" }
  | { kind: "transfers" }
  | { kind: "recycleBin" }
  | { kind: "settings"; section?: string };
export type PlaceKind = Place["kind"];

export interface Tab {
  id: number;
  /** Every step has an object of its own, so that pages can remember a position by it. */
  history: readonly Place[];
  at: number;
}

interface Navigation {
  tabs: readonly Tab[];
  active: number;
}

export const useNavigation = create<Navigation>(() => ({
  tabs: [{ id: 1, history: [{ kind: "home" }], at: 0 }],
  active: 1,
}));

let lastTab = 1;
const { getState, setState } = useNavigation;

/** What a new tab shows. */
let startPlace: Place = { kind: "home" };

/** Without a home page, tabs start elsewhere. Tabs that already show home go there too. */
export function setStartPlace(place: Place): void {
  startPlace = place;
  setState(({ tabs }) => ({
    tabs: tabs.map((tab) => ({
      ...tab,
      history: tab.history.map((item) => (item.kind === "home" ? { ...place } : item)),
    })),
  }));
}

const change = (id: number, edit: (tab: Tab) => Tab) =>
  setState(({ tabs }) => ({ tabs: tabs.map((tab) => (tab.id === id ? edit(tab) : tab)) }));

export const placeOf = (tab: Tab): Place => tab.history[tab.at] ?? { kind: "home" };

/** Last part of a path, or the drive. */
export const folderName = (path: string): string => path.split("\\").filter(Boolean).at(-1) ?? path;

const own = (place: Place): Place =>
  getState().tabs.some((tab) => tab.history.includes(place)) ? { ...place } : place;

const same = (a: Place, b: Place) => JSON.stringify(a) === JSON.stringify(b);

export const navigate = {
  /** Opens a place in the active tab. */
  to(place: Place) {
    change(getState().active, (tab) => {
      if (same(placeOf(tab), place)) return tab;
      const history = [...tab.history.slice(0, tab.at + 1), own(place)];
      return { ...tab, history, at: history.length - 1 };
    });
  },
  /** Shows a place instead of the current one, without a step back to it. */
  replace(place: Place) {
    change(getState().active, (tab) => ({ ...tab, history: tab.history.with(tab.at, own(place)) }));
  },
  /** Moves through the history of the active tab, -1 for back. */
  go(step: number) {
    change(getState().active, (tab) => {
      const at = Math.min(Math.max(tab.at + step, 0), tab.history.length - 1);
      return at === tab.at ? tab : { ...tab, at };
    });
  },
  openTab(place: Place = { ...startPlace }) {
    const id = ++lastTab;
    const history = [own(place)];
    setState(({ tabs, active }) => {
      const at = tabs.findIndex((tab) => tab.id === active) + 1;
      return { tabs: tabs.toSpliced(at, 0, { id, history, at: 0 }), active: id };
    });
  },
  /** The last tab stays open and returns to the start. */
  closeTab(id: number = getState().active) {
    setState(({ tabs, active }) => {
      const at = tabs.findIndex((tab) => tab.id === id);
      if (at < 0) return {};
      const rest = tabs.toSpliced(at, 1);
      const next = rest[Math.min(at, rest.length - 1)];
      if (!next) return { tabs: [{ id, history: [{ ...startPlace }], at: 0 }] };
      return { tabs: rest, active: active === id ? next.id : active };
    });
  },
  activate(id: number) {
    setState({ active: id });
  },
  /** Activates the tab so many places further, around the ends. */
  step(by: number) {
    setState(({ tabs, active }) => {
      const at = tabs.findIndex((tab) => tab.id === active) + by;
      return { active: tabs.at(at % tabs.length)?.id ?? active };
    });
  },
};

function findActive({ tabs, active }: Navigation): Tab {
  const tab = tabs.find((item) => item.id === active) ?? tabs[0];
  if (!tab) throw new Error("There is always at least one tab");
  return tab;
}

export const activeTab = (): Tab => findActive(getState());
export const useActiveTab = (): Tab => useNavigation(findActive);
