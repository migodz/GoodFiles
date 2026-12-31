import { Button, Dialog, RadioGroup, TextField } from "@goodfiles/kit";
import { Copy, Trash } from "@phosphor-icons/react";
import { useEffect, useState } from "react";
import { HostError } from "../bridge";
import { confirm, Questions } from "../confirm";
import { closeNotice, notify, showError } from "../notice";
import { Notices } from "../notices";
import { startParams } from "../params";
import { Line, Section, useSample } from ".";
import css from "./sheet.module.css";

const texts = {
  "zh-CN": {
    dialogs: "对话框",
    ask: "同步差异",
    askTitle: "同步 3 个项目？",
    askText: "较新的项目将复制到另一侧，不会删除文件。",
    sync: "同步",
    remove: "永久删除",
    removeTitle: "永久删除“印刷预算.xlsx”？",
    removeText: "删除后无法从回收站恢复。",
    form: "新建标签",
    formTitle: "新建标签",
    formText: "标签可用于任意文件夹中的文件。",
    name: "名称",
    color: "用途",
    colors: ["工作", "个人"],
    create: "新建",
    cancel: "取消",
    note: "已有 12 个标签",
    help: "说明",
    clear: "删除标签",
    clearText: "请输入标签名称以确认删除。",
    long: "长内容",
    paragraph: "同名文件将按所选方式处理。处理结果显示在传输页中，可以随时查看。",
    nested: "删除此标签…",
    last: "上次操作",
    submitted: "已提交",
    notices: "通知",
    success: "成功",
    moved: "已将“封面.psd”移到“版式设计”",
    movedMany: "已将多个项目移到“版式设计”",
    undone: "已撤销",
    undo: "撤销",
    info: "一般",
    copied: "路径已复制",
    error: "错误",
    inUse: "“印刷预算.xlsx”正在使用，无法移动",
    retry: "重试",
    reason: "错误与原因",
    longText:
      "“2026 年度画册最终确认版本（含封面与附录）.indd”正在由其他应用使用，关闭该应用后才能移动到其他文件夹",
    progress: "进度",
    copying: "正在复制 1,204 个文件",
    advance: "继续",
    finish: "完成",
    copiedAll: "已复制 1,204 个文件",
    opened: "已打开传输页",
    closeAll: "全部关闭",
    several: "连续询问",
    stop: "取消传输",
    stopTitle: "取消传输？",
    stopText: "已复制的文件会保留。",
    keep: "继续传输",
    unlock: "输入密码",
    unlockText: "此压缩文件已加密。",
    password: "密码",
    must: "必须回答",
    mustText: "按 Esc 不会关闭此对话框。",
    over: "再打开一个",
    both: "同时关闭",
    fails: "操作失败",
    asks: "操作需要确认",
  },
  en: {
    dialogs: "Dialogs",
    ask: "Sync the differences",
    askTitle: "Sync 3 items?",
    askText: "Newer items are copied to the other side. No files are deleted.",
    sync: "Sync",
    remove: "Delete permanently",
    removeTitle: "Permanently delete “Print budget.xlsx”?",
    removeText: "It can’t be restored from the Recycle Bin.",
    form: "New tag",
    formTitle: "New tag",
    formText: "Tags can be used for files in any folder.",
    name: "Name",
    color: "Used for",
    colors: ["Work", "Personal"],
    create: "Create",
    cancel: "Cancel",
    note: "You have 12 tags",
    help: "About",
    clear: "Delete tag",
    clearText: "Type the name of the tag to confirm.",
    long: "Long content",
    paragraph: "Files with the same name are handled as chosen. The result is shown in Transfers.",
    nested: "Delete this tag…",
    last: "Last action",
    submitted: "Submitted",
    notices: "Notifications",
    success: "Success",
    moved: "Moved “Cover.psd” to “Layout”",
    movedMany: "Moved several items to “Layout”",
    undone: "Undone",
    undo: "Undo",
    info: "Info",
    copied: "Path copied",
    error: "Error",
    inUse: "“Print budget.xlsx” is in use and can’t be moved",
    retry: "Try again",
    reason: "Error with a reason",
    longText:
      "“Yearbook 2026, final approved version with cover and appendix.indd” is in use by another app. Close that app to move the file to another folder",
    progress: "Progress",
    copying: "Copying 1,204 files",
    advance: "Continue",
    finish: "Finish",
    copiedAll: "Copied 1,204 files",
    opened: "Transfers opened",
    closeAll: "Close all",
    several: "Several questions",
    stop: "Cancel the transfer",
    stopTitle: "Cancel the transfer?",
    stopText: "Files that are already copied stay.",
    keep: "Continue the transfer",
    unlock: "Enter password",
    unlockText: "This archive is encrypted.",
    password: "Password",
    must: "Needs an answer",
    mustText: "Esc doesn’t close this dialog.",
    over: "Open another one",
    both: "Close both",
    fails: "Action that fails",
    asks: "Action that asks",
  },
};

