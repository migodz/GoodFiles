# AI 页面规范

本文规定 AI 搜索、AI 批量重命名、AI 整理、其他 AI 命令以及 AI 与 MCP 对话框的结构、数据、状态与行为。

页面：[AI 搜索](#ai-搜索-ai-search)、[AI 批量重命名](#ai-批量重命名-ai-rename)、[AI 整理](#ai-整理-ai-organise)、[其他 AI 命令](#其他-ai-命令)、[AI 与 MCP 对话框](#ai-与-mcp-对话框-ai-dialogs)。

共同规则：[AI 操作菜单](#ai-操作菜单)、[读取权限](#读取权限)、[AI 面板](#ai-面板)。

坐标与尺寸均为 1440 × 900 中文原型的实测值，单位为像素，以窗口左上角为原点。文字样式按字号、行高、字重书写。

## AI 页面的共同规则

### AI 操作菜单

AI 功能关闭时，不显示任何 AI 入口、菜单项和按钮，Ctrl J 不生效。[含内容条件的智能文件夹](search.md#含内容条件的智能文件夹)中的“打开 AI 设置”除外。

点击“AI 操作”按钮（`toolbar.aiActions`）或按 Ctrl J 打开菜单，内容由当前选择决定：

| 选择 | 菜单项，自上而下 |
|---|---|
| 没有选择 | “AI 整理”（`ai.organize`，当前文件夹）、“使用 AI 查找”（`search.searchAi`）、“描述其他操作…”（`ai.custom`） |
| 一个可提取文字的文档 | “生成摘要”（`ai.summarize`）、“翻译文档”（`ai.translate`）、“提取表格”（`ai.extractTables`）、“建议名称”（`ai.suggestNames`）、“查找相似文件”（`ai.findSimilar`）、“描述其他操作…” |
| 一个其他文件 | “建议名称”、“查找相似文件”、“描述其他操作…” |
| 多个文件 | “AI 批量重命名”（`ai.renamePanel`）、“AI 整理”（位于同一文件夹时）、“描述其他操作…” |
| 一个文件夹 | “AI 整理”（所选文件夹）、“描述其他操作…” |
| 含有文件夹的多个项目 | “AI 整理”（位于同一文件夹时）、“描述其他操作…” |

- “描述其他操作…”之前为分隔线。图标依次为：`text-align-left`（生成摘要）、`translate`（翻译文档）、`table`（提取表格）、`text-aa`（建议名称）、`files`（查找相似文件）、`chat-circle-text`（描述其他操作），其余为 `sparkle`。菜单项均不显示快捷键。样式见[菜单](../components.md#13-菜单)。
- 主页、最近使用、标签、搜索结果和回收站等页面没有当前文件夹，没有选择时不显示“AI 整理”。所选项目不在同一文件夹时，同样不显示，由“描述其他操作…”对应到整理时，按不适用于所选项目处理。
- 可提取文字的文档包括文本、Word 文档、PDF、演示文稿和表格。没有文字的扫描件按其他文件处理。
- 按 Ctrl J 打开时，菜单位于可见的“AI 操作”按钮旁；同时显示多个按钮时，依次以操作栏、预览面板、视图栏中的为准；没有该按钮时，位于键盘位置的项目旁。右键菜单中的“AI 操作”（`menu.context.aiActions`）子菜单内容与之相同。
- 在指令栏中按 Ctrl J，与执行命令“AI 操作”（`ai.actions`）相同：关闭指令栏，随后打开该菜单。
- 例外：在[无搜索结果](search.md#无搜索结果-search-empty)页中，Ctrl J 直接执行“使用 AI 查找”，不打开菜单；搜索失败时不执行操作。
- “使用 AI 查找”打开指令栏，输入框中显示“使用 AI 查找”[命令标签](search.md#移动到文件夹-palette-move)，占位文字为 `search.searchAiDescription`，范围与条件行只显示范围，默认为全部位置。输入描述后按 Enter 打开 [AI 搜索](#ai-搜索-ai-search)。“AI 批量重命名”和“AI 整理”打开对应的页面，其余命令见[其他 AI 命令](#其他-ai-命令)。

### 读取权限

AI 可读取的内容分为三类，在 [AI 设置](settings.md#ai-settings-ai)中分别设为“允许”（`settings.ai.permission.allow`）、“每次询问”（`settings.ai.permission.ask`）或“不允许”（`settings.ai.permission.deny`）。

| 命令 | “文件名和属性”（`settings.ai.readNames.title`） | “文件内容”（`settings.ai.readContents.title`） | “图片画面”（`settings.ai.readImages.title`） |
|---|---|---|---|
| 生成摘要、翻译文档、提取表格、生成转写文本 | 必需 | 必需 | 不使用 |
| 查找相似文件，处理对象为图片 | 必需 | 不使用 | 必需 |
| 查找相似文件，处理对象为其他文件 | 必需 | 允许时使用 | 不使用 |
| 使用 AI 查找、AI 批量重命名、AI 整理、建议名称 | 必需 | 允许时使用 | 允许时使用 |

“文件内容”包括音频和视频中的语音。“描述其他操作…”以最终执行的命令为准；判断命令时只使用描述以及项目的数量和类型，不显示对话框。处理对象为所选项目时，只涉及与其类型有关的类别：图片涉及“图片画面”，其他文件涉及“文件内容”。

- 执行命令时先检查所选模型。模型不能使用时（尚未安装或配置、正在下载或校验、需要更新），按[状态](#状态)显示相应的内容，不询问读取权限。
- **允许：** 直接执行，不显示对话框。
- **每次询问：** 执行前显示[读取权限对话框](#读取权限对话框)，只涉及该命令使用且设为“每次询问”的类别。标题按类别为 `ai.permissionTitleNames`、`ai.permissionTitle` 或 `ai.permissionTitleImages`；涉及两类及以上时为 `ai.permissionTitleMixed`，正文首行以 `ai.permissionScope` 列出类别名称，顺序与上表相同，以 `format.listMiddle`、`format.listEnd` 连接。正文末行为 `ai.permissionLocal`，使用云端模型时为 `ai.permissionCloud`。`{provider}` 为 `CloudModel.provider_name`；接口地址的服务器与该服务商的建议地址（`CloudProvider.base_url`）不同时，改为接口地址中的服务器名称，确保说明的是实际接收数据的服务。其他位置的 `{provider}` 采用相同的规则。
- 使用 AI 查找、查找相似文件，以及整理尚未打开的文件夹时，执行前不能确定读取的数量，标题改用不含数量的 `ai.permissionTitleNamesAny`、`ai.permissionTitleAny`、`ai.permissionTitleImagesAny` 或 `ai.permissionTitleMixedAny`。前两个命令的正文在末行之前增加 `ai.permissionSearchScope`。
- 对话框的按钮为 `ai.permissionDeny`、`ai.permissionAllowAlways`、`ai.permissionAllowOnce`，焦点初始位于 `ai.permissionAllowOnce`。选择“始终允许”时，在 `ai.ask` 接受请求后，将所列类别的设置改为“允许”。选择“不允许”或按 Esc 时，返回原页面，不读取任何内容，设置不变。
- “仅本次允许”在当前页面关闭前有效。处理对象、所涉及的类别和接收数据的服务均未改变时，重新生成、更改搜索条件或目标语言等后续请求不再询问；其中任何一项改变后，重新询问。
- 用户执行命令后所选模型发生变化时，`ai.ask` 返回 `modelChanged`，不读取任何内容。此时更新界面中的模型名称，并按新的模型显示对话框，列出该命令使用的全部类别，包括已设为“允许”的类别，由用户重新选择。任何情况下均不自动以新的模型重新执行。“描述其他操作…”在判断命令期间发生变化时，不显示对话框，停止并保留输入，由用户再次按 Enter；自动查找的相似图片改为显示 `ai.findSimilar` 按钮。
- 接收数据的服务改变后，原有的允许不再适用。由本地模型改为云端模型，或在选用云端模型时更改服务商、接口地址中的服务器或移除配置，设为“允许”的“文件内容”和“图片画面”恢复为“每次询问”，并显示一般通知 `toast.aiPermissionReset`；没有设置因此改变时不显示。改用云端模型时，以同一次 `settings.set` 写入模型与权限；更改或移除云端配置时，先写入权限，再执行 `ai.setCloud` 或 `ai.removeCloud`，写入失败时不继续；后者成功后显示通知，失败时权限保持为“每次询问”。选用云端模型而尚未配置时，保存新的配置按更改服务商处理。
- **不允许：** 必需的类别设为“不允许”时，命令显示但不可用，工具提示为 `ai.deniedNames`、`ai.deniedContents` 或 `ai.deniedImages`，并附操作 `ai.openSettings`。键盘定位到该项时同样显示工具提示，按 Enter 打开 AI 设置。“文件名和属性”设为“不允许”时，全部 AI 命令不可用。
- “允许时使用”的类别设为“不允许”时，命令只使用其余类别，不显示提示。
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
| 项目无法执行（`ProposedChange.problem`） | 见 [AI 批量重命名](#ai-批量重命名-ai-rename)的“状态”与 [AI 整理](#ai-整理-ai-organise)的“数据”。原因位于名称下方，12 / 20 `danger`，单行，在末尾截断，工具提示显示全部；该行行高不足 52 时增至 52 |
| 失败 | 描述下方间隔 12 显示[横幅](../components.md#22-选项卡横幅与设置行)，清单保留上一次的结果 |

失败时按契约返回的错误代码显示，操作使用同名的 `Action` 文案键，例如 `error.aiFailedAction`：

| 错误代码 | 文案 | 操作 |
|---|---|---|
| `modelMissing`，本地模型未安装 | `error.modelNotInstalled` | 下载模型 |
| `modelMissing`，正在下载 | `error.modelDownloading` | 打开 AI 设置 |
| `modelMissing`，正在校验 | `error.modelVerifying` | 打开 AI 设置 |
| `modelMissing`，下载已暂停 | `error.modelPaused` | 继续下载 |
| `modelMissing`，下载未完成 | `error.modelDownloadFailed`、`error.modelNoSpace` 或 `error.modelDamaged`，条件见 [AI 设置](settings.md#ai-settings-ai) | 重新开始或继续下载 |
| `modelMissing`，本地模型需要更新 | `error.modelOutdated` | 更新模型 |
| `modelMissing`，未配置云端模型 | `error.cloudNotConfigured` | 打开配置对话框 |
| `outOfMemory` | `error.modelLoadFailed` | 重试 |
| `modelUnsupported` | `error.modelUnsupported` | 打开 AI 设置 |
| `unauthorized` | `error.apiKeyInvalid` | 打开 AI 设置 |
| `network` | `error.cloudUnreachable` | 重试 |
| `rateLimited` | `error.cloudRateLimited` | 重试 |
| `quotaExceeded` | `error.cloudQuota` | 无 |
| `excluded` | `error.aiExcluded` | 打开“隐私与权限”，定位至“排除的文件夹” |
| `planExpired` | `error.aiPlanExpired` | 重新生成 |
| `consentRequired` | 显示[读取权限](#读取权限)对话框，不显示错误 | — |
| `notAllowed` | `ai.deniedNames`、`ai.deniedContents` 或 `ai.deniedImages` | `ai.openSettings` |
| `modelChanged` | 按[读取权限](#读取权限)重新询问，不显示错误 | — |
| `unavailable`，AI 功能已关闭 | 关闭 AI 页面与结果，返回原文件夹，不显示错误。智能文件夹除外，见[含内容条件的智能文件夹](search.md#含内容条件的智能文件夹) | — |
| `cancelled` | 不显示错误 | — |
| 其他 | `error.aiFailed` | 重试 |

`modelMissing` 的具体原因由 `ai.status` 判断。

### 操作

- 打开后立即按默认描述生成，焦点初始位于清单首行。
- Tab 的顺序为清单、描述、面板的其余控件，各为一个停留位置，规则见[焦点](../interaction.md#6-焦点)。首次移至其余控件时位于主要按钮，↑ ↓ 依次移至关闭按钮、模型、“重新生成”、面板内容、主要按钮和“取消”，← → 在同一行的控件之间移动，Enter 执行。
- 焦点位于描述中时，Enter 重新生成，Shift Enter 换行，输入法组字期间不触发。
- Ctrl Enter 在页面任何位置执行主要按钮，正在编辑名称时先确认该名称。
- 应用前重新检查全部文件。文件已移动、删除或重命名时，从清单中移除并更新数量，不执行其他更改，并在描述下方以警告[横幅](../components.md#22-选项卡横幅与设置行)显示 `ai.missingItems`，由用户再次确认。横幅在再次应用、重新生成或更改清单后移除。
- “取消”、`x` 和 Esc 关闭页面，不更改文件，返回原文件夹并恢复选择。正在编辑名称或显示菜单时，Esc 只关闭该层。切换标签页后返回，清单与描述保持不变。
- 应用后返回原文件夹，焦点位于文件区域，更改在后台执行，完成后显示含“撤销”（`common.undo`）的[通知](../components.md#15-通知)。一次应用作为一次操作撤销。

### 窗口尺寸与语言

- 窗口宽度为 1700 及以上时，面板宽 440；1360 至 1699 时为 384；小于 1360 时为 336。
- 内容宽度小于 480 时，面板改为浮层，宽度为 336，默认显示，按 Alt P 收起或显示。
- 英文主要按钮宽 265.5，“取消”宽 70.5；中文分别为 284 和 52。

## AI 搜索 `ai-search`

用文字描述查找文件，以新标签页显示结果。没有选择项目时在[“AI 操作”菜单](#ai-操作菜单)中选择“使用 AI 查找”（`search.searchAi`）并输入描述，在[无搜索结果](search.md#无搜索结果-search-empty)页中选择“使用 AI 查找”或按 Ctrl J，以及由“描述其他操作…”转到时出现。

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
| 摘要行 | 300, 232，716 × 45 | 上间距 20，下内边距 12，下沿 1 px `line`，与首个结果间隔 10。左侧为结果数量与范围，13 / 20 `text-tertiary`；右侧依次为排序按钮（`arrows-down-up` 17，28 × 28 的图标按钮，工具提示为 `tooltip.sortAndGroup`）和“保存为智能文件夹…”（`search.saveSmartFolder`，`folder-simple-star` 16，高 32 的[次要按钮](../components.md#2-按钮)），间隔 8 |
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
- 描述中包含的条件全部显示，依次为类型、修改日期、大小、标签、内容，各种条件的内容如下：

  | 类别名与图标 | 内容 |
  |---|---|
  | “类型”（`filter.type`，`file`） | 类型的名称（`filter.typeImages` 等）或扩展名，例如“.pdf”，多项按[列表](../copy.md#3-消息与参数)的格式连接。两者同时存在时，分为两个条件 |
  | “修改日期”（`search.filterModified`，`calendar-blank`） | 只有开始日期时为 `ai.searchConditionSince`，只有结束日期时为 `ai.searchConditionUntil`，两者均有时为 `ai.searchConditionRange` |
  | “大小”（`column.size`，`database`） | 只有下限时为 `ai.searchConditionMinSize`，只有上限时为 `ai.searchConditionMaxSize`，两者均有时为 `ai.searchConditionRange` |
  | “标签”（`search.filterTags`，`tag`） | 每个标签为一个条件。包含的标签显示标签名称，不包含的标签为 `ai.searchConditionNotTagged` |
  | “内容”（`column.contents`，`text-aa`） | `ai.searchConditionAbout` |
- 结果数量与范围为 `ai.searchResultScope`；没有网络位置时为 `ai.searchResultScopeLocal`。
- 结果默认按相关程度排列，不分组。匹配说明由模型生成，使用界面语言。
- 预览面板的属性依次为标签（`preview.tags`）、类型（`preview.typeWithSheets` 等）、修改日期（`preview.modified`）、位置（`preview.location`），不显示大小、备注、目录和工作表。
- “匹配依据”（`ai.searchReason`）位于 1 px `line` 之后，标题 13 / 20 `text-tertiary`。每个条件对应一行，13 / 22，间距 8，行首为 15 px `check`，粗体，`success`，间距 9。依据为该项目的实际取值：类型为 `ai.searchReasonType`（类型与扩展名两个条件合并为一行），修改日期为 `ai.searchReasonModified`，大小为 `ai.searchReasonSize`；标签包括该项目符合条件的标签和条件中排除的标签，多个标签按列表的格式连接；两种均有时合并为一行（`ai.searchReasonTag`），只有一种时为 `ai.searchReasonTagged` 或 `ai.searchReasonNotTagged`；内容条件由模型生成。

### 状态

- 首项默认选中，底色为 `surface-selected`。悬停、多选、键盘位置见[列表行](../components.md#8-列表行)。
- 预览底中，与内容条件匹配的区域使用 2 px `accent` 环、圆角 6 和 `accent-soft` 底。没有内容条件，或无法定位时不显示。
- 搜索期间，摘要行显示 `search.searching`，结果逐项加入。更改条件后保留现有结果，直至新结果就绪。
- 没有结果时，条件与摘要行保持显示，其下显示 `search.emptyTitle`，不显示预览面板。
- 失败时，横幅位于条件下方，文案键见[共同规则](#ai-页面的共同规则)。

### 操作

- 焦点初始位于结果列表。Tab 的顺序为条件、摘要行、结果列表、预览面板，各为一个停留位置。条件与摘要行内使用左右方向键移动；条件上按 Enter 更改，按 Delete 移除。
- 点击条件显示对应的选项菜单，内容条件显示输入框。选项与[指令栏的筛选条件](search.md#指令栏的共同规则)相同。大小和扩展名的条件只能移除，点击时不显示菜单。添加条件时先选择类型（`filter.type`）、修改日期、标签或内容。移除按钮的工具提示为 `tooltip.removeCondition`。
- 更改、添加或移除条件后立即重新搜索，标题不变。
- 排序按钮打开菜单，“排序依据”（`sort.by`）为“相关程度”（`search.sortRelevance`，默认）、“名称”（`column.name`）、“修改日期”（`column.modified`）、“类型”（`column.type`）、“大小”（`column.size`），其后为“升序”（`sort.ascending`）和“降序”（`sort.descending`）。选择“相关程度”时，升序与降序不可用。样式与默认方向见[排序和分组](operations.md#排序和分组)。排序只作用于当前标签页，更改条件后保持不变，不随智能文件夹保存。
- 结果支持文件区域的全部选择、打开、预览与右键菜单操作，见[选择与打开](../interaction.md#1-选择与打开)。
- “保存为智能文件夹…”打开对话框，标题为 `search.saveTitle`，说明为 `search.saveDescription`，内容为名称（预填为标签页名称）、条件（`search.saveConditions`，只读）和“固定到侧栏”复选框（`search.savePin`，默认选中）。保存后加入侧栏“智能文件夹”（`nav.smartFolders`）分组的末尾，并显示 `toast.smartFolderSaved`。保存后该按钮不可用，更改条件后恢复。

### 窗口尺寸与语言

- 1280 × 720：内容列自 x 252 起，宽 660；标题的字号不变，位于 y 122；首个结果位于 240, 283，684 × 92；第 5 项超出窗口，页面滚动。
- 英文界面的条件按文字增宽，三项分别宽 212、182.9 和 230；缩略图宽度仍为 92；预览面板的属性名宽 138。

## AI 批量重命名 `ai-rename`

选中两个及以上文件且不含文件夹时，在[“AI 操作”菜单](#ai-操作菜单)或预览面板中选择“AI 批量重命名”（`ai.renamePanel`）后显示，代替文件夹的内容区。在[批量重命名](library.md#批量重命名-batch-rename)中选择“使用 AI 命名”（`batchRename.useAi`），以及由“描述其他操作…”转到时，同样显示本页。按 F2 打开的批量重命名不使用 AI，不属于本页。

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
- 默认描述为 `ai.renameDefaultPrompt`。由“描述其他操作…”转到时，描述为输入的内容。
- 默认规则为拍摄日期、画面内容、序号。“图片画面”设为“不允许”时，默认规则不含“画面内容”，描述初始为空，只按规则生成名称。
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
- 新名称与文件夹中的其他文件相同时，序号自动顺延。没有序号规则时，新名称下方显示 `error.nameExists`。名称为空、含有无效字符、过长或为保留名称时，显示 `error.nameEmpty`、`error.nameInvalidChars`、`error.nameTooLong`、`error.nameReserved`。上述名称错误由 `ProposedChange.problem` 返回，其中 `invalidName` 的具体原因由界面按新名称判断；该行保持勾选并显示新名称；已勾选的行存在名称错误时，主要按钮不可用。修改名称或规则、取消勾选该行后，按新的清单重新判断。
- 因其他原因无法重命名的文件，例如没有权限时，复选框不可用且未选中，显示原名称与原因，列入 `ArrangeNames.excluded`，不计入序号与数量，不影响主要按钮。原因由界面保留，直至重新生成。
- 规则悬停或获得焦点时，拖动按钮左侧显示 28 px `x` 按钮，工具提示为 `tooltip.removeRule`。
- “图片画面”设为“不允许”时，“添加规则”菜单中的“画面内容”不可用，说明与操作见[读取权限](#读取权限)。

### 操作

- 清单中 ↑ ↓ 移动当前行，空格键勾选或取消，F2 或点击新名称进入编辑，按键规则与[重命名](../components.md#重命名)相同。手动修改的名称不随规则更改和重新生成而变化。
- 双击缩略图打开快速预览。
- 拖动规则调整顺序，键盘使用 Alt Shift ↑ ↓，清单立即更新。点击规则更改日期格式、序号位数或固定文本。日期格式以菜单显示首个文件的日期，依次为 2026-10-18、20261018、2026-10、2026 四种形式；序号为 1 至 4 位，数值超过位数时按实际位数显示。点击“添加规则”，以菜单显示尚未使用的规则；“固定文本”始终显示。
- 更改规则、勾选或名称时，不重新运行模型，以 `ai.arrangeNames` 更新清单，包括添加和移除规则。添加“画面内容”而清单中没有画面类别（`ProposedChange.label`）时除外，此时重新生成。
- 生成完成后，如有因名称以外的原因无法重命名的文件，先以 `ai.arrangeNames` 更新清单，再显示为“已生成”。
- 应用后显示 `toast.renamedCount`，返回原文件夹，已重命名的文件保持选中。

### 窗口尺寸与语言

- 1280 × 720：标题 28 / 36，位于 y 96；表头位于 y 172；清单行自 242, 205 起，680 × 46；原名称宽 150，“新名称”位于 x 528。描述折为两行，描述框高度不变。
- 英文界面的各列位置不变。画面内容的说明按文案目录书写，为“{examples} and more, {count} in total”，同样列出 3 类。

## AI 整理 `ai-organise`

按内容与用途为文件选择目标位置。在[“AI 操作”菜单](#ai-操作菜单)中选择“AI 整理”（`ai.organize`）后，或由“描述其他操作…”转到时显示，代替文件夹的内容区。整理范围由选择决定：没有选择时为当前文件夹；选中一个文件夹时为该文件夹；选中多个文件，或含有文件夹的多个项目时，只整理所选项目，其中的文件夹作为整体移动，不整理其内容。所选项目须位于同一文件夹。在搜索结果等页面中打开时，代替该页面的内容区，关闭后返回该页面。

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

- 页面标题中为当前文件夹的名称，选中一个文件夹时为该文件夹的名称，在搜索结果等页面中选中多个项目时为所在文件夹的名称。默认描述为 `ai.organizeDefaultPrompt`；由“描述其他操作…”转到时，描述为输入的内容。
- 清单按目标文件夹分组，现有文件夹在前，按文件数量从多到少排列；新建的文件夹与现有文件夹使用相同规则，以标签区分。图中顺序为“合同与报价”“印刷资料”“会议”“展览”。
- 依据由模型生成，说明选择该位置的原因，单行，在末尾截断，悬停显示完整内容。
- 方案概要依次为：“移动”（`ai.organizeMove`），值为 `common.itemCount`；“新建文件夹”（`ai.organizeNewFolders`），值为 `ai.organizeNewFolderCount`；“保留在原位置”，值为 `common.itemCount`；“占用空间变化”（`ai.organizeSpaceChange`），值为“无”（`common.none`）。目标位于其他磁盘时，空间变化显示目标磁盘增加的大小。
- 模型无法判断用途的文件，以及读取失败的文件，列入“保留在原位置”。无法移动的文件（`ProposedChange.problem`）同样列入，不能移至其他分组，名称下方显示原因。没有此类文件时，不显示该部分及其上方的分隔线。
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
- 手动更改目标后重新生成，手动更改的文件保持不变。更改目标时不检查能否移动，应用后按下一条处理。
- 应用后先创建文件夹，再移动文件，进度与撤销的规则见[移动与复制的规则](../interaction.md#4-移动与复制的规则)。开始移动前已发现同名文件时，立即显示[同名文件](operations.md#同名文件-conflict)对话框；开始后发现的，按[拖放的结束规则](../interaction.md#结束)处理。完成后显示 `toast.organized`。

### 窗口尺寸与语言

- 1280 × 720：标题 28 / 36，位于 y 96；首个分组行位于 252, 188，660 × 40；行高不变；依据宽 296，自 x 544 起；清单超出窗口时，页面滚动。面板中的“保留在原位置”超出时在面板内滚动。
- 英文界面的各列位置不变，描述折为两行。

## 其他 AI 命令

“AI 操作”菜单中的翻译文档、提取表格、建议名称、查找相似文件和描述其他操作。没有单独的原型，除查找相似文件外均在指令栏中执行，框架与[以拼音执行命令](search.md#以拼音执行命令-palette-command)中的“生成摘要”相同：左侧为命令，右侧为处理对象与结果。

- 功能清单：11.6、11.10、11.12；负责模块：K、H

### 共同行为

- 从菜单执行时打开指令栏，以该命令为当前结果并直接开始。在指令栏中选中命令时只显示处理对象，按 Enter 后开始。需要授权时先显示[读取权限](#读取权限)对话框。
- 处理对象、结果区的内边距、标题、正文、页码与底部操作的样式，以及生成中、停止和失败的表现，均与“生成摘要”相同。结果超出高度时在内部滚动，操作固定于底部。
- 焦点按[指令栏的共同规则](search.md#指令栏的共同规则)在输入框与预览之间移动。
- 文件过长、只处理了部分内容时（`Done` 的 `truncated`），在标题下方 8 处显示 14 px `warning-circle`，`tag-amber`，间隔 6 为 `ai.truncated`，12 / 20 `text-secondary`，可换行，图标与首行对齐。生成摘要同样适用。复制与保存的内容只包含已处理的部分。
- 保存的新文件位于原文件旁，已有同名文件时自动命名为“名称 (2)”，完成后显示 `toast.fileCreated`，含“撤销”（`common.undo`）。原文件所在位置为只读或未连接时，保存按钮不可用，工具提示见[只读与未连接](operations.md#只读与未连接)。

### 翻译文档

- 结果顶部为“目标语言”（`ai.translateTo`，13 / 20 `text-tertiary`）和[下拉列表](../components.md#3-选择控件)，高 32，间距 12。默认为界面语言，原文为该语言时默认为另一种界面语言。更改后立即重新翻译。选项首项为界面语言，其后依次为下列语言中的其余各项：简体中文、繁体中文、英语、日语、韩语、法语、德语、西班牙语、葡萄牙语、意大利语、俄语、阿拉伯语、印地语、泰语、越南语、印度尼西亚语。名称以 `Intl.DisplayNames` 按界面语言生成，新文件名称中的 `{language}` 与之相同。
- 其下间隔 14 为标题“译文”（`ai.translation`）与译文，保留原文的段落、标题与列表。
- 操作为“复制”（`common.copy`，`copy`）和“保存为新文件”（`ai.translateSave`）。复制的内容为纯文本，并显示 `toast.textCopied`。新文件的名称为 `ai.translateFileName`，保留原格式；不支持写入的格式保存为 .docx。

### 提取表格

- 标题为“表格，3 个”（`ai.tables`）。表格按在文件中的顺序排列，间距 18，每个表格自上而下为页码和预览。没有分页的文件不显示页码。
- 预览显示前 5 行，单元格文字 12 / 20，行高 28，左右内边距 10，行间为 1 px `line`，外框为 1 px `ring`、`radius-control`。列宽按内容取 48 至 160，文字在末尾截断，超出宽度时横向滚动。
- 首个表格默认为当前表格，外框改为 1.5 px `accent`。单击表格，或将焦点移至其页码，更改当前表格；没有页码时，焦点位于表格本身。
- 操作为“复制”（`common.copy`，`copy`）和“保存为 Excel 工作簿”（`ai.tablesSave`）。“复制”的内容为当前表格的全部行，粘贴到表格应用时保留行与列。工作簿的名称与原文件相同，扩展名为 .xlsx，每个表格为一个工作表。
- 没有表格时显示 `ai.tablesEmpty`，13 / 20 `text-tertiary`，不显示标题与操作。

### 建议名称

- 标题为“建议的名称”（`ai.suggestedNames`），其下为 3 个名称，每行高 40，`radius-control`，左右内边距 12，14 / 20 / 500，扩展名为 400 `text-tertiary`，当前行为 `surface-selected`。
- 名称不含无效字符，不与同一文件夹中的其他项目重复。扩展名不变。
- 生成后焦点移至首个名称，↑ ↓ 选择，Enter 重命名并关闭指令栏，单击名称的作用相同。完成后显示 `toast.renamed`，含“撤销”。Tab 或 Esc 返回输入框，不更改文件。

### 查找相似文件

- 不使用指令栏，以新标签页显示结果，搜索范围与结构同 [AI 搜索](#ai-搜索-ai-search)。从指令栏执行时，指令栏随之关闭。
- 标题为“与“{name}”相似的文件”（`ai.similarTitle`），标签页名称与标题相同。没有条件行，不显示“保存为智能文件夹…”。
- 结果不含处理对象自身。没有结果时，标题下方显示 `ai.similarEmpty`，14 / 22 `text-secondary`，不显示摘要行与预览面板。

### 描述其他操作

- 指令栏的输入框中显示“AI 操作”（`ai.actions`）[命令标签](search.md#移动到文件夹-palette-move)，占位文字为“描述需要完成的操作”（`ai.customPlaceholder`），范围与条件行保留所选项目。输入期间不搜索文件和命令。
- 按 Enter 后，按描述转到 AI 搜索、AI 批量重命名、AI 整理，或执行生成摘要、翻译文档、提取表格、建议名称、查找相似文件。判断期间显示 14 px 进度环和 `ai.generating`，Esc 停止并保留输入内容。
- 无法对应，或对应的命令不适用于所选项目时，在结果处显示 `ai.customUnsupported`，13 / 22 `text-secondary`，保留输入内容。
- 任何更改文件的操作均须在对应页面的清单中确认，或在建议名称中选择后，方可执行。

## AI 与 MCP 对话框 `ai-dialogs`

规定读取权限、云端模型的配置，以及其他应用通过 MCP 发出的请求。原型为展示页，自左向右、自上而下依次排列；实际使用时在窗口中居中显示，带 `scrim` 遮罩。

- 原型：[中文](../prototypes/ai-dialogs.html)、[英文](../prototypes/en/ai-dialogs.html)
- 参考截图：[浅色](../screenshots/ai-dialogs.webp)、[深色](../screenshots/ai-dialogs-dark.webp)
- 功能清单：11.6、11.11、11.12；负责模块：K

### 结构

| 对话框 | 尺寸 | 对话框 | 尺寸 |
|---|---|---|---|
| 读取权限，云端模型 | 500 × 164 | 云端模型 | 500 × 504 |
| 读取权限，多个类别 | 500 × 212 | 应用请求移动 | 560 × 472 |
| 应用请求连接 | 500 × 466 | 应用请求重命名 | 560 × 494 |

标题、说明、字段与按钮区的样式同[补充对话框](library.md#补充对话框-dialogs)，说明为多行时行间距 2。高度由内容决定，英文界面的尺寸不变。

### 读取权限对话框

文案与规则见[读取权限](#读取权限)。按钮自左向右为 `ai.permissionDeny`、`ai.permissionAllowAlways`（均为次要按钮）和 `ai.permissionAllowOnce`（主要按钮），间距 10。Esc 等同于“不允许”。

### 云端模型

由 AI 设置中的“配置…”打开，字段、测试与保存的规则见 [AI 设置](settings.md#ai-settings-ai)。原型为已配置并通过测试的状态。

- 已保存的密钥不返回界面，密钥框为空，占位文字为 `settings.ai.cloud.apiKeySaved`。输入密钥时，右侧显示 28 × 28 的 `eye` 按钮（17 px，`settings.ai.cloud.apiKeyShow`），显示后改为 `eye-slash` 与 `settings.ai.cloud.apiKeyHide`，只作用于正在输入的密钥。
- 密钥框下方 6 为说明，12 / 20 `text-tertiary`，默认为 `settings.ai.cloud.apiKeyDescription`。
- “模型”下方 6 为测试状态，12 / 20。失败的说明可换行，图标与首行对齐，对话框高度相应增加；其他状态为单行：

| 状态 | 内容 |
|---|---|
| 尚未测试 | `settings.ai.cloud.testHint`，`text-tertiary` |
| 测试中 | 14 px 进度环与 `settings.ai.cloud.testing`，间距 6，`text-tertiary` |
| 通过 | 14 px `check-circle`（fill）与 `settings.ai.cloud.testPassed`，间距 6，`success` |
| 失败 | 14 px `warning-circle` 与原因，间距 6，`danger` |

- 更改任一字段后恢复为“尚未测试”。
- 按钮区左侧依次为“测试连接”（`settings.ai.cloud.test`）和“移除”（`common.remove`），右侧为“取消”和“保存”，间距 10。尚未配置时不显示“移除”。点击“移除”后显示确认对话框（`dialog.removeCloud.title`、`dialog.removeCloud.description`、`dialog.removeCloud.confirm`），使用危险按钮，焦点初始位于“取消”。

### 应用的请求

其他应用请求连接或更改文件时，先显示通知，由用户打开对话框，不直接弹出，也不改变焦点。

| 情况 | 表现 |
|---|---|
| GoodFiles 位于前台 | 全部窗口显示[请求类通知](../components.md#15-通知)，图标为 `plugs-connected`，内容为对话框的标题，按钮为“查看”（`common.view`） |
| GoodFiles 位于后台 | 发送内容相同的 Windows 通知。每个请求只发送一条，不随窗口数量增加，标识为请求的 `id`。点击后显示最近使用的窗口并打开对话框，没有窗口时先新建窗口；窗口中已有设置和属性以外的对话框时，该对话框关闭后打开。未点击通知而直接切换至 GoodFiles 时，显示应用内的通知 |
| 有多个请求 | 应用内只显示最早一个请求的通知，不合并。答复或失效后，显示下一个。按 Esc 关闭对话框后，该请求排至最后 |
| 设置或属性已打开，其上没有其他对话框 | 点击“查看”或 Windows 通知后，对话框叠放在其上，两者之间显示遮罩 |
| 指令栏、快速预览或快捷键一览已打开 | 显示通知。点击“查看”后，先关闭该浮层，再打开对话框 |
| 图片查看、裁剪或调整已打开 | 显示通知。点击“查看”后，对话框叠放在其上，关闭后返回，未保存的更改保留 |
| 其他[对话框](../components.md#14-对话框)已打开 | 暂不显示通知，该对话框关闭后显示 |

通知可以用键盘到达，见[焦点](../interaction.md#6-焦点)。

标题如下：

| 请求 | 标题 |
|---|---|
| 连接 | `mcp.requestConnectTitle` |
| 移动，包括同时新建文件夹 | `mcp.requestMoveTitle`，数量为移动的项目数 |
| 重命名 | `mcp.requestRenameTitle` |
| 只新建文件夹 | `mcp.requestCreateTitle` |

应用名称由该应用自行提供，未经核实，因此全部对话框均显示发出请求的程序（`McpClient.program`）的完整路径，12 / 20 `text-tertiary`，在中间截断，工具提示显示全部。请求连接时只显示路径，请求更改文件时为 `mcp.requestSource`。无法确定程序时，前者为 `mcp.unknownProgramConnect`，后者为 `mcp.unknownProgram`，权限的有效期见 [MCP 服务](settings.md#mcp-服务-settings-mcp)。名称过长时在末尾截断，标题始终为单行。

**请求连接**

| 区域 | 位置与尺寸 | 内容 |
|---|---|---|
| 应用 | 28, 98，444 × 60 | `surface-well`，圆角 12，左内边距 12、右 14，间距 12。图标底板 36 × 36，`surface-raised`，圆角 10，图标 19；名称 14 / 20 / 500，其下为程序路径 |
| “权限”（`mcp.access`） | 28, 174 | 分段控件，占满宽度，选项为“只读”（`settings.mcp.permission.readOnly`）和“读取与整理”（`settings.mcp.permission.organize`）。初始值取自请求。下方 6 处为说明，12 / 20 `text-tertiary`：选择“只读”时为 `mcp.accessReadOnly`，选择“读取与整理”时为 `mcp.accessOrganize` |
| “可访问的文件夹”（`mcp.folders`） | 28, 277 | 文件夹行高 45，含 1 px `line`：20 px 文件夹图标、路径（14 / 20 / 500）、28 × 28 的移除按钮（14 px `x`，`common.remove`）。其下间隔 10 为“添加文件夹”（`settings.privacy.excluded.add`），高 32，14 px `plus` |

- 打开时没有文件夹，由用户添加。至少有一个文件夹时“允许”（`mcp.requestAllow`）可用，否则不可用，工具提示为 `settings.unavailable.noFolderSelected`。不能添加排除的文件夹，提示为 `settings.mcp.folderExcluded`，位置与样式见 [MCP 服务](settings.md#mcp-服务-settings-mcp)。
- 文件夹超过 4 个时，列表在内部滚动。

**请求更改文件**

- 说明为 `mcp.requestDescription`，其下间隔 2 为 `mcp.requestSource`，再间隔 14 为清单。清单上下各为 1 px `line`，内边距上下各 8，最大高度 360，超出时在内部滚动。
- 移动的清单按目标文件夹分组，分组行高 40，组间距 4，样式同 [AI 整理](#ai-整理-ai-organise)，文件夹图标为 22，文件图标为 21，位置显示完整路径。项目行高 34，左缩进 30，间距 10：复选框、文件图标、名称，右侧为原所在文件夹的名称，12 / 20 `text-tertiary`，最大宽度 180，工具提示显示完整路径。
- 重命名的清单行高 46，间距 12：复选框、44 × 34 缩略图或 22 px 文件图标、原名称（宽 150）、`arrow-right` 14、新名称，样式同 [AI 批量重命名](#ai-批量重命名-ai-rename)。
- 没有项目移入的新文件夹显示为带“新建”标签的分组行，不显示项目数，位于其他分组之后。
- 全部项目默认勾选，名称和目标不能修改。勾选或取消分组行时，同时更改其中的全部项目；部分勾选时，分组行的复选框为部分选中状态。有项目移入的新文件夹，在其项目全部取消勾选后不创建。新文件夹位于另一个新文件夹中时，只要其中仍有已勾选的项目或新文件夹，上级文件夹保持勾选，复选框不可用；全部取消后恢复可用。答复时，已勾选项目所需的各级新文件夹须一并列入 `McpDecision::Apply` 的 `changes`。
- 无法执行的项目（`ProposedChange.problem`）不能勾选，复选框不可用且未选中，原因的样式见[状态](#状态)，其余项目仍可允许。
- 主要按钮为“允许 {count} 项更改”（`mcp.requestAllowCount`），数量为已勾选的移动或重命名的项目数，加上没有项目移入的新文件夹数；没有勾选任何项目时不可用。
- 允许后关闭对话框，进度、完成通知与撤销同用户自行执行的操作。答复请求的窗口视为发起操作的窗口，以 `ops.statusChanged` 中 `Origin::Mcp` 的 `plan` 与请求的 `id` 对应，由该窗口显示[同名文件](operations.md#同名文件-conflict)对话框。操作记录中注明来源，见[隐私与权限](settings.md#隐私与权限-settings-privacy)。

**答复与超时**

- 按钮区左侧为剩余时间，13 / 20 `text-tertiary`：剩余 1 分钟及以上时为 `mcp.expiresMinutes`，向上取整；不足 1 分钟时为 `mcp.expiresSeconds`，每 10 秒更新一次。更新时不向屏幕阅读器播报。
- 焦点初始位于权限或清单的首个控件。Enter 只执行焦点所在的按钮，不直接执行“允许”。
- Esc 关闭对话框但不答复，超时前可从通知再次打开。点击遮罩不关闭。“拒绝”（`mcp.requestDeny`）立即答复。
- 答复的窗口以 `mcp.answer` 的结果为准，忽略同一请求随后的 `mcp.approvalClosed`。请求在对话框打开期间失效时，对话框关闭，并显示通知；对话框未打开时，只移除请求的通知。请求答复或失效后，同时移除对应的 Windows 通知：

| 原因 | 通知 | 类型 |
|---|---|---|
| 已在其他窗口中答复 | 不显示 | — |
| 超时（`expired`） | `mcp.requestExpired` | 一般 |
| 应用取消请求，或用户更改了该应用的权限（`withdrawn`） | `mcp.requestWithdrawn` | 一般 |
| 点击 Windows 通知时请求已失效（不在 `mcp.approvals` 中） | `mcp.requestUnavailable` | 一般 |
| 答复时请求已失效（`mcp.answer` 返回 `notFound`，没有路径） | `mcp.requestUnavailable` | 错误 |
| 答复时项目已移动、删除或重命名，或应用的权限已更改（返回 `changed`） | `mcp.requestChanged` | 错误 |
| 允许更改后未能开始执行（返回其他错误） | `mcp.requestFailed` | 错误 |

- 允许连接时返回带有路径的错误，表示该文件夹不能访问，请求仍然有效。对话框保持打开，在该文件夹行的下方显示原因，12 / 20 `danger`，左侧与路径对齐：`excluded` 时为 `settings.mcp.folderExcluded`，其他错误为 `mcp.folderUnavailable`。移除该文件夹后可以再次答复。其他错误在按钮区上方以相同样式显示 `mcp.connectFailed`，对话框保持打开。
- 用户拒绝后，10 分钟内不再显示同一应用的请求，由服务直接答复。此后应用再次请求时，重新显示通知。

### 窗口尺寸与语言

- 对话框的宽度不随窗口与语言改变。可用高度不足时，标题与按钮区固定，中间部分滚动，见[浮层尺寸](../layout.md#6-浮层尺寸)。
- 英文界面的剩余时间与按钮同行显示，宽度不足时剩余时间在末尾截断。
