# 首次使用与页面状态

本文规定首次使用的三个步骤，以及空文件夹、没有访问权限、位置未连接和读取中的页面。坐标和尺寸在 1440 × 900 的中文原型中测得，单位为 px。

- [首次使用](#首次使用-onboarding)
- [空文件夹](#空文件夹-state-empty)
- [没有访问权限](#没有访问权限-state-denied)
- [位置未连接](#位置未连接-state-offline)
- [读取中](#读取中-state-loading)

四种页面状态只替换页面标题以下的内容。侧栏、标签栏和路径栏保持可用，尺寸见 [主窗口结构](../layout.md#1-主窗口结构)。这些页面不显示视图栏、预览面板和操作栏，标签页名称、路径和页面标题立即更新。

## 首次使用 `onboarding`

设置外观、索引位置和 AI 的使用方式。首次启动应用且没有已保存的设置时，在主窗口之前显示。完成、跳过或关闭后不再出现。

- 原型：[中文](../prototypes/onboarding.html)、[英文](../prototypes/en/onboarding.html)
- 参考截图：[浅色](../screenshots/onboarding.webp)、[深色](../screenshots/onboarding-dark.webp)
- 功能清单：[1.10、8.16、10.16、11.5、11.6、12.2、12.3、12.10](../../architecture/features.md)；负责模块：J

### 公共结构

该原型为 2820 × 700 的展示页，自左而右为第 1 步至第 3 步的窗口，位于 x 50、970、1890，y 50。展示页底色不属于界面。下表坐标相对于窗口左上角。

| 区域 | 位置与尺寸 | 内容 |
|---|---|---|
| 窗口 | 880 × 600，在当前显示器居中，不可调整大小 | `surface-content`。圆角与阴影由 Windows 处理，没有侧栏、标签栏和路径栏 |
| 标题栏 | 高 44 | 右侧为最小化、最大化和关闭按钮，各 40 × 32；最大化不可用。其余区域用于拖动窗口 |
| 标题 | 72, 58，高 38 | `text-size-welcome` |
| 说明 | 上间距 6，行高 22 | `text-size-body`，`text-secondary` |
| 内容 | x 72，宽 736 | 见各步骤 |
| 步骤指示 | 左下，与按钮垂直居中，间距 6 | 当前步骤为 20 × 6 `text-primary`，其他为 6 × 6 `surface-track`。无障碍名称为 `onboarding.stepOf`，不响应点击 |
| 按钮 | y 524，高 36，右端 x 808，间距 10 | “继续” `onboarding.continue`，主要按钮；第 2 步起左侧为“上一步” `onboarding.back`，次要按钮，宽 70；第 1、2 步最左侧为“跳过” `onboarding.skip`，52 × 36，`text-size-body`，500，`text-secondary` |

### 第 1 步，外观

标题“选择界面外观” `onboarding.appearanceTitle`，说明“以下选项均可在设置中更改。” `onboarding.appearanceDescription`。

| 区域 | 位置与尺寸 | 内容 |
|---|---|---|
| 主题 | 上间距 30，三项，各 232 × 138，间距 20 | 固定的界面缩略图，圆角 12。依次为“浅色” `onboarding.themeLight`、“深色” `onboarding.themeDark`、“跟随系统” `onboarding.themeSystem`。跟随系统的左侧为浅色、右侧为深色，分界线由上方 58% 斜至下方 42% |
| 主题名称 | 上间距 10，居中 | `text-size-body`，500，`text-secondary`；选中时为 600，`text-primary` |
| 语言 | 上间距 30，高 58，上下沿 1 px `line` | “语言” `onboarding.language`，`text-size-body`，500；右侧 [下拉列表](../components.md#3-选择控件) 200 × 36，`text-size-label`，`caret-up-down` 14 |

- 主题未选中时为 1 px `ring` 描边，选中时为 2 px 间隙加 2 px `accent`。默认选中“跟随系统”，选择后整个窗口立即切换。
- 语言选项为“跟随系统” `settings.appearance.language.system`、“简体中文” `settings.appearance.language.selfName` 和 English，默认“跟随系统”。选择后所有文字立即切换，焦点和步骤不变。原型显示的是选择“简体中文”后的状态。

### 第 2 步，索引位置与导入

标题“选择需要索引的位置” `onboarding.indexTitle`，说明 `onboarding.indexDescription`。

| 区域 | 位置与尺寸 | 内容 |
|---|---|---|
| 位置列表 | 上间距 20，首行上沿与各行下沿为 1 px `line`；每行高 58，间距 14 | 图标 21，`text-secondary`，本地磁盘为 `hard-drive`，网络位置为 `hard-drives`；名称 `text-size-body`，500；说明 `text-size-caption`，`text-tertiary`；右侧为 [开关](../components.md#3-选择控件) |
| 选项 | 上间距 20，736 × 125，圆角 14，左右内边距 18 | `surface-well`，两行内容各高 62，中间为 1 px `line`。标题 `text-size-body`，500；说明 `text-size-label`，`text-tertiary`；右侧为开关 |
| 导入 | 第 1 行 | “导入“快速访问”中的文件夹” `onboarding.importQuickAccessTitle`，说明 `onboarding.importQuickAccessDescription` |
| 默认文件管理器 | 第 2 行 | “将 GoodFiles 设为默认文件管理器” `onboarding.defaultManagerTitle`，说明 `onboarding.defaultManagerDescription`，开关的无障碍名称为 `onboarding.setDefault` |

- 列出全部本地固定磁盘和已连接的网络位置，不列出可移动磁盘和光盘驱动器。名称格式为 `nav.driveLabel`，末尾截断。
- 本地磁盘默认开，说明为“预计 {count} 分钟” `onboarding.estimateMinutes`。网络位置默认关，说明为“预计 {count} 分钟，在后台进行” `onboarding.estimateBackground`。预计时间在计算完成前不显示，行高不变，不足 1 分钟时显示 1 分钟。
- 位置超过 3 个时，列表在内部滚动，选项和按钮位置固定。
- 导入默认开，进入主窗口时将文件夹按原有顺序添加到侧栏的收藏，不更改“快速访问”。“快速访问”中没有文件夹时不显示该行。
- “设为默认文件管理器”默认关。只有用户打开该开关后，才在进入主窗口时更改系统设置。更改失败时进入主窗口，并显示错误通知。
- 进入主窗口时，按默认值启用“登录 Windows 后在后台运行”，见[常规](settings.md#常规-settings-general)。`shell.setIntegration` 须同时传入 `Integration` 的两个字段，因此与“设为默认文件管理器”的选择一次写入，不分别调用。

### 第 3 步，AI

标题“选择 AI 功能的使用方式” `onboarding.aiTitle`，说明 `onboarding.aiDescription`。主要按钮为“开始使用” `onboarding.start`，88 × 36，不显示“跳过”。

| 区域 | 位置与尺寸 | 内容 |
|---|---|---|
| 选项 | 上间距 28，三张卡片，各 234.7 × 144，间距 16 | 圆角 16，内边距 20、20、18，1 px `ring`；图标 24，`text-secondary`；标题 `text-size-body`，600；说明 `text-size-label`，`text-secondary` |
| 提示 | 上间距 22 | `info` 16 与 `onboarding.aiNotice`，`text-size-label`，`text-tertiary` |

| 选项 | 图标 | 说明 | 选择后的行为 |
|---|---|---|---|
| “使用本地模型” `onboarding.aiLocalTitle` | `cpu` | `onboarding.aiLocalDescription`，含下载大小 | 进入主窗口后在后台下载，进度显示在设置的 AI 页，完成后显示 `toast.modelInstalled` |
| “使用云端模型” `onboarding.aiCloudTitle` | `cloud` | `onboarding.aiCloudDescription` | 进入主窗口后打开设置的 AI 页，焦点位于云端模型的“配置…” `settings.ai.cloud.setUp` |
| “暂不使用” `onboarding.aiNoneTitle` | `prohibit` | `onboarding.aiNoneDescription` | AI 功能保持关闭，不显示入口，不访问网络 |

选择前两项时，进入主窗口时写入 `ai.enabled` 与 `ai.model`；选择“暂不使用”时不写入。

默认选中“暂不使用”。选中的卡片为 1.5 px `accent` 描边、`accent-soft` 底，图标为 `accent`。

### 操作

- 每一步打开时，焦点位于第一组控件的当前选项，在第 2 步为首个开关。Tab 顺序自上而下，最后为“跳过”、“上一步”和主要按钮。主题与 AI 选项为单选组，使用方向键切换。
- 焦点不在按钮、开关和下拉列表时，Enter 执行主要按钮。“上一步”保留已选内容。
- “跳过”、关闭窗口和 Alt F4 的结果相同：已选择的内容生效，未到达的步骤使用默认值，随后进入主窗口。默认文件管理器只在用户打开开关后更改。
- 点击“开始使用”后立即显示主窗口，索引在后台开始，不等待完成。

### 语言

- 英文界面的卡片高 164，提示随之下移，其他控件的位置不变。
- 窗口尺寸固定，但不超过显示器的工作区。工作区高度不足 600 时，窗口高度减为工作区高度，标题栏、步骤指示和按钮相对于窗口上下边缘的位置不变；说明下方的内容整体滚动，滚动区域止于按钮上方 16 处，未滚动到末尾时底部显示 24 px 渐隐，第 2 步的位置列表此时不单独滚动。工作区宽度不足 880 时，窗口宽度减为工作区宽度，标题、内容、步骤指示和按钮的左右边距均为 32，主题与 AI 选项平均分配宽度。

## 空文件夹 `state-empty`

文件夹中没有任何可显示的项目时出现。

- 原型：[中文](../prototypes/state-empty.html)、[英文](../prototypes/en/state-empty.html)、[1280 × 720](../prototypes/1280x720/state-empty.html)
- 参考截图：[浅色](../screenshots/state-empty.webp)、[深色](../screenshots/state-empty-dark.webp)
- 功能清单：[1.1、5.1、5.9、6.1](../../architecture/features.md)；负责模块：A

### 结构

| 区域 | 位置与尺寸 | 内容 |
|---|---|---|
| 页面标题 | 300, 104，高 44 | 文件夹名称，`text-size-title`，右侧不显示数量 |
| 内容 | x 244 至 1440，y 148 至窗口底部，底部预留 90 | 各元素居中排列，中心线 x 842 |
| 图形 | 744, 344，196 × 134 | 空的 [大文件夹](../foundations.md#8-文件夹与缩略图)，圆角 12.9，前片高 77.7，不露出内容 |
| 标题 | y 500，高 28，上间距 22 | “此文件夹为空” `state.emptyFolder.title`，`text-size-panel` |
| 说明 | 上间距 6，行高 22，最宽 460，居中 | “将文件拖放到此处，或新建项目。” `state.emptyFolder.description`，`text-size-body`，`text-secondary` |
| 按钮 | y 578，上间距 22，间距 10 | “新建文件夹” `toolbar.newFolder`，主要按钮 126 × 36，`folder-plus` 17；“粘贴 3 个项目” `state.emptyFolder.paste`，次要按钮 180 × 36，`clipboard-text` 17，其后为 Ctrl V，`text-size-caption`，`text-tertiary` |

### 状态

- **剪贴板中没有文件：** 不显示粘贴按钮，新建按钮居中。剪贴板变化后立即更新。
- **只读：** 不显示说明和两个按钮。
- **没有写入权限：** 说明和按钮保持显示，执行时的处理见 [管理员权限](operations.md#管理员权限)。
- **拖放文件：** 内容区显示 [拖放目标](../interaction.md#目标) 的样式，边界为内容区内缩 12。
- **仅含隐藏的项目：** 与空文件夹相同。按 Ctrl H（`view.hidden`）显示隐藏的项目后，切换为列表。
- 新建或粘贴后立即切换为当前文件夹的视图，新建的文件夹进入重命名。

其他空状态使用相同版式，图形改为 [没有访问权限](#没有访问权限-state-denied) 中的图标底板，图标、文案与操作如下。

| 状态 | 图标 | 标题与说明 | 操作 |
|---|---|---|---|
| 找不到文件夹 | `folder-simple` | `state.notFound.title`、`state.notFound.description` | “转到上级文件夹” `state.notFound.goToParent` |
| 筛选没有结果 | `funnel-simple` | `state.filterEmpty.title`、`state.filterEmpty.description` | “清除筛选” `state.filterEmpty.clear`，视图栏保持显示 |
| 驱动器中没有磁盘 | `hard-drive` | `state.driveEmpty.title`、`state.driveEmpty.description` | “重试” `common.retry` |

### 操作

- 焦点位于文件区域。按 Tab 依次到达“新建文件夹”和粘贴按钮，不自动聚焦按钮。
- Ctrl Shift N（`file.newFolder`）、Ctrl V（`file.paste`）和空白处的 [右键菜单](operations.md#右键菜单-context-menu) 在整个内容区有效。

### 窗口尺寸与语言

- 1280 × 720：标题 252, 96，高 36；图形 650, 246；按钮 y 480；中心线 x 748。元素尺寸不变。
- 内容宽度小于 400 时，两个按钮上下排列，间距 10。

## 没有访问权限 `state-denied`

当前账户没有读取该文件夹的权限时出现。

- 原型：[中文](../prototypes/state-denied.html)、[英文](../prototypes/en/state-denied.html)、[1280 × 720](../prototypes/1280x720/state-denied.html)
- 参考截图：[浅色](../screenshots/state-denied.webp)、[深色](../screenshots/state-denied-dark.webp)
- 功能清单：[1.20、8.7](../../architecture/features.md)；负责模块：A（界面）、C（管理员权限）

### 结构

内容区的范围与居中方式同 [空文件夹](#空文件夹-state-empty)。

| 区域 | 位置与尺寸 | 内容 |
|---|---|---|
| 图标底板 | 804, 344，76 × 76 | `surface-selected`、`radius-plate`，内为 `lock-key` 34，`text-secondary` |
| 标题 | y 442，高 28，上间距 22 | “没有访问权限” `state.accessDenied.title`，`text-size-panel` |
| 说明 | 上间距 6，行高 22，最宽 460，居中 | `state.accessDenied.description`，`text-size-body`，`text-secondary` |
| 按钮 | y 520，上间距 22，间距 10 | “以管理员身份打开” `state.accessDenied.openAsAdmin`，主要按钮 168 × 36，`shield-check` 17；“查看权限” `state.accessDenied.viewPermissions`，次要按钮 84 × 36 |
| 错误代码 | y 590，高 24，上间距 34 | “错误代码 0x80070005” `common.errorCode`，`text-size-label`，`text-tertiary`；“复制详细信息” `common.copyDetails`，`copy` 14，文字按钮，`text-secondary` |

### 状态

- **等待授权：** 点击“以管理员身份打开”后显示 Windows 的授权窗口，按钮为处理中状态，“查看权限”不可用。
- **授权成功：** 在原位置显示文件夹内容，权限仅对此次打开有效。离开该文件夹后再次进入时，重新请求。
- **取消授权：** 页面不变，显示错误通知 `error.elevationCanceled`，焦点回到按钮。
- **设置为不允许：** “访问受保护的文件夹” `settings.privacy.protected.title` 为“不允许”时，不显示“以管理员身份打开”，“查看权限”仍为次要按钮。
- **部分项目没有权限：** 不使用本页面，正常显示文件夹，打开该项目时再提示。

### 操作

- 焦点位于文件区域。Tab 顺序为“以管理员身份打开”、“查看权限”、“复制详细信息”。
- “查看权限”打开 [属性](operations.md#属性-properties) 的“权限”选项卡，关闭后焦点回到该按钮。
- “复制详细信息”复制路径、操作、错误代码和系统说明，并显示 `toast.detailsCopied`。
- F5（`nav.refresh`）重新读取，权限已更改时显示文件夹内容。

### 窗口尺寸与语言

- 1280 × 720：图标底板 710, 246；按钮 y 422；错误代码 y 492。
- 英文说明为两行，按钮位于 y 531，宽 203.6 和 146.3，错误代码位于 y 601。

## 位置未连接 `state-offline`

网络位置无法连接时出现，显示上次保存的文件夹内容。

- 原型：[中文](../prototypes/state-offline.html)、[英文](../prototypes/en/state-offline.html)、[1280 × 720](../prototypes/1280x720/state-offline.html)
- 参考截图：[浅色](../screenshots/state-offline.webp)、[深色](../screenshots/state-offline-dark.webp)
- 功能清单：[1.14、1.21、3.18](../../architecture/features.md)；负责模块：B（连接与缓存）、A（界面）

### 结构

侧栏中该位置为当前项，图标为 `cloud-slash` 18，文字为 `text-tertiary`，右侧以“未连接” `nav.notConnected` 代替可用空间。标签页图标为 `hard-drives` 17。

| 区域 | 位置与尺寸 | 内容 |
|---|---|---|
| 标题 | 300, 104，高 44 | 位置名称，`text-size-title`；右侧 14 为“未连接” `nav.notConnected`，`text-size-body`，`text-tertiary`，基线对齐 |
| 横幅 | 300, 168，1100 × 68 | [提示横幅](../components.md#22-选项卡横幅与设置行)，`tag-amber-soft` 底、`tag-amber` 文字；`wifi-slash` 22；标题 `state.offline.title`，`text-size-body`，600；说明 `state.offline.description`，`text-size-label`；“立即重试” `common.retryNow` 主要按钮 1302, 186，84 × 32 |
| 表头 | y 254，高 36，上间距 18 | `text-size-caption`，`text-tertiary`：“名称” `column.name`；“状态” `column.status`，x 1034 宽 140；“内容” `column.contents`，x 1186 宽 110；“修改日期” `column.modified`，x 1308 宽 92，右对齐 |
| 列表 | 自 y 290，行高 `size-row` | 24 px 图标；名称 `text-size-body`，500；状态图标 16，间距 6，`text-size-label`；内容和日期 `text-size-label`，`text-tertiary` |

### 数据

| 项目 | 名称 | 状态 |
|---|---|---|
| 已脱机保存 | `text-primary` | `check-circle` 与“已脱机保存” `state.offline.available`，`success` |
| 未保存 | `text-tertiary` | `cloud-slash` 与“连接后可用” `state.offline.unavailable`，`text-tertiary` |

- 横幅标题中的路径按 [长度与截断](../copy.md#6-长度与截断) 折叠，保留首段和末两段。`{time}` 为内容的保存时间，格式见 [日期、数字与大小](../copy.md#4-日期数字与大小)。`{seconds}` 每秒更新，不重复播报。
- “内容”列对图片文件夹使用 `common.imageCount`，其他文件夹使用 `common.itemCountShort`，文件显示大小，未知时留空。
- 列表按文件夹原有的排序方式显示，文件夹在前，不显示文件夹卡片。

### 状态

- **自动重试：** 间隔为 30 秒，倒计时归零或点击“立即重试”时重新连接。连接期间按钮为处理中状态，说明不变。
- **恢复连接：** 移除横幅，侧栏恢复位置图标与可用空间，以实际内容更新列表，恢复原来的视图和视图栏，保留选择和滚动位置，显示 `toast.driveConnected`。
- **没有缓存：** 说明为 `state.offline.descriptionNoCache`，不显示表头和列表。
- **用户名或密码不正确：** 横幅标题为 `error.networkCredentials`，不显示说明，按钮为“重新登录” `error.networkCredentialsAction`，停止自动重试。
- **使用中断开：** 保留已显示的内容，在标题下方插入横幅，列表以首个可见项为基准保持位置。

### 操作

- 焦点位于列表首项，按 Shift Tab 到达“立即重试”。选择、排序、直接输入筛选和复制路径正常使用。
- 已脱机保存的项目可以打开和预览，不能更改。使用其他应用打开时提供只读的副本。
- 打开未保存的文件夹时，进入该文件夹的未连接页面。打开未保存的文件时，显示错误通知 `error.networkUnreachable`。
- 剪切、移动到、重命名、删除、粘贴和新建对全部项目不可用；复制和复制到只对已脱机保存的项目可用。提示见 [只读与未连接](operations.md#只读与未连接)。向此位置拖放时显示不可放置，使用相同文案。
- 标签和备注保存在本机，仍可更改。

### 窗口尺寸与语言

- 1280 × 720：横幅 252, 152，按钮 1150, 170；表头 y 238，高 36；行自 y 274，高 36；状态、内容、日期列位于 x 882、1034、1156。
- 内容宽度不大于 560 时隐藏“内容”列，状态只显示图标，文字在工具提示中显示。
- 英文界面的日期列宽 138，左移至 x 1262，其他列随之左移。“立即重试”宽 95.5。

## 读取中 `state-loading`

打开文件夹后 300 ms 内未显示内容时出现。标签页图标为所在位置的图标，侧栏当前项为包含该文件夹的位置。

- 原型：[中文](../prototypes/state-loading.html)、[英文](../prototypes/en/state-loading.html)、[1280 × 720](../prototypes/1280x720/state-loading.html)
- 参考截图：[浅色](../screenshots/state-loading.webp)、[深色](../screenshots/state-loading-dark.webp)
- 功能清单：[1.8、1.14、3.16](../../architecture/features.md)；负责模块：B（读取）、A（界面）

### 结构

| 区域 | 位置与尺寸 | 内容 |
|---|---|---|
| 标题 | 300, 104，高 44 | 文件夹名称，`text-size-title` |
| 进度 | y 162，高 26，上间距 14，下间距 24，元素间距 12 | 不确定 [进度条](../components.md#18-进度) 180 × 4；“正在读取” `state.loading.starting`，`text-size-body`，`text-secondary`；“停止” `state.loading.stop` 按钮，高 26，左右内边距 8，圆角 7，`text-size-label`，1 px `ring` |
| 文件夹占位 | y 212，四个，各 263 × 170，间距 16 | 圆角 17；其下 12 为名称占位，高 12，圆角 6，宽 72、96、64、88 |
| 列表占位 | 自 y 428，七行，行高 `size-row` | 图标 24 × 24，圆角 6；名称高 12，圆角 6，宽 210、164、238、142、196、176、220；日期 x 1232，宽 64；大小右对齐，宽 48 |

占位均为 `surface-track`，明暗变化见 [反馈与读取](../interaction.md#7-反馈与读取)。各行的不透明度由上至下为 1、0.89、0.78、0.67、0.56、0.45、0.34。

### 数据

- 读取到首批内容前，文字为“正在读取”。此后读取时间超过 2 秒时，文字改为“已读取 {loaded} 项，共 {total} 项” `state.loading.progress`，进度条显示实际进度；总数未知时，文字为 `state.loading.unknownTotal`，进度条保持不确定状态。数字每 100 ms 最多更新一次。
- 占位按该文件夹上次使用的视图和密度显示；首次打开时使用列表。图库、分栏和时间线的占位与各自内容的尺寸一致，没有文件夹记录时不显示文件夹占位。

### 状态

- **300 ms 内：** 不显示进度和占位，标题、路径与标签页已更新，内容区保持空白。
- **读取到首批内容：** 实际内容自上而下替换对应的占位，表头和视图栏同时出现，位置不变。进度行保留至读取完成，随后移除，内容保持首个可见项的位置。
- **读取完成：** 移除进度行和剩余占位。没有任何项目时显示 [空文件夹](#空文件夹-state-empty)。
- **已停止：** 移除占位，保留已读取的内容。进度行改为 `state.loading.stopped`，按钮改为“刷新” `menu.context.refresh`，不显示进度条。
- **读取失败：** 没有权限时显示 [没有访问权限](#没有访问权限-state-denied)，连接断开时显示 [位置未连接](#位置未连接-state-offline)，文件夹不存在时显示 `state.notFound.title`。
- 重新读取已显示的文件夹时不使用本页面，原有内容保持显示。

### 操作

- 焦点位于文件区域，按 Tab 到达“停止”。读取完成后，“停止”上的焦点移到文件区域。
- “停止”和 Esc 均停止读取。读取期间，后退、切换标签页和打开其他位置立即生效，并取消本次读取。
- 开始时播报一次 `aria.live.loading`，完成后播报 `aria.live.folderOpened`。占位对辅助技术隐藏，内容区标记为忙碌。

### 窗口尺寸与语言

- 1280 × 720：进度 y 146；文件夹占位 y 196，各 237 × 118；列表自 y 360，行高 36。
- 占位的数量由可见区域决定，列表占位最多七行。
- 英文界面的日期列位于 x 1186，宽 138。
