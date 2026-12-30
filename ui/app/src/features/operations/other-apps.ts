// What other apps have added to the menu of Windows, and the apps that can open a file.
import type { ItemRef, OpenWithApp, ShellMenu, ShellVerb } from "@goodfiles/contracts";
import { type MenuEntry, Spinner } from "@goodfiles/kit";
import { createElement, useEffect, useState } from "react";
import { call } from "../../core/bridge";
import { useText } from "../../core/environment";
import { showError } from "../../core/notice";

/** Read once the menu is on screen, which never waits for it. */
export function useOtherApps(selected: () => ItemRef[], withApps: boolean) {
  const { t } = useText();
  const [menu, setMenu] = useState<ShellMenu | null>(null);
  const [apps, setApps] = useState<readonly OpenWithApp[] | null>(null);

  // biome-ignore lint/correctness/useExhaustiveDependencies: once for each menu
  useEffect(() => {
    let closed = false;
    // After the menu has been drawn.
    const timer = setTimeout(() => {
      const items = selected();
      const none = { menu: 0, verbs: [] };
      void call("shell.menu", { items })
        .catch(() => none)
        .then((found) => !closed && setMenu(found));
      if (!withApps) return;
      void call("shell.openWithApps", { items })
        .catch(() => ({ apps: [] }))
        .then((found) => !closed && setApps(found.apps));
    }, 30);
    return () => {
      closed = true;
      clearTimeout(timer);
    };
  }, []);

  const loading: MenuEntry[] = [
    {
      id: "loading",
      label: t("operations.loading"),
      icon: createElement(Spinner),
      disabled: true,
    },
  ];
  const nothing: MenuEntry[] = [{ id: "nothing", label: t("operations.noApps"), disabled: true }];
  const filled = (entries: MenuEntry[]) => (entries.length > 0 ? entries : nothing);
  const openIn = (app: string) =>
    call("shell.open", { items: selected(), app, elevated: false }).catch(showError);
  return {
    verbs: menu ? filled(menu.verbs.map((verb) => entryOf(menu.menu, verb))) : loading,
    apps: apps
      ? filled(apps.map(({ id, name }) => ({ id, label: name, onSelect: () => void openIn(id) })))
      : loading,
  };
}

function entryOf(menu: number, { id, label, icon, enabled, children }: ShellVerb): MenuEntry {
  return {
    id: String(id),
    label,
    icon: icon
      ? createElement("img", { src: icon, width: 16, height: 16, alt: "" })
      : createElement("span"),
    disabled: !enabled,
    items: children.length > 0 ? children.map((child) => entryOf(menu, child)) : undefined,
    onSelect: () => void call("shell.invokeVerb", { menu, verb: id }).catch(showError),
  };
}
