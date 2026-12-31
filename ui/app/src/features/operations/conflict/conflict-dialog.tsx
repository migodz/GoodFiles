import type { Conflict, FileFacts, Resolution } from "@goodfiles/contracts";
import { Button, Checkbox, RadioGroup, Spinner, TagLabel, tip } from "@goodfiles/kit";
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
  KEYS,
  pairOf,
  type Question,
  questionOf,
} from "./model";
import { useConflicts } from "./state";
import { decide, leaveConflicts } from "./store";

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
  const first = firstChoice(conflict);
  const [choice, setChoice] = useState<Resolution>(first);
  const [rest, setRest] = useState(true);
  // Deleting others for good is agreed to separately, and again each time.
  const [restForGood, setRestForGood] = useState(false);
  const options = useRef<HTMLDivElement>(null);
  const forGood = isForGood(conflict, choice);
  const choices = choicesOf(conflict);
  // The same files with new facts keep the choice, unless it is not offered any more or would
  // now delete a file for good. Other files begin with the safe one.
  const facts = JSON.stringify([incoming, existing, conflict.replacedIsKept]);
  const [before, setBefore] = useState({ path: incoming.path, facts, resets: 0 });
  if (before.facts !== facts) {
    const isNext = before.path !== incoming.path;
    const isUnsafe = forGood || !choices.includes(choice);
    const resets = before.resets + (isUnsafe && !isNext ? 1 : 0);
    setBefore({ path: incoming.path, facts, resets });
    if (isNext || isUnsafe) setChoice(isNext ? first : "keepBoth");
    if (isUnsafe && !isNext) setRest(false);
    if (isNext || isUnsafe) setRestForGood(false);
  }
  // biome-ignore lint/correctness/useExhaustiveDependencies: at first, and with the next item
  useLayoutEffect(() => {
    const chosen = options.current?.querySelector<HTMLElement>("input:checked");
    chosen?.closest("label")?.scrollIntoView({ block: "nearest" });
    chosen?.focus({ preventScroll: true });
  }, [before.path, before.resets]);

  const choose = (chosen: Resolution) => {
    setChoice(chosen);
    if (!isForGood(conflict, chosen)) setRestForGood(false);
  };
  const submit = () => {
    if (waiting) return;
    const all = forGood ? restForGood : rest;
    // The next question begins as this one was left.
    if (others > 0) setRest(all);
    void decide(conflict, choice, all && others > 0);
  };

  const pair = pairOf(conflict);
  const others = total - index;
  const way = moves ? "Move" : "";
  const typeOf = ({ kind }: FileFacts) => (kind === "folder" ? "Folder" : "");
  const labels: Partial<Record<Resolution, string>> = {
    replace: `replace${typeOf(existing)}`,
    ...(pair !== "files" && { keepBoth: "keepBothItems" }),
  };
  const details: Record<Resolution, string> = {
    replace: isForGood(conflict, "replace")
      ? "replaceForGood"
      : typeOf(existing)
        ? "replaceFolderDescription"
        : `replaceDescription${typeOf(incoming)}${way}`,
    keepBoth: `keepBothDescription${typeOf(incoming)}`,
    skip: `skipDescription${typeOf(incoming)}${way}`,
    keepNewer: isForGood(conflict, "keepNewer") ? "keepNewerForGood" : "keepNewerDescription",
    merge: "mergeDescription",
  };
  const name = incoming.path.slice(incoming.path.lastIndexOf("\\") + 1);
  const destination = pathSteps(parentPath(existing.path), locations).slice(-2).join(" / ");
  const onKeyDown = (event: KeyboardEvent) => {
    if (event.ctrlKey || event.altKey || event.shiftKey || event.metaKey) return;
    const chosen = choices.find((each) => KEYS[each] === event.key);
    if (!chosen) return;
    event.preventDefault();
    choose(chosen);
    options.current?.querySelectorAll("input")[choices.indexOf(chosen)]?.focus();
  };
  const title = t(`operations.conflict.${existing.kind === "folder" ? "folderTitle" : "title"}`);
  const about = t(`operations.conflict.description${way}`, {
    name: shortName(name),
    destination,
    index,
    total,
  });
  const newer = incoming.modifiedMs - existing.modifiedMs;
  return (
    <Dialog
      open={open}
      title={`${title}\n${about}`}
      header={
        <header className={css.header}>
          <h2>{title}</h2>
          <p {...tip(incoming.path)}>{about}</p>
        </header>
      }
      width={680}
      className={pair === "files" ? `${css.dialog} ${css.tall}` : css.dialog}
      {...(pair === "files" && { height: 756 })}
      danger={forGood}
      onClose={leaveConflicts}
      onSubmit={submit}
      onKeyDown={onKeyDown}
      note={
        others > 0 && (
          <div className={css.rest} data-for-good={forGood || undefined}>
            <Checkbox
              checked={forGood ? restForGood : rest}
              onChange={forGood ? setRestForGood : setRest}
            >
              {forGood
                ? t("operations.conflict.applyToRestForGood")
                : t("operations.conflict.applyToRest", { count: others })}
              {forGood && restForGood && (
                <span className={css.warning}>{t("operations.conflict.restForGood")}</span>
              )}
            </Checkbox>
          </div>
        )
      }
      footer={
        <>
          <Button size="large" onClick={leaveConflicts}>
            {t("operations.cancel")}
          </Button>
          <Button
            size="large"
            variant={forGood ? "danger" : "primary"}
            type="submit"
            disabled={waiting}
          >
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
          onChange={choose}
          options={choices.map((value) => ({
            value,
            label: t(`operations.conflict.${labels[value] ?? value}`),
            detail: t(`operations.conflict.${details[value]}`, {
              name: shortName(conflict.keepBothName),
            }),
            danger: isForGood(conflict, value),
            hint: KEYS[value],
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
