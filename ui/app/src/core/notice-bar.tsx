import { IconButton } from "@goodfiles/kit";
import { CheckCircle, Info, WarningCircle, X } from "@phosphor-icons/react";
import { useEffect } from "react";
import { useText } from "./environment";
import { closeNotice, holdNotice, useNotice } from "./notice";
import css from "./notice-bar.module.css";

const VISIBLE_MS = 6000;
const ICONS = { info: Info, success: CheckCircle, error: WarningCircle };

export function NoticeBar() {
  const { t } = useText();
  const { notice, open, held } = useNotice();

  // biome-ignore lint/correctness/useExhaustiveDependencies: a new notice starts the time again
  useEffect(() => {
    if (!open || held) return;
    const timer = setTimeout(closeNotice, VISIBLE_MS);
    return () => clearTimeout(timer);
  }, [notice, open, held]);

  const Glyph = ICONS[notice?.kind ?? "info"];
  return (
    <div
      role={notice?.kind === "error" ? "alert" : "status"}
      className={css.bar}
      data-open={open || undefined}
      data-kind={notice?.kind}
      onPointerEnter={() => holdNotice(true)}
      onPointerLeave={() => holdNotice(false)}
    >
      {notice && (
        <>
          <Glyph className={css.icon} size={18} aria-hidden />
          <div className={css.text}>
            {t(notice.text, notice.values)}
            {notice.detail && <p className={css.detail}>{t(notice.detail)}</p>}
          </div>
          <IconButton icon={X} label={t("notice.close")} size={13} onClick={closeNotice} />
        </>
      )}
    </div>
  );
}
