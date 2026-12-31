import { ignoreHeldKey } from "@goodfiles/kit";
import { ArrowClockwise, type Icon } from "@phosphor-icons/react";
import { useEffect } from "react";
import { SlotContent } from "../../core/app";
import { CommandButton, commandTip } from "../../core/command-items";
import { findCommand, runCommand } from "../../core/commands";
import { useText } from "../../core/environment";
import { pageOf } from "../../core/feature";
import { focusPage, keepFocus, usesKeyboard } from "../../core/focus";
import { loadLocations, locationOf, useLocations } from "../../core/locations";
import { navigate, type Place, type PlaceKind, placeOf, useActiveTab } from "../../core/navigation";
import { closeFloating } from "./floating-sidebar";
import { Logo } from "./logo";
import { locationIcon, placeIcons } from "./place";
import css from "./sidebar.module.css";

/** Gives the keyboard to the sidebar when the button that showed it is gone. */
export function enterSidebar(): void {
  requestAnimationFrame(() => {
    if (document.activeElement !== document.body) return;
    // After a press with the mouse, the keys go on working in the page.
    if (!usesKeyboard()) return focusPage();
    document.querySelector<HTMLElement>("[data-sidebar-toggle]")?.focus();
  });
}

/** Hands the keyboard to the page before the sidebar goes. */
export function leaveSidebar(): void {
  if (document.activeElement?.closest("[data-area='sidebar']")) focusPage();
}

export function Sidebar() {
  const { t, bytes } = useText();
  const { items, loaded, error } = useLocations();
  const place = placeOf(useActiveTab());
  const here = place.kind === "folder" ? locationOf(place.path, items) : undefined;
  return (
    <nav data-area="sidebar" className={css.sidebar} aria-label={t("frame.navigation")}>
      <div className={css.head}>
        <Logo />
        <span className={css.brand}>GoodFiles</span>
        <CommandButton command="frame.toggleSidebar" size={18} data-sidebar-toggle />
      </div>
      <SlotContent name="sidebar" />
      <PageEntry kind="home" />
      <PageEntry kind="recent" />
      <PageEntry kind="transfers" />
      <h2 className={css.heading}>{t("frame.locations")}</h2>
      {items.map((item) => (
        <Entry
          key={item.path}
          icon={locationIcon(item)}
          place={{ kind: "folder", path: item.path }}
          label={item.label}
          detail={item.freeBytes === null ? null : bytes(item.freeBytes)}
          inside={item === here}
        />
      ))}
      {error ? (
        <>
          <p className={css.note}>{t("frame.locationsFailed")}</p>
          <Retry />
        </>
      ) : (
        loaded && items.length === 0 && <p className={css.note}>{t("frame.noLocations")}</p>
      )}
      <div className={css.gap} />
      <PageEntry kind="recycleBin" />
      <CommandEntry id="settings.open" label={t("frame.settings")} />
    </nav>
  );
}

function Retry() {
  const { t } = useText();
  // The sidebar goes on having the keyboard when the button is no longer needed.
  useEffect(() => () => keepFocus("sidebar"), []);
  return (
    <button
      type="button"
      className={css.entry}
      onKeyDown={ignoreHeldKey}
      onClick={() => void loadLocations()}
    >
      <ArrowClockwise size={18} aria-hidden />
      <span className={css.label}>{t("frame.retry")}</span>
    </button>
  );
}

/** Shown only when a feature provides the page. */
function PageEntry({ kind }: { kind: Exclude<PlaceKind, "folder" | "tag" | "search"> }) {
  const { t } = useText();
  if (!pageOf(kind)) return null;
  return <Entry icon={placeIcons[kind]} place={{ kind }} label={t(`frame.${kind}`)} />;
}

/** Opens something above the page. Shown only when a feature provides the command. */
function CommandEntry({ id, label }: { id: string; label: string }) {
  const { t } = useText();
  const Glyph = findCommand(id)?.icon;
  if (!Glyph) return null;
  return (
    <button
      type="button"
      className={css.entry}
      onKeyDown={ignoreHeldKey}
      onClick={() => {
        closeFloating();
        runCommand(id);
      }}
      {...commandTip(id, t)}
    >
      <Glyph size={18} aria-hidden />
      <span className={css.label}>{label}</span>
    </button>
  );
}

interface EntryProps {
  icon: Icon;
  place: Place;
  label: string;
  detail?: string | null;
  /** The folder on screen is somewhere below this place. */
  inside?: boolean;
}

function Entry({ icon: Glyph, place, label, detail, inside }: EntryProps) {
  const active = placeOf(useActiveTab());
  const current = JSON.stringify(active) === JSON.stringify(place);
  return (
    <button
      type="button"
      className={css.entry}
      aria-current={current ? "page" : inside ? "location" : undefined}
      onKeyDown={ignoreHeldKey}
      onClick={() => {
        navigate.to(place);
        closeFloating();
      }}
    >
      <Glyph size={18} aria-hidden />
      <span className={css.label}>{label}</span>
      {detail && <span className={css.detail}>{detail}</span>}
    </button>
  );
}
