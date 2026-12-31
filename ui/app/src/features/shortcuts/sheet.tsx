import { Button, Dialog, IconButton, Keys, ScrollArea, tip } from "@goodfiles/kit";
import { PencilSimple, X } from "@phosphor-icons/react";
import { Fragment, useEffect, useId, useRef } from "react";
import { shortcutsOf, useShortcutChanges } from "../../core/commands";
import { useText } from "../../core/environment";
import type { CommandGroup } from "../../core/feature";
import { readGlobalShortcut, useGlobalShortcut } from "../../core/global-shortcut";
import { showError } from "../../core/notice";
import { useMoreBelow } from "../settings/more-below";
import { readSections, type Section, type Texts } from "./items";
import css from "./sheet.module.css";
import { closeSheet, customize, useSheet } from "./store";

const COLUMNS: readonly (readonly CommandGroup[])[] = [
  ["navigation", "windows", "quickPreview", "palette"],
  ["files", "split"],
  ["search", "view", "viewer", "editor"],
];

/** Shown in one line: the ends of the two ids, and the name of both together. */
const PAIRS = [
  ["back", "forward", "backForward"],
  ["undo", "redo", "undoRedo"],
  ["zoomIn", "zoomOut", "zoom"],
  ["copyRight", "copyLeft", "copyToOtherPane"],
  ["moveRight", "moveLeft", "moveToOtherPane"],
] as const;

export interface Line {
  id: string;
  title: string;
  shortcuts: readonly string[];
  /** Stands there when there are no keys to show. */
  instead?: string;
}

/**
 * What a group shows: the first shortcut of everything that has one. `global` is `undefined`
 * when it cannot be read.
 */
export function linesOf(
  { items }: Pick<Section, "items">,
  global: string | null | undefined,
  { t }: Pick<Texts, "t">,
): Line[] {
  const lines = items.flatMap((item): Line[] => {
    const { id, title } = item;
    const line = { id, title, shortcuts: [] };
    if (item.kind === "keys") {
      const { shortcuts } = item.keys;
      return [shortcuts ? { ...line, shortcuts } : { ...line, instead: t("shortcuts.justType") }];
    }
    if (item.kind === "global" && global === undefined) {
      return [{ ...line, instead: t("shortcuts.unreadable") }];
    }
    const first = item.kind === "command" ? shortcutsOf(item.command)[0] : global;
    return first ? [{ ...line, shortcuts: [first] }] : [];
  });
  for (const [one, other, name] of PAIRS) {
    const first = lines.findIndex(({ id }) => id.endsWith(`.${one}`));
    const second = lines.findIndex(({ id }) => id.endsWith(`.${other}`));
    const [a, b] = [lines[first], lines[second]];
    if (!a || !b) continue;
    const both = { id: a.id, title: t(`shortcuts.${name}`) };
    lines[first] = { ...both, shortcuts: [...a.shortcuts, ...b.shortcuts] };
    lines.splice(second, 1);
  }
  return lines;
}

export function ShortcutSheet() {
  const { t } = useText();
  const open = useSheet((state) => state.open);
  return (
    <Dialog
      open={open}
      title={t("shortcuts.title")}
      bare
      width={1180}
      height={620}
      dismissable
      onClose={closeSheet}
    >
      <Content />
    </Dialog>
  );
}

function Content() {
  const text = useText();
  const { t } = text;
  useShortcutChanges();
  const { shortcut = null, active, unavailable } = useGlobalShortcut();
  const global = unavailable ? undefined : active ? shortcut : null;
  useEffect(() => void readGlobalShortcut(), []);
  const scroller = useRef<HTMLDivElement>(null);
  const end = useRef<HTMLDivElement>(null);
  const more = useMoreBelow(scroller, end);
  const sections = readSections(text);
  return (
    <>
      <header className={css.header}>
        <h2 className={css.title}>{t("shortcuts.title")}</h2>
        <Button icon={PencilSimple} onClick={() => customize().catch(showError)}>
          {t("shortcuts.customize")}
        </Button>
        <IconButton icon={X} size={16} label={t("shortcuts.close")} onClick={closeSheet} />
      </header>
      <div className={css.body} data-more={more || undefined}>
        <ScrollArea scroller={scroller} className={css.scroller}>
          <section
            className={css.columns}
            aria-label={t("shortcuts.title")}
            // The arrow keys scroll it.
            // biome-ignore lint/a11y/noNoninteractiveTabindex: it could not be read to its end
            tabIndex={0}
            data-initial-focus
            // Outlined when the keyboard comes back, but not when the list has just opened.
            onBlur={({ currentTarget }) => currentTarget.toggleAttribute("data-left", true)}
          >
            {COLUMNS.map((groups) => (
              <div key={groups[0]} className={css.column}>
                {groups.flatMap((group) => {
                  const section = sections.find((each) => each.group === group);
                  const lines = section ? linesOf(section, global, text) : [];
                  return section && lines.length > 0
                    ? [<Group key={group} title={t(section.title)} lines={lines} />]
                    : [];
                })}
              </div>
            ))}
          </section>
          <div ref={end} className={css.end} />
        </ScrollArea>
      </div>
    </>
  );
}

function Group({ title, lines }: { title: string; lines: readonly Line[] }) {
  const id = useId();
  return (
    <div>
      <h3 id={id} className={css.group}>
        {title}
      </h3>
      <dl className={css.lines} aria-labelledby={id}>
        {lines.map((line) => (
          <div key={line.id} className={css.line}>
            <dt className={css.name} {...tip(line.title, { cut: true })}>
              {line.title}
            </dt>
            <dd className={css.keys}>
              {line.instead && <span className={css.instead}>{line.instead}</span>}
              {line.shortcuts.map((each, i) => (
                <Fragment key={each}>
                  {i > 0 && <span>/</span>}
                  <Keys shortcut={each} />
                </Fragment>
              ))}
            </dd>
          </div>
        ))}
      </dl>
    </div>
  );
}
