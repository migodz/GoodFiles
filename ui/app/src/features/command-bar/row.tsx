import type { Excerpt } from "@goodfiles/contracts";
import { FileGlyph, FileName, Keys } from "@goodfiles/kit";
import { ClockCounterClockwise, type Icon, Lightning } from "@phosphor-icons/react";
import { memo, type ReactNode } from "react";
import { useText } from "../../core/environment";
import { useLocations } from "../../core/locations";
import { type FileItem, type Item, stemLength } from "./items";
import { passageParts } from "./passage";
import { Picture } from "./pictures";
import { parentFolder, placeText, shortDate } from "./place-text";
import css from "./row.module.css";
import { run } from "./store";

interface Props {
  id: string;
  item: Item;
  current: boolean;
  /** With a second line that says where it is from, as in results. */
  detailed: boolean;
}

/** Choosing another item draws two rows again, not all of them. */
export const Row = memo(function Row({ id, item, current, detailed }: Props) {
  return (
    // biome-ignore lint/a11y/useKeyWithClickEvents: the field handles all keys
    <div
      id={id}
      role="option"
      aria-selected={current}
      className={css.row}
      data-detailed={detailed || undefined}
      onClick={() => run(item)}
    >
      <Parts item={item} current={current} detailed={detailed} />
    </div>
  );
});

function Parts({ item, current, detailed }: Omit<Props, "id">) {
  if (item.kind === "file") return <FileParts item={item} detailed={detailed} />;
  if (item.kind === "history") {
    return <Line icon={ClockCounterClockwise} name={<FileName name={item.text} />} />;
  }
  // Actions have a list of their own.
  if (item.kind === "action") return null;
  return <NamedParts item={item} current={current} detailed={detailed} />;
}

function NamedParts(props: {
  item: Exclude<Item, { kind: "file" | "history" | "action" }>;
  current: boolean;
  detailed: boolean;
}) {
  const { item, current, detailed } = props;
  const { t } = useText();
  const { title, icon, highlights } = item;
  const shortcut = item.kind === "command" ? item.shortcut : undefined;
  const from =
    item.kind === "command" ? t(item.source) : (item.page ?? t("command-bar.group.settings"));
  // Without a shortcut of its own, the key that runs it now is shown.
  const keys = shortcut ?? (current && detailed ? "Enter" : undefined);
  return (
    <Line
      icon={icon ?? Lightning}
      name={<FileName name={title} highlights={highlights} />}
      detail={detailed && from}
      end={keys && <Keys shortcut={keys} />}
    />
  );
}

function FileParts({ item, detailed }: { item: FileItem; detailed: boolean }) {
  const text = useText();
  const locations = useLocations((state) => state.items);
  const { path, name, type, modifiedMs, highlights, excerpt } = item;
  const folder = parentFolder(path);
  return (
    <Line
      glyph={
        <Picture path={path} size={detailed ? 26 : 22}>
          <FileGlyph kind={type} size={detailed ? 28 : 22} />
        </Picture>
      }
      name={
        <FileName
          name={name}
          extension={name.slice(stemLength(name, type))}
          highlights={highlights}
        />
      }
      detail={
        excerpt ? <Passage excerpt={excerpt} /> : detailed && folder && placeText(folder, locations)
      }
      place={excerpt ? [folder, excerpt.text].join("\n") : (folder ?? undefined)}
      end={
        excerpt && excerpt.page !== null
          ? text.t("command-bar.page", { page: excerpt.page })
          : modifiedMs !== null && shortDate(new Date(modifiedMs), text)
      }
    />
  );
}

/** One line of the passage, with the first match in sight. */
function Passage({ excerpt }: { excerpt: Excerpt }) {
  return passageParts(excerpt).map(({ text, matched }, index) =>
    // biome-ignore lint/suspicious/noArrayIndexKey: they have no other name
    matched ? <mark key={index}>{text}</mark> : text,
  );
}

function Line(props: {
  icon?: Icon | undefined;
  glyph?: ReactNode;
  name: ReactNode;
  detail?: ReactNode;
  /** The detail in full. */
  place?: string | undefined;
  end?: ReactNode;
}) {
  const { icon: Glyph, glyph, name, detail, place, end } = props;
  return (
    <>
      <span className={css.icon}>{Glyph ? <Glyph size={18} aria-hidden /> : glyph}</span>
      <span className={css.text}>
        {name}
        {detail && (
          <span className={css.detail} title={place}>
            {detail}
          </span>
        )}
      </span>
      {end && <span className={css.end}>{end}</span>}
    </>
  );
}
