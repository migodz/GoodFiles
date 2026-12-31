import {
  Button,
  Checkbox,
  Chip,
  IconButton,
  Menu,
  MenuButton,
  type MenuEntry,
  Opener,
  Popover,
  Segmented,
  Select,
  Slider,
  SplitButton,
  Switch,
  TagDot,
  TextField,
} from "@goodfiles/kit";
import {
  AppWindow,
  Copy,
  File,
  FileText,
  Folder,
  FolderOpen,
  FolderPlus,
  FunnelSimple,
  List,
  MagnifyingGlass,
  PencilSimple,
  Plus,
  Scissors,
  SortAscending,
  Sparkle,
  Tag,
  Trash,
} from "@phosphor-icons/react";
import { useState } from "react";
import { startParams } from "../params";
import { Line, Section, useSample } from ".";
import css from "./sheet.module.css";

const texts = {
  "zh-CN": {
    menus: "菜单",
    create: "新建",
    folder: "文件夹",
    text: "文本文档",
    template: "从模板新建",
    letter: "信函",
    report: "工作报告",
    clipboard: "从剪贴板新建",
    sort: "排序方式",
    sortBy: "排序依据",
    name: "名称",
    modified: "修改日期",
    type: "类型",
    size: "大小",
    order: "顺序",
    up: "升序",
    down: "降序",
    show: "显示",
    kinds: ["文档", "图片", "音频和视频"],
    more: "更多",
    save: "保存",
    saveMore: "更多保存方式",
    saveCopy: "保存副本",
    last: "上次操作",
    file: "文件",
    fileHint: "在此处单击右键",
    presses: "按下次数",
    reads: "读取次数",
    open: "打开",
    openWith: "打开方式",
    apps: ["照片", "画图", "记事本"],
    cut: "剪切",
    copy: "复制",
    rename: "重命名",
    tags: "标签",
    tagNames: ["重要", "已完成", "紧急"],
    ai: "AI 操作",
    otherApps: "其他应用",
    loading: "正在读取",
    remove: "删除",
    lists: "下拉列表",
    language: "语言",
    languages: ["跟随系统", "简体中文", "English"],
    small: "小尺寸",
    disabled: "不可用",
    panels: "弹出面板",
    filter: "筛选",
    days: ["今天", "过去 7 天", "过去 30 天"],
    clear: "清除",
    done: "完成",
    tips: "工具提示",
    path: "D:\\设计资料\\2026 年度画册\\印刷文件\\最终确认版本",
    reason: "此位置为只读，无法新建文件夹",
    more2: "其他控件",
    compact: "面板按钮",
    reset: "恢复原图",
    clearAll: "清空回收站…",
    clearRecent: "清除记录…",
    startup: "登录时启动",
    startupHint: "由系统管理员关闭，无法更改",
    warmth: "色温",
    view: "查看方式",
    list: "列表",
    split: "双窗格",
    splitReason: "窗口宽度不足",
    form: "表单",
    search: "搜索设置",
    fixed: "固定名称",
    submitted: "提交次数",
    newTag: "新建标签",
    back: "返回",
    conditions: "条件",
    add: "添加",
  },
  en: {
    menus: "Menus",
    create: "New",
    folder: "Folder",
    text: "Text document",
    template: "New from template",
    letter: "Letter",
    report: "Report",
    clipboard: "New from clipboard",
    sort: "Sort by",
    sortBy: "Sort by",
    name: "Name",
    modified: "Date modified",
    type: "Type",
    size: "Size",
    order: "Order",
    up: "Ascending",
    down: "Descending",
    show: "Show",
    kinds: ["Documents", "Images", "Audio and video"],
    more: "More",
    save: "Save",
    saveMore: "More ways to save",
    saveCopy: "Save a copy",
    last: "Last action",
    file: "File",
    fileHint: "Right-click here",
    presses: "Presses",
    reads: "Times read",
    open: "Open",
    openWith: "Open with",
    apps: ["Photos", "Paint", "Notepad"],
    cut: "Cut",
    copy: "Copy",
    rename: "Rename",
    tags: "Tags",
    tagNames: ["Important", "Done", "Urgent"],
    ai: "AI actions",
    otherApps: "Other apps",
    loading: "Loading",
    remove: "Delete",
    lists: "Drop-down lists",
    language: "Language",
    languages: ["Same as Windows", "简体中文", "English"],
    small: "Small",
    disabled: "Unavailable",
    panels: "Panels",
    filter: "Filter",
    days: ["Today", "Last 7 days", "Last 30 days"],
    clear: "Clear",
    done: "Done",
    tips: "Tooltips",
    path: "D:\\Design\\Yearbook 2026\\Print files\\Final approved version",
    reason: "This location is read-only",
    more2: "Other controls",
    compact: "In a panel",
    reset: "Restore the original",
    clearAll: "Empty Recycle Bin…",
    clearRecent: "Clear history…",
    startup: "Open at sign-in",
    startupHint: "Turned off by your administrator",
    warmth: "Temperature",
    view: "View",
    list: "List",
    split: "Split view",
    splitReason: "The window is too narrow",
    form: "Form",
    search: "Search settings",
    fixed: "Fixed name",
    submitted: "Submitted",
    newTag: "New tag",
    back: "Back",
    conditions: "Conditions",
    add: "Add",
  },
};

