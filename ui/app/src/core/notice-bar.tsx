import { IconButton } from "@goodfiles/kit";
import { Info, WarningCircle, X } from "@phosphor-icons/react";
import { useEffect, useState } from "react";
import { useText } from "./environment";
import { closeNotice, useNotice } from "./notice";
import css from "./notice-bar.module.css";

const VISIBLE_MS = 6000;

export function NoticeBar() {
  const { t } = useText();
  const { notice, open } = useNotice();
  const [held, setHeld] = useState(false);

  // biome-ignore lint/correctness/useExhaustiveDependencies: a new notice starts the time again
  useEffect(() => {
    if (!open || held) return;
    const timer = setTimeout(closeNotice, VISIBLE_MS);
    return () => clearTimeout(timer);
  }, [notice, open, held]);

  const Glyph = notice?.kind === "error" ? WarningCircle : Info;
  return (
    <div
      role={notice?.kind === "error" ? "alert" : "status"}
      className={css.bar}
      data-open={open || undefined}
      data-kind={notice?.kind}
      onPointerEnter={() => setHeld(true)}
      onPointerLeave={() => setHeld(false)}
    >
      {notice && (
        <>
          <Glyph className={css.icon} size={18} aria-hidden />
          <div className={css.text}>
            {t(notice.text)}
            {notice.detail && <p className={css.detail}>{t(notice.detail)}</p>}
          </div>
          <IconButton icon={X} label={t("notice.close")} size={13} onClick={closeNotice} />
        </>
      )}
    </div>
  );
}
