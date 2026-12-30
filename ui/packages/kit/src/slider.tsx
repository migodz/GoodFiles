import { type KeyboardEvent, useEffect, useRef } from "react";
import { type Described, describe } from "./available";
import css from "./slider.module.css";

interface Props extends Described {
  label: string;
  value: number;
  min: number;
  max: number;
  step?: number;
  /** With every movement. */
  onChange: (value: number) => void;
  /** Once the mouse button or the key is let go, for what takes longer. */
  onCommit?: (value: number) => void;
  /** A double-click returns to it. */
  initial?: number;
  /** The value as it is read out, for example `150%`. */
  valueText?: string;
  size?: "small" | "normal";
  /** Colours from one end to the other, for example from cold to warm. Nothing is filled then. */
  track?: readonly string[];
}

/** Where the values go below and above zero, the bar is filled from zero. */
export function Slider(props: Props) {
  const { label, value, min, max, step = 1, onChange, onCommit, initial, valueText } = props;
  const { disabled = false, size = "normal", track } = props;
  const input = useRef<HTMLInputElement>(null);
  const commit = useRef(onCommit);
  const key = useRef({ held: false, moved: false });
  useEffect(() => {
    commit.current = disabled ? undefined : onCommit;
  }, [onCommit, disabled]);

  // React calls `onChange` with every movement; the browser has an event of its own for the
  // end. With the keyboard that is every step, so there it is the key that ends it.
  useEffect(() => {
    const element = input.current;
    const ended = () => {
      if (key.current.held) key.current.moved = true;
      else commit.current?.(Number(element?.value));
    };
    element?.addEventListener("change", ended);
    return () => element?.removeEventListener("change", ended);
  }, []);
  const letGo = () => {
    const { moved } = key.current;
    key.current = { held: false, moved: false };
    if (moved) commit.current?.(value);
  };

  const onKeyDown = (event: KeyboardEvent) => {
    if (event.key === "Tab") return;
    key.current.held = true;
    const by = { ArrowRight: 1, ArrowUp: 1, ArrowLeft: -1, ArrowDown: -1 }[event.key];
    if (!by || !event.shiftKey || disabled) return;
    event.preventDefault();
    const steps = Math.round((value - min) / step) + by * 10;
    const next = Math.min(Math.max(min + steps * step, min), max);
    if (next === value) return;
    key.current.moved = true;
    onChange(Number(next.toFixed(6)));
  };
  const reset = () => {
    if (initial === undefined || initial === value || disabled) return;
    onChange(initial);
    onCommit?.(initial);
  };

  const share = (at: number) => (max > min ? (at - min) / (max - min) : 0);
  const zero = min < 0 && max > 0 ? share(0) : null;
  const ends = [zero ?? 0, share(value)].sort((a, b) => a - b);
  return (
    <input
      ref={input}
      type="range"
      className={css.slider}
      data-size={size}
      data-from-zero={zero !== null || undefined}
      style={{
        "--start": ends[0],
        "--end": ends[1],
        "--track": track && `linear-gradient(to right, ${track.join(", ")})`,
      }}
      aria-label={label}
      aria-valuetext={valueText}
      {...describe(props)}
      min={min}
      max={max}
      step={step}
      value={value}
      onChange={(event) => !disabled && onChange(Number(event.target.value))}
      onKeyDown={onKeyDown}
      onKeyUp={letGo}
      onBlur={letGo}
      onDoubleClick={reset}
    />
  );
}
