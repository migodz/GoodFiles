# 设置与快捷键

本文规定设置对话框的共用框架、10 个设置页面，以及键盘快捷键一览。各页面共用的内容只写在“共用框架”中。

- [常规](#常规-settings-general)
- [外观](#外观-settings-appearance)
- [文件与视图](#文件与视图-settings-files)
- [搜索与索引](#搜索与索引-settings-index)
- [预览](#预览-settings-preview)
- [AI](#ai-settings-ai)
- [MCP 服务](#mcp-服务-settings-mcp)
- [键盘快捷键设置](#键盘快捷键设置-settings-shortcuts)
- [键盘快捷键一览](#键盘快捷键一览-shortcuts-cheatsheet)
- [隐私与权限](#隐私与权限-settings-privacy)
- [关于](#关于-settings-about)

## 共用框架

适用于 `settings-*` 的全部页面。对话框、遮罩和关闭方式见 [components.md](../components.md) 第 14 节，焦点环与不可用状态见第 1 节，控件见第 2 至 4 节。

坐标以对话框左上角为原点。窗口为 1440 × 900 时，对话框左上角位于窗口的 200, 90。

### 对话框与导航

| 区域 | 位置与尺寸 | 内容 |
|---|---|---|
| 对话框 | 1040 × 720，居中 | `surface-raised`、`shadow-overlay`、`radius-dialog`，其后为 `scrim` |
| 导航区 | 0, 0，228 × 720 | `surface-sidebar`，右侧 1 px `line`，内边距 18 × 12 |
| 导航标题 | 20, 18 | “设置”（`settings.title`），`text-size-heading`，15 / 20 / 600 |
| 搜索框 | 12, 51，203 × 32 | 15 px `magnifying-glass`，占位文字“搜索设置”（`settings.searchPlaceholder`），`text-size-label`，底色 `surface-content`，描边 `ring` |
| 导航项 | 自 12, 96 起，每项 203 × 32，间距 1 | 样式同[侧栏项](../components.md#5-侧栏)，图标 18，选中项使用 `surface-selected` 与 600 字重 |
| 版本 | 20, 682 | “GoodFiles {version}”（`settings.versionFooter`），`text-size-caption`，`text-tertiary` |

导航项分为三组，组间另加 15 px：

| 组 | 导航项（图标，文案键） |
|---|---|
| 1 | “常规”（`sliders-horizontal`，`settings.nav.general`）、“外观”（`paint-brush`，`settings.nav.appearance`）、“文件与视图”（`list-bullets`，`settings.nav.files`）、“搜索与索引”（`magnifying-glass`，`settings.nav.index`）、“预览”（`eye`，`settings.nav.preview`） |
| 2 | “AI”（`sparkle`，`settings.nav.ai`）、“MCP 服务”（`plugs-connected`，`settings.nav.mcp`） |
| 3 | “键盘快捷键”（`keyboard`，`settings.nav.shortcuts`）、“隐私与权限”（`shield-check`，`settings.nav.privacy`）、“关于”（`info`，`settings.nav.about`） |

### 页头与内容

- 页面标题位于 264, 22，文字与导航项相同，`text-size-dialog`，22 / 30 / 700。
- 关闭按钮位于 998, 23，28 × 28，16 px `x`，提示为“关闭设置”（`tooltip.closeSettings`）。
- 内容区自 y 52 起，左右内边距 36，内容宽 740。标题和关闭按钮固定，其下内容独立滚动，末尾保留 20 px 空白。
- 内容超出可见高度且未滚动到末尾时，内容区底部显示 56 px 渐隐，由透明过渡到 `surface-raised`，不响应鼠标。滚动到末尾后隐藏。

### 分组与设置行

- 分组标题为 `text-size-heading`，15 / 22 / 600。分组说明紧接其下，13 / 20，`text-tertiary`。标题或说明与首行的间距为 4。
- 设置行的文字、分隔线与间距见 [components.md](../components.md) 第 22 节。标题与说明间距 1，说明使用 `text-tertiary`，整体与控件垂直居中。每组最后一行没有分隔线，表中注明的除外。
- 说明的文案键为名称键中的 `title` 改为 `description`。文案中没有该键的设置项不显示说明，标题单独垂直居中。
- 行高与分组间距如下，行高含分隔线，每组末行少 1。

| 页面 | 行高 | 分组标题的上间距 |
|---|---|---|
| 常规 | 55 | 22 |
| 外观 | 61 | 单一分组 |
| 文件与视图 | 49 | 14 |
| 搜索与索引 | 位置 53，其他 55，末行 58 | 20 |
| 预览 | 49，文件类型 47 | 12 |
| AI | 57，启用行 61，首个更改行 59 | 22 |
| MCP 服务 | 启用行 61，应用 63，工具 39 | 22 |
| 键盘快捷键 | 43 | 22 |
| 隐私与权限 | 53，文件夹 45 | 18 |
| 关于 | 53，支持 46 | 16 |

- 控件右对齐至 1004。下拉列表高 36，宽度在“常规”和“外观”中为 200，其他页面为 132，末尾为 14 px `caret-up-down`，文字 `text-size-label`。
- 键帽位于开关左侧时间距 14，位于修改按钮左侧时间距 6，“键盘快捷键”页为 12。
- 次要按钮的文字与内边距见 [components.md](../components.md#2-按钮) 第 2 节，除注明外高 32，宽度由文字决定。
- 控件与标题无法同行显示时（标题区域不足 160，或说明因此超过两行），控件移至说明下方，间距 8，左对齐，行高随内容增加。多选条件在一行内放不下时换行，行间距 6。

### 设置项表

各页以下列格式列出设置项：

- **默认值：** 首次安装后的取值。原型用于展示各种状态，其中的取值与默认值不同时，以表中为准。
- **存储：** 设置项的键名或保存该值的命令，见 [modules.md](../../architecture/modules.md) 第 2 节。标为“—”的设置项由使用它的功能声明键名与默认值。
- **生效：** “立即”指更改后不需要确认、保存或重新启动，在全部窗口中同时生效。

### 保存与失败

- 不设保存按钮。更改控件后先显示新值，再通过 `settings.set` 写入，并由 `settings.changed` 通知其他窗口。
- 保存失败时恢复原值，并显示错误通知“设置未能保存，已恢复为原来的值。”（`settings.notSaved`）。
- 通过命令更改且 300 ms 内未完成的开关保持新位置，并按“处理中”显示，完成前不可再次更改。失败时的处理与保存失败相同。
- 需要确认的操作使用 500 宽的确认对话框，叠放在设置之上，两者之间显示遮罩，设置保持原位。Tab 只在确认对话框中循环，关闭后焦点返回触发按钮。

### 下级页面

“操作记录”和“开源许可”在内容区中打开，不另开对话框。标题左侧显示 28 × 28 的后退按钮（16 px `arrow-left`，提示“后退”，`tooltip.back`），标题随之右移 36，导航选中项不变。点击后退按钮或按 Alt ← 返回上一页，恢复滚动位置，焦点回到原入口。

### 搜索设置

- 范围为全部页面的标题、分组标题、设置项名称、说明与选项名称（开关的“开”“关”除外），包括其他功能登记的分区。匹配规则与[搜索](../interaction.md#2-直接输入以筛选)一致，支持拼音。
- 输入后，导航项替换为结果列表，内容区保持不变。结果每项高 52，首行为设置项名称，次行为所在页面，匹配文字使用 `match` 与 `match-text`，名称匹配的在前，其余按匹配程度排列。左右内边距 8，首行 14 / 20 / 500，次行 `text-size-caption`，`text-tertiary`，均为单行，截断时以工具提示显示全部文字。没有结果时，在搜索框下方 12 处显示“没有与“{query}”匹配的设置”（`settings.searchEmpty`），`text-tertiary`。
- 设置项名称中没有匹配的文字时，次行在所在页面之后显示匹配的内容，例如输入“深色”时为“外观 · 深色”（`settings.searchMatch`）。多处匹配时，依次优先显示选项名称、分组标题和说明。宽度不足时，先截断匹配内容中匹配文字之前和之后的部分，仍放不下匹配文字时，再截断页面名称。
- 按 Ctrl F 时，焦点移至搜索框，并选中已有的文字。焦点位于快捷键的查找框、正在录制快捷键，或有对话框叠放在设置之上时除外。
- ↑ 和 ↓ 移动当前结果，Enter 或单击打开所在页面，滚动到该设置项，并将焦点移至其控件。该行底色显示 `accent-soft`，左右各延伸 14，圆角 `radius-preview`，下一次点击或按键后消失。
- 有输入时，搜索框右侧显示 14 px `x`（`tooltip.clearText`）。清除输入后恢复导航项。
- 指令栏中设置结果的次行相同。选择设置项时，打开设置并以相同方式定位。

### 操作

- 按 Ctrl ,、点击侧栏的“设置”（`nav.settings`）或执行对应命令打开。首次打开显示“常规”，应用运行期间再次打开时显示上次所在的页面。已打开时再次执行，不重复打开。
- 打开后焦点位于导航的当前项。鼠标打开时不显示焦点环。
- Tab 依次经过搜索框、导航、关闭按钮和内容区中的控件，到达末尾后回到搜索框。导航只占一个停留位置，↑ 和 ↓ 切换并立即显示对应页面，Home、End 移至首末项。切换后内容区回到顶部。
- 空格键切换开关和多选条件，方向键操作分段控件、单选、滑块和下拉列表。单击开关所在行的标题或说明，与单击开关相同。
- 不可用的控件按[通用状态](../components.md#1-通用状态)显示，整行标题与说明同时改为 `text-tertiary`。控件仍可获得键盘焦点，工具提示说明原因：

| 不可用的控件 | 条件 | 工具提示 |
|---|---|---|
| AI 页面中启用行以外的控件，“删除模型”除外 | AI 功能已关闭 | “需要先启用 AI 功能。”（`settings.unavailable.aiOff`） |
| “AI 可读取的内容”的 3 项 | 选用本地模型，且状态为“未安装” | “需要先下载本地模型。”（`settings.unavailable.modelMissing`） |
| 连接命令的“复制”、各应用的权限 | MCP 服务已关闭 | “需要先启用 MCP 服务。”（`settings.unavailable.mcpOff`） |
| 云端模型对话框中的“测试连接”“保存” | 接口地址或模型为空，或缺少必需的密钥 | “需要先填写接口地址、密钥和模型。”（`settings.unavailable.cloudIncomplete`） |
| “可访问的文件夹”对话框中的“保存” | 没有文件夹，且应用的权限不是“停用” | “至少选择一个文件夹。”（`settings.unavailable.noFolderSelected`） |
| “受保护的系统文件” | “隐藏的项目”已关闭 | “需要先显示隐藏的项目。”（`settings.unavailable.systemFiles`） |
| “多音字”“模糊音” | “全拼与首字母”已关闭 | “需要先开启拼音搜索。”（`settings.unavailable.pinyin`） |
| “选中音频或视频时” | “音频和视频”的预览已关闭 | “需要先开启预览。”（`settings.unavailable.mediaPreview`） |
| 索引位置的开关 | 该位置包含在另一个已启用的位置中 | “此文件夹随“{location}”编入索引。”（`settings.unavailable.indexedWithin`） |
| “重建索引” | 没有已启用并且已连接的位置 | “需要先启用并连接索引位置。”（`settings.unavailable.noIndexLocation`） |
| “清除缓存” | 缓存用量为 0 | “没有可清除的缓存。”（`settings.unavailable.cacheEmpty`） |
| “保留的原图”的“清除…” | 没有保留的原图，或读取用量失败。读取完成前不显示工具提示 | “没有可清除的原图。”（`settings.unavailable.originalsEmpty`），读取失败时为“无法读取用量”（`settings.preview.originals.usageFailed`） |
| “键盘快捷键”页的“恢复默认” | 当前为默认方案，且没有自定义内容 | “快捷键均为默认设置。”（`settings.unavailable.shortcutsDefault`） |
| “自动更新”“更新渠道”“检查更新” | 更新由组织的管理员管理 | “更新由系统管理员管理。”（`settings.unavailable.managedUpdates`） |

- Esc 每次只处理一级，依次为：取消录制快捷键、关闭菜单或下拉列表、关闭确认对话框、清除搜索框、关闭设置。
- 开关以设置项名称作为无障碍名称，说明通过 `aria-describedby` 关联。导航使用 `tablist`，内容区为对应的 `tabpanel`。

### 窗口尺寸与语言

- 对话框四周至少保留 16。窗口为 1280 × 720 时，对话框为 1040 × 688，位于 120, 16，导航项高 29，其他尺寸不变，内容区滚动并显示渐隐。
- 窗口宽度小于 1072 时，对话框宽度为窗口宽度减 32，导航区仍为 228，内容宽度随之减小。
- 控件宽度随文字增加，右边缘不变，标题区域相应变窄。说明最多两行。英文界面的“隐私与权限”导航项和标题为“Privacy”。

## 常规 `settings-general`

设置启动方式、标签页和文件操作的默认行为。打开设置后默认显示。

- 原型：[中文](../prototypes/settings-general.html)、[英文](../prototypes/en/settings-general.html)、[1280 × 720](../prototypes/1280x720/settings-general.html)
- 参考截图：[浅色](../screenshots/settings-general.webp)、[深色](../screenshots/settings-general-dark.webp)
- 功能清单：2.7、2.13、5.7、5.15、5.20、8.16、10.18、12.9；负责模块：J，宿主部分为 F、C

### 结构

| 区域 | 位置与尺寸 | 内容 |
|---|---|---|
| “启动”（`settings.general.sectionStartup`） | 标题 y 68，行自 y 94 起 | 4 行 |
| “标签页”（`settings.general.sectionTabs`） | 标题 y 335，行自 y 361 起 | 2 行 |
| “文件操作”（`settings.general.sectionOperations`） | 标题 y 492，行自 y 518 起 | 3 行 |

全局搜索快捷键的右侧为键帽和 28 × 28 的修改按钮（15 px `pencil-simple`，`tooltip.editShortcut`）。

### 设置项

| 名称 | 控件 | 可选值 | 默认值 | 生效 | 依赖或禁用条件 | 存储 |
|---|---|---|---|---|---|---|
| “设为默认文件管理器”（`settings.general.defaultManager.title`） | 开关 | 开、关 | 关 | 立即。启用后 Win E 打开 GoodFiles，关闭后还原 Windows 原有设置 | 无 | `shell.setIntegration` |
| “启动时显示”（`settings.general.startup.title`） | 下拉列表 | “上次打开的标签页”（`settings.general.startup.lastTabs`）、“主页”（`settings.general.startup.home`） | 上次打开的标签页 | 下次启动 | 无 | `settings.startWith` |
| “登录 Windows 后在后台运行”（`settings.general.background.title`） | 开关 | 开、关 | 开 | 立即。关闭后，最后一个窗口关闭时退出应用。两项存储值均为开时，开关显示为开；更改时同时写入两项。首次使用完成时，按默认值写入两项 | 无 | `settings.runInBackground`，以及 `Integration.start_with_windows`（由 `shell.setIntegration` 写入） |
| “全局搜索快捷键”（`settings.general.globalShortcut.title`） | 键帽与修改按钮 | 含 Ctrl 或 Alt 的组合键，或“未设置”（`settings.shortcuts.notSet`） | Ctrl Alt F | 立即 | 应用未运行时无效 | `shell.setGlobalShortcut` |
| “从其他应用打开文件夹”（`settings.general.openFrom.title`） | 下拉列表 | “在新标签页中打开”（`settings.general.openFrom.newTab`）、“在新窗口中打开”（`settings.general.openFrom.newWindow`） | 在新标签页中打开 | 立即，用于之后打开的文件夹 | 没有已打开的窗口时，始终新建窗口 | `settings.openFoldersIn` |
| “关闭最后一个标签页时”（`settings.general.lastTab.title`） | 下拉列表 | “关闭窗口”（`settings.general.lastTab.closeWindow`）、“打开主页”（`settings.general.lastTab.openHome`） | 关闭窗口 | 立即 | 无 | — |
| “移到回收站前确认”（`settings.general.confirmRecycle.title`） | 开关 | 开、关 | 关 | 立即 | 不影响永久删除，永久删除始终确认 | — |
| “复制后校验”（`settings.general.verifyCopy.title`） | 开关 | 开、关 | 关 | 立即，用于之后开始的传输 | 无 | `settings.verifyCopies` |
| “传输完成后通知”（`settings.general.notifyDone.title`） | 开关 | 开、关 | 开 | 立即 | 仅在应用不处于前台时发送 | `settings.notifyTransfers` |

### 数据

- 默认文件管理器的状态来自 `shell.integration`，每次进入本页时重新读取，因为 Windows 设置可在应用之外更改。

### 状态与操作

- 点击修改按钮后进入录制状态，规则见[键盘快捷键设置](#键盘快捷键设置-settings-shortcuts)。本页录制时，提示与错误说明显示在该行说明的位置，不使用整行底色，只改变文字颜色：操作提示为 `text-tertiary`，组合无效和按键不能使用为 `danger`，其余错误说明为 `tag-amber`。说明为单行时，行高不变。按 Backspace 清除后停用全局搜索快捷键。
- 已保存的快捷键因被其他应用占用而未生效时（`GlobalShortcutState.active` 为 `false`），该行说明改为“与其他应用的全局快捷键冲突，可能无法使用。”（`settings.shortcuts.conflictGlobal`），颜色为 `tag-amber`，修改按钮改为“重新设置”（`settings.shortcuts.reassign`）。录制的快捷键已被其他应用占用时，保留原有的快捷键，说明为 `settings.shortcuts.conflictInUse`，见[键盘快捷键设置](#键盘快捷键设置-settings-shortcuts)。

## 外观 `settings-appearance`

设置主题、语言、密度、字号、文件夹图标与动态效果。

- 原型：[中文](../prototypes/settings-appearance.html)、[英文](../prototypes/en/settings-appearance.html)、[1280 × 720](../prototypes/1280x720/settings-appearance.html)
- 参考截图：[浅色](../screenshots/settings-appearance.webp)、[深色](../screenshots/settings-appearance-dark.webp)
- 功能清单：3.1、12.2 至 12.5；负责模块：J，主题与语言的应用为 A、F

### 结构

| 区域 | 位置与尺寸 | 内容 |
|---|---|---|
| “主题”（`settings.appearance.theme.title`） | 标题 y 70 | 分组标题 |
| 主题选项 | y 106，3 个等宽，每个 233 × 126，间距 20 | 缩略界面，圆角 `radius-preview`，1 px `ring` |
| 主题名称 | 缩略界面下方 9，居中 | 14 / 20 / 500，`text-secondary` |
| 设置行 | 自 y 275 起，5 行，每行 61 | 语言、界面密度、字号、文件夹图标、减少动态效果 |

- 缩略界面依次为导航区（宽 26%）、标题与 4 行文件、预览面板（宽 29%，含一张图片）。颜色取所表示主题的令牌值，不随当前主题变化。
- “跟随系统”的左侧为浅色，右侧为深色，分界线由上沿 58% 处斜向下沿 42% 处。
- 字号滑块区域宽 220，两端为“小”（`settings.appearance.textSize.small`，12 px）和“大”（`settings.appearance.textSize.large`，14 px），间距 12，轨道占用其余宽度。

### 设置项

| 名称 | 控件 | 可选值 | 默认值 | 生效 | 依赖或禁用条件 | 存储 |
|---|---|---|---|---|---|---|
| “主题” | 单选 | “浅色”（`settings.appearance.theme.light`）、“深色”（`settings.appearance.theme.dark`）、“跟随系统”（`settings.appearance.theme.system`） | 跟随系统 | 立即，全部颜色在同一帧更新 | 高对比度模式下使用系统颜色，选项仍可更改 | `settings.theme` |
| “语言”（`settings.appearance.language.title`） | 下拉列表 | “跟随系统”（`settings.appearance.language.system`），其后为各语言的自称（`settings.appearance.language.selfName`） | 跟随系统 | 立即，包括日期与数字格式 | 无 | `settings.language` |
| “界面密度”（`settings.appearance.density.title`） | 分段控件 | “舒适”（`settings.appearance.density.comfortable`）、“标准”（`settings.appearance.density.standard`）、“紧凑”（`settings.appearance.density.compact`） | 舒适 | 立即 | 不影响图库、分栏和时间线 | — |
| “字号”（`settings.appearance.textSize.title`） | 滑块，5 档 | −1、0、+1、+2、+3 px | 0 | 立即，拖动时每到达一档即更新 | 作用范围见 [foundations.md](../foundations.md#3-文字) | — |
| “文件夹图标”（`settings.appearance.folderIcons.title`） | 分段控件 | “内容预览”（`settings.appearance.folderIcons.contents`）、“简洁图标”（`settings.appearance.folderIcons.plain`） | 内容预览 | 立即 | 仅作用于图库、主页和列表顶部的大文件夹 | — |
| “减少动态效果”（`settings.appearance.reduceMotion.title`） | 下拉列表 | “跟随系统”（`settings.appearance.reduceMotion.system`）、“开启”（`settings.appearance.reduceMotion.on`）、“关闭”（`settings.appearance.reduceMotion.off`） | 跟随系统 | 立即，效果见 [motion.md](../motion.md#6-减少动态效果) | 无 | `settings.reduceMotion` |

### 状态

- 选中的主题外侧为 2 px 间隙加 2 px `accent` 环，名称为 600 字重、`text-primary`。悬停时缩略界面的描边改为 1 px `text-tertiary`。
- 5 档在轨道上等距排列，默认字号位于 25% 处，填充自左端至圆钮。滑块不停留在两档之间。
- “减少动态效果”为“跟随系统”时，随 Windows 的“动画效果”设置变化。选择“开启”或“关闭”后，不受 Windows 设置影响。

### 操作

- 主题选项为一个单选组，占一个停留位置，← 和 → 切换并立即生效。单击缩略界面或名称均可选择。
- 界面密度与列表“视图选项”（`toolbar.viewOptions`）中的“密度”（`view.density`）为同一设置，在列表中按 Ctrl + 或 Ctrl − 时同步更改。文件夹图标与“文件夹显示内容预览”（`view.folderPreview`）为同一设置。
- 字号滑块的无障碍名称为“字号”（`aria.textSize`），← 和 → 每次移动一档，双击圆钮恢复默认值。
- 切换语言后保持当前页面、滚动位置与焦点。

### 窗口尺寸与语言

内容在 1280 × 720 中完整显示，不出现滚动。英文的密度分段控件宽 274，文件夹图标宽 144。

## 文件与视图 `settings-files`

设置新文件夹的默认视图、排序方式，以及列表中显示的内容。

- 原型：[中文](../prototypes/settings-files.html)、[英文](../prototypes/en/settings-files.html)、[1280 × 720](../prototypes/1280x720/settings-files.html)
- 参考截图：[浅色](../screenshots/settings-files.webp)、[深色](../screenshots/settings-files-dark.webp)
- 功能清单：3.7、3.9、3.11 至 3.15、4.6、4.9、12.4；负责模块：J，设置的应用为 A、B

### 结构

| 区域 | 位置与尺寸 | 内容 |
|---|---|---|
| “默认视图”（`settings.files.sectionView`） | 标题 y 68；选项 y 102，4 个，每个 174.5 × 92，间距 14 | 圆角 `radius-preview`，底色 `surface-content`，1 px `ring`，内为各视图的示意图 |
| 视图名称 | y 203，居中 | 16 px 图标与名称，间距 7，13 / 20 / 500，`text-secondary` |
| 视图相关的行 | 自 y 229 起 | 2 行 |
| “排序”（`settings.files.sectionSort`） | 标题 y 340，行自 y 366 起 | 2 行 |
| “显示”（`settings.files.sectionDisplay`） | 标题 y 477，行自 y 503 起 | 列表中的列、文件扩展名、隐藏的项目、受保护的系统文件、日期格式 |
| “选择与打开”（`settings.files.sectionSelection`） | 接续其后 | 显示复选框、单击打开项目 |

- 视图图标依次为 `list`、`squares-four`、`columns`、`chart-bar-horizontal`。示意图内容固定，不随当前文件夹变化：列表为 4 行图标与文字线条；图库为 2 行 3 列图片；分栏为两栏线条与一张图片，以 1 px `line` 分隔，所选项为 `accent-soft` 底；时间线为两组日期线条与图片。图标使用 `folder-icon-back-top`，文字线条使用 `text-tertiary`，图片使用应用自带的示例图片。
- 原型未显示“受保护的系统文件”行与“选择与打开”分组，按上表位置加入，样式与其他行相同。
- “列表中的列”使用[设置中的多选项](../components.md#21-筛选条件)，间距 6，12 px `check` 位于文字左侧。

### 设置项

| 名称 | 控件 | 可选值 | 默认值 | 生效 | 依赖或禁用条件 | 存储 |
|---|---|---|---|---|---|---|
| “默认视图” | 单选 | “列表”（`view.list`）、“图库”（`view.gallery`）、“分栏”（`view.columns`）、“时间线”（`view.timeline`） | 列表 | 立即，用于没有单独保存视图的文件夹 | 根据内容选择视图时，以图片为主的文件夹除外 | — |
| “根据内容选择视图”（`settings.files.viewByContent.title`） | 开关 | 开、关 | 开 | 下次打开文件夹 | 用户手动选择视图的文件夹不再自动选择 | — |
| “记住每个文件夹的视图”（`settings.files.rememberView.title`） | 开关 | 开、关 | 开 | 下次打开文件夹。关闭后不读取也不保存，已有记录保留 | 无 | — |
| “文件夹排在前面”（`settings.files.foldersFirst.title`） | 开关 | 开、关 | 开 | 立即 | 与 `view.foldersFirst` 为同一设置 | — |
| “中文名称排序”（`settings.files.chineseSort.title`） | 分段控件 | “拼音”（`settings.files.chineseSort.pinyin`）、“笔画”（`settings.files.chineseSort.strokes`） | 拼音 | 立即 | 仅影响按名称排序 | — |
| “列表中的列”（`settings.files.listColumns.title`） | 多选条件 | “标签”（`column.tags`）、“修改日期”（`column.modified`）、“大小”（`column.size`）、“类型”（`column.type`）、“创建日期”（`column.created`） | 标签、修改日期、大小 | 立即，用于没有单独保存列的文件夹 | “名称”（`column.name`）始终显示，不列出。用户更改前，内容宽度大于 900 时自动显示“类型”；更改后以用户的选择为准。宽度不足时的取舍见 [layout.md](../layout.md#列表列宽) | — |
| “文件扩展名”（`settings.files.extensions.title`） | 开关 | 开、关 | 开 | 立即 | 与 `view.showExtensions` 为同一设置 | — |
| “隐藏的项目”（`settings.files.hiddenItems.title`） | 键帽与开关 | 开、关 | 关 | 立即 | 与 Ctrl H 为同一设置 | — |
| “受保护的系统文件”（`settings.files.protectedItems.title`） | 开关 | 开、关 | 关 | 立即 | “隐藏的项目”关闭时不可用，原值保留 | — |
| “日期格式”（`settings.files.dateFormat.title`） | 分段控件 | 相对日期、绝对日期，以示例表示，格式见“数据” | 相对日期 | 立即 | 无 | — |
| “显示复选框”（`settings.files.checkboxes.title`） | 开关 | 开、关 | 关 | 立即 | 触摸操作时始终显示 | — |
| “单击打开项目”（`settings.files.singleClick.title`） | 开关 | 开、关 | 关 | 立即 | 无 | — |

### 数据

- 日期格式的两段显示同一时间：前一天的 11:08，在本地午夜后更新。格式见 [copy.md 第 4 节](../copy.md#4-日期数字与大小)：相对日期按“今天、昨天”“今年”和“往年，列表”显示，示例使用 `format.yesterdayAt`；绝对日期按“绝对日期（设置项）”显示为数字日期。

### 状态与操作

- 选中的默认视图使用 2 px 间隙加 2 px `accent` 环，名称与图标为 `text-primary`，名称 600 字重。选项为一个单选组，← 和 → 切换并立即生效。
- “列表中的列”占一个停留位置，← 和 → 移动，空格键选中或取消。允许全部取消，此时只显示名称。
- 在设置打开期间按 Ctrl H 不生效，关闭设置后恢复。

### 窗口尺寸与语言

内容高度超过对话框，两种窗口尺寸下均滚动。英文的日期格式分段控件宽 317，列条件总宽 369。

## 搜索与索引 `settings-index`

查看索引状态，选择索引位置，设置拼音匹配与内容搜索。

- 原型：[中文](../prototypes/settings-index.html)、[英文](../prototypes/en/settings-index.html)、[1280 × 720](../prototypes/1280x720/settings-index.html)
- 参考截图：[浅色](../screenshots/settings-index.webp)、[深色](../screenshots/settings-index-dark.webp)
- 功能清单：10.3、10.4、10.9、10.16；负责模块：J，宿主部分为 D

### 结构

| 区域 | 位置与尺寸 | 内容 |
|---|---|---|
| 索引状态 | 264, 72，740 × 70 | `surface-well`，圆角 `radius-menu`，内边距左 20、右 16。24 px 图标、标题（14 / 20 / 600）与摘要（13 / 20，`text-tertiary`）、次要按钮，间距 16 |
| “索引位置”（`settings.index.sectionLocations`） | 标题 y 162，行自 y 188 起 | 每行 53：20 px 图标、名称（14 / 20 / 500）与更新方式（12 / 20，`text-tertiary`）、项目数（13 / 20，`text-tertiary`）、开关，间距 13。末行保留分隔线 |
| “添加位置”（`settings.index.addLocation`） | 末行下方 4，高 32 | 次要按钮，14 px `plus`。原型未显示，样式与“隐私与权限”的“添加文件夹”相同 |
| “拼音搜索”（`settings.index.sectionPinyin`） | 按钮下方 20 | 4 行 |

图标：本地磁盘为 `hard-drive`，网络位置为 `hard-drives`，单独添加的文件夹为 20 px 文件夹图标。前两种使用 `text-secondary`。

### 设置项

| 名称 | 控件 | 可选值 | 默认值 | 生效 | 依赖或禁用条件 | 存储 |
|---|---|---|---|---|---|---|
| 各索引位置 | 开关 | 开、关 | 首次使用时选择的位置为开 | 立即。启用后在后台建立索引，关闭后删除该位置的索引 | 包含在另一个已启用的位置中时不可用 | `search.setLocations` |
| “全拼与首字母”（`settings.index.pinyin.title`） | 开关 | 开、关 | 开 | 立即，不重建索引 | 无 | `settings.matchPinyin` |
| “多音字”（`settings.index.polyphones.title`） | 开关 | 开、关 | 开 | 立即，不重建索引 | “全拼与首字母”关闭时不可用，原值保留 | `settings.matchAllReadings` |
| “模糊音”（`settings.index.fuzzySounds.title`） | 多选条件 | z / zh、c / ch、s / sh、n / l、an / ang、en / eng、in / ing | z / zh、c / ch、s / sh、en / eng、in / ing | 立即，不重建索引 | 同上 | `settings.fuzzySounds` |
| “搜索文件内容”（`settings.index.contents.title`） | 开关 | 开、关 | 开 | 立即。启用后在后台建立内容索引，关闭后删除内容索引 | 无 | `settings.searchContents` |

### 数据

- 状态、项目数、更新时间与占用空间来自 `search.indexStatus`，由 `search.indexStatusChanged` 更新。摘要为“{count} 个项目，{time}更新，占用 {size}”（`settings.index.summary`），项目数为已启用位置的合计，时间取最近一次更新。
- 更新方式：可监视更改的位置显示“实时更新”（`settings.index.realtime`），其他位置显示“每 {count} 分钟检查一次更改”（`settings.index.interval`）。
- 名称过长时在末尾截断。已停用的位置不显示项目数。
- 位置包含在另一个已启用的位置中时（`IndexedLocation.partOf` 不为空），更新方式改为“包含在“{location}”中”（`settings.index.partOf`），不显示项目数，开关显示为开且不可用。合计项目数与平均进度时，不计入该位置。外层位置停用后，恢复该位置原来的开关状态。

### 状态

| 状态 | 图标 | 标题 | 按钮 |
|---|---|---|---|
| 最新 | `check-circle`（fill），`success` | “索引已是最新”（`settings.index.status.upToDate`） | “重建索引”（`settings.index.rebuild`） |
| 建立中 | 24 px 进度环，`text-secondary` | “正在建立索引，已完成 {percent}”（`settings.index.status.building`）。百分比为本次建立索引的各位置 `progress` 的平均值，已完成的位置按 100% 计算，向下取整；任一未完成的位置没有进度时，显示“正在建立索引”（`settings.index.status.buildingUnknown`） | “暂停索引”（`settings.index.pause`） |
| 重建中 | 24 px 进度环，`text-secondary` | “正在重建索引，已完成 {percent}”（`settings.index.status.rebuilding`）。百分比的算法同上，没有进度时显示“正在重建索引”（`settings.index.status.rebuildingUnknown`） | “暂停索引” |
| 更新中 | 24 px 进度环，`text-secondary` | “正在更新索引”（`settings.index.status.updating`） | “暂停索引” |
| 已暂停 | `pause`（fill），16 px，`text-secondary` | “索引已暂停”（`settings.index.status.paused`） | “继续索引”（`settings.index.resume`） |
| 失败 | `warning-circle`，20 px，`danger` | “索引未能更新”（`settings.index.status.failed`） | “重建索引” |
| 未连接 | `cloud-slash`，18 px，`text-secondary` | “索引位置未连接”（`settings.index.status.offline`），已启用的位置均未连接时显示 | “重建索引”，不可用 |
| 没有启用的位置 | `info`，18 px，`text-secondary` | “没有启用的索引位置”（`settings.index.status.none`），摘要为 `settings.index.status.noneDescription` | “重建索引”，不可用 |

各种状态的图标均在 24 px 宽的区域内居中，标题与摘要位置不变。`IndexStatus.paused` 为真时，不论各位置的状态如何，均显示“已暂停”。其他情况只比较已启用的位置，按以下顺序显示首个符合的状态：失败、重建中、建立中（包括尚未开始）、更新中、最新、未连接。更新时间不足 300 ms 的更新不改变状态显示。未连接的网络位置，图标改为 `cloud-slash`，更新方式改为“未连接”（`nav.notConnected`），使用 `text-tertiary`，开关仍可更改，包含在另一个已启用的位置中时除外。

### 操作

- “重建索引”打开确认对话框（`dialog.rebuildIndex.title`、`dialog.rebuildIndex.description`、`dialog.rebuildIndex.confirm`），确认后执行 `search.rebuild`，完成后通知“索引已重建”（`toast.indexRebuilt`）。
- “添加位置”打开系统的文件夹选择窗口。所选文件夹已包含在现有位置中时，不重复添加，焦点移至该位置。
- 通过“添加位置”加入的文件夹，在右键菜单中显示“移除”（`common.remove`），按菜单键打开。磁盘和网络位置只能停用。

### 窗口尺寸与语言

1280 × 720 中内容滚动。内容宽度不足 680 时，模糊音的条件移至标题下方。英文的摘要不换行。

## 预览 `settings-preview`

设置预览面板、快速预览、各类文件的预览方式与缩略图缓存。

- 原型：[中文](../prototypes/settings-preview.html)、[英文](../prototypes/en/settings-preview.html)、[1280 × 720](../prototypes/1280x720/settings-preview.html)
- 参考截图：[浅色](../screenshots/settings-preview.webp)、[深色](../screenshots/settings-preview-dark.webp)
- 功能清单：9.1、9.2、9.4、9.9 至 9.14；负责模块：J，设置的应用为 G、E

### 结构

| 区域 | 位置与尺寸 | 内容 |
|---|---|---|
| 无标题的分组 | 自 y 60 起，3 行 | 选中文件时显示预览、按空格键预览时、打开图片时 |
| “文件类型”（`settings.preview.sectionTypes`） | 标题距上一行 12 | 说明为“关闭后，此类文件仅显示图标和属性。”（`settings.preview.typesDescription`），其后 6 行，每行 47 |
| “播放与缓存”（`settings.preview.sectionPlayback`） | 标题距上一行 12 | 4 行，缩略图缓存行高 58 |

- 文件类型行依次为 28 px 图示（位于 30 宽的区域内）、名称（宽 112，14 / 20 / 500）、说明（13 / 20，`text-tertiary`，单行，末尾截断）、开关，间距 14。
- 图示：图片和音视频使用应用自带的示例缩略图，圆角 `radius-tag`，后者叠加 13 px `play`；文档、代码、压缩文件使用 `file-doc`、`file-code`、`file-zip`；字体为 22 × 28 的 `paper` 底，显示“永”字，`paper-text`。
- 缩略图缓存行：名称后间隔 10 显示用量，其下间隔 7 为 320 × 4 的容量条，底轨 `surface-track`，填充 `text-secondary`。右侧为“清除缓存”（`settings.preview.cache.clear`）。
- 保留的原图行：名称后间隔 10 显示数量与用量，13 / 20，`text-tertiary`，其下为说明（`settings.preview.originals.description`）。右侧为“清除…”（`settings.preview.originals.clear`）。
- 原型未显示“打开图片时”与“保留的原图”两行。前者按上表位置加入，后者位于缩略图缓存之后，为该分组的末行，各高 49，其后内容相应下移。

### 设置项

| 名称 | 控件 | 可选值 | 默认值 | 生效 | 依赖或禁用条件 | 存储 |
|---|---|---|---|---|---|---|
| “选中文件时显示预览”（`settings.preview.showPanel.title`） | 键帽与开关 | 开、关 | 开 | 立即 | 与 Alt P 为同一设置。因宽度不足自动收起时，值不变 | — |
| “按空格键预览时”（`settings.preview.space.title`） | 分段控件 | “居中显示”（`settings.preview.space.centered`）、“全屏显示”（`settings.preview.space.fullScreen`） | 居中显示 | 下次打开快速预览 | 无 | — |
| “打开图片时”（`settings.preview.openImages.title`） | 分段控件 | “使用图片查看”（`settings.preview.openImages.viewer`）、“使用默认应用”（`settings.preview.openImages.defaultApp`） | 使用图片查看 | 立即 | 无 | — |
| “图片”（`settings.preview.images.title`） | 开关 | 开、关 | 开 | 立即，预览面板同时更新 | 关闭后列表与图库仍显示缩略图 | — |
| “文档与表格”（`settings.preview.documents.title`） | 开关 | 开、关 | 开 | 同上 | 同上 | — |
| “音频和视频”（`settings.preview.media.title`） | 开关 | 开、关 | 开 | 同上 | 同上 | — |
| “代码与文本”（`settings.preview.code.title`） | 开关 | 开、关 | 开 | 同上 | 无 | — |
| “压缩文件”（`settings.preview.archives.title`） | 开关 | 开、关 | 开 | 同上 | 无 | — |
| “字体”（`settings.preview.fonts.title`） | 开关 | 开、关 | 开 | 同上 | 无 | — |
| “选中音频或视频时”（`settings.preview.autoplay.title`） | 分段控件 | “不自动播放”（`settings.preview.autoplay.off`）、“静音播放”（`settings.preview.autoplay.muted`）、“播放”（`settings.preview.autoplay.on`） | 不自动播放 | 下次选中文件 | “音频和视频”关闭时不可用 | — |
| “网络位置中的文件”（`settings.preview.networkLimit.title`） | 下拉列表 | 10 MB、50 MB、100 MB、500 MB、1 GB、“不限”（`settings.preview.networkLimit.none`） | 100 MB | 下次选中文件 | 仅用于网络位置和仅在线的文件 | — |
| “缩略图缓存”（`settings.preview.cache.title`） | 按钮 | 上限 1 GB，不可更改 | — | 立即 | 用量为 0 时按钮不可用 | `media.clearCache` |
| “保留的原图”（`settings.preview.originals.title`） | 按钮 | 没有上限，编辑后的图片存在时不自动清除 | — | 确认后立即 | 读取用量完成前、读取失败时或没有保留的原图时，按钮不可用 | 见 [data.md](data.md#设置与快捷键) |

### 数据

- 文件类型的说明列出该类文件的预览内容，不随文件变化。
- 保留的原图的数量与用量在进入本页时读取，格式为“{count} 张，{size}”（`settings.preview.originals.usage`），读取完成前不显示，没有原图时同样不显示。读取失败时显示“无法读取用量”（`settings.preview.originals.usageFailed`），重新进入本页时再次读取。
- 在应用中永久删除图片或从回收站清除图片时，一并删除其保留的原图，仍有副本使用同一份原图时除外。移到回收站的图片保留原图。由其他应用删除的图片，其原图继续保留，可以在此清除。
- 缓存用量来自 `media.cacheInfo`，进入本页时读取，格式为“{used}，上限 {limit}”（`settings.preview.cache.usage`）。读取完成前不显示用量，容量条只显示底轨。

### 状态与操作

- “清除…”显示确认对话框：标题 `dialog.clearOriginals.title`，说明 `dialog.clearOriginals.description`，按钮为“取消”（`common.cancel`）与“清除原图”（`dialog.clearOriginals.confirm`，[危险按钮](../components.md#2-按钮)），默认焦点位于“取消”。确认后按钮为“处理中”，完成后更新数量与用量，并通知 `toast.originalsCleared`，不含撤销；失败时重新读取用量，并通知“无法清除原图”（`settings.preview.originals.failed`）。编辑后的图片不受影响。
- 清除原图时，图片编辑的撤销记录一并清除，此前通知中的“撤销”随之移除。各窗口中已打开的图片裁剪与图片调整按[再次编辑](images.md#再次编辑)处理，不得将以原图为基准的编辑保存到已编辑的图片。
- “清除缓存”不删除保留的原图，不需要确认，执行期间按钮为“处理中”，完成后用量更新为 0，并通知“缓存已清除，释放 {size} 空间”（`toast.cacheCleared`）；失败时重新读取用量，并通知“无法清除缓存”（`settings.preview.cache.failed`）。可见的缩略图随后重新生成。
- 设置打开期间按 Alt P 不生效。

### 窗口尺寸与语言

内容高度超过对话框，两种窗口尺寸下均滚动。英文的播放分段控件宽 242。名称“Audio and video”完整显示在 112 宽度内。

## AI `settings-ai`

启用 AI 功能，选择模型，设置 AI 可读取的内容。AI 功能关闭时，本页仍显示在导航中。

- 原型：[中文](../prototypes/settings-ai.html)、[英文](../prototypes/en/settings-ai.html)、[1280 × 720](../prototypes/1280x720/settings-ai.html)
- 参考截图：[浅色](../screenshots/settings-ai.webp)、[深色](../screenshots/settings-ai-dark.webp)
- 功能清单：11.5、11.6、11.9；负责模块：K，页面框架为 J

### 结构

| 区域 | 位置与尺寸 | 内容 |
|---|---|---|
| 启用行 | y 60，高 61 | “启用 AI 功能”（`settings.ai.enable.title`）、说明（13 / 20）、开关，保留下方的分隔线 |
| “模型”（`settings.ai.sectionModel`） | 标题 y 143；卡片 y 177，2 个，每个 363 × 108，间距 14 | [选项卡片](../components.md#22-选项卡横幅与设置行)，内容见下 |
| “AI 可读取的内容”（`settings.ai.sectionRead`） | 标题 y 313，行自 y 339 起 | 3 行，末行保留分隔线 |
| “AI 可执行的更改”（`settings.ai.sectionChange`） | 标题 y 532，行自 y 558 起 | 2 行，右侧为文字，没有控件 |

- 卡片自上而下间距 8：首行为 20 px 图标（`cpu`、`cloud`）、名称（14 / 20 / 600）和 20 px 单选图标；次行为说明（13 / 20，`text-secondary`）；末行为状态（12 / 20，`text-secondary`）。单选图标选中时为 `radio-button`（fill），`accent`；未选中时为 `circle`，`text-tertiary`。
- 更改行的右侧为 15 px 图标与文字，间距 6，13 / 20，`text-secondary`：`lock-simple` 与“始终需要确认”（`settings.ai.changeFiles.value`）；`prohibit` 与“不可用”（`settings.ai.deleteFiles.value`）。
- 卡片的操作显示在状态行右侧，为文字按钮，不增加卡片高度。原型未显示这些按钮。

### 设置项

| 名称 | 控件 | 可选值 | 默认值 | 生效 | 依赖或禁用条件 | 存储 |
|---|---|---|---|---|---|---|
| “启用 AI 功能” | 开关 | 开、关 | 关 | 立即，不显示确认对话框。关闭后隐藏全部 AI 入口，取消进行中的 AI 任务，暂停模型下载，不产生网络请求 | 无 | `ai.enabled` |
| “模型” | 单选卡片 | “本地模型”（`settings.ai.local.title`）、“云端模型”（`settings.ai.cloud.title`） | 本地模型，首次使用时可以更改 | 立即，用于之后开始的任务。改为云端模型时，读取权限的处理见[读取权限](ai.md#读取权限) | AI 功能关闭时不可用 | `ai.model` |
| “文件名和属性”（`settings.ai.readNames.title`） | 分段控件 | “允许”（`settings.ai.permission.allow`）、“每次询问”（`settings.ai.permission.ask`）、“不允许”（`settings.ai.permission.deny`） | 允许 | 立即 | AI 功能关闭，或选用本地模型且状态为“未安装”时不可用 | `ai.readNames` |
| “文件内容”（`settings.ai.readContents.title`） | 分段控件 | 同上 | 每次询问 | 立即 | 同上 | `ai.readContents` |
| “图片画面”（`settings.ai.readImages.title`） | 分段控件 | 同上 | 每次询问 | 立即 | 同上 | `ai.readImages` |
| “重命名和移动文件”（`settings.ai.changeFiles.title`） | 无 | 固定 | 始终需要确认 | — | 不可更改 | 无 |
| “删除文件”（`settings.ai.deleteFiles.title`） | 无 | 固定 | 不可用 | — | 不可更改 | 无 |

三类读取权限各取值的含义、所影响的命令与询问对话框，见[读取权限](ai.md#读取权限)。

### 状态

模型状态来自 `ai.status`，由 `ai.statusChanged` 更新。

| 卡片 | 状态文字 | 操作 |
|---|---|---|
| 本地，未安装 | “未安装，需下载 {size}”（`settings.ai.local.notInstalled`） | “下载模型”（`settings.ai.local.download`） |
| 本地，下载中 | “正在下载，{done}，共 {total}”（`settings.ai.local.downloading`），卡片底边显示 2 px 进度线 | “暂停”（`common.pause`）、“取消”（`common.cancel`） |
| 本地，已暂停 | “下载已暂停，{done}，共 {total}”（`settings.ai.local.paused`） | “继续”（`common.resume`）、“取消” |
| 本地，校验中 | “正在校验下载的文件”（`settings.ai.local.verifying`） | 无 |
| 本地，已安装 | “已安装，占用 {size}”（`settings.ai.local.installed`） | “删除模型”（`settings.ai.local.delete`） |
| 本地，需要更新 | “需要更新，需下载 {size}”（`settings.ai.local.outdated`） | “更新模型”（`settings.ai.local.update`）、“删除模型” |
| 本地，失败 | “下载未完成，{done}，共 {total}”（`settings.ai.local.failed`），`danger`，原因见下 | “重试”（`common.retry`）、“取消” |
| 云端，未配置 | “尚未配置”（`settings.ai.cloud.notConfigured`） | “配置…”（`settings.ai.cloud.setUp`） |
| 云端，已配置 | “已配置，{provider}”（`settings.ai.cloud.configured`） | “配置…” |

- 卡片中的操作为文字按钮，12 / 20 / 500 `text-primary`，与状态文字同行，间距 12，没有内边距，可点击区域上下各扩展 4。
- 大小均为模型与运行程序的合计。下载、继续、重试和更新均执行 `ai.installLocal`，暂停执行 `ai.pauseLocal`，取消执行 `ai.cancelLocal` 并删除已下载的部分。
- 关闭 AI 功能或退出应用时暂停下载，保留已下载的部分。之后由用户选择“继续”，不自动下载。
- 应用更新后需要其他版本的模型时，显示为“需要更新”，不自动下载，大小只包括有变化的部分。更新期间的状态与下载相同，取消后恢复为“需要更新”。完成前不能使用本地模型。
- 下载失败的原因显示在两张卡片下方 10 处，13 / 20，`danger`，其后内容相应下移：磁盘空间不足（`diskFull`）时为 `error.modelNoSpace`，校验未通过（`corrupt`）时为 `error.modelDamaged`，其他原因为 `error.modelDownloadFailed`。
- 所选模型未安装时，AI 入口仍显示，执行时显示对应的错误与操作（`error.modelNotInstalled`）。“AI 可读取的内容”在开始下载前不可用。
- AI 功能关闭时，启用行以外的控件不可用，“删除模型”除外。已选的值保留，重新启用后恢复。

### 操作

- 两张卡片为一个单选组，← 和 → 切换。卡片中的操作按钮为单独的停留位置，点击时不改变选择。
- 选择未配置的“云端模型”时打开配置对话框，保存后选中，取消后保持原选择。
- 配置对话框宽 500，标题为“云端模型”，依次为“服务商”（`settings.ai.cloud.provider`，下拉列表）、“接口地址”（`settings.ai.cloud.endpoint`）、“API 密钥”（`settings.ai.cloud.apiKey`，隐藏输入，下方为 `settings.ai.cloud.apiKeyDescription`）、“模型”（`settings.ai.cloud.model`，可输入的下拉列表，规则见[文本输入](../components.md#4-文本输入)）。结构与测试状态见[云端模型](ai.md#云端模型)。
- 测试失败时，按原因显示 `settings.ai.cloud.keyInvalid`、`error.cloudUnreachable`、`error.cloudRateLimited` 或 `error.cloudQuota`，其他原因为 `settings.ai.cloud.testFailed`。保存失败时对话框保持打开，在相同位置显示 `settings.ai.cloud.saveFailed`。“移除”经确认后执行 `ai.removeCloud` 并关闭配置对话框，状态恢复为“尚未配置”，所选模型不变。
- 服务商列表来自 `ai.status`，名称为空的一项显示为“其他兼容服务”（`settings.ai.cloud.providerOther`），位于末尾。选择服务商后，填入其建议的接口地址和首选模型，均可更改；没有建议时留空。测试通过后，“模型”的选项改为该服务返回的模型，返回为空时保持不变，已填写的模型不变。
- 已保存密钥时，密钥框留空表示不更改。更改服务商，或更改接口地址中的服务器后，已保存的密钥不再适用，占位文字移除，密钥框下方改为 `settings.ai.cloud.apiKeyRequired`；可以留空时改为 `settings.ai.cloud.apiKeyOptional`，条件见下一项。
- 没有适用的已保存密钥时须输入密钥；选择“其他兼容服务”，或接口地址为本机（`localhost`、`127.0.0.1`、`[::1]`）时可以留空。接口地址须以 `https://` 开头，本机的地址可以使用 `http://`；焦点离开后仍不符合时，在输入框下方间隔 6 显示 `settings.ai.cloud.endpointInvalid`，12 / 20，`danger`。接口地址为空或无效、模型或必需的密钥为空时，“测试连接”与“保存”不可用。“测试连接”不保存任何内容，也不运行模型。
- “删除模型”打开确认对话框（`dialog.deleteModel.title`、`dialog.deleteModel.description`、`dialog.deleteModel.confirm`）。
- 在询问对话框中选择“始终允许”（`ai.permissionAllowAlways`）时，写入的时机见[读取权限](ai.md#读取权限)，设置已打开时同步更新。

### 窗口尺寸与语言

内容宽度小于 740 时，两张卡片上下排列，确保状态与操作在一行内完整显示。英文的卡片说明为两行，卡片高 128，其后内容下移 20，1280 × 720 中内容滚动。

## MCP 服务 `settings-mcp`

允许其他应用通过 MCP 搜索和整理文件，并管理各应用的权限。

- 原型：[中文](../prototypes/settings-mcp.html)、[英文](../prototypes/en/settings-mcp.html)、[1280 × 720](../prototypes/1280x720/settings-mcp.html)
- 参考截图：[浅色](../screenshots/settings-mcp.webp)、[深色](../screenshots/settings-mcp-dark.webp)
- 功能清单：11.11、11.12；负责模块：K，页面框架为 J

### 结构

| 区域 | 位置与尺寸 | 内容 |
|---|---|---|
| 启用行 | y 60，高 61 | “启用 MCP 服务”（`settings.mcp.enable.title`）、说明（`settings.mcp.enable.description`，13 / 20）、开关，保留下方的分隔线 |
| “连接命令”（`settings.mcp.sectionCommand`） | 标题 y 143；命令框 y 175，740 × 44 | `surface-well`，圆角 `radius-image`，左内边距 16、右 6。命令为等宽字体，13 / 20；右侧为高 32 的次要按钮“复制”（`common.copy`），15 px `copy`，底色 `surface-raised` |
| “已连接的应用”（`settings.mcp.sectionApps`） | 标题 y 245，行自 y 271 起 | 每行 63，末行保留分隔线 |
| “提供的工具”（`settings.mcp.sectionTools`） | 标题 y 419，说明 y 441（`settings.mcp.toolsDescription`），行自 y 465 起 | 4 行，每行 39，末行保留分隔线，没有控件 |

- 应用行依次为 36 × 36 图标（圆角 `radius-image`，底色 `surface-well`，图标 19，`text-secondary`）、名称（14 / 20 / 500）与状态（12 / 20，`text-tertiary`）、权限下拉列表（宽 132）、更多操作（28 × 28，18 px `dots-three`，`tooltip.moreActions`），间距 14。代码编辑器使用 `code`，其他应用使用 `app-window`。
- 工具行依次为工具名称（等宽字体，宽 148）、说明（13 / 20，`text-secondary`）、标签，间距 12。标签见 [components.md](../components.md#17-标签)。

| 工具 | 说明 | 标签 |
|---|---|---|
| `search_files` | `settings.mcp.toolSearch` | “读取”（`settings.mcp.toolRead`），`tag-green`、`tag-green-soft` |
| `read_preview` | `settings.mcp.toolPreview` | “读取” |
| `rename_files` | `settings.mcp.toolRename` | “需确认”（`settings.mcp.toolAsks`），`tag-amber`、`tag-amber-soft` |
| `move_files` | `settings.mcp.toolMove` | “需确认” |

只用于查询请求结果的 `get_change_status` 不列出。

### 设置项

| 名称 | 控件 | 可选值 | 默认值 | 生效 | 依赖或禁用条件 | 存储 |
|---|---|---|---|---|---|---|
| “启用 MCP 服务” | 开关 | 开、关 | 关 | 立即。关闭后断开全部连接，应用列表与权限保留 | 与 AI 功能相互独立 | `mcp.enabled` |
| 各应用的权限 | 下拉列表 | “读取与整理”（`settings.mcp.permission.organize`）、“只读”（`settings.mcp.permission.readOnly`）、“停用”（`settings.mcp.permission.none`） | 应用请求连接时由用户选择 | 立即，正在等待确认的更改请求随之取消 | MCP 服务关闭时不可用。没有可访问的文件夹时，选择“停用”以外的权限先打开“可访问的文件夹”对话框，保存后生效，取消后保持原权限 | `mcp.updateClient` |
| 可访问的文件夹（`settings.mcp.changeFolders`） | 更多操作菜单 | 一个或多个文件夹 | 应用请求连接时由用户选择 | 立即，正在等待确认的更改请求随之取消 | 排除的文件夹始终不可访问。已选择的文件夹之后被排除时，从列表中移除，取消排除后不恢复 | `mcp.updateClient` |

### 数据

- 数据来自 `mcp.status`，由 `mcp.statusChanged` 更新。连接命令按 `connect_command` 原样显示，过长时在末尾截断，复制时取完整内容。
- 可访问一个文件夹时，状态为“{time}使用，可访问 {path}”（`settings.mcp.appStatus`）；多个时为“{time}使用，可访问 {count} 个文件夹”（`settings.mcp.appStatusFolders`），提示中列出全部路径。时间使用句中格式。
- 连接后尚未使用的应用，状态为“从未使用”（`settings.mcp.neverUsed`），可访问的文件夹在提示中列出，排在已使用的应用之后。
- 没有可访问的文件夹时，状态为“没有可访问的文件夹”（`settings.mcp.noFolders`）。
- 应用按最近使用时间排列。图标由 `McpClient.kind` 决定。
- 应用以程序的完整路径与名称区分。程序位于其他位置的同名应用为不同的应用，单独列出，须重新请求连接。仅文件夹名称中的版本号（例如 `app-1.2.3`）不同时视为同一应用，网络位置中的程序除外。
- 无法确定程序的应用，权限只在本次连接期间有效，不保存，也不因名称相同而沿用其他应用的权限。断开后从列表中移除，再次连接时须重新请求。
- 名称的工具提示为程序的完整路径，无法确定程序时为 `settings.mcp.unknownProgram`。列表中有同名的应用时，名称后间隔 8 直接显示该内容，12 / 20，`text-tertiary`，路径在中间截断；断开连接的确认对话框在说明下方间隔 6 同样显示。

### 状态

- 没有应用时，“已连接的应用”下显示“尚无已连接的应用。请在支持 MCP 的应用中添加上方的连接命令。”（`settings.mcp.appsEmpty`），13 / 20，`text-tertiary`。
- 权限为“停用”的应用，图标、名称和状态使用 `text-tertiary`。
- 服务未能启动时，启用行的说明改为 `error.mcpFailed`，颜色为 `danger`，开关保持开，说明后显示“重试”（`error.mcpFailedAction`），执行 `mcp.restart`。
- 服务关闭时，连接命令、复制按钮与权限不可用，更多操作仍可使用。

### 操作

- “复制”后通知“命令已复制”（`toast.commandCopied`）。
- 更多操作菜单包含“更改可访问的文件夹…”与“断开连接”（`mcp.disconnect`），以分隔线隔开。
- “更改可访问的文件夹…”打开宽 500 的对话框，标题为“可访问的文件夹”（`mcp.folders`），内容为文件夹行与“添加文件夹”按钮，样式同[排除的文件夹](#隐私与权限-settings-privacy)，底部为“取消”“保存”。没有文件夹时“保存”不可用，权限为“停用”的应用除外。选择已排除的文件夹时不添加，“添加文件夹”下方显示 `settings.mcp.folderExcluded`，13 / 20，`danger`，下一次更改后移除。
- “断开连接”打开确认对话框（`dialog.disconnectApp.title`、`dialog.disconnectApp.description`、`dialog.disconnectApp.confirm`），确认后执行 `mcp.removeClient`，并通知 `toast.appDisconnected`。
- 由“隐私与权限”的“管理应用”进入时，滚动至“已连接的应用”。

## 键盘快捷键设置 `settings-shortcuts`

查找、修改和恢复快捷键。

- 原型：[中文](../prototypes/settings-shortcuts.html)、[英文](../prototypes/en/settings-shortcuts.html)、[1280 × 720](../prototypes/1280x720/settings-shortcuts.html)
- 参考截图：[浅色](../screenshots/settings-shortcuts.webp)、[深色](../screenshots/settings-shortcuts-dark.webp)
- 功能清单：12.6；负责模块：J

### 结构

| 区域 | 位置与尺寸 | 内容 |
|---|---|---|
| 查找框 | 264, 72，450 × 36，占用剩余宽度 | 15 px `magnifying-glass`，占位文字“按名称查找，或直接按下快捷键”（`settings.shortcuts.searchPlaceholder`） |
| 方案 | 右侧间距 10，190 × 36 | 下拉列表 |
| “恢复默认”（`settings.shortcuts.restore`） | 右侧间距 10，高 36 | 次要按钮 |
| 分组 | 首个标题 y 130，行自 y 156 起 | 每行 43，末行保留分隔线 |

- 查找框、方案与恢复按钮固定在页头下方，分组在其下滚动。
- 分组依次为“搜索与命令”（`shortcuts.sectionSearch`）、“文件操作”（`shortcuts.sectionFiles`）、“导航”（`shortcuts.sectionNavigation`）、“窗口与标签页”（`shortcuts.sectionWindows`）、“视图”（`shortcuts.sectionView`）、“双窗格”（`shortcuts.sectionSplit`）、“快速预览”（`shortcuts.sectionQuickPreview`）、“指令栏”（`shortcuts.sectionPalette`）、“图片查看”（`shortcuts.sectionViewer`）、“图片编辑”（`shortcuts.sectionEditor`）。
- 行内依次为名称（14 / 20 / 500）、键帽、28 × 28 的修改按钮（15 px `pencil-simple`，`tooltip.editShortcut`），间距 12。

### 设置项

| 名称 | 控件 | 可选值 | 默认值 | 生效 | 依赖或禁用条件 | 存储 |
|---|---|---|---|---|---|---|
| 方案 | 下拉列表 | “GoodFiles 默认方案”（`settings.shortcuts.schemeDefault`）、“自定义方案”（`settings.shortcuts.schemeCustom`） | GoodFiles 默认方案 | 立即，所有显示快捷键的位置同步更新 | 没有自定义内容时不列出“自定义方案” | — |
| 各命令的快捷键 | 键帽与修改按钮 | 见“录制” | 见 [keyboard.md](../keyboard.md#4-快捷键表) | 立即 | 由 Windows 处理的快捷键不列出。“在当前文件夹中筛选”（`shortcuts.filterFolder`）不可更改 | `shortcuts.custom`，见 [modules.md](../../architecture/modules.md) 第 2 节 |

### 数据

- 列表由已登记的命令生成，不单独维护。名称优先取 `shortcuts.*`，见 [keyboard.md](../keyboard.md#2-显示方式)。没有快捷键的命令显示“未设置”（`settings.shortcuts.notSet`），`text-tertiary`。
- 每行显示首个快捷键。命令有多个快捷键时，悬停于键帽时在工具提示中列出全部组合。不显示鼠标操作。
- “在当前文件夹中筛选”显示“直接输入”（`shortcuts.justType`），13 / 20，`text-secondary`，不使用键帽，不显示修改按钮，文字与其他行的键帽右对齐。
- AI 功能关闭时，不列出“AI 操作”（`shortcuts.aiActions`）。

### 状态

| 状态 | 外观 |
|---|---|
| 录制 | 键帽处改为宽 200、高 32 的输入框，显示“请按下新的快捷键”（`settings.shortcuts.record`），名称下方显示“按 Esc 取消，按 Backspace 清除”（`settings.shortcuts.recordHint`），行高 58。该命令已更改时，输入框右侧为高 32 的文字按钮“恢复默认”（`settings.shortcuts.restore`） |
| 与其他应用冲突，即已保存的全局搜索快捷键未生效（`GlobalShortcutState.active` 为 `false`） | 整行为 `tag-amber-soft` 底，高 58，左右各延伸 14，上下外边距 2，圆角 `radius-preview`。名称下方为 `settings.shortcuts.conflictGlobal`，12 / 20，`tag-amber`。修改按钮改为高 30 的“重新设置”（`settings.shortcuts.reassign`），底色 `surface-raised` |
| 已被其他应用占用，只用于全局搜索快捷键 | 录制后 `shell.setGlobalShortcut` 返回 `alreadyExists`。底色同上，说明为 `settings.shortcuts.conflictInUse`，保留原有的组合，保持录制状态 |
| 与其他命令重复 | 底色同上，说明为 `settings.shortcuts.conflictInternal`，右侧为新的键帽与“取消”（`common.cancel`）、“保存”（`common.save`） |
| 由 Windows 保留 | 底色同上，说明为 `settings.shortcuts.conflictSystem`，保持录制状态 |
| 组合无效 | 名称下方改为“快捷键须包含 Ctrl、Alt 或功能键”（`settings.shortcuts.invalid`），12 / 20，`danger`，保持录制状态。全局搜索快捷键改为“全局快捷键须包含 Ctrl 或 Alt”（`settings.shortcuts.invalidGlobal`） |
| 按键不能使用，只用于全局搜索快捷键 | 名称下方改为“此按键不能用于全局快捷键，请使用其他按键。”（`settings.shortcuts.invalidKey`），12 / 20，`danger`，保持录制状态。适用于数字小键盘、Caps Lock 和带变音符号的字母等，同时符合“组合无效”时显示此项 |
| 在其他应用中常用，只用于全局搜索快捷键 | 底色为 `tag-amber-soft`，其他样式与“由 Windows 保留”相同，说明为“此快捷键在其他应用中常用，请使用其他组合。”（`settings.shortcuts.conflictCommon`），保持录制状态 |
| 没有结果 | 分组区域顶部显示“没有匹配的快捷键”（`settings.shortcuts.empty`），`text-tertiary` |

### 操作

- **查找：** 输入文字时按名称匹配，支持拼音。按下含 Ctrl、Alt、Win 的组合键或功能键时，查找框显示对应键帽，列表只保留使用该组合的命令，该组合不执行原有操作。Tab 和 Esc 保持原有作用。没有匹配项的分组不显示。
- **录制：** 点击修改按钮、“重新设置”，或在按钮上按 Enter 开始。同一时间只录制一项。按下时实时显示键帽，松开全部按键后确定。没有重复或保留时立即保存，焦点回到修改按钮。
- 只接受含 Ctrl 或 Alt 的组合键，以及功能键。Enter、Delete、空格键、方向键等单独按键只用于预设的命令，例如“打开”和“删除”，不能录制为快捷键，按下时按“组合无效”处理。
- 全局搜索快捷键须含 Ctrl 或 Alt，不接受单独的功能键和 Shift 加功能键，以免其他应用无法使用这些键；也不接受 Ctrl 加 A、C、F、N、O、P、S、T、V、W、X、Y、Z，这些组合在多数应用中有固定作用。含 F12 的组合按“由 Windows 保留”处理。
- 录制时，Esc 取消，Backspace 清除该命令的全部快捷键并显示“未设置”，Tab 将焦点移至“恢复默认”。新的组合只替换首个快捷键，其他组合保留。录制期间不执行任何命令。窗口较窄、说明可能换行时，进入录制状态即按最长的说明确定控件位置与行高，录制期间不再改变。点击其他位置视为取消。录制框的无障碍名称为““{name}”的新快捷键”（`settings.shortcuts.recordFor`）。
- **恢复单项默认值：** 录制时点击“恢复默认”，该命令恢复全部预设的组合，包括不能录制的单独按键，不显示确认对话框。预设的组合已用于其他命令时，按“与其他命令重复”处理。
- 与其他命令重复时，只在两者作用范围重叠时提示。选择“保存”后，只从原命令中移除重复的组合，其余组合保留；原命令没有其他组合时显示“未设置”。
- 任何修改均使方案变为“自定义方案”。切换到其他方案时，自定义内容保留，可再次选用。
- “恢复默认”打开确认对话框（`dialog.restoreShortcuts.title`、`dialog.restoreShortcuts.description`、`dialog.restoreShortcuts.confirm`），确认后删除自定义内容并选用默认方案，全局搜索快捷键同时恢复为 Ctrl Alt F。Ctrl Alt F 已被其他应用占用时，保留原有的组合，其余设置照常恢复，并在该行显示 `settings.shortcuts.conflictInUse`。
- “在任何应用中搜索”（`shortcuts.globalSearch`）与“常规”中的全局搜索快捷键为同一设置。

### 窗口尺寸与语言

“恢复默认”的宽度随文字增加时，查找框相应缩短。内容宽度小于 600 时，方案与恢复按钮移至查找框下方，间距 8。

## 键盘快捷键一览 `shortcuts-cheatsheet`

按分组查看当前使用的快捷键。按 Ctrl / 或执行“查看键盘快捷键”（`shortcuts.showShortcuts`）打开。

- 原型：[中文](../prototypes/shortcuts-cheatsheet.html)、[英文](../prototypes/en/shortcuts-cheatsheet.html)、[1280 × 720](../prototypes/1280x720/shortcuts-cheatsheet.html)
- 参考截图：[浅色](../screenshots/shortcuts-cheatsheet.webp)、[深色](../screenshots/shortcuts-cheatsheet-dark.webp)
- 功能清单：12.7；负责模块：J

### 结构

独立的对话框，不使用设置的导航。坐标以对话框左上角为原点。

| 区域 | 位置与尺寸 | 内容 |
|---|---|---|
| 对话框 | 1180 × 620，居中 | 左右内边距 32 |
| 标题 | 32, 23 | “键盘快捷键”（`shortcuts.title`），`text-size-dialog` |
| “自定义”（`shortcuts.customize`） | 1042, 22，高 32 | 次要按钮，15 px `pencil-simple` |
| 关闭按钮 | 1136, 24，28 × 28 | 16 px `x`，`tooltip.closeDialog` |
| 内容 | y 74 起，3 列，每列 342.7，间距 44 | 各列的分组见下表，分组间距 26 |

- 分组标题为 13 / 20 / 600，与首行间距 6。每行高 34，左侧为名称（13 / 20，`text-secondary`，单行截断），右侧为键帽，间距 12，没有分隔线。
- 两组按键之间以“/”分隔，左右各 6，`text-tertiary`。

| 列 | 分组 |
|---|---|
| 1 | “导航”（`shortcuts.sectionNavigation`）、“窗口与标签页”（`shortcuts.sectionWindows`）、“快速预览”（`shortcuts.sectionQuickPreview`）、“指令栏”（`shortcuts.sectionPalette`） |
| 2 | “文件操作”（`shortcuts.sectionFiles`）、“双窗格”（`shortcuts.sectionSplit`） |
| 3 | “搜索与命令”（`shortcuts.sectionSearch`）、“视图”（`shortcuts.sectionView`）、“图片查看”（`shortcuts.sectionViewer`）、“图片编辑”（`shortcuts.sectionEditor`） |

### 数据

- 内容由已登记的命令自动生成，显示当前方案与用户修改后的结果。没有快捷键的命令不列出。原型只列出部分命令和分组，其余命令按相同样式接续在所属分组之后，原型中的命令保持原有顺序。
- 每项只显示首个快捷键，其他方式不显示。成对的操作合并为一行：“后退 / 前进”（`shortcuts.backForward`）、“撤销 / 重做”（`shortcuts.undoRedo`）、“放大 / 缩小”（`shortcuts.zoom`），以及复制或移动到另一窗格的左右两个方向。
- “在当前文件夹中筛选”显示“直接输入”，13 / 20，`text-secondary`，不使用键帽。
- AI 功能关闭时，不显示“AI 操作”。

### 操作

- 打开后焦点位于内容区，方向键与 Page Up、Page Down 滚动。Tab 依次经过“自定义”、关闭按钮和内容区。
- “自定义”关闭一览，并打开设置的“键盘快捷键”页面，焦点位于查找框。
- Esc、关闭按钮和点击遮罩均可关闭。关闭后焦点回到打开前的位置。

### 窗口尺寸与语言

- 内容超出高度时在标题下方滚动，底部渐隐与设置相同。1280 × 720 中对话框尺寸不变，位于 50, 50。
- 窗口宽度小于 1212 时，对话框宽度为窗口宽度减 32。每列不小于 300，不足时改为两列，第 3 列的分组接续在第 1 列之后；两列仍不足时改为一列，依次显示第 1、2、3 列的分组。
- 英文界面的列宽相同，名称过长时截断，键帽不压缩。

## 隐私与权限 `settings-privacy`

查看数据的处理方式，管理排除的文件夹、本机记录与权限。

- 原型：[中文](../prototypes/settings-privacy.html)、[英文](../prototypes/en/settings-privacy.html)、[1280 × 720](../prototypes/1280x720/settings-privacy.html)
- 参考截图：[浅色](../screenshots/settings-privacy.webp)、[深色](../screenshots/settings-privacy-dark.webp)
- 功能清单：1.19、1.20、11.12、12.11、12.12、12.18；负责模块：J，宿主部分为 B、C、D、F

### 结构

| 区域 | 位置与尺寸 | 内容 |
|---|---|---|
| 状态 | 264, 72，740 × 70 | 布局同[索引状态](#搜索与索引-settings-index)。24 px `shield-check`（fill），`success`；右侧为“管理应用”（`settings.privacy.status.manage`） |
| “排除的文件夹”（`settings.privacy.excluded.title`） | 标题 y 160，说明 y 182，行自 y 206 起 | 每行 45：20 px 文件夹图标、路径（14 / 20 / 500）、项目数（13 / 20，`text-tertiary`）、28 × 28 的取消排除按钮（14 px `x`，`tooltip.removeExclusion`），间距 12 |
| “添加文件夹”（`settings.privacy.excluded.add`） | 末行下方 4，高 32 | 次要按钮，14 px `plus` |
| “本机记录”（`settings.privacy.sectionHistory`） | 标题 y 349，行自 y 375 起 | 4 行，依次为最近使用的文件、搜索记录、操作记录、清除全部记录 |
| “权限与诊断”（`settings.privacy.sectionPermissions`） | 标题 y 551，行自 y 577 起 | 2 行 |

原型未显示“搜索记录”行，按上表位置加入，高 53，其后内容相应下移。

操作记录行的右侧为“查看”（`settings.privacy.activity.view`）与下拉列表，间距 8。“清除记录…”（`settings.privacy.clear.button`）为次要按钮，文字使用 `danger`。

### 设置项

| 名称 | 控件 | 可选值 | 默认值 | 生效 | 依赖或禁用条件 | 存储 |
|---|---|---|---|---|---|---|
| “排除的文件夹” | 列表与按钮 | 任意文件夹，包含其子文件夹 | 空 | 立即。从索引、最近使用和缓存中移除已有内容 | 无 | `search.setLocations` |
| “最近使用的文件”（`settings.privacy.recentFiles.title`） | 开关 | 开、关 | 开 | 立即。关闭后停止记录，已有记录不再显示 | 无 | `settings.keepRecent` |
| “搜索记录”（`settings.privacy.searchHistory.title`） | 开关 | 开、关 | 开 | 立即。关闭后停止记录，已有记录不再显示 | 无 | `settings.keepSearchHistory` |
| “操作记录”（`settings.privacy.activity.title`） | 下拉列表 | “保留 {count} 天”（`settings.privacy.activity.keepDays`），天数为 7、30、90、365；“不自动清除”（`settings.privacy.activity.keepForever`），保存为 0 | 30 天 | 立即。缩短期限时，超过期限的记录在下次启动时清除 | 最近使用的记录采用相同的期限 | `settings.historyDays` |
| “清除全部记录”（`settings.privacy.clear.title`） | 按钮 | — | — | 确认后立即，同时清除最近使用、搜索和操作记录 | 无 | 依次执行 `library.clearRecent`、`library.clearSearchHistory`、`ops.clearJournal`、`library.clearTagChanges`、`browse.clearCached` |
| “访问受保护的文件夹”（`settings.privacy.protected.title`） | 分段控件 | “每次询问”（`settings.privacy.protected.ask`）、“不允许”（`settings.privacy.protected.never`） | 每次询问 | 立即 | 无 | `settings.protectedFolders` |
| “错误报告”（`settings.privacy.crashReports.title`） | 按钮“打开文件夹”（`settings.privacy.crashReports.open`） | — | — | — | 没有报告时，按钮的位置改为“没有错误报告”（`settings.privacy.crashReports.empty`，13 / 20，`text-tertiary`） | 无 |

### 数据

| 状态 | 标题 | 说明 |
|---|---|---|
| 未使用云端模型 | “GoodFiles 仅在本机处理和保存数据”（`settings.privacy.status.title`） | 有已连接的应用时为 `settings.privacy.status.description`，没有时为 `settings.privacy.status.descriptionNone` |
| 已启用 AI、选用云端模型并已完成配置 | “使用云端模型时，部分文件内容会发送至 {provider}”（`settings.privacy.status.cloudTitle`），图标改为 24 px `cloud`，`text-secondary` | 同上 |

- 应用数量不包括权限为“停用”的应用。MCP 服务关闭时按没有应用处理。
- 路径显示完整的系统路径，过长时按[路径规则](../copy.md#6-长度与截断)折叠中间部分。项目数包含子文件夹，读取完成前不显示。文件夹不存在时图标与路径使用 `text-tertiary`，仍可移除。

### 状态与操作

- 没有排除的文件夹时，说明下方直接显示“添加文件夹”。
- “添加文件夹”打开系统的文件夹选择窗口。所选文件夹已被排除，或位于已排除的文件夹中时，不重复添加，焦点移至该行。取消排除不需要确认，焦点移至下一行的按钮，没有下一行时移至“添加文件夹”。
- “管理应用”转到“MCP 服务”，滚动至已连接的应用。没有应用时按钮仍可用。
- “清除记录…”打开确认对话框（`dialog.clearHistory.title`、`dialog.clearHistory.description`、`dialog.clearHistory.confirm`），使用危险按钮，默认焦点位于“取消”，完成后通知 `toast.historyCleared`。其中一项失败时，继续清除其余记录，并显示对应的错误通知。
- “查看”打开[下级页面](#下级页面)“操作记录”，原型未包含该页面。内容来自 `ops.journal`，按时间从新到旧排列，每次读取 50 项，滚动至末尾时继续读取。每行高 53：首行为操作说明，文案与完成通知相同（`toast.moved` 等）；次行为来源与时间，来源为“您”（`settings.privacy.activity.byYou`）、“AI”（`settings.privacy.activity.byAi`）或“{app}，通过 MCP 服务”（`settings.privacy.activity.byApp`）；右侧为“撤销”（`common.undo`），执行 `ops.undoEntry`。无法撤销的记录不显示按钮，已撤销的记录使用 `text-tertiary`。没有记录时显示“没有操作记录”（`settings.privacy.activity.empty`）。
- **错误报告：** 应用意外退出时，在本机保存一份报告，不含文件名、路径和文件内容，也不发送。“打开文件夹”关闭设置，并在新标签页中打开报告所在的文件夹，可在其中查看或删除报告，操作与其他文件相同。应用自动删除较早的报告，保留的数量与期限由宿主规定。发送功能为后续事项，提供之前不显示相应的开关，也不读取 `settings.sendErrorReports`。

### 窗口尺寸与语言

两种窗口尺寸下，内容均滚动。

## 关于 `settings-about`

查看版本，检查更新，导入、导出和重置设置，获取帮助。

- 原型：[中文](../prototypes/settings-about.html)、[英文](../prototypes/en/settings-about.html)、[1280 × 720](../prototypes/1280x720/settings-about.html)
- 参考截图：[浅色](../screenshots/settings-about.webp)、[深色](../screenshots/settings-about-dark.webp)
- 功能清单：12.8、12.17；负责模块：J，更新为 L，设置文件为 B

### 结构

| 区域 | 位置与尺寸 | 内容 |
|---|---|---|
| 版本卡片 | 264, 74，740 × 120 | `surface-well`，圆角 `radius-menu`，内边距 22、右 20，间距 20 |
| 更新设置 | 自 y 200 起，2 行 | 没有分组标题 |
| “设置”（`settings.about.sectionSettings`） | 标题 y 321，行自 y 347 起 | 2 行 |
| “支持”（`settings.about.sectionSupport`） | 标题 y 468，行自 y 494 起 | 4 行，每行 46，整行为按钮 |

- 版本卡片：左侧为 72 × 72 底板（`surface-raised`，`shadow-panel`，圆角 `radius-dialog`）与 44 px `logo`。中间为应用名称（`common.appName`，20 / 28 / 700）、版本（`settings.about.version`，13 / 20，`text-secondary`）、更新状态（16 px 图标与 13 / 20 `text-tertiary`，间距 6）。右侧为次要按钮。
- 支持行：18 px 图标（`text-secondary`）、名称（14 / 20 / 500）、说明（13 / 20，`text-tertiary`）、15 px 箭头（`text-tertiary`），间距 13。悬停时底色为 `surface-hover`，左右各延伸 12，圆角 `radius-control`。

| 名称 | 图标 | 说明 | 箭头与结果 |
|---|---|---|---|
| “更新日志”（`settings.about.releaseNotes.title`） | `notebook` | `settings.about.releaseNotes.description` | `arrow-up-right`，在默认浏览器中打开 |
| “帮助文档”（`settings.about.help`） | `book-open` | 无 | 同上 |
| “反馈问题”（`settings.about.feedback.title`） | `chat-text` | `settings.about.feedback.description` | 同上 |
| “开源许可”（`settings.about.licenses`） | `scales` | 无 | `caret-right`，打开[下级页面](#下级页面) |

### 设置项

| 名称 | 控件 | 可选值 | 默认值 | 生效 | 依赖或禁用条件 | 存储 |
|---|---|---|---|---|---|---|
| “自动更新”（`settings.about.autoUpdate.title`） | 开关 | 开、关 | 开 | 立即。关闭后停止后台检查和下载，仍可手动检查 | 无 | `settings.autoUpdate` |
| “更新渠道”（`settings.about.channel.title`） | 分段控件 | “正式版”（`settings.about.channel.stable`）、“预览版”（`settings.about.channel.preview`） | 正式版 | 立即，随后检查一次更新。改回正式版时不降级，等待更高版本的正式版 | 正在下载更新时，在下载完成后检查 | `settings.updateChannel` |
| “备份与迁移”（`settings.about.backup.title`） | 按钮 | “导入…”（`settings.about.backup.import`）、“导出…”（`settings.about.backup.export`） | — | 导入后立即 | 无 | `settings.import`、`settings.export` |
| “恢复默认设置”（`settings.about.restore.title`） | 按钮 | “恢复默认…”（`settings.about.restore.button`） | — | 确认后立即 | 无 | `settings.reset` |

### 状态

更新状态来自 `app.updateStatus`，由 `app.updateStatusChanged` 更新。

| 状态 | 图标 | 文字 | 按钮 |
|---|---|---|---|
| 最新 | `check-circle`（fill），`success` | “已是最新版本，上次检查：{time}”（`settings.about.upToDate`） | “检查更新”（`settings.about.checkUpdates`） |
| 检查中 | 14 px 进度环 | “正在检查更新”（`settings.about.checking`） | “检查更新”，不可用，文字保留，不另外显示进度环 |
| 有可用更新 | `info`，`text-secondary` | “有可用更新：{version}”（`settings.about.available`） | “下载”（`settings.about.download`）。“自动更新”开启时直接进入“下载中”，不显示此状态 |
| 下载中 | 14 px 进度环 | “正在下载更新，已完成 {percent}”（`settings.about.downloading`） | 不显示 |
| 已下载 | `check-circle`（fill），`success` | “更新已下载，重新启动 GoodFiles 后安装。”（`settings.about.ready`） | “重新启动”（`settings.about.restart`） |
| 失败 | 14 px `warning-circle`，`danger` | `error.updateCheckFailed` 或 `error.updateFailed` | “重试”（`common.retry`） |

图标的区域宽 16，进度环和 14 px 图标在其中居中，文字位置不变。尚未检查过更新时，不显示状态行，版本卡片的高度不变。

### 操作

- “重新启动”执行 `app.installUpdate`。有未结束的传输时，包括只有已暂停、需要处理或等待重新连接的任务，先显示确认对话框（`dialog.restartWhileTransferring.title`、`dialog.restartWhileTransferring.description`、`dialog.restartWhileTransferring.confirm`），确认后按钮改为“取消”（`common.cancel`），状态行显示 `settings.about.waitingForTransfers`，全部传输结束后重新启动。点击“取消”后不再重新启动，恢复“重新启动”按钮。上述任务未结束时继续等待，不自动跳过或取消。选择对话框中的“取消”时不更改。重新启动后恢复窗口与标签页。
- “导出…”打开系统的保存窗口，内容包括设置项、快捷键、标签和收藏，完成后通知 `toast.settingsExported`。“导入…”打开系统的文件选择窗口，文件中包含的设置覆盖现有设置，其余保持不变，完成后通知 `toast.settingsImported`。文件无效时不更改任何设置，显示 `error.settingsImportFailed`。导出内容不包含 API 密钥、已连接的应用、操作记录，以及 `ai.enabled`、`ai.model`、`ai.readNames`、`ai.readContents`、`ai.readImages`、`mcp.enabled`、`settings.sendErrorReports`、`settings.historyDays`。文件中含有这 8 项时，导入时忽略，当前的取值不变，以免恢复已失效的读取权限、重新启用已关闭的 AI 功能或 MCP 服务，或清除已有的记录。`settings.sendErrorReports` 为后续的发送功能保留，同样不得由文件开启。该限制由 `settings.export` 和 `settings.import` 执行，不得先写入再更正，`settings.changed` 也不包含所忽略的设置项。`settings.import` 只返回从文件写入的设置项，不得作为全部设置的当前状态。
- “恢复默认…”打开确认对话框（`dialog.restoreDefaults.title`、`dialog.restoreDefaults.description`、`dialog.restoreDefaults.confirm`），完成后通知 `toast.settingsRestored`。处理方式如下：

| 内容 | 处理 |
|---|---|
| 各页的设置项、快捷键方案与自定义内容 | 恢复默认值，“操作记录”的保留期限除外 |
| 全局搜索快捷键 | 恢复为 Ctrl Alt F，已停用时重新启用。已被其他应用占用时，保留原有的组合，见[键盘快捷键设置](#键盘快捷键设置-settings-shortcuts) |
| 登录 Windows 后在后台运行 | 恢复为开。`settings.reset` 不包含 `Integration.start_with_windows`，须另以 `shell.setIntegration` 写入，默认文件管理器的状态不变 |
| AI 功能与 MCP 服务 | 关闭，即恢复 `ai.enabled` 与 `mcp.enabled` 的默认值。所选模型和三类读取权限（`ai.model`、`ai.readNames`、`ai.readContents`、`ai.readImages`）同时恢复默认值。API 密钥、已下载的模型、已连接的应用及其权限保留，重新启用后可继续使用 |
| 标签、收藏、排除的文件夹、索引位置、各类记录及其保留期限、默认文件管理器 | 保持不变。执行 `settings.reset` 时须列出要恢复的设置项，且不包含 `settings.historyDays`。不得以空列表重置全部设置，否则较早的记录会被清除 |

- “反馈问题”不自动附加诊断信息，由用户在反馈页面中选择。
- 下级页面“开源许可”按名称列出全部依赖，每行显示名称、版本与许可证类型，单击展开许可证全文，等宽字体，13 / 20，`text-secondary`。内容随安装包提供，不访问网络。

### 窗口尺寸与语言

1280 × 720 中内容滚动。内容宽度小于 560 时，版本卡片的按钮移至文字下方，与文字左对齐，上间距 12，卡片高度随内容增加。
