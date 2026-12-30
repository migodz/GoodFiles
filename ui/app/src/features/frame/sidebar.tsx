import type { Location } from "@goodfiles/contracts";
import { IconButton, Keys } from "@goodfiles/kit";
import {
  ArrowsLeftRight,
  Clock,
  GearSix,
  HardDrive,
  HardDrives,
  House,
  type Icon,
  SidebarSimple,
  Trash,
} from "@phosphor-icons/react";
import { type ReactNode, useEffect, useState } from "react";
import { SlotContent } from "../../core/app";
import { call, on } from "../../core/bridge";
import { runCommand } from "../../core/commands";
import { useText } from "../../core/environment";
import { navigate, type Place, placeOf, useActiveTab } from "../../core/navigation";
import { Logo } from "./logo";
import css from "./sidebar.module.css";

function useLocations(): readonly Location[] {
  const [items, setItems] = useState<readonly Location[]>([]);
  useEffect(() => {
    call("browse.locations").then(
      (result) => setItems(result.items),
      () => setItems([]),
    );
    return on("browse.locationsChanged", (result) => setItems(result.items));
  }, []);
  return items;
}

export function Sidebar() {
  const { t, bytes } = useText();
  const locations = useLocations();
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
      <Entry icon={House} place={{ kind: "home" }} label={t("frame.home")} />
      <Entry icon={Clock} place={{ kind: "recent" }} label={t("frame.recent")} />
      <Entry icon={ArrowsLeftRight} place={{ kind: "transfers" }} label={t("frame.transfers")} />
      <h2 className={css.heading}>{t("frame.locations")}</h2>
      {locations.map((item) => (
        <Entry
          key={item.path}
          icon={item.kind === "network" ? HardDrives : HardDrive}
          place={{ kind: "folder", path: item.path }}
          label={item.label}
          detail={item.freeBytes === null ? null : bytes(item.freeBytes)}
        />
      ))}
      <div className={css.gap} />
      <Entry icon={Trash} place={{ kind: "recycleBin" }} label={t("frame.recycleBin")} />
      <Entry icon={GearSix} place={{ kind: "settings" }} label={t("frame.settings")}>
        <Keys shortcut="Ctrl+," />
      </Entry>
    </nav>
  );
}

interface EntryProps {
  icon: Icon;
  place: Place;
  label: string;
  detail?: string | null;
  children?: ReactNode;
}

function Entry({ icon: Glyph, place, label, detail, children }: EntryProps) {
  const active = placeOf(useActiveTab());
  const current = JSON.stringify(active) === JSON.stringify(place);
  return (
    <button
      type="button"
      className={css.entry}
      aria-current={current ? "page" : undefined}
      onClick={() => navigate.to(place)}
    >
      <Glyph size={18} aria-hidden />
      <span className={css.label}>{label}</span>
      {detail && <span className={css.detail}>{detail}</span>}
      {children}
    </button>
  );
}
