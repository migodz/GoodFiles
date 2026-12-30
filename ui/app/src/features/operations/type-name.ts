// What a file is called by its type, such as `PDF document`.
import type { FileKind } from "@goodfiles/contracts";
import { useText } from "../../core/environment";
import { extensionStart } from "./names";

/** Types with a name of their own, by extension. The message has the first of them. */
const NAMED = [
  "docx,docm",
  "doc",
  "xlsx,xlsm",
  "xls",
  "csv",
  "pptx,pptm",
  "ppt",
  "pdf",
  "txt",
  "rtf",
  "md,markdown",
  "epub",
  "jpg,jpeg,jpe,jfif",
  "png",
  "gif",
  "webp",
  "heic,heif",
  "bmp",
  "tif,tiff",
  "svg",
  "ico",
  "psd,psb",
  "ai",
  "mp3",
  "wav",
  "flac",
  "m4a",
  "wma",
  "mp4,m4v",
  "mov",
  "mkv",
  "avi",
  "wmv",
  "webm",
  "srt",
  "zip",
  "rar",
  "tar",
  "gz",
  "iso",
  "json",
  "xml",
  "yaml,yml",
  "html,htm",
  "css",
  "js,mjs,cjs",
  "ts,mts,cts",
  "py",
  "bat,cmd",
  "ps1",
  "ini",
  "log",
  "exe",
  "msi",
  "dll",
  "url",
  "ttf",
  "otf",
  "eml",
].map((group) => group.split(","));

const names = new Map(NAMED.flatMap((group) => group.map((each) => [each, group[0] ?? each])));
names.set("7z", "sevenZip").set("lnk", "shortcut");
/** Pictures as cameras store them. */
const RAW = new Set("3fr arw cr2 cr3 dng erf nef nrw orf pef raf rw2 srw".split(" "));

/** Without the dot, in small letters. */
export const extensionOf = (name: string): string =>
  name.slice(extensionStart(name, false) + 1).toLowerCase();

export function typeOf(name: string, kind: FileKind): { type: string; extension: string } {
  const extension = extensionOf(name);
  const upper = extension.toUpperCase();
  if (kind === "folder") return { type: "folder", extension: "" };
  if (!extension) return { type: "file", extension: "" };
  if (RAW.has(extension)) return { type: "raw", extension: upper };
  return { type: names.get(extension) ?? "generic", extension: upper };
}

export function useTypeName() {
  const { t, locale } = useText();
  const join = (parts: readonly string[]): string =>
    parts.reduce((first, next, i) =>
      i === parts.length - 1
        ? t("operations.listEnd", { first, last: next })
        : t("operations.listMiddle", { first, rest: next }),
    );
  const nameOf = (name: string, kind: FileKind): string => {
    const { type, extension } = typeOf(name, kind);
    return t(`operations.type.${type}`, { extension });
  };
  return {
    nameOf,
    /** Every type once, in the order of the items. English is shorter: `PDF, PSD and PNG`. */
    all(items: readonly { name: string; kind: FileKind }[]): string {
      const found = items.map(({ name, kind }) => {
        const { extension } = typeOf(name, kind);
        return locale === "en" && extension ? extension : nameOf(name, kind);
      });
      const all = [...new Set(found)];
      return all.length > 0 ? join(all) : "";
    },
  };
}
