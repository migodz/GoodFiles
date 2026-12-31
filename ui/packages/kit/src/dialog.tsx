import {
  type KeyboardEvent,
  type MouseEvent,
  type ReactNode,
  useEffect,
  useId,
  useLayoutEffect,
  useRef,
  useState,
  useSyncExternalStore,
} from "react";
import { Button } from "./button";
import css from "./dialog.module.css";
import { ScrollArea } from "./scroll-area";
import { firstField, keepTabInside } from "./tab-order";

/** Open ones, the last on top. */
let open: readonly HTMLDialogElement[] = [];
const listeners = new Set<() => void>();
const setOpen = (next: readonly HTMLDialogElement[]) => {
  open = next;
  for (const changed of listeners) changed();
};

/**
 * The dialog on top. Nothing outside it answers to the mouse, so what must stay usable while it
 * is open, such as a notice, has to be drawn inside it.
 */
export const useTopDialog = (): HTMLDialogElement | null =>
  useSyncExternalStore(
    (changed) => {
      listeners.add(changed);
      return () => listeners.delete(changed);
    },
    () => open.at(-1) ?? null,
  );

/** Shows one that is not a `Dialog` on top of the others. Returns what closes it. */
export function openOnTop(dialog: HTMLDialogElement): () => void {
  dialog.showModal();
  setOpen([...open, dialog]);
  return () => {
    setOpen(open.filter((each) => each !== dialog));
    dialog.close();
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
  /** `id` of what is read out after the title, for one that is `bare`. */
  describedBy?: string;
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
  /** The press that is going on began beside the dialog. */
  const pressed = useRef(false);
  const id = useId();

  useLayoutEffect(() => {
    const dialog = element.current;
    if (!dialog || !props.open) return;
    const before = document.activeElement;
    const close = openOnTop(dialog);
    firstField(dialog)?.focus({ preventScroll: true });
    return () => {
      close();
      // The browser does the same, but not when the page takes the dialog away.
      if (before instanceof HTMLElement) before.focus({ preventScroll: true });
    };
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
  return (
    <dialog
      ref={element}
      className={css.dialog}
      style={{ "--width": `${width}px`, height }}
      aria-label={bare ? title : undefined}
      aria-labelledby={bare ? undefined : `${id}-title`}
      aria-describedby={props.describedBy ?? (description ? `${id}-description` : undefined)}
      onKeyDown={onKeyDown}
      onCancel={(event) => {
        // Not the one of a file input inside.
        if (event.target !== event.currentTarget) return;
        event.preventDefault();
        if (props.open) props.onClose();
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
          <ScrollArea scroller={scroller} className={css.body}>
            <h2 id={`${id}-title`} className={css.title}>
              {title}
            </h2>
            {description && (
              <p id={`${id}-description`} className={css.description}>
                {description}
              </p>
            )}
            {children}
          </ScrollArea>
        )}
        {footer && (
          <div className={css.footer}>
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
  extends Omit<DialogProps, "footer" | "onSubmit" | "bare" | "describedBy" | "width" | "height"> {
  width?: number;
  /** A verb, such as `Delete`. */
  confirm: string;
  cancel: string;
  /** It cannot be undone: the button is red, and Enter cancels. */
  danger?: boolean;
  onConfirm: () => void;
}

/** Asks before something that cannot be undone, or that needs a decision. */
export function ConfirmDialog(props: ConfirmProps) {
  const { confirm, cancel, danger, onConfirm, width = 500, ...rest } = props;
  return (
    <Dialog
      {...rest}
      width={width}
      onSubmit={onConfirm}
      footer={
        <>
          <Button size="large" data-initial-focus={danger || undefined} onClick={rest.onClose}>
            {cancel}
          </Button>
          <Button type="submit" size="large" variant={danger ? "danger" : "primary"}>
            {confirm}
          </Button>
        </>
      }
    />
  );
}
