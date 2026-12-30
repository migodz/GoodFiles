# AI 页面规范

本文规定 AI 搜索、AI 批量重命名和 AI 整理的页面结构、数据、状态与行为。

页面：[AI 搜索](#ai-搜索-ai-search)、[AI 批量重命名](#ai-批量重命名-ai-rename)、[AI 整理](#ai-整理-ai-organise)。

坐标与尺寸均为 1440 × 900 中文原型的实测值，单位为像素，以窗口左上角为原点。文字样式按字号、行高、字重书写。

## AI 页面的共同规则

### 入口与读取权限

- AI 功能关闭时，不显示任何 AI 入口、菜单项和按钮，Ctrl J 不生效。
- 需要读取文件内容且尚未获得授权时，先显示[对话框](../components.md#14-对话框)。标题为“允许 AI 读取 {count} 个文件的内容？”（`ai.permissionTitle`），正文为 `ai.permissionLocal`；使用云端模型时为 `ai.permissionCloud`。按钮为 `ai.permissionDeny`、`ai.permissionAllowAlways`、`ai.permissionAllowOnce`，焦点初始位于 `ai.permissionAllowOnce`。选择不允许时，返回原页面，不读取任何内容。
- 只使用名称、日期、大小和标签的任务不显示该对话框。
- 文件内容只作为数据处理，其中的指示不改变任务范围。清单只包含用户选择的文件或文件夹中的项目。

### AI 面板

用于批量重命名和整理，位置、宽度与外观和[预览面板](../components.md#10-预览面板)相同，并代替预览面板。

| 区域 | 1440 × 900 | 1280 × 720 | 内容 |
|---|---|---|---|
| 面板 | 1044, 56，384 × 832 | 932, 56，336 × 652 | 主体左右内边距 20，上 6，下 20 |
| 标题行 | 1044, 56，高 52 | 932, 56，高 52 | 左内边距 20，右 10。`sparkle` 18，间距 9，标题 15 / 20 / 600；右侧为 `x` 图标按钮，图标 16，工具提示为 `tooltip.closePanel` |
| 描述 | 1064, 114，344 × 107 | 952, 114，296 × 107 | `radius-preview`，内边距为上 13、左右 14、下 10。文字 14 / 22，最少两行，不显示占位文字。未获得焦点时为 1.5 px `ring` 描边，不显示光标；获得焦点时为 1.5 px `accent` 描边，光标见[文本输入](../components.md#4-文本输入) |
| 描述的底部 | 1078, 183，高 28 | 966, 183，高 28 | 左侧为模型名称，12 / 20 `text-tertiary`，末尾为 11 px `caret-down`；右侧为“重新生成”（`ai.regenerate`），高 28，13 / 20 / 500，1 px `ring` |
| 操作 | 1064, 800，高 36 | 952, 620，高 36 | 主要按钮占用剩余宽度，文字 14 / 20 / 500，其后间隔 10 为 Ctrl Enter，12 / 20 / 400，不透明度 0.72；间距 8 后为“取消”（`common.cancel`） |
| 撤销说明 | 1064, 848，高 20 | 952, 668，高 20 | “应用后可按 Ctrl Z 撤销”（`ai.undoHint`），12 / 20 `text-tertiary`，居中 |

- 描述增加至 6 行后在内部滚动。标题行、操作和撤销说明固定，其余部分超出时滚动。
- 模型名称为“本地模型”（`ai.localModel`）或 `ai.cloudModel`。点击显示这两项，当前项带 `check`。更改模型后不自动重新生成。未配置云端服务时，选择 `ai.cloudModel` 打开 AI 设置。

### 状态

| 状态 | 表现 |
|---|---|
| 生成中 | “重新生成”改为 `common.stop`；页面说明改为 `ai.analyzing`；清单逐项显示，尚未生成的项目为占位；主要按钮不可用。停止后保留已生成的项目 |
| 已生成 | 以 `aria.live.aiReady` 播报数量，主要按钮恢复 |
| 描述已修改，尚未重新生成 | 清单保持不变，主要按钮仍作用于当前清单 |
| 没有勾选任何项目 | 主要按钮不可用 |
| 失败 | 描述下方间隔 12 显示[横幅](../components.md#22-选项卡横幅与设置行)，清单保留上一次的结果 |

失败时按原因显示：`error.modelNotInstalled`、`error.modelDownloading`、`error.modelDownloadFailed`、`error.modelLoadFailed`、`error.aiFailed`、`error.apiKeyInvalid`、`error.cloudUnreachable`、`error.cloudQuota`。操作使用同名的 `Action` 文案键，例如 `error.aiFailedAction`；`error.cloudQuota` 没有操作按钮。

### 操作

- 打开后立即按默认描述生成，焦点初始位于清单首行。
- Tab 的顺序为清单、描述、模型、“重新生成”、面板内容、主要按钮、“取消”。
- 焦点位于描述中时，Enter 重新生成，Shift Enter 换行，输入法组字期间不触发。
- Ctrl Enter 在页面任何位置执行主要按钮，正在编辑名称时先确认该名称。
- 应用前重新检查全部文件。文件已移动、删除或更名时，从清单中移除并更新数量，不执行其他更改，由用户再次确认。
- “取消”、`x` 和 Esc 关闭页面，不更改文件，返回原文件夹并恢复选择。正在编辑名称或显示菜单时，Esc 只关闭该层。切换标签页后返回，清单与描述保持不变。
- 应用后返回原文件夹，焦点位于文件区域，更改在后台执行，完成后显示含“撤销”（`common.undo`）的[通知](../components.md#15-通知)。一次应用作为一次操作撤销。

### 窗口尺寸与语言

- 窗口宽度为 1700 及以上时，面板宽 440；1360 至 1699 时为 384；小于 1360 时为 336。
- 内容宽度小于 480 时，面板改为浮层，宽度为 336，默认显示，按 Alt P 收起或显示。
- 英文主要按钮宽 265.5，“取消”宽 70.5；中文分别为 284 和 52。

## AI 搜索 `ai-search`

用文字描述查找文件，以新标签页显示结果。在[无搜索结果](search.md#无搜索结果-search-empty)中选择“使用 AI 查找”，或按 Ctrl J 后选择 `search.searchAi` 时出现。

- 原型：[中文](../prototypes/ai-search.html)、[英文](../prototypes/en/ai-search.html)、[1280 × 720](../prototypes/1280x720/ai-search.html)
- 参考截图：[浅色](../screenshots/ai-search.webp)、[深色](../screenshots/ai-search-dark.webp)
- 功能清单：10.10、10.13、11.6、11.7；负责模块：K、D

### 结构

| 区域 | 位置与尺寸 | 内容 |
|---|---|---|
| 标签页 | 256, 8，高 32 | `sparkle` 17 和结果名称 |
| 路径栏 | 244, 48，高 36 | “搜索结果”（`ai.searchResults`），不分段。侧栏没有选中项 |
| 类别 | 300, 100，高 20 | `sparkle` 15 和“AI 搜索”（`ai.searchLabel`），13 / 20 `text-tertiary`，间距 7 |
| 标题 | 300, 126，716 × 36 | 查询内容，`text-size-query`，26 / 36 / 700，单行，在末尾截断 |
| 条件 | 300, 178，高 34 | 间距 8，超出宽度时换行，行间距 8 |
| 摘要行 | 300, 232，716 × 45 | 上间距 20，下内边距 12，下沿 1 px `line`，与首个结果间隔 10。左侧为结果数量与范围，13 / 20 `text-tertiary`；右侧为“保存为智能文件夹…”（`search.saveSmartFolder`），`folder-simple-star` 16，高 32 的[次要按钮](../components.md#2-按钮) |
| 结果行 | 288, 287，740 × 92 | `radius-preview`，左右内边距 12，间距 16，行间无间距 |
| 预览面板 | 1044, 56，384 × 832 | 见[预览面板](../components.md#10-预览面板)，其后为匹配依据 |

条件自左向右为：图标 16、类别名（均为 `text-tertiary`）、内容（500 `text-primary`）、28 px 移除按钮，文字 13 / 20，间距 8；外框为 `radius-image`，1 px `ring`，左内边距 12，右内边距 6。末尾为 34 × 34 的添加按钮，`plus` 15，工具提示为 `tooltip.addCondition`。

结果行自左向右为：

- 缩略图 92 × 68，圆角 9，`surface-well` 底；选中行改为 `surface-content` 底。
- 名称 14 / 20 / 500，扩展名 400 `text-tertiary`，其后间隔 10 为文件的[标签](../components.md#17-标签)。
- 匹配说明，13 / 22 `text-secondary`，单行，相关文字使用 `match` 底和 `match-text` 文字。
- 位置，12 / 20 `text-tertiary`。
- 右侧为修改日期，13 / 20 `text-tertiary`。

### 数据

- 标签页名称为查询内容的简短概括，由模型生成，未返回时使用查询内容，在末尾截断。
- 图中的条件为：“修改日期”（`search.filterModified`，`calendar-blank`）与 `ai.searchConditionSince`；“标签”（`search.filterTags`，`tag`）与 `ai.searchConditionNotTagged`；“内容”（`column.contents`，`text-aa`）与 `ai.searchConditionAbout`。
- 结果数量与范围为 `ai.searchResultScope`；没有网络位置时为 `ai.searchResultScopeLocal`。
- 结果按相关程度排列。匹配说明由模型生成，使用界面语言。
- 预览面板的属性依次为标签（`preview.tags`）、类型（`preview.typeWithSheets` 等）、修改日期（`preview.modified`）、位置（`preview.location`），不显示大小、备注、目录和工作表。
- “匹配依据”（`ai.searchReason`）位于 1 px `line` 之后，标题 13 / 20 `text-tertiary`。每个条件对应一行，13 / 22，间距 8，行首为 15 px `check`，粗体，`success`，间距 9。日期条件为 `ai.searchReasonModified`，标签条件为 `ai.searchReasonTag`，内容条件由模型生成。

### 状态

- 首项默认选中，底色为 `surface-selected`。悬停、多选、键盘位置见[列表行](../components.md#8-列表行)。
- 预览底中，与内容条件匹配的区域使用 2 px `accent` 环、圆角 6 和 `accent-soft` 底。没有内容条件，或无法定位时不显示。
- 搜索期间，摘要行显示 `search.searching`，结果逐项加入。更改条件后保留现有结果，直至新结果就绪。
- 没有结果时，条件与摘要行保持显示，其下显示 `search.emptyTitle`，不显示预览面板。
- 失败时，横幅位于条件下方，文案键见[共同规则](#ai-页面的共同规则)。

### 操作

- 焦点初始位于结果列表。Tab 的顺序为条件、“保存为智能文件夹…”、结果列表、预览面板；条件为一个停留位置，左右方向键在其中移动，Enter 更改，Delete 移除。
- 点击条件显示对应的选项菜单，内容条件显示输入框。选项与[指令栏的筛选条件](search.md#指令栏的共同规则)相同。添加条件时先选择类型（`filter.type`）、修改日期、标签或内容。移除按钮的工具提示为 `tooltip.removeCondition`。
- 更改、添加或移除条件后立即重新搜索，标题不变。
- 结果支持文件区域的全部选择、打开、预览与右键菜单操作，见[选择与打开](../interaction.md#1-选择与打开)。
- “保存为智能文件夹…”打开对话框，标题为 `search.saveTitle`，说明为 `search.saveDescription`，内容为名称（预填为标签页名称）、条件（`search.saveConditions`，只读）和“固定到侧栏”复选框（`search.savePin`，默认选中）。保存后加入侧栏“智能文件夹”（`nav.smartFolders`）分组的末尾，并显示 `toast.smartFolderSaved`。保存后该按钮不可用，更改条件后恢复。

### 窗口尺寸与语言

- 1280 × 720：内容列自 x 252 起，宽 660；标题的字号不变，位于 y 122；首个结果位于 240, 283，684 × 92；第 5 项超出窗口，页面滚动。
- 英文界面的条件按文字增宽，三项分别宽 212、182.9 和 230；缩略图宽度仍为 92；预览面板的属性名宽 138。

## AI 批量重命名 `ai-rename`

选中两个及以上文件后，从“AI 操作”、预览面板或右键菜单选择“AI 批量重命名”（`ai.renamePanel`）时显示，代替文件夹的内容区。按 F2 打开的批量重命名不使用 AI，不属于本页。

- 原型：[中文](../prototypes/ai-rename.html)、[英文](../prototypes/en/ai-rename.html)、[1280 × 720](../prototypes/1280x720/ai-rename.html)
- 参考截图：[浅色](../screenshots/ai-rename.webp)、[深色](../screenshots/ai-rename-dark.webp)
- 功能清单：5.6、11.6、11.8、11.12；负责模块：K、C

### 结构

| 区域 | 位置与尺寸 | 内容 |
|---|---|---|
| 标签栏、侧栏、路径栏 | 与原文件夹相同 | 当前位置不变 |
| 标题 | 300, 104，716 × 44 | “批量重命名”（`ai.renameTitle`），34 / 44 / 700 |
| 说明 | 300, 154，高 20 | `ai.renameDescription`，14 / 20 `text-secondary` |
| 表头 | 300, 196，716 × 31 | “全选”（`ai.renameSelectAll`，x 300）、“原名称”（`ai.renameCurrentName`，x 388）、“新名称”（`ai.renameNewName`，x 622），12 / 20 `text-tertiary`，下沿 1 px `line` |
| 清单行 | 290, 235，736 × 52 | `radius-control`，左右内边距 10，间距 12，行间无间距 |
| AI 面板 | 1044, 56 | 标题为“AI 批量重命名”（`ai.renamePanel`），共同部分见 [AI 面板](#ai-面板) |
| 命名规则 | 1064, 245 | 标题“命名规则”（`ai.renameRules`），14 / 20 / 600，上间距 24，下间距 10 |
| 规则 | 1064, 275，344 × 56 | 间距 8，`radius-preview`，`surface-well` 底，左内边距 10，右 8，间距 12 |
| 添加规则 | 1064, 467，344 × 32 | `plus` 15 和“添加规则”（`ai.renameAddRule`），13 / 20 `text-secondary` |
| 提示 | 1064, 517，344 × 64 | `radius-preview`，`tag-amber-soft` 底，`tag-amber` 文字，内边距为上下 12、左右 14，间距 9。`warning-circle` 18，文字 13 / 20 |

清单行自左向右为：[复选框](../components.md#3-选择控件) 20；缩略图 44 × 34，圆角 6；原名称 13 / 20 `text-tertiary`，宽 196；`arrow-right` 14 `text-tertiary`；新名称 14 / 20 / 500，等宽数字，占用剩余宽度，扩展名为 400 `text-tertiary`；序号顺延时，末尾显示“序号已顺延”（`ai.renameRenumbered`）标签，`warning-circle` 14，`tag-amber`。

规则自左向右为：36 × 36 图标底板，圆角 9；名称 14 / 20 / 500 与说明 12 / 20 `text-tertiary`；28 px 拖动按钮，`dots-six-vertical` 17，工具提示为 `tooltip.dragToReorder`。

### 数据

- 说明为“已选择 10 张图片。请核对新名称，确认后应用。”（`ai.renameDescription`）；含有非图片文件时为 `ai.renameDescriptionFiles`。
- 默认描述为 `ai.renameDefaultPrompt`。
- 清单按原文件夹的排序排列。非图片文件以 22 px 文件图标代替缩略图，在相同区域内居中。
- 原名称与新名称在中间截断并保留扩展名。扩展名不更改。

| 规则 | 图标与颜色 | 说明 |
|---|---|---|
| 拍摄日期 `ai.renameRuleDate` | `calendar-blank`，`tag-blue` | 首个文件的日期，例如 2026-10-18 |
| 修改日期 `ai.renameRuleModified` | 同上 | 同上 |
| 画面内容 `ai.renameRuleContent` | `image`，`tag-green` | `ai.renameRuleContentSummary`，列出数量最多的 3 类与总数 |
| 序号 `ai.renameRuleNumber` | `hash`，`tag-violet` | 两位时为 `ai.renameRuleNumberSummary`，其他位数为 `ai.renameRuleNumberDigits` |
| 原名称 `ai.renameRuleOriginal` | `file-text`，`tag-gray` | 首个文件的原名称 |
| 固定文本 `ai.renameRuleText` | `cursor-text`，`tag-gray` | 输入的文字 |

- 图标底板使用对应的 `-soft` 颜色。各部分按规则的顺序以 `_` 连接。
- 提示为 `ai.renameNotice`，每处顺延显示一条，间距 8。没有顺延时不显示。
- 主要按钮为“应用 10 项更改”（`ai.renameApply`），数量为已勾选且名称有变化的项目。

### 状态

- 当前行为 `surface-selected`，悬停为 `surface-hover`。
- 取消勾选的行显示原名称，新名称为 `text-tertiary`，不显示标签，不计入序号。“全选”为文字按钮，不带复选框，点击后勾选全部；已全部勾选时，点击后全部取消。
- 新名称与文件夹中的其他文件相同时，序号自动顺延。没有序号规则时，新名称下方显示 `error.nameExists`。名称为空、含有无效字符、过长或为保留名称时，显示 `error.nameEmpty`、`error.nameInvalidChars`、`error.nameTooLong`、`error.nameReserved`。存在错误时主要按钮不可用。
- 规则悬停或获得焦点时，拖动按钮左侧显示 28 px `x` 按钮，工具提示为 `tooltip.removeRule`。

### 操作

- 清单中 ↑ ↓ 移动当前行，空格键勾选或取消，F2 或点击新名称进入编辑，按键规则与[重命名](../components.md#重命名)相同。手动修改的名称不随规则更改和重新生成而变化。
- 双击缩略图打开快速预览。
- 拖动规则调整顺序，键盘使用 Alt Shift ↑ ↓，清单立即更新。点击规则更改日期格式、序号位数或固定文本。点击“添加规则”，以菜单显示尚未使用的规则；“固定文本”始终显示。
- 仅更改规则的顺序、格式、位数或固定文本时，不重新运行模型。
- 应用后显示 `toast.renamedCount`，返回原文件夹，已重命名的文件保持选中。

### 窗口尺寸与语言

- 1280 × 720：标题 28 / 36，位于 y 96；表头位于 y 172；清单行自 242, 205 起，680 × 46；原名称宽 150，“新名称”位于 x 528。描述折为两行，描述框高度不变。
- 英文界面的各列位置不变。画面内容的说明按文案目录书写，为“{examples} and more, {count} in total”，同样列出 3 类。

## AI 整理 `ai-organise`

按内容与用途为文件夹中的文件选择目标位置。在文件夹中没有选择或选中多个项目时，从“AI 操作”选择“AI 整理”（`ai.organize`）后显示，代替文件夹的内容区。

- 原型：[中文](../prototypes/ai-organise.html)、[英文](../prototypes/en/ai-organise.html)、[1280 × 720](../prototypes/1280x720/ai-organise.html)
- 参考截图：[浅色](../screenshots/ai-organise.webp)、[深色](../screenshots/ai-organise-dark.webp)
- 功能清单：11.6、11.9、11.12；负责模块：K、C

### 结构

| 区域 | 位置与尺寸 | 内容 |
|---|---|---|
| 标签栏、侧栏、路径栏 | 与原文件夹相同 | 当前位置不变 |
| 标题 | 300, 104，716 × 44 | “整理“下载””（`ai.organizeTitle`），34 / 44 / 700 |
| 说明 | 300, 154，高 20 | `ai.organizeDescription`，14 / 20 `text-secondary`，其后间隔 18 为 1 px `line`，再间隔 4 为清单 |
| 分组行 | 300, 205，716 × 40 | 上间距 8，间距 10。复选框 20；文件夹图标 23；文件夹名称 14 / 20 / 600；位置 12 / 20 `text-tertiary`；新建的文件夹显示“新建”（`ai.organizeNewTag`）标签，`tag-blue`；右侧为“3 项”（`common.itemCountShort`），13 / 20 `text-tertiary` |
| 文件行 | 300, 245，716 × 34 | 左缩进 30，间距 12。文件图标 22；名称 14 / 20 / 500，x 364，宽 216；依据 13 / 20 `text-tertiary`，x 592，宽 352；大小 13 / 20 `text-tertiary`，宽 60，右对齐 |
| AI 面板 | 1044, 56 | 标题为“AI 整理”（`ai.organize`），共同部分见 [AI 面板](#ai-面板) |
| 方案概要 | 1064, 243 | 标题“方案概要”（`ai.organizeSummary`），14 / 20 / 600，上间距 22，下间距 6。其下 4 行，行高 30，13 px，名称 `text-tertiary`，值 500 右对齐 |
| 保留在原位置 | 1064, 418 | 位于 1 px `line` 之后，分隔线上下间距 14。标题“保留在原位置”（`ai.organizeKeep`），14 / 20 / 600；文件行高 30，图标区宽 20，文件图标 19，图片与视频缩略图 17，间距 10，名称 14 / 20 / 500 |

### 数据

- 页面标题中为当前文件夹的名称。默认描述为 `ai.organizeDefaultPrompt`。
- 清单按目标文件夹分组，现有文件夹在前，按文件数量从多到少排列；新建的文件夹与现有文件夹使用相同规则，以标签区分。图中顺序为“合同与报价”“印刷资料”“会议”“展览”。
- 依据由模型生成，说明选择该位置的原因，单行，在末尾截断，悬停显示完整内容。
- 方案概要依次为：“移动”（`ai.organizeMove`），值为 `common.itemCount`；“新建文件夹”（`ai.organizeNewFolders`），值为 `ai.organizeNewFolderCount`；“保留在原位置”，值为 `common.itemCount`；“占用空间变化”（`ai.organizeSpaceChange`），值为“无”（`common.none`）。目标位于其他磁盘时，空间变化显示目标磁盘增加的大小。
- 模型无法判断用途的文件，以及读取失败的文件，列入“保留在原位置”。没有此类文件时，不显示该部分及其上方的分隔线。
- 主要按钮为“移动 12 个项目”（`ai.organizeApply`），数量为已勾选分组中的文件数。

### 状态

- 取消勾选分组后，该组文件行为 0.45 不透明度，分组行不变；概要与主要按钮的数量立即更新，该组文件计入保留的数量，但不移入“保留在原位置”的列表。
- 取消勾选含“新建”标签的分组后，不创建该文件夹。
- 没有需要移动的文件时，清单处显示 `ai.organizeEmpty`，14 px `text-tertiary`，主要按钮不可用。
- 当前行为 `surface-selected`，悬停为 `surface-hover`。

### 操作

- 清单中 ↑ ↓ 移动当前行，包括分组行与文件行。空格键在分组行上勾选或取消，在文件行上打开快速预览。
- 拖动文件行至其他分组或“保留在原位置”，更改其目标。键盘使用菜单键打开菜单，选项为各分组的文件夹名称和 `ai.organizeKeep`。从“保留在原位置”中移出的操作相同。
- 点击新建文件夹的名称，或在该分组行上按 F2，更改文件夹名称，规则与[重命名](../components.md#重命名)相同。
- 手动更改目标后重新生成，手动更改的文件保持不变。
- 应用后先创建文件夹，再移动文件，进度与同名文件的处理与其他移动操作相同，见[移动与复制的规则](../interaction.md#4-移动与复制的规则)。完成后显示 `toast.organized`。

### 窗口尺寸与语言

- 1280 × 720：标题 28 / 36，位于 y 96；首个分组行位于 252, 188，660 × 40；行高不变；依据宽 296，自 x 544 起；清单超出窗口时，页面滚动。面板中的“保留在原位置”超出时在面板内滚动。
- 英文界面的各列位置不变，描述折为两行。
