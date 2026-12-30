import type { Tag } from "@goodfiles/contracts";
import type { Translator } from "@goodfiles/i18n";
<<<<<<< HEAD
import { FileGlyph, TagDot, tip } from "@goodfiles/kit";
=======
import { FileGlyph, tip } from "@goodfiles/kit";
>>>>>>> origin/main
import { X } from "@phosphor-icons/react";
import { type KeyboardEvent, useEffect, useRef, useState } from "react";
import { SlotContent } from "../../core/app";
import { call, on } from "../../core/bridge";
import { CommandButton, commandTip } from "../../core/command-items";
import { runCommand } from "../../core/commands";
import { useText } from "../../core/environment";
import { keepFocus } from "../../core/focus";
import { locationAt, useLocations } from "../../core/locations";
import { folderName, navigate, type Place, placeOf, useNavigation } from "../../core/navigation";
import { useTag } from "../../core/tags";
import { locationIcon, placeIcons } from "./place";
import { enterSidebar } from "./sidebar";
import css from "./title-bar.module.css";

export function TitleBar({ showSidebarButton }: { showSidebarButton: boolean }) {
  return (
    <header className={css.bar}>
      {showSidebarButton && <SidebarButton />}
      <Tabs />
      <CommandButton command="frame.newTab" size={15} />
      <div className={css.gap}>
        <SlotContent name="titleBar" />
      </div>
      <WindowControls />
    </header>
  );
}

function SidebarButton() {
  useEffect(() => enterSidebar, []);
  return <CommandButton command="frame.toggleSidebar" size={18} />;
}

function Tabs() {
  const { t } = useText();
  const { tabs, active } = useNavigation();
  const strip = useRef<HTMLDivElement>(null);

  // biome-ignore lint/correctness/useExhaustiveDependencies: runs again when the tabs change
  useEffect(() => {
    const element = strip.current;
    if (!element) return;
    const reveal = () =>
      element.querySelector("[data-current]")?.scrollIntoView({ inline: "nearest" });
    // Also runs once at the start.
    const resized = new ResizeObserver(reveal);
    resized.observe(element);
    return () => resized.disconnect();
  }, [tabs, active]);

  const onKeyDown = (event: KeyboardEvent) => {
    const by = { ArrowLeft: -1, ArrowRight: 1 }[event.key];
    if (by === undefined || event.altKey || event.ctrlKey) return;
    event.preventDefault();
    navigate.step(by);
    requestAnimationFrame(() =>
      strip.current?.querySelector<HTMLElement>("[aria-selected=true]")?.focus(),
    );
  };

  return (
    <div
      ref={strip}
      role="tablist"
      data-area="tabs"
      aria-label={t("frame.tabs")}
      className={css.tabs}
      onKeyDown={onKeyDown}
      onWheel={(event) => {
        event.currentTarget.scrollLeft += event.deltaX + event.deltaY;
      }}
    >
      {tabs.map((tab) => {
        const current = tab.id === active;
        return (
          <div
            key={tab.id}
            role="presentation"
            className={css.tab}
            data-current={current || undefined}
            onAuxClick={(event) => {
              if (event.button !== 1) return;
              navigate.closeTab(tab.id);
              keepFocus();
            }}
          >
            <button
              type="button"
              role="tab"
              aria-selected={current}
              tabIndex={current ? 0 : -1}
              className={css.open}
              onClick={() => navigate.activate(tab.id)}
            >
              <TabLabel place={placeOf(tab)} />
            </button>
            {current && (
              <button
                type="button"
                className={css.close}
                aria-label={t("frame.command.closeTab")}
                {...commandTip("frame.closeTab", t)}
                onClick={() => runCommand("frame.closeTab")}
              >
                <X size={12} aria-hidden />
              </button>
            )}
          </div>
        );
      })}
    </div>
  );
}

function TabLabel({ place }: { place: Place }) {
  const { t } = useText();
  const { items } = useLocations();
  const tag = useTag(place.kind === "tag" ? place.tag : null);
  const drive = place.kind === "folder" ? locationAt(place.path, items) : null;
  const Glyph = drive ? locationIcon(drive) : place.kind !== "folder" && placeIcons[place.kind];
<<<<<<< HEAD
  const title = drive?.label ?? titleOf(place, t, tag);
  return (
    <>
      {tag ? (
        <span className={css.tag}>
          <TagDot color={tag.color} />
        </span>
      ) : Glyph ? (
        <Glyph size={17} aria-hidden />
      ) : (
        <FileGlyph kind="folder" size={18} />
      )}
=======
  const title = drive?.label ?? titleOf(place, t);
  return (
    <>
      {Glyph ? <Glyph size={17} aria-hidden /> : <FileGlyph kind="folder" size={18} />}
>>>>>>> origin/main
      <span className={css.title} {...tip(title, { cut: true })}>
        {title}
      </span>
    </>
  );
}

function titleOf(place: Place, t: Translator["t"], tag: Tag | undefined): string {
  switch (place.kind) {
    case "folder":
      return folderName(place.path);
    case "search":
      return place.text;
    case "tag":
      return tag?.name ?? "";
    default:
      return t(`frame.${place.kind}`);
  }
}

function WindowControls() {
  const { t } = useText();
  const [maximized, setMaximized] = useState(false);
  useEffect(() => on("app.windowStateChanged", (state) => setMaximized(state.maximized)), []);
  const controls = [
    { action: "minimize", label: t("frame.minimize"), shape: <path d="M1.5 6.5h9" /> },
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
          {...tip(label)}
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
