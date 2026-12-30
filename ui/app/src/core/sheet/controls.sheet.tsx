import {
  Button,
  CapacityBar,
  Checkbox,
  Chip,
  IconButton,
  ProgressBar,
  RadioGroup,
  Segmented,
  Slider,
  Spinner,
  Switch,
  TagDot,
  TagLabel,
  TextField,
} from "@goodfiles/kit";
import {
  FunnelSimple,
  GridFour,
  List,
  MagnifyingGlass,
  Plus,
  SortAscending,
  Trash,
} from "@phosphor-icons/react";
import { useState } from "react";
import { Line, Section, useSample } from ".";

const texts = {
  "zh-CN": {
    buttons: "按钮",
    primary: "主要操作",
    secondary: "次要操作",
    danger: "危险操作",
    quiet: "文字按钮",
    icons: "图标按钮",
    create: "新建文件夹",
    choose: "选择",
    cancel: "取消",
    remove: "永久删除",
    reset: "恢复默认设置",
    filter: "筛选",
    sort: "排序方式",
    disabled: "不可用",
    reason: "此位置为只读，无法新建文件夹",
    choices: "选择控件",
    switch: "开关",
    toggle: "显示隐藏的项目",
    checkbox: "复选框",
    all: "全部文件类型",
    images: "图片",
    documents: "文档",
    cards: "选项卡片",
    conflict: "同名文件",
    keepBoth: "保留两个文件",
    keepBothDetail: "自动为新文件添加编号",
    skip: "跳过",
    replace: "替换目标文件",
    replaceDetail: "原文件将移到回收站",
    view: "查看方式",
    small: "小尺寸",
    list: "列表",
    gallery: "图库",
    committed: "已应用的大小",
    size: "缩略图大小",
    brightness: "亮度",
    fields: "输入",
    name: "名称",
    nameValue: "季度报告",
    search: "搜索",
    searchHint: "搜索文件、命令和设置",
    clear: "清除",
    invalid: '名称不能包含下列字符：\\ / : * ? " < > |',
    marks: "标签与条件",
    tags: "标签",
    tagNames: ["重要", "已完成", "紧急", "工作", "设计", "归档"],
    scope: "范围",
    single: "单选",
    multiple: "多选",
    thisFolder: "当前文件夹",
    modified: "修改日期",
    running: "正在复制",
    paused: "已暂停",
    failed: "未完成",
    unknown: "正在读取",
    fired: "误触发次数",
    openedTag: "已打开的标签",
    capacity: "磁盘容量",
    nearlyFull: "空间不足",
  },
  en: {
    buttons: "Buttons",
    primary: "Primary",
    secondary: "Secondary",
    danger: "Destructive",
    quiet: "Text buttons",
    icons: "Icon buttons",
    create: "New folder",
    choose: "Select",
    cancel: "Cancel",
    remove: "Delete permanently",
    reset: "Restore defaults",
    filter: "Filter",
    sort: "Sort by",
    disabled: "Unavailable",
    reason: "This location is read-only",
    choices: "Selection controls",
    switch: "Switch",
    toggle: "Show hidden items",
    checkbox: "Checkboxes",
    all: "All file types",
    images: "Images",
    documents: "Documents",
    cards: "Option cards",
    conflict: "Same name",
    keepBoth: "Keep both files",
    keepBothDetail: "Adds a number to the new file",
    skip: "Skip",
    replace: "Replace the file",
    replaceDetail: "Moves the existing file to the Recycle Bin",
    view: "View",
    small: "Small",
    list: "List",
    gallery: "Gallery",
    committed: "Applied size",
    size: "Thumbnail size",
    brightness: "Brightness",
    fields: "Text input",
    name: "Name",
    nameValue: "Quarterly report",
    search: "Search",
    searchHint: "Search files, commands and settings",
    clear: "Clear",
    invalid: 'A name cannot contain \\ / : * ? " < > |',
    marks: "Tags and filters",
    tags: "Tags",
    tagNames: ["Important", "Done", "Urgent", "Work", "Design", "Archive"],
    scope: "Scope",
    single: "One of several",
    multiple: "Any number",
    thisFolder: "Current folder",
    modified: "Date modified",
    running: "Copying",
    paused: "Paused",
    failed: "Incomplete",
    unknown: "Loading",
    fired: "Wrongly run",
    openedTag: "Opened tag",
    capacity: "Drive capacity",
    nearlyFull: "Almost full",
  },
};

interface Off {
  fire: () => void;
}

