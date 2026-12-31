import { later } from "../../core/later";
import { Asked } from "./ask";
import { useConflicts } from "./conflict/state";
import { FolderMenu } from "./folder-menu";
import { NameField } from "./naming/name-field";

const ConflictDialog = later(() =>
  import("./conflict/conflict-dialog").then((m) => m.ConflictDialog),
);

export function Overlay() {
  const hasConflicts = useConflicts(({ task }) => task !== null);
  return (
    <>
      <FolderMenu />
      <NameField />
      {hasConflicts && <ConflictDialog />}
      <Asked />
    </>
  );
}
