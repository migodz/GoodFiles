import { Button, ScrollArea, Switch, tip } from "@goodfiles/kit";
import { HardDrive, HardDrives, type Icon } from "@phosphor-icons/react";
import { type ReactNode, useId, useRef } from "react";
import { useText } from "../../core/environment";
import { loadLocations, useLocations } from "../../core/locations";
import css from "./locations-step.module.css";
import { indexable, isIndexed, readQuickAccess, switchLocation, useOnboarding } from "./store";

export function LocationsStep() {
  return (
    <>
      <Locations />
      <div className={css.options}>
        <QuickAccess />
        <DefaultManager />
      </div>
    </>
  );
}

interface RowProps {
  icon?: Icon;
  title: string;
  /** Name of the switch, when it is not the title. */
  label?: string;
  /** Empty while it is not known yet: its line is kept, so that nothing moves. */
  note?: string | undefined;
  checked: boolean;
  onChange: (checked: boolean) => void;
  /** Takes the place of the switch. */
  children?: ReactNode;
}

function Row({ icon: Glyph, title, label, note, checked, onChange, children }: RowProps) {
  const id = useId();
  return (
    <div className={css.row}>
      {Glyph && <Glyph className={css.icon} size={21} aria-hidden />}
      <label className={css.text} htmlFor={id}>
        <span className={css.title} {...tip(title, { cut: true })}>
          {title}
        </span>
        {note !== undefined && (
          <span id={`${id}-note`} className={css.note}>
            {note}
          </span>
        )}
      </label>
      {children ?? (
        <Switch
          id={id}
          label={label ?? title}
          describedBy={note ? `${id}-note` : undefined}
          checked={checked}
          onChange={onChange}
        />
      )}
    </div>
  );
}

function Locations() {
  const { t } = useText();
  const { items, error } = useLocations();
  const { switched, minutes } = useOnboarding();
  const scroller = useRef<HTMLDivElement>(null);
  const listed = indexable(items);
  if (error) {
    return (
      <div role="status" className={css.failed}>
        <span className={css.text}>{t(`error.${error.code}`)}</span>
        <Button onClick={() => void loadLocations()}>{t("common.retry")}</Button>
      </div>
    );
  }
  if (listed.length === 0) return null;
  return (
    <div className={css.locations}>
      <ScrollArea scroller={scroller} className={css.list}>
        {listed.map((location) => {
          const { path, label, kind } = location;
          const count = minutes[path];
          const text = kind === "network" ? "estimateBackground" : "estimateMinutes";
          const note = count === undefined ? "" : undefined;
          return (
            <Row
              key={path}
              icon={kind === "network" ? HardDrives : HardDrive}
              title={label}
              note={count ? t(`onboarding.${text}`, { count }) : note}
              checked={isIndexed(location, switched)}
              onChange={(on) => switchLocation(path, on)}
            />
          );
        })}
      </ScrollArea>
    </div>
  );
}

function QuickAccess() {
  const { t } = useText();
  const { quickAccess, quickAccessError, importFolders } = useOnboarding();
  // Nothing to take over, or not known yet.
  if (!quickAccessError && !quickAccess?.length) return null;
  return (
    <Row
      title={t("onboarding.importQuickAccessTitle")}
      note={
        quickAccessError
          ? t(`error.${quickAccessError}`)
          : t("onboarding.importQuickAccessDescription", { count: quickAccess?.length ?? 0 })
      }
      checked={importFolders}
      onChange={(on) => useOnboarding.setState({ importFolders: on })}
    >
      {quickAccessError && (
        <Button size="compact" onClick={() => void readQuickAccess()}>
          {t("common.retry")}
        </Button>
      )}
    </Row>
  );
}

function DefaultManager() {
  const { t } = useText();
  const checked = useOnboarding((state) => state.defaultManager);
  return (
    <Row
      title={t("onboarding.defaultManagerTitle")}
      label={t("onboarding.setDefault")}
      note={t("onboarding.defaultManagerDescription")}
      checked={checked}
      onChange={(on) => useOnboarding.setState({ defaultManager: on })}
    />
  );
}
