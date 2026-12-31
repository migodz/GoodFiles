import type { Icon } from "@phosphor-icons/react";
import {
  type KeyboardEvent,
  type MouseEvent,
  type ReactNode,
  useEffect,
  useId,
  useLayoutEffect,
  useRef,
  useState,
} from "react";
import { Button } from "./button";
import css from "./dialog.module.css";
import { useMoreBelow } from "./more-below";
import { ScrollArea } from "./scroll-area";
import { firstField, keepTabInside } from "./tab-order";

/** Open ones, the last on top. */
let open: readonly HTMLDialogElement[] = [];
type Watcher = (top: HTMLDialogElement | null) => void;
const watchers = new Set<Watcher>();
const setOpen = (next: readonly HTMLDialogElement[]) => {
  open = next;
  for (const changed of watchers) changed(open.at(-1) ?? null);
};

/**
 * Tells which dialog is on top, now and after every change, before the keyboard goes back from
 * one that closes. Nothing outside it answers to the mouse, so what must stay usable while it is
 * open, such as a notice, has to be drawn inside it. Returns how to stop that.
 */
export function watchTopDialog(changed: Watcher): () => void {
  watchers.add(changed);
  changed(open.at(-1) ?? null);
  return () => watchers.delete(changed);
}

/** What had the keyboard before each dialog was opened. */
const origins = new WeakMap<Element, Element | null>();

/** Shows a dialog on top of the others. Returns what closes it and gives the keyboard back. */
export function openOnTop(dialog: HTMLDialogElement): () => void {
  origins.set(dialog, document.activeElement);
  dialog.showModal();
  setOpen([...open, dialog]);
  return () => {
    setOpen(open.filter((each) => each !== dialog));
    dialog.close();
    // The browser does the same, but not when the page takes the dialog away, and not when the
    // one below was closed first.
    let before = origins.get(dialog);
    for (;;) {
      const closed: Element | null | undefined = before?.closest("dialog:not([open])");
      if (!closed) break;
      before = origins.get(closed);
    }
    if (before instanceof HTMLElement) before.focus({ preventScroll: true });
  };
}

export interface DialogProps {
  open: boolean;
  /** Says what is going to happen. */
  title: string;
  /** Says what that means. */
  description?: ReactNode;
  width: number;
  /** For one that keeps its size while its content changes. */
  height?: number;
  /** The content stands alone, without a title above it. The title is still read out. */
  bare?: boolean;
  /** Asked for by Esc or the scrim. The dialog stays until `open` is false. */
  onClose: () => void;
  /** Also closes with a press beside it. Not for a question that needs an answer. */
  dismissable?: boolean;
  /**
   * The button in the footer with `type="submit"`, or Enter in a field, unless that button is
   * a dangerous one.
   */
  onSubmit?: () => void;
  /** Buttons, the main one last. */
  footer?: ReactNode;
  /** Stands on the left of the buttons. */
  note?: ReactNode;
  /** Keys that only this dialog knows. The dialog leaves those alone that this has prevented. */
  onKeyDown?: (event: KeyboardEvent<HTMLDialogElement>) => void;
  children?: ReactNode;
}

/**
 * Keeps the keyboard until it is closed, and gives it back. `data-initial-focus` marks what has it
 * first; otherwise that is a text field or the main button.
 */
export function Dialog(props: DialogProps) {
  // What it shows does not change or go while it fades out.
  const [last, setLast] = useState(props);
  const [closing, setClosing] = useState(false);
  if (props.open && last !== props) setLast(props);
  if (props.open === closing) setClosing(!props.open);
  const [gone, setGone] = useState(!props.open);
  if (props.open && gone) setGone(false);
  return gone ? null : <Shown {...last} open={props.open} onGone={() => setGone(true)} />;
}

