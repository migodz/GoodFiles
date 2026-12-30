import { memo } from "react";
import { useText } from "../../core/environment";
import { curvePoints } from "./curve";
import css from "./speed-chart.module.css";

interface Props {
  curve: readonly (number | undefined)[];
  /** `null` while the size is not known. */
  fraction: number | null;
  paused: boolean;
}

/** Side of the drawing, which is stretched to the size of its place. */
const SIDE = 1000;

/** Speed over the part of the work that is done. */
export const SpeedChart = memo(function SpeedChart({ curve, fraction, paused }: Props) {
  const { t } = useText();
  const at = fraction ?? 0;
  const line = curvePoints(curve, at)
    .map(([x, y]) => `${(x * SIDE).toFixed(1)} ${(y * SIDE).toFixed(1)}`)
    .join("L");
  return (
    <div
      role="img"
      aria-label={t("transfers.speedChart")}
      className={css.chart}
      data-paused={paused || undefined}
    >
      <span className={css.rest} style={{ left: `${at * 100}%` }} />
      {line && (
        <svg viewBox={`0 0 ${SIDE} ${SIDE}`} preserveAspectRatio="none" aria-hidden="true">
          <defs>
            <linearGradient id="gf-speed" x1="0" y1="0" x2="0" y2="1">
              <stop offset="0" stopColor="currentColor" stopOpacity="0.2" />
              <stop offset="1" stopColor="currentColor" stopOpacity="0.02" />
            </linearGradient>
          </defs>
          <path fill="url(#gf-speed)" d={`M0 ${SIDE}L${line}L${at * SIDE} ${SIDE}Z`} />
          <path className={css.line} d={`M${line}`} />
        </svg>
      )}
      {at > 0 && at < 1 && <span className={css.now} style={{ left: `${at * 100}%` }} />}
    </div>
  );
});
