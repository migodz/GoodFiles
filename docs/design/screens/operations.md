# 菜单、传输与对话框

本文规定右键菜单、各按钮菜单、传输页、同名文件对话框、永久删除确认和属性对话框的结构、数据与行为。坐标和尺寸在 1440 × 900 的中文原型中测得，单位为 px。

- [右键菜单](#右键菜单-context-menu)
- [按钮菜单与标签页菜单](#按钮菜单与标签页菜单-menus)
- [传输](#传输-transfers)
- [同名文件](#同名文件-conflict)
- [永久删除确认](#永久删除确认-delete-confirm)
- [属性](#属性-properties)

菜单与对话框的通用外观和行为见 [菜单](../components.md#13-菜单) 与 [对话框](../components.md#14-对话框)，出现与消失的动画见 [动态效果](../motion.md#3-各场景)，窗口边缘的处理见 [浮层尺寸](../layout.md#6-浮层尺寸)。

## 右键菜单 `context-menu`

对所选项目或当前文件夹执行操作。在文件区域单击右键、按菜单键，或在触摸时长按后松开时出现。

- 原型：[中文](../prototypes/context-menu.html)、[英文](../prototypes/en/context-menu.html)、[1280 × 720](../prototypes/1280x720/context-menu.html)
- 参考截图：[浅色](../screenshots/context-menu.webp)、[深色](../screenshots/context-menu-dark.webp)
- 功能清单：[5.1 至 5.9、5.18、8.1 至 8.5、8.11 至 8.15、11.2](../../architecture/features.md)；负责模块：F（系统菜单与其他应用）、I（界面），AI 子菜单为 K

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
| “剪切” `menu.context.cut` | `scissors` | `file.cut`，Ctrl X | 始终显示。位置只读或没有删除权限时不可用 |
| “复制” `menu.context.copy` | `copy` | `file.copy`，Ctrl C | 始终显示。项目无法读取时不可用 |
| “重命名” `menu.context.rename` | `cursor-text` | `file.rename`，F2 | 始终显示。位置只读或没有权限时不可用。选中多项时文字为“批量重命名…” `menu.context.batchRename` |
| “移动到…” `menu.context.moveTo` | `folder-simple` | `file.moveTo`，Ctrl Shift M | 位置只读时不显示 |
| “复制到…” `menu.context.copyTo` | `copy-simple` | `file.copyTo`，Ctrl Shift D | 项目无法读取时不显示 |
| 分隔线 | | | |
| “标签” `menu.context.tags` | `tag` | 子菜单 | 始终显示，内容与 [标签菜单](#按钮菜单与标签页菜单-menus) 相同，宽 236 |
| “AI 操作” `menu.context.aiActions` | `sparkle` | 子菜单 | AI 功能启用时显示 |
| “压缩为 ZIP 文件” `menu.context.compress` | `file-zip` | 无 | 位置只读时不显示。选择后立即在当前位置压缩，不显示对话框 |
| “共享” `menu.context.share` | `share-network` | 无 | 选择中不含文件夹时显示 |
| 分隔线 | | | |
| “复制路径” `menu.context.copyPath` | `link-simple` | `file.copyPath`，Ctrl Shift C | 始终显示 |
| “属性” `menu.context.properties` | `info` | `file.properties`，Alt Enter | 始终显示 |
| “其他应用” `menu.context.otherApps` | `puzzle-piece` | 子菜单 | 按 [菜单](../components.md#13-菜单) 的规则显示 |
| “显示系统菜单” `menu.context.showSystemMenu` | `list` | `file.systemMenu`，Shift F10 | 始终显示 |
| 分隔线 | | | |
| “删除” `menu.context.delete` | `trash` | `file.recycle`，Delete | 始终显示，`danger`。位置只读或没有权限时不可用。位置没有回收站时，执行前打开 [永久删除确认](#永久删除确认-delete-confirm) |

- **AI 子菜单：** “生成摘要” `ai.summarize`（`text-align-left`）、“翻译文档” `ai.translate`（`translate`）、“提取表格” `ai.extractTables`（`table`）、“建议名称” `ai.suggestNames`（`text-aa`）、“查找相似文件” `ai.findSimilar`（`files`），分隔线后为“描述其他操作…” `ai.custom`（`chat-circle-text`，`ai.actions`，Ctrl J）。“翻译文档”和“提取表格”仅对含文字的文档显示；对文件夹只显示“AI 整理” `ai.organize` 和“描述其他操作…”。
- **多选：** 选中两项及以上时，“复制到…”之后增加“用所选项目新建文件夹” `menu.context.newFolderWithSelection`（`folder-plus`）。
- **应用程序：** “打开”之后增加“以管理员身份运行” `menu.context.runAsAdmin`（`shield-check`）和“以其他用户身份运行” `menu.context.runAsUser`（`user-circle`）。“共享”之后增加“固定到“开始”屏幕” `menu.context.pinToStart` 和“固定到任务栏” `menu.context.pinToTaskbar`（均为 `push-pin`）。
- **快捷方式：** “预览”之后增加“打开所在位置” `menu.context.showTarget`（`folder-simple`），打开目标所在的文件夹并选中目标；“属性”之前增加“更改目标…” `menu.context.changeTarget`（`pencil-simple`）。
- **文件夹：** “打开”之后依次增加“在新标签页中打开” `menu.context.openInNewTab`（`file.openNewTab`，Ctrl Shift Enter）、“在新窗口中打开” `menu.context.openInNewWindow`、“在双窗格中打开” `menu.context.openInSplitView`。“复制”之后增加“粘贴” `menu.context.paste`（`file.paste`，Ctrl V）。“复制路径”之前增加“添加到收藏” `menu.context.addToFavorites`，已收藏时为“从收藏中移除” `menu.context.removeFromFavorites`，之后增加“在终端中打开” `menu.context.openInTerminal`。
- **压缩文件：** “压缩为 ZIP 文件”替换为“解压到此处” `menu.context.extractHere` 和“解压到…” `menu.context.extractTo`。
- **磁盘映像与字体：** “打开”之后分别增加“装载” `menu.context.mount`（`hard-drive`）和“安装字体” `menu.context.installFont`（`text-aa`）。
- **图片：** “共享”之后增加“设为桌面背景” `menu.context.setAsWallpaper` 和“打印” `menu.context.print`；其他支持打印的文件只增加“打印”。
- **同步位置：** “共享”之后增加“脱机保存” `menu.context.keepOffline` 和“释放空间” `menu.context.freeUpSpace`。
- **搜索结果与最近使用：** “预览”之后增加“打开所在位置” `search.openLocation`，快捷方式不再显示 `menu.context.showTarget`。
- **空白处：** 没有选中项目时依次为“新建” `toolbar.new` 子菜单、“粘贴”和“粘贴快捷方式” `menu.context.pasteShortcut`；“排序和分组” `toolbar.sortAndGroup`、“视图选项” `toolbar.viewOptions` 子菜单；“全选” `menu.context.selectAll`（`select.all`，Ctrl A）、“反向选择” `menu.context.invertSelection`、“刷新” `menu.context.refresh`（`nav.refresh`，F5）；“添加到收藏”、“在终端中打开”、“复制路径”、“属性”、“显示系统菜单”。各组之间为分隔线。剪贴板中没有文件时，“粘贴”不可用，“粘贴快捷方式”不显示。

以上未注明图标的项目，图标区域留空。

**其他压缩格式** 由指令栏的“其他格式…” `archive.otherFormats` 打开对话框，宽 480，标题为“压缩 {count} 个项目” `archive.compressCount` 或“压缩“{name}”” `archive.compressOne`。内容依次为“文件名” `archive.compressFileName` 输入框，“格式” `archive.format` 下拉列表（ZIP、7z、TAR），“压缩级别” `archive.level` 分段控件，“保存位置” `archive.destination`，“设置密码” `archive.compressEncrypt` 复选框。压缩级别为“较快” `archive.levelFast`、“标准” `archive.levelNormal`、“较小” `archive.levelSmall`、“仅打包” `archive.levelStore`，默认为“标准”；格式为 TAR 时，压缩级别固定为“仅打包”，“设置密码”不可用。主要按钮为“压缩” `archive.compressStart`。

### 状态

- **不可用：** 剪切、复制、重命名、粘贴和删除保留原位置，工具提示说明原因：“此位置为只读” `dragDrop.notAllowedReadOnly`、“没有写入权限” `dragDrop.notAllowedPermission` 或“此位置未连接” `dragDrop.notAllowedOffline`。
- **其他应用读取中：** 子菜单显示“正在读取” `menu.context.otherAppsLoading` 和 14 px 进度环，读取完成后替换为实际内容。没有内容时关闭子菜单并移除该项，移除在菜单下次打开时生效。
- **子菜单展开：** 父项保持 `surface-selected`，子菜单中的定位项使用相同底色，子菜单关闭后父项恢复为普通状态。

### 操作

- 在未选中的项目上单击右键时，先选中该项再打开菜单；在已选中的多项之一上单击右键时，选择不变。
- 鼠标打开时没有定位项。使用菜单键打开时，菜单位于键盘位置项目的左下角，定位在首项。
- 菜单出现时间不超过 [性能预算](../../architecture/performance.md) 中的 50 ms，不等待权限、应用列表和其他应用的读取结果。结果到达后只改变可用状态，不改变项目的数量与位置。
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

- 新建后立即显示在当前排序的对应位置并进入重命名，默认名称为“新建文件夹” `menu.new.defaultFolderName` 或 `menu.new.defaultFileName`。名称已存在时在末尾添加序号。
- 当前位置只读、没有写入权限或未连接时，“新建”按钮不可用，工具提示与右键菜单使用相同的文案。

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
- 选择“自定义…”后，在条件下方显示“开始日期” `filter.dateFrom` 和“结束日期” `filter.dateTo` 两个输入框，菜单高度随之增加。结束日期早于开始日期时，不应用该条件。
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
- 摘要没有待处理项时使用 `transfer.summaryActive`，没有进行中的任务时不显示。
- 名称末尾截断；路径按 [长度与截断](../copy.md#6-长度与截断) 折叠，保留首段和末两段；当前文件名从中间截断，保留扩展名，最宽 360。
- 记录按完成时间由近到远排列，重新启动应用后仍然保留，直到用户清除。时间格式见 [日期、数字与大小](../copy.md#4-日期数字与大小)。

### 状态

| 状态 | 表现 |
|---|---|
| 计算大小 | 剩余时间处为“正在计算大小” `transfer.preparing`，进度条循环移动，曲线区域为 `surface-well` |
| 等待 | “等待中” `transfer.statusWaiting`，不显示百分比 |
| 已暂停 | “已暂停” `transfer.statusPaused`，进度条、曲线与竖线为 `text-tertiary`，按钮为 `play`，提示“继续” `tooltip.resumeTransfer` |
| 校验 | 当前文件为 `transfer.currentVerifying`，完成后记录显示“已校验” `transfer.statusVerified` |
| 同名文件 | 任务的其他项目完成后显示横幅。移动时使用 `transfer.conflictTitleMove`、`transfer.conflictDescriptionMove`。点击“处理”打开 [同名文件](#同名文件-conflict) |
| 部分失败 | 显示尺寸与圆角相同的横幅，`tag-rose-soft` 底、`tag-rose` 文字，标题为 `transfer.failedTitle` 或 `transfer.failedTitleMove`，操作为“查看详细信息” `common.viewDetails`。展开后每个文件占一行，显示原因及“重试” `common.retry`、“跳过” `common.skip` |
| 暂时中断 | 网络断开为 `error.networkLost`，磁盘移除为 `error.driveRemoved`，空间不足为 `error.diskFull`，在任务行下方显示原因与对应操作，任务为已暂停 |
| 文件被占用 | `error.fileInUseBy`，无法确定应用时为 `error.fileInUse` |
| 已取消、未完成 | 记录的状态为“已取消” `transfer.statusCanceled`（`text-tertiary`）或“未完成” `transfer.statusFailed`（`danger`，`warning-circle`） |
| 没有任务和记录 | 标题下为“没有传输任务” `state.transfersEmpty.title` 和 `state.transfersEmpty.description`，版式与 [空文件夹](states.md#空文件夹-state-empty) 相同，图标底板内为 `arrows-left-right`，不显示速度限制和全部暂停 |

### 操作

- 速度限制菜单为“不限速”、10 MB/s、50 MB/s、100 MB/s（`transfer.limitValue`）和“自定义…” `transfer.limitCustom`，当前项带 `check`，对全部任务立即生效。选择“自定义…”后，菜单内容替换为标题“自定义限速” `transfer.limitCustomTitle`、输入框“最高速度（MB/s）” `transfer.limitCustomLabel` 和“应用” `common.apply` 按钮，输入框获得焦点。数值为不小于 1 的整数，Enter 应用并关闭，Esc 返回菜单。
- “全部暂停”执行后变为“全部继续” `transfer.resumeAll`，图标为 `play`。没有进行中的任务时不显示。
- 取消任务时显示 `dialog.cancelTransfer.title` 确认对话框，说明为 `dialog.cancelTransfer.description`，尚未复制项目时为 `dialog.cancelTransfer.descriptionNone`，默认焦点为“继续传输” `dialog.cancelTransfer.keep`。对话框显示期间传输继续进行。
- 双击记录，或在记录上按 Enter，打开目标位置并选中项目。记录的右键菜单为“打开目标位置” `transfer.openDestination`、“复制路径” `menu.context.copyPath` 和“清除已完成的记录” `transfer.clearCompleted`。任务的右键菜单为暂停或继续、取消和“全部取消” `transfer.cancelAll`。
- 关闭最后一个窗口时，存在进行中的任务则显示 `dialog.closeWhileTransferring.title` 对话框。
- 打开页面时焦点位于主要任务。Tab 顺序为速度限制、全部暂停、各任务、横幅、记录；任务内使用左右方向键在暂停与取消之间移动。
- 曲线的无障碍名称为 `aria.speedChart`，进度条为 `aria.transferProgress`。进度每增加 25% 播报一次 `aria.live.transferProgress`，完成和失败分别播报 `aria.live.transferDone`、`aria.live.transferFailed`。

### 窗口尺寸与语言

- 1280 × 720：标题 252, 96，高 36；右侧按钮 y 100；内容宽 996；卡片 y 152，高 218，曲线高 94；其他任务行高 54；横幅 y 438，高 64；记录每行 55。
- 内容宽度不大于 560 时，其他任务的进度列宽 160，记录不显示大小列。
- 英文界面的时间列宽 138，左移至 x 1220，大小列随之左移。

## 同名文件 `conflict`

选择目标位置已有同名文件时的处理方式。在传输页点击“处理”，或由当前窗口发起的操作在开始传输前发现同名文件时打开。传输开始后发现的同名文件只在传输页和通知中提示。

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

- 移动时，说明使用 `conflict.descriptionMove`，左栏标题使用 `conflict.incomingMove`，替换的说明使用 `conflict.replaceIncomingMove`，跳过的说明使用 `conflict.skipDescriptionMove`。
- 文件名和文件夹名从中间截断，保留扩展名，完整名称在工具提示中显示。日期显示到分钟。没有尺寸的文件不显示该行，音频和视频改为“时长” `column.duration`。
- 内容比对的结果由文件操作引擎提供。内容相同时为 `check` 与“两个文件的内容相同” `conflict.contentSame`。
- 两侧日期相同时，不显示“较新”和“较旧”，“使用较新的文件”的结果为跳过。
- 同名文件夹使用标题 `conflict.folderTitle`，首个选项为“合并文件夹” `conflict.folderMerge` 与 `conflict.folderMergeDescription`，其后为“保留两个文件”和“跳过”，对应数字键 1 至 3。不显示预览图、内容比对和“使用较新的文件”。

### 状态

- **初始：** 选中“保留两个文件”，复选框选中。文件夹选中“合并文件夹”。
- **比对中：** 内容比对处为 14 px 进度环与“正在比对内容” `conflict.contentComparing`，选项和按钮正常使用。文件大小不同时不读取内容，直接显示内容不同。
- **选中：** 1.5 px `accent` 描边和 `accent-soft` 底。
- **读取预览：** 预览图位置为 `surface-track` 占位，属性读取完成后即响应操作，不等待预览图。
- **只有一项或为最后一项：** 不显示复选框，底部按钮位置不变。
- **文件已变化：** 点击“继续”前文件被更改时，更新对比内容并保留所选选项。文件已不存在时跳过该项。

### 操作

- 初始焦点位于选中的选项。Tab 顺序为选项组、复选框、取消、继续。上下方向键切换选项，1、2、3、4 直接选中对应选项（`conflict.choose`），Enter 执行“继续”。
- 选择“继续”后显示下一个同名文件，对话框位置和尺寸不变。复选框选中时，其余项目全部按所选方式处理并关闭。
- “取消”和 Esc 关闭对话框，未处理的项目保留在传输页的横幅中，已处理的结果不撤回。点击遮罩不关闭。
- 关闭后焦点回到“处理”按钮；横幅已消失时回到主要任务。替换操作支持撤销，撤销后恢复原文件。

### 窗口尺寸与语言

- 1280 × 720：窗口高度低于 800 时，对话框高 654，位于 300, 33。预览图高 96；内容比对 y 361；选项 y 393 起，每项高 46，间距 6；底部按钮 y 627。
- 窗口高度低于 686 时，标题和底部固定，中间内容滚动。
- 英文界面的属性名称列宽 88，“取消”为 74.5 × 36，“继续”为 92.5 × 36。

## 永久删除确认 `delete-confirm`

确认不经过回收站的删除操作。按 Shift Delete、在回收站中删除，或从没有回收站的位置删除时出现。

- 原型：[中文](../prototypes/delete-confirm.html)、[英文](../prototypes/en/delete-confirm.html)、[1280 × 720](../prototypes/1280x720/delete-confirm.html)
- 参考截图：[浅色](../screenshots/delete-confirm.webp)、[深色](../screenshots/delete-confirm-dark.webp)
- 功能清单：[5.7、5.8、7.3](../../architecture/features.md)；负责模块：C（删除）、I（界面）

### 结构

| 区域 | 位置与尺寸 | 内容 |
|---|---|---|
| 对话框 | 470, 287.5，500 × 325 | `surface-raised`、`radius-dialog`，遮罩为 `scrim`，背景为双窗格。高度由内容决定，内边距 26、28、0 |
| 标题 | 高 28 | “永久删除 {count} 个项目？” `dialog.delete.title`，单项为 `dialog.delete.titleOne`，`text-size-panel` |
| 说明 | 上间距 6，行高 22 | `dialog.delete.descriptionNetwork`，`text-size-body`，`text-secondary` |
| 项目列表 | 上间距 14，1 px `line` 后内边距 8；每行高 48，间距 12 | 缩略图 46 × 34，圆角 7；名称 `text-size-body`，500；右侧大小 `text-size-label`，`text-tertiary` |
| 底部 | 内边距 16、28、24 | “共 34.7 MB” `dialog.delete.total`，`text-size-label`，`text-tertiary`；“取消” `common.cancel` 765, 552.5，56 × 36；“永久删除” `dialog.delete.confirm` 831, 552.5，111 × 36，[危险按钮](../components.md#2-按钮)，`trash` 16 |

### 数据

- 说明按位置选择：本地磁盘为 `dialog.delete.description`，网络位置为 `dialog.delete.descriptionNetwork`，可移动磁盘为 `dialog.delete.descriptionRemovable`，超过回收站容量为 `dialog.delete.descriptionTooLarge`。
- 列表按当前排序显示前 3 项，其余合并为一行“另有 {count} 个项目” `dialog.delete.moreItems`，高 32，`text-size-label`，`text-tertiary`。文件没有缩略图时显示 28 px 文件图标，文件夹显示文件夹图标和总大小。
- 名称从中间截断，保留扩展名。总大小包含未列出的项目。

### 状态

- **计算大小：** 底部显示“正在计算大小” `transfer.preparing`，按钮立即可用。
- **删除中：** 对话框立即关闭，项目保留在列表中，完成后移除并显示 `toast.deleted`，不含撤销。预计超过 2 秒的任务显示在 [传输](#传输-transfers)，名称为 `transfer.deleteName` 或 `transfer.deleteCount`。
- **失败：** 未删除的项目保留，错误通知说明原因，文件被占用为 `error.deleteInUse`，权限不足为 `error.accessDenied`。

### 操作

- 默认焦点为“取消”，按 Enter 取消。Tab 在“取消”与“永久删除”之间循环，左右方向键同样有效。Esc 取消，点击遮罩不关闭。
- 触发方式为 `file.delete`（Shift Delete）；在回收站中为 `file.recycle`（Delete）；在网络位置、可移动磁盘上，Delete 同样打开本对话框。
- 取消后焦点和选择回到原项目。删除后焦点移到原位置的下一个项目，不选中。
- 清空回收站使用相同版式，文案为 `dialog.emptyRecycleBin.title` 等，不列出项目，按磁盘显示项目数与大小。启用“移到回收站前确认”时使用 `dialog.recycle.title`，主要按钮为普通样式，底部左侧为“不再询问” `dialog.recycle.dontAskAgain` 复选框。

### 窗口尺寸与语言

- 1280 × 720：对话框位于 390, 197.5，尺寸不变。
- 英文说明为两行，对话框高 347。“取消”宽 74.5，“永久删除”宽 186。

## 属性 `properties`

查看和更改文件的属性、权限、历史版本与校验值。选中项目后按 Alt Enter，或在右键菜单中选择“属性”时打开。

- 原型：[中文](../prototypes/properties.html)、[英文](../prototypes/en/properties.html)、[1280 × 720](../prototypes/1280x720/properties.html)
- 参考截图：[浅色](../screenshots/properties.webp)、[深色](../screenshots/properties-dark.webp)
- 功能清单：[8.6 至 8.11](../../architecture/features.md)；负责模块：F（系统属性）、C（校验值与更改）、I（界面）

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
- 文件夹没有“打开方式”，增加“包含” `properties.contains`，格式为 `properties.containsValue`，计算期间显示已统计的数量。
- 选中多项时，标题为 `properties.multiTitle`，不显示重命名按钮，大小为合计；各项的值不同时，“只读”和“隐藏”改为 20 px 复选框并显示部分选中，其他属性不显示值。多选时没有“历史版本”和“校验值”。

**其他选项卡** 原型未显示，按以下规定实现，行高、列宽与“常规”相同。

| 选项卡 | 内容 |
|---|---|
| 权限 | “所有者” `properties.owner`；表格列为“用户或组” `properties.permissionAccount`、“完全控制” `properties.permissionFull`、“修改” `properties.permissionModify`、“读取” `properties.permissionRead`，允许为 16 px `check`；末尾为“高级权限设置…” `properties.permissionAdvanced` 次要按钮，打开 Windows 的权限窗口 |
| 历史版本 | 每行为时间与大小，右侧为“打开此版本” `properties.versionOpen` 和“还原此版本” `properties.versionRestore`；没有版本时显示“没有可用的历史版本” `properties.versionsEmpty` |
| 校验值 | MD5、SHA-1、SHA-256、SHA-512 各一行，值使用等宽字体，右侧为复制按钮；“计算校验值” `properties.checksumCalculate` 按钮；输入框的占位文字为“粘贴校验值以进行比对” `properties.checksumCompare` |

### 状态

- **读取中：** 名称、位置、日期立即显示，大小、权限和历史版本在读取完成后填入，300 ms 后仍未完成的值显示 `surface-track` 占位。
- **保存：** 名称、打开方式、标题、作者、评分、只读和隐藏的更改在按下“保存”后一次提交，记录为一次可撤销的操作。没有更改时，“保存”只关闭对话框。
- **没有更改权限：** 对应开关和重命名按钮不可用，工具提示为“没有写入权限” `dragDrop.notAllowedPermission`。
- **计算校验值：** 显示进度条和 `properties.checksumCalculating`，按钮变为“停止” `common.stop`。切换选项卡时继续，关闭对话框时停止。
- **比对结果：** 一致为 `check-circle`、`success` 和 `properties.checksumMatch`；不一致为 `warning-circle`、`danger` 和 `properties.checksumMismatch`。
- **保存失败：** 对话框保持打开，在底部上方以横幅说明原因，未保存的更改保留。

### 操作

- 打开时焦点位于当前选项卡。Tab 顺序为重命名、关闭、选项卡、内容、取消、保存。左右方向键切换选项卡。
- Enter 执行“保存”，焦点位于按钮时执行该按钮。Esc、“取消”、关闭按钮和点击遮罩均放弃更改并关闭，焦点回到文件区域的原项目。
- 点击重命名按钮后，名称变为输入框并选中扩展名以外的部分，检查规则与列表中的 [重命名](../components.md#重命名) 相同。
- 由 [没有访问权限](states.md#没有访问权限-state-denied) 页面打开时，直接显示“权限”选项卡。

### 窗口尺寸与语言

- 1280 × 720：对话框位于 360, 45，尺寸不变。四种选项卡的对话框高度相同，切换时按钮位置不变。
- 英文界面的名称列宽 138，“更改”宽 70，“取消”宽 74.5，“保存”宽 65。
