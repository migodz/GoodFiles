import type { RecycleBin } from "@goodfiles/contracts";
import { CapacityBar } from "@goodfiles/kit";
import { HardDrive, Trash } from "@phosphor-icons/react";
import type { KeyboardEvent } from "react";
import { useText } from "../../core/environment";
import { useLocations } from "../../core/locations";
import css from "./drive-cards.module.css";
import { usageOf } from "./state";
import { chooseDrive, nearlyFull } from "./store";

/** `System (C:)`, also for a drive that has just been removed. */
export function useDriveName(): (drive: string) => string {
  const locations = useLocations((state) => state.items);
  return (drive) =>
    locations.find(({ path }) => path.toLowerCase() === drive.toLowerCase())?.label ??
    drive.replace(/\\$/, "");
}

interface Props {
  bins: readonly RecycleBin[];
  /** `null` for all. */
  drive: string | null;
}

/** One stop for Tab. The arrow keys choose, and the list follows at once. */
export function DriveCards({ bins, drive }: Props) {
  const { t, bytes } = useText();
  const nameOf = useDriveName();
  const all = usageOf({ bins, drive: null });
  const choices = [null, ...bins.map((bin) => bin.drive)];

  const onKeyDown = (event: KeyboardEvent<HTMLElement>) => {
    const by = { ArrowRight: 1, ArrowDown: 1, ArrowLeft: -1, ArrowUp: -1 }[event.key];
    if (!by || event.altKey || event.ctrlKey || event.shiftKey) return;
    event.preventDefault();
    const at = choices.indexOf(drive) + by;
    if (at < 0 || at >= choices.length) return;
    chooseDrive(choices[at] ?? null);
    event.currentTarget.querySelectorAll<HTMLElement>("[role='radio']")[at]?.focus();
  };

  const card = (value: string | null, items: number, usage: string, name: string) => ({
    type: "button" as const,
    role: "radio",
    "aria-checked": value === drive,
    "aria-label": `${t("recycle-bin.driveUsage", { drive: name, size: usage })}, ${t("recycle-bin.items", { count: items })}`,
    tabIndex: value === drive ? 0 : -1,
    className: css.card,
    onClick: () => chooseDrive(value),
  });

  return (
    <div
      role="radiogroup"
      aria-label={t("recycle-bin.drives")}
      className={css.cards}
      onKeyDown={onKeyDown}
    >
      <button {...card(null, all.items, bytes(all.bytes), t("recycle-bin.allDrives"))}>
        <span className={css.head}>
          <Trash size={18} aria-hidden />
          <span className={css.name}>{t("recycle-bin.allDrives")}</span>
          <span className={css.items}>{t("recycle-bin.itemsShort", { count: all.items })}</span>
        </span>
        <span className={css.used}>{t("recycle-bin.used", { size: bytes(all.bytes) })}</span>
      </button>
      {bins.map((bin) => {
        const name = nameOf(bin.drive);
        const used = bytes(bin.bytes);
        const usage =
          bin.capacity === null
            ? t("recycle-bin.used", { size: used })
            : t("recycle-bin.driveCapacity", { used, limit: bytes(bin.capacity) });
        return (
          <button key={bin.drive} {...card(bin.drive, bin.items, usage, name)}>
            <span className={css.head}>
              <HardDrive size={18} aria-hidden />
              <span className={css.name}>{name}</span>
              <span className={css.items}>{t("recycle-bin.itemsShort", { count: bin.items })}</span>
            </span>
            {bin.capacity !== null && (
              <span className={css.bar} data-full={nearlyFull(bin) || undefined}>
                <CapacityBar used={bin.capacity > 0 ? bin.bytes / bin.capacity : 0} label={usage} />
              </span>
            )}
            <span className={css.used}>{usage}</span>
          </button>
        );
      })}
    </div>
  );
}