const tagColors = ["amber", "green", "rose"] as const;

function useMenus() {
  const t = useSample(texts);
  const [last, setLast] = useState("");
  const [sort, setSort] = useState("modified");
  const [order, setOrder] = useState("down");
  const [kinds, setKinds] = useState<readonly number[]>([1]);
  const [tags, setTags] = useState<readonly number[]>([0]);
  const [asked, setAsked] = useState(false);
  const [reads, setReads] = useState(0);
  const toggle = (list: readonly number[], at: number) =>
    list.includes(at) ? list.filter((each) => each !== at) : [...list, at];
  const did = (label: string) => ({ label, onSelect: () => setLast(label) });

  const create: MenuEntry[] = [
    { id: "folder", icon: FolderPlus, shortcut: "Ctrl+Shift+N", ...did(t.folder) },
    "divider",
    { id: "text", icon: FileText, ...did(t.text) },
    {
      id: "template",
      label: t.template,
      icon: File,
      items: [
        { id: "letter", ...did(t.letter) },
        { id: "report", ...did(t.report) },
      ],
    },
    {
      id: "clipboard",
      icon: Copy,
      shortcut: "Ctrl+Shift+V",
      disabled: true,
      reason: t.reason,
      ...did(t.clipboard),
    },
  ];
  const one = (id: string, label: string, value: string, set: (id: string) => void) => ({
    id,
    label,
    checked: id === value,
    onSelect: () => set(id),
  });
  const sorting: MenuEntry[] = [
    { heading: t.sortBy },
    one("name", t.name, sort, setSort),
    one("modified", t.modified, sort, setSort),
    one("type", t.type, sort, setSort),
    one("size", t.size, sort, setSort),
    "divider",
    { heading: t.order },
    one("up", t.up, order, setOrder),
    one("down", t.down, order, setOrder),
  ];
  const showing: MenuEntry[] = [
    { heading: t.show },
    ...t.kinds.map((label, at) => ({
      id: label,
      label,
      several: "box" as const,
      note: String(4 - at),
      checked: kinds.includes(at),
      onSelect: () => setKinds(toggle(kinds, at)),
    })),
  ];
  const context: MenuEntry[] = [
    { id: "open", icon: FolderOpen, shortcut: "Enter", ...did(t.open) },
    {
      id: "with",
      label: t.openWith,
      icon: AppWindow,
      items: t.apps.map((label) => ({ id: label, ...did(label) })),
    },
    "divider",
    { id: "cut", icon: Scissors, shortcut: "Ctrl+X", ...did(t.cut) },
    { id: "copy", icon: Copy, shortcut: "Ctrl+C", ...did(t.copy) },
    { id: "rename", icon: PencilSimple, shortcut: "F2", ...did(t.rename) },
    "divider",
    {
      id: "tags",
      label: t.tags,
      icon: Tag,
      items: t.tagNames.map((label, at) => ({
        id: label,
        label,
        icon: <TagDot color={tagColors[at] ?? "gray"} />,
        digit: at + 1,
        several: "tick" as const,
        checked: at === 2 ? ("mixed" as const) : tags.includes(at),
        onSelect: () => setTags(toggle(tags, at)),
      })),
    },
    { id: "ai", icon: Sparkle, shortcut: "Ctrl+J", ...did(t.ai) },
    {
      id: "others",
      label: t.otherApps,
      icon: List,
      onOpen: () => {
        setReads((count) => count + 1);
        setTimeout(setAsked, 400, true);
      },
      items: asked
        ? t.apps.map((label) => ({ id: label, ...did(label) }))
        : [{ id: "loading", label: t.loading, disabled: true }],
    },
    "divider",
    { id: "remove", icon: Trash, shortcut: "Delete", danger: true, ...did(t.remove) },
  ];
  return { create, sorting, showing, context, last, reads, did };
}

