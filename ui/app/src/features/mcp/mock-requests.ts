// Requests of other applications for the sample data. `state` in the address is
// `mcp-request-<name>` for one that waits, and `mcp-request-<name>-open` for its dialog.
import type {
  ChangeKind,
  ErrorCode,
  FileKind,
  McpAnswer,
  McpApproval,
  McpClient,
  McpClosing,
  ProposedChange,
} from "@goodfiles/contracts";
import { HostError } from "../../core/bridge";
import type { MockHandlers, MockHost } from "../../core/mock";
import { now, startParams } from "../../core/params";
import { openRequest } from "./requests";

const MINUTE = 60_000;

const desk: McpClient = {
  id: "desk",
  name: "Claude Desktop",
  kind: "other",
  program: "C:\\Program Files\\Claude\\Claude.exe",
  access: "readAndOrganise",
  folders: ["D:\\工作", "D:\\下载", "D:\\图片"],
  lastUsedMs: now().getTime(),
};
const editor: McpClient = {
  ...desk,
  id: "editor",
  name: "Visual Studio Code",
  kind: "codeEditor",
  program: "C:\\Program Files\\Microsoft VS Code\\Code.exe",
};
const stranger: McpClient = {
  ...desk,
  id: "stranger",
  name: "Catalogue and Correspondence Assistant for Small Publishing Houses and Studios",
  program:
    "C:\\Users\\Public\\Documents\\Catalogue and Correspondence Assistant\\Versions\\2026.12.4\\resources\\app\\bin\\Claude\\Claude.exe",
};

const plain = {
  size: null,
  takenMs: null,
  modifiedMs: null,
  label: null,
  reason: null,
  renumbered: null,
  problem: null,
};
const numbered = (changes: readonly Omit<ProposedChange, "id">[]): ProposedChange[] =>
  changes.map((change, at) => ({ ...change, id: at + 1 }));
const change = (path: string, kind: FileKind, what: ChangeKind, problem?: ErrorCode) => ({
  ...plain,
  path,
  kind,
  change: what,
  problem: problem ? { code: problem } : null,
});
const create = (path: string, problem?: ErrorCode) =>
  change(path, "folder", { kind: "createFolder" }, problem);
const move = (target: string, path: string, kind: FileKind, problem?: ErrorCode) =>
  change(path, kind, { kind: "move", target }, problem);
const rename = (path: string, newName: string, kind: FileKind = "image", problem?: ErrorCode) =>
  change(path, kind, { kind: "rename", newName }, problem);

const PRINT = "D:\\工作\\参考资料\\印刷资料";
const OFFERS = "D:\\工作\\秋季画册项目\\合同与报价";
const LONG =
  "D:\\工作\\归档\\2024\\Contracts and quotations of the autumn catalogue\\Correspondence with the printing house in Hangzhou";
const PHOTOS = "D:\\图片\\2026";

const asks = (client: McpClient, changes: readonly Omit<ProposedChange, "id">[]) => ({
  client,
  plan: { id: "", model: client.name, changes: numbered(changes), rules: [], kept: [] },
});

