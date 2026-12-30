import type { ScreenState } from "../../core/feature";

const path = "D:\\工作\\秋季画册项目";
const state = (name: string, message: string): ScreenState => ({
  name: `properties${name && `-${name}`}`,
  query: { page: "folder", path, state: `properties${name && `-${name}`}` },
  shows: { role: "dialog", message },
});

export default [
  state("", "properties.sizeOnDisk"),
  state("folder", "properties.contains"),
  state("many", "properties.readOnly"),
  state("permissions", "properties.owner"),
  state("versions", "properties.tabVersions"),
  state("checksums", "properties.checksumCalculate"),
  state("discard", "properties.discardTitle"),
] satisfies ScreenState[];