export default function Menus() {
  return startParams.state === "open" ? <Opened /> : <Closed />;
}

const points = [40, 336, 632, 928].map((x) => ({ x, y: 40 }));

/** Several at the same time, to look at. In the product there is only one. */
function Opened() {
  const t = useSample(texts);
  const { create, sorting, showing, context } = useMenus();
  const each = [create, sorting, showing, context];
  return each.map((entries, at) => (
    <Menu
      key={entries.length}
      label={`${t.menus} ${at + 1}`}
      entries={entries}
      anchor={points[at] ?? { x: 0, y: 0 }}
      start={at % 2 ? "chosen" : "first"}
      onClose={() => {}}
    />
  ));
}

function Closed() {
  return (
    <>
      <Buttons />
      <Panels />
      <Others />
    </>
  );
}

function Buttons() {
  const t = useSample(texts);
  const { create, sorting, showing, context, last, reads, did } = useMenus();
  const [presses, setPresses] = useState(0);
  const [point, setPoint] = useState<{ x: number; y: number }>();
  return (
    <Section title={t.menus}>
      <Line name={t.create}>
        <MenuButton label={t.create} entries={create}>
          {(trigger) => (
            <Button variant="primary" icon={Plus} {...trigger}>
              {t.create}
            </Button>
          )}
        </MenuButton>
        <MenuButton label={t.sort} entries={sorting}>
          {(trigger) => <IconButton icon={SortAscending} label={t.sort} {...trigger} />}
        </MenuButton>
        <MenuButton label={t.show} entries={showing}>
          {(trigger) => <Button {...trigger}>{t.show}</Button>}
        </MenuButton>
        <MenuButton label={t.disabled} entries={create}>
          {(trigger) => (
            <Button disabled reason={t.reason} {...trigger}>
              {t.disabled}
            </Button>
          )}
        </MenuButton>
      </Line>
      <Line name={t.saveMore}>
        <SplitButton
          size="large"
          menuLabel={t.saveMore}
          entries={[{ id: "copy", ...did(t.saveCopy) }]}
          onClick={() => did(t.save).onSelect()}
        >
          {t.save}
        </SplitButton>
        <SplitButton
          variant="primary"
          size="large"
          menuLabel={t.more}
          entries={[{ id: "copy", ...did(t.saveCopy) }]}
        >
          {t.save}
        </SplitButton>
        <SplitButton
          variant="primary"
          menuLabel={t.more}
          entries={[{ id: "copy", ...did(t.saveCopy) }]}
        >
          {t.save}
        </SplitButton>
        <SplitButton menuLabel={t.more} entries={[]} disabled reason={t.reason}>
          {t.save}
        </SplitButton>
      </Line>
      <Line name={t.file}>
        <div onPointerDown={() => setPresses(presses + 1)}>
          <Button
            icon={Folder}
            onContextMenu={(event) => {
              event.preventDefault();
              setPoint({ x: event.clientX, y: event.clientY });
            }}
          >
            {t.fileHint}
          </Button>
          {point && (
            <Menu
              label={t.file}
              entries={context}
              anchor={point}
              onClose={() => setPoint(undefined)}
            />
          )}
        </div>
        <span>{t.presses}</span>
        <output aria-label={t.presses}>{presses}</output>
        <span>{t.reads}</span>
        <output aria-label={t.reads}>{reads}</output>
      </Line>
      <Line name={t.last}>
        <output aria-label={t.last}>{last}</output>
      </Line>
    </Section>
  );
}

