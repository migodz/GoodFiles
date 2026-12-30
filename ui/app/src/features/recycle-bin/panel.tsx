import type { RecycledItem } from "@goodfiles/contracts";
import { Button, IconButton, Keys, MenuButton, tip } from "@goodfiles/kit";
import {
  Database,
  DotsThree,
  File,
  FolderSimple,
  FrameCorners,
  type Icon,
  Info,
  Trash,
  WarningCircle,
} from "@phosphor-icons/react";
import type { ReactNode } from "react";
import { commandEntry, commandTitle, tidyEntries } from "../../core/command-items";
import { runCommand, useCommandEnabled } from "../../core/commands";
import { useText } from "../../core/environment";
import { now } from "../../core/params";
import { PathText } from "../operations/path-text";
import { parentPath } from "../operations/paths";
import { Paper, useDimensions } from "../operations/pictures";
import { useTypeName } from "../operations/type-name";
import css from "./panel.module.css";
import { picturedOf, selectedOf, usageOf, useBin } from "./store";

/** Beside the list, about what is selected. */
export function Panel() {
  const { t, bytes, number } = useText();
  const bin = useBin();
  const items = selectedOf(bin);
  const [first] = items;
  const usage = usageOf(bin);
  return (
    <section className={css.panel} aria-label={t("recycle-bin.details")}>
      <div className={css.tools}>
        <MenuButton
          label={t("operations.moreActions")}
          align="end"
          entries={tidyEntries([
            commandEntry("recycle-bin.selectAll", t),
            commandEntry("recycle-bin.clearSelection", t),
            "divider",
            commandEntry("recycle-bin.deletePermanently", t, { danger: true }),
          ])}
        >
          {(trigger) => (
            <IconButton icon={DotsThree} label={t("operations.moreActions")} {...trigger} />
          )}
        </MenuButton>
      </div>
      <div className={css.well}>
        {items.length === 0 && <Trash size={64} weight="thin" aria-hidden />}
        {items.length === 1 && first && <Single item={first} />}
        {items.length > 1 && <Stack items={items.slice(0, 3)} />}
      </div>
      {!first && (
        <div className={css.about}>
          <h2 className={css.title}>{t("recycle-bin.title")}</h2>
          <dl className={css.facts}>
            <Fact icon={File} label={t("recycle-bin.count")}>
              {number(usage.items)}
            </Fact>
            <Fact icon={Database} label={t("recycle-bin.totalSize")}>
              {bytes(usage.bytes)}
            </Fact>
          </dl>
        </div>
      )}
      {items.length === 1 && first && <One key={first.id} item={first} />}
      {items.length > 1 && <Many items={items} />}
    </section>
  );
}

function Single({ item }: { item: RecycledItem }) {
  return <Paper of={picturedOf(item)} width={320} height={248} glyph={96} />;
}

/** The first one lies on top. */
function Stack({ items }: { items: readonly RecycledItem[] }) {
  return (
    <span className={css.stack}>
      {items.toReversed().map((item) => (
        <span key={item.id}>
          <Paper of={picturedOf(item)} width={200} height={170} glyph={72} sheet />
        </span>
      ))}
    </span>
  );
}

function Fact({
  icon: Glyph,
  label,
  children,
}: {
  icon: Icon;
  label: string;
  children: ReactNode;
}) {
  return (
    <div>
      <dt>
        <Glyph size={16} aria-hidden />
        {label}
      </dt>
      <dd>{children}</dd>
    </div>
  );
}

function Note({ icon: Glyph, children }: { icon: Icon; children: ReactNode }) {
  return (
    <p className={css.note}>
      <Glyph size={18} aria-hidden />
      <span>{children}</span>
    </p>
  );
}

/** Today and yesterday by name, then the whole date. */
function useDeletedAt(): (ms: number) => string {
  const { t, day, time } = useText();
  return (ms) => {
    const date = new Date(ms);
    const days = Math.round(
      (new Date(now()).setHours(0, 0, 0, 0) - new Date(ms).setHours(0, 0, 0, 0)) / 86_400_000,
    );
    if (days === 0) return t("operations.todayAt", { time: time(date) });
    if (days === 1) return t("operations.yesterdayAt", { time: time(date) });
    return t("recycle-bin.dateTime", { day: day(date, true), time: time(date) });
  };
}

