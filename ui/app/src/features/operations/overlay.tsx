import { Asked } from "./ask";
import { ConflictDialog } from "./conflict/conflict-dialog";
import { FolderMenu } from "./folder-menu";
import { NameField } from "./naming/name-field";

export const Overlay = () => (
  <>
    <FolderMenu />
    <NameField />
    <ConflictDialog />
    <Asked />
  </>
);