function Panels() {
  const t = useSample(texts);
  const [language, setLanguage] = useState("0");
  const [days, setDays] = useState(1);
  const { last, did } = useMenus();
  const languages = t.languages.map((label, at) => ({ value: String(at), label }));
  return (
    <Section title={t.panels}>
      <Line name={t.lists}>
        <Select label={t.language} options={languages} value={language} onChange={setLanguage} />
        <Select
          label={t.small}
          size="small"
          width={132}
          options={languages}
          value={language}
          onChange={setLanguage}
        />
      </Line>
      <Line>
        <Select
          label={t.disabled}
          disabled
          reason={t.reason}
          options={languages}
          value={language}
          onChange={setLanguage}
        />
      </Line>
      <Line name={t.panels}>
        <Opener
          kind="dialog"
          content={({ anchor, byKey, onClose }) => (
            <Popover label={t.filter} anchor={anchor} byKey={byKey} width={300} onClose={onClose}>
              {(close) => (
                <div className={css.panel}>
                  <Line>
                    {t.days.map((label, at) => (
                      <Chip
                        key={label}
                        kind="single"
                        selected={at === days}
                        onClick={() => setDays(at)}
                      >
                        {label}
                      </Chip>
                    ))}
                  </Line>
                  <Checkbox checked onChange={() => {}}>
                    {t.folder}
                  </Checkbox>
                  <Select
                    label={t.type}
                    options={languages}
                    value={language}
                    onChange={setLanguage}
                  />
                  <Line>
                    <Button variant="ghost">{t.clear}</Button>
                    <Button variant="primary" onClick={close}>
                      {t.done}
                    </Button>
                  </Line>
                </div>
              )}
            </Popover>
          )}
        >
          {(trigger) => <IconButton icon={FunnelSimple} label={t.filter} marked {...trigger} />}
        </Opener>
        <MenuButton
          label={t.tags}
          entries={[
            { id: "tag", icon: Tag, ...did(t.tagNames[0] ?? "") },
            {
              id: "new",
              icon: Plus,
              label: t.newTag,
              panel: ({ onBack, onClose }) => (
                <NewTag
                  onBack={onBack}
                  onDone={(name) => {
                    did(name).onSelect();
                    onClose();
                  }}
                />
              ),
            },
          ]}
        >
          {(trigger) => <Button {...trigger}>{t.tags}</Button>}
        </MenuButton>
        <Opener
          kind="dialog"
          content={({ anchor, byKey, onClose }) => (
            <Popover
              label={t.conditions}
              anchor={anchor}
              byKey={byKey}
              width={240}
              onClose={onClose}
            >
              {() => <Conditions />}
            </Popover>
          )}
        >
          {(trigger) => <Button {...trigger}>{t.conditions}</Button>}
        </Opener>
        <output aria-label={t.tags}>{last}</output>
      </Line>
      <Line name={t.tips}>
        <IconButton icon={FolderPlus} label={t.folder} shortcut="Ctrl+Shift+N" />
        <IconButton icon={Copy} label={t.copy} shortcut="Ctrl+C" />
        <IconButton icon={Plus} label={t.template} disabled reason={t.reason} />
        <IconButton icon={File} label={t.path} />
      </Line>
    </Section>
  );
}

