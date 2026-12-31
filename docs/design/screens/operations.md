# 菜单、传输与对话框

本文规定右键菜单、各按钮菜单、传输页、同名文件对话框、永久删除确认和属性对话框的结构、数据与行为。坐标和尺寸在 1440 × 900 的中文原型中测得，单位为 px。

- [共同规则](#共同规则)
- [右键菜单](#右键菜单-context-menu)
- [按钮菜单与标签页菜单](#按钮菜单与标签页菜单-menus)
- [传输](#传输-transfers)
- [同名文件](#同名文件-conflict)
- [永久删除确认](#永久删除确认-delete-confirm)
- [属性](#属性-properties)

菜单与对话框的通用外观和行为见 [菜单](../components.md#13-菜单) 与 [对话框](../components.md#14-对话框)，出现与消失的动画见 [动态效果](../motion.md#3-各场景)，窗口边缘的处理见 [浮层尺寸](../layout.md#6-浮层尺寸)。

## 共同规则

### 只读与未连接

位置只读或未连接时，剪切、移动到、重命名、删除、粘贴和新建不可用，工具提示说明原因：“此位置为只读” `dragDrop.notAllowedReadOnly` 或“此位置未连接” `dragDrop.notAllowedOffline`。对应的快捷键不执行操作。

- 只读指磁盘、共享文件夹或正在浏览的压缩文件不支持写入，不包括文件自身的“只读”属性。
- 未连接位置中仍可使用的命令见 [位置未连接](states.md#位置未连接-state-offline)。

### 管理员权限

界面不预先判断权限。没有权限时，命令保持可用，执行后按结果处理。

| 结果 | 表现 |
|---|---|
| 全部项目没有权限 | 显示 [确认对话框](../components.md#14-对话框)，标题“需要管理员权限” `dialog.elevate.title`，说明 `dialog.elevate.description`，按钮为“取消” `common.cancel` 和“继续” `dialog.elevate.confirm`，默认焦点为“继续”。`{name}` 为所选的单个项目；选中多项、粘贴或新建时，为目标文件夹或项目所在的文件夹 |
| 部分项目没有权限 | 其他项目先完成，随后在任务行下方显示 [权限不足](#传输-transfers) 横幅。任务未列入传输页时，显示错误通知，正文为 `transfer.elevateTitle`，操作为“以管理员身份重试” `error.accessDeniedAction` |

- 选择“继续”或“以管理员身份重试”后，由 Windows 显示授权窗口，获准后只处理未完成的项目（`ops.retryElevated`）。权限仅对该次操作有效，再次执行时重新请求。
- 选择“取消”后不执行操作，不显示通知，选择不变。对话框显示时，已先行更新的名称和位置恢复原状。在 Windows 的授权窗口中取消时，显示错误通知 `error.elevationCanceled`。
- “访问受保护的文件夹” `settings.privacy.protected.title` 为“不允许” `settings.privacy.protected.never` 时，不显示对话框，改为显示没有操作按钮的错误通知 `error.accessNotAllowed`；横幅和通知中不提供“以管理员身份重试”。

## 右键菜单 `context-menu`

对所选项目或当前文件夹执行操作。在文件区域单击右键、按菜单键，或在触摸时长按后松开时出现。

- 原型：[中文](../prototypes/context-menu.html)、[英文](../prototypes/en/context-menu.html)、[1280 × 720](../prototypes/1280x720/context-menu.html)
- 参考截图：[浅色](../screenshots/context-menu.webp)、[深色](../screenshots/context-menu-dark.webp)
- 功能清单：[5.1 至 5.9、5.16、5.18、5.19、8.1 至 8.5、8.11 至 8.15、11.2](../../architecture/features.md)；负责模块：F（系统菜单与其他应用）、C（文件操作）、I（界面），AI 子菜单为 K

### 结构

| 区域 | 位置与尺寸 | 内容 |
|---|---|---|
| 背景 | 列表页，选中行 y 520，高 40 | 选中行为 `surface-selected`，预览面板保持打开，不显示遮罩 |
| 主菜单 | 470, 264，272 × 600，内边距 6 | `surface-menu`、`radius-menu`、`shadow-overlay` |
| 菜单项 | 宽 260，高 `size-menu-item`，左右内边距 9 | 图标 17，`text-secondary`；文字 `text-size-body`，400；快捷键 `text-size-caption`，`text-tertiary`；子菜单标记为 12 px `caret-right`，`text-tertiary` |
| 分隔线 | 宽 242，高 1，上下外边距 5 | `line`，共 4 条 |
| 子菜单 | 738, 602，236 × 215 | 与主菜单重叠 4，外观相同，菜单项宽 224 |

### 数据

单个文件的菜单项自上而下如下，“分隔线”一行表示该处为分隔线。快捷键取自 `keymap.json` 的命令，用户更改后同步更新；没有对应命令的项目不显示快捷键。

| 菜单项 | 图标 | 命令与快捷键 | 显示或可用的条件 |
|---|---|---|---|
| “打开” `menu.context.open` | `arrow-square-out` | `file.open`，Enter | 始终显示 |
| “打开方式” `menu.context.openWith` | `app-window` | 子菜单 | 选择中不含文件夹。子菜单列出系统登记的应用，末项为“选择其他应用…” `menu.context.openWithOther` |
| “预览” `menu.context.preview` | `eye` | `file.quickPreview`，Space | 始终显示 |
| 分隔线 | | | |
| “剪切” `menu.context.cut` | `scissors` | `file.cut`，Ctrl X | 始终显示。位置只读或未连接时不可用 |
| “复制” `menu.context.copy` | `copy` | `file.copy`，Ctrl C | 始终显示。项目位于未连接的位置且未脱机保存时不可用 |
| “重命名” `menu.context.rename` | `cursor-text` | `file.rename`，F2 | 始终显示。位置只读或未连接时不可用。选中多项时文字为“批量重命名…” `menu.context.batchRename` |
| “移动到…” `menu.context.moveTo` | `folder-simple` | `file.moveTo`，Ctrl Shift M | 始终显示。位置只读或未连接时不可用 |
| “复制到…” `menu.context.copyTo` | `copy-simple` | `file.copyTo`，Ctrl Shift D | 始终显示。可用条件与“复制”相同 |
| 分隔线 | | | |
| “标签” `menu.context.tags` | `tag` | 子菜单 | 始终显示，内容与 [标签菜单](#按钮菜单与标签页菜单-menus) 相同，宽 236 |
| “AI 操作” `menu.context.aiActions` | `sparkle` | 子菜单 | AI 功能启用时显示 |
| “压缩为 ZIP 文件” `menu.context.compress` | `file-zip` | 无 | 位置只读或未连接时不显示。规则见下 |
| “共享” `menu.context.share` | `share-network` | 无 | 选择中不含文件夹时显示 |
| 分隔线 | | | |
| “复制路径” `menu.context.copyPath` | `link-simple` | `file.copyPath`，Ctrl Shift C | 始终显示 |
| “属性” `menu.context.properties` | `info` | `file.properties`，Alt Enter | 始终显示 |
| “其他应用” `menu.context.otherApps` | `puzzle-piece` | 子菜单 | 按 [菜单](../components.md#13-菜单) 的规则显示 |
| “显示系统菜单” `menu.context.showSystemMenu` | `list` | `file.systemMenu`，Shift F10 | 始终显示 |
| 分隔线 | | | |
| “删除” `menu.context.delete` | `trash` | `file.recycle`，Delete | 始终显示，`danger`。位置只读或未连接时不可用。位置没有回收站时，执行前打开 [永久删除确认](#永久删除确认-delete-confirm) |

- **AI 子菜单：** 内容由当前选择决定，见 [AI 操作菜单](ai.md#ai-操作菜单)，菜单项均不显示快捷键。因读取权限不可用时的表现见 [读取权限](ai.md#读取权限)。
- **多选：** 选中两项及以上时，“复制到…”之后增加“用所选项目新建文件夹” `menu.context.newFolderWithSelection`（`folder-plus`）。
- **应用程序：** “打开”之后增加“以管理员身份运行” `menu.context.runAsAdmin`（`shield-check`）和“以其他用户身份运行” `menu.context.runAsUser`（`user-circle`）。“共享”之后增加“固定到“开始”屏幕” `menu.context.pinToStart` 和“固定到任务栏” `menu.context.pinToTaskbar`（均为 `push-pin`）。
- **快捷方式：** “预览”之后增加“打开所在位置” `menu.context.showTarget`（`folder-simple`），打开目标所在的文件夹并选中目标；“属性”之前增加“更改目标…” `menu.context.changeTarget`（`pencil-simple`）。
- **文件夹：** “打开”之后依次增加“在新标签页中打开” `menu.context.openInNewTab`（`file.openNewTab`，Ctrl Shift Enter）、“在新窗口中打开” `menu.context.openInNewWindow`、“在双窗格中打开” `menu.context.openInSplitView`、“在“{folder}”中搜索” `toolbar.searchHere`（`magnifying-glass`），末项打开 [指令栏](search.md#指令栏-palette)，范围为该文件夹。“复制”之后增加“粘贴” `menu.context.paste`（`file.paste`，Ctrl V），粘贴到该文件夹中。“复制路径”之前增加“添加到收藏” `menu.context.addToFavorites`，已收藏时为“从收藏中移除” `menu.context.removeFromFavorites`，之后增加“在终端中打开” `menu.context.openInTerminal`。
- **压缩：** 选择“压缩为 ZIP 文件”后立即压缩，不显示对话框。压缩文件保存在所选项目所在的文件夹；项目来自不同文件夹时，保存在首个项目所在的文件夹。选中单个项目时使用该项目的名称，不含原扩展名；选中多项时使用所在文件夹的名称，位于磁盘根目录或来自不同文件夹时使用首个项目的名称。已有同名文件时自动命名为“名称 (2).zip”，序号依次递增，不覆盖，不询问。其他格式由指令栏的“其他格式…” `archive.otherFormats` 打开 [压缩](library.md#压缩) 对话框。
- **压缩文件：** 所选项目均为压缩文件时，“压缩为 ZIP 文件”替换为“解压到此处” `menu.context.extractHere` 和“解压到…” `menu.context.extractTo`。
  - “解压到此处”立即解压到压缩文件所在的文件夹，不显示对话框，位置只读或未连接时不显示。压缩文件的顶层只有一个文件或文件夹时直接解压，`ownFolder` 为 `false`；顶层有多个项目，或尚未取得完整目录时，新建与压缩文件同名的文件夹，`ownFolder` 为 `true`。与现有项目同名时自动命名为“名称 (2)”，不覆盖，不询问。选中多个压缩文件时逐个判断。
  - “解压到…”打开 [解压](library.md#解压) 对话框，仅在选中一个压缩文件时显示。“解压到”中已包含新文件夹的名称，`ownFolder` 为 `false`。
  - 压缩文件受密码保护时，解压前显示 [输入密码](library.md#输入密码) 对话框。
- **磁盘映像与字体：** “打开”之后分别增加“装载” `menu.context.mount`（`hard-drive`）和“安装字体” `menu.context.installFont`（`text-aa`）。
- **图片：** “共享”之后增加“设为桌面背景” `menu.context.setAsWallpaper` 和“打印” `menu.context.print`；其他支持打印的文件只增加“打印”。
- **同步位置：** “共享”之后增加“脱机保存” `menu.context.keepOffline` 和“释放空间” `menu.context.freeUpSpace`。
- **磁盘：** 侧栏与主页中磁盘的菜单项见 [侧栏](../components.md#5-侧栏)，“属性”之后增加“显示系统菜单” `menu.context.showSystemMenu`（`list`）。格式化、检查和重命名驱动器、刻录光盘由该菜单打开，在 Windows 的界面中确认和执行。
- **搜索结果与最近使用：** “预览”之后增加“打开所在位置” `search.openLocation`，快捷方式不再显示 `menu.context.showTarget`。
- **空白处：** 没有选中项目时依次为“新建” `toolbar.new` 子菜单、“粘贴”、“粘贴快捷方式” `menu.context.pasteShortcut` 和“在“{folder}”中搜索” `toolbar.searchHere`；“排序和分组” `toolbar.sortAndGroup`、“视图选项” `toolbar.viewOptions` 子菜单；“全选” `menu.context.selectAll`（`select.all`，Ctrl A）、“反向选择” `menu.context.invertSelection`、“刷新” `menu.context.refresh`（`nav.refresh`，F5）；“添加到收藏”、“在终端中打开”、“复制路径”、“属性”、“显示系统菜单”。各组之间为分隔线。剪贴板中没有文件时，“粘贴”不可用，“粘贴快捷方式”不显示。位置只读或未连接时，“新建”和“粘贴”不可用，“粘贴快捷方式”不显示。

以上未注明图标的项目，图标区域留空。

### 状态

- **不可用：** 剪切、复制、移动到、复制到、重命名、新建、粘贴和删除保留原位置，原因见 [只读与未连接](#只读与未连接)。没有权限时保持可用，执行时的处理见 [管理员权限](#管理员权限)。
- **其他应用读取中：** 子菜单显示“正在读取” `menu.context.otherAppsLoading` 和 14 px 进度环，读取完成后替换为实际内容。没有内容时关闭子菜单并移除该项，移除在菜单下次打开时生效。
- **子菜单展开：** 父项保持 `surface-selected`，子菜单中的定位项使用相同底色，子菜单关闭后父项恢复为普通状态。

### 操作

- 在未选中的项目上单击右键时，先选中该项再打开菜单；在已选中的多项之一上单击右键时，选择不变。
- 鼠标打开时没有定位项。使用菜单键打开时，菜单位于键盘位置项目的左下角，定位在首项。
- 菜单出现时间不超过 [性能预算](../../architecture/performance.md) 中的 50 ms，不等待应用列表和其他应用的读取结果。结果到达后只改变可用状态，不改变项目的数量与位置。
- 执行命令或按 Esc 后，焦点回到文件区域，选择不变。重命名例外，焦点进入名称输入框。

### 窗口尺寸与语言

- 1280 × 720：主菜单位于 442, 112，向上移动至距窗口底部 8，尺寸不变；子菜单位于 710, 450。
- 英文界面的宽度、位置与中文相同。快捷键与文字之间至少保留 12，文字过长时末尾截断。

## 按钮菜单与标签页菜单 `menus`

视图栏按钮、标签和标签页打开的菜单。该原型为 1888 × 700 的展示页，菜单上方的标题和 `surface-app` 底色仅用于标注，不属于界面。

- 原型：[中文](../prototypes/menus.html)、[英文](../prototypes/en/menus.html)
- 参考截图：[浅色](../screenshots/menus.webp)、[深色](../screenshots/menus-dark.webp)
- 功能清单：[2.1 至 2.5、2.8、3.1、3.6 至 3.17、3.20、5.3、5.9、5.10、11.1、11.2](../../architecture/features.md)；负责模块：A（视图、筛选、标签页）、I（新建、标签）

除标签页菜单外，均显示在触发按钮下方 6，与按钮右侧对齐。菜单项的图标、文字和快捷键样式与 [右键菜单](#右键菜单-context-menu) 相同。

### 新建

展示页位置 40, 72，264 × 290。由视图栏的“新建” `toolbar.new` 按钮打开。

| 菜单项 | 图标 | 命令与快捷键 | 显示或可用的条件 |
|---|---|---|---|
| “文件夹” `menu.new.folder` | `folder-plus` | `file.newFolder`，Ctrl Shift N | 始终可用 |
| 分隔线 | | | |
| “文本文档” `menu.new.text`、“Markdown 文档” `menu.new.markdown` | 19 px 文件类型图标 | 无 | 始终显示 |
| “Word 文档” `menu.new.word`、“Excel 工作簿” `menu.new.excel`、“PowerPoint 演示文稿” `menu.new.powerpoint` | 19 px 文件类型图标 | 无 | 系统中登记了对应的新建类型时显示。其他已登记的类型按名称排在其后 |
| 分隔线 | | | |
| “从模板新建” `menu.new.fromTemplate` | `files` | 子菜单 | 始终显示。子菜单列出自定义模板，末项为“管理模板” `menu.new.manageTemplates`；没有模板时只有该项 |
| “从剪贴板新建” `menu.new.fromClipboard` | `clipboard-text` | `file.newFromClipboard`，Ctrl Shift V | 剪贴板中没有文字或图片时不可用，提示“剪贴板中没有可粘贴的内容。” `error.clipboardUnavailable` |

- 新建后立即显示在当前排序的对应位置并进入重命名，默认名称为“新建文件夹” `menu.new.defaultFolderName` 或 `menu.new.defaultFileName`。名称已存在时自动命名为“名称 (2)”，序号依次递增。
- 当前位置只读或未连接时，“新建”按钮不可用，工具提示见 [只读与未连接](#只读与未连接)。没有写入权限时按钮保持可用，执行时的处理见 [管理员权限](#管理员权限)。

### 排序和分组

展示页位置 336, 72，232 × 516。由视图栏的“排序和分组” `tooltip.sortAndGroup` 按钮（`arrows-down-up`）打开。分组标题高 33，内边距 8、10、5，`text-size-caption`，`text-tertiary`。当前项右侧为 16 px `check`，`accent`。

| 分组 | 菜单项 |
|---|---|
| “排序依据” `sort.by` | “名称” `column.name`（`text-aa`）、“修改日期” `column.modified`（`calendar-blank`）、“类型” `column.type`（`file`）、“大小” `column.size`（`database`）、“标签” `column.tags`（`tag`） |
| 方向 | “升序” `sort.ascending`（`sort-ascending`）、“降序” `sort.descending`（`sort-descending`） |
| “分组依据” `sort.groupBy` | “不分组” `sort.groupNone`（`minus`）、“修改日期”（`calendar-blank`）、“类型”（`file`）、“大小”（`database`）、“标签”（`tag`）、“首字母” `group.firstLetter`（`text-aa`） |

- 均没有快捷键。每组单选，选择后立即应用并关闭菜单。已选项目保持选中，并以键盘位置为基准滚动；没有选择时显示首项。
- 更改排序依据时方向恢复默认值：名称、类型、标签为升序，修改日期和大小为降序。
- 当前视图包含拍摄日期、时长等列时，这些列排在“标签”之后。时间线视图中，“分组依据”的项目不可用。
- 设置按文件夹分别保存。结果通过 `aria.live.sorted` 播报。

### 筛选

展示页位置 600, 72，300 × 484。由视图栏的“筛选” `tooltip.filter` 按钮（`funnel-simple`）打开，已启用时按钮的无障碍名称为 `aria.filterActive`。

| 区域 | 位置与尺寸 | 内容 |
|---|---|---|
| “类型” `filter.type` | 每行高 32，多选 | 19 px 复选框（选中为 `accent`）、名称、右侧数量（`text-size-caption`，`text-tertiary`）。依次为“文件夹” `filter.typeFolders`、“文档” `filter.typeDocuments`、“图片” `filter.typeImages`、“音频和视频” `filter.typeMedia`、“压缩文件” `filter.typeArchives`、“代码” `filter.typeCode`、“其他” `filter.typeOther`，数量为 0 的类型不显示 |
| “修改日期” `filter.modified` | 条件高 28，间距 6，单选，自动换行 | “今天” `filter.dateToday`、“过去 7 天” `filter.dateLast7Days`、“过去 30 天” `filter.dateLast30Days`、“自定义…” `filter.dateCustom`。选中为 `action` 底、`action-text` 文字，再次点击取消。样式见 [筛选条件](../components.md#21-筛选条件) |
| “标签” `filter.tags` | 标签高 22，间距 6，多选，自动换行 | 当前文件夹中已使用的 [标签](../components.md#17-标签)，选中时名称前显示 12 px `check`。没有标签时不显示此区域 |
| 底部 | 高 40，内边距 6、6、4、10 | “6 项匹配” `filter.matchCount`（`text-size-label`，`text-tertiary`）、“清除” `filter.clear` 文字按钮、“完成” `filter.done` 主要按钮 52 × 30 |

- 更改后立即筛选，菜单保持打开。同一区域内的条件为“或”，区域之间为“且”。数量按其他区域的条件计算。
- 选择“自定义…”后，在条件下方显示“开始日期” `filter.dateFrom` 和“结束日期” `filter.dateTo` 两个输入框，菜单高度随之增加。输入框接受 `2026/8/1`、`2026-08-01`、`2026年8月1日`、`Aug 1, 2026` 等写法，不提供日历；没有年份时，开始日期为最近一次的该日期，结束日期为开始日期当天或之后的首个该日期。焦点离开后仍不能识别时，输入框下方显示 `filter.dateInvalid`，12 / 20 `danger`，不应用该条件。结束日期早于开始日期时，同样不应用。条件的文字：只有开始日期时为 `ai.searchConditionSince`，开始日期晚于今天时为 `filter.dateStarting`；只有结束日期时为 `ai.searchConditionUntil`；两者均有时为 `ai.searchConditionRange`，为同一天时只显示该日期。
- 没有启用条件时，“清除”不可用。“完成”、Esc 和点击菜单以外的区域均关闭菜单，并保留条件。没有结果时的页面见 [空文件夹](states.md#空文件夹-state-empty) 中的其他空状态。

### 标签

展示页位置 932, 72，240 × 258。由右键菜单的“标签”、操作栏的“标签” `menu.actionBar.tags` 和预览面板中的标签打开。

| 区域 | 位置与尺寸 | 内容 |
|---|---|---|
| 查找框 | 高 36，左右内边距 10 | `magnifying-glass` 15，占位文字“查找或新建标签” `tag.findOrCreate`，`text-size-label`，`text-tertiary`。无描边，打开时获得焦点 |
| 标签 | 每行 228 × 32 | 9 px 圆点（`tag-amber-dot` 等）、名称，已添加的标签右侧为 16 px `check`，`accent`；前 9 个标签中未添加的，右侧为对应的数字键，`text-size-caption`，`text-tertiary` |
| 底部 | 高 32 | `gear-six` 16，“管理标签” `tag.manage`，打开“标签管理” `tag.pageTitle` 页面 |

- 选择后立即添加或移除，菜单保持打开。操作支持撤销。多个所选项目中仅部分包含某标签时，右侧为 `minus`，说明为“部分所选项目包含此标签” `tag.partial`，选择后为全部项目添加。
- 数字键 1 至 9 添加或移除对应的标签（`tag.toggle`），顺序与菜单中的显示顺序一致。查找框中已有文字时，数字作为文字输入，标签右侧不显示数字。
- 输入文字后只显示匹配的标签，支持拼音首字母。没有同名标签时，末行为“新建标签“{name}”” `tag.create`，按 Enter 新建并添加。
- 最多显示 9 行，超出时在标签区域内滚动，查找框和底部位置固定。没有任何标签时只显示查找框和底部。

### 视图选项

展示页位置 1204, 72，300 × 494。由视图栏的密度按钮、空白处右键菜单的“视图选项” `toolbar.viewOptions` 和指令栏打开。密度按钮的显示条件见 [页面](../layout.md#4-页面)。由指令栏打开且没有密度按钮时，位于视图栏右端下方 6。

| 区域 | 位置与尺寸 | 内容 |
|---|---|---|
| “密度” `view.density` | [分段控件](../components.md#3-选择控件) 272 × 34，三段等宽 | “舒适” `view.densityComfortable`、“标准” `view.densityStandard`、“紧凑” `view.densityCompact` |
| 开关 | 每行高 36，左右内边距 10 | “文件夹显示内容预览” `view.folderPreview`、“文件夹排在前面” `view.foldersFirst`、“显示文件扩展名” `view.showExtensions`，默认开；“显示隐藏的项目” `view.showHidden`，默认关，命令为 `view.hidden`，快捷键 Ctrl H |
| “显示的列” `view.visibleColumns` | 每行高 32，19 px 复选框 | “标签” `column.tags`、“类型” `column.type`、“修改日期” `column.modified`、“大小” `column.size`，并列出当前文件夹类型的其他列 |
| 文件夹视图 | 每行高 32，前为分隔线，图标 17，`text-secondary` | “应用到子文件夹” `view.applyToSubfolders`（`folders`）、“恢复此文件夹的默认视图” `view.resetFolderView`（`arrow-counter-clockwise`）。没有自定义设置时后者不可用 |

- 更改立即生效，菜单保持打开。“应用到子文件夹”和“恢复此文件夹的默认视图”执行后关闭菜单。
- “密度”和“显示的列”只在列表视图与双窗格的列表中显示。“名称”列始终显示，不列入菜单。

### 标签页菜单

展示页位置 1536, 72，312 × 290。无障碍名称为“标签页菜单” `tab.menu`。在标签页上单击右键，或焦点位于标签页时按菜单键打开，前者位于光标处，后者位于标签页下方 6。

| 菜单项 | 图标 | 命令与快捷键 | 可用条件 |
|---|---|---|---|
| “新建标签页” `tab.new` | `plus` | `tab.new`，Ctrl T | 始终可用 |
| “复制标签页” `tab.duplicate` | `copy` | 无 | 始终可用 |
| “在双窗格中打开” `tab.openInSplitView` | `columns` | `view.split`，Ctrl \ | 标签页为文件夹，且窗口宽度符合 [双窗格](../layout.md#7-双窗格) 的要求 |
| “移到新窗口” `tab.moveToNewWindow` | `app-window` | 无 | 标签页多于一个 |
| 分隔线 | | | |
| “固定标签页” `tab.pin` | `push-pin` | 无 | 始终可用，已固定时为“取消固定标签页” `tab.unpin` |
| 分隔线 | | | |
| “关闭标签页” `tab.close` | `x` | `tab.close`，Ctrl W | 始终可用 |
| “关闭其他标签页” `tab.closeOthers` | `x-square` | 无 | 存在其他未固定的标签页，固定的标签页不受影响 |
| “重新打开已关闭的标签页” `tab.reopenClosed` | `clock-counter-clockwise` | `tab.reopen`，Ctrl Shift T | 存在已关闭标签页的记录 |

菜单作用于被单击的标签页，不切换当前标签页。条件不满足的项目以不可用状态保留。

### 操作

- 使用鼠标打开时没有定位项。使用 Enter 或空格键打开时定位在首项，标签菜单的焦点位于查找框。
- 方向键在菜单项、复选框和条件之间移动，空格键或 Enter 切换。Tab 在筛选和视图选项的各区域之间循环，在其他菜单中关闭菜单。
- 关闭后焦点回到触发按钮；由右键菜单打开时回到文件区域。

### 窗口尺寸与语言

- 各菜单的宽度在两种语言和所有窗口尺寸下相同。英文的“过去 30 天”条件移到第二行，筛选菜单的高度不变。
- 窗口高度不足以显示完整菜单时，视图选项和筛选在内部滚动，筛选的底部位置固定。
- 双窗格中每个窗格各有一组筛选、排序和分组按钮，菜单作用于所在窗格。

## 传输 `transfers`

显示复制、移动、压缩、解压和删除任务的进度与历史。点击侧栏的“传输” `nav.transfers`、进度通知或完成通知时打开。

- 原型：[中文](../prototypes/transfers.html)、[英文](../prototypes/en/transfers.html)、[1280 × 720](../prototypes/1280x720/transfers.html)
- 参考截图：[浅色](../screenshots/transfers.webp)、[深色](../screenshots/transfers-dark.webp)
- 功能清单：[5.12 至 5.17、5.20](../../architecture/features.md)；负责模块：C（任务）、I（界面）

### 结构

标签页与侧栏图标为 `arrows-left-right`，侧栏右侧数字为进行中的任务数。路径栏只显示“传输”。没有视图栏和预览面板，内容宽 1100，纵向滚动。

| 区域 | 位置与尺寸 | 内容 |
|---|---|---|
| 标题 | 300, 104，高 44 | “传输” `transfer.title`，`text-size-title`；右侧 14 为摘要 `transfer.summary`，`text-size-body`，`text-tertiary`，基线对齐 |
| 速度限制 | 1169, 114，107 × 32 | [次要按钮](../components.md#2-按钮)，`gauge` 16、“不限速” `transfer.limitNone`、`caret-down` 11 |
| 全部暂停 | 1298, 114，102 × 32 | 次要按钮，`pause` 15、“全部暂停” `transfer.pauseAll`，与左侧间距 22 |
| 主要任务卡片 | 300, 168，1100 × 243 | `radius-panel`，1 px `ring` 描边 |
| 卡片头部 | 高 78，内边距 18、20、14，间距 14 | 36 px 文件图标；名称 `transfer.copyName`，`text-size-heading`，600；来源与目标，`text-size-label`，`text-secondary`，中间为 13 px `arrow-right`；百分比 `text-size-panel`，行高 26；剩余时间 `transfer.timeLeftMinutes`，`text-size-caption`，`text-tertiary`；暂停（`pause`，`tooltip.pauseTransfer`）与取消（`x`，`tooltip.cancelTransfer`）按钮 34 × 34，1 px `ring`，间距 14 |
| 速度曲线 | 300, 246，1100 × 120 | 横轴为已完成的比例，纵轴为速度，曲线为 2 px `accent`，下方以 `accent` 由 20% 渐变至 2%；当前位置为 1.5 px `accent` 竖线，未完成部分为 `surface-well` |
| 数据 | y 366，高 45，内边距 12、20，间距 28 | 上沿 1 px `line`，`text-size-label`。名称为 `text-tertiary`，值为 `text-primary`：“速度” `transfer.speed`、“已完成” `transfer.completed` 与 `transfer.completedValue`、“项目” `transfer.items` 与 `transfer.itemsValue`；右端为当前文件 `transfer.currentCopying`，`text-secondary` |
| 其他任务 | 300, 411，1100 × 60 | 28 px 文件图标；名称 `transfer.extractName`，`text-size-body`，500；来源与目标 `text-size-label`；右侧 x 1056 宽 240 为速度与剩余时间 `transfer.speedAndTimeLeftSeconds`、百分比（均为 `text-size-caption`）和 4 px [进度条](../components.md#18-进度)；暂停 1330、取消 1372，均为 28 × 28 |
| 待处理横幅 | 300, 485，1100 × 64，间距 14 | 列表内的 [提示横幅](../components.md#22-选项卡横幅与设置行)，`tag-amber-soft` 底、`tag-amber` 文字，圆角 12；`warning-circle` 20；标题 `transfer.conflictTitle`，`text-size-body`，500；说明 `transfer.conflictDescription`，`text-size-label`；“处理” `transfer.conflictReview` 主要按钮 56 × 32 |
| 已完成标题 | y 575，高 22 | “已完成” `transfer.completed`，`text-size-heading`，600 |
| 记录 | 自 y 603，每行 61，含 1 px `line` | 文件图标、名称、来源与目标；大小 x 1162 宽 90、时间 x 1266 宽 92，右对齐，`text-size-label`，`text-tertiary`；状态图标 18，区域宽 28 |

### 数据

- 任务与进度来自文件操作引擎，速度取最近 3 秒的平均值，界面每秒最多更新 4 次。剩余时间的规则见 [进度](../components.md#18-进度)。
- 主要任务为最早开始的进行中任务。其完成后，下一项进行中的任务移入卡片。只有一项任务时没有其他任务行。
- 名称按操作类型使用 `transfer.copyName`、`transfer.moveName`、`transfer.extractName`、`transfer.compressName`、`transfer.deleteName`；多个项目使用 `transfer.copyCount`、`transfer.moveCount`、`transfer.compressCount`、`transfer.deleteCount`。当前文件对应 `transfer.currentMoving`、`transfer.currentExtracting`、`transfer.currentVerifying`。
- 摘要中的待处理项数为显示横幅的任务数。没有待处理项时使用 `transfer.summaryActive`，没有进行中的任务和待处理项时不显示。
- 名称末尾截断；路径按 [长度与截断](../copy.md#6-长度与截断) 折叠，保留首段和末两段；当前文件名从中间截断，保留扩展名，最宽 360。
- 记录按完成时间由近到远排列，重新启动应用后仍然保留，直到用户清除。清除记录不影响撤销。时间格式见 [日期、数字与大小](../copy.md#4-日期数字与大小)。

### 状态

| 状态 | 表现 |
|---|---|
| 计算大小 | 剩余时间处为“正在计算大小” `transfer.preparing`，进度条循环移动，曲线区域为 `surface-well` |
| 等待 | “等待中” `transfer.statusWaiting`，不显示百分比 |
| 已暂停 | “已暂停” `transfer.statusPaused`，进度条、曲线与竖线为 `text-tertiary`，按钮为 `play`，提示“继续” `tooltip.resumeTransfer` |
| 校验 | 当前文件为 `transfer.currentVerifying`，完成后记录显示“已校验” `transfer.statusVerified` |
| 同名文件 | 传输开始后发现同名文件时，其他项目先完成，随后显示横幅。移动时使用 `transfer.conflictTitleMove`、`transfer.conflictDescriptionMove`。点击“处理”打开 [同名文件](#同名文件-conflict) |
| 部分失败 | 显示尺寸与圆角相同的横幅，`tag-rose-soft` 底、`tag-rose` 文字，标题为 `transfer.failedTitle` 或 `transfer.failedTitleMove`，操作为“查看详细信息” `common.viewDetails`。展开后每个文件占一行，显示原因及“重试” `common.retry`、“跳过” `common.skip`，只作用于该文件。`ops.retryFailed` 只能重试整个任务，实现前须补充逐个文件的契约 |
| 权限不足 | 部分项目没有权限时，其他项目先完成，随后显示外观与“同名文件”相同的横幅，标题“{count} 个项目需要管理员权限” `transfer.elevateTitle`，说明 `transfer.elevateDescription`，操作为“以管理员身份重试” `error.accessDeniedAction`（`ops.retryElevated`）。等待授权和执行期间按钮为处理中状态，全部完成后移除横幅。不允许访问受保护的文件夹时，操作改为“查看详细信息” `common.viewDetails`。其他规则见 [管理员权限](#管理员权限) |
| 校验未通过 | 未通过校验的副本已移除，源文件和目标位置的原有文件保持不变。任务结束后显示外观与“部分失败”相同的横幅，标题 `error.transferVerifyFailed`，操作为“重新复制” `error.transferVerifyFailedAction`。多个文件未通过时按“部分失败”显示，各文件的原因为 `error.transferVerifyFailed`。记录的状态为“未完成” `transfer.statusFailed` |
| 多种待处理情况 | 同一任务的横幅依次为同名文件、权限不足、部分失败、校验未通过，上下间距 14 |
| 暂时中断 | 网络断开为 `error.networkLost`，磁盘移除为 `error.driveRemoved`，空间不足为 `error.diskFull`，在任务行下方显示原因与对应操作，任务为已暂停。空间不足而已有项目写入目标位置，或操作为还原、同步和还原历史版本时，不能更改目标位置，改为 `error.diskFullStarted`，操作为“继续传输” `error.diskFullStartedAction` |
| 现有文件不能移到回收站 | 未经用户同意永久删除的现有文件不替换，计入失败的项目，原因为“现有文件不能移到回收站，因此未替换。” `error.notReplaced` |
| 文件被占用 | `error.fileInUseBy`，无法确定应用时为 `error.fileInUse` |
| 已取消、未完成 | 记录的状态为“已取消” `transfer.statusCanceled`（`text-tertiary`）或“未完成” `transfer.statusFailed`（`danger`，`warning-circle`） |
| 没有任务和记录 | 标题下为“没有传输任务” `state.transfersEmpty.title` 和 `state.transfersEmpty.description`，版式与 [空文件夹](states.md#空文件夹-state-empty) 相同，图标底板内为 `arrows-left-right`，不显示速度限制和全部暂停 |

### 操作

- 速度限制菜单为“不限速”、“不超过 10 MB/s”、“不超过 50 MB/s”、“不超过 100 MB/s”（均为 `transfer.limitValue`）和“自定义…” `transfer.limitCustom`，当前项带 `check`，对全部任务立即生效。选择“自定义…”后，菜单内容替换为标题“自定义限速” `transfer.limitCustomTitle`、输入框“最高速度（MB/s）” `transfer.limitCustomLabel` 和“应用” `common.apply` 按钮，输入框获得焦点。数值为不小于 1 的整数，Enter 应用并关闭，Esc 返回菜单。
- “全部暂停”执行后变为“全部继续” `transfer.resumeAll`，图标为 `play`。没有进行中的任务时不显示。
- 取消任务时显示 `dialog.cancelTransfer.title` 确认对话框，说明为 `dialog.cancelTransfer.description`，尚未复制项目时为 `dialog.cancelTransfer.descriptionNone`，默认焦点为“继续传输” `dialog.cancelTransfer.keep`。对话框显示期间传输继续进行。
- “全部取消” `transfer.cancelAll` 先显示确认对话框，标题“取消全部传输？” `dialog.cancelAllTransfers.title`，说明 `dialog.cancelAllTransfers.description`，`{count}` 为进行中、等待和已暂停的任务数，按钮为“继续传输” `dialog.cancelTransfer.keep` 和“全部取消” `dialog.cancelAllTransfers.confirm`，默认焦点为“继续传输”。确认后逐个取消任务，已完成的项目保留在目标位置。
- 双击记录，或在记录上按 Enter，打开目标位置并选中项目。记录的右键菜单为“打开目标位置” `transfer.openDestination`、“复制路径” `menu.context.copyPath` 和“清除已完成的记录” `transfer.clearCompleted`。任务的右键菜单为暂停或继续、取消和“全部取消”。
- 关闭最后一个窗口时，存在进行中的任务则显示 `dialog.closeWhileTransferring.title` 对话框。
- 打开页面时焦点位于主要任务。Tab 顺序为速度限制、全部暂停、各任务、横幅、记录；任务内使用左右方向键在暂停与取消之间移动。
- 曲线的无障碍名称为 `aria.speedChart`，进度条为 `aria.transferProgress`。进度每增加 25% 播报一次 `aria.live.transferProgress`，完成和失败分别播报 `aria.live.transferDone`、`aria.live.transferFailed`。

### 窗口尺寸与语言

- 1280 × 720：标题 252, 96，高 36；右侧按钮 y 100；内容宽 996；卡片 y 152，高 218，曲线高 94；其他任务行高 54；横幅 y 438，高 64；记录每行 55。
- 内容宽度不大于 560 时，其他任务的进度列宽 160，记录不显示大小列。
- 英文界面的时间列宽 138，左移至 x 1220，大小列随之左移。

## 同名文件 `conflict`

选择目标位置已有同名文件时的处理方式。拖放、粘贴、移动到、复制到、还原和解压到指定位置时，按发现同名文件的时间处理：

| 发现时间 | 处理方式 |
|---|---|
| 开始传输前，尚未写入任何项目 | 操作由当前窗口发起时，立即打开本对话框，关闭后才开始传输。其他操作按开始传输后处理 |
| 开始传输后 | 其他文件先行处理，不弹出对话框。在 [传输](#传输-transfers) 页显示横幅，并显示通知，正文为 `transfer.conflictTitle` 或 `transfer.conflictTitleMove`，操作为“处理” `transfer.conflictReview`。点击任一处的“处理”后打开本对话框 |

- 原型：[中文](../prototypes/conflict.html)、[英文](../prototypes/en/conflict.html)、[1280 × 720](../prototypes/1280x720/conflict.html)
- 参考截图：[浅色](../screenshots/conflict.webp)、[深色](../screenshots/conflict-dark.webp)
- 功能清单：[5.12](../../architecture/features.md)；负责模块：C（比较与处理）、I（界面）

### 结构

| 区域 | 位置与尺寸 | 内容 |
|---|---|---|
| 对话框 | 380, 72，680 × 756 | `surface-raised`、`radius-dialog`，遮罩为 `scrim`，背景为传输页。内容内边距 24、28、0 |
| 标题 | 408, 96，高 28 | “目标位置已有同名文件” `conflict.title`，`text-size-panel` |
| 说明 | y 128，高 20 | `conflict.description`，`text-size-body`，`text-secondary` |
| 文件对比 | y 168，两栏各宽 302，间距 20 | 左为要复制的文件，右为现有文件 |
| 预览图 | 302 × 156，`radius-preview` | 图片裁切填满。其他文件显示首页或内容；没有预览时为 `surface-well` 底和 64 px 文件图标 |
| 栏标题 | y 338，高 22 | “要复制的文件” `conflict.incoming`、“现有文件” `conflict.existing`，`text-size-body`，600；[标签](../components.md#17-标签) “较新” `conflict.newer`（`tag-green`）或“较旧” `conflict.older`（`tag-amber`） |
| 属性 | y 366 起，三行，每行高 28 | 名称列宽 72，`text-tertiary`；“修改日期” `conflict.modified`、“大小” `conflict.size`、“尺寸” `conflict.dimensions`，`text-size-label`。两侧不同的值为 600，相同的值为 400 |
| 内容比对 | y 460，高 20，图标与文字间距 7 | `not-equals` 16 与“两个文件的内容不同” `conflict.contentDifferent`，`text-size-label`，`text-secondary` |
| 选项 | y 498 起，四项，624 × 54，间距 8 | [选项卡片](../components.md#22-选项卡横幅与设置行)，左右内边距 16，单选 20，间距 13；标题 `text-size-body`，500；说明 `text-size-caption`，`text-secondary`；右端为按键数字，`text-size-caption`，`text-tertiary` |
| 底部 | y 752，高 76，内边距 16、28、24 | 20 px 复选框与“对其余 {count} 项执行相同操作” `conflict.applyToRest`；“取消” `common.cancel` 906, 768，56 × 36；“继续” `common.continue` 972, 768，60 × 36，主要按钮 |

### 数据

| 选项 | 说明 | 键 |
|---|---|---|
| “替换现有文件” `conflict.replace` | “使用要复制的文件” `conflict.replaceIncoming` | 1 |
| “保留两个文件” `conflict.keepBoth` | “新文件命名为“{name}”” `conflict.keepBothDescription`，显示实际将使用的名称 | 2 |
| “跳过” `conflict.skip` | “不复制此文件” `conflict.skipDescription` | 3 |
| “使用较新的文件” `conflict.useNewer` | “现有文件较旧时替换，否则跳过” `conflict.useNewerDescription`，对其余项目逐个比较修改日期 | 4 |

- 移动时，说明使用 `conflict.descriptionMove`，左栏标题使用 `conflict.incomingMove`，替换的说明使用 `conflict.replaceIncomingMove`，跳过的说明使用 `conflict.skipDescriptionMove`。从回收站还原时使用移动的文案，解压时使用复制的文案。
- 文件名和文件夹名从中间截断，保留扩展名，完整名称在工具提示中显示。日期显示到分钟。没有尺寸的文件不显示该行，音频和视频改为“时长” `column.duration`。
- 内容比对的结果由文件操作引擎提供。内容相同时为 `check` 与“两个文件的内容相同” `conflict.contentSame`。
- 两侧日期相同时，不显示“较新”和“较旧”，“使用较新的文件”的结果为跳过。
- 同名文件夹使用标题 `conflict.folderTitle`，首个选项为“合并文件夹” `conflict.folderMerge` 与 `conflict.folderMergeDescription`，其后为保留两者和“跳过”，对应数字键 1 至 3。不显示预览图、内容比对和“使用较新的文件”。
- 一侧为文件、另一侧为文件夹时，标题按现有项目为 `conflict.title` 或 `conflict.folderTitle`，不显示预览图、内容比对和“使用较新的文件”。现有项目为文件夹时，首个选项为“替换现有文件夹” `conflict.replaceFolder`，说明为“文件夹及其全部内容将移到回收站” `conflict.replaceFolderDescription`。
- 任意一侧为文件夹时，“保留两个文件”改为“保留两个项目” `conflict.keepBothItems`。现有项目为文件夹时，右栏标题为“现有文件夹” `conflict.existingFolder`。要复制的项目为文件夹时，左栏标题和说明改用下表的文案：

| 位置 | 复制 | 移动 |
|---|---|---|
| 左栏标题 | “要复制的文件夹” `conflict.incomingFolder` | “要移动的文件夹” `conflict.incomingFolderMove` |
| “替换现有文件”的说明 | “使用要复制的文件夹” `conflict.replaceIncomingFolder` | “使用要移动的文件夹” `conflict.replaceIncomingFolderMove` |
| “保留两个项目”的说明 | “新文件夹命名为“{name}”” `conflict.keepBothFolderDescription` | 与复制相同 |
| “跳过”的说明 | “不复制此文件夹” `conflict.skipFolderDescription` | “不移动此文件夹” `conflict.skipFolderDescriptionMove` |

**不能移到回收站的现有项目：** 位于网络位置、没有回收站的可移动磁盘或已停用回收站的磁盘，或超过回收站的容量上限时，替换后不能恢复。容量上限未知时，按不能移到回收站处理。这些项目按以下规则显示：

- “替换现有文件”的说明改为“现有文件将永久删除，无法撤销” `conflict.replaceForGood`，“使用较新的文件”的说明改为“现有文件较旧时将其永久删除并替换，否则跳过” `conflict.useNewerForGood`，颜色均为 `danger`。选中其中一项时，“继续”改为[危险按钮](../components.md#2-按钮)。现有文件不比要复制的文件旧时，“使用较新的文件”的结果为跳过，仍使用原来的说明和主要按钮。
- “继续”为危险按钮时，复选框改为未选中，文字改为“对其余全部文件执行相同操作，包括文件夹中和之后发现的文件” `conflict.applyToRestForGood`，由用户决定是否用于其余项目；改选其他选项后，恢复原来的文字与状态。此时复选框与文字位于 36 高的区域上部，行高 20，其下 16 为说明的位置；重新选中复选框后，在该位置显示“不能移到回收站的现有文件将永久删除” `conflict.restForGood`，12 / 16 `danger`，复选框、文字与底部高度均不变。
- 现有项目为文件夹时，不提供“替换现有文件夹”。

### 状态

- **初始：** 选中“保留两个文件”，复选框选中。文件夹选中“合并文件夹”。
- **比对中：** 内容比对处为 14 px 进度环与“正在比对内容” `conflict.contentComparing`，选项和按钮正常使用。文件大小不同时不读取内容，直接显示内容不同。
- **选中：** 1.5 px `accent` 描边和 `accent-soft` 底。
- **读取预览：** 预览图位置为 `surface-track` 占位，属性读取完成后即响应操作，不等待预览图。
- **只有一项或为最后一项：** 不显示复选框，底部按钮位置不变。
- **其余项目：** 未显示 `conflict.restForGood` 时，对其余项目执行替换或使用较新的文件，不包括不能移到回收站的现有文件，这些文件仍逐个询问。现有的文件夹始终不按此方式替换：两侧均为文件夹时合并，一侧为文件时仍逐个询问。“其余项目”包括已发现的项目、合并文件夹后在其中发现的文件，以及之后出现的同名文件，`conflict.applyToRest` 中的数量只计算已发现的项目。
- **文件已变化：** 点击“继续”前文件被更改时，更新对比内容并保留所选选项。更新后“继续”应为危险按钮，或所选选项不再提供时，改为选中保留两者，取消选中复选框，焦点移至该选项。文件已不存在时跳过该项。

### 操作

- 初始焦点位于选中的选项。Tab 顺序为选项组、复选框、取消、继续。上下方向键切换选项，1、2、3、4 直接选中对应选项（`conflict.choose`），焦点同时移至该选项，Enter 执行“继续”。每个数字键始终对应同一选项，未提供该选项时不执行操作：2 始终为保留两者，3 始终为“跳过”。
- “继续”为危险按钮时，焦点位于选项或复选框上按 Enter 不执行操作，须将焦点移至“继续”后按 Enter，或点击该按钮。按住 Enter 不重复执行。
- 选择“继续”后显示下一个同名文件，选项恢复为初始选择，复选框沿用点击“继续”时的状态，焦点位于选中的选项，对话框位置和尺寸不变。复选框选中时，其余项目按所选方式处理；仍须逐个询问的项目继续显示，全部处理后关闭。
- 开始传输前打开时，“取消”和 Esc 取消整个操作（`ops.cancel`），不更改任何文件。由传输页或通知打开时，“取消”和 Esc 只关闭对话框，未处理的项目保留在横幅中，已处理的结果不撤回。点击遮罩不关闭。
- 由文件区域的操作打开时，关闭后焦点回到文件区域。由传输页打开时，焦点回到“处理”按钮；横幅已消失时回到主要任务。
- 替换操作支持撤销，撤销后从回收站恢复原文件。已永久删除的文件不能恢复，撤销时保留该位置的新文件，不使两者都不存在；原文件已从回收站中清除时相同。操作中没有可撤销的内容时，通知不含“撤销”。
- 重做不沿用永久删除的同意。重做时须永久删除现有文件的项目不替换，按[部分失败](#传输-transfers)处理，原因为 `error.notReplaced`。

### 窗口尺寸与语言

- 1280 × 720：窗口高度低于 800 时，对话框高 654，位于 300, 33。预览图高 96；内容比对 y 361；选项 y 393 起，每项高 46，间距 6；底部按钮 y 627。
- 窗口高度低于 686 时，标题和底部固定，中间内容滚动，每次显示文件时滚动至选中的选项完整可见。低于 600 时不显示预览图。
- 英文界面的属性名称列宽 88，“取消”为 74.5 × 36，“继续”为 92.5 × 36。

## 永久删除确认 `delete-confirm`

确认不经过回收站的删除操作。按 Shift Delete、在回收站中删除，或从没有回收站的位置删除时出现。

- 原型：[中文](../prototypes/delete-confirm.html)、[英文](../prototypes/en/delete-confirm.html)、[1280 × 720](../prototypes/1280x720/delete-confirm.html)
- 参考截图：[浅色](../screenshots/delete-confirm.webp)、[深色](../screenshots/delete-confirm-dark.webp)
- 功能清单：[5.7、5.8、7.3](../../architecture/features.md)；负责模块：C（删除）、I（界面）

### 结构

| 区域 | 位置与尺寸 | 内容 |
|---|---|---|
| 对话框 | 470, 287，500 × 325 | `surface-raised`、`radius-dialog`，遮罩为 `scrim`，背景为双窗格。高度由内容决定，内边距 26、28、0 |
| 标题 | 高 28 | “永久删除 {count} 个项目？” `dialog.delete.title`，单项为 `dialog.delete.titleOne`，`text-size-panel` |
| 说明 | 上间距 6，行高 22 | `dialog.delete.descriptionNetwork`，`text-size-body`，`text-secondary` |
| 项目列表 | 上间距 14，1 px `line` 后内边距 8；每行高 48，间距 12 | 缩略图 46 × 34，圆角 7；名称 `text-size-body`，500；右侧大小 `text-size-label`，`text-tertiary` |
| 底部 | 内边距 16、28、24 | “共 34.7 MB” `dialog.delete.total`，`text-size-label`，`text-tertiary`；“取消” `common.cancel` 765, 552.5，56 × 36；“永久删除” `dialog.delete.confirm` 831, 552.5，111 × 36，[危险按钮](../components.md#2-按钮)，`trash` 16 |

### 数据

- 说明按位置选择：本地磁盘为 `dialog.delete.description`，网络位置为 `dialog.delete.descriptionNetwork`，可移动磁盘为 `dialog.delete.descriptionRemovable`，超过回收站容量为 `dialog.delete.descriptionTooLarge`，在移到回收站以 `noRecycleBin` 失败后打开，只列出未能移到回收站的项目。
- 列表按当前排序显示前 3 项，其余合并为一行“另有 {count} 个项目” `dialog.delete.moreItems`，高 32，`text-size-label`，`text-tertiary`。文件没有缩略图时显示 28 px 文件图标，文件夹显示文件夹图标和总大小。
- 名称从中间截断，保留扩展名。总大小包含未列出的项目。

### 状态

- **计算大小：** 底部显示“正在计算大小” `transfer.preparing`，按钮立即可用。
- **删除中：** 对话框立即关闭，项目保留在列表中，完成后移除并显示 `toast.deleted`，不含撤销。预计超过 2 秒的任务显示在 [传输](#传输-transfers)，名称为 `transfer.deleteName` 或 `transfer.deleteCount`。
- **失败：** 未删除的项目保留，错误通知说明原因，文件被占用为 `error.deleteInUse`。没有权限时按 [管理员权限](#管理员权限) 处理。

### 操作

- 默认焦点为“取消”，按 Enter 取消。Tab 在“取消”与“永久删除”之间循环，左右方向键同样有效。Esc 取消，点击遮罩不关闭。
- 触发方式为 `file.delete`（Shift Delete）；在回收站中为 `file.recycle`（Delete）；在网络位置、可移动磁盘上，Delete 同样打开本对话框。
- 取消后焦点和选择回到原项目。删除后焦点移到原位置的下一个项目，不选中。
- 清空回收站见 [清空回收站](library.md#清空回收站-recycle-bin-empty)。启用“移到回收站前确认”时使用 `dialog.recycle.title`，主要按钮为普通样式，底部左侧为“不再询问” `dialog.recycle.dontAskAgain` 复选框。

### 窗口尺寸与语言

- 1280 × 720：对话框位于 390, 197，尺寸不变。
- 英文说明为两行，对话框高 347。“取消”宽 74.5，“永久删除”宽 186。

## 属性 `properties`

查看和更改文件的属性、权限、历史版本与校验值。选中项目后按 Alt Enter，或在右键菜单中选择“属性”时打开。

- 原型：[中文](../prototypes/properties.html)、[英文](../prototypes/en/properties.html)、[1280 × 720](../prototypes/1280x720/properties.html)
- 参考截图：[浅色](../screenshots/properties.webp)、[深色](../screenshots/properties-dark.webp)
- 功能清单：[5.16、8.3、8.6 至 8.10](../../architecture/features.md)；负责模块：F（系统属性）、C（校验值与更改）、I（界面）

### 结构

| 区域 | 位置与尺寸 | 内容 |
|---|---|---|
| 对话框 | 440, 135，560 × 630 | `surface-raised`、`radius-dialog`，遮罩为 `scrim`，背景为列表页 |
| 预览 | 468, 161，96 × 64，圆角 3 | 文件首页或图片，`shadow-paper`；没有预览时为 48 px 文件图标 |
| 名称 | 582, 157，高 28 | `text-size-panel`，扩展名颜色不变；其后为 `pencil-simple` 16 图标按钮，28 × 28，提示“重命名” `tooltip.rename` |
| 类型 | y 189，高 22 | [标签](../components.md#17-标签) 与类型 `preview.typeWithPages`，`text-size-label`，`text-tertiary` |
| 关闭 | 956, 157，28 × 28 | `x` 16，提示“关闭” `tooltip.closeDialog` |
| 选项卡 | y 241，高 41，间距 22 | [选项卡](../components.md#22-选项卡横幅与设置行)：“常规” `properties.tabGeneral`、“权限” `properties.tabPermissions`、“历史版本” `properties.tabVersions`、“校验值” `properties.tabChecksums` |
| 内容 | y 282 至 689，内边距 14、28、0 | 每行高 34，名称列宽 92，`text-tertiary`，间距 12，`text-size-label`；分组之间为 1 px `line`，上下间距 14。超出时内部滚动 |
| 底部 | 高 76，内边距 16、28、24 | “取消” `common.cancel` 846, 705，56 × 36；“保存” `common.save` 912, 705，60 × 36，主要按钮 |

### 数据

**常规** 自上而下为三组：

1. “打开方式” `properties.opensWith`，应用名称，右端为“更改” `properties.change` 按钮（48 × 28）；“位置” `properties.location`，右端为 `copy` 图标按钮，提示“复制路径” `tooltip.copyPath`；“大小” `properties.size` 和“占用空间” `properties.sizeOnDisk`，格式为 `properties.sizeWithBytes`。
2. “创建时间” `properties.created`、“修改时间” `properties.modified`、“访问时间” `properties.accessed`，显示到分钟。
3. “只读” `properties.readOnly`、“隐藏” `properties.hidden`，[开关](../components.md#3-选择控件) 位于右端，更改随“保存”生效。

- 文档、图片和音视频在第 2 组之后增加一组：“标题” `properties.editTitle` 和“作者” `properties.editAuthor` 为 [文本输入](../components.md#4-文本输入)，“评分” `properties.editRating` 为 5 个 `star`，再次点击当前评分时清除。只显示该文件类型支持写入的属性，没有时不显示该组。
- 路径按 [长度与截断](../copy.md#6-长度与截断) 折叠，保留首段和末两段，完整路径在工具提示中显示。
- 文件夹更改“只读”或“隐藏”后，在其下方显示复选框“同时应用到子文件夹和其中的文件” `properties.applyToContents`，默认不选中。
- “更改”直接打开 Windows 的应用选择界面，更改对该类型的全部文件生效，不计入“保存”和撤销。返回后更新应用名称。
- 文件夹不显示“打开方式”一行和“校验值”选项卡，增加“包含” `properties.contains`，格式为 `properties.containsValue`，包括各级子文件夹中的项目，计算期间显示已统计的数量。部分子文件夹无法读取时，在“包含”下方显示 `common.foldersNotCounted`，12 / 20 `text-tertiary`，“大小”与“占用空间”使用 `common.sizeAtLeast`。
- 选中多项时，标题为 `properties.multiTitle`，不显示重命名按钮，大小为合计；各项的值不同时，“只读”和“隐藏”改为 20 px 复选框并显示部分选中，其他属性不显示值。多选时没有“历史版本”和“校验值”。

**其他选项卡** 原型未显示，按以下规定实现，行高、列宽与“常规”相同。

| 选项卡 | 内容 |
|---|---|
| 权限 | “所有者” `properties.owner`；表格列为“用户或组” `properties.permissionAccount`、“完全控制” `properties.permissionFull`、“修改” `properties.permissionModify`、“读取” `properties.permissionRead`，允许为 16 px `check`；末尾为“高级权限设置…” `properties.permissionAdvanced` 次要按钮，打开 Windows 的权限窗口 |
| 历史版本 | 每行为时间与大小，右侧为“打开此版本” `properties.versionOpen` 和“还原此版本” `properties.versionRestore`；没有版本时显示“没有可用的历史版本” `properties.versionsEmpty`。当前文件不能移到回收站时，“还原此版本”不可用，工具提示为 `properties.versionRestoreUnavailable` |
| 校验值 | MD5、SHA-1、SHA-256、SHA-512 各一行，值使用等宽字体，右侧为复制按钮；“计算校验值” `properties.checksumCalculate` 按钮；输入框的占位文字为“粘贴校验值以进行比对” `properties.checksumCompare` |

### 状态

- **读取中：** 名称、位置、日期立即显示，大小、权限和历史版本在读取完成后填入，300 ms 后仍未完成的值显示 `surface-track` 占位。
- **保存：** 名称、标题、作者、评分、只读和隐藏的更改在按下“保存”后一次提交，记录为一次可撤销的操作。没有更改时，“保存”只关闭对话框。标题、作者和评分的撤销须先补充契约；补充之前，更改其中任意一项后，底部左侧显示“标题、作者和评分的更改不能撤销。” `properties.detailsNotUndone`，12 / 20 `text-tertiary`，撤销只恢复名称、只读和隐藏。
- **位置只读或未连接：** 重命名按钮、输入框、评分和开关不可用，工具提示见 [只读与未连接](#只读与未连接)。
- **没有权限：** 各控件保持可用，按下“保存”后按 [管理员权限](#管理员权限) 处理，确认对话框叠放在属性之上。取消后属性保持打开，未保存的更改保留。
- **放弃更改：** 有未保存的更改时，关闭前显示确认对话框，叠放在属性之上，两者之间显示遮罩。标题“放弃未保存的更改？” `properties.discardTitle`，说明 `properties.discardDescription`，选中多项时不显示说明；按钮为“取消” `common.cancel` 和主要按钮“放弃更改” `properties.discardConfirm`，默认焦点为“取消”。“取消”和 Esc 返回属性，焦点回到原控件，更改保留；“放弃更改”关闭两个对话框。
- **计算校验值：** 显示进度条和 `properties.checksumCalculating`，按钮变为“停止” `common.stop`。切换选项卡时继续，关闭对话框时停止。
- **比对结果：** 一致为 `check-circle`、`success` 和 `properties.checksumMatch`；不一致为 `warning-circle`、`danger` 和 `properties.checksumMismatch`。
- **保存失败：** 对话框保持打开，在底部上方以横幅说明原因，未保存的更改保留。

### 操作

- 打开时焦点位于当前选项卡。Tab 顺序为重命名、关闭、选项卡、内容、取消、保存。左右方向键切换选项卡。
- Enter 执行“保存”，焦点位于按钮时执行该按钮。Esc、“取消”、关闭按钮和点击遮罩关闭属性，有未保存的更改时先确认，见“放弃更改”。关闭后焦点回到文件区域的原项目。
- 点击重命名按钮后，名称变为输入框并选中扩展名以外的部分，检查规则与列表中的 [重命名](../components.md#重命名) 相同。
- 由 [没有访问权限](states.md#没有访问权限-state-denied) 页面打开时，直接显示“权限”选项卡。

### 窗口尺寸与语言

- 1280 × 720：对话框位于 360, 45，尺寸不变。四种选项卡的对话框高度相同，切换时按钮位置不变。
- 英文界面的名称列宽 138，“更改”宽 70，“取消”宽 74.5，“保存”宽 65。
