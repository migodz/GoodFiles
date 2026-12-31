import { Button, Checkbox, IconButton, Switch, TextField, tip } from "@goodfiles/kit";
import { Copy, Star } from "@phosphor-icons/react";
import { type KeyboardEvent, useEffect, useId, useState } from "react";
import { call } from "../../core/bridge";
import { useText } from "../../core/environment";
import { useMeasured } from "../operations/total";
import css from "./general-tab.module.css";
import { Line, Note, Row, useMoment } from "./rows";
import { change, type Subject, useProperties } from "./store";

interface Props {
  subject: Subject;
  /** Why nothing can be changed here. */
  fixed: string | undefined;
  onError: (error: unknown) => void;
}

export function GeneralTab({ subject, fixed, onError }: Props) {
  const { t, bytes, number } = useText();
  const moment = useMoment();
  const { facts, now } = useProperties();
  const open = useProperties((state) => state.open);
  const measured = useMeasured(open ? subject.items : null);
  const { sum } = measured ?? {};
  const size = (value: number | undefined) => {
    if (!sum || value === undefined) return undefined;
    const size = t("properties.sizeWithBytes", { size: bytes(value), bytes: number(value) });
    return sum.unreadable > 0 ? t("common.sizeAtLeast", { size }) : size;
  };
  const several = subject.count > 1;
  // Known from the list at once; `null` where several differ, or Windows does not know.
  const known = !several && subject.modifiedMs > 0 ? moment(subject.modifiedMs) : undefined;
  const when = (ms: number | null | undefined, early?: string) =>
    ms === undefined ? early : ms === null ? "" : moment(ms);
  const place = several || subject.kind !== "folder" || subject.folder !== subject.path;
  const hasDetails = now.title !== null || now.authors !== null || now.rating !== null;
  return (
    <>
      {!several && !subject.hasFolder && <OpensWith subject={subject} onError={onError} />}
      <Row
        label={t("properties.location")}
        action={
          <IconButton
            icon={Copy}
            size={16}
            label={t("properties.copyPath")}
            onClick={() => {
              const text = several ? subject.folder : subject.path;
              call("shell.setClipboardText", { text }).catch(onError);
            }}
          />
        }
      >
        <Path path={place ? subject.folder : subject.path} />
      </Row>
      <Row label={t("properties.size")}>{size(sum?.bytes)}</Row>
      <Row label={t("properties.sizeOnDisk")}>{size(sum?.diskBytes)}</Row>
      {subject.hasFolder && (
        <Row label={t("properties.contains")}>
          {sum && t("properties.containsValue", { files: sum.files, folders: sum.folders })}
        </Row>
      )}
      {sum && sum.unreadable > 0 && (
        <Note>{t("common.foldersNotCounted", { count: sum.unreadable })}</Note>
      )}
      <Line />
      <Row label={t("properties.created")}>{when(facts?.createdMs)}</Row>
      <Row label={t("properties.modified")}>{when(facts?.modifiedMs, known)}</Row>
      <Row label={t("properties.accessed")}>{when(facts?.accessedMs)}</Row>
      <Line />
      {hasDetails && (
        <>
          <Detail field="title" label={t("properties.editTitle")} fixed={fixed} />
          <Detail field="authors" label={t("properties.editAuthor")} fixed={fixed} />
          {now.rating !== null && (
            <Row label={t("properties.editRating")}>
              <Rating value={now.rating} fixed={fixed} />
            </Row>
          )}
          <Line />
        </>
      )}
      <Attribute name="readOnly" subject={subject} fixed={fixed} />
      <Attribute name="hidden" subject={subject} fixed={fixed} />
      {subject.hasFolder && <Recursive />}
    </>
  );
}

function OpensWith({ subject, onError }: Omit<Props, "fixed">) {
  const { t } = useText();
  const [app, setApp] = useState<string>();
  const [asked, setAsked] = useState(0);
  // biome-ignore lint/correctness/useExhaustiveDependencies: asks again after a change
  useEffect(() => {
    let wanted = true;
    call("shell.openWithApps", { items: [...subject.items] }).then(
      ({ apps }) => wanted && setApp(apps.find((each) => each.default)?.name ?? ""),
      () => wanted && setApp(""),
    );
    return () => {
      wanted = false;
    };
  }, [subject, asked]);
  useEffect(() => {
    // The choice is made in a window of Windows, and this one comes back after it.
    const again = () => setAsked((count) => count + 1);
    addEventListener("focus", again);
    return () => removeEventListener("focus", again);
  }, []);
  const choose = async () => {
    await call("shell.performAction", { action: "chooseApp", items: [...subject.items] });
    setAsked((count) => count + 1);
  };
  return (
    <Row
      label={t("properties.opensWith")}
      action={
        !subject.inBin && (
          <Button size="compact" onClick={() => void choose().catch(onError)}>
            {t("properties.change")}
          </Button>
        )
      }
    >
      {app}
    </Row>
  );
}

