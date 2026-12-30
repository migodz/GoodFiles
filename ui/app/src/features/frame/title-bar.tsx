import { FileGlyph, IconButton } from "@goodfiles/kit";
import { House, Plus, SidebarSimple, X } from "@phosphor-icons/react";
import { useEffect, useState } from "react";
import { SlotContent } from "../../core/app";
import { call, on } from "../../core/bridge";
import { runCommand } from "../../core/commands";
import { useText } from "../../core/environment";
import { navigate, type Place, placeOf, useNavigation } from "../../core/navigation";
import css from "./title-bar.module.css";

const folderName = (path: string) => path.split("\\").filter(Boolean).at(-1) ?? path;

function useTitle(): (place: Place) => string {
  const { t } = useText();
  return (place) => {
    switch (place.kind) {
      case "folder":
        return folderName(place.path);
      case "search":
        return place.text;
      case "tag":
        return place.tag;
      default:
        return t(`frame.${place.kind}`);
    }
  };
}

export function TitleBar({ showSidebarButton }: { showSidebarButton: boolean }) {
  const { t } = useText();
  const title = useTitle();
  const { tabs, active } = useNavigation();
  return (
    <header className={css.bar}>
      {showSidebarButton && (
        <IconButton
          icon={SidebarSimple}
          label={t("frame.command.toggleSidebar")}
          size={18}
          onClick={() => runCommand("frame.toggleSidebar")}
        />
      )}
      <div role="tablist" aria-label={t("frame.tabs")} className={css.tabs}>
        {tabs.map((tab) => {
          const place = placeOf(tab);
          const current = tab.id === active;
          return (
            <div key={tab.id} className={css.tab} data-current={current || undefined}>
              <button
                type="button"
                role="tab"
                aria-selected={current}
                className={css.open}
                onClick={() => navigate.activate(tab.id)}
              >
                {place.kind === "folder" ? <FileGlyph kind="folder" size={20} /> : <House />}
                <span className={css.title}>{title(place)}</span>
              </button>
              {current && (
                <button
                  type="button"
                  className={css.close}
                  aria-label={t("frame.command.closeTab")}
                  title={t("frame.command.closeTab")}
                  onClick={() => navigate.closeTab(tab.id)}
                >
                  <X size={12} aria-hidden />
                </button>
              )}
            </div>
          );
        })}
      </div>
      <IconButton
        icon={Plus}
        label={t("frame.command.newTab")}
        size={15}
        onClick={() => runCommand("frame.newTab")}
      />
      <div className={css.gap}>
        <SlotContent name="titleBar" />
      </div>
      <WindowControls />
    </header>
  );
}

function WindowControls() {
  const { t } = useText();
  const [maximized, setMaximized] = useState(false);
  useEffect(() => on("app.windowStateChanged", (state) => setMaximized(state.maximized)), []);
  const controls = [
    { action: "minimize", label: t("frame.minimize"), shape: <path d="M1 6h10" /> },
    {
      action: "toggleMaximize",
      label: t(maximized ? "frame.restore" : "frame.maximize"),
      shape: maximized ? (
        <path d="M3.6 3V2.8c0-.7.5-1.2 1.2-1.2h4.4c.7 0 1.2.5 1.2 1.2v4.4c0 .7-.5 1.2-1.2 1.2H9M2.8 3.6h4.4c.7 0 1.2.5 1.2 1.2v4.4c0 .7-.5 1.2-1.2 1.2H2.8c-.7 0-1.2-.5-1.2-1.2V4.8c0-.7.5-1.2 1.2-1.2Z" />
      ) : (
        <rect x="1.6" y="1.6" width="8.8" height="8.8" rx="2" />
      ),
    },
    { action: "close", label: t("frame.close"), shape: <path d="M1.5 1.5l9 9M10.5 1.5l-9 9" /> },
  ] as const;
  return (
    <div className={css.controls}>
      {controls.map(({ action, label, shape }) => (
        <button
          key={action}
          type="button"
          className={css.control}
          data-action={action}
          aria-label={label}
          title={label}
          onClick={() => void call("app.windowAction", { action })}
        >
          <svg width="12" height="12" viewBox="0 0 12 12" aria-hidden="true">
            {shape}
          </svg>
        </button>
      ))}
    </div>
  );
}
