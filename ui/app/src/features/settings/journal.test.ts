import type { OperationKind, OperationStatus } from "@goodfiles/contracts";
import { Translator } from "@goodfiles/i18n";
import { beforeEach, expect, test } from "vitest";
import { connect, HostError, type Transport } from "../../core/bridge";
import { describe, undoEntry } from "./journal";
import zh from "./messages/zh-CN.json";
import { nameOf } from "./paths";

const { t } = new Translator("zh-CN", zh);
const say = (kind: OperationKind, items: number, sample: string | null, target?: string) => {
  const operation = {
    kind,
    sample,
    target: target ?? null,
    source: null,
    origin: { kind: "user" as const },
  };
  const { key, values } = describe({ operation, items }, nameOf);
  return t(key, values);
};

test("each kind of change is told as in the notice when it was done", () => {
  const photo = "湖面.jpg";
  const folder = "D:\\工作\\样片";
  expect(say("move", 1, photo, folder)).toBe("已将“湖面.jpg”移到“样片”");
  expect(say("move", 1200, photo, folder)).toBe("已将 1,200 个项目移到“样片”");
  expect(say("copy", 1, photo, folder)).toBe("已将“湖面.jpg”复制到“样片”");
  expect(say("copy", 2, photo, folder)).toBe("已将 2 个项目复制到“样片”");
  expect(say("arrange", 86, photo, folder)).toBe("已整理 86 个项目");
  expect(say("rename", 24, photo)).toBe("已重命名 24 个项目");
  expect(say("recycle", 1, photo)).toBe("已将“湖面.jpg”移到回收站");
  expect(say("recycle", 3, photo)).toBe("已将 3 个项目移到回收站");
  expect(say("deletePermanently", 3, photo)).toBe("已永久删除 3 个项目");
  expect(say("purge", 3, photo)).toBe("已永久删除 3 个项目");
  expect(say("create", 1, "版式", folder)).toBe("已新建“版式”");
  expect(say("compress", 8, photo, "D:\\工作\\素材.zip")).toBe("已压缩为“素材.zip”");
  expect(say("extract", 1, "素材.zip", folder)).toBe("已解压到“样片”");
  expect(say("restore", 3, photo)).toBe("已还原 3 个项目");
  expect(say("synchronise", 42, photo, folder)).toBe("已同步 42 个项目");
});

test("what the host does not tell is left out", () => {
  // The name is the one from before.
  expect(say("rename", 1, "旧.docx")).toBe("已重命名“旧.docx”");
  expect(say("setAttributes", 5, null)).toBe("已更改 5 个项目的属性");
  expect(say("move", 1, null, "D:\\")).toBe("已将 1 个项目移到“D:\\”");
  for (const kind of ["move", "copy", "create", "compress", "extract", "checksum"] as const) {
    expect(say(kind, 2, null)).toBe("已处理 2 个项目");
  }
});

let receive: Parameters<Transport["start"]>[0];
let asked: number;
const settled = () => new Promise((resolve) => setTimeout(resolve));
const tell = (task: number, state: OperationStatus["state"]) =>
  receive.message({ event: "ops.statusChanged", data: { task, state } });

beforeEach(() => {
  connect({
    start: (handlers) => {
      receive = handlers;
    },
    send: ({ id }) => {
      asked = id;
    },
  } as Transport);
});

test("an undo has ended when its own task has", async () => {
  let ended: OperationStatus | undefined;
  void undoEntry("1").then((status) => {
    ended = status;
  });
  receive.message({ id: asked, result: { task: 7 } });
  await settled();
  tell(6, "done");
  tell(7, "running");
  await settled();
  expect(ended).toBeUndefined();
  tell(7, "partial");
  await settled();
  expect(ended?.state).toBe("partial");
});

test("the end of an undo can come before its beginning is answered", async () => {
  const ended = undoEntry("1");
  tell(6, "failed");
  tell(7, "done");
  receive.message({ id: asked, result: { task: 7 } });
  expect((await ended).state).toBe("done");
});

test("an undo that is refused says why", async () => {
  const ended = undoEntry("1");
  receive.message({ id: asked, error: { code: "superseded" } });
  await expect(ended).rejects.toBeInstanceOf(HostError);
});
