import { ConfirmDialog } from "@goodfiles/kit";
import { useText } from "../../core/environment";
import { rebuild, useRebuild } from "./index-status";

export function RebuildDialog() {
  const { t } = useText();
  const open = useRebuild((state) => state.open);
  return (
    <ConfirmDialog
      open={open}
      title={t("search.rebuildTitle")}
      description={t("search.rebuildDescription")}
      confirm={t("search.rebuild")}
      cancel={t("search.cancel")}
      onConfirm={() => void rebuild()}
      onClose={() => useRebuild.setState({ open: false })}
    />
  );
}
