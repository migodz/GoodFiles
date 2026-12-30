// What a search has to say about itself: in a banner above its results, or instead of them.

import type { Translator } from "@goodfiles/i18n";
import { Banner, Button } from "@goodfiles/kit";
import { Info, WarningCircle } from "@phosphor-icons/react";
import { useText } from "../../core/environment";
import { locationAt, useLocations } from "../../core/locations";
import { folderName } from "../../core/navigation";
import { shortName } from "../command-bar/place-text";
import { type Notice, remedyOf } from "./index-status";

const percent = (value: number, { locale }: Translator) =>
  new Intl.NumberFormat(locale, { style: "percent", roundingMode: "floor" }).format(value);

/** So much of a name leaves the sentence on two lines. */
const NAME_LENGTH = 28;

/** The whole sentence. */
export function useNoticeText(notice: Notice | null): string | null {
  const text = useText();
  const locations = useLocations(({ items }) => items);
  if (!notice) return null;
  const { t } = text;
  switch (notice.kind) {
    case "skipped":
      return t("search.notice.skipped", { count: notice.count });
    case "notIndexed": {
      const folder = locationAt(notice.folder, locations)?.label ?? folderName(notice.folder);
      return t("search.notice.notIndexed", { folder: shortName(folder, NAME_LENGTH) });
    }
    case "rebuilding":
      return notice.progress === null
        ? t("search.notice.rebuildingUnknown")
        : t("search.notice.rebuilding", { percent: percent(notice.progress, text) });
    default:
      return t(`search.notice.${notice.kind}`);
  }
}

const WARNINGS: ReadonlySet<Notice["kind"]> = new Set(["stopped", "skipped", "failed"]);

export function SearchNotice(props: { notice: Notice; searchAgain: () => void }) {
  const { notice, searchAgain } = props;
  const { t } = useText();
  const title = useNoticeText(notice) ?? "";
  const remedy = remedyOf(notice, searchAgain);
  const warns = WARNINGS.has(notice.kind);
  return (
    <div title={notice.kind === "notIndexed" ? notice.folder : undefined}>
      <Banner
        icon={warns ? WarningCircle : Info}
        title={title}
        tone={warns ? "warning" : "neutral"}
        actions={remedy && <Button onClick={remedy.run}>{t(remedy.label)}</Button>}
      />
    </div>
  );
}
