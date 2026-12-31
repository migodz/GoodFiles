# 最近使用、回收站、标签与其他补充页面

本文件规定最近使用、回收站、标签、快速预览、批量重命名和补充对话框的页面结构、数据、状态与操作。

- [最近使用](#最近使用-recent)
- [回收站](#回收站-recycle-bin)
- [回收站，多选](#回收站多选-recycle-bin-selection)
- [清空回收站](#清空回收站-recycle-bin-empty)
- [标签中的项目](#标签中的项目-tag)
- [标签管理](#标签管理-tags)
- [快速预览](#快速预览-quick-preview)
- [批量重命名](#批量重命名-batch-rename)
- [补充对话框](#补充对话框-dialogs)

以下规定适用于本文件的全部页面：

- 坐标与尺寸的单位为 px，以窗口左上角为原点，除另行注明外，取自 1440 × 900、中文界面。
- 侧栏、标签栏、路径栏的位置与各级宽度见 [layout.md 第 1 节](../layout.md#1-主窗口结构)、[第 2 节](../layout.md#2-宽度分级)，组件见 [components.md](../components.md#5-侧栏) 第 5 至 7 节。列表的列在宽度不足时的取舍见 [layout.md 第 4 节](../layout.md#列表列宽)。
- 除另行注明外，“位置”均为所在文件夹的末两级，以“/”分隔，悬停显示完整路径。文件名与位置的截断见 [copy.md 第 6 节](../copy.md#6-长度与截断)。
- Tab 的区域顺序与停留位置见 [interaction.md 第 6 节](../interaction.md#6-焦点)，各页只列出例外。
- 空状态的版式见[空文件夹](states.md#空文件夹-state-empty)，图形为该节规定的图标底板，图标与文案由各页规定。读取中的显示见 [interaction.md 第 7 节](../interaction.md#7-反馈与读取)。

## 最近使用 `recent`

按使用时间列出保留期限内打开或编辑过的文件，以及进入过的文件夹。由侧栏的“最近使用”（`nav.recent`）或主页的“查看全部”进入。原型为列表视图，选中一个文件。

- 原型：[中文](../prototypes/recent.html)、[英文](../prototypes/en/recent.html)、[1280 × 720](../prototypes/1280x720/recent.html)
- 参考截图：[浅色](../screenshots/recent.webp)、[深色](../screenshots/recent-dark.webp)
- 功能清单：1.19、12.11、12.12；负责模块：B（记录）、J（界面），预览面板为 G

### 结构

| 区域 | 位置与尺寸 | 内容 |
|---|---|---|
| 标签页、侧栏、路径栏 | 通用位置 | 图标为 `clock`，侧栏的“最近使用”为选中状态，路径栏只有一段“最近使用”（`recent.title`） |
| 标题 | 300, 104，高 44 | “最近使用”（`recent.title`），`text-size-title`；间隔 14 为“42 个项目，过去 30 天”（`recent.summary`），`text-size-body`，`text-tertiary`，基线对齐 |
| 说明 | 300, 154，高 20 | `recent.privacyNotice`，`text-size-body`，`text-secondary` |
| 视图栏 | y 194，高 32 | 左侧为[视图切换](../components.md#3-选择控件)，自 x 288 起依次为列表 `list`、图库 `squares-four`、时间线 `chart-bar-horizontal`，宽 75、75、89，间距 2，不提供分栏。右侧依次为“筛选”（`toolbar.filter`，`funnel-simple`），910.8, 196，28 × 28；间隔 2 为“清除列表…”（`recent.clear`），[文字按钮](../components.md#2-按钮)，940.8, 196，83.3 × 28，`text-size-label`。不显示“排序和分组”与“新建” |
| 文件夹卡片 | y 246，最多 4 个，各宽 167，间距 16 | [文件夹图形](../foundations.md#8-文件夹与缩略图)高 108；间隔 10 为名称行，高 20，左右内边距 3：名称 14 px、字重 500，右侧为文件夹中的项目数，`text-size-label`，`text-tertiary` |
| 表头 | y 404，高 36 | “文件，{count} 项”（`recent.filesSummary`），x 300；“位置”（`recent.columnLocation`），x 688，宽 204；“使用时间”（`recent.columnActivity`），x 904，宽 112，右对齐。`text-size-caption`，`text-tertiary` |
| 分组标题 | 首组 y 440，高 34 | x 296 为 12 px `caret-down`（bold），间隔 8 为组名，13 px、字重 600；间隔 8 为项目数，`text-size-caption`，`text-tertiary` |
| 文件行 | 290 至 1026，高 `size-row`，圆角 `radius-control` | [列表行](../components.md#8-列表行)。图标区域 x 300，宽 24；名称 x 336；位置与使用时间为 `text-size-label`，`text-tertiary` |
| 预览面板 | 1044, 56，384 × 832 | [预览面板](../components.md#10-预览面板)，工具行与[列表](browse.md#列表-browse-list)相同。文件名 1068, 416；属性 y 460 起，行高 22，间距 12；分隔线 y 638；有目录的文档在其下显示“目录”（`preview.outline`），条目行高 32，规则见[各类文件预览](images.md#word-文档) |
| 面板底部 | y 836，高 32 | “打开”（`common.open`），主要按钮，60 宽；间隔 8 为“打开所在位置”（`search.openLocation`），次要按钮，108 宽；右侧为 Enter 键帽 |

### 数据

- 只显示保留期限内的记录。期限取自 `settings.historyDays`，默认 30 天，0 为不自动清除。
- 按使用时间倒序排列。每个项目只保留最近一次记录。分组依次为 `group.future`、`group.today`、`group.yesterday`、`group.earlierThisWeek`、`group.lastWeek`、`group.earlierThisMonth`、`group.lastMonth`、`group.earlierThisYear`、`group.earlier`，没有项目的组不显示。
- 文件夹卡片为最近使用的 4 个文件夹，不足 4 个时按实际数量显示，宽度不变；没有时省略整个区域，表头上移至 y 246。本页按时间分组时仍显示卡片，为[文件夹卡片](../layout.md#文件夹卡片)规则的例外。
- `recent.summary` 的数量为文件与文件夹卡片之和，天数为保留期限。期限为 0 时只显示数量（`common.itemCount`）。
- 使用时间：今天和昨天只显示时刻，更早显示简短日期与时刻，例如“12 月 28 日 18:30”，格式见 [copy.md 第 4 节](../copy.md#4-日期数字与大小)。悬停时显示完整日期与时间。
- 预览面板的属性依次为“标签”（`preview.tags`，`tag`）、“类型”（`preview.type`，`file`）、“位置”（`preview.location`，`folder-simple`）、“修改日期”（`preview.modified`，`calendar-blank`）、“上次使用”（`recent.lastUsed`，`clock`）。
- 记录只保存在本机，不包括[隐私与权限](settings.md#隐私与权限-settings-privacy)中排除的文件夹及其子文件夹。添加排除的文件夹后，立即移除其中项目的记录。

### 状态

- **选中：** 底色为 `surface-selected`，扩展名、位置、使用时间改为 `text-secondary`。多选时见[多选](browse.md#多选-browse-multiselect)。
- **文件已移动或删除：** 图标为 20 px `file-dashed`，名称与扩展名为 `text-tertiary`，位置列为“文件已移动或删除”（`recent.missing`）。选中后，预览底居中显示 48 px `file-dashed`，`text-tertiary`；属性只有原位置与上次使用；底部为“查找此文件”（`recent.missingFind`，主要按钮）与“从列表中移除”（`recent.remove`，次要按钮），不显示 Enter 键帽。
- **位置未连接：** 名称为 `text-tertiary`，图标与位置保持不变，不按已移动处理。
- **没有记录：** 图标为 `clock`，文案为 `state.recentEmpty.title`、`state.recentEmpty.description`，“清除列表…”不可用。
- **已关闭记录：** `settings.keepRecent` 关闭时，文案为 `state.recentOff.title`、`state.recentOff.description`，按钮为“记录设置”（`recent.settingsLink`），打开隐私与权限。不显示摘要与视图栏。

### 操作

- 焦点初始位于文件区域，键盘位置在首个文件夹卡片。文件夹卡片与文件同属文件区域，为一个停留位置。
- 双击或按 Enter 打开项目，“打开所在位置”在当前标签页中打开所在文件夹并选中该文件，“清除列表…”打开[清除最近使用的记录](#清除最近使用的记录)。对已移动或删除的文件，不执行打开，焦点移至“查找此文件”。
- “查找此文件”打开[指令栏](search.md#指令栏-palette)并填入文件名，范围为全部位置。
- Delete、Ctrl D 与“从列表中移除”只移除记录，不删除文件，并显示通知 `recent.removed`，含“撤销”（`common.undo`）。契约的 `library.forgetRecent` 同时移除该项目在“常用文件夹”中的使用次数，撤销时一并恢复。撤销后恢复原使用时间，并以 `undo.recentRestored` 播报。Shift Delete 不执行操作。
- 右键菜单在通用项目之外增加“从列表中移除”（Delete），位于“删除”之前，“删除”不显示快捷键。
- 点击分组标题，或焦点位于其上时按 Enter，收起或展开该组，收起状态不保存。时间线视图以使用时间代替修改日期。所选视图单独保存。

### 窗口尺寸与语言

- 1280 × 720：标题 252, 96，说明 y 134，视图栏 y 166；文件夹卡片 y 210，宽 153，图形高 76.5；表头 y 323.5，高 32；首组 y 355.5；行高 36；位置 x 584，使用时间 x 800，列宽不变；预览面板 932, 56，336 × 652，文件名 y 344，属性间距 6，不显示目录。
- 英文界面：视图切换宽 70.8、94.4、104，“清除列表…”宽 84.9；属性名宽 138；“打开所在位置”宽 141.5。

## 回收站 `recycle-bin`

汇总本机各磁盘回收站中的项目，用于预览、还原和永久删除。由侧栏底部的“回收站”（`nav.recycleBin`）进入。原型选中一个文件。

- 原型：[中文](../prototypes/recycle-bin.html)、[英文](../prototypes/en/recycle-bin.html)、[1280 × 720](../prototypes/1280x720/recycle-bin.html)
- 参考截图：[浅色](../screenshots/recycle-bin.webp)、[深色](../screenshots/recycle-bin-dark.webp)
- 功能清单：7.1、7.2、7.3、5.8、5.12；负责模块：C（操作）、I（界面），预览面板为 G

### 结构

| 区域 | 位置与尺寸 | 内容 |
|---|---|---|
| 标签页、侧栏、路径栏 | 通用位置 | 图标为 `trash`，路径栏只有一段“回收站”（`recycleBin.title`） |
| 标题 | 300, 104，高 44 | “回收站”，`text-size-title`；间隔 14 为“23 个项目，占用 4.6 GB”（`recycleBin.summary`），`text-size-body`，`text-tertiary` |
| 说明 | 300, 154，高 20 | `recycleBin.description`，`text-size-body`，`text-secondary` |
| 视图栏 | y 194，高 32 | 左侧为列表、图库，自 x 288 起，各宽 75，间距 2。右侧依次为筛选 751.3、排序和分组 781.3（`toolbar.sortAndGroup`，`arrows-down-up`），均为 28 × 28；“全部还原”（`recycleBin.restoreAll`），819.3，80 × 32，次要按钮；“清空回收站…”（`recycleBin.empty`），909.3，106.8 × 32，次要按钮，文字为 `danger`。后三项间距 10。“全部还原”与“清空回收站…”针对所选磁盘的全部项目 |
| 磁盘卡片 | y 246，高 94，每行 3 个，宽 229.3，间距 14 | 圆角 `radius-menu`，内边距上 16、左右 16。首行为 18 px 图标（全部磁盘 `trash`，磁盘 `hard-drive`）、名称（14 px、字重 600）与右侧的项目数（`common.itemCountShort`，`text-size-label`，`text-tertiary`）。全部磁盘的第二行 y 293 为“占用 4.6 GB”（`recycleBin.used`）；磁盘的 y 294 为容量条，占满内宽，高 5，底轨 `surface-track`，填充 `text-primary`，y 308 为“已用 1.2 GB，上限 25 GB”（`recycleBin.driveCapacity`）。文字均为 `text-size-caption`，行高 16，`text-tertiary` |
| 表头 | y 360，高 36 | “已删除的项目”（`recycleBin.itemsHeading`），x 300；“原位置”（`column.originalLocation`），x 600，宽 200；“删除日期”（`column.dateDeleted`），x 812，宽 132；“大小”（`column.size`），x 956，宽 60，右对齐。名称占用剩余宽度；中文界面的日期列宽为 112 时，多余宽度归名称列。`text-size-caption`，`text-tertiary`，排序列的样式见[列表](browse.md#列表-browse-list) |
| 文件行 | y 396 起，290 至 1026，高 `size-row` | 图标或缩略图宽 24，x 300；名称 x 336；其余列为 `text-size-label`，`text-tertiary` |
| 预览面板 | 1044, 56，384 × 832 | 工具行只有 `caret-double-right`、`arrows-out-simple`、`dots-three`，不显示收藏与共享。文件名 1068, 416；属性 y 460 起 |
| 提示框 | 1068, 636，336 × 42 | `surface-well`，圆角 `radius-preview`，内边距 11、14；18 px 图标，间距 10，文字为 `text-size-label`，`text-secondary` |
| 面板底部 | y 836，高 32 | “还原”（`recycleBin.restore`），主要按钮，60 宽；“还原到…”（`recycleBin.restoreTo`），次要按钮，78.8 宽；最右侧为“永久删除”（`recycleBin.deletePermanently`），[文字按钮](../components.md#2-按钮)，72 × 28，`text-size-label`，`danger`，文字右缘与内容右边界对齐。面板宽度不足以容纳三个按钮时，“永久删除”移入更多操作菜单 |

### 数据

- 卡片依次为“全部磁盘”（`recycleBin.allDrives`）和各本地磁盘（`nav.driveLabel`），包括没有项目的磁盘，不包括未启用回收站的磁盘。超过 3 个时换行，行间距 14。
- 上限取自 Windows 中该磁盘的回收站设置。卡片的无障碍名称为 `recycleBin.driveUsage`。
- 默认按删除日期降序排列，不分组。可用的排序依据为名称、原位置、删除日期、类型、大小。
- 删除日期为 `format.todayAt`、`format.yesterdayAt`，更早为月、日。文件夹显示其总大小。
- 预览面板的属性依次为类型（`file`）、尺寸（`preview.dimensions`，`frame-corners`，仅图片和视频）、大小（`database`）、原位置（`folder-simple`）、删除日期（`trash`，完整日期与时间）。
- 提示框用于还原时的特殊情况。原文件夹不存在时为 `info` 与 `recycleBin.originalFolderMissing`；原位置有同名文件时为 `warning-circle` 与 `recycleBin.nameTaken`；其他情况不显示。

### 状态

- **磁盘卡片：** 单选，默认为“全部磁盘”。选中为 `surface-selected` 底，不带描边，数字改为 `text-secondary`；未选中为 1 px `ring` 描边，悬停为 `surface-hover`。选中的卡片为所选磁盘，选中“全部磁盘”时为全部磁盘。摘要与列表只包含所选磁盘的项目。选择单个磁盘时，清空按钮的文字改为 `recycleBin.emptyDrive`。每次进入页面恢复为“全部磁盘”。
- **启用筛选：** 列表只显示符合条件的项目，摘要仍为所选磁盘的全部项目。“全部还原”与清空按钮不可用，工具提示为 `recycleBin.clearFilterFirst`。
- **只有一个磁盘：** 不显示卡片，表头上移至 y 246。
- **接近上限：** 剩余空间低于上限的 10% 时，该磁盘的容量条填充改为 `danger`，卡片下方间隔 12 显示 14 px `warning-circle` 与 `recycleBin.nearlyFull`，`text-size-caption`，`danger`，高 20，其后内容下移 32。选择“全部磁盘”或该磁盘时显示。
- **没有项目：** 图标为 `trash`，文案为 `state.recycleBinEmpty.title`、`state.recycleBinEmpty.description`，“全部还原”与清空按钮不可用，磁盘卡片保留。
- **还原中：** 项目立即从列表中移除，失败时恢复并显示 `error.restoreFailed`，操作为 `error.restoreFailedAction`。预计超过 2 秒时，在[传输](operations.md#传输-transfers)中显示进度。

### 操作

- 焦点初始位于文件列表。磁盘卡片为一个停留位置，位于视图栏与文件列表之间，左右方向键切换所选磁盘并立即生效。
- 双击或按 Enter 打开[属性](operations.md#属性-properties)，不打开文件或文件夹。空格键打开[快速预览](#快速预览-quick-preview)。
- “还原”恢复到原位置。原文件夹不存在时重新创建；存在同名文件时显示[同名文件](operations.md#同名文件-conflict)对话框，使用移动的文案（`conflict.descriptionMove` 等）。完成后显示 `recycleBin.restoredOne` 或 `recycleBin.restored`；全部项目位于同一文件夹时，通知含“查看”（`recycleBin.showInFolder`），打开该文件夹并选中已还原的项目。
- “还原到…”打开[移动到文件夹](search.md#移动到文件夹-palette-move)，处理对象为所选项目，不改变原位置记录。
- Delete、Ctrl D、Shift Delete 与“永久删除”均打开[永久删除确认](operations.md#永久删除确认-delete-confirm)。清空按钮打开[清空回收站](#清空回收站-recycle-bin-empty)。
- “全部还原”还原所选磁盘的全部项目，包括列表中尚未读取的项目，不显示确认对话框。
- 右键菜单依次为“还原”（`menu.context.restore`）、“还原到…”、“预览”（`menu.context.preview`）、“属性”（`menu.context.properties`），分隔线后为“永久删除”（`menu.context.deletePermanently`，`danger`）。重命名、剪切、复制、标签、共享、AI 操作不可用。
- 向页面空白处拖入文件等同于移到回收站。将项目拖到其他文件夹等同于“还原到…”。

### 窗口尺寸与语言

- 1280 × 720：标题 y 96，说明 y 134，视图栏 y 166；卡片 y 210，高 88，宽 210.7，上内边距 13；表头 y 308，高 32；首行 y 340，行高 36；原位置 x 496，删除日期 x 708，大小 x 852，列宽不变；预览面板 932, 56，属性自 y 382 起，间距 6，提示框 y 534，底部 y 662。
- 英文界面：“全部还原”宽 93.8，“清空回收站…”宽 160.5；提示框的文字为两行，高 62；属性名宽 138；面板底部三个按钮宽 80.1、99.8、140.1。

## 回收站，多选 `recycle-bin-selection`

在回收站中选中两个及以上项目时的界面。标题、视图栏、磁盘卡片与列表同[回收站](#回收站-recycle-bin)。

- 原型：[中文](../prototypes/recycle-bin-selection.html)、[英文](../prototypes/en/recycle-bin-selection.html)、[1280 × 720](../prototypes/1280x720/recycle-bin-selection.html)
- 参考截图：[浅色](../screenshots/recycle-bin-selection.webp)、[深色](../screenshots/recycle-bin-selection-dark.webp)
- 功能清单：7.1、7.2、7.3、5.8、5.12、3.16；负责模块：C（操作）、I（界面），预览面板为 G

### 结构

| 区域 | 位置与尺寸 | 内容 |
|---|---|---|
| 选中的行 | 290 至 1026 | `accent-soft`，连续行合并为一个区块，圆角 `radius-control`；扩展名、原位置、日期、大小为 `text-secondary` |
| 叠放缩略图 | 预览底内 300 × 220，居中 | 最多 3 张，第一张倾斜 −1°，后两张倾斜 −7° 与 7°，带 `shadow-paper` |
| 面板标题 | 1068, 416 | “已选择 3 个项目”（`list.itemsSelected`），`text-size-panel` |
| 属性 | y 460 起，行高 22，间距 12 | “总大小”（`preview.totalSize`，`database`）、“类型”（`preview.type`，`file`）、“原位置”（`column.originalLocation`，`folder-simple`）、“删除日期”（`column.dateDeleted`，`trash`） |
| 提示框 | 1068, 602，336 × 62 | 样式同回收站，图标为 `warning-circle` |
| 面板底部 | y 836，高 32 | “还原 3 个项目”（`recycleBin.restoreSelected`），主要按钮，118.3 宽；“取消选择”（`common.clearSelection`），次要按钮，80 宽；右侧为 Esc 键帽 |
| 操作栏 | 433.3, 842，449.3 × 46，以内容列中心 658 居中 | [底部操作栏](../components.md#12-底部操作栏)：“已选择 3 项”（`list.itemsSelectedShort`）、“还原”（`recycleBin.restore`，`arrow-u-up-left`）、“还原到…”（`recycleBin.restoreTo`，`folder-simple`）、“永久删除”（`recycleBin.deletePermanently`，`trash`，Delete）、更多操作（`tooltip.moreActions`，`dots-three`） |

### 数据

- 总大小为所选项目大小之和。类型的列出方式与[多选](browse.md#多选-browse-multiselect)相同。
- 原位置相同时显示该位置，不同时显示文件夹数量（`common.folderCount`）。
- 删除日期只显示年、月、日。日期不同时以 `list.modifiedRange` 显示最早与最晚日期。
- 提示框最多显示一条。原位置有一个同名文件时为 `recycleBin.nameTakenNamed`，有多个时为 `recycleBin.nameTakenCount`；没有同名文件但有原文件夹不存在时，为 `recycleBin.originalFolderMissingCount`。

### 状态

- 选择变化时播报 `aria.live.selected`。只剩一项时恢复为单选界面，不显示操作栏。

### 操作

- 多个项目存在同名文件时，在同一个[同名文件](operations.md#同名文件-conflict)对话框中处理，使用移动的文案。
- “更多操作”包含“属性”（`menu.context.properties`）与“全选”（`menu.context.selectAll`）。
- Esc 或“取消选择”清除选择，键盘位置不变。Enter 打开所选项目的合并属性。Tab 顺序为列表、预览面板、操作栏。

### 窗口尺寸与语言

- 1280 × 720：操作栏 y 662，以内容列中心 582 居中，不显示快捷键；属性自 y 382 起，间距 6；提示框 950, 506，300 × 62。内容可继续滚动时，内容列底部的渐隐不覆盖预览面板。
- 英文界面：操作栏宽 562.1；提示框的文字为三行，高 82；面板底部两个按钮宽 135.7、124。

## 清空回收站 `recycle-bin-empty`

永久删除所选磁盘回收站中的全部项目之前的确认。点击“清空回收站…”（`recycleBin.empty`）或“清空此磁盘的回收站…”（`recycleBin.emptyDrive`）时出现。

- 原型：[中文](../prototypes/recycle-bin-empty.html)、[英文](../prototypes/en/recycle-bin-empty.html)、[1280 × 720](../prototypes/1280x720/recycle-bin-empty.html)
- 参考截图：[浅色](../screenshots/recycle-bin-empty.webp)、[深色](../screenshots/recycle-bin-empty-dark.webp)
- 功能清单：7.3、5.8；负责模块：C（删除）、I（界面）

### 结构

| 区域 | 位置与尺寸 | 内容 |
|---|---|---|
| 对话框 | 470, 317，500 × 265，居中，坐标取整数像素 | `surface-raised`，`radius-dialog`，`shadow-overlay`，遮罩为 `scrim`，背景为回收站页面。上内边距 26，左右 28 |
| 标题 | 高 28 | “清空回收站？”（`dialog.emptyRecycleBin.title`），`text-size-panel` |
| 说明 | 上间距 6，行高 22 | `dialog.emptyRecycleBin.description`，`text-size-body`，`text-secondary` |
| 磁盘列表 | 上间距 16，每行 45，含上沿 1 px `line`，末行下沿另有 1 px `line` | 18 px `hard-drive`，`text-secondary`；磁盘名称，14 px、字重 500；项目数（`common.itemCount`），`text-size-label`，`text-tertiary`；大小宽 64，右对齐，`text-size-label` |
| 按钮 | 内边距 16、28、24，间距 10 | “取消”（`common.cancel`），56 × 36；“清空回收站”（`dialog.emptyRecycleBin.confirm`），125 × 36，[危险按钮](../components.md#2-按钮)，`trash` 16 |

### 数据

- 说明中的数量与大小为所选磁盘的全部项目。选择“全部磁盘”时，列表包含有项目的磁盘，顺序与磁盘卡片相同，不列出项目。只涉及一个磁盘时不显示列表。
- 契约的 `EmptyRecycleBin` 没有磁盘参数，执行后清空全部磁盘，只在选择“全部磁盘”时使用。选择单个磁盘时不得调用；契约增加磁盘参数之前，先读取该磁盘的全部项目，再以 `Purge` 指定这些项目。
- 打开期间回收站内容发生变化时，数量与大小随之更新。超过 6 个磁盘时，列表在内部滚动。

### 状态

- 确认后对话框立即关闭，项目保留在列表中，完成后移除，并显示 `toast.recycleBinEmptied`，不含撤销。预计超过 2 秒时在[传输](operations.md#传输-transfers)中显示进度。
- 部分项目无法删除时，保留这些项目。文件正在使用时显示 `error.deleteInUse`；没有权限时按[管理员权限](operations.md#管理员权限)处理。

### 操作

- 默认焦点位于“取消”，按 Enter 取消。Tab 与左右方向键在两个按钮之间切换，Esc 取消，点击遮罩不关闭。
- 取消后焦点回到清空按钮；完成后焦点移至文件区域。

### 窗口尺寸与语言

- 1280 × 720：对话框位于 390, 227，尺寸不变。英文说明为两行，对话框高 287，y 306。

## 标签中的项目 `tag`

列出带有某个标签的全部项目，不限所在位置。单击侧栏中的标签、点击文件上的标签，或在标签管理中选择“查看项目”时进入。原型为图库视图，选中一个文件，预览面板收起。

- 原型：[中文](../prototypes/tag.html)、[英文](../prototypes/en/tag.html)、[1280 × 720](../prototypes/1280x720/tag.html)
- 参考截图：[浅色](../screenshots/tag.webp)、[深色](../screenshots/tag-dark.webp)
- 功能清单：11.2、11.4、3.2、3.10、3.16；负责模块：B（标签数据）、I（界面），图库为 G

### 结构

| 区域 | 位置与尺寸 | 内容 |
|---|---|---|
| 标签页、侧栏、路径栏 | 通用位置 | 标签页图标为标签颜色的圆点，侧栏中该标签为选中状态，路径栏为“标签 / 待审核”，首段（`nav.tags`）打开[标签管理](#标签管理-tags) |
| 标题 | 300, 104，高 44 | 14 px 圆点，使用 `tag-amber-dot` 等；间隔 14 为标签名称，`text-size-title`；间隔 14 为“15 个项目，位于 7 个文件夹”（`tag.itemsSummary`），`text-size-body`，`text-tertiary` |
| 视图栏 | y 160，高 32，右侧至 1400 | 左侧为列表、图库、时间线，尺寸同[最近使用](#最近使用-recent)。右侧依次为[缩略图大小滑块](../components.md#3-选择控件)（1098, 166，轨道宽 90，两端为 14 px 与 20 px 的 `image`，间距 9）、筛选 1252、排序和分组 1282、“管理标签”（`tag.manage`），1320, 160，80 × 32，次要按钮 |
| 分组标题 | 首行 y 212，高 24 | 20 px 文件夹图标；间隔 8 为文件夹名称，14 px、字重 600；间隔 8 为该组的项目数，间隔 12 为上级位置，均为 `text-size-caption`，`text-tertiary` |
| 图库项 | 预览底 y 248，每行 5 列，宽 205.6，高 138，列间距 18 | [图库项](../components.md#9-图库项与文件夹)。预览底为 `surface-well`，`radius-preview`；间隔 9 为名称行，高 20，左右内边距 3，右侧为大小，`text-size-caption`，`text-tertiary` |
| 操作栏 | 557.6, 842，584.7 × 46，以内容列中心 850 居中 | [底部操作栏](../components.md#12-底部操作栏)：文件名、“打开”（`common.open`，`arrow-square-out`，Enter）、“打开所在位置”（`search.openLocation`，`folder-open`）、“标签”（`menu.actionBar.tags`，`tag`）、“移除此标签”（`tag.removeThis`，`x`）、更多操作 |

### 数据

- 图库与列表默认按所在文件夹分组。项目较少的分组并排在同一行，组宽等于其项目所占的列宽，组间距 18；一行的剩余列数放不下整组时，该组换到下一行，不拆分。项目数超过一行列数的分组独占整行宽度，项目在组内换行。组行距 26。
- 分组按组内最近的修改日期降序排列，组内按修改日期降序排列。
- 上级位置为该文件夹的上级，磁盘根目录下的文件夹显示磁盘名称。
- 列表视图的列为名称、位置（`column.location`）、修改日期、大小。时间线视图不分组。
- 视图、排序、分组与缩略图大小按标签分别保存，没有保存时为图库、按所在文件夹分组、第 3 档。

### 状态

- **选中：** 预览底外侧为 2 px `surface-content` 间隙与 2 px `accent` 环。图库中选中一项即显示操作栏，选中多项时以 `list.itemsSelectedShort` 代替文件名。
- **位置未连接：** 项目仍然显示，名称、大小和分组标题为 `text-tertiary`，缩略图使用已缓存的内容，没有缓存时显示文件类型图标。标题下方 y 154 显示 `tag.itemsUnavailable`，`text-size-body`，`text-secondary`，视图栏及其后内容下移 34。打开此类项目时显示错误通知 `error.networkUnreachable`；移除标签不受影响。
- **没有项目：** 图标为 `tag`，标题为 `state.tagEmpty.title`，不显示说明与视图栏，“管理标签”移至空状态的按钮位置。
- **标签在其他窗口中被删除或合并：** 删除时返回上一位置，合并时改为显示目标标签。

### 操作

- 焦点初始位于首个项目。缩略图大小滑块单独为一个停留位置，位于视图栏的其他控件之后。
- “移除此标签”从所选项目中移除当前标签，项目立即消失，显示 `toast.untagged`，含“撤销”（`common.undo`）。不改变文件与其他标签。
- 点击分组标题的文件夹名称，在当前标签页中打开该文件夹。“打开所在位置”打开项目所在文件夹并选中该项目。
- 从其他窗口拖入文件，为其添加当前标签，不移动文件。

### 窗口尺寸与语言

- 1280 × 720：标题 y 96，视图栏 y 144，首个分组标题 y 188，预览底宽 184.8、高 112，组行距 16；操作栏 y 662，以中心 750 居中，不显示快捷键。
- 列数按内容宽度计算，规则见[图库](browse.md#图库文件与文件夹-browse-gallery)。预览面板打开时，内容右边界左移，分组按新的列数重新排列。
- 英文界面：操作栏宽 685.5，“管理标签”宽 110.7。

## 标签管理 `tags`

新建、编辑、排序、合并和删除标签。由“管理标签”（`tag.manage`）进入，该命令位于侧栏“标签”（`nav.tags`）标题的右键菜单、标签菜单和[标签中的项目](#标签中的项目-tag)页面。

- 原型：[中文](../prototypes/tags.html)、[英文](../prototypes/en/tags.html)、[1280 × 720](../prototypes/1280x720/tags.html)
- 参考截图：[浅色](../screenshots/tags.webp)、[深色](../screenshots/tags-dark.webp)
- 功能清单：11.1；负责模块：B（标签数据）、I（界面）

### 结构

| 区域 | 位置与尺寸 | 内容 |
|---|---|---|
| 标签页、路径栏 | 通用位置 | 图标为 `tag`，路径栏为“标签 / 标签管理”，侧栏没有选中项 |
| 标题 | 300, 104，高 44 | “标签管理”（`tag.pageTitle`）；间隔 14 为“7 个标签”（`tag.summary`） |
| 说明 | 300, 154，高 20 | `tag.pageDescription`，单行，`text-secondary` |
| 新建标签 | 914, 110，102 × 32 | “新建标签”（`tag.new`，`plus` 15），主要按钮 |
| 表头 | y 198，高 33，下沿 1 px `line` | “名称”（`column.name`），x 300；“项目”（`tag.columnItems`），x 825，宽 84，右对齐；“侧栏”（`tag.columnSidebar`），x 923，宽 52，居中。`text-size-caption`，`text-tertiary` |
| 标签行 | y 237 起，290 至 1026，高 62，圆角 `radius-preview`，间距 14 | 见下 |
| 编辑面板 | 1044, 56，384 × 832 | 外观同[预览面板](../components.md#10-预览面板)。工具行左侧为 `caret-double-right`（`tooltip.closePanel`），右侧为 `trash`（`tag.delete`）与 `dots-three`（`tooltip.moreActions`） |
| 面板预览底 | 1056, 104，360 × 262 | 最近添加的 3 个项目叠放，倾斜 −1°、−8°、7°；其下 y 320 居中显示[标签](../components.md#17-标签)样式，高 22，随名称与颜色更新 |
| 名称 | y 386，高 36 | 字段名宽 64，`text-size-label`，`text-tertiary`；[输入框](../components.md#4-文本输入) x 1144，宽 260 |
| 颜色 | y 438 | “颜色”（`tag.color`）；6 个 28 px 圆形按钮，自 x 1147 起，间距 12，依次为 `tag.colorAmber`、`tag.colorGreen`、`tag.colorRed`、`tag.colorBlue`、`tag.colorViolet`、`tag.colorGray`。当前颜色外侧为 2 px 间隙与 2 px `text-primary` 环，中间为 14 px `check` |
| 在侧栏中显示 | y 484 | “在侧栏中显示”（`tag.showInSidebar`），右侧为[开关](../components.md#3-选择控件) |
| 最近添加 | 1 px `line` 位于 y 532，标题 y 545，条目 y 569 起，行高 34 | “最近添加”（`tag.recentItems`），3 项：20 px 图标，名称 14 px、字重 500，添加日期 `text-size-caption`，`text-tertiary` |
| 面板底部 | y 836，高 32 | “查看 15 个项目”（`tag.openItemsCount`），主要按钮，123.7 宽；“合并到…”（`tag.mergeShort`），次要按钮，78.8 宽 |

标签行自左向右为：

- 拖动手柄 x 298，`dots-six-vertical` 16，`text-tertiary`，工具提示为 `tooltip.dragToReorder`。
- 36 × 36 底板 x 324，圆角 `radius-image`，使用 `tag-amber-soft` 等，内为 12 px 圆点。
- 名称 x 374，14 px、字重 600；其下为主要位置，`text-size-caption`，`text-tertiary`，单行。
- 最近添加的 3 个项目的缩略图 x 732，34 × 26，依次右移 22，圆角 `radius-tag`，外侧为 2 px 背景色间隙。没有项目时不显示。
- 项目数 x 824，宽 84，右对齐，只显示数字，无障碍名称为 `tag.usage`，`text-size-label`，`text-tertiary`。
- 侧栏按钮 x 934，28 × 28。已显示时为 `eye`，`text-secondary`，工具提示为 `tag.hideFromSidebar`；未显示时为 `eye-slash`，`text-tertiary`，工具提示为 `tag.showInSidebar`。
- 更多操作 x 988，28 × 28，`dots-three`。

### 数据

- 标签按用户排列的顺序显示，该顺序同时用于侧栏、标签菜单及其中的数字键 1 至 9。
- 主要位置为该标签项目最多的文件夹，按项目数降序。不超过两个时全部列出，超过两个时列出前两个，使用 `tag.folderSummary`；没有项目时为“未使用”（`tag.unused`）。
- 项目数包含未连接位置中的项目。添加日期为 `format.today`、`format.yesterday`，更早为月、日。

### 状态

- **选中：** 行底为 `surface-selected`，次要文字改为 `text-secondary`。进入页面时选中首个标签，由标签页面进入时选中该标签。
- **名称无效：** 名称为空时，输入框下方显示 `error.nameEmpty`；与其他标签重复（不区分大小写）时显示 `tag.nameExists`。离开输入框时恢复原名称并移除提示。
- **没有标签：** 图标为 `tag`，文案为 `state.tagsEmpty.title`、`state.tagsEmpty.description`，按钮为“新建标签”，不显示表头与面板。
- **没有项目的标签：** 面板预览底只显示标签样式，省略“最近添加”，“查看 0 个项目”与“合并到…”不可用。
- **只有一个标签：** 不显示拖动手柄，“合并到…”不可用。

### 操作

- 单击行选中，并在右侧面板中编辑。双击行、按 Enter 或“查看 15 个项目”打开标签页面。单击最近添加的条目选中，双击打开文件。
- 名称在失去焦点或按 Enter 时保存，Esc 恢复原名称。颜色与“在侧栏中显示”立即生效，并同步到所有窗口。
- 拖动手柄调整顺序，插入位置显示 2 px `accent` 线。键盘在选中行上按 Alt Shift ↑、Alt Shift ↓ 移动，以 `aria.live.reordered` 播报。
- F2 将焦点移至名称输入框并全选。更多操作与行的右键菜单依次为 `tag.openItems`、`tag.rename`、`tag.changeColor`（子菜单为 6 种颜色）、`tag.showInSidebar` 或 `tag.hideFromSidebar`、`tag.merge`，分隔线后为 `tag.delete`，`danger`。
- “删除标签”不显示确认对话框，立即从全部项目中移除该标签，选中下一行，并显示通知 `tag.deleted`，含“撤销”（`common.undo`）。撤销后恢复名称、颜色、顺序和项目，并以 `undo.tagRestored` 播报。
- “合并到…”打开[合并标签](#合并标签)。完成后选中目标标签，显示通知 `tag.merged`，含“撤销”，撤销的结果与删除相同。
- “新建标签”打开[新建标签](#新建标签)，新标签位于列表末尾并选中。
- 焦点初始位于标签列表。Tab 的顺序为“新建标签”、标签列表、编辑面板。列表为一个停留位置，左右方向键在行内的侧栏按钮与更多操作之间移动。编辑面板中，名称输入框与颜色各为一个停留位置，其余控件为一个停留位置。关闭面板后，单击行重新打开。

### 窗口尺寸与语言

- 1280 × 720：标题 y 96，说明 y 134，“新建标签”810, 98；表头 y 168，项目 x 721，侧栏 x 819；行 y 207 起，高 54；面板 932, 56，336 × 652，预览底高 206，标签样式 y 270.6，名称 y 324，颜色 y 372，按钮间距 10，开关 y 414，分隔线 y 460，“最近添加”只显示 2 项，底部 y 662。
- 英文界面：“新建标签”宽 101.4，各列位置不变。

## 快速预览 `quick-preview`

在不打开文件的情况下放大查看内容。选中项目后按空格键，或点击预览面板的 `arrows-out-simple` 按钮（`tooltip.expandPreview`）时显示。原型为 PDF 文档。

- 原型：[中文](../prototypes/quick-preview.html)、[英文](../prototypes/en/quick-preview.html)、[1280 × 720](../prototypes/1280x720/quick-preview.html)
- 参考截图：[浅色](../screenshots/quick-preview.webp)、[深色](../screenshots/quick-preview-dark.webp)
- 功能清单：9.2、9.9 至 9.15、9.17；负责模块：E（内容）、G（界面）

### 结构

位置与尺寸规则见[浮层尺寸](../layout.md#6-浮层尺寸)，各类文件的内容样式与播放规则见[components.md 第 11 节](../components.md#11-快速预览)和[各类文件预览](images.md#各类文件预览-preview-types)。

| 区域 | 位置与尺寸 | 内容 |
|---|---|---|
| 对话框 | 200, 70，1040 × 760 | `surface-raised`，`radius-dialog`，`shadow-overlay`，遮罩为 `scrim` |
| 顶部 | 高 52，下沿 1 px `line` | 24 px 文件图标 x 218；文件名 x 252，14 px、字重 500，扩展名为字重 400、`text-tertiary`；间隔 10 为末两级位置，`text-size-label`，`text-tertiary`，末尾截断 |
| 顶部操作 | 右对齐，间距 4 | “打开”（`common.open`），主要按钮，1043, 80，53 × 32；其后均为 28 × 28：`star`（`tooltip.favorite`，已收藏时为 fill 与 `tooltip.unfavorite`）、`share-network`（`tooltip.share`）、`dots-three`（`tooltip.moreActions`）、`x`（`tooltip.closePreview`） |
| 缩略图栏 | 200, 123，宽 141，右侧 1 px `line` | 内边距上 16、左右 16。每页 108 × 72，圆角 4，`shadow-paper`；间隔 6 为页码，12 / 16，`text-tertiary`；项间距 14。当前页外侧为 2 px 间隙与 2 px `accent` 环，页码为 `text-primary`、字重 500 |
| 内容区 | 341, 123，899 × 650 | `surface-well`，页面按比例居中，`shadow-paper`。原型中的页面为 800 × 532 |
| 底部左侧 | y 773，高 57，含上沿 1 px `line` | “第 7 项，共 14 项”（`quickPreview.position`），`text-size-label`，`text-tertiary`；间隔 10 为 ↑、↓ 键帽 |
| 底部中间 | 居中 | `caret-left`（`tooltip.previousPage`）、“12–13 / 48”（`quickPreview.pages`），13 px、字重 500、`caret-right`（`tooltip.nextPage`） |
| 底部右侧 | 右对齐，间距 4 | `minus`（`tooltip.zoomOut`）、缩放比例，宽 44，居中，`text-size-label`、`plus`（`tooltip.zoomIn`）、`arrows-out-simple`（`viewer.fitWindow`），按钮均为 28 × 28 |

### 数据

- 宽度不足时先截断位置，再截断文件名。
- 项目序号按当前列表的显示顺序计算，只包含当前筛选结果；从搜索结果打开时为搜索结果中的顺序。
- 页码为当前显示的页面，对页显示时以半字线表示范围。缩略图随滚动按需生成，未就绪时显示占位。
- 缩放比例为相对于实际大小的百分比，取整数。每次切换项目后恢复为适合窗口。

### 状态

- **没有页面的文件：** 不显示缩略图栏和中间的页码，内容区占用全部宽度。只有一页的文档同样不显示缩略图栏与页码。
- **Word 文档、演示文稿与 RTF 文件：** 不能逐页绘制时，不显示缩略图栏、页码与缩放按钮。以[排版内容](images.md#排版内容)显示时，底部中间改为 14 px `info` 图标与 `preview.layoutNotice`，间隔 6，`text-size-caption`，`text-tertiary`，显示条件同预览面板；由[预览程序](images.md#预览程序)显示时，底部中间不显示内容。
- **没有缩放的类型：** 音频、视频、文件夹、排版内容、由预览程序显示的文件和不能预览的文件不显示右侧的缩放按钮。
- **读取中：** 立即更新文件名、位置和序号，内容的替换规则见[预览面板](../components.md#10-预览面板)。就绪后播报 `aria.live.previewLoaded`。无法预览时显示的内容见[各类文件预览](images.md#各类文件预览-preview-types)。
- **首项、末项：** 停在当前项目，不循环。首页、末页的对应按钮不可用。
- **回收站中的项目：** 主要按钮为“还原”（`recycleBin.restore`），不显示收藏与共享。
- **全屏显示：** 不显示圆角、遮罩和阴影，顶部与底部的高度不变。

### 操作

- 焦点初始位于内容区。Tab 在内容区、顶部操作与底部按钮之间循环，各为一个停留位置。焦点位于按钮上时，←、→ 在同一停留位置的按钮之间移动，不切换项目。缩略图不是停留位置。
- ↑、↓、←、→ 切换当前列表中的项目，列表的选择与滚动位置同步变化。图库中 ↑、↓ 与 ←、→ 均按显示顺序切换到相邻项目。Shift ←、Shift → 横向滚动超出宽度的表格，见[排版内容](images.md#排版内容)。
- Page Up、Page Down 切换页面，没有页面的文件中为滚动一屏。点击缩略图转到对应页面，缩略图栏随之滚动，使当前页可见。
- Ctrl +、Ctrl −、Ctrl 0 分别为放大、缩小、适合窗口。放大与缩小从当前比例起，按 25%、50%、75%、100%、125%、150%、200%、300%、400% 逐级改变。Ctrl 滚轮以光标位置为中心缩放。
- 内容大于显示区域时，滚轮和拖动用于平移，到达页面上下边缘后继续滚动切换页面。内容完整显示时，滚轮直接切换页面。
- 由 Windows 预览程序显示时，按 F6 将焦点移入程序，按 Esc 或 F6 返回，见[预览程序](images.md#预览程序)。
- Enter 打开文件并关闭快速预览。空格键、Esc、`x` 与点击遮罩关闭，焦点回到文件区域中当前显示的项目。视频与音频中，空格键为播放或暂停。焦点位于按钮上时，空格键执行该按钮。
- 文字支持选中，按 Ctrl C 复制。PDF 与文本中按 Ctrl F 查找，查找框的文案为 `preview.findPlaceholder`。
- 多选时按空格键，只在所选项目之间切换，序号的总数为所选数量，关闭后恢复原有的多选。

### 窗口尺寸与语言

- 1280 × 720：对话框 120, 32，1040 × 656；缩略图栏宽 125，缩略图 92 × 61；原型中的页面为 750 × 499。
- 对话框宽度小于 720 时，不显示缩略图栏，保留页码。英文界面的结构与尺寸不变。

## 批量重命名 `batch-rename`

按规则更改多个项目的名称，不使用 AI。选中两个及以上项目后，按 F2（`file.rename`）或选择“批量重命名…”（`menu.context.batchRename`）时显示，代替文件夹的内容区，预览面板的位置改为规则面板。使用 AI 时见 [AI 批量重命名](ai.md#ai-批量重命名-ai-rename)。

- 原型：[中文](../prototypes/batch-rename.html)、[英文](../prototypes/en/batch-rename.html)、[1280 × 720](../prototypes/1280x720/batch-rename.html)
- 参考截图：[浅色](../screenshots/batch-rename.webp)、[深色](../screenshots/batch-rename-dark.webp)
- 功能清单：5.6、5.11、5.21；负责模块：C（执行）、I（界面），AI 部分为 K

### 结构

| 区域 | 位置与尺寸 | 内容 |
|---|---|---|
| 标签栏、侧栏、路径栏 | 与打开前相同 | 当前位置不变 |
| 标题 | 300, 104，高 44 | “批量重命名”（`ai.renameTitle`），`text-size-title` |
| 说明 | 300, 154，高 20 | 所选项目全部为图片时为 `ai.renameDescription`，否则为 `batchRename.description`，`text-size-body`，`text-secondary` |
| 表头 | 300, 196，716 × 31，下沿 1 px `line` | “全选”（`ai.renameSelectAll`），x 300；“原名称”（`ai.renameCurrentName`），x 388；“新名称”（`ai.renameNewName`），x 622。`text-size-caption`，`text-tertiary` |
| 清单行 | 290, 235，736 × 52，圆角 `radius-control`，左右内边距 10，间距 12，行间无间距 | 20 px 复选框；44 × 34 缩略图，圆角 `radius-tag`；原名称 x 388，宽 196，`text-size-label`，`text-tertiary`；14 px `arrow-right`，x 596；新名称 x 622，14 px、字重 500，等宽数字，扩展名为字重 400、`text-tertiary` |
| 规则面板 | 1044, 56，384 × 832 | 外观同[预览面板](../components.md#10-预览面板)，左右内边距 20 |
| 面板标题 | 高 52 | `text-aa` 18，间隔 9 为“批量重命名”，`text-size-heading`，字重 600；右侧为 `x`（`tooltip.closePanel`），28 × 28 |
| 规则标题 | y 116，高 20 | “命名规则”（`ai.renameRules`），14 px、字重 600 |
| 规则卡片 | y 146 起，宽 344，间距 8，`surface-well`，圆角 `radius-preview` | 标题行高 56，左内边距 10，右 6，间距 12：36 × 36 图标底板，圆角 `radius-control`，内为 18 px 图标；名称 14 px、字重 500，间隔 5 为 12 px 的 `caret-up`（已展开）或 `caret-down`（已收起），`text-tertiary`；其下为摘要，`text-size-caption`，`text-tertiary`，单行；28 × 28 的移除按钮（`x` 15，`tooltip.removeRule`）与拖动按钮（`dots-six-vertical` 17，`tooltip.dragToReorder`），间距 12 |
| 规则选项 | 标题行之下，内边距 2、12、12、58，行高 32，行间距 8 | 字段名宽 76，`text-size-caption`，`text-secondary`；间隔 10 为输入框或下拉列表，高 32，`text-size-label`，`surface-content` 底。下拉列表右侧为 14 px `caret-up-down` |
| 添加规则 | 末张卡片下方 8，高 32 | 左侧为 `plus` 15 与“添加规则”（`ai.renameAddRule`），右侧为 `sparkle` 15 与“使用 AI 命名”（`batchRename.useAi`），均为[文字按钮](../components.md#2-按钮)，左右内边距 10，间距 7，`text-size-label` |
| 操作 | y 800，高 36，间距 8 | “应用 10 项更改”（`ai.renameApply`），主要按钮，占用剩余宽度，其后间隔 10 为 Ctrl Enter，`text-size-caption`，不透明度 0.72；“取消”（`common.cancel`），52 宽 |
| 撤销说明 | y 848，高 20 | “应用后可按 Ctrl Z 撤销”（`ai.undoHint`），`text-size-caption`，`text-tertiary`，居中 |

### 数据

| 规则 | 图标与颜色 | 选项 | 摘要 |
|---|---|---|---|
| 替换文字 `batchRename.replace` | `text-aa`，`tag-green` | “查找” `batchRename.find`，“替换为” `batchRename.replaceWith` | `batchRename.replaceSummary` |
| 添加文字 `batchRename.addText` | `cursor-text`，`tag-gray` | “文字” `batchRename.text`，“位置” `batchRename.position` | `batchRename.addTextStart`、`batchRename.addTextEnd` |
| 添加日期 `batchRename.addDate` | `calendar-blank`，`tag-blue` | “格式” `batchRename.format`，“位置” | `batchRename.dateTakenStart`、`batchRename.dateTakenEnd`、`batchRename.dateModifiedStart`、`batchRename.dateModifiedEnd` |
| 添加序号 `batchRename.addNumber` | `hash`，`tag-violet` | “起始序号” `batchRename.numberStart`，“位数” `batchRename.numberDigits`，“位置” | `batchRename.numberSummaryStart`、`batchRename.numberSummaryEnd` |
| 更改大小写 `batchRename.changeCase` | `text-t`，`tag-amber` | “范围” `batchRename.caseTarget`，“大小写” `batchRename.case` | `batchRename.caseNameLower`、`batchRename.caseNameUpper`、`batchRename.caseNameCapitalize`、`batchRename.caseExtensionLower`、`batchRename.caseExtensionUpper` |
| 移除字符 `batchRename.removeChars` | `minus-square`，`tag-rose` | “位置”，“字符数” `batchRename.charCount` | `batchRename.removeCharsStart`、`batchRename.removeCharsEnd` |

- 规则按从上到下的顺序应用，后一条处理前一条的结果。同一类型允许添加多次。除更改大小写外，规则只处理扩展名之前的部分；文件夹没有扩展名。
- “位置”为“名称开头”（`batchRename.nameStart`）或“名称末尾”（`batchRename.nameEnd`），默认为开头。日期和序号与名称之间以 `_` 连接，添加的文字不自动加连接符。
- 替换文字替换全部匹配项，不区分大小写。“查找”为空时该规则不生效。
- 日期格式为 20261018、2026-10-18、261018，默认为第一种。所选项目均为图片时使用拍摄日期，没有拍摄日期的图片使用修改日期；含有其他项目时，全部使用修改日期。
- 序号默认从 1 开始、两位，位数不足时补零，按清单的顺序递增，只计入已勾选的项目。
- “范围”为名称（`column.name`）或扩展名（`batchRename.extension`）。大小写为 `batchRename.lowercase`、`batchRename.uppercase`、`batchRename.capitalize`，扩展名只提供前两项。
- 清单按打开前页面的排序排列。没有缩略图的项目在相同区域内居中显示 22 px 图标。
- 新名称中新增或更改的部分使用 `match` 底、`match-text` 文字，圆角 `radius-marquee`；相邻规则产生的部分分别显示底色。
- “应用 10 项更改”的数量为已勾选且名称有变化的项目。

### 状态

- **打开时：** 全部项目已勾选，只有一条“替换文字”规则。规则不保存到下一次。
- **当前行：** `surface-selected`，原名称与扩展名改为 `text-secondary`，悬停为 `surface-hover`。
- **取消勾选：** 新名称显示原名称，`text-tertiary`，不计入数量与序号。
- **名称无效或重复：** 该行右侧显示 14 px `warning-circle` 与“名称无效”（`batchRename.invalid`）或“名称重复”（`batchRename.duplicate`），`text-size-caption`，`danger`；悬停时显示 `error.nameInvalidChars`、`error.nameReserved`、`error.nameTrailing`、`error.nameEmpty`、`error.nameTooLong` 或 `error.nameExists`。重复以全部更改完成后的名称判断，包括文件夹中未选中的项目，允许两个项目互换名称。所选项目来自多个文件夹时，按各自所在的文件夹判断。存在任一标记时，“应用”不可用。
- **没有变化或没有勾选：** “应用”不可用。
- **AI 功能关闭，或所选项目含有文件夹：** 不显示“使用 AI 命名”。
- **规则卡片：** 点击标题行或在其上按 Enter，展开或收起选项，收起时只显示摘要。面板高度不足以显示全部展开的规则时，只展开正在编辑的规则，其余收起。收起后仍超出时，规则区域在内部滚动，操作与撤销说明固定。

### 操作

- 焦点初始位于首条规则的“查找”。Tab 的顺序为清单、各条规则、“添加规则”与“使用 AI 命名”、“应用”与“取消”。清单、每条规则的标题行与上述每组按钮各为一个停留位置，左右方向键在其中的控件之间移动；规则的输入框与下拉列表单独停留。
- 每次输入立即更新新名称，不设延迟。清单使用虚拟列表，只计算并绘制可见行，标记与数量在后台计算完成后更新。
- “添加规则”以菜单显示 6 种类型，新规则位于末尾并展开，焦点移至首个选项。移除规则不需要确认。拖动按钮调整顺序，键盘为 Alt Shift ↑、Alt Shift ↓，以 `aria.live.reordered` 播报。
- 清单中 ↑、↓ 移动当前行，空格键勾选或取消。新名称只由规则生成，不能逐项编辑。双击缩略图打开快速预览。
- “全选”为文字按钮，点击后勾选全部；已全部勾选时，点击后全部取消。
- “使用 AI 命名”只在所选项目均为文件时显示，打开 [AI 批量重命名](ai.md#ai-批量重命名-ai-rename)，所选项目不变。
- Ctrl Enter 在页面任何位置执行“应用”。在输入框中按 Enter 不应用更改。“取消”、`x` 和 Esc 关闭页面，不更改文件，返回打开前的页面并恢复选择。
- 应用前重新检查全部文件，已移动、删除或更名的文件从清单中移除并更新数量，由用户再次确认。应用后返回打开前的页面，已重命名的项目保持选中，显示 `toast.renamedCount`，含“撤销”（`common.undo`），一次应用作为一次操作撤销。
- 部分项目未能重命名时，其余项目照常更改，返回后选中未更改的项目，通知改为 `batchRename.partialFailed`，同样含“撤销”，撤销只恢复已更改的项目。

### 窗口尺寸与语言

- 1280 × 720：标题 252, 96；说明 y 138；表头 y 172；清单行自 242, 205 起，680 × 46，原名称宽 150，新名称 x 528。规则面板 932, 56，336 × 652；卡片标题行高 52，原型只展开首条规则；操作 y 620，撤销说明 y 668。
- 其他宽度中，规则面板的宽度、收起与显示和 [AI 批量重命名](ai.md#ai-批量重命名-ai-rename)相同：内容宽度小于 480 时，面板改为浮层，按 Alt P 收起或显示。
- 英文界面：“应用”宽 265.5，“取消”宽 70.5，其余位置不变。

## 补充对话框 `dialogs`

规定 8 个较小的对话框。原型为展示页，自左向右、自上而下依次排列；实际使用时在窗口中居中显示，带 `scrim` 遮罩。

- 原型：[中文](../prototypes/dialogs.html)、[英文](../prototypes/en/dialogs.html)
- 参考截图：[浅色](../screenshots/dialogs.webp)、[深色](../screenshots/dialogs-dark.webp)
- 功能清单：1.15、1.19、5.18、5.19、10.13、11.1；负责模块：标签对话框为 I，保存为智能文件夹为 H，清除记录为 J，压缩、解压与密码为 I（执行为 C），添加网络位置为 A（执行为 F）

### 结构

| 对话框 | 尺寸 | 对话框 | 尺寸 |
|---|---|---|---|
| 新建标签 | 480 × 330 | 压缩 | 480 × 407 |
| 合并标签 | 480 × 452，英文 474 | 解压 | 480 × 281 |
| 保存为智能文件夹 | 480 × 352 | 输入密码 | 480 × 245 |
| 清除最近使用的记录 | 500 × 245 | 添加网络位置 | 480 × 360 |

确认对话框宽 500，其余宽 480。共同样式：

- `surface-raised`，`radius-dialog`，`shadow-overlay`。内边距上 26、左右 28，高度由内容决定。
- 标题 `text-size-panel`，行高 28，最多两行。说明上间距 6，14 / 22，`text-secondary`。
- 字段上间距 16；字段名 `text-size-label`，`text-secondary`；间隔 7 为控件，高 36，圆角 `radius-control`，1 px `ring`。[输入框](../components.md#4-文本输入)文字为 `text-size-body`，下拉列表为 `text-size-label`，右侧为 14 px `caret-up-down`。
- 位置框：18 px 文件夹图标、路径（`text-size-body`，截断见 [copy.md 第 6 节](../copy.md#6-长度与截断)）、右侧“更改”（`common.change`，`text-size-label`，`text-secondary`）。整个控件均可点击，打开系统的文件夹选择窗口。
- 复选框行上间距 16，高 20，复选框 20，间距 9，文字 `text-size-body`。相邻复选框行间距 10。
- 按钮区：这些对话框含表单，内边距为上 22、左右 28、下 24。按钮高 36，间距 10，左侧为“取消”（`common.cancel`，56 宽），右侧为主要按钮（60 宽，随文字增宽）。

默认焦点位于首个输入框，没有输入框时位于主要按钮。Enter、Esc、遮罩与错误提示的规则见[按钮](../components.md#2-按钮)、[文本输入](../components.md#4-文本输入)和[对话框](../components.md#14-对话框)。

### 新建标签

由“新建标签”（`tag.new`）打开，该命令位于标签管理页面和侧栏“标签”标题的右键菜单。标签菜单中的“新建标签“{name}””（`tag.create`）直接新建，不显示此对话框。

| 字段 | 内容 |
|---|---|
| 标题 | “新建标签”（`tag.new`） |
| “名称”（`column.name`） | 输入框，默认为空，占位文字为 `tag.namePlaceholder`，最多 32 个字符 |
| “颜色”（`tag.color`） | 6 个 28 px 圆形按钮，间距 14，顺序与当前项样式同[标签管理](#标签管理-tags)。默认为使用次数最少的颜色 |
| “在侧栏中显示”（`tag.showInSidebar`） | 复选框，默认选中 |
| 主要按钮 | “新建”（`common.create`） |

- 名称首尾的空格在保存时移除。名称为空时主要按钮不可用；与现有标签重复时显示 `tag.nameExists`，主要按钮不可用。
- 颜色为一个 Tab 停留位置，左右方向键切换，无障碍名称为 `tag.colorAmber` 等。

### 合并标签

由标签管理的“合并到…”（`tag.mergeShort`）或菜单中的 `tag.merge` 打开。

- 标题为“合并“重要””（`tag.mergeTitle`），说明为 `tag.mergeDescription`，主要按钮为“合并”（`tag.mergeConfirm`）。
- 标签列表上间距 14，左右各向外延伸 14，每行 452 × 44，行间距 2，圆角 `radius-image`，内边距 14，间距 12：20 px 单选按钮（`radio-button` 或 `circle`）、9 px 圆点、名称（14 px、字重 500）、右侧项目数（`tag.usage`，`text-size-caption`，`text-tertiary`）。选中行为 `accent-soft` 底与 1.5 px `accent` 描边，数量为 `text-secondary`。
- 列出除当前标签以外的全部标签，顺序与标签管理相同，默认选中第一项。最多显示 6 行，超出时在列表内滚动。上下方向键切换选择，输入文字定位到名称匹配的标签，支持拼音首字母。
- 已有目标标签的项目不重复添加。颜色、名称、侧栏显示与顺序以目标标签为准。完成后的通知与撤销见[标签管理](#标签管理-tags)。

### 保存为智能文件夹

由“保存为智能文件夹…”（`search.saveSmartFolder`）打开，该命令位于 [AI 搜索](ai.md#ai-搜索-ai-search)和普通搜索的[结果标签页](search.md#结果标签页)。

- 标题为“保存为智能文件夹”（`search.saveTitle`），说明为 `search.saveDescription`，主要按钮为“保存”（`common.save`）。
- “名称”（`column.name`）在 AI 搜索中默认为标签页名称，在普通搜索中默认为搜索内容，没有搜索内容时为首个条件的名称。打开时全选。名称为空时主要按钮不可用，与现有智能文件夹重复时显示 `error.nameExists`。
- “条件”（`search.saveConditions`）以[筛选条件](../components.md#21-筛选条件)的样式列出，高 28，间距 6，自动换行，只读，不带移除按钮。图标为搜索内容 `magnifying-glass`、类型 `file`、修改日期 `calendar-blank`、大小 `database`、标签 `tag`、内容 `text-aa`、范围 `folder-simple`，大小与内容只来自 AI 搜索。保存时须包括全部条件；含内容条件时，同时保存描述。
- “固定到侧栏”（`search.savePin`）默认选中，保存后加入侧栏“智能文件夹”（`nav.smartFolders`）分组的末尾。取消选中时，只在指令栏中按名称找到。
- 完成后显示 `toast.smartFolderSaved`。打开智能文件夹时重新执行搜索，相对日期按打开当日计算；含内容条件时由 AI 执行，见[含内容条件的智能文件夹](search.md#含内容条件的智能文件夹)。

### 清除最近使用的记录

由最近使用页面的“清除列表…”（`recent.clear`）打开。

- 标题为 `recent.clearTitle`，说明为 `recent.clearDescription`，主要按钮为“清除”（`recent.clearConfirm`）。
- “时间范围”（`recent.clearRange`）为下拉列表，依次为“全部”（`common.all`，默认）、“过去 1 小时”（`recent.clearLastHour`）、“今天”（`filter.dateToday`）、“过去 7 天”（`filter.dateLast7Days`）。按使用时间清除所选范围内的文件与文件夹记录，范围自当前时刻向前计算，“今天”自当日零时起。
- 时间范围以 `library.clearRecent` 的 `sinceMs` 指定，选择“全部”时省略。该命令同时移除“常用文件夹”和最近使用的目标中的相应记录。
- 清除后立即更新列表和主页，不能撤销，不显示通知。

### 压缩

由指令栏的“其他格式…”（`archive.otherFormats`）打开。右键菜单与预览面板中的“压缩为 ZIP 文件”（`menu.context.compress`）直接压缩，不显示此对话框。

| 字段 | 内容 |
|---|---|
| 标题 | “压缩 3 个项目”（`archive.compressCount`），单个项目为 `archive.compressOne` |
| “文件名”（`archive.compressFileName`） | 输入框，310 宽，不含扩展名。默认为单个项目的名称；多个项目时为所在文件夹的名称。间隔 10 为格式下拉列表，104 宽，无障碍名称为 `archive.format`，选项为 ZIP、7z、TAR，默认 ZIP |
| “压缩级别”（`archive.level`） | [分段控件](../components.md#3-选择控件)，占满宽度，剩余宽度平均分配给各段，中文依次宽 101.3、101.3、101.3、114.3：`archive.levelFast`、`archive.levelNormal`（默认）、`archive.levelSmall`、`archive.levelStore` |
| “保存位置”（`archive.destination`） | 位置框，默认为所选项目所在的文件夹 |
| “设置密码”（`archive.compressEncrypt`） | 复选框，默认未选。选中后，其下间隔 10 显示密码输入框，样式同[输入密码](#输入密码)，焦点移至其中，对话框高度增加 46 |
| 底部左侧 | “原始大小 1.6 GB”（`archive.originalSize`），`text-size-label`，`text-tertiary`，计算完成前不显示 |
| 主要按钮 | “压缩”（`archive.compressStart`） |

- 格式为 TAR 时，压缩级别固定为“仅打包”，“设置密码”不可用。
- 文件名无效时显示对应的 `error.name*` 提示。目标位置已有同名文件时，自动命名为“名称 (2)”并保留所选格式的扩展名。已选中“设置密码”而密码为空时，主要按钮不可用。
- 开始后关闭对话框，进度见[传输](operations.md#传输-transfers)，完成后显示 `toast.compressed`，含撤销。

### 解压

由压缩文件的“解压到…”（`menu.context.extractTo`、`preview.extractTo`）打开。“解压到此处”（`menu.context.extractHere`）直接解压，规则见[右键菜单](operations.md#右键菜单-context-menu)。

- 标题为“解压“印刷素材.zip””（`archive.extractTitle`），说明为 `archive.extractSummary`，读取目录完成前以占位代替。主要按钮为“解压”（`archive.extractStart`）。
- “解压到”（`archive.extractDestination`）为位置框，默认为压缩文件所在文件夹中与其同名的子文件夹，不存在时在开始解压时创建。
- “完成后打开文件夹”（`archive.extractOpenWhenDone`）默认选中。
- 目标磁盘空间不足时，说明下方显示 `error.diskFull`，主要按钮不可用。
- 压缩文件受密码保护时，点击“解压”后关闭此对话框并显示[输入密码](#输入密码)。存在同名文件时使用[同名文件](operations.md#同名文件-conflict)对话框。完成后显示 `toast.extracted`，含撤销；文件损坏时显示 `error.archiveCorrupted` 或 `error.archivePartial`。

### 输入密码

浏览或解压受密码保护的压缩文件时出现。

- 标题为 `archive.passwordTitle`，说明为 `archive.passwordDescription`，主要按钮为“确定”（`archive.passwordConfirm`），密码为空时不可用。
- “密码”（`archive.passwordLabel`）为输入框，内容以圆点显示。右侧内边距 4，内为 28 × 28 的 `eye` 按钮（`archive.passwordShow`），显示密码后改为 `eye-slash` 与 `archive.passwordHide`，焦点保持在输入框。
- 验证超过 300 ms 时，主要按钮显示进度环，输入框为只读。密码不正确时，对话框保持打开，输入框下方显示 `error.archivePasswordWrong`，全选已输入的内容；修改后提示消失。
- 密码只在当前标签页浏览该文件期间保留在内存中，不写入设置、日志和操作记录。

### 添加网络位置

由侧栏“位置”（`nav.locations`）标题的 `link-simple` 按钮或“添加网络位置…”（`nav.addLocation`）打开。原型为已选择 Z: 的状态。

| 字段 | 内容 |
|---|---|
| 标题 | “添加网络位置”（`networkLocation.title`） |
| “网络路径”（`networkLocation.path`） | 输入框，占用剩余宽度，占位文字为 `networkLocation.pathPlaceholder`。间隔 10 为“浏览…”（`networkLocation.browse`），次要按钮，68.8 × 36，打开系统的网络文件夹选择窗口 |
| “映射为驱动器”（`networkLocation.mapAs`） | 下拉列表，首项为“不映射”（`networkLocation.mapNone`，默认），其后为未使用的驱动器号，自 Z: 起倒序 |
| “登录时重新连接”（`networkLocation.reconnect`） | 复选框，选择驱动器号后默认选中，选择“不映射”时不可用 |
| “使用其他账户登录”（`networkLocation.differentAccount`） | 复选框，默认未选。选中时，点击“添加”后由 Windows 的凭据窗口接收用户名和密码，本应用不接收、不保存 |
| 主要按钮 | “添加”（`common.add`），网络路径为空时不可用 |

- 路径不符合占位文字的形式时，失去焦点后在输入框下方显示 `networkLocation.pathInvalid`，主要按钮不可用。
- 没有未使用的驱动器号时，下拉列表只有“不映射”，其下显示 `networkLocation.noLetters`，`text-size-label`，`text-tertiary`，不影响添加。
- 连接期间，主要按钮显示进度环，字段不可更改，“取消”停止连接。失败时对话框保持打开，按钮区上方显示 `error.networkUnreachable` 或 `error.networkCredentials`，样式为列表内部的[横幅](../components.md#22-选项卡横幅与设置行)。
- 成功后关闭对话框，该位置显示在侧栏“位置”分组中，在当前标签页中打开，并显示 `toast.driveConnected`。

### 窗口尺寸与语言

- 对话框的宽度不随窗口与语言改变。可用高度不足时，标题与按钮区固定，中间部分滚动，见[浮层尺寸](../layout.md#6-浮层尺寸)。
- 英文界面：合并标签的说明为两行，“取消”宽 74.5，“浏览…”宽 90.7。压缩级别各段依次宽 82.5、100.1、90.3、145.2。
