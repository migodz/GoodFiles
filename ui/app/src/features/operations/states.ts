import type { ScreenState } from "../../core/feature";

const path = "D:\\工作\\秋季画册项目";

export default [
  {
    name: "context-menu",
    query: { page: "folder", path, state: "context-menu" },
    shows: { role: "menu", message: "operations.otherApps" },
  },
  {
    name: "context-menu-folder",
    query: { page: "folder", path, state: "folder-menu" },
    shows: { role: "menu", message: "folder.command.selectAll" },
  },
  {
    name: "naming",
    query: { page: "folder", path, state: "naming" },
    shows: { role: "textbox" },
  },
  {
    name: "naming-problem",
    query: { page: "folder", path, state: "naming-problem" },
    shows: { role: "textbox", message: "operations.name.taken" },
  },
  {
    name: "conflict",
    query: { page: "transfers", state: "conflict" },
    shows: { role: "dialog", message: "operations.conflict.title" },
  },
  {
    name: "conflict-folder",
    query: { page: "transfers", state: "conflict-folder" },
    shows: { role: "dialog", message: "operations.conflict.folderTitle" },
  },
  {
    name: "conflict-for-good",
    query: { page: "transfers", state: "conflict-for-good" },
    shows: { role: "dialog", message: "operations.conflict.replaceForGood" },
  },
  {
    name: "delete-confirm",
    query: { page: "folder", path: "\\\\nas\\studio\\画册备份", state: "delete" },
    shows: { role: "dialog", message: "operations.command.deletePermanently" },
  },
  {
    name: "delete-confirm-many",
    query: { page: "folder", path, state: "delete-many" },
    shows: { role: "dialog", message: "operations.command.deletePermanently" },
  },
  {
    name: "recycle-confirm",
    query: { page: "folder", path, state: "confirm-recycle" },
    shows: { role: "dialog", message: "operations.dontAskAgain" },
  },
  {
    name: "compress",
    query: { page: "folder", path, state: "compress" },
    shows: { role: "dialog", message: "operations.archive.level" },
  },
  {
    name: "extract",
    query: { page: "folder", path, state: "extract" },
    shows: { role: "dialog", message: "operations.archive.openWhenDone" },
  },
  {
    name: "password",
    query: { page: "folder", path, state: "password" },
    shows: { role: "dialog", message: "operations.archive.passwordHint" },
  },
  {
    name: "elevate",
    query: { page: "folder", path, state: "denied" },
    shows: { role: "dialog", message: "operations.elevate" },
  },
] satisfies ScreenState[];
