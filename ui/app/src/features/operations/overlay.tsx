import { later } from "../../core/later";
import { Asked, askNext } from "./ask";
import { useConflicts } from "./conflict/state";
import { FolderMenu } from "./folder-menu";
import { NameField } from "./naming/name-field";

const ConflictDialog = later(
  () => import("./conflict/conflict-dialog").then((m) => m.ConflictDialog),
  () => {
    useConflicts.setState({ open: false, task: null });
    askNext();
  },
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