type Texts = (typeof texts)["en"];

/** What the product takes from its messages is not in them, and shown as it is. */
const show = {
  success: (t: Texts, done: (text: string) => void) =>
    notify({
      kind: "success",
      text: t.moved,
      adds: { to: "layout", many: t.movedMany },
      action: { text: t.undo, shortcut: "Ctrl+Z", run: () => done(t.undone) },
    }),
  info: (t: Texts) => notify({ kind: "info", icon: Copy, text: t.copied }),
  error: (t: Texts, done: (text: string) => void) =>
    notify({
      id: "in-use",
      kind: "error",
      text: t.inUse,
      action: { text: t.retry, run: () => done(t.retry) },
    }),
  fails: (t: Texts) =>
    notify({
      id: "in-use",
      kind: "error",
      text: t.inUse,
      action: {
        text: t.retry,
        run: () => Promise.reject(new HostError({ code: "offline" })),
      },
    }),
  asks: (t: Texts) =>
    notify({
      id: "in-use",
      kind: "error",
      text: t.inUse,
      action: { text: t.remove, run: () => void askToRemove(t) },
    }),
  progress: (t: Texts, progress: number, done: (text: string) => void) =>
    notify({
      id: "copy",
      kind: "progress",
      text: t.copying,
      progress,
      onOpen: () => done(t.opened),
    }),
};

type Shown = "form" | "clear" | "help" | "long" | "unlock" | "must";

export default function Dialogs() {
  const t = useSample(texts);
  const [last, setLast] = useState("");
  const [open, setOpen] = useState<Shown | null>(null);
  useEffect(() => {
    if (startParams.state === "notices") {
      show.progress(t, 0.46, setLast);
      show.error(t, setLast);
      show.success(t, setLast);
    }
    if (startParams.state === "form" || startParams.state === "long") setOpen(startParams.state);
    if (startParams.state === "danger") void askToRemove(t);
  }, [t]);
  return (
    <>
      <Section title={t.dialogs}>
        <Line>
          <Button
            onClick={async () => {
              const yes = await confirm({
                title: t.askTitle,
                description: t.askText,
                confirm: t.sync,
              });
              setLast(yes ? t.sync : t.cancel);
            }}
          >
            {t.ask}
          </Button>
          <Button
            destructive
            onClick={async () => setLast((await askToRemove(t)) ? t.remove : t.cancel)}
          >
            {t.remove}
          </Button>
          <Button
            onClick={async () => {
              const yes = await askToStop(t);
              setLast(yes ? t.stop : t.keep);
            }}
          >
            {t.stop}
          </Button>
          <Button
            onClick={async () => {
              // Both wait for an answer from the start, and the third comes after them.
              const two = await Promise.all([askToRemove(t), askToRemove(t)]);
              const answers = [...two, await askToStop(t)];
              setLast(answers.map((yes) => (yes ? "✓" : "✗")).join(" "));
            }}
          >
            {t.several}
          </Button>
        </Line>
        <Line>
          <Button onClick={() => setOpen("form")}>{t.form}</Button>
          <Button destructive onClick={() => setOpen("clear")}>
            {t.clear}
          </Button>
          <Button onClick={() => setOpen("help")}>{t.help}</Button>
          <Button onClick={() => setOpen("long")}>{t.long}</Button>
          <Button onClick={() => setOpen("unlock")}>{t.unlock}</Button>
          <Button onClick={() => setOpen("must")}>{t.must}</Button>
        </Line>
        <Line name={t.last}>
          <output aria-label={t.last}>{last}</output>
        </Line>
      </Section>
      <NoticeButtons done={setLast} />
      <Form
        open={open === "form"}
        onClose={() => setOpen(null)}
        onSubmit={() => {
          setLast(t.submitted);
          setOpen(null);
        }}
      />
      <Clear
        open={open === "clear"}
        onClose={() => setOpen(null)}
        onSubmit={() => {
          setLast(t.clear);
          setOpen(null);
        }}
      />
      <Unlock
        open={open === "unlock"}
        onClose={() => setOpen(null)}
        onSubmit={() => {
          setLast(t.submitted);
          setOpen(null);
        }}
      />
      {open === "must" && <Must onGone={() => setOpen(null)} />}
      <Dialog
        open={open === "help" || open === "long"}
        title={open === "long" ? t.long : t.help}
        description={t.askText}
        width={560}
        dismissable
        onClose={() => setOpen(null)}
        footer={
          <Button size="large" onClick={() => setOpen(null)}>
            {t.cancel}
          </Button>
        }
      >
        {open === "long" &&
          Array.from({ length: 40 }, (_, at) => (
            // biome-ignore lint/suspicious/noArrayIndexKey: they are all the same
            <p key={at}>{t.paragraph}</p>
          ))}
      </Dialog>
      <Questions />
      <Notices />
    </>
  );
}