/** Controls in the place of a second menu. */
function NewTag({ onBack, onDone }: { onBack: () => void; onDone: (name: string) => void }) {
  const t = useSample(texts);
  const [name, setName] = useState("");
  return (
    <div className={css.panel}>
      <TextField
        label={t.name}
        value={name}
        onChange={setName}
        onSubmit={() => onDone(name)}
        onKeyDown={(event) => event.key === "Escape" && onBack()}
      />
      <Line>
        <Button onClick={onBack}>{t.back}</Button>
        <Button variant="primary" onClick={() => onDone(name)}>
          {t.create}
        </Button>
      </Line>
    </div>
  );
}

/** Grows while it is open. */
function Conditions() {
  const t = useSample(texts);
  const [count, setCount] = useState(1);
  return (
    <div className={css.panel}>
      <Button onClick={() => setCount(count + 1)}>{t.add}</Button>
      {Array.from({ length: count }, (_, at) => (
        // biome-ignore lint/suspicious/noArrayIndexKey: they are all the same
        <Line key={at} name={t.type}>
          {t.kinds[at % t.kinds.length]}
        </Line>
      ))}
    </div>
  );
}

function Others() {
  const t = useSample(texts);
  const [on, setOn] = useState(true);
  const [warmth, setWarmth] = useState(10);
  const [search, setSearch] = useState("");
  const [submitted, setSubmitted] = useState(0);
  return (
    <Section title={t.more2}>
      <Line name={t.compact}>
        <Button size="compact">{t.reset}</Button>
        <Chip kind="single" selected={false} disabled reason={t.reason}>
          {t.disabled}
        </Chip>
        <Button destructive>{t.clearAll}</Button>
        <Button variant="ghost" destructive>
          {t.clearRecent}
        </Button>
      </Line>
      <Line name={t.startup}>
        <Switch
          label={t.startup}
          checked={false}
          onChange={() => {}}
          describedBy="sheet-startup"
          disabled
        />
        <span id="sheet-startup">{t.startupHint}</span>
      </Line>
      <Line name={t.loading}>
        <Switch label={t.loading} checked={on} onChange={setOn} busy />
        <Switch label={t.disabled} checked={false} onChange={setOn} disabled reason={t.reason} />
        <Slider
          label={t.disabled}
          min={0}
          max={4}
          value={1}
          onChange={() => {}}
          disabled
          reason={t.reason}
        />
      </Line>
      <Line name={t.warmth}>
        <Slider
          label={t.warmth}
          size="small"
          min={-100}
          max={100}
          value={warmth}
          onChange={setWarmth}
          track={["#7FA6DB", "#D9D6D1", "#E2A95C"]}
        />
      </Line>
      <Line name={t.view}>
        <Segmented
          label={t.view}
          value="list"
          onChange={() => {}}
          options={[
            { value: "list", label: t.list },
            { value: "split", label: t.split, disabled: true, reason: t.splitReason },
          ]}
        />
      </Line>
      <TextField
        size="compact"
        label={t.search}
        hideLabel
        icon={MagnifyingGlass}
        placeholder={t.search}
        clearLabel={t.clear}
        value={search}
        onChange={setSearch}
      />
      <form
        aria-label={t.form}
        onSubmit={(event) => {
          event.preventDefault();
          setSubmitted(submitted + 1);
        }}
      >
        <TextField label={t.fixed} value={t.fixed} onChange={() => {}} disabled />
      </form>
      <Line name={t.submitted}>
        <output aria-label={t.submitted}>{submitted}</output>
      </Line>
    </Section>
  );
}