function Shown(props: DialogProps & { onGone: () => void }) {
  const { title, description, width, height, bare, footer, note, children, onGone } = props;
  const element = useRef<HTMLDialogElement>(null);
  const scroller = useRef<HTMLDivElement>(null);
  const end = useRef<HTMLDivElement>(null);
  const more = useMoreBelow(scroller, end);
  /** The press that is going on began beside the dialog. */
  const pressed = useRef(false);
  /** The mouse was pressed here for the first time, and not for the second one of a double click. */
  const own = useRef(false);
  const id = useId();

  useLayoutEffect(() => {
    const dialog = element.current;
    if (!dialog || !props.open) return;
    own.current = false;
    const close = openOnTop(dialog);
    firstField(dialog)?.focus({ preventScroll: true });
    return close;
  }, [props.open]);
  useEffect(() => {
    if (props.open) return;
    const fading = element.current?.getAnimations().map((animation) => animation.finished) ?? [];
    let current = true;
    void Promise.allSettled(fading).then(() => current && onGone());
    return () => {
      current = false;
    };
  }, [props.open, onGone]);

  const onKeyDown = (event: KeyboardEvent<HTMLDialogElement>) => {
    if (event.defaultPrevented || event.nativeEvent.isComposing) return;
    props.onKeyDown?.(event);
    if (event.defaultPrevented) return;
    if (event.key === "Escape") {
      event.preventDefault();
      if (!event.repeat && props.open) props.onClose();
    } else if (event.key === "Enter") {
      const target = event.target as Element;
      const main = element.current?.querySelector<HTMLElement>("[type='submit']");
      const field = target.matches(
        "input, select, [role='radio'], [role='switch'], [role='combobox']",
      );
      // What cannot be undone is only done with its button.
      if (event.repeat || (field && main?.matches("[data-danger]"))) event.preventDefault();
      else if (target.matches("[role='radio'], [role='switch'], [role='combobox']")) {
        // They are changed with the space bar and the arrow keys.
        event.preventDefault();
        main?.click();
      }
    } else keepTabInside(event);
  };
  // It stays above the content, and is the content where there is no other.
  const text = description && (
    <p id={`${id}-description`} className={css.description}>
      {description}
    </p>
  );
  return (
    <dialog
      ref={element}
      className={css.dialog}
      style={{ "--width": `${width}px`, height }}
      aria-label={bare ? title : undefined}
      aria-labelledby={bare ? undefined : `${id}-title`}
      aria-describedby={description ? `${id}-description` : undefined}
      onKeyDown={onKeyDown}
      onCancel={(event) => {
        // Not the one of a file input inside.
        if (event.target !== event.currentTarget) return;
        event.preventDefault();
        if (props.open) props.onClose();
      }}
      onClose={(event) => {
        const dialog = event.currentTarget;
        if (event.target !== dialog || !props.open || dialog.open) return;
        // The browser lets nobody prevent Esc several times in a row.
        dialog.showModal();
        firstField(dialog)?.focus({ preventScroll: true });
        props.onClose();
      }}
      onMouseDownCapture={(event) => {
        if (event.detail <= 1) own.current = true;
        else if (!own.current) event.preventDefault();
      }}
      // A double click answers only the question that it began on.
      onClickCapture={(event) => {
        if (event.detail <= 1 || own.current) return;
        event.preventDefault();
        event.stopPropagation();
      }}
      onPointerDown={(event) => {
        pressed.current = event.button === 0 && isBeside(event);
      }}
      // Not with the press, which would take the keyboard from a question that this opens.
      onClick={(event) => {
        if (pressed.current && isBeside(event) && props.dismissable && props.open) props.onClose();
      }}
    >
      <form
        method="dialog"
        className={css.form}
        onSubmit={(event) => {
          event.preventDefault();
          event.stopPropagation();
          if (props.open) props.onSubmit?.();
        }}
      >
        {bare ? (
          children
        ) : (
          <>
            <div className={css.head}>
              <h2 id={`${id}-title`} className={css.title}>
                {title}
              </h2>
              {children && text}
            </div>
            {(children || text) && (
              <div className={css.content} data-more={more || undefined}>
                <ScrollArea scroller={scroller} className={css.body}>
                  {children || text}
                  <div ref={end} className={css.end} />
                </ScrollArea>
              </div>
            )}
          </>
        )}
        {footer && (
          <div className={css.footer} data-footer>
            <div className={css.note}>{note}</div>
            {footer}
          </div>
        )}
      </form>
    </dialog>
  );
}

/** A press on the scrim is one on the dialog itself, but outside its edges. */
function isBeside(event: MouseEvent<HTMLDialogElement>): boolean {
  if (event.target !== event.currentTarget) return false;
  const box = event.currentTarget.getBoundingClientRect();
  const { clientX: x, clientY: y } = event;
  return x < box.left || x >= box.right || y < box.top || y >= box.bottom;
}

interface ConfirmProps
  extends Omit<DialogProps, "footer" | "onSubmit" | "onKeyDown" | "bare" | "width" | "height"> {
  width?: number;
  /** A verb, such as `Delete`. */
  confirm: string;
  cancel: string;
  /** Of what is confirmed, such as the one of the command. */
  icon?: Icon | undefined;
  /** It cannot be undone: the button is red, and Enter cancels. */
  danger?: boolean;
  onConfirm: () => void;
}

/** The arrow keys go from one button to the other. */
function stepButtons(event: KeyboardEvent<HTMLDialogElement>): void {
  const by = { ArrowLeft: -1, ArrowRight: 1 }[event.key];
  const button = (event.target as Element).closest<HTMLElement>("[data-footer] > button");
  if (!by || !button || event.ctrlKey || event.altKey || event.shiftKey) return;
  event.preventDefault();
  const buttons = [
    ...(button.parentElement?.querySelectorAll<HTMLElement>(":scope > button") ?? []),
  ];
  buttons[buttons.indexOf(button) + by]?.focus();
}

/**
 * Asks before something that cannot be undone, or that needs a decision. With more than two
 * answers, use a `Dialog`.
 */
export function ConfirmDialog(props: ConfirmProps) {
  const { confirm, cancel, icon, danger, onConfirm, width = 500, ...rest } = props;
  return (
    <Dialog
      {...rest}
      width={width}
      onSubmit={onConfirm}
      onKeyDown={stepButtons}
      footer={
        <>
          <Button size="large" data-initial-focus={danger || undefined} onClick={rest.onClose}>
            {cancel}
          </Button>
          <Button
            type="submit"
            size="large"
            variant={danger ? "danger" : "primary"}
            {...(icon && { icon })}
          >
            {confirm}
          </Button>
        </>
      }
    />
  );
}
