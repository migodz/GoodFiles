import { Asked } from "./ask";
import { ConflictDialog } from "./conflict/conflict-dialog";
import { FolderMenu } from "./folder-menu";

export const Overlay = () => (
  <>
    <FolderMenu />
    <ConflictDialog />
    <Asked />
  </>
);