const samples: Record<string, Pick<McpApproval, "client" | "plan">> = {
  connect: { client: { ...desk, access: "readOnly", folders: [], lastUsedMs: null }, plan: null },
  move: asks(desk, [
    create(PRINT),
    move(PRINT, "D:\\下载\\印厂色彩规范 2026.pdf", "pdf"),
    move(PRINT, "D:\\下载\\画册样张_扫描件.pdf", "pdf"),
    move(PRINT, "D:\\下载\\SourceHanSerif.zip", "archive"),
    move(OFFERS, "D:\\下载\\字体授权书.pdf", "pdf"),
    move(OFFERS, "D:\\下载\\纸张报价单.xlsx", "spreadsheet"),
  ]),
  rename: asks(editor, [
    rename(`${PHOTOS}\\山谷 1.jpg`, "2026-10-18_湖湾_01.jpg"),
    rename(`${PHOTOS}\\山谷 2.jpg`, "2026-10-18_湖湾_02.jpg"),
    rename(`${PHOTOS}\\厦门集美海湾.jpg`, "2026-10-18_海湾_01.jpg"),
    rename("D:\\图片\\节气\\小满节画面.png", "2026-10-20_田野_01.png"),
    rename(`${PHOTOS}\\拍摄计划.docx`, "2026-10-18_拍摄计划.docx", "document"),
    rename(`${PHOTOS}\\原片`, "2026-10-18_原片", "folder"),
  ]),
  // The host makes every part of the path that is missing.
  nested: asks(desk, [
    create("D:\\工作\\归档\\2026"),
    create("D:\\工作\\归档\\2026\\合同"),
    move("D:\\工作\\归档\\2026\\合同", "D:\\下载\\字体授权书.pdf", "pdf"),
    move("D:\\工作\\归档\\2026\\合同", "D:\\下载\\纸张报价单.xlsx", "spreadsheet"),
  ]),
  create: asks(desk, [
    create("D:\\工作\\展览"),
    create("D:\\工作\\展览\\海报"),
    create("D:\\工作\\会议"),
  ]),
  problems: asks(desk, [
    move(OFFERS, "D:\\下载\\字体授权书.pdf", "pdf", "inUse"),
    move(OFFERS, "D:\\下载\\纸张报价单.xlsx", "spreadsheet"),
    create(PRINT, "accessDenied"),
    move(PRINT, "D:\\下载\\印厂色彩规范 2026.pdf", "pdf"),
    create("D:\\工作\\展览", "alreadyExists"),
    rename("D:\\下载\\会议纪要.docx", "2026-12-30_会议纪要.docx", "document", "alreadyExists"),
  ]),
  long: asks(stranger, [
    create(`${LONG}\\Paper samples, colour proofs and approved references`),
    move(
      `${LONG}\\Paper samples, colour proofs and approved references`,
      "D:\\下载\\Correspondence and samples of the third review round\\WQMXPaperSamples_ArtPaperAndTexturedPaper_ColorProofingReference_2026-10_v12.pdf",
      "pdf",
    ),
    move(LONG, "D:\\下载\\纸张报价单.xlsx", "spreadsheet"),
    rename(
      "D:\\下载\\WQMXPaperSamples_ArtPaperAndTexturedPaper_ColorProofingReference_2026-10_v12.pdf",
      "2026-10-22_Paper samples_Colour proofing reference_Approved by the client_01.pdf",
      "pdf",
    ),
  ]),
  many: asks(
    editor,
    // As many as the host takes at once.
    Array.from({ length: 500 }, (_, at) =>
      rename(
        `${PHOTOS}\\山谷 ${at + 1}.jpg`,
        `2026-10-18_湖湾_${`${at + 1}`.padStart(3, "0")}.jpg`,
      ),
    ),
  ),
  unknown: asks({ ...desk, program: null }, [move(OFFERS, "D:\\下载\\字体授权书.pdf", "pdf")]),
  stranger: {
    client: { ...stranger, access: "readAndOrganise", folders: [], lastUsedMs: null },
    plan: null,
  },
};

const approval = (name: string): McpApproval | null => {
  const sample = samples[name];
  // A little less, so that it is not the next minute while a picture is taken.
  return sample ? { ...sample, id: name, expiresMs: now().getTime() + 4 * MINUTE - 5000 } : null;
};

const [, wanted = "", open] = /^mcp-request-([\w+]+)(-open)?$/.exec(startParams.state ?? "") ?? [];
let waiting = wanted.split("+").flatMap((name) => approval(name) ?? []);
let opens = open !== undefined;

/** What a test does in place of an application: `detail` of the event `sample-request`. */
interface Doing {
  asks?: string;
  forMs?: number;
  ends?: string;
  reason?: McpClosing;
  opens?: string;
}
let host: MockHost | null = null;
addEventListener("sample-request", (event) => {
  const {
    asks: name,
    forMs,
    ends,
    reason = "answered",
    opens: id,
  } = (event as CustomEvent<Doing>).detail;
  const added = name ? approval(name) : null;
  if (added) {
    if (forMs !== undefined) added.expiresMs = Date.now() + forMs;
    waiting.push(added);
    host?.emit("mcp.approvalRequested", added);
  }
  if (ends) end(ends, reason);
  if (id) void openRequest(id);
});

function end(id: string, reason: McpClosing): void {
  waiting = waiting.filter((each) => each.id !== id);
  host?.emit("mcp.approvalClosed", { id, reason });
}

/** Set by tests: the error for the next answer, and what was answered. */
const FAILS = "answer-fails";
const ANSWERED = "answered";

export const requestHandlers = {
  "mcp.approvals": (_, to) => {
    host = to;
    if (opens) setTimeout(openRequest, 0, wanted.split("+")[0]);
    opens = false;
    return { approvals: [...waiting] };
  },
  "mcp.answer": async (answer: McpAnswer) => {
    await new Promise((done) => setTimeout(done, 40));
    const code = sessionStorage.getItem(FAILS) as ErrorCode | null;
    sessionStorage.removeItem(FAILS);
    if (code === "changed") end(answer.id, "withdrawn");
    if (code) throw new HostError({ code });
    if (!waiting.some(({ id }) => id === answer.id)) throw new HostError({ code: "notFound" });
    sessionStorage.setItem(ANSWERED, JSON.stringify(answer.decision));
    end(answer.id, "answered");
    return {};
  },
} satisfies MockHandlers;
