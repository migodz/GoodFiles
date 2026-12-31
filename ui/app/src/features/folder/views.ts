// The ways to show the items of a folder. Features register them, see `Feature.folderViews`.
import type { Icon } from "@phosphor-icons/react";
import { type CommandSpec, type FolderView, features } from "../../core/feature";
import { useSettings } from "../../core/settings";
import { firstVisibleRow } from "./items";
import { chosePosition, useFolder } from "./store";

let sorted: { of: ReturnType<typeof features>; views: readonly FolderView[] } | null = null;

/** In the order of the switch. */
export function folderViews(): readonly FolderView[] {
  const of = features();
  if (sorted?.of !== of) {
    const views = of.flatMap((feature) => feature.folderViews ?? []);
    sorted = { of, views: views.toSorted((a, b) => a.order - b.order) };
  }
  return sorted.views;
}

const nameOf = ({ id }: FolderView) => id.slice(id.indexOf(".") + 1);

/** The one to show: chosen for this folder, or the one from the settings. */
export function viewFor(chosen: string | undefined, usual: unknown): FolderView | undefined {
  const views = folderViews();
  return (
    views.find((view) => view.id === chosen) ??
    views.find((view) => nameOf(view) === usual) ??
    views[0]
  );
}

const DEFAULT = "folder.defaultView";

export function useFolderView(): FolderView | undefined {
  const chosen = useFolder(({ path, views }) => views.get(path ?? ""));
  const usual = useSettings((all) => all[DEFAULT]);
  return viewFor(chosen, usual);
}

export function currentView(): FolderView | undefined {
  const { path, views } = useFolder.getState();
  return viewFor(views.get(path ?? ""), useSettings.getState()[DEFAULT]);
}

/** Shows the folder in another way. The selection stays, and so does what is being looked at. */
export function showAs(id: string): void {
  const { path, views, selection, current, listing } = useFolder.getState();
  if (path === null || currentView()?.id === id) return;
  const row = selection.size > 0 ? current : firstVisibleRow();
  chosePosition();
  useFolder.setState({
    views: new Map(views).set(path, id),
    ...(listing && { reveal: { row, first: selection.size === 0 } }),
  });
}

/** For the feature that registers the view, beside `folderViews`. */
export const viewCommand = (id: string, view: string, icon: Icon, key: string): CommandSpec => ({
  id,
  icon,
  shortcuts: [key],
  watch: [useFolder],
  enabled: () => useFolder.getState().listing !== null,
  run: () => showAs(view),
});