export default function Controls() {
  // What is not available must not call back. The tests read the number.
  const [fired, setFired] = useState(0);
  const fire = () => setFired((before) => before + 1);
  return (
    <>
      <Buttons fire={fire} />
      <Fields fire={fire} />
      <Choices fire={fire} />
      <Marks fired={fired} />
    </>
  );
}

function Buttons({ fire }: Off) {
  const t = useSample(texts);
  const [busy, setBusy] = useState(false);
  return (
    <Section title={t.buttons}>
      <Line name={t.primary}>
        <Button variant="primary" icon={Plus} busy={busy} onClick={() => setBusy(!busy)}>
          {t.create}
        </Button>
        <Button variant="primary" size="large">
          {t.choose}
        </Button>
        <Button variant="primary" onClick={fire} disabled>
          {t.disabled}
        </Button>
      </Line>
      <Line name={t.secondary}>
        <Button icon={Plus} busy>
          {t.create}
        </Button>
        <Button size="large">{t.cancel}</Button>
        <Button onClick={fire} disabled reason={t.reason}>
          {t.disabled}
        </Button>
      </Line>
      <Line name={t.danger}>
        <Button variant="danger" size="large" icon={Trash}>
          {t.remove}
        </Button>
        <Button variant="danger" onClick={fire} disabled>
          {t.disabled}
        </Button>
      </Line>
      <Line name={t.quiet}>
        <Button variant="ghost">{t.reset}</Button>
        <Button variant="ghost" onClick={fire} disabled>
          {t.disabled}
        </Button>
      </Line>
      <Line name={t.icons}>
        <IconButton icon={SortAscending} label={t.sort} />
        <IconButton icon={FunnelSimple} label={t.filter} marked />
        <IconButton icon={GridFour} label={t.gallery} aria-pressed />
        <IconButton icon={Plus} label={t.sort} onClick={fire} disabled reason={t.reason} />
      </Line>
    </Section>
  );
}

function Choices({ fire }: Off) {
  const t = useSample(texts);
  const [on, setOn] = useState(true);
  const [kinds, setKinds] = useState({ images: true, documents: false });
  const [conflict, setConflict] = useState<"both" | "replace" | "skip">("both");
  const [view, setView] = useState<"list" | "gallery" | "columns">("list");
  const [size, setSize] = useState(3);
  const [committed, setCommitted] = useState(3);
  const [brightness, setBrightness] = useState(-20);
  const chosen = Object.values(kinds).filter(Boolean).length;
  return (
    <Section title={t.choices}>
      <Line name={t.switch}>
        <label htmlFor="sheet-switch">{t.toggle}</label>
        <Switch id="sheet-switch" checked={on} onChange={setOn} />
        <Switch label={t.disabled} checked={false} onChange={fire} disabled />
      </Line>
      <Line name={t.checkbox}>
        <Checkbox
          checked={chosen === 2}
          mixed={chosen === 1}
          onChange={(all) => setKinds({ images: all, documents: all })}
        >
          {t.all}
        </Checkbox>
        <Checkbox
          checked={kinds.images}
          onChange={(images) => setKinds((before) => ({ ...before, images }))}
        >
          {t.images}
        </Checkbox>
        <Checkbox
          checked={kinds.documents}
          onChange={(documents) => setKinds((before) => ({ ...before, documents }))}
        >
          {t.documents}
        </Checkbox>
      </Line>
      <Line name="">
        <Checkbox checked onChange={fire} disabled>
          {t.disabled}
        </Checkbox>
        <Checkbox checked={false} onChange={fire} disabled>
          {t.disabled}
        </Checkbox>
      </Line>
      <Line name={t.cards}>
        <RadioGroup
          cards
          label={t.cards}
          value={conflict}
          onChange={setConflict}
          options={[
            { value: "both", label: t.keepBoth },
            { value: "replace", label: t.replace, detail: t.replaceDetail },
            { value: "skip", label: t.skip, detail: t.reason, disabled: true },
          ]}
        />
      </Line>
      <Line name={t.conflict}>
        <RadioGroup
          label={t.conflict}
          value={conflict}
          onChange={setConflict}
          options={[
            { value: "both", label: t.keepBoth, detail: t.keepBothDetail },
            { value: "replace", label: t.replace, detail: t.replaceDetail },
            { value: "skip", label: t.skip, detail: t.reason, disabled: true },
          ]}
        />
      </Line>
      <Line name={t.view}>
        <Segmented
          label={t.view}
          value={view}
          onChange={setView}
          options={[
            { value: "list", label: t.list, icon: List },
            { value: "gallery", label: t.gallery, icon: GridFour },
            { value: "columns", label: t.disabled, disabled: true },
          ]}
        />
      </Line>
      <Line name={t.small}>
        <Segmented
          label={t.small}
          size="small"
          value={view}
          onChange={setView}
          options={[
            { value: "list", label: t.list },
            { value: "gallery", label: t.gallery },
          ]}
        />
      </Line>
      <Line name={t.size}>
        <Slider
          label={t.size}
          min={1}
          max={5}
          value={size}
          initial={3}
          onChange={setSize}
          onCommit={setCommitted}
        />
        <output aria-label={t.committed}>{committed}</output>
      </Line>
      <Line name={t.brightness}>
        <Slider
          label={t.brightness}
          size="small"
          min={-100}
          max={100}
          value={brightness}
          initial={0}
          onChange={setBrightness}
        />
      </Line>
      <Line name={t.disabled}>
        <Slider label={t.disabled} min={0} max={1} initial={1} value={0} onChange={fire} disabled />
      </Line>
    </Section>
  );
}

