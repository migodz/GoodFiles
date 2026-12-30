// The frame of a page without files of a folder, until core provides one for every page.
import { IconButton, ScrollArea } from "@goodfiles/kit";
import tokens from "@goodfiles/tokens/tokens.json";
import { SidebarSimple } from "@phosphor-icons/react";
import {
  Fragment,
  type KeyboardEvent,
  type ReactNode,
  type RefObject,
  useEffect,
  useRef,
  useState,
} from "react";
import { CommandButton } from "../../core/command-items";
import { useText } from "../../core/environment";
import { focusPage, usesKeyboard } from "../../core/focus";
import { navigate, type Place } from "../../core/navigation";
import css from "./page.module.css";
import { closePanel, openPanel, type PanelKind, usePanelPlace } from "./side-panel";

interface Props {
  title: string;
  /** Before the title, such as the color of a tag. */
  mark?: ReactNode;
  /** Beside the title, for example how many there are. */
  summary?: ReactNode;
  /** Buttons at the right end of the title. */
  actions?: ReactNode;
  /** They stand in the middle of the title instead of on its line of text. */
  centered?: boolean;
  description?: ReactNode;
  /** Pages above this one in the path. */
  parents?: readonly { label: string; place: Place }[];
  /** The last step of the path, when that is not the title. */
  here?: string;
  /** For content that scrolls itself into view or draws only what can be seen. */
  scroller?: RefObject<HTMLDivElement | null>;
  /** Column headings stay at the top while the rows below them move. */
  headings?: boolean;
  /** Stands below the content and does not scroll. */
  footer?: ReactNode;
  /** A panel on the right, beside the content or above it. */
  aside?: ReactNode;
  asideKind?: PanelKind;
  children: ReactNode;
}

const FADE_MS = Number.parseFloat(tokens.motion.fast);

/** What has just gone stays while it fades out. What was there with the page appears at once. */
function useFading(node: ReactNode): { shown: ReactNode; motion: "in" | "out" | undefined } {
  const isThere = Boolean(node);
  const [last, setLast] = useState<{ isThere: boolean; motion?: "in" | "out" }>({ isThere });
  const before = useRef(node);
  if (last.isThere !== isThere) setLast({ isThere, motion: isThere ? "in" : "out" });
  useEffect(() => {
    if (node) before.current = node;
  });
  const isLeaving = last.motion === "out";
  useEffect(() => {
    if (!isLeaving) return;
    const timer = setTimeout(() => setLast({ isThere: false }), FADE_MS);
    return () => clearTimeout(timer);
  }, [isLeaving]);
  return { shown: node || (isLeaving && before.current), motion: last.motion };
}

const keepKeyboard = () =>
  void requestAnimationFrame(() => {
    if (usesKeyboard() && document.activeElement === document.body) focusPage();
  });

export function Page(props: Props) {
  const { title, summary, actions, description, parents = [], aside, children } = props;
  const { asideKind = "preview" } = props;
  const place = usePanelPlace(aside ? asideKind : null);
  const panel = useFading(place && aside);
  const footer = useFading(props.footer);
  // Also while it fades out.
  const [panelPlace, setPanelPlace] = useState(place);
  if (place && place !== panelPlace) setPanelPlace(place);
  const onKeyDown = (event: KeyboardEvent) => {
    if (event.key !== "Escape" || place !== "floating" || event.nativeEvent.isComposing) return;
    // Menus and fields have their own use for it.
    if ((event.target as Element).closest("dialog, [popover], input")) return;
    event.preventDefault();
    event.stopPropagation();
    closePanel();
  };
  // What had the keyboard can go with a part of the page, or while a dialog was open that then
  // could not give it back.
  useEffect(keepKeyboard);
  useEffect(() => {
    addEventListener("close", keepKeyboard, { capture: true });
    return () => removeEventListener("close", keepKeyboard, { capture: true });
  }, []);
  const { t } = useText();
  const own = useRef<HTMLDivElement>(null);
  return (
    <div
      className={css.page}
      data-aside={place ?? undefined}
      data-kind={asideKind}
      data-footer={Boolean(props.footer) || undefined}
      data-headings={props.headings || undefined}
      onKeyDownCapture={onKeyDown}
    >
      <div className={css.toolbar}>
        <CommandButton command="frame.back" />
        <CommandButton command="frame.forward" />
        <nav className={css.path} aria-label={t("operations.path")}>
          {parents.map(({ label, place }) => (
            <Fragment key={JSON.stringify(place)}>
              <button type="button" onClick={() => navigate.to(place)}>
                {label}
              </button>
              <span aria-hidden="true">/</span>
            </Fragment>
          ))}
          <span aria-current="page" className={css.here}>
            {props.here ?? title}
          </span>
        </nav>
        {Boolean(aside) && !place && (
          <span className={css.opener}>
            <IconButton
              icon={SidebarSimple}
              label={t("operations.command.togglePanel")}
              onClick={openPanel}
            />
          </span>
        )}
      </div>
      <ScrollArea scroller={props.scroller ?? own} className={css.scroller}>
        <header className={css.head}>
          <h1 className={css.title}>
            {props.mark && <span className={css.mark}>{props.mark}</span>}
            {title}
          </h1>
          <span className={css.summary} role="status">
            {summary}
          </span>
          {actions && (
            <div className={css.actions} data-centered={props.centered || undefined}>
              {actions}
            </div>
          )}
        </header>
        {description && <p className={css.description}>{description}</p>}
        {children}
      </ScrollArea>
      {footer.shown && (
        <div className={css.footer} data-motion={footer.motion} inert={footer.motion === "out"}>
          {footer.shown}
        </div>
      )}
      {panel.shown && (
        <aside
          className={css.aside}
          data-place={panelPlace}
          data-motion={panel.motion}
          inert={panel.motion === "out"}
        >
          {panel.shown}
        </aside>
      )}
    </div>
  );
}
