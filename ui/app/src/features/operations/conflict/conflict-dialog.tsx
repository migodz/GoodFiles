import type { Conflict, FileFacts, Resolution } from "@goodfiles/contracts";
import { Button, Checkbox, RadioGroup, Spinner, TagLabel } from "@goodfiles/kit";
import { Check, NotEquals } from "@phosphor-icons/react";
import { type KeyboardEvent, useLayoutEffect, useRef, useState } from "react";
import { useText } from "../../../core/environment";
import { useLocations } from "../../../core/locations";
import { Dialog } from "../dialog";
import { parentPath, pathSteps } from "../paths";
import { Picture, type Pictured, useVisual } from "../pictures";
import { shortName } from "../short-name";
import { useTasks } from "../tasks";
import { clockTime } from "./clock-time";
import css from "./conflict-dialog.module.css";
import {
  choicesOf,
  firstChoice,
  isForGood,
  isMove,
  pairOf,
  type Question,
  questionOf,
} from "./model";
import { decide, leaveConflicts, useConflicts } from "./store";

/** What to do with an item whose name is taken at the target. */
export function ConflictDialog() {
  const { open, task, answered, time } = useConflicts();
  const status = useTasks(({ tasks }) => (task === null ? undefined : tasks.get(task)?.status));
  const next = status ? questionOf(status, answered) : null;
  // The last one stays while the dialog fades out, or until the host tells the next.
  const [shown, setShown] = useState(next);
  const same = next?.conflict.id === shown?.conflict.id && next?.total === shown?.total;
  if (next && !same) setShown(next);
  if (!status || !shown) return null;
  return (
    <Ask
      key={`${task} ${time}`}
      open={open}
      waiting={open && !next}
      question={next ?? shown}
      moves={isMove(status)}
    />
  );
}

interface Props {
  open: boolean;
  waiting: boolean;
  question: Question;
  moves: boolean;
}

function Ask({ open, waiting, question, moves }: Props) {
  const { t } = useText();
  const { conflict, index, total } = question;
  const { incoming, existing } = conflict;
  const locations = useLocations((state) => state.items);
  const [choice, setChoice] = useState<Resolution>(firstChoice(conflict));
  const [rest, setRest] = useState(true);
  const options = useRef<HTMLDivElement>(null);
  // The same file with new facts keeps the choice, unless it would delete a file for good that
  // was to be kept. Another one begins with the safe one.
  const [{ path, kept }, setBefore] = useState({
    path: incoming.path,
    kept: conflict.replacedIsKept,
  });
  if (path !== incoming.path || kept !== conflict.replacedIsKept) {
    setBefore({ path: incoming.path, kept: conflict.replacedIsKept });
    if (path !== incoming.path || isForGood(conflict, choice)) setChoice(firstChoice(conflict));
  }
  // biome-ignore lint/correctness/useExhaustiveDependencies: moves with the next item
  useLayoutEffect(() => {
    const inside = options.current?.contains(document.activeElement);
    if (inside) options.current?.querySelector<HTMLElement>("input:checked")?.focus();
  }, [path]);

  const pair = pairOf(conflict);
  const others = total - index;
  const way = moves ? "Move" : "";
  const typeOf = ({ kind }: FileFacts) => (kind === "folder" ? "Folder" : "");
  const details: Partial<Record<Resolution, string>> = {
    replace: t(
      isForGood(conflict, "replace")
        ? "operations.conflict.replaceForGood"
        : `operations.conflict.replaceDescription${way}`,
    ),
    keepBoth: t("operations.conflict.keepBothDescription", {
      name: shortName(conflict.keepBothName),
    }),
    skip: t(`operations.conflict.skipDescription${typeOf(incoming)}${way}`),
    keepNewer: t(
      isForGood(conflict, "keepNewer")
        ? "operations.conflict.keepNewerForGood"
        : "operations.conflict.keepNewerDescription",
    ),
    merge: t("operations.conflict.mergeDescription"),
  };
  const choices = choicesOf(conflict);
  const name = incoming.path.slice(incoming.path.lastIndexOf("\\") + 1);
  const destination = pathSteps(parentPath(existing.path), locations).slice(-2).join(" / ");
  const onKeyDown = (event: KeyboardEvent) => {
    if (event.ctrlKey || event.altKey || event.shiftKey || event.metaKey) return;
    const chosen = choices[Number(event.key) - 1];
    if (!chosen) return;
    event.preventDefault();
    setChoice(chosen);
    options.current?.querySelectorAll("input")[choices.indexOf(chosen)]?.focus();
  };
  const newer = incoming.modifiedMs - existing.modifiedMs;
  return (
    <Dialog
      open={open}
      title={t(
        existing.kind === "folder"
          ? "operations.conflict.folderTitle"
          : "operations.conflict.title",
      )}
      description={
        <span className={css.about} title={incoming.path}>
          {t(`operations.conflict.description${way}`, {
            name: shortName(name),
            destination,
            index,
            total,
          })}
        </span>
      }
      width={680}
      className={pair === "files" ? `${css.dialog} ${css.tall}` : css.dialog}
      {...(pair === "files" && { height: 756 })}
      onClose={leaveConflicts}
      onSubmit={() => !waiting && void decide(conflict, choice, rest && others > 0)}
      onKeyDown={onKeyDown}
      note={
        others > 0 && (
          <Checkbox checked={rest} onChange={setRest}>
            {t("operations.conflict.applyToRest", { count: others })}
          </Checkbox>
        )
      }
      footer={
        <>
          <Button size="large" onClick={leaveConflicts}>
            {t("operations.cancel")}
          </Button>
          <Button size="large" variant="primary" type="submit" disabled={waiting}>
            {t("operations.continue")}
          </Button>
        </>
      }
    >
      <div className={css.sides}>
        <Side
          title={t(`operations.conflict.incoming${typeOf(incoming)}${way}`)}
          facts={incoming}
          other={existing}
          age={Math.sign(newer)}
          pictured={pair === "files"}
        />
        <Side
          title={t(`operations.conflict.existing${typeOf(existing)}`)}
          facts={existing}
          other={incoming}
          age={-Math.sign(newer)}
          pictured={pair === "files"}
        />
      </div>
      {pair === "files" && <Contents conflict={conflict} />}
      <div ref={options} className={css.options}>
        <RadioGroup
          cards
          label={t("operations.conflict.title")}
          value={choice}
          onChange={setChoice}
          options={choices.map((value, i) => ({
            value,
            label: t(`operations.conflict.${value}`),
            detail: details[value] ?? "",
            hint: String(i + 1),
          }))}
        />
      </div>
    </Dialog>
  );
}

