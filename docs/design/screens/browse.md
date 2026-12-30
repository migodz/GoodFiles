# 浏览与主页

本文件规定列表、图库、分栏、时间线、多选、双窗格和主页的页面结构、数据、状态与操作。

- [列表](#列表-browse-list)
- [紧凑列表](#紧凑列表-browse-compact)
- [图库，文件与文件夹](#图库文件与文件夹-browse-gallery)
- [分栏](#分栏-browse-columns)
- [时间线](#时间线-browse-timeline)
- [多选](#多选-browse-multiselect)
- [双窗格](#双窗格-browse-split)
- [主页](#主页-home)

以下规定适用于本文件的全部页面：

- 坐标与尺寸的单位为 px，以窗口左上角为原点，除另行注明外，取自 1440 × 900、中文界面。
- 侧栏、标签栏、路径栏的位置与各级宽度见 [layout.md 第 1 节](../layout.md#1-主窗口结构)、[第 2 节](../layout.md#2-宽度分级)，组件见 [components.md](../components.md#5-侧栏) 第 5 至 7 节。侧栏中当前文件夹对应的项目为选中状态，路径栏的首段为磁盘或网络位置。
- 深色主题的布局与浅色主题相同，只更换令牌取值。
- AI 功能关闭时，不显示“AI 操作”（`ai.actions`）和“AI 批量重命名”（`ai.renamePanel`），其余项目依次补位。
- Tab 的区域顺序与停留位置见 [interaction.md 第 6 节](../interaction.md#6-焦点)。视图栏为一个停留位置，← → 依次移至视图切换的各项与右侧各按钮，Enter 或空格键执行。
- 读取中、空文件夹、无权限、未连接的界面见 [读取中](states.md#读取中-state-loading)、[空文件夹](states.md#空文件夹-state-empty)、[没有访问权限](states.md#没有访问权限-state-denied)、[位置未连接](states.md#位置未连接-state-offline)，时间要求见 [interaction.md 第 7 节](../interaction.md#7-反馈与读取)。

## 列表 `browse-list`

以行显示文件夹内容。视图为列表、密度为舒适或标准时使用。原型为舒适密度，选中一个文件，预览面板打开。

- 原型：[中文](../prototypes/browse-list.html)、[英文](../prototypes/en/browse-list.html)、[1280 × 720](../prototypes/1280x720/browse-list.html)、[1920 × 1080](../prototypes/1920x1080/browse-list.html)、[960 × 1040](../prototypes/960x1040/browse-list.html)
- 参考截图：[浅色](../screenshots/browse-list.webp)、[深色](../screenshots/browse-list-dark.webp)
- 功能清单：3.1、3.6 至 3.9、3.11、3.14、3.16、3.17、4.1 至 4.9、9.1、11.3；负责模块：A，预览面板为 G

### 结构

| 区域 | 位置与尺寸 | 内容 |
|---|---|---|
| 标题 | 300, 104，宽 716 | 文件夹名称，`text-size-title`，`text-primary` |
| 说明 | 300, 154，高 20 | 文件夹说明，`text-size-body`，字重 400，`text-secondary` |
| 视图栏 | y 194，高 32 | 左侧为 [视图切换](../components.md#3-选择控件)，自 x 288 起，四项宽 75、75、75、89，间距 2，圆角 `radius-panel`；图标依次为 `list`、`squares-four`、`columns`、`chart-bar-horizontal`。右侧至 1016，依次为“筛选”（`toolbar.filter`，`funnel-simple`）、“排序和分组”（`toolbar.sortAndGroup`，`arrows-down-up`），均为 28 × 28，间距 2；其后间隔 10 为“新建”（`toolbar.new`，`plus`），74 × 32，[主要按钮](../components.md#2-按钮) |
| 文件夹卡片 | y 246，每行 4 个，各宽 167，间距 16 | [文件夹图形](../foundations.md#8-文件夹与缩略图) 高 108；其下间隔 10 为名称行，高 20，左右内边距 3：名称 14 px、字重 500，右侧为项目数，13 px，`text-tertiary` |
| 表头 | y 404，高 36 | “文件，{count} 项”（`list.filesHeading`）、“标签”（`column.tags`）、“修改日期”（`column.modified`，原型的排序列，降序）、“大小”（`column.size`，右对齐），`text-size-caption`，`text-tertiary` |
| 文件行 | y 440 起，每行 290 至 1026，高 `size-row`，圆角 `radius-control` | [列表行](../components.md#8-列表行)。图标区域 x 300，宽 24；名称 x 336；标签 x 752；日期 x 848；大小右对齐至 1016 |
| 预览面板 | 1044, 56，384 × 832，圆角 `radius-panel` | [预览面板](../components.md#10-预览面板)。工具行图标依次为 `caret-double-right`、`arrows-out-simple`、`star`、`share-network`、`dots-three`，工具提示为 `tooltip.closePreview`、`tooltip.expandPreview`、`tooltip.favorite`、`tooltip.share`、`tooltip.moreActions`。文件与文件夹均可收藏，已收藏时图标为 `star`（fill），工具提示为 `tooltip.unfavorite` |
| 页面缩略图 | y 408，四张 81 × 54，间距 9 | 当前页外侧为 2 px `surface-raised` 间隙与 2 px `accent` 环，圆角 `radius-key` |
| 文件名 | 1068, 484 | `text-size-panel`，扩展名与名称的样式相同 |
| 属性 | y 528 起，行高 22，间距 12 | 属性名 x 1068，前置 16 px 图标，间距 8；属性值 x 1172，`text-size-label` |
| 备注 | y 723，位于 1 px `line` 分隔线之下 | “备注”（`preview.notes`），13 px，`text-tertiary`；正文行高 22。没有备注时不显示 |
| 面板底部 | y 836，高 32 | “打开”（`common.open`，主要按钮）、“AI 操作”（`ai.actions`，`sparkle`，次要按钮），间距 8；右侧为 Enter 键帽 |

### 数据

- 说明取自文件夹备注，单行，末尾截断，悬停显示全文。没有备注时不占位，视图栏上移至 y 168。
- 列表标题右侧不显示摘要，文件数量显示在表头。文件夹改为普通行时，首列标题改为“名称”（`column.name`），标题右侧显示 `common.itemCount`。
- 文件夹项目数只计直接包含的项目。尚未统计完成时留空，完成后填入，不改变布局。
- 日期使用简短日期，大小按 [copy.md 第 4 节](../copy.md#4-日期数字与大小) 的规则。名称过长时在中间截断并保留扩展名。
- 预览面板的属性与顺序见 [各类文件预览](images.md#各类文件预览-preview-types)，标签、日期、位置与备注的规则见 [components.md 第 10 节](../components.md#10-预览面板)。原型为 PDF 文件，属性的图标依次为 `tag`、`file`、`database`、`calendar-blank`、`folder-simple`。
- 只有 PDF 与演示文稿显示页面缩略图，没有时文件名移至 y 416，其后内容依次上移。

### 状态

- 打开文件夹后没有选择，预览面板显示当前文件夹的信息与备注。
- 选中一项时不显示操作栏。选中两项及以上时见 [多选](#多选-browse-multiselect)。
- 当前排序列的标题为 `text-primary`、字重 500，其后间隔 4 显示 12 px 箭头（bold），降序为 `arrow-down`，升序为 `arrow-up`。
- 舒适密度不显示密度按钮。标准密度的视图栏显示密度按钮（见 [紧凑列表](#紧凑列表-browse-compact)），行高为 `size-row-compact`，文件夹改为普通行，排在文件之前，大小列留空。文件夹中没有文件时，大小列改为“内容”（`column.contents`，宽 110），显示 `common.itemCountShort`。

### 操作

- 焦点位于文件区域，键盘位置在首个文件夹卡片。卡片与文件行之间的方向键操作见 [keyboard.md 第 3 节](../keyboard.md#3-文件区域的方向键)。
- Enter 打开所选项目，空格键打开快速预览，Alt P 显示或隐藏预览面板。Ctrl +、Ctrl − 逐级更改密度，Ctrl 0 恢复舒适密度。关闭预览面板后，内容右边界移至 1400，焦点回到文件区域。

### 窗口尺寸与语言

| 项目 | 1280 × 720 | 960 × 1040 | 1920 × 1080 |
|---|---|---|---|
| 内容左右边界 | 252 至 912 | 28 至 936，侧栏收起，视图切换自 x 18 起，四项宽 71、71、71、85 | 336 至 1428 |
| 说明、视图栏 y | 134、166 | 154、194 | 154、194 |
| 文件夹卡片宽、图形高 | 153、76.5，与名称间距 7 | 215、139.1 | 261、168.9 |
| 表头 y、高 | 323.5、32 | 435.1、36 | 464.9、36 |
| 行高 | 36 | 40 | 40 |
| 列 | 与 1440 × 900 相同 | 增加“类型”（`column.type`），宽 124 | 增加“类型”，宽 124 |
| 预览面板 | 932, 56，336 × 652，预览底高 226，不显示备注 | 收起 | 1468, 56，440 × 1012 |

- 英文界面的日期列宽 138，属性名宽 138，原型中的备注占两行。

## 紧凑列表 `browse-compact`

以较小的行高显示较多文件。视图为列表、密度为紧凑时使用，“下载”文件夹默认采用。原型按修改日期分组并降序排列，预览面板关闭。

- 原型：[中文](../prototypes/browse-compact.html)、[英文](../prototypes/en/browse-compact.html)、[1280 × 720](../prototypes/1280x720/browse-compact.html)
- 参考截图：[浅色](../screenshots/browse-compact.webp)、[深色](../screenshots/browse-compact-dark.webp)
- 功能清单：3.1、3.6 至 3.8、3.10、3.16、4.1 至 4.8；负责模块：A

### 结构

| 区域 | 位置与尺寸 | 内容 |
|---|---|---|
| 标题 | 300, 96 | 文件夹名称，`text-size-title`；右侧间隔 14 为“{count} 个项目，{size}”（`common.itemCountSize`），14 px，`text-tertiary`，基线对齐 |
| 视图栏 | y 152，高 32 | 视图切换与 [列表](#列表-browse-list) 相同。右侧至 1400，依次为密度按钮（1188, 154，68 × 28，[无底色按钮](../components.md#2-按钮)，图标 `rows`，“紧凑”`view.densityCompact`）、筛选、排序和分组、新建 |
| 表头 | y 194，高 34 | “名称”（`column.name`，x 300）、“来源”（`column.source`，x 802，宽 180）、“类型”（`column.type`，x 994，宽 130）、“修改日期”（`column.modified`，x 1136，宽 180）、“大小”（`column.size`，右对齐至 1400，宽 72） |
| 分组标题 | 高 34，首组 y 228 | x 296 为 12 px `caret-down`（bold），间隔 8 为分组名称，13 px、字重 600；其后为数量，12 px，`text-tertiary` |
| 文件行 | 290 至 1410，高 `size-row-dense`，圆角 `radius-control` | 图标 22，图片缩略图 20，均在 24 px 宽的区域内居中；名称 x 336；其余各列为 13 px，`text-tertiary` |

### 数据

- 不显示说明和文件夹卡片。文件夹以普通行显示，排在所在分组的最前。
- 摘要的大小为文件大小之和，不含子文件夹的内容。
- 日期为完整日期。按日期分组以外的列表使用简短日期。
- 来源为下载来源的网站域名或应用名称，末尾截断。没有来源记录时显示“本机”（`column.sourceThisPc`），邮件、网盘、网络位置分别为 `column.sourceEmail`、`column.sourceCloudDrive`、`column.sourceNetwork`。
- 日期分组依次为“未来”（`group.future`）、“今天”（`group.today`）、“昨天”（`group.yesterday`）、“本周早些时候”（`group.earlierThisWeek`）、“上周”（`group.lastWeek`）、“本月早些时候”（`group.earlierThisMonth`）、“上个月”（`group.lastMonth`）、“今年早些时候”（`group.earlierThisYear`）、“更早”（`group.earlier`）、“日期未知”（`group.unknownDate`）。每周从周一开始，每个项目归入首个符合的分组，没有项目的分组不显示。

### 状态

- 当前排序列的标题为 `text-primary`、字重 500，其后间隔 4 为 12 px 箭头（bold），降序为 `arrow-down`，升序为 `arrow-up`。
- 选中一项时整行为 `surface-selected`，不显示操作栏。
- 折叠的分组只保留标题，图标改为 `caret-right`（bold），选择仍保留。每个文件夹分别记住折叠状态。

### 操作

- 点击密度按钮显示 [视图选项](operations.md#视图选项) 菜单，关闭后焦点回到密度按钮。选择“舒适”（`view.densityComfortable`）后不再显示密度按钮，菜单关闭时焦点移至文件区域。
- 点击分组标题折叠或展开。键盘位置在分组标题上时，← 折叠，→ 展开，空格键选中该组全部项目。
- 按 Alt P 打开预览面板后，内容宽度小于列宽之和时横向滚动，名称列不小于 200。

### 窗口尺寸与语言

- 1280 × 720：标题 y 96，`text-size-title-compact`；视图栏 y 144；表头 y 188；首个分组 y 222。列表超出窗口时纵向滚动。行高、分组标题高和各列宽度不变，名称列缩小。
- 英文界面的各列宽度不变，密度按钮宽 97.8。

## 图库，文件与文件夹 `browse-gallery`

以预览图显示多种文件。视图为图库且文件夹不以图片为主时使用。原型中选中一个文件，预览面板关闭，底部显示操作栏。

- 原型：[中文](../prototypes/browse-gallery.html)、[英文](../prototypes/en/browse-gallery.html)、[1280 × 720](../prototypes/1280x720/browse-gallery.html)
- 参考截图：[浅色](../screenshots/browse-gallery.webp)、[深色](../screenshots/browse-gallery-dark.webp)
- 功能清单：3.2、3.5、3.11、3.12、3.16、3.17、4.1 至 4.8；负责模块：G，缩略图数据为 E，操作栏中的操作为 I

### 结构

| 区域 | 位置与尺寸 | 内容 |
|---|---|---|
| 标题 | 300, 104 | 文件夹名称，`text-size-title`；右侧为 `common.itemCount`，样式同紧凑列表 |
| 视图栏 | y 160，高 32 | 视图切换之外，右侧增加 [滑块](../components.md#3-选择控件)“缩略图大小”（`toolbar.thumbnailSize`）：1104, 166，左端 14 px、右端 20 px 的 `image` 图标，轨道 90 × 4，圆钮 16，间距 9；其后为筛选、排序和分组、新建 |
| 文件夹卡片 | y 210，每行 4 个，各宽 261.5，间距 18 | 图形高 150，名称行与 [列表](#列表-browse-list) 相同 |
| 文件网格 | y 412，每行 5 个，各宽 205.6，列距 18，行距 20 | 预览底高 138，`surface-well`，圆角 `radius-preview`；间隔 9 为名称行，高 20，左右内边距 3：名称 14 px、字重 500，右侧为大小，12 px，`text-tertiary`，间距 8 |
| 操作栏 | 461, 842，778.7 × 46，以内容列中心 850 居中 | [底部操作栏](../components.md#12-底部操作栏)：文件名、“打开”（`common.open`，`arrow-square-out`，Enter）、“预览”（`menu.context.preview`，`eye`，空格键，键名显示为 Space）、“重命名”（`common.rename`，`cursor-text`，F2）、“移动到”（`menu.actionBar.moveTo`，`folder-simple`，Ctrl Shift M）、“AI 操作”（`ai.actions`，`sparkle`，Ctrl J）、“更多操作”（`tooltip.moreActions`，`dots-three`） |

各类文件在预览底中的显示方式：

| 类型 | 显示方式 |
|---|---|
| 文字文档、Markdown、代码 | 页面自预览底上沿以下 18 处开始，下部裁切，带 `shadow-paper` |
| 表格、PDF、图片、PSD | 完整显示，按比例缩放并居中，带 `shadow-paper` |
| 音频 | 波形 150 × 84，已播放部分为 `text-primary`，其余为 `waveform-rest`；其下为当前位置与总时长，12 px，`text-tertiary` |
| 视频 | 画面填满预览底，中央为 42 px 圆形播放按钮，右下角为时长，距右 9、距下 8 |
| 压缩文件 | 文件夹图形，露出压缩文件中的内容 |
| 其他 | 48 px 的类型图标，居中 |

### 数据

- 摘要的数量为文件夹与文件的总数。
- 网格的列数与项目宽度按 [components.md 第 9 节](../components.md#9-图库项与文件夹) 的公式计算。预览底高度只由缩略图大小决定，各档依次为 92、115、138、184、245，不随窗口宽度变化。
- 名称过长时在中间截断并保留扩展名，大小始终完整显示。

### 状态

- 选中时，预览底外侧为 2 px `surface-content` 间隙与 2 px `accent` 环，名称行无底色。文件夹卡片的选中环围绕文件夹图形。
- 选中一个文件或文件夹即显示操作栏。选中多项时，操作栏内容见 [多选](#多选-browse-multiselect)，各项右上角显示复选标记。取消选择后操作栏关闭。
- 缩略图未就绪时显示类型图标。无法生成缩略图时保留类型图标，不显示错误文字。

### 操作

- 拖动滑块或按 Ctrl +、Ctrl − 更改大小，共 5 档，默认第 3 档；Ctrl 0 恢复默认。文件夹卡片的大小不随之变化。
- 滑块单独为一个 Tab 停留位置，位于视图栏的其他控件之后，朗读名称为 `aria.thumbnailSize`。
- 文件夹卡片与文件网格属于同一区域，方向键可跨越两部分。

### 窗口尺寸与语言

- 1280 × 720：标题 y 96，视图栏 y 144，文件夹卡片 y 188，各宽 235.5，图形高仍为 150，与名称间距 7；文件网格 y 387，每行 5 个，各宽 184.8；操作栏的宽度随内容，以内容列居中，不显示快捷键。
- 内容可继续滚动时，内容区底部显示高 96 的 `fade-content` 渐隐，见 [layout.md 第 5 节](../layout.md#5-滚动区域)。
- 英文界面的操作栏宽 871.8。宽度不足时的处理见 [components.md 第 12 节](../components.md#12-底部操作栏)。

## 分栏 `browse-columns`

逐级显示文件夹。视图为分栏时使用。原型显示三级，选中第三栏的一个文件，预览面板打开。

- 原型：[中文](../prototypes/browse-columns.html)、[英文](../prototypes/en/browse-columns.html)、[1280 × 720](../prototypes/1280x720/browse-columns.html)
- 参考截图：[浅色](../screenshots/browse-columns.webp)、[深色](../screenshots/browse-columns-dark.webp)
- 功能清单：3.3、3.16、4.1、4.2、9.1；负责模块：A，目录数据为 B，预览面板为 G

### 结构

| 区域 | 位置与尺寸 | 内容 |
|---|---|---|
| 标题 | 300, 104 | 当前选中项所在的文件夹名称，右侧为 `common.itemCount` |
| 视图栏 | y 168，高 32 | 与 [列表](#列表-browse-list) 相同，右侧至 1016 |
| 分隔线 | y 220，自 244 至窗口右侧 | 1 px `line`，从预览面板下方经过 |
| 第一栏、第二栏 | x 244、484，各宽 240，自 y 221 至窗口底部 | 右侧为 1 px `line`，栏内边距为上 10、左右 8 |
| 末栏 | x 724 至 1044 | 占用剩余宽度，止于预览面板左侧，不显示右侧分隔线 |
| 行 | 高 34，间距 1，圆角 `radius-row`，左右内边距 9 | 图标区域 22，间隔 9 为名称，14 px、字重 500；文件夹行右侧为 12 px `caret-right`，`text-tertiary` |
| 预览面板 | 1044, 56，384 × 832 | 与 [列表](#列表-browse-list) 相同。文件名 y 416，属性 y 460 起 |
| 图层 | 1068, 687，位于分隔线之下 | “图层，{count} 个”（`preview.layers`），13 px，`text-tertiary`；间隔 10 为图层标签：高 28，左右内边距 10，圆角 `radius-segment`，`surface-well`，间距 8，图标 14 |

### 数据

- 摘要为当前文件夹的项目数，切换栏后更新。
- 每栏按当前排序方式显示，文件夹排在前面。名称在中间截断并保留扩展名，不显示日期、大小和标签。
- PSD 文件的属性依次为“标签”、“类型”、“尺寸”（`preview.dimensions`，`frame-corners`）、“大小”、“修改日期”、“位置”，其后为图层，其他文件见 [各类文件预览](images.md#各类文件预览-preview-types)。图层标签依次显示最上方的图层，单行，放不下的不显示。图标按图层类型使用 `text-t`、`image` 或 `square`。

### 状态

- 所在路径中的文件夹为 `surface-selected`，当前选中的项目为 `accent-soft`，选中行的扩展名为 `text-secondary`。
- 下一栏尚未就绪时，该栏立即出现；超过 300 ms 时显示高 34 的占位行。
- 文件夹为空时，对应的栏内居中显示 `state.emptyFolder.title`；无权限时显示 `state.accessDenied.title`。均为 13 px，`text-tertiary`，不影响其他栏。
- 未选中文件时不显示预览面板的文件内容，面板显示当前文件夹的信息。

### 操作

- 单击、双击和 Enter 的作用、栏宽调整范围见 [components.md 第 24 节](../components.md#24-分栏)。
- → 进入所选文件夹并选中其首项，← 返回上一栏。整个分栏区域为一个 Tab 停留位置，返回时位于当前一栏。
- 多选限于同一栏。在另一栏中选择时，取消原有选择。

### 窗口尺寸与语言

- 1280 × 720：标题 y 96，视图栏 y 144，分隔线 y 188；前两栏宽 240，末栏 696 至 932，宽 236。行高不变，图层仍显示。
- 末栏的剩余宽度小于 160 时，各栏保持原宽并横向滚动。
- 英文界面的结构相同。

## 时间线 `browse-timeline`

按日期横向排列文件。视图为时间线时使用。原型显示有项目的最近 7 个日期，选中一个文件。

- 原型：[中文](../prototypes/browse-timeline.html)、[英文](../prototypes/en/browse-timeline.html)、[1280 × 720](../prototypes/1280x720/browse-timeline.html)
- 参考截图：[浅色](../screenshots/browse-timeline.webp)、[深色](../screenshots/browse-timeline-dark.webp)
- 功能清单：3.4、3.16、4.1、4.2；负责模块：A，日期数据为 B

### 结构

| 区域 | 位置与尺寸 | 内容 |
|---|---|---|
| 标题 | 300, 104 | 文件夹名称，右侧为当前显示的年月，14 px，`text-tertiary` |
| 视图栏 | y 168，高 32 | 视图切换、筛选、排序和分组、新建，右侧至 1400 |
| 活动图 | 300, 220，1100 × 88，圆角 `radius-preview`，`surface-well` | 内边距为上 14、左右 18、下 10。柱形区高 38，每日一个柱形，宽 9.8，间距 5，圆角 2，底部对齐；其下为日期标尺，高 18，12 px，`text-tertiary` |
| 日期标题 | y 314，每列宽 145.1，间距 14 | 日期数字 24 / 28 / 600，`text-secondary`；间隔 8 为星期（`format.weekdayMon` 等），13 px，`text-tertiary`；内边距为上 14、左右 2、下 10，下沿 1 px `ring` |
| 项目 | y 382 起，行距 14 | 预览底高 112，`surface-well`，圆角 `radius-preview`；间隔 7 为名称，14 px、字重 500；其下为时间，12 px，`text-tertiary`；左右内边距 2 |

### 数据

- 标题摘要为最右侧日期所在的年月，格式见 [copy.md 第 4 节](../copy.md#4-日期数字与大小)。
- 活动图显示 72 天，数量为当日修改的项目数，包括子文件夹中的项目。柱高 = 4 + 4 × 数量，没有项目时为 4。范围内单日的数量超过 8 时，按比例缩放，最高 36，有项目的日期不低于 8。
- 标尺显示首日、每月 1 日与 15 日、末日。末日右对齐，`text-primary`，字重 500。相邻文字间距小于 8 时，省略 1 日或 15 日。
- 主体只包含有项目的日期，默认停留在最近的日期，最近的日期在最右侧。今天以“今天”（`group.today`）代替星期，日期与文字为 `text-primary`，文字字重 500，下沿为 2 px `text-primary`。
- 默认依据修改日期，图片依据拍摄日期，没有拍摄日期的图片依据修改日期。文件夹依据修改日期，作为普通项目显示，预览底中为文件夹图形。
- 同一日期内按时间从晚到早排列。名称在中间截断并保留扩展名。预览的显示方式与 [图库](#图库文件与文件夹-browse-gallery) 相同，但文字文档完整显示，音频不显示时间，视频只显示播放图标，不显示底色和时长。

### 状态

- 活动图中，当前显示的日期为 `text-primary`，其余为 `waveform-rest`。
- 选中的项目在预览底外侧显示 2 px `surface-content` 间隙与 2 px `accent` 环。选中一项时不显示操作栏，选中多项时见 [多选](#多选-browse-multiselect)。
- 筛选后没有匹配项时，主体区域显示 `state.quickFilterEmpty`。平移后，活动图范围内的日期在主体中均没有项目时，主体区域显示“此时间段内没有项目”（`state.timelineEmpty`）。

### 操作

- 点击或拖动活动图，跳转到对应日期。该日期在主体中没有项目时，定位到范围内最近的有项目的日期。拖至左右边缘时，活动图继续平移，显示更早或更晚的日期。滚动主体时，活动图随之平移，始终包含最右侧的日期。
- 活动图单独为一个 Tab 停留位置，位于视图栏与项目区域之间，朗读名称为 `aria.timelineOverview`；← → 移至主体中的前一个、后一个日期，Page Up、Page Down 移动一屏，Home、End 移至首日、末日。
- 滚轮、方向键的作用见 [components.md 第 25 节](../components.md#25-时间线) 与 [keyboard.md 第 3 节](../keyboard.md#3-文件区域的方向键)。
- [排序和分组](operations.md#排序和分组) 菜单的“排序依据”（`sort.by`）只提供以下日期：`column.modified`、`column.created`、`column.dateTaken`。

### 窗口尺寸与语言

- 1280 × 720：标题 y 96，视图栏 y 144，活动图 252, 188，宽 996，柱形宽 8.4；日期标题 y 282，每列宽 130.3；首个项目 y 350。
- 列数 = ⌊（内容宽度 + 14）÷ 134⌋，最多 7 列，各列平均分配宽度。
- 英文界面的摘要为 December 2026，时间为 12 小时制，星期为三个字母的缩写。

## 多选 `browse-multiselect`

选中两个及以上项目时的界面。各视图均适用，原型为列表视图，选中连续的三个文件。

- 原型：[中文](../prototypes/browse-multiselect.html)、[英文](../prototypes/en/browse-multiselect.html)、[1280 × 720](../prototypes/1280x720/browse-multiselect.html)
- 参考截图：[浅色](../screenshots/browse-multiselect.webp)、[深色](../screenshots/browse-multiselect-dark.webp)
- 功能清单：3.16、4.1 至 4.6、5.6、9.1、11.2、11.8；负责模块：A，预览面板为 G，操作栏中的操作为 I

### 结构

标题、说明、视图栏、文件夹卡片、表头与文件行同 [列表](#列表-browse-list)。

| 区域 | 位置与尺寸 | 内容 |
|---|---|---|
| 选中的行 | 290 至 1026，行高 40 | `accent-soft`，连续行合并为一个区块，首行保留上圆角，末行保留下圆角 |
| 叠放缩略图 | 预览底 1056, 104，360 × 290；叠放区域 300 × 220，居中 | 最多 3 张，前一张倾斜 −1°，后两张倾斜 −8° 与 7°，带 `shadow-paper` |
| 面板标题 | 1068, 416 | “已选择 {count} 个项目”（`list.itemsSelected`），`text-size-panel` |
| 属性 | y 460 起，行高 22，间距 12 | “总大小”（`preview.totalSize`）、“类型”（`preview.type`）、“标签”（`preview.tags`）、“修改日期”（`preview.modified`），图标与列表相同 |
| 面板操作 | 位于 y 602 的分隔线之下，自 y 613 起，每项高 36，左右向外延伸 9 | 图标 17，文字 14 px，x 1095；右侧为快捷键，12 px，`text-tertiary` |
| 面板底部 | y 836，高 32 | “全部打开”（`preview.multiOpenAll`，主要按钮）、“取消选择”（`common.clearSelection`，次要按钮），右侧为 Esc 键帽 |
| 操作栏 | 382, 842，552.4 × 46，以内容列中心 658 居中 | “已选择 {count} 项”（`list.itemsSelectedShort`）、“移动到”（`menu.actionBar.moveTo`，`folder-simple`）、“复制到”（`menu.actionBar.copyTo`，`copy`）、“标签”（`menu.actionBar.tags`，`tag`）、“重命名”（`common.rename`，`cursor-text`）、“AI 操作”（`ai.actions`，`sparkle`）、“更多操作”（`dots-three`） |

面板操作依次为：

| 操作 | 图标 | 快捷键 | 出现条件 |
|---|---|---|---|
| “AI 批量重命名”（`ai.renamePanel`） | `sparkle` | 无 | AI 功能已启用，且所选项目不含文件夹 |
| “对比所选图片”（`preview.multiCompare`） | `columns` | 无 | 选中 2 至 4 张图片，且不含其他项目 |
| “压缩为 ZIP 文件”（`preview.multiCompress`） | `file-zip` | 无 | 始终 |
| “复制路径”（`menu.context.copyPath`） | `copy` | Ctrl Shift C | 始终 |

### 数据

- 叠放的缩略图取选中项目中按显示顺序排列的前三项，第一项位于最前。
- 总大小为所选项目的大小之和。包含文件夹时在后台计算，完成前显示已累计的大小；更改选择后取消计算。
- 类型去除重复后按显示顺序列出，以 `format.listMiddle`、`format.listEnd` 连接，单行，末尾截断。两种语言的写法见 [copy.md 第 3 节](../copy.md#3-消息与参数)。
- 标签的显示规则见 [components.md 第 10 节](../components.md#10-预览面板)。项目数使用 `common.itemCount`，`text-tertiary`，与标签间隔 8。
- 修改日期只显示年、月、日，不显示时间。日期不同时，以 `list.modifiedRange` 显示最早与最晚日期。

### 状态

- 不连续的选中行各自保留完整圆角。选中行的日期和扩展名为 `text-secondary`。
- 操作栏的宽度与收起顺序见 [layout.md 第 6 节](../layout.md#6-浮层尺寸)。原型的内容列不足以显示快捷键，因此全部隐藏。
- 数量变化时，面板标题、操作栏摘要同时更新，并播报 `aria.live.selected`。只剩一项时，恢复为单选状态。

### 操作

- Ctrl A 全选；Esc 或“取消选择”清除全部选择，焦点保持在文件区域，键盘位置不变。
- F2 打开 [批量重命名](library.md#批量重命名-batch-rename)。Ctrl Shift M、Ctrl Shift D 分别为移动到、复制到。
- Ctrl J 打开 [AI 操作菜单](ai.md#ai-操作菜单)，位于操作栏的“AI 操作”按钮旁。
- “对比所选图片”打开 [图片对比](images.md#图片对比-image-compare)，只包含所选的图片。
- “全部打开”按 [interaction.md 第 1 节](../interaction.md#1-选择与打开) 的规则打开全部所选文件，所选文件夹各在一个新标签页中打开。

### 窗口尺寸与语言

- 1280 × 720：预览底高 226；面板操作只显示符合条件的前两项，其余通过更多操作和右键菜单提供；操作栏的宽度随内容，以内容列居中。
- 内容可继续滚动时，内容列底部显示高 96 的 `fade-content` 渐隐，不覆盖预览面板。
- 英文界面的属性名宽 138，操作栏宽 604.6。

## 双窗格 `browse-split`

在一个标签页中并列显示两个文件夹，并标明两侧的差异。按 Ctrl \ 或选择“在双窗格中打开”（`menu.context.openInSplitView`）后出现。原型中左侧为活动窗格，选中三项。

- 原型：[中文](../prototypes/browse-split.html)、[英文](../prototypes/en/browse-split.html)、[1280 × 720](../prototypes/1280x720/browse-split.html)
- 参考截图：[浅色](../screenshots/browse-split.webp)、[深色](../screenshots/browse-split-dark.webp)
- 功能清单：2.8、2.9、2.10、2.14；负责模块：A，比较与同步为 C，文件操作为 I

### 结构

| 区域 | 位置与尺寸 | 内容 |
|---|---|---|
| 标签页 | 标签栏 | 图标 `columns`，标题为“{left} \| {right}”（`split.tabTitle`） |
| 窗格 | x 244 与 842.5，各宽 597.5 | 中间为 1 px `line`，自路径栏上沿至窗口底部 |
| 路径栏 | 每个窗格各一，y 48，高 36，左右内边距 10 | 后退、前进、路径，右侧为“关闭此窗格”（`tooltip.closePane`，`x`，14 px） |
| 标题 | y 98，左侧 x 272，右侧 x 870.5 | 文件夹名称，`text-size-pane`；右侧间隔 12 为摘要，13 px，`text-tertiary` |
| 视图栏 | y 140，高 32，自标题左侧 10 px 处起 | 当前视图显示图标与文字（“列表”`view.list` 宽 73），其余视图（`view.gallery`、`view.columns`）各宽 34，只显示图标，工具提示为视图名称。右侧为筛选、排序和分组 |
| 表头 | y 180，高 34 | “名称”（`column.name`，原型的排序列，升序）、“状态”（`column.status`，宽 80）、“拍摄日期”（`column.dateTaken`，宽 86）、“大小”（`column.size`，宽 58，右对齐） |
| 文件行 | y 214 起，左侧 262 至 829.5，高 40 | 图片缩略图 24 × 24，圆角 `radius-key`；其余同 [列表行](../components.md#8-列表行) |
| 操作栏 | 533, 842，618.2 × 46，以两个窗格的中心居中 | “左侧已选择 {count} 项”（`split.selectedLeft`）、“复制到右侧”（`split.copyRight`，`arrow-right`，Ctrl Shift →）、“移动到右侧”（`split.moveRight`，`folder-simple`，Ctrl Alt →）、“同步差异”（`split.syncDifferences`，`swap`）、“更多操作”（`dots-three`） |

### 数据

- 摘要：图片文件夹使用 `common.imageCount`，其他文件夹使用 `common.itemCount`。一侧缺少另一侧的项目时，改用 `split.imagesMissing` 或 `split.itemsMissing`。
- 以图片为主的文件夹显示拍摄日期，其他文件夹改为修改日期（`column.modified`）。
- 比较按名称对应两侧的项目，不区分大小写，只比较当前一级。状态列的内容如下，内容一致的项目留空：

| 结果 | 文案 | 标签颜色 |
|---|---|---|
| 仅一侧存在 | “仅左侧”（`split.leftOnly`）、“仅右侧”（`split.rightOnly`） | `tag-blue` |
| 修改日期较晚 | “较新”（`split.newer`） | `tag-green` |
| 修改日期较早 | “较旧”（`split.older`） | `tag-amber` |
| 修改日期相同，大小不同 | “内容不同”（`split.different`） | `tag-gray` |

- 两侧没有同名项目时，不显示比较结果，摘要不显示缺少的数量，“同步差异”不可用。

### 状态

- 每个窗格分别标明当前排序列，样式同 [列表](#列表-browse-list)。
- 活动窗格的标题为 `text-primary`，另一窗格的标题为 `text-tertiary`。侧栏、窗口标题对应活动窗格。
- 选中多项时为 `accent-soft`，连续行合并圆角；选中一项时为 `surface-selected`。选中行中的状态标签底色为 `surface-content`。
- 两个窗格的选择互相独立，操作栏只对应活动窗格。右侧为活动窗格时，改用 `split.selectedRight`、`split.copyLeft`（`arrow-left`，Ctrl Shift ←）、`split.moveLeft`（Ctrl Alt ←）。
- 一侧脱机、无权限或为空时，仅该窗格显示相应状态，另一侧保持可用，不显示比较结果。

### 操作

- F6 在两个窗格之间切换，点击窗格的任意位置也使其成为活动窗格。Tab 只经过活动窗格的路径栏、视图栏与文件区域，之后移至操作栏。
- 复制、移动和同步后，焦点保持在原窗格。左侧为活动窗格时，Ctrl Shift ←、Ctrl Alt ← 不执行操作；右侧为活动窗格时，Ctrl Shift →、Ctrl Alt → 不执行操作。
- “同步差异”打开 [确认对话框](../components.md#14-对话框)：标题 `split.syncTitle`，说明 `split.syncSummary`，按钮为 `common.cancel` 与 `split.syncStart`。仅一侧存在和较新的项目复制到另一侧，不删除文件；“内容不同”的项目不处理。没有差异时以通知显示 `split.syncNothing`。完成后显示 `toast.synced`，含“撤销”（`common.undo`）；没有可撤销的内容时，例如现有文件全部被永久删除并替换，不含“撤销”。
- 同步时需要替换的现有文件不能移到回收站的（位于网络位置、没有回收站的可移动磁盘或已停用回收站的磁盘，或超过回收站的容量上限；容量上限未知时，按不能移到回收站处理），默认不替换，不计入说明中的数量。对话框的说明下方 16 处增加复选框“同时替换 {count} 个较旧的文件” `split.syncReplaceForGood`，默认未选中，其下为“被替换的文件不会移到回收站，将永久删除，无法撤销。” `split.syncReplaceForGoodDescription`，12 / 20 `danger`，与复选框的文字左对齐。选中后，数量包括这些文件，说明改为不含“不删除任何文件”的 `split.syncSummaryReplace`，“开始同步”改为危险按钮。没有其他差异且未选中时，“开始同步”不可用。
- 显示该复选框时，对话框打开后焦点位于“取消”。选中复选框后焦点不移动，此时在复选框上按 Enter 不执行操作。说明区域按 `split.syncSummary` 与 `split.syncSummaryReplace` 中较高的一种保留高度，选中前后对话框的尺寸和位置不变。
- 同意只对复选框所列的文件有效。同步期间新发现的此类文件不替换，按[部分失败](operations.md#传输-transfers)处理，原因为 `error.notReplaced`。
- 双窗格提供列表、图库和分栏三种视图，Ctrl 1、Ctrl 2、Ctrl 3 作用于活动窗格。时间线不可用，不显示该选项，Ctrl 4 不生效。原视图为时间线的文件夹以列表显示，不更改其已保存的视图。
- 关闭一个窗格后，另一窗格占用整个标签页，保留其路径、选择与滚动位置，焦点移至该窗格。再次按 Ctrl \ 关闭非活动窗格。
- 分隔线的朗读名称为 `aria.resizePane`，获得焦点后按 ←、→ 每次移动 16 px。右键单击分隔线显示 `split.swapPanes` 与 `split.close`。

### 窗口尺寸与语言

- 1280 × 720：两个窗格各宽 531.5，标题、视图栏、表头的位置与高度不变，行高 36；操作栏不显示快捷键。
- 其他宽度的规则见 [layout.md 第 7 节](../layout.md#7-双窗格)。内容宽度不足以使两侧各为 360 时，先收起侧栏。
- 英文界面的操作栏宽 706.6，日期列宽仍为 86。

## 主页 `home`

显示最近编辑的文件、收藏与常用的文件夹，以及各位置的存储空间。通过侧栏“主页”（`nav.home`）、Alt Home 或设置中的“启动时显示”（`settings.general.startup.title`）打开。

- 原型：[中文](../prototypes/home.html)、[英文](../prototypes/en/home.html)、[1280 × 720](../prototypes/1280x720/home.html)
- 参考截图：[浅色](../screenshots/home.webp)、[深色](../screenshots/home-dark.webp)
- 功能清单：1.18、1.19、12.12；负责模块：J，数据为 B

### 结构

| 区域 | 位置与尺寸 | 内容 |
|---|---|---|
| 标签页、路径栏 | 标签栏、路径栏 | 标签页图标为 `house`，标题与路径均为“主页”（`home.title`） |
| 标题 | 300, 104 | “主页”，`text-size-title`。不显示摘要、视图栏和预览面板 |
| “最近编辑”标题行 | y 170，高 24 | “最近编辑”（`home.recentlyEdited`），`text-size-heading`；右侧为“查看全部”（`common.viewAll`），13 px，`text-tertiary`，后接 12 px `caret-right` |
| 最近编辑的文件 | y 208，每行 4 个，各宽 260，间距 20 | 预览底高 168，`surface-well`，圆角 `radius-preview`；间隔 10 为名称，14 px、字重 500；其下为 `home.fileContext`，12 px，`text-tertiary`；左右内边距 3 |
| “常用文件夹”标题行 | y 456，高 24 | “常用文件夹”（`home.frequentFolders`）；右侧为“管理”（`common.manage`），13 px，`text-tertiary` |
| 常用文件夹 | y 494，每行 6 个，各宽 168.3，间距 18 | [文件夹图形](../foundations.md#8-文件夹与缩略图) 高 108.9，间隔 10 为名称与项目数，样式同 [列表](#列表-browse-list) 的文件夹卡片 |
| “位置”标题行 | y 662.9，高 22 | “位置”（`home.locations`） |
| 位置卡片 | y 698.9，每行 3 个，354.7 × 103，间距 18 | 圆角 `radius-menu`，1 px `ring` 描边，内边距为上 16、左右与下 18，行间距 12。首行为 20 px 图标、名称（14 px、字重 600）、右侧的已用百分比（13 px，`text-tertiary`）；第二行为 [容量条](../components.md#18-进度)；第三行为“可用 {free}，共 {total}”（`home.driveFree`），13 px，`text-tertiary` |

### 数据

- 最近编辑显示修改时间最近的 4 个文件，从新到旧排列，不含文件夹。`home.fileContext` 的文件夹为上级文件夹名称，今天、昨天使用 `format.todayAtInline`、`format.yesterdayAtInline`，更早的只显示日期。名称在中间截断并保留扩展名，说明在末尾截断。预览的显示方式与 [图库](#图库文件与文件夹-browse-gallery) 相同。
- 常用文件夹最多 6 个。先按侧栏“收藏”中的顺序显示收藏的文件夹，不足 6 个时，按使用频率从高到低补足，不重复显示。收藏的文件不在此处显示。每次打开主页时确定顺序，停留期间不重新排列。
- 位置与侧栏的位置分组相同，顺序一致，超过 3 个时换行。本地磁盘的图标为 `hard-drive`，网络位置为 `hard-drives`。百分比为已用空间所占的比例，取整数。
- 排除的文件夹及其中的文件不在本页出现。

### 状态

- 没有最近编辑的文件时，卡片区域显示 `state.recentEmpty.title` 与 `state.recentEmpty.description`；在设置中关闭“最近使用的文件”（`settings.privacy.recentFiles.title`）时，显示 `state.recentOff.title` 与 `state.recentOff.description`。两种情况均不显示“查看全部”。
- 没有收藏的文件夹、常用文件夹和已隐藏的文件夹时，不显示该分区。
- 位置未连接时，图标与名称为 `text-tertiary`，不显示百分比和容量条，第三行显示“未连接”（`nav.notConnected`）。剩余空间低于 10% 时，容量条为 `danger`。
- 卡片的选中环与图库相同，位置卡片的选中环位于描边外侧。悬停时，位置卡片的底色为 `surface-hover`。
- 各分区分别读取，先就绪的先显示，占位尺寸与内容相同。网络位置的容量在后台读取，不延迟其他内容。

### 操作

- 焦点初始位置为最近编辑的首个文件。内容区域为一个 Tab 停留位置，← → 在一行内移动，↑ ↓ 移至相邻一行中水平位置最接近的项目。“查看全部”与“管理”各为单独的一行，位于所在分区的卡片之前。
- 单击选中，双击或按 Enter 打开，文件与文件夹的打开方式见 [interaction.md 第 1 节](../interaction.md#1-选择与打开)，位置在当前标签页中打开。空格键打开文件的快速预览。每次只选中一项，不显示操作栏，直接输入文字不进入筛选状态。
- “查看全部”打开 [最近使用](library.md#最近使用-recent) 页面。
- “管理”显示菜单，标题为“管理常用文件夹”（`home.manageFrequent`），列出当前显示和已隐藏的文件夹，已勾选的在主页显示。在主页隐藏文件夹不影响收藏。
- 右键菜单除通用项目外，常用文件夹增加“不在主页显示”（`home.hideFromHome`），最近编辑的文件增加“从最近使用中移除”（`home.removeFromRecent`）。移除记录不删除文件。
- 后退到主页时，恢复滚动位置和选中的卡片。

### 窗口尺寸与语言

- 1280 × 720：标题 y 96；最近编辑 y 154，卡片 y 192，各宽 234，预览底高仍为 168；常用文件夹 y 440，卡片 y 478，各宽 151，图形高 97.7，与名称间距 7；位置 y 632.7，卡片 y 668.7，各宽 320。页面纵向滚动。
- 每行数量按内容宽度计算，超出时换行：常用文件夹为 ⌊（宽度 + 18）÷ 158⌋，最多 6 个；位置为 ⌊（宽度 + 18）÷ 298⌋，最多 3 个。最近编辑只显示一行，数量为 ⌊（宽度 + 20）÷ 220⌋，最多 4 个。
- 英文界面的结构相同，文件说明使用半角逗号。
