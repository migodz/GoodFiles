import { Button, Dialog, Select } from "@goodfiles/kit";
import { useState } from "react";
import { call } from "../../core/bridge";
import { useText } from "../../core/environment";
import { showError } from "../../core/notice";
import { now } from "../../core/params";
import css from "./clear-dialog.module.css";
import { askToClear, useRecent } from "./store";

const RANGES = ["all", "lastHour", "today", "last7Days"] as const;
type Range = (typeof RANGES)[number];

/** Where a range begins, counted back from now. `null` for everything. */
export function startOf(range: Range, time: Date): number | null {
  if (range === "lastHour") return time.getTime() - 3_600_000;
  const day = new Date(time.getFullYear(), time.getMonth(), time.getDate());
  if (range === "today") return day.getTime();
  return range === "last7Days" ? time.getTime() - 7 * 86_400_000 : null;
}

export function ClearDialog() {
  const { t } = useText();
  const open = useRecent(({ clearing }) => clearing);
  const [range, setRange] = useState<Range>("all");
  // Each time it asks about everything again.
  const [wasOpen, setWasOpen] = useState(open);
  if (open !== wasOpen) {
    setWasOpen(open);
    if (open) setRange("all");
  }
  const clear = () => {
    askToClear(false);
    const sinceMs = startOf(range, now());
    call("library.clearRecent", sinceMs === null ? {} : { sinceMs }).catch(showError);
  };
  return (
    <Dialog
      open={open}
      width={500}
      title={t("recent.clearTitle")}
      description={t("recent.clearDescription")}
      onSubmit={clear}
      onClose={() => askToClear(false)}
      footer={
        <>
          <Button size="large" onClick={() => askToClear(false)}>
            {t("recent.cancel")}
          </Button>
          {/* Has the keyboard first, unlike in `ConfirmDialog` when there is a field above. */}
          <Button type="submit" size="large" variant="primary" data-initial-focus>
            {t("recent.clearConfirm")}
          </Button>
        </>
      }
    >
      <div className={css.field}>
        <span aria-hidden="true">{t("recent.clearRange")}</span>
        <Select
          label={t("recent.clearRange")}
          value={range}
          onChange={setRange}
          options={RANGES.map((value) => ({ value, label: t(`recent.${value}`) }))}
        />
      </div>
    </Dialog>
  );
}