function Contents({ conflict: { identical, incoming, existing } }: { conflict: Conflict }) {
  const { t } = useText();
  // Files of different size need no comparison.
  const same = incoming.size === existing.size ? identical : false;
  return (
    <p className={css.contents} role="status">
      {same === null ? <Spinner size={14} /> : same ? <Check size={16} /> : <NotEquals size={16} />}
      {t(
        same === null
          ? "operations.conflict.contentComparing"
          : same
            ? "operations.conflict.contentSame"
            : "operations.conflict.contentDifferent",
      )}
    </p>
  );
}

interface SideProps {
  title: string;
  facts: FileFacts;
  other: FileFacts;
  /** 1 when it is the newer one, -1 when it is the older one. */
  age: number;
  pictured: boolean;
}

const pictureOf = ({ path, kind, modifiedMs }: FileFacts): Pictured => ({
  item: { kind: "path", path },
  id: path,
  kind,
  modifiedMs,
});

function Side({ title, facts, other, age, pictured }: SideProps) {
  const { t, bytes, day, time } = useText();
  const own = useVisual(pictureOf(facts));
  const theirs = useVisual(pictureOf(other));
  const date = new Date(facts.modifiedMs);
  const plays = facts.kind === "video" || facts.kind === "audio";
  const size = (visual: typeof own) =>
    visual &&
    visual.width > 0 &&
    t("operations.dimensionsValue", { width: String(visual.width), height: String(visual.height) });
  const length = (visual: typeof own) => visual?.durationMs != null && clockTime(visual.durationMs);
  const extent = plays ? length : size;
  return (
    <section className={css.side} aria-label={title}>
      {pictured && (
        <Picture ground={css.picture} of={pictureOf(facts)} width={302} height={156} glyph={64} />
      )}
      <h3 className={css.title}>
        {title}
        {age !== 0 && (
          <TagLabel color={age > 0 ? "green" : "amber"}>
            {t(age > 0 ? "operations.conflict.newer" : "operations.conflict.older")}
          </TagLabel>
        )}
      </h3>
      <dl className={css.facts}>
        <Fact name={t("operations.conflict.modified")} differs={age !== 0}>
          {t("operations.dateTime", { day: day(date, true), time: time(date) })}
        </Fact>
        {facts.size !== null && (
          <Fact name={t("operations.conflict.size")} differs={facts.size !== other.size}>
            {bytes(facts.size)}
          </Fact>
        )}
        {pictured && extent(own) && facts.kind !== "pdf" && (
          <Fact
            name={t(plays ? "operations.conflict.duration" : "operations.conflict.dimensions")}
            differs={Boolean(extent(theirs)) && extent(own) !== extent(theirs)}
          >
            {extent(own) || ""}
          </Fact>
        )}
      </dl>
    </section>
  );
}

function Fact({ name, differs, children }: { name: string; differs: boolean; children: string }) {
  return (
    <div>
      <dt>{name}</dt>
      <dd data-differs={differs || undefined}>{children}</dd>
    </div>
  );
}
