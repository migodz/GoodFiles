import type { OperationStatus, OperationSummary } from "@goodfiles/contracts";
import { useText } from "../../core/environment";
import { timeLeft } from "../operations/progress";
import type { Task } from "../operations/tasks";
import { verbOf } from "./model";

/** The unit of a formatted size, such as `GB`. */
const unitOf = (size: string) => size.slice(size.search(/\s/) + 1);

/** The sentences that several parts of the page need. */
export function useWords() {
  const { t, bytes, number, locale } = useText();
  const speed = (perSecond: number) => t("transfers.speedValue", { size: bytes(perSecond) });
  const left = ({ progress, status }: Task, withSpeed: boolean): string | null => {
    const { remaining } = progress;
    if (!remaining) return null;
    const { unit, count } = timeLeft(remaining);
    return withSpeed && status.bytesPerSecond > 0
      ? t(`transfers.speedAndLeft.${unit}`, { count, speed: speed(status.bytesPerSecond) })
      : t(`transfers.left.${unit}`, { count });
  };
  return {
    speed,
    /** `items` is for an operation that does not know what was chosen, such as emptying a bin. */
    name({ kind, sample, chosenItems }: OperationSummary, items: number): string {
      const verb = verbOf(kind) ?? "copy";
      return sample && chosenItems <= 1
        ? t(`transfers.${verb}Name`, { name: sample })
        : t(`transfers.${verb}Count`, { count: chosenItems || items });
    },
    percent: (value: number) => t("transfers.percentValue", { value }),
    /** `115 GB, 186 GB in total`; English leaves out a unit that is the same twice. */
    sizes({ doneBytes, totalBytes }: OperationStatus): string {
      const [done, total] = [bytes(doneBytes), bytes(totalBytes)];
      const short = locale === "en" && unitOf(done) === unitOf(total);
      return t("transfers.doneOf", { done: short ? (done.split(/\s/)[0] ?? done) : done, total });
    },
    items: ({ doneItems, totalItems }: OperationStatus) =>
      t("transfers.doneOf", { done: number(doneItems), total: number(totalItems) }),
    left,
    /** What stands where the remaining time will be. */
    note(task: Task, withSpeed = false): string {
      const { state, bytesPerSecond } = task.status;
      if (state === "queued") return t("transfers.waiting");
      if (state === "preparing") return t("transfers.preparing");
      if (state === "paused") return t("transfers.paused");
      return (
        left(task, withSpeed) ?? (withSpeed && bytesPerSecond > 0 ? speed(bytesPerSecond) : "")
      );
    },
  };
}
