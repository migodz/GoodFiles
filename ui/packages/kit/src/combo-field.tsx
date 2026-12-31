import { CaretUpDown, Check } from "@phosphor-icons/react";
import {
  type ComponentProps,
  type KeyboardEvent,
  useEffect,
  useId,
  useLayoutEffect,
  useRef,
  useState,
} from "react";
import css from "./combo-field.module.css";
import { hasClosed, keepPresses, useFloating } from "./floating";
import floating from "./floating.module.css";
import menu from "./menu.module.css";
import { TextField } from "./text-field";
import { tip } from "./tooltip";

interface Props extends Omit<ComponentProps<typeof TextField>, "ref" | "end" | "onKeyDown"> {
  options: readonly string[];
  /** Name of the button that shows all options. */
  showLabel: string;
}

interface Opened {
  key: number;
  /** Also those that do not fit what was written. */
  all: boolean;
  active: string | null;
  /** The keyboard has moved to the option. */
  byKey: boolean;
  closing: boolean;
}

let count = 0;

/** A text field with suggestions. What it takes is not limited to them. */
export function ComboField({ options, showLabel, ...props }: Props) {
  const { value, onChange, label } = props;
  const input = useRef<HTMLInputElement>(null);
  const id = useId();
  const [opened, setOpened] = useState<Opened | null>(null);
  /** The press that is going on has closed the list. */
  const closed = useRef(false);

  const written = value.trim().toLowerCase();
  const fitting = options.filter((option) => option.toLowerCase().includes(written));
  const shown = opened?.all ? options : fitting;
  const open = opened !== null && !opened.closing && shown.length > 0;
  const active = open && shown.includes(opened.active ?? "") ? opened.active : null;
  const idOf = (option: string) => `${id}-${options.indexOf(option)}`;

  const show = (all: boolean, byKey: boolean) => {
    count += 1;
    const start = options.includes(value) ? value : (options[0] ?? null);
    setOpened({ key: count, all, active: byKey ? start : null, byKey, closing: false });
  };
  const close = () => setOpened((now) => now && { ...now, closing: true });
  const choose = (option: string) => {
    close();
    if (option !== value) onChange(option);
  };

  const onKeyDown = (event: KeyboardEvent<HTMLInputElement>) => {
    if (event.nativeEvent.isComposing || event.ctrlKey || event.metaKey) return;
    const by = { ArrowDown: 1, ArrowUp: -1 }[event.key];
    if (by) {
      event.preventDefault();
      if (!open) return by > 0 ? show(true, true) : undefined;
      if (event.altKey) return by < 0 ? close() : undefined;
      const at = shown.indexOf(active ?? "");
      const next = shown.at(((at < 0 && by < 0 ? 0 : at) + by) % shown.length) ?? null;
      setOpened((now) => now && { ...now, active: next, byKey: true });
    } else if (open && event.key === "Escape") {
      event.preventDefault();
      close();
    } else if (open && event.key === "Enter" && active !== null) {
      event.preventDefault();
      choose(active);
    } else if (event.key === "Tab" || event.key === "Enter") close();
  };

  return (
    <>
      <TextField
        {...props}
        ref={input}
        role="combobox"
        aria-autocomplete="list"
        aria-haspopup="listbox"
        aria-expanded={open}
        aria-controls={open ? id : undefined}
        aria-activedescendant={active === null ? undefined : idOf(active)}
        onChange={(next) => {
          onChange(next);
          const text = next.trim().toLowerCase();
          const fits = options.some((option) => option.toLowerCase().includes(text));
          if (!fits) close();
          else if (!open) show(false, false);
          else setOpened((now) => now && { ...now, all: false, active: null });
        }}
        onKeyDown={onKeyDown}
        onBlur={close}
        end={
          <button
            type="button"
            tabIndex={-1}
            className={css.toggle}
            aria-label={showLabel}
            data-open={open || undefined}
            {...tip(showLabel)}
            onPointerDown={(event) => {
              const box = input.current?.parentElement;
              closed.current = box ? hasClosed(event.nativeEvent, box) : false;
            }}
            // The field keeps the keyboard.
            onMouseDown={(event) => event.preventDefault()}
            onClick={() => {
              if (closed.current) return;
              input.current?.focus();
              show(true, false);
            }}
          >
            <CaretUpDown size={14} aria-hidden />
          </button>
        }
      />
      {opened && shown.length > 0 && input.current?.parentElement && (
        <Options
          key={opened.key}
          id={id}
          label={label}
          anchor={input.current.parentElement}
          options={shown}
          idOf={idOf}
          value={value}
          active={active}
          ring={opened.byKey}
          closing={opened.closing}
          onPoint={(option) => setOpened((now) => now && { ...now, active: option, byKey: false })}
          onChoose={choose}
          onClosed={() => setOpened((now) => (now?.key === opened.key ? null : now))}
        />
      )}
    </>
  );
}

interface OptionsProps {
  id: string;
  label: string;
  anchor: Element;
  options: readonly string[];
  idOf: (option: string) => string;
  value: string;
  active: string | null;
  ring: boolean;
  closing: boolean;
  onPoint: (option: string) => void;
  onChoose: (option: string) => void;
  onClosed: () => void;
}

/** The keyboard stays in the field, which says which option it is at. */
function Options(props: OptionsProps) {
  const { id, label, anchor, options, idOf, value, active, ring, closing } = props;
  const root = useRef<HTMLDivElement>(null);
  const close = useFloating(root, anchor, { side: "below", gap: 6 }, props.onClosed);
  useEffect(() => {
    if (closing) close();
  }, [closing, close]);
  const activeId = active === null ? undefined : idOf(active);
  useLayoutEffect(() => {
    if (ring && activeId) document.getElementById(activeId)?.scrollIntoView({ block: "nearest" });
  }, [activeId, ring]);
  return (
    <div
      ref={root}
      id={id}
      popover="manual"
      role="listbox"
      aria-label={label}
      className={`${floating.floating} ${css.list}`}
      style={{ width: anchor.clientWidth }}
      {...keepPresses}
      onMouseDown={(event) => event.preventDefault()}
    >
      {options.map((option) => (
        // biome-ignore lint/a11y/useKeyWithClickEvents: the field has the keyboard
        <div
          key={option}
          id={idOf(option)}
          role="option"
          aria-selected={option === value}
          className={menu.item}
          data-active={option === active || undefined}
          data-ring={(ring && option === active) || undefined}
          onPointerMove={() => option !== active && props.onPoint(option)}
          onClick={() => props.onChoose(option)}
        >
          <span className={menu.label}>{option}</span>
          {option === value && <Check className={menu.tick} size={16} weight="bold" aria-hidden />}
        </div>
      ))}
    </div>
  );
}
