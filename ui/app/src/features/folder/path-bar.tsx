import type { Breadcrumb } from "@goodfiles/contracts";
import { tip } from "@goodfiles/kit";
import { useText } from "../../core/environment";
import { navigate } from "../../core/navigation";
import css from "./path-bar.module.css";

/** Longer paths show the first step and the last ones. */
const LAST = 3;

export function PathBar({ crumbs }: { crumbs: readonly Breadcrumb[] }) {
  const { t } = useText();
  const hidden = crumbs.length > LAST + 2 ? crumbs.slice(1, -LAST) : [];
  const steps = crumbs.filter((crumb) => !hidden.includes(crumb));
  const nearest = hidden.at(-1);
  return (
    <nav className={css.bar} aria-label={t("folder.path")}>
      {steps.map((crumb, i) => (
        <span key={crumb.path} className={css.step} data-last={i === steps.length - 1 || undefined}>
          {i > 0 && <span aria-hidden="true">/</span>}
          {i === 1 && nearest && (
            <>
              <button
                type="button"
                className={css.more}
                aria-label={nearest.label}
                {...tip(nearest.path)}
                onClick={() => navigate.to({ kind: "folder", path: nearest.path })}
              >
                …
              </button>
              <span aria-hidden="true">/</span>
            </>
          )}
          <button
            type="button"
            {...tip(crumb.label, { cut: true })}
            aria-current={i === steps.length - 1 ? "page" : undefined}
            onClick={() => navigate.to({ kind: "folder", path: crumb.path })}
          >
            {crumb.label}
          </button>
        </span>
      ))}
    </nav>
  );
}
