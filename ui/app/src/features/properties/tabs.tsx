import type { KeyboardEvent } from "react";
import css from "./tabs.module.css";

interface Props<T extends string> {
  tabs: readonly { value: T; label: string }[];
  value: T;
  onChange: (value: T) => void;
  /** `id` of the element that shows the chosen one. */
  panel: string;
}

/** Between the parts of a dialog. The arrow keys show the next one at once. */
export function Tabs<T extends string>({ tabs, value, onChange, panel }: Props<T>) {
  const onKeyDown = (event: KeyboardEvent<HTMLElement>) => {
    const at = tabs.findIndex((tab) => tab.value === value);
    const to = {
      ArrowRight: (at + 1) % tabs.length,
      ArrowLeft: (at - 1 + tabs.length) % tabs.length,
      Home: 0,
      End: tabs.length - 1,
    }[event.key];
    const next = to === undefined ? undefined : tabs[to];
    if (!next || to === undefined) return;
    event.preventDefault();
    onChange(next.value);
    event.currentTarget.querySelectorAll("button")[to]?.focus();
  };
  return (
    <div role="tablist" className={css.tabs} onKeyDown={onKeyDown}>
      {tabs.map((tab) => (
        <button
          key={tab.value}
          type="button"
          role="tab"
          id={`${panel}-${tab.value}`}
          aria-selected={tab.value === value}
          aria-controls={panel}
          tabIndex={tab.value === value ? 0 : -1}
          data-initial-focus={tab.value === value || undefined}
          onClick={() => onChange(tab.value)}
          onKeyDown={(event) => {
            // There is nothing left to choose, so that it means the dialog, as in a field.
            if (event.key !== "Enter" || tab.value !== value || event.repeat) return;
            event.preventDefault();
            event.currentTarget.form?.requestSubmit();
          }}
        >
          {tab.label}
        </button>
      ))}
    </div>
  );
}
