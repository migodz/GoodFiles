import { IconButton, Keys } from "@goodfiles/kit";
import { type Icon, SidebarSimple } from "@phosphor-icons/react";
import { SlotContent } from "../../core/app";
import { findCommand, runCommand, shortcutsOf } from "../../core/commands";
import { useText } from "../../core/environment";
import { pageOf } from "../../core/feature";
import { navigate, type Place, type PlaceKind, placeOf, useActiveTab } from "../../core/navigation";
import { closeFloating } from "./floating-sidebar";
import { useLocations } from "./locations";
import { Logo } from "./logo";
import { locationIcon, placeIcons } from "./place";
import css from "./sidebar.module.css";

export function Sidebar() {
  const { t, bytes } = useText();
  const { items } = useLocations();
  return (
    <nav className={css.sidebar} aria-label={t("frame.navigation")}>
      <div className={css.head}>
        <Logo />
        <span className={css.brand}>GoodFiles</span>
        <IconButton
          icon={SidebarSimple}
          label={t("frame.command.toggleSidebar")}
          size={18}
          onClick={() => runCommand("frame.toggleSidebar")}
        />
      </div>
      <SlotContent name="sidebar" />
      <PageEntry kind="home" />
      <PageEntry kind="recent" />
      <PageEntry kind="transfers" />
      {items.length > 0 && <h2 className={css.heading}>{t("frame.locations")}</h2>}
      {items.map((item) => (
        <Entry
          key={item.path}
          icon={locationIcon(item)}
          place={{ kind: "folder", path: item.path }}
          label={item.label}
          detail={item.freeBytes === null ? null : bytes(item.freeBytes)}
        />
      ))}
      <div className={css.gap} />
      <PageEntry kind="recycleBin" />
      <PageEntry kind="settings" command="settings.open" />
    </nav>
  );
}

/** Shown only when a feature provides the page, with the shortcut of the command if any. */
function PageEntry(props: {
  kind: Exclude<PlaceKind, "folder" | "tag" | "search">;
  command?: string;
}) {
  const { t } = useText();
  const { kind } = props;
  if (!pageOf(kind)) return null;
  const command = props.command ? findCommand(props.command) : undefined;
  return (
    <Entry
      icon={placeIcons[kind]}
      place={{ kind }}
      label={t(`frame.${kind}`)}
      shortcut={command && shortcutsOf(command)[0]}
    />
  );
}

interface EntryProps {
  icon: Icon;
  place: Place;
  label: string;
  detail?: string | null;
  shortcut?: string | undefined;
}

function Entry({ icon: Glyph, place, label, detail, shortcut }: EntryProps) {
  const active = placeOf(useActiveTab());
  const current = JSON.stringify(active) === JSON.stringify(place);
  return (
    <button
      type="button"
      className={css.entry}
      aria-current={current ? "page" : undefined}
      onClick={() => {
        navigate.to(place);
        closeFloating();
      }}
    >
      <Glyph size={18} aria-hidden />
      <span className={css.label}>{label}</span>
      {detail && <span className={css.detail}>{detail}</span>}
      {shortcut && <Keys shortcut={shortcut} />}
    </button>
  );
}