function Fields({ fire }: Off) {
  const t = useSample(texts);
  const [name, setName] = useState(t.nameValue);
  const [wrong, setWrong] = useState("2026/12");
  const [search, setSearch] = useState("");
  const [submitted, setSubmitted] = useState("");
  return (
    <Section title={t.fields}>
      <TextField
        label={t.search}
        hideLabel
        icon={MagnifyingGlass}
        placeholder={t.searchHint}
        clearLabel={t.clear}
        value={search}
        onChange={setSearch}
        onSubmit={() => setSubmitted(search)}
        hint={submitted}
      />
      <TextField label={t.name} value={name} onChange={setName} />
      <TextField
        label={t.name}
        value={wrong}
        onChange={setWrong}
        error={/[\\/:*?"<>|]/.test(wrong) ? t.invalid : undefined}
      />
      <TextField
        label={t.disabled}
        value={t.nameValue}
        onChange={fire}
        onSubmit={fire}
        clearLabel={t.clear}
        disabled
      />
    </Section>
  );
}

const colors = ["amber", "green", "rose", "blue", "violet", "gray"] as const;

function Marks({ fired }: { fired: number }) {
  const t = useSample(texts);
  const [scoped, setScoped] = useState(true);
  const [single, setSingle] = useState(true);
  const [opened, setOpened] = useState<string>();
  const [several, setSeveral] = useState(true);
  return (
    <Section title={t.marks}>
      {[0, 3].map((from) => (
        <Line key={from} name={from ? "" : t.tags}>
          {colors.slice(from, from + 3).map((color, index) => (
            <TagLabel
              key={color}
              color={color}
              {...(from === 0 && { onClick: () => setOpened(t.tagNames[index]) })}
            >
              {t.tagNames[from + index]}
            </TagLabel>
          ))}
        </Line>
      ))}
      <Line>
        {colors.map((color) => (
          <TagDot key={color} color={color} />
        ))}
      </Line>
      <Line name={t.scope}>
        <Chip kind="filter" selected={scoped} onClick={() => setScoped(!scoped)}>
          {t.thisFolder}
        </Chip>
        <Chip kind="filter" selected={!scoped} onClick={() => setScoped(!scoped)}>
          {t.modified}
        </Chip>
      </Line>
      <Line name={t.single}>
        <Chip kind="single" selected={single} onClick={() => setSingle(true)}>
          {t.images}
        </Chip>
        <Chip kind="single" selected={!single} onClick={() => setSingle(false)}>
          {t.documents}
        </Chip>
      </Line>
      <Line name={t.multiple}>
        <Chip kind="multiple" selected={several} onClick={() => setSeveral(!several)}>
          {t.images}
        </Chip>
        <Chip kind="multiple" selected={!several} onClick={() => setSeveral(!several)}>
          {t.documents}
        </Chip>
      </Line>
      <Line name={t.running}>
        <ProgressBar value={0.62} label={t.running} />
      </Line>
      <Line name={t.paused}>
        <ProgressBar value={0.4} state="paused" label={t.paused} />
      </Line>
      <Line name={t.failed}>
        <ProgressBar value={0.8} state="failed" label={t.failed} />
      </Line>
      <Line name={t.unknown}>
        <ProgressBar value={null} label={t.unknown} />
        <Spinner />
      </Line>
      <Line name={t.fired}>
        <output aria-label={t.fired}>{fired}</output>
      </Line>
      <Line name={t.openedTag}>
        <output aria-label={t.openedTag}>{opened}</output>
      </Line>
      <Line name={t.capacity}>
        <CapacityBar used={0.62} label={t.capacity} />
        <CapacityBar used={0.94} label={t.nearlyFull} />
      </Line>
    </Section>
  );
}