function One({ item }: { item: RecycledItem }) {
  const { t, bytes } = useText();
  const { nameOf } = useTypeName();
  const deletedAt = useDeletedAt();
  const dimensions = useDimensions(picturedOf(item));
  const { name, kind, size, originalPath, nameTaken, originalFolderExists } = item;
  const canPurge = useCommandEnabled("recycle-bin.deletePermanently");
  return (
    <>
      <div className={css.about}>
        <h2 className={css.title} {...tip(name, { cut: true })}>
          {name}
        </h2>
        <dl className={css.facts}>
          <Fact icon={File} label={t("recycle-bin.kind")}>
            {nameOf(name, kind)}
          </Fact>
          {dimensions && kind !== "pdf" && (
            <Fact icon={FrameCorners} label={t("recycle-bin.dimensions")}>
              {t("recycle-bin.dimensionsValue", {
                width: String(dimensions.width),
                height: String(dimensions.height),
              })}
            </Fact>
          )}
          {size !== null && (
            <Fact icon={Database} label={t("recycle-bin.size")}>
              {bytes(size)}
            </Fact>
          )}
          <Fact icon={FolderSimple} label={t("recycle-bin.originalPath")}>
            <PathText path={parentPath(originalPath)} short />
          </Fact>
          <Fact icon={Trash} label={t("recycle-bin.deleted")}>
            {deletedAt(item.deletedMs)}
          </Fact>
        </dl>
        {nameTaken && <Note icon={WarningCircle}>{t("recycle-bin.nameTaken")}</Note>}
        {!nameTaken && !originalFolderExists && (
          <Note icon={Info}>{t("recycle-bin.originalFolderMissing")}</Note>
        )}
      </div>
      <footer className={css.footer}>
        <Button variant="primary" onClick={() => runCommand("recycle-bin.restore")}>
          {commandTitle("recycle-bin.restore", t)}
        </Button>
        <Button onClick={() => runCommand("recycle-bin.restoreTo")}>
          {commandTitle("recycle-bin.restoreTo", t)}
        </Button>
        <span className={css.last}>
          <Button
            variant="ghost"
            destructive
            disabled={!canPurge}
            onClick={() => runCommand("recycle-bin.deletePermanently")}
          >
            {commandTitle("recycle-bin.deletePermanently", t)}
          </Button>
        </span>
      </footer>
    </>
  );
}

function Many({ items }: { items: readonly RecycledItem[] }) {
  const { t, bytes, day } = useText();
  const typeName = useTypeName();
  const folders = new Set(items.map(({ originalPath }) => parentPath(originalPath).toLowerCase()));
  const times = items.map(({ deletedMs }) => deletedMs);
  // Not with `Math.min(...times)`: there can be too many for the arguments of one call.
  const from = day(new Date(times.reduce((a, b) => Math.min(a, b))), true);
  const to = day(new Date(times.reduce((a, b) => Math.max(a, b))), true);
  const taken = items.filter(({ nameTaken }) => nameTaken);
  const missing = items.filter(({ originalFolderExists }) => !originalFolderExists);
  const size = items.reduce((sum, item) => sum + (item.size ?? 0), 0);
  return (
    <>
      <div className={css.about}>
        <h2 className={css.title}>{t("recycle-bin.selected", { count: items.length })}</h2>
        <dl className={css.facts}>
          <Fact icon={Database} label={t("recycle-bin.totalSize")}>
            {bytes(size)}
          </Fact>
          <Fact icon={File} label={t("recycle-bin.kind")}>
            {typeName.all(items)}
          </Fact>
          <Fact icon={FolderSimple} label={t("recycle-bin.originalPath")}>
            {folders.size === 1 ? (
              <PathText path={parentPath(items[0]?.originalPath ?? "")} short />
            ) : (
              t("recycle-bin.folders", { count: folders.size })
            )}
          </Fact>
          <Fact icon={Trash} label={t("recycle-bin.deleted")}>
            {from === to ? from : t("recycle-bin.range", { from, to })}
          </Fact>
        </dl>
        {taken.length > 0 ? (
          <Note icon={WarningCircle}>
            {taken.length === 1
              ? t("recycle-bin.nameTakenNamed", { name: taken[0]?.name ?? "" })
              : t("recycle-bin.nameTakenCount", { count: taken.length })}
          </Note>
        ) : (
          missing.length > 0 && (
            <Note icon={Info}>
              {t("recycle-bin.originalFolderMissingCount", { count: missing.length })}
            </Note>
          )
        )}
      </div>
      <footer className={css.footer}>
        <Button variant="primary" onClick={() => runCommand("recycle-bin.restore")}>
          {t("recycle-bin.restoreCount", { count: items.length })}
        </Button>
        <Button onClick={() => runCommand("recycle-bin.clearSelection")}>
          {commandTitle("recycle-bin.clearSelection", t)}
        </Button>
        <span className={css.last}>
          <Keys shortcut="Esc" />
        </span>
      </footer>
    </>
  );
}