/** Wide characters count twice. */
const lengthOf = (text: string) => [...text].reduce((sum, c) => sum + (c > "\u2e80" ? 2 : 1), 0);
const MOST = 48;

/** As Windows writes it. A long one keeps its beginning and the last two folders. */
function Path({ path }: { path: string }) {
  const root = /^(\\\\[^\\]+\\[^\\]+|[A-Za-z]:)/.exec(path)?.[0] ?? "";
  const steps = path.slice(root.length).split("\\").filter(Boolean);
  const short =
    lengthOf(path) > MOST && steps.length > 2 ? [root, "…", ...steps.slice(-2)].join("\\") : path;
  return (
    <span className={css.path} {...tip(path, { cut: short === path })}>
      {short}
    </span>
  );
}

interface DetailProps {
  field: "title" | "authors";
  label: string;
  fixed: string | undefined;
}

function Detail({ field, label, fixed }: DetailProps) {
  const value = useProperties((state) => state.now[field]);
  if (value === null) return null;
  return (
    <Row label={label}>
      <span className={css.field} {...tip(fixed)}>
        <TextField
          hideLabel
          size="compact"
          label={label}
          value={value}
          disabled={fixed !== undefined}
          onChange={(text) => change({ [field]: text })}
        />
      </span>
    </Row>
  );
}

const STARS = [1, 2, 3, 4, 5];

function Rating({ value, fixed }: { value: number; fixed: string | undefined }) {
  const { t } = useText();
  const [over, setOver] = useState(0);
  const set = (stars: number) => fixed === undefined && change({ rating: stars });
  const onKeyDown = (event: KeyboardEvent<HTMLElement>) => {
    const step = { ArrowRight: 1, ArrowUp: 1, ArrowLeft: -1, ArrowDown: -1 }[event.key];
    const digit = /^[0-5]$/.test(event.key) ? Number(event.key) : undefined;
    const to = digit ?? (step && Math.min(Math.max(value + step, 0), 5));
    if (to === undefined) return;
    event.preventDefault();
    set(to);
  };
  return (
    <span
      role="slider"
      tabIndex={0}
      className={css.rating}
      {...tip(fixed)}
      aria-label={t("properties.editRating")}
      aria-valuemin={0}
      aria-valuemax={5}
      aria-valuenow={value}
      aria-valuetext={t("properties.stars", { count: value })}
      aria-disabled={fixed !== undefined || undefined}
      onKeyDown={onKeyDown}
      onPointerLeave={() => setOver(0)}
    >
      {STARS.map((star) => (
        // biome-ignore lint/a11y/noStaticElementInteractions lint/a11y/useKeyWithClickEvents: the slider around them has the keys
        <span
          key={star}
          data-on={star <= (over || value) || undefined}
          onPointerEnter={() => fixed === undefined && setOver(star)}
          onClick={() => {
            // The same one again takes it away.
            set(star === value ? 0 : star);
            setOver(0);
          }}
        >
          <Star size={18} weight={star <= (over || value) ? "fill" : "regular"} aria-hidden />
        </span>
      ))}
    </span>
  );
}

interface AttributeProps {
  name: "readOnly" | "hidden";
  subject: Subject;
  fixed: string | undefined;
}

function Attribute({ name, subject, fixed }: AttributeProps) {
  const { t } = useText();
  const id = useId();
  const { facts, now } = useProperties();
  const value = now[name];
  const label = t(`properties.${name}`);
  const waiting = facts === null;
  // Of several items that differ, for as long as the dialog is open.
  const mixed = subject.count > 1 && facts?.[name] === null;
  return (
    <Row
      label={label}
      {...(!mixed && { htmlFor: id })}
      action={
        mixed ? (
          <span {...tip(fixed)}>
            <Checkbox
              label={label}
              checked={value === true}
              mixed={value === null}
              disabled={fixed !== undefined}
              onChange={(on) => change({ [name]: on })}
            />
          </span>
        ) : (
          <Switch
            id={id}
            checked={value === true}
            disabled={waiting || fixed !== undefined}
            {...(fixed !== undefined && { reason: fixed })}
            onChange={(on) => change({ [name]: on })}
          />
        )
      }
    >
      {null}
    </Row>
  );
}

function Recursive() {
  const { t } = useText();
  const { before, now, recursive } = useProperties();
  if (before.readOnly === now.readOnly && before.hidden === now.hidden) return null;
  return (
    <div className={css.recursive}>
      <Checkbox checked={recursive} onChange={(on) => useProperties.setState({ recursive: on })}>
        {t("properties.applyToContents")}
      </Checkbox>
    </div>
  );
}
