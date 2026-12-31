import { tip } from "@goodfiles/kit";
import { call } from "../../core/bridge";
import { useText } from "../../core/environment";
import bar from "../frame/title-bar.module.css";
import css from "./steps.module.css";
import { finish } from "./store";

/** The window keeps its size here, and closing it leads to the main window. */
export function WindowButtons() {
  const { t } = useText();
  const buttons = [
    {
      action: "minimize",
      shape: <path d="M1.5 6.5h9" />,
      run: () => void call("app.windowAction", { action: "minimize" }),
    },
    { action: "maximize", shape: <rect x="1.6" y="1.6" width="8.8" height="8.8" rx="2" /> },
    { action: "close", shape: <path d="M1.5 1.5l9 9M10.5 1.5l-9 9" />, run: () => finish(false) },
  ];
  return (
    <div className={css.bar}>
      <div className={bar.controls}>
        {buttons.map(({ action, shape, run }) => {
          const label = t(`frame.${action}`);
          return (
            <button
              key={action}
              type="button"
              className={bar.control}
              data-action={action}
              aria-label={label}
              aria-disabled={!run || undefined}
              {...(run && tip(label))}
              onClick={run}
            >
              <svg width="12" height="12" viewBox="0 0 12 12" aria-hidden="true">
                {shape}
              </svg>
            </button>
          );
        })}
      </div>
    </div>
  );
}
