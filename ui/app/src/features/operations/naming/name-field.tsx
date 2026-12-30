// The text field in the place of a name. It lies above the rows and not in one of them, because
// rows are taken away and used for other items while the list scrolls or changes.
import { useLayoutEffect, useRef, useState } from "react";
import { createPortal } from "react-dom";
import { useText } from "../../../core/environment";
import { focusPage } from "../../../core/focus";
import { useFolder } from "../../folder/store";
import { useNameReason } from "../name-reason";
import { extensionStart } from "../names";
import css from "./name-field.module.css";
import {
  confirmNaming,
  giveUpNaming,
  leaveNaming,
  type Naming,
  nameNext,
  problemOf,
  typeName,
  useNaming,
} from "./store";

interface Layout {
  /** The element that contains the rows. */
  rows: Element;
  rowHeight: number;
  left: number;
  width: number;
}

/** Every row has its name in the same place, so any of them will do. */
function layoutOf(): Layout | null {
  const cell = document.querySelector("[id^='folder-row-'] > [role='gridcell']");
  const name = cell?.lastElementChild;
  const row = cell?.parentElement;
  const rows = row?.parentElement?.parentElement;
  if (!cell || !name || !row || !rows) return null;
  const left = name.getBoundingClientRect().left - rows.getBoundingClientRect().left;
  const width = cell.getBoundingClientRect().right - name.getBoundingClientRect().left;
  return { rows, rowHeight: row.offsetHeight, left, width };
}

/** Hides the names that something is written above. */
const hidden = new CSSStyleSheet();
document.adoptedStyleSheets.push(hidden);

export function NameField() {
  const { naming, waiting } = useNaming();
  const listing = useFolder((state) => state.listing);
  // The rows can be others with every version.
  const version = useFolder((state) => state.version);
  const [layout, setLayout] = useState<Layout | null>(null);
  const shown = [...waiting.values(), ...(naming ? [naming] : [])].filter(
    (each) => each.listing === listing?.id && listing.entry(each.entry) !== null,
  );
  const isShown = shown.length > 0;
  // biome-ignore lint/correctness/useExhaustiveDependencies: `version` stands for the rows
  useLayoutEffect(() => {
    if (!isShown) return setLayout(null);
    const measure = () => setLayout(layoutOf());
    measure();
    addEventListener("resize", measure);
    return () => removeEventListener("resize", measure);
  }, [isShown, version, listing]);

  const placed = shown.map((each) => ({ each, row: listing?.rowOf(each.entry) ?? 0 }));
  const names = placed.map(({ row }) => `#folder-row-${row} > :first-child > :last-child`);
  const rule = layout && names.length > 0 ? `${names.join()} { visibility: hidden }` : "";
  useLayoutEffect(() => hidden.replaceSync(rule), [rule]);

  // Its item is gone, or the folder was left: what was typed is confirmed, as by a click elsewhere.
  const reasonOf = useNameReason();
  const isGone = naming !== null && !shown.includes(naming);
  useLayoutEffect(() => {
    if (isGone) leaveNaming(reasonOf);
  }, [isGone, reasonOf]);

  if (!layout) return null;
  return createPortal(
    placed.map(({ each, row }) => (
      <div
        key={each.entry}
        className={css.place}
        style={{
          top: row * layout.rowHeight,
          left: layout.left,
          width: layout.width,
          height: layout.rowHeight,
        }}
      >
        {each === naming ? <Field naming={each} /> : <Written naming={each} />}
      </div>
    )),
    layout.rows,
  );
}

/** As the list will show it. */
function Written({ naming: { name, isFolder } }: { naming: Naming }) {
  const at = extensionStart(name, isFolder);
  return (
    <span className={css.written}>
      {name.slice(0, at)}
      <span className={css.extension}>{name.slice(at)}</span>
    </span>
  );
}

function Field({ naming }: { naming: Naming }) {
  const { t } = useText();
  const reasonOf = useNameReason();
  const { name, before, isFolder } = naming;
  const input = useRef<HTMLInputElement>(null);
  // biome-ignore lint/correctness/useExhaustiveDependencies: once, when it appears
  useLayoutEffect(() => {
    input.current?.focus({ preventScroll: true });
    input.current?.setSelectionRange(0, extensionStart(before, isFolder));
  }, []);
  const problem = problemOf(naming);
  const extension = (text: string) => text.slice(extensionStart(text, isFolder)).toLowerCase();
  const note = problem
    ? reasonOf(problem, name)
    : extension(name) !== extension(before)
      ? t("operations.extensionChange")
      : null;
  /** The list has the keyboard again. */
  const done = () => requestAnimationFrame(focusPage);
  return (
    <>
      <input
        ref={input}
        className={css.input}
        aria-label={t("operations.newNameOf", { name: before })}
        aria-invalid={problem !== null}
        aria-describedby={note ? "naming-note" : undefined}
        spellCheck={false}
        autoComplete="off"
        value={name}
        onChange={(event) => typeName(event.target.value)}
        // Another window in front does not end it.
        onBlur={() => document.activeElement !== input.current && leaveNaming(reasonOf)}
        onDoubleClick={(event) => event.stopPropagation()}
        onKeyDown={(event) => {
          if (event.nativeEvent.isComposing) return;
          if (event.key === "Enter") {
            if (confirmNaming()) done();
          } else if (event.key === "Escape") {
            giveUpNaming();
            done();
          } else if (event.key === "Tab" && !event.ctrlKey && !event.altKey) {
            nameNext(event.shiftKey ? -1 : 1);
            if (!useNaming.getState().naming) done();
          } else return;
          event.preventDefault();
          event.stopPropagation();
        }}
      />
      {note && (
        <p
          id="naming-note"
          role={problem ? "alert" : "status"}
          className={css.note}
          data-problem={problem !== null || undefined}
        >
          {note}
        </p>
      )}
    </>
  );
}
