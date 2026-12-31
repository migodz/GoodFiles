import { type KeyboardEvent, useLayoutEffect, useRef } from "react";
import { describe } from "./available";
import { ignoreHeldKey } from "./button";
import type { Option } from "./choice";
import { play } from "./motion";
import css from "./segmented.module.css";

interface Props<T extends string> {
  label: string;
  options: readonly Option<T>[];
  value: T;
  onChange: (value: T) => void;
  /** The lower one stands beside a picture that is being edited. */
  size?: "small" | "normal";
  /** As wide as what it stands in. */
  wide?: boolean;
  /** `id` of an explanation beside it. */
  describedBy?: string;
}

/** Two to four choices side by side. One stop for Tab, and the arrow keys choose. */
export function Segmented<T extends string>(props: Props<T>) {
  const { label, options, value, onChange, size = "normal", wide } = props;
  const group = useRef<HTMLDivElement>(null);
  const seenAt = useRef<number>(undefined);
  const mark = () => group.current?.querySelector("[data-mark]");

  // The mark is at its new place at once and only seems to come from where it was.
  // biome-ignore lint/correctness/useExhaustiveDependencies: runs when another one is chosen
  useLayoutEffect(() => {
    const chosen = mark();
    const left = chosen?.getBoundingClientRect().left;
    if (chosen && left !== undefined && seenAt.current !== undefined) {
      play(chosen, { transform: `translateX(${seenAt.current - left}px)` });
    }
    seenAt.current = undefined;
  }, [value]);

  const choose = ({ value: next, disabled }: Option<T>) => {
    if (disabled || next === value) return;
    // It may still be on its way from the choice before.
    seenAt.current = mark()?.getBoundingClientRect().left;
    onChange(next);
  };
  const onKeyDown = (event: KeyboardEvent) => {
    ignoreHeldKey(event);
    const by = { ArrowRight: 1, ArrowDown: 1, ArrowLeft: -1, ArrowUp: -1 }[event.key];
    if (!by || event.altKey || event.ctrlKey || event.metaKey) return;
    event.preventDefault();
    const at = options.findIndex(
      (option) => option.value === (event.target as HTMLElement).dataset.value,
    );
    const next = options.at((at + by) % options.length);
    if (!next) return;
    // One that is not available still receives the keyboard, so that its reason can be read.
    group.current?.querySelector<HTMLElement>(`[data-value="${next.value}"]`)?.focus();
    choose(next);
  };

  const stop = options.some((option) => option.value === value) ? value : options[0]?.value;
  return (
    <div
      ref={group}
      role="radiogroup"
      aria-label={label}
      aria-describedby={props.describedBy}
      className={css.group}
      data-size={size}
      data-wide={wide || undefined}
      onKeyDown={onKeyDown}
    >
      {options.map((option) => {
        const { value: own, label: text, icon: Glyph, disabled, reason } = option;
        return (
          <button
            key={own}
            type="button"
            role="radio"
            className={css.segment}
            aria-checked={own === value}
            {...describe({ disabled, reason })}
            tabIndex={own === stop ? 0 : -1}
            data-value={own}
            onClick={() => choose(option)}
          >
            {own === value && <span data-mark className={css.mark} />}
            <span className={css.text}>
              {Glyph && <Glyph size={16} aria-hidden />}
              {text}
            </span>
          </button>
        );
      })}
    </div>
  );
}