const askToRemove = (t: Texts) =>
  confirm({
    title: t.removeTitle,
    description: t.removeText,
    confirm: t.remove,
    icon: Trash,
    danger: true,
  });

const askToStop = (t: Texts) =>
  confirm({ title: t.stopTitle, description: t.stopText, confirm: t.stop, cancel: t.keep });

interface FormProps {
  open: boolean;
  onClose: () => void;
  onSubmit: () => void;
}

/** What cannot be undone, with a field in the same dialog. */
function Clear(props: FormProps) {
  const t = useSample(texts);
  const [name, setName] = useState("");
  const [color, setColor] = useState("0");
  return (
    <Dialog
      {...props}
      title={t.clear}
      description={t.clearText}
      width={500}
      footer={
        <>
          <Button size="large" onClick={props.onClose}>
            {t.cancel}
          </Button>
          <Button type="submit" size="large" variant="danger">
            {t.remove}
          </Button>
        </>
      }
    >
      <div className={css.form}>
        <TextField label={t.name} value={name} onChange={setName} />
        <RadioGroup
          label={t.color}
          value={color}
          onChange={setColor}
          options={t.colors.map((label, at) => ({ value: String(at), label }))}
        />
      </div>
    </Dialog>
  );
}

function Unlock(props: FormProps) {
  const t = useSample(texts);
  const [password, setPassword] = useState("");
  return (
    <Dialog
      {...props}
      title={t.unlock}
      description={t.unlockText}
      width={500}
      footer={
        <>
          <Button size="large" onClick={props.onClose}>
            {t.cancel}
          </Button>
          <Button type="submit" size="large" variant="primary" disabled={password === ""}>
            {t.unlock}
          </Button>
        </>
      }
    >
      <div className={css.form}>
        <TextField label={t.password} type="password" value={password} onChange={setPassword} />
      </div>
    </Dialog>
  );
}

/** One that Esc does not close, with another one over it. Both go at once. */
function Must({ onGone }: { onGone: () => void }) {
  const t = useSample(texts);
  const [over, setOver] = useState(false);
  return (
    <>
      <Dialog
        open
        title={t.must}
        description={t.mustText}
        width={500}
        onClose={() => {}}
        footer={
          <Button size="large" onClick={() => setOver(true)}>
            {t.over}
          </Button>
        }
      />
      <Dialog
        open={over}
        title={t.over}
        width={400}
        onClose={() => setOver(false)}
        footer={
          <Button size="large" onClick={onGone}>
            {t.both}
          </Button>
        }
      />
    </>
  );
}

function Form(props: FormProps) {
  const t = useSample(texts);
  const [name, setName] = useState("");
  const [color, setColor] = useState("0");
  return (
    <Dialog
      {...props}
      title={t.formTitle}
      description={t.formText}
      width={500}
      note={t.note}
      footer={
        <>
          <Button size="large" onClick={props.onClose}>
            {t.cancel}
          </Button>
          <Button type="submit" size="large" variant="primary">
            {t.create}
          </Button>
        </>
      }
    >
      <div className={css.form}>
        <TextField label={t.name} value={name} onChange={setName} />
        <RadioGroup
          label={t.color}
          value={color}
          onChange={setColor}
          options={t.colors.map((label, at) => ({ value: String(at), label }))}
        />
        <Line>
          <Button destructive onClick={() => void askToRemove(t)}>
            {t.nested}
          </Button>
          <Button onClick={() => show.error(t, () => {})}>{t.error}</Button>
        </Line>
      </div>
    </Dialog>
  );
}

function NoticeButtons({ done }: { done: (text: string) => void }) {
  const t = useSample(texts);
  const [progress, setProgress] = useState(0);
  const advance = (to: number) => {
    setProgress(to);
    show.progress(t, to, done);
  };
  return (
    <Section title={t.notices}>
      <Line>
        <Button onClick={() => show.success(t, done)}>{t.success}</Button>
        <Button onClick={() => show.info(t)}>{t.info}</Button>
        <Button onClick={() => show.error(t, done)}>{t.error}</Button>
        <Button onClick={() => showError(new Error("sample"), t.longText)}>{t.reason}</Button>
      </Line>
      <Line>
        <Button onClick={() => show.fails(t)}>{t.fails}</Button>
        <Button onClick={() => show.asks(t)}>{t.asks}</Button>
      </Line>
      <Line name={t.progress}>
        <Button onClick={() => advance(0)}>{t.progress}</Button>
        <Button onClick={() => advance(progress + 0.299)}>{t.advance}</Button>
        <Button onClick={() => notify({ id: "copy", kind: "success", text: t.copiedAll })}>
          {t.finish}
        </Button>
      </Line>
      <Line>
        <Button onClick={() => closeNotice()}>{t.closeAll}</Button>
      </Line>
    </Section>
  );
}
