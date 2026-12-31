# 图片与预览

本文规定图片浏览、查看、对比、编辑，以及各类文件预览的页面。通用规则见[布局](../layout.md)、[组件](../components.md)、[操作](../interaction.md)、[键盘](../keyboard.md)、[动效](../motion.md)与[基础规范](../foundations.md)，本文只写各页特有的内容。除注明外，尺寸为 1440 × 900 下的逻辑像素，坐标以窗口左上角为原点。

- [图片，等高排列](#图片等高排列-images-justified)
- [图片，瀑布流与多选](#图片瀑布流与多选-images-masonry)
- [图片查看](#图片查看-image-viewer)
- [图片对比](#图片对比-image-compare)
- [图片裁剪](#图片裁剪-image-crop)
- [图片调整](#图片调整-image-adjust)
- [各类文件预览](#各类文件预览-preview-types)
- [文档的显示方式](#文档的显示方式-preview-documents)

## 图片，等高排列 `images-justified`

以图片为主的文件夹，图片按原比例显示，同一行高度相同。视图为“图库”（`view.gallery`）且排列方式为“等高”（`view.galleryRows`）时显示。

- 原型：[中文](../prototypes/images-justified.html)、[英文](../prototypes/en/images-justified.html)、[1280 × 720](../prototypes/1280x720/images-justified.html)
- 参考截图：[浅色](../screenshots/images-justified.webp)、[深色](../screenshots/images-justified-dark.webp)
- 功能清单：3.2、3.5、3.10、3.12、9.3、9.16；负责模块：G，图片数据由 E 提供

### 结构

侧栏、标签栏与路径栏见[布局第 1 节](../layout.md#1-主窗口结构)。本页不显示预览面板，内容区为 x 300 至 1400，宽 1100。

| 区域 | 位置与尺寸 | 内容 |
|---|---|---|
| 页面标题 | 300、104，高 44 | 文件夹名称，`text-size-title`。右侧间隔 14 为图片数量与总大小，14 / 20 / 400，`text-tertiary` |
| 视图栏 | y 162，高 32 | 左侧为[视图切换](../layout.md#4-页面)。右侧依次为缩略图大小、排列方式、“AI 操作”（`toolbar.aiActions`，1241.5、162，92.5 × 32）、筛选、排序和分组。不显示“新建” |
| 缩略图大小 | 924.5、168，142 × 20 | 14 px 与 20 px 的 `image` 图标之间为[滑块](../components.md#3-选择控件)，轨宽 90，间距 9，图标颜色为 `text-tertiary`，无障碍名称为 `aria.thumbnailSize`。共 5 档 |
| 排列方式 | 1078.5、164，高 28 | “等高”“瀑布流”“网格”（`view.galleryRows`、`view.galleryMasonry`、`view.galleryGrid`）三个文字按钮，间距 2，左右内边距 10，圆角 `radius-icon-button`，13 / 20 / 400，`text-secondary`。当前项使用 `surface-selected` 底 |
| 日期分组标题 | 第一组 y 218，高 20 | 日期为 15 / 20 / 600，间隔 8 为该组数量，13 / 20 / 400，`text-tertiary`。标题与图片间距 12，图片与下一组标题间距 26 |
| 图片 | 第一行 300、250，行高 196.3 | 圆角 `radius-image`，左右与上下间距均为 10。行高与缩放规则见[组件第 9 节](../components.md#9-图库项与文件夹) |
| 信息条 | 图片内距左、右、下各 8，高 36 | 左内边距 11，右内边距 6。文件名为 13 / 20 / 500，右侧依次为预览 `eye`、向右旋转 `arrow-clockwise`、选为精选 `heart`、更多操作 `dots-three`，按钮 28 × 28，间距 2，图标 16，均为白色 |

### 数据

- 数量与大小使用 `common.imageCountSize`，分组数量使用 `common.imageCountShort`。文件夹中含有其他文件时，标题右侧改用 `common.itemCountSize`。
- 按“拍摄日期”（`column.dateTaken`）分组，同一日期为一组。没有拍摄日期的图片使用修改日期。日期格式见[文案第 4 节](../copy.md)。
- 每组显示全部图片，逐行排列。每组末行不足一行时，使用所在档位的基准行高并左对齐，不拉伸。
- 无法读取尺寸的图片按 3:2 排列。文件名过长时在中间截断。

### 状态

- **选中一张：** 图片外侧为 2 px `surface-content` 间隙和 2 px `accent` 环，同时显示信息条，不显示底部操作栏。图片宽度小于 150 时不显示信息条，操作由右键菜单提供。
- **选中多张：** 外观与底部操作栏同[瀑布流](#图片瀑布流与多选-images-masonry)。
- **悬停：** 只显示信息条，不显示选中环。
- **已选为精选：** 信息条中的 `heart` 改为 fill 字重，提示由“选为精选”（`viewer.pick`）改为“取消精选”（`viewer.unpick`）。
- **缩略图未就绪：** 按已知比例显示 `surface-well` 占位，中央为 24 px 图片类型图标，就绪后淡入，不改变布局。
- **无法解码：** 保留占位，图标右侧显示 14 px 的 `warning-circle`，颜色为 `danger`，工具提示为 `error.previewFailed`。
- **网格排列：** 每行数量按[组件第 9 节](../components.md#9-图库项与文件夹)的公式计算，间距 18，图片裁切为 3:2，圆角 `radius-image`，不在图片下方显示名称。分组的样式同上。选中一张时，显示选中环与底部操作栏，不显示信息条。悬停时显示信息条。

### 操作

- 双击图片或按 Enter 打开[图片查看](#图片查看-image-viewer)，按空格键打开快速预览。
- 信息条的预览按钮提示为“预览”（`menu.context.preview`），旋转按钮为“旋转”（`image.rotate`），更多操作（`tooltip.moreActions`）打开该图片的右键菜单。单击信息条中的按钮不改变选择。
- 每次旋转为向右 90°，立即保存并保留原图，按 Ctrl Z 撤销。图片不能写回原文件时保持不变，以通知 `image.rotateUnavailable` 说明。
- 拖动缩略图大小滑块，或使用 Ctrl 加滚轮、Ctrl +、Ctrl −，逐档调整行高。Ctrl 0 恢复第 3 档。
- “AI 操作”与 Ctrl J 打开[AI 操作菜单](ai.md#ai-操作菜单)。
- 视图栏为一个 Tab 停留位置，← → 在各项之间移动，Enter 或空格键执行；缩略图大小滑块单独为一个停留位置。区域顺序见[操作第 6 节](../interaction.md#6-焦点)。
- 切换排列方式后保留选择，以键盘位置所在的图片为基准滚动。排列方式随文件夹保存。

### 窗口尺寸与语言

- 1280 × 720：内容区为 x 252 至 1248，宽 996。视图栏 y 142，第一组标题 y 188，第一行图片 y 220、高 177.2。视图栏右侧的显示与收起见[布局第 4 节](../layout.md#4-页面)。
- 较宽窗口按内容宽度重新计算每行图片，间距与分组标题不变。
- 英文界面的缩略图大小自 x 881.9 开始，排列方式自 x 1035.9 开始，宽 176.9，“AI 操作”自 x 1220.8 开始，宽 113.2。

## 图片，瀑布流与多选 `images-masonry`

图片按原比例显示，各列宽度相同。排列方式为“瀑布流”（`view.galleryMasonry`）时显示，原型同时展示选中 3 张图片的状态。

- 原型：[中文](../prototypes/images-masonry.html)、[英文](../prototypes/en/images-masonry.html)、[1280 × 720](../prototypes/1280x720/images-masonry.html)
- 参考截图：[浅色](../screenshots/images-masonry.webp)、[深色](../screenshots/images-masonry-dark.webp)
- 功能清单：3.2、3.5、4.1、4.2、4.3、4.5、9.3、9.5、9.16；负责模块：G，图片数据由 E 提供

### 结构

标题与视图栏同[等高排列](#图片等高排列-images-justified)，排列方式的当前项为“瀑布流”。

| 区域 | 位置与尺寸 | 内容 |
|---|---|---|
| 图片 | 自 300、214 开始 | 5 列，列宽 208.8，列间距与上下间距均为 14，圆角 `radius-image`。列数与各档最小宽度见[组件第 9 节](../components.md#9-图库项与文件夹) |
| 选中标记 | 距图片上、右各 10，20 × 20 | `check-circle`（fill），颜色为 `accent`，白色圆形底 |
| 底部渐隐 | 内容区底部，高 96 | `fade-content`，出现条件见[布局第 5 节](../layout.md#5-滚动区域) |
| 底部操作栏 | 462.9、842，774.3 × 46 | 样式见[组件第 12 节](../components.md#12-底部操作栏) |

操作栏内容依次为：选择摘要、分隔线、“预览”（`menu.context.preview`，`eye`，快捷键 Space）、“对比”（`image.compare`，`columns`）、“旋转”（`image.rotate`，`arrow-clockwise`）、“标签”（`menu.actionBar.tags`，`tag`）、“移动到”（`menu.actionBar.moveTo`，`folder-simple`，快捷键 Ctrl Shift M）、“AI 操作”（`toolbar.aiActions`，`sparkle`，快捷键 Ctrl J）、更多操作（`tooltip.moreActions`，`dots-three`）。

### 数据

- 选择摘要为 `list.imagesSelected`，13 / 20 / 500。所选项目含有其他类型的文件时使用 `list.itemsSelected`。
- 图片按当前排序依次放入高度最小的一列，高度相同时放入靠左的一列。图片高度按列宽与原比例计算，取整数。
- 原型未分组。设置分组后，分组标题与等高排列相同，每组单独排列各列。

### 状态

- **多选：** 每张所选图片显示选中环与选中标记，不显示信息条。悬停的图片显示信息条。
- **单选：** 显示选中环与信息条，不显示选中标记和底部操作栏。
- **“对比”：** 选中 2 至 4 张图片且不含其他项目时显示，否则不显示。
- **AI 功能关闭：** 操作栏与视图栏均不显示“AI 操作”。
- 读取、无法解码与精选状态同[等高排列](#图片等高排列-images-justified)。

### 操作

- 选择与框选见[操作第 1 节](../interaction.md#1-选择与打开)。Shift 单击按排序选择范围，不按画面位置选择。
- ← → 按排序移至上一张、下一张，↑ ↓ 在同一列中移动。移动后滚动至完整显示该图片，并避开操作栏。
- “对比”打开[图片对比](#图片对比-image-compare)。“旋转”将全部所选图片向右旋转 90°，作为一次操作撤销，其中不能写回原文件的图片保持不变，以通知 `toast.imagesNotRotated` 说明数量。“标签”打开标签菜单。“移动到”打开目标选择。“AI 操作”与 Ctrl J 打开[AI 操作菜单](ai.md#ai-操作菜单)。
- 按 Esc 取消选择，操作栏随之关闭，焦点保留在文件区域。

### 窗口尺寸与语言

- 1280 × 720：内容区为 x 252 至 1248，5 列，列宽 188。视图栏 y 144，图片自 y 188 开始。操作栏 y 662，以内容区的中心线居中。
- 较窄窗口按[布局第 4 节](../layout.md#4-页面)依次收起视图栏右侧的项目，操作栏按[组件第 12 节](../components.md#12-底部操作栏)收起项目。
- 英文界面的操作栏宽 896.6，自 x 401.7 开始。视图栏同[等高排列](#图片等高排列-images-justified)。

## 图片查看 `image-viewer`

查看单张图片及其拍摄信息，并进入对比、裁剪与调整。打开图片时显示。“设置 > 预览”中“打开图片时”（`settings.preview.openImages.title`）为“使用默认应用”（`settings.preview.openImages.defaultApp`）时，不使用本页。

- 原型：[中文](../prototypes/image-viewer.html)、[英文](../prototypes/en/image-viewer.html)、[1280 × 720](../prototypes/1280x720/image-viewer.html)
- 参考截图：[浅色](../screenshots/image-viewer.webp)、[深色](../screenshots/image-viewer-dark.webp)
- 功能清单：9.3、9.4、9.16、11.2、11.10；负责模块：G，图片数据与旋转由 E 提供，相似图片由 K 提供

### 结构

本页以浮层覆盖整个窗口，底色为 `surface-app`，不显示侧栏与标签页，不计入标签页的后退记录。

| 区域 | 位置与尺寸 | 内容 |
|---|---|---|
| 标题栏 | 0、0，1440 × 52 | 用于拖动窗口。左侧为返回 `arrow-left`（12、12，28 × 28）、文件名（x 50，15 / 20 / 600）与文件夹名称（间隔 10，13 / 20 / 400，`text-tertiary`） |
| 显示方式 | 596、9，162 × 34 | [分段控件](../components.md#3-选择控件)：“单张”“对比”“网格”（`viewer.single`、`viewer.compare`、`viewer.grid`），位于左右两部分之间的中心 |
| 标题栏右侧 | 1112 至 1304，y 12 | 缩小 `minus`、缩放比例（宽 42，居中，13 / 20 / 400，`text-secondary`）、放大 `plus`、适合窗口 `corners-out`、信息 `info`、放映 `monitor-play`，间距 2。提示依次使用 `viewer.zoomOut`、`viewer.zoomIn`、`viewer.fitWindow`、`viewer.hideInfo`（隐藏时为 `viewer.showInfo`）、`viewer.slideshow` |
| 窗口按钮 | 1320、10，120 × 32 | 见[基础规范第 4 节](../foundations.md#4-间距与尺寸) |
| 图片区域 | 12、52，1104 × 760 | 圆角 `radius-panel`。图片完整显示并居中，与图片区域比例不同时，空余部分露出 `surface-app`。放大后超出图片区域的部分不显示 |
| 工具栏 | 286.4、750，555.3 × 46 | 在图片区域内水平居中，距其底部 16，左右内边距 7，样式同[操作栏](../components.md#12-底部操作栏)。按钮 34 × 34，圆角 `radius-control`，图标 18，`text-primary`。上一张、下一张为 28 × 28 |
| 缩略图栏 | 12、812，1104 × 88 | 缩略图高 54，自 y 829 开始，左内边距 4，间距 8，圆角 7。宽度按原比例计算，不小于 39，不大于 96。当前图片外侧为 2 px `surface-app` 间隙和 2 px `accent` 环 |
| 信息面板 | 1128、52，300 × 836 | `surface-raised`，`shadow-panel`，圆角 `radius-panel`，距窗口右侧与底部各 12，左右内边距 20 |

工具栏内容依次为：上一张 `caret-left`、位置、下一张 `caret-right`；分隔线；向左旋转 `arrow-counter-clockwise`、向右旋转 `arrow-clockwise`、裁剪 `crop`、调整 `sliders-horizontal`、转换格式 `export`；分隔线；选为精选 `heart`、添加标签 `tag`、删除 `trash`；分隔线；“AI 操作”。提示依次使用 `viewer.previous`、`viewer.next`、`viewer.rotateLeft`、`viewer.rotateRight`、`editor.crop`、`editor.adjust`、`viewer.convert`、`viewer.pick`、`tooltip.addTag`、`common.delete`、`toolbar.aiActions`。

信息面板自上而下：

| 部分 | 位置与尺寸 | 内容 |
|---|---|---|
| 标题 | 高 48 | “图片信息”（`image.info`），14 / 20 / 600；右侧为 `x`，提示为 `viewer.hideInfo` |
| 亮度直方图 | y 104，260 × 78 | `surface-well` 底，圆角 10，内边距为上 12、左右 14、下 10。50 个柱形，高 56，`text-tertiary`，不透明度 0.55，无障碍名称为 `aria.histogramLuminance` |
| 标签 | y 198，高 24 | [标签](../components.md#17-标签)间距 6，灰色标签使用 `tag-gray` 与 `tag-gray-soft`。末尾为 24 × 24 的 `plus`，1 px `ring` 描边 |
| 拍摄信息 | 自 y 240 开始，每项高 38，间距 12 | 16 px 图标，`text-tertiary`，间隔 10 为名称（12 / 18 / 400，`text-tertiary`）与值（13 / 20 / 400，`text-primary`） |
| 相似图片 | 分隔线 y 596，标题 y 611 | “相似图片”（`image.similar`），13 / 20 / 600；其下 y 641 为 3 张缩略图，每张 82.7 × 56，间距 6，圆角 7 |

### 数据

- 位置为 `viewer.position`。图片顺序与打开前的排序和筛选一致。选中多张图片后打开时，只包含所选图片。
- 缩放比例为当前显示大小与原始大小之比，取整数百分比，随缩放、窗口大小和信息面板的显示状态更新。100% 表示图片的 1 个像素对应屏幕的 1 个物理像素。
- 拍摄信息依次为 `image.dateTaken`、`image.camera`、`image.lens`、`image.exposure`、`image.dimensions`、`image.size`、`image.colorSpace`。曝光使用 `image.exposureValueIso`，缺少感光度时使用 `image.exposureValue`。日期使用完整日期。单行显示，过长时末尾截断。
- 某项没有数据时不显示该项。不含任何拍摄信息时，在直方图与标签之后显示 `image.noMetadata`（13 / 20 / 400，`text-tertiary`），其下只显示尺寸、大小与色彩空间。
- 相似图片取自当前文件夹，最多 3 张，按相似程度排列。没有结果时显示 `state.similarEmpty`。查找依赖图片画面，受[读取权限](ai.md#读取权限)约束，表现见“状态”。
- 标签过多时换行，不折叠。

### 状态

- **打开时：** 图片以“适合窗口”显示，不裁切，不放大至超过 100%。信息面板的显示状态沿用上一次的设置，首次为显示。
- **读取中：** 先显示缩略图，就绪后直接替换。超过 300 ms 时，在图片区域中央显示 24 px 进度环。
- **无法显示：** 图片区域使用 `surface-well` 底，居中显示 96 px 文件图标、`error.previewFailed` 与“重试”（`error.previewFailedAction`）。工具栏中的旋转、裁剪、调整与转换格式不可用。
- **仅在线：** 图片区域显示缩略图、`preview.onlineOnlyHint` 与“下载”（`preview.download`）。
- **首张、末张：** 相应的切换按钮不可用，不循环切换。
- **已选为精选：** 图标改为 fill 字重，提示改为 `viewer.unpick`。
- **透明图片与动图：** 透明部分显示 8 px 棋盘格，颜色为 `surface-well` 与 `surface-raised`。动图自动循环播放。
- **AI 功能关闭：** 不显示“AI 操作”及其前的分隔线，不显示相似图片及其上的分隔线。
- **读取权限：** 查找相似图片需要“文件名和属性”和“图片画面”。两者均为“允许”时自动查找。任一类别为“每次询问”时不自动查找，缩略图的位置显示文字按钮 `ai.findSimilar`，单击后先显示权限对话框，允许后在原位置显示结果。自动查找时返回 `modelChanged` 的，同样改为显示该按钮。任一类别为“不允许”时该按钮不可用，工具提示为 `ai.deniedNames` 或 `ai.deniedImages`，两者均为“不允许”时为前者，并附操作 `ai.openSettings`。
- **当前图片被外部删除或移动：** 显示下一张，没有下一张时显示上一张，全部移除后返回文件夹。

### 操作

- 图片未超出图片区域时，← → 切换图片。图片大于图片区域时，← → ↑ ↓ 平移图片，每次为图片区域相应边长的 10%。Page Up、Page Down 始终切换图片。切换后恢复为“适合窗口”。
- 滚轮以光标为中心缩放，Ctrl +、Ctrl − 以图片区域中心缩放，每次为 1.25 倍。最小为适合窗口的比例，最大为 800%。
- Ctrl 0 适合窗口，Ctrl 1 或双击显示实际大小，再次双击恢复适合窗口。图片大于图片区域时，按住左键拖动以平移，边缘不离开图片区域。
- Ctrl R 向右旋转，Ctrl Shift R 向左旋转。旋转立即保存并保留原图，按 Ctrl Z 撤销。图片不能写回原文件时，旋转不可用，工具提示为 `image.rotateUnavailable`。
- Delete 移到回收站并显示下一张，通知为 `toast.recycledOne`，含撤销。
- Alt P 显示或隐藏信息面板。隐藏后，图片区域与缩略图栏延伸至距窗口右侧 12。
- “网格”将图片区域与缩略图栏替换为当前图片序列的网格，规则同等高排列一节中的网格排列。双击或按 Enter 返回“单张”。
- “对比”打开[图片对比](#图片对比-image-compare)。已在“网格”中选中 2 至 4 张时对比所选图片，否则对比当前图片与下一张；当前为末张时，与上一张对比。序列中只有一张图片时，“对比”不可用，工具提示为 `viewer.compareNeedsTwo`。
- “AI 操作”与 Ctrl J 打开[AI 操作菜单](ai.md#ai-操作菜单)，处理对象为当前图片。
- 转换格式打开对话框，标题为 `viewer.convertTitle`，内容为 `viewer.convertFormat`、`viewer.convertQuality`、`viewer.convertKeepMetadata`，按钮为 `common.cancel` 与 `viewer.convertStart`。结果保存为同一文件夹中的新文件，通知为 `toast.imagesConverted`。
- 放映（`viewer.slideshow`）时全屏显示图片，隐藏全部控件，每 5 秒切换一张，到达末张后停止。← → 切换并重新计时，Esc 结束放映（`viewer.exitSlideshow`）。
- F11 全屏时只显示图片。移动鼠标时显示标题栏与工具栏，停止 1.2 秒后淡出。
- 打开时焦点位于图片区域。Tab 顺序为图片区域、工具栏、缩略图栏、信息面板、返回按钮、显示方式、标题栏右侧，各为一个停留位置，规则见[操作第 6 节](../interaction.md#6-焦点)。焦点位于工具栏、信息面板或标题栏右侧时，方向键在其中的控件之间移动，不切换图片。焦点位于缩略图栏时，← → 始终切换图片，当前缩略图始终完整可见。
- Esc 或返回按钮（`tooltip.backToFolder`）返回文件夹，选中最后查看的图片，滚动至可见位置，焦点位于该图片。展开与收回的动画见[动效第 3 节](../motion.md#3-各场景)。

### 窗口尺寸与语言

- 宽度小于 1360 时，信息面板宽 280。1280 × 720 下，图片区域为 964 × 580，工具栏 y 570，缩略图栏 y 632，信息面板高 656。
- 高度低于 800 时，拍摄信息的项目间距为 8，超出高度的内容在信息面板内滚动，标题固定。
- 宽度小于 1100 时，信息面板默认隐藏，打开后以浮层显示，宽 280，使用 `shadow-overlay`，不改变图片区域。工具栏宽度不足时，自“转换格式”起向左依次收入更多操作。
- 英文界面的显示方式宽 205.5，工具栏宽 574.5。标题过长时，文件名在中间截断并保留扩展名。

## 图片对比 `image-compare`

并排查看 2 至 4 张图片，用于挑选相近的照片。由图库操作栏的“对比”、预览面板的“对比所选图片”（`preview.multiCompare`）或图片查看的“对比”打开。前两个入口仅在选中 2 至 4 张图片且不含其他项目时显示。

- 原型：[中文](../prototypes/image-compare.html)、[英文](../prototypes/en/image-compare.html)、[1280 × 720](../prototypes/1280x720/image-compare.html)
- 参考截图：[浅色](../screenshots/image-compare.webp)、[深色](../screenshots/image-compare-dark.webp)
- 功能清单：9.3、9.5；负责模块：G，图片数据由 E 提供

### 结构

底色、返回按钮、显示方式与窗口按钮同[图片查看](#图片查看-image-viewer)，“对比”为当前项。不显示工具栏、缩略图栏与信息面板。

| 区域 | 位置与尺寸 | 内容 |
|---|---|---|
| 标题 | x 50，y 16 | `viewer.compareTitle`，15 / 20 / 600；间隔 10 为文件夹名称 |
| 同步缩放 | 1094、15，96 × 22 | “同步缩放”（`viewer.syncZoom`），13 / 20 / 400，`text-secondary`，间隔 8 为[开关](../components.md#3-选择控件) |
| 缩放 | 1202、12，102 × 28 | 缩小、缩放比例、放大，同图片查看 |
| 图片 | 12、52 与 726、52，各 702 × 758 | 等宽，间距 12，圆角 `radius-panel`，超出部分裁切 |
| 对应位置框 | 150 × 110，圆角 8 | 1.5 px 白色描边，外侧 1 px 黑色描边，不透明度 0.35 |
| 名称行 | y 810，高 56，左右内边距 6 | 文件名 15 / 20 / 600；间隔 14 为评分，5 个 16 px `star`，间距 3；右侧为“保留此张”（`viewer.keepThis`），次要按钮，`check` 图标 15 |
| 信息行 | y 866，高 20，距窗口底部 14 | 时间、曝光、感光度、大小（`image.time`、`image.exposure`、`image.sensitivity`、`image.size`），项目间距 20，名称与值间距 6，13 / 20。名称为 `text-tertiary` |

### 数据

- 评分取自文件的评分属性，仅显示，不在本页更改。已评分的星为 fill 字重、`text-primary`，其余为 regular 字重、`text-tertiary`，无障碍名称为 `aria.rating`。没有评分时不显示。
- 信息行中，各图片取值不同的项目为 600 字重、`text-primary`，取值相同的项目为 400 字重、`text-secondary`。
- 曝光使用 `image.exposureValue`。没有数据的项目不显示。宽度不足时依次隐藏大小、感光度。
- 缩放比例为焦点所在图片的实际比例，计算方式同图片查看。

### 状态

- **打开时：** 图片铺满各自的区域，居中裁切。“同步缩放”为开。焦点位于第一张图片，键盘操作时显示向内 2 px 焦点环。
- **对应位置框：** 光标位于某张图片内时，全部图片在相同的相对位置显示该框，框的中心随光标移动。光标离开图片，或“同步缩放”关闭时，不显示。
- **3 张、4 张：** 3 张时等分为 3 列。4 张时为 2 行 2 列，每张图片下方均有名称行与信息行。
- **读取与无法显示：** 每张图片单独处理，规则同图片查看，不影响其他图片。

### 操作

- “同步缩放”为开时，缩放与平移同时作用于全部图片，以各自铺满区域的比例为基准，保持相同的倍数与相对位置。为关时只作用于焦点所在的图片。
- 缩放、平移、Ctrl 0 与 Ctrl 1 同图片查看。Ctrl 0 完整显示图片。
- Page Up、Page Down 将焦点所在的图片换为序列中的上一张、下一张，跳过已显示的图片。图片未超出显示区域时，← → 的作用相同；超出时，← → ↑ ↓ 平移图片。
- “保留此张”将该图片选为精选，取消其他图片的精选，随后返回“单张”并显示该图片。不删除、不移动任何文件，按 Ctrl Z 撤销。
- Delete 将焦点所在的图片移到回收站。剩余一张时返回“单张”。
- Tab 顺序为第一张图片、其“保留此张”，其余图片依次相同，然后为返回按钮、显示方式、标题栏右侧。标题栏右侧为一个停留位置，← → 在“同步缩放”与缩放按钮之间移动。
- Esc 返回打开本页前的位置。由图库打开时，保留原有的选择。

### 窗口尺寸与语言

- 1280 × 720：图片为 622 × 578，名称行 y 630，信息行 y 686。
- 窗口宽度小于 1100 时，3 张图片改为 2 行，每行最多 2 张。
- 英文界面的“同步缩放”区域宽 112.4，“保留此张”宽 137。

## 图片裁剪 `image-crop`

裁剪、拉直、旋转、翻转与透视校正。由图片查看的工具栏打开。

- 原型：[中文](../prototypes/image-crop.html)、[英文](../prototypes/en/image-crop.html)、[1280 × 720](../prototypes/1280x720/image-crop.html)
- 参考截图：[浅色](../screenshots/image-crop.webp)、[深色](../screenshots/image-crop-dark.webp)
- 功能清单：9.6、9.8；负责模块：G，图片处理与保存由 E 提供

### 结构

底色、标题栏高度与窗口按钮同[图片查看](#图片查看-image-viewer)。文件名右侧为“编辑”（`editor.editing`）。

| 区域 | 位置与尺寸 | 内容 |
|---|---|---|
| 页面切换 | 601、9，152 × 34 | 分段控件：“裁剪”（`editor.crop`，`crop`）、“调整”（`editor.adjust`，`sliders-horizontal`），图标 15 |
| 标题栏右侧 | 1082 至 1304 | 撤销 `arrow-u-up-left`（`tooltip.undo`）、重做 `arrow-u-up-right`（`tooltip.redo`），28 × 28；分隔线；“取消”（`common.cancel`），52 × 32；间隔 8 为“保存”（`common.save`）拆分按钮，83 × 32，右侧 28 为 `caret-down` |
| 画布 | 12、52，1104 × 756 | `surface-well`，圆角 `radius-panel`。图片在四周至少留出 32 后居中，按拉直角度旋转 |
| 裁剪框 | 84.1、191.2，959.8 × 539.9 | 框外为图片，不透明度 `crop-outside-opacity`，饱和度 0.7。框的描边为 1 px 白色，外侧 1 px 黑色，不透明度 0.18。无障碍名称为 `aria.cropArea` |
| 手柄 | 向框外偏移 3 | 白色，粗 4，圆角 1.5。四角为 24 × 24 的直角形，四边中点长 28 |
| 参考线 | 框内 | 1 px 白色，不透明度 0.5 |
| 底部工具栏 | 12、808，1104 × 92，左右内边距 6 | 左侧为向左旋转 `arrow-counter-clockwise`（`editor.rotateLeft90`）、向右旋转 `arrow-clockwise`（`editor.rotateRight90`）、分隔线、水平翻转 `flip-horizontal`（`editor.flipHorizontal`）、垂直翻转 `flip-vertical`（`editor.flipVertical`），按钮 34 × 34，图标 18；中间为拉直角度；右侧为“自动校正水平”（`editor.autoStraighten`），次要按钮 |
| 拉直角度 | 343.5、833，宽 441 | 角度为 13 / 20 / 600，间隔 6 为刻度尺，高 16。刻度间距 7，表示 1°，每 5° 为一条长刻度（14），其余为短刻度（6），`text-secondary`，向两端变淡。中央指针为 2 × 16，`accent`，位置固定，刻度随角度移动。无障碍名称为 `editor.straighten` |
| 选项面板 | 1128、52，300 × 836 | 样式同图片查看的信息面板 |

选项面板自上而下，分区标题为 13 / 20 / 600，分区间距 18，标题与内容间距 8：

| 部分 | 位置与尺寸 | 内容 |
|---|---|---|
| 标题 | 高 48 | “裁剪”（`editor.crop`），14 / 20 / 600；右侧为“重置”（`common.reset`），高 28，13 / 20 / 400，`text-secondary` |
| 比例 | y 104 | “比例”（`editor.aspectRatio`），右侧为横向、纵向（`editor.landscape`、`editor.portrait`）分段控件，72 × 30，段高 24 |
| 比例选项 | y 142，每项 81.3 × 66，间距 8，每行 3 项 | `editor.ratioOriginal`、`editor.ratioFree`、1:1、4:3、16:9、`editor.ratioCustom`。圆角 10，1 px `ring` 描边，图形线宽 1.5，“自由”为虚线，文字 12 / 20 / 400，`text-secondary`。选中时为 1.5 px `accent` 描边、`accent-soft` 底、`match-text` 文字，500 字重 |
| 输出尺寸 | y 300 | “输出尺寸”（`editor.outputSize`），右侧为 `editor.unitPixels`，12 / 20，`text-tertiary`。两个输入框（`editor.width`、`editor.height`）各 116.5 × 36，之间为 15 px 的 `link-simple`。其下间隔 8 为 `editor.printSize`，12 / 20，`text-tertiary` |
| 推荐构图 | y 410 | “推荐构图”（`editor.suggestedCrops`），右侧为 15 px 的 `sparkle`，提示为 `tooltip.suggestedByAi`。3 张缩略图各 81.3 × 46，圆角 8，间距 8 |
| 透视校正 | y 502 | “透视校正”（`editor.perspective`），“垂直”“水平”（`editor.vertical`、`editor.horizontal`）两行[双向滑块](../components.md#3-选择控件)。行高 34，名称宽 66，滑块宽 132，数值宽 38 并右对齐 |
| 参考线 | y 612 | “参考线”（`editor.guides`），右侧为分段控件：`editor.guidesThirds`、`editor.guidesGolden`、`editor.guidesNone`，高 34 |
| 页脚 | y 839，上沿 1 px `line` | 15 px 的 `clock-counter-clockwise`，间隔 8 为 `editor.originalKept`，12 / 18，`text-tertiary` |

### 数据

- 角度范围为 −45° 至 +45°，保留 1 位小数，减号与正号按[文案第 4 节](../copy.md)显示。透视校正范围为 −100 至 +100，步长 1，为 0 时数值使用 `text-tertiary`。
- 输出尺寸默认为裁剪框对应的图片像素。印刷尺寸取图片记录的分辨率，没有记录时按 300 dpi 计算，四舍五入至整数毫米。
- 推荐构图最多 3 项，无障碍名称为 `editor.suggestedCrop`。没有结果、AI 功能关闭，或[读取权限](ai.md#读取权限)中的“图片画面”不为“允许”时，不显示该分区。

### 状态

- **打开时：** 图片没有保存过编辑时，裁剪框为整幅图片，角度为 0；保存过编辑时，沿用上次保存的取值，见[再次编辑](#再次编辑)。比例为“自由”，参考线沿用上一次的设置，首次为“三分线”。
- **没有更改：** “保存”不可用。没有可撤销或重做的更改时，撤销、重做不可用。“重置”没有可恢复的内容时不可用。规则见[再次编辑](#再次编辑)。
- **推荐构图选中：** 外侧为 2 px `surface-raised` 间隙和 2 px `accent` 环。手动更改裁剪框后取消选中。
- **比例为“自由”或 1:1：** 横向、纵向不可用。
- **锁定比例：** `link-simple` 使用 `text-secondary` 表示锁定，使用 `text-tertiary` 表示未锁定，提示分别为 `tooltip.unlinkDimensions` 与 `tooltip.linkDimensions`。选择固定比例时始终锁定。
- **正在保存：** “保存”显示处理中状态，画布与选项不可更改。
- **保存失败：** 保留全部更改，显示 `error.imageSaveFailed` 与 `error.imageSaveFailedAction`。图片在编辑期间已被更改时，见[再次编辑](#再次编辑)。

### 操作

- 拖动框内移动图片，拖动手柄更改大小，手柄的响应区域不小于 24 × 24。固定比例时保持比例。裁剪框不超出旋转后的图片。松开后，图片移动至居中位置并重新缩放。
- 拖动刻度尺更改角度，双击恢复为 0。拖动期间，参考线改为 9 × 9 网格。
- 裁剪框与 8 个手柄可获得焦点。← → ↑ ↓ 每次移动 1 px，Shift 加方向键每次 10 px。焦点位于刻度尺时，← → 每次 0.1°，Shift 加方向键每次 1°。
- 选择“自定义”后，焦点移至“宽”输入框，以输入的宽高比作为裁剪比例。更改输出尺寸时，按输入值缩放输出，裁剪框不变。输入为空或 0 时，离开输入框后恢复原值。
- “裁剪”与“调整”共用同一组未保存的更改与撤销记录，切换时不提示保存。
- “保存”与 Ctrl S 执行 `editor.saveReplace`。下拉菜单（`editor.moreSaveOptions`）依次为 `editor.saveReplace`、`editor.saveCopy`、`editor.revertToOriginal`。“还原为原图”的规则见[再次编辑](#再次编辑)。图片不能写回原文件时（`Preview::Image` 的 `replaceable` 为 `false`，如 RAW、动图、多页或多图层文件与 SVG），“保存”改为“另存为副本”（`editor.saveCopy`），Ctrl S 执行相同操作，不显示下拉按钮，离开本页的确认对话框中的“保存”同样改为“另存为副本”。副本使用原格式，不能以原格式写入时为 JPG。
- “重置”恢复裁剪框、旋转、翻转、角度、透视校正与输出尺寸，计为一次撤销记录，不影响“调整”中的取值。
- 保存后返回图片查看，显示结果与通知 `toast.imageSaved`，含撤销。撤销的规则见[操作第 4 节](../interaction.md#4-移动与复制的规则)。
- “取消”与 Esc 返回图片查看，返回按钮（`editor.backTo`）返回文件夹。有未保存的更改时显示确认对话框：`dialog.discardImageEdits.title`、`dialog.discardImageEdits.description`，按钮为 `common.cancel`、`dialog.discardImageEdits.confirm`、`dialog.discardImageEdits.save`，默认焦点位于 `common.cancel`。
- 打开时焦点位于裁剪框。Tab 顺序为裁剪框与手柄、底部工具栏、选项面板、返回按钮、页面切换、标题栏右侧。裁剪框、各手柄、刻度尺、分段控件、输入框和滑块自身使用方向键，各为一个停留位置；比例选项、推荐构图和标题栏右侧各为一个停留位置，其中使用方向键移动，规则见[操作第 6 节](../interaction.md#6-焦点)。

### 窗口尺寸与语言

- 宽度小于 1360 时，选项面板宽 280，任何宽度下均不隐藏。
- 高度低于 800 时，底部工具栏高 80，画布四周留出 24，比例选项高 56，分区间距 11，标题与内容间距 5，滑块行高 30。1280 × 720 下，画布为 964 × 588，裁剪框为 749 × 421.3。选项超出高度时在面板内滚动，标题与页脚固定，页脚上方显示渐隐。
- 底部工具栏宽度不足时缩短刻度尺，不小于 160，刻度间距不变。
- 英文界面的页面切换宽 169.9，“取消”宽 70.5，“自动校正水平”宽 126.7，参考线分段控件宽 208.3。

### 再次编辑

以下规则同时适用于[图片调整](#图片调整-image-adjust)。编辑始终从保留的原图开始，多次保存不降低画质。打开时，按 `media.preview` 返回的 `edited` 确定初始状态：

| 条件 | 初始状态 | “还原为原图” |
|---|---|---|
| 没有保留的原图（`edited` 为 `null`） | 当前图片，没有任何编辑 | 不可用 |
| 图片为上次保存的结果（`edited.edit` 有值） | 原图加上上次保存的裁剪框、旋转、翻转、角度、透视校正、输出尺寸与全部滑块取值 | 可用 |
| 保存后已被更改（`edited.edit` 为 `null`） | 当前图片，没有任何编辑 | 改为“将原图另存为副本”（`editor.saveOriginalCopy`），不更改当前图片 |

- **没有更改：** 各项取值与打开时相同即为没有更改，包括手动恢复为相同的取值。
- **“重置”：** 第二种条件下恢复为保留的原图，其他条件下恢复为打开时的图片。
- **保存为原图：** 第二种条件下，全部取值恢复为与原图相同后，“保存”执行 `media.restoreOriginal`，文件与原图完全一致，不重新压缩，通知为 `toast.imageReverted`。
- **“还原为原图”：** 立即执行。完成后放弃未保存的更改，返回图片查看，显示通知 `toast.imageReverted`，含撤销。
- **“将原图另存为副本”：** 保存在同一文件夹中，自动命名为“名称 (2)”。有多份原图时全部保存。完成后显示通知 `toast.originalSaved`，多份时为 `toast.originalsSaved`，含撤销，停留在当前页面，未保存的更改保留。
- **核对：** 还原为原图之前，包括由“保存”执行时，以 `media.preview` 核对 `version`。图片已被更改，或命令返回 `changed` 时不还原，按下述规则处理；没有未保存的更改时，重新开始后显示错误通知 `error.imageRevertChanged`。“将原图另存为副本”不更改图片，无须核对。
- **执行失败：** 停留在当前页面，保留未保存的更改，以通知分别显示 `error.imageRevertFailed`、`error.originalSaveFailed`。
- **编辑期间图片已被更改：** 包括由其他应用或其他窗口更改。画面地址失效或保存返回 `changed` 时，重新执行 `media.preview`，`version` 不同即为已更改。没有未保存的更改时，直接以更改后的图片重新开始。有未保存的更改时，立即显示通知 `error.imageChanged` 与“重新载入”（`error.imageChangedAction`），全部保存入口（“保存”“另存为副本”与 Ctrl S）和“还原为原图”均不可用，不得以新的 `version` 继续编辑。点击“重新载入”后放弃当前的更改，以更改后的图片重新开始。通知在重新载入或离开本页前不消失。此时离开本页的确认对话框不显示“保存”。
- **编辑期间图片已被删除或移动：** 没有未保存的更改时返回图片查看，按[图片查看的状态](#状态-2)处理。有未保存的更改时，显示通知 `error.imageMissing`，全部保存入口、“还原为原图”与“将原图另存为副本”均不可用，离开本页时按上一项确认。
- **编辑期间原图已被清除：** 见[设置中的“预览”](settings.md#预览-settings-preview)。第二种条件下的处理方式与图片已被更改时相同，通知改为 `error.originalCleared`；重新载入后，当前图片即为原图，不得再次应用此前保存的取值。第三种条件下，当前编辑不受影响，“将原图另存为副本”恢复为不可用的“还原为原图”。

## 图片调整 `image-adjust`

调整光线、颜色与细节，应用预设，并将结果用于其他图片。由图片查看的工具栏或裁剪页的“调整”打开。

- 原型：[中文](../prototypes/image-adjust.html)、[英文](../prototypes/en/image-adjust.html)、[1280 × 720](../prototypes/1280x720/image-adjust.html)
- 参考截图：[浅色](../screenshots/image-adjust.webp)、[深色](../screenshots/image-adjust-dark.webp)
- 功能清单：9.7、9.8；负责模块：G，图片处理与保存由 E 提供

### 结构

标题栏同[图片裁剪](#图片裁剪-image-crop)，“调整”为当前项。

| 区域 | 位置与尺寸 | 内容 |
|---|---|---|
| 图片 | 12、52，1104 × 744 | 圆角 `radius-panel`。分隔线左侧为调整前，右侧为调整后 |
| 对比分隔线 | 初始位于水平中央 | 2 px 白色竖线，外侧为黑色阴影，模糊 4，不透明度 0.35。手柄为 32 × 32 白色圆形，垂直居中，图标为 17 px 的 `arrows-horizontal` |
| 对比标记 | 距图片上、左或右各 14 | `editor.before`、`editor.after`，高 26，左右内边距 10，圆角 8，12 / 20 / 500，白色，底色见[基础规范第 8 节](../foundations.md#8-文件夹与缩略图) |
| 预设 | 12、796，1104 × 104 | 8 项居中排列，间距 10。每项宽 112，缩略图高 62，圆角 8，间隔 7 为名称，12 / 16 / 400，`text-secondary` |
| 选项面板 | 1128、52，300 × 836 | 样式同图片裁剪 |

选项面板自上而下：

| 部分 | 位置与尺寸 | 内容 |
|---|---|---|
| 标题 | 高 48 | “调整”（`editor.adjust`）；右侧为“自动”（`editor.auto`）、“重置”（`common.reset`），各 42 × 28 |
| 直方图 | y 100，260 × 78 | `surface-well` 底，圆角 10。红、绿、蓝三个通道的面积图，颜色为 `tag-rose`、`tag-green`、`tag-blue`，不透明度 0.42，无障碍名称为 `aria.histogramRgb` |
| 光线 | 标题 y 194 | `editor.light`：`editor.exposure`、`editor.contrast`、`editor.highlights`、`editor.shadows`、`editor.whites`、`editor.blacks` |
| 颜色 | 标题 y 438 | `editor.color`：`editor.temperature`、`editor.tint`、`editor.vibrance`、`editor.saturation` |
| 细节 | 标题 y 614 | `editor.detail`：`editor.sharpen`、`editor.denoise` |
| 页脚 | y 797，高 91 | “应用到其他图片…”（`editor.applyToOthers`，`images`），次要按钮，260 × 32；间隔 10 为 `editor.originalKept` |

滑块行高 34，名称宽 66，滑块宽 132，数值宽 38，右对齐，13 / 20。色温与色调滑块的底轨为渐变，颜色见[基础规范第 8 节](../foundations.md#8-文件夹与缩略图)，不显示填充。

### 数据

| 项目 | 范围 | 步长 | 填充起点 |
|---|---|---|---|
| 曝光 | −1.00 至 +1.00 | 0.01，显示 2 位小数 | 中点 |
| 对比度、高光、阴影、白色色阶、黑色色阶、色温、色调、自然饱和度、饱和度 | −100 至 +100 | 1 | 中点 |
| 锐化、降噪 | 0 至 100，不显示正号 | 1 | 左端 |

- 数值不为 0 时为 500 字重、`text-primary`，为 0 时为 400 字重、`text-tertiary`。
- 预设依次为 `editor.presetOriginal`、`editor.presetNatural`、`editor.presetVivid`、`editor.presetSoft`、`editor.presetWarm`、`editor.presetCool`、`editor.presetMuted`、`editor.presetMono`，整组无障碍名称为 `aria.presets`。缩略图为当前图片应用该预设后的效果。
- 预设为一组滑块取值，下表未列出的滑块为 0。“原图”的全部取值为 0。

| 预设 | 曝光 | 对比度 | 高光 | 阴影 | 白色色阶 | 黑色色阶 | 色温 | 色调 | 自然饱和度 | 饱和度 | 锐化 |
|---|---|---|---|---|---|---|---|---|---|---|---|
| 自然 | +0.35 | +8 | −24 | +32 | 0 | −6 | +6 | 0 | +18 | 0 | 25 |
| 鲜明 | +0.30 | +18 | −12 | +14 | +8 | −10 | 0 | 0 | +32 | +14 | 25 |
| 柔和 | +0.40 | −20 | −30 | +28 | 0 | +12 | +4 | 0 | −8 | −6 | 0 |
| 暖色 | +0.25 | +4 | −16 | +18 | 0 | −4 | +28 | +6 | +14 | 0 | 15 |
| 冷色 | +0.25 | +4 | −12 | +16 | 0 | −4 | −28 | −4 | −8 | 0 | 15 |
| 低饱和 | +0.20 | +6 | −18 | +22 | 0 | −4 | 0 | 0 | −24 | −40 | 15 |
| 黑白 | +0.25 | +14 | −14 | +18 | +6 | −10 | 0 | 0 | 0 | −100 | 25 |

### 状态

- **打开时：** 图片没有保存过编辑时，选中“原图”，全部滑块为 0；保存过编辑时，沿用上次保存的取值，见[再次编辑](#再次编辑)。图片完整显示裁剪后的画面。
- **预设选中：** 缩略图外侧为 2 px `surface-app` 间隙和 2 px `accent` 环，名称为 600 字重、`text-primary`。
- **手动更改滑块后：** 取消预设的选中状态。取值与某一预设完全相同时，选中该预设，打开时同样适用。
- **没有更改：** 规则同[图片裁剪](#图片裁剪-image-crop)。
- **全部滑块为 0：** “重置”与“应用到其他图片…”不可用，不显示对比分隔线与对比标记。分隔线左侧为不含滑块取值的画面，裁剪与旋转仍然有效。
- 正在保存与保存失败同[图片裁剪](#图片裁剪-image-crop)。

### 操作

- 拖动滑块时，画面与直方图实时更新。松开后计为一次撤销记录。双击圆钮恢复为 0。← → 每次 1 步，Shift 加方向键每次 10 步。
- “自动”设置光线与颜色两组滑块，计为一次撤销记录。“重置”将全部滑块恢复为 0，不影响裁剪。
- 预设为一个 Tab 停留位置，← → 切换并立即应用。
- 拖动对比分隔线更改位置，双击恢复至中央。获得焦点时，← → 每次移动图片宽度的 1%，Shift 加方向键每次 10%。无障碍名称为 `aria.compareDivider`。
- 滚轮、Ctrl +、Ctrl −、Ctrl 0 与 Ctrl 1 缩放图片，规则同图片查看。对比分隔线与标记相对图片区域定位，不随图片缩放。
- “应用到其他图片…”打开对话框，标题为 `editor.applyToOthersTitle`，说明为 `editor.applyToOthersDescription`。对话框以网格显示同一文件夹中的其他图片，单击选择或取消选择，按钮为 `common.cancel` 与 `editor.applyToOthersConfirm`，没有选择时后者不可用。只应用滑块取值，不应用裁剪。所选图片原有的滑块取值由本次的取值代替，裁剪、旋转与输出尺寸保持不变。
- 应用在后台进行，以[进度通知](../components.md#15-通知)显示 `editor.applyToOthersProgress`，并提供“取消”（`common.cancel`）。完成后显示 `editor.applyToOthersDone`，含撤销。取消或失败时，已保存的图片予以保留，未能保存的图片逐项列出原因。
- 保存、取消、返回与未保存时的确认同[图片裁剪](#图片裁剪-image-crop)。
- 打开时焦点位于预设。Tab 顺序为预设、对比分隔线、选项面板、返回按钮、页面切换、标题栏右侧。选项面板中的每个滑块为一个停留位置，标题栏右侧为一个停留位置，规则见[操作第 6 节](../interaction.md#6-焦点)。

### 窗口尺寸与语言

- 宽度小于 1360 时，选项面板宽 280。预设宽度按图片区域平均分配，不大于 112，小于 80 时改为横向滚动。
- 高度低于 800 时，预设区域高 92，缩略图高 54，直方图高 62，滑块行高 30。1280 × 720 下，图片为 964 × 576，预设每项宽 110.8。
- 滑块超出面板高度时在面板内滚动，标题与页脚固定，页脚上方显示高 40 的渐隐，由透明过渡至 `surface-raised`。
- 英文界面的滑块名称宽度仍为 66，不换行。

## 各类文件预览 `preview-types`

说明预览面板中各类文件的内容。选中一个文件且预览面板打开时显示。快速预览使用相同的内容样式，按[组件第 11 节](../components.md#11-快速预览)放大。

- 原型：[中文](../prototypes/preview-types.html)、[英文](../prototypes/en/preview-types.html)
- 参考截图：[浅色](../screenshots/preview-types.webp)、[深色](../screenshots/preview-types-dark.webp)
- 功能清单：9.1、9.2、9.9 至 9.17、11.13；负责模块：G，预览数据由 E 提供，解压由 C 执行，转写文本由 K 提供

原型为 2512 × 900 的展示页，自左至右并列 6 个预览面板：Word 文档、Excel 工作簿、音频、视频、代码与结构化文本、压缩包。每个面板为 384 × 832，间距 28，页边距 34。底色与并列方式仅用于展示，应用中只显示一个面板，位置见[组件第 10 节](../components.md#10-预览面板)。

### 结构

坐标以面板左上角为原点，适用于全部类型。

| 区域 | 位置与尺寸 | 内容 |
|---|---|---|
| 工具行 | 0、0，高 48，左右内边距 10 | 左侧为关闭预览 `caret-double-right`（`tooltip.closePreview`）、展开预览 `arrows-out-simple`（`tooltip.expandPreview`）；右侧为收藏 `star`（`tooltip.favorite`）、共享 `share-network`（`tooltip.share`）、更多操作 `dots-three`（`tooltip.moreActions`） |
| 预览底 | 12、48，360 × 290 | `surface-well`，圆角 `radius-preview`，超出部分裁切 |
| 文件名 | 24、360，宽 336 | `text-size-panel`，扩展名与文件名样式相同，单行，在中间截断 |
| 属性 | 自 y 404 开始，每行高 22，行间距 12 | 16 px 图标，间隔 8 为名称，`text-tertiary`；名称区域宽 92，间隔 12 为值，13 / 20 / 400 |
| 分隔线 | 属性之后 20，1 px | `line` |
| 附加区域 | 分隔线之后 16 | 标题 13 / 20 / 400，`text-tertiary`，间隔 10 为内容 |
| 底部操作 | 24、780，高 32，距底部 20 | 主要按钮、次要按钮，间距 8；右侧为 Enter 键帽，压缩包不显示键帽 |

附加区域的列表行高 32，圆角 `radius-row`，向左右各延伸 8。依次为宽 18 的图标或序号区域、间隔 10 的名称（13 / 20 / 400）、右对齐的说明（12 / 20 / 400，`text-tertiary`）。当前行使用 `surface-selected` 底，名称为 500 字重，图标与说明为 `text-secondary`。

除压缩包和字体外，主要按钮均为“打开”（`common.open`）。次要按钮除另有说明外为“AI 操作”（`toolbar.aiActions`，`sparkle`），打开[AI 操作菜单](ai.md#ai-操作菜单)，AI 功能关闭时不显示。

### Word 文档

- **预览底：** 当前页宽 272，水平居中，顶部距预览底 26，下部超出预览底的部分裁切。`paper` 底，圆角 5，`shadow-paper`。优先按原文档的字体与版式显示，条件与其他情况见[文档的显示方式](#文档的显示方式-preview-documents)。
- **属性：** `preview.tags`、`preview.type`（`preview.typeWithPages`）、`preview.modified`、`preview.author`。图标依次为 `tag`、`file`、`calendar-blank`、`user-circle`。
- **附加区域：** “目录”（`preview.outline`）。预览底下方不显示页面缩略图。每行为序号、标题、页码（`preview.page`），标题开头自带的编号不重复显示。当前页所在的标题为当前行。下级标题缩进 16，不显示序号。文档没有标题时，不显示该区域及其上的分隔线。
- **操作：** 单击标题，预览底显示该页。以排版内容显示时，滚动至该标题；预览程序的画面显示期间，目录仅供查看。

### Excel 工作簿

- **预览底：** 工作表宽 320，水平与垂直居中，左右各留 20，`paper` 底，圆角 5，`shadow-paper`。行高 27，单元格左右内边距 8，字号按比例缩小，原型为 10 px。行间为 0.5 px `paper-line`。文字左对齐，数字右对齐并使用等宽数字。首行与合计行按文件中的格式显示。
- **属性：** `preview.tags`、`preview.type`（`preview.typeWithSheets`）、`preview.modified`、`preview.size`。大小的图标为 `database`。
- **附加区域：** “工作表”（`preview.sheets`）。每行为 `table` 图标、工作表名称、行数（`preview.rowCount`，按有内容的行计算）。显示中的工作表为当前行。其下间隔 16 为求和栏，336 × 44，圆角 10，`surface-well` 底，左右内边距 14，左侧为“所选区域求和”（`preview.selectionSum`），`text-secondary`，右侧为数值，600 字重。
- **操作：** 单击工作表切换预览内容。在预览底中拖动选择单元格，所选区域使用 `accent-soft` 底和 1.5 px `accent` 描边。求和栏仅在所选区域含有两个及以上数字时显示，数字格式与单元格相同。

### 音频

- **预览底：** 内容宽 312，在预览底中居中，各部分间距 18。上部为波形，312 × 96，共 64 个柱形，宽 2.5，间距 2.4；已播放部分为 `text-primary`，其余为 `waveform-rest`。中部左侧为当前时间，右侧为总时长，12 / 20 / 400，`text-tertiary`。下部为后退 10 秒 `clock-counter-clockwise`、播放、前进 10 秒 `clock-clockwise`，间距 10。播放按钮为 46 × 46 圆形，`action` 底，`action-text` 图标。
- **属性：** `preview.type`（`preview.typeWithSampleRate`）、`preview.modified`、`preview.size`。有标签时，标签为第一项。文件含有艺术家或专辑信息时，以 `preview.author` 显示艺术家。
- **附加区域：** 转写文本。本机生成时标题为 `preview.transcript`，云端生成时为 `preview.transcriptCloud`。每段为时间（宽 36，12 / 22，`text-tertiary`）与文字（13 / 22 / 400，`text-secondary`），间距 12，段落间距 12。正在播放的一段为 500 字重、`text-primary`。各状态的表现见下表。生成须读取文件名和属性以及文件内容，受[读取权限](ai.md#读取权限)约束：任一类别为“每次询问”时，单击后先显示权限对话框；任一类别为“不允许”时按钮不可用，工具提示依次以 `ai.deniedNames`、`ai.deniedContents` 中首个适用的为准，并附操作 `ai.openSettings`。AI 功能关闭时不显示生成按钮，已有的转写文本仍显示并可导出，没有转写文本时不显示该区域。
- **底部操作：** 有转写文本时，次要按钮为“导出文本”（`preview.exportText`，`file-text`），在原文件旁保存为 .txt 文件，已有同名文件时自动命名为“名称 (2)”，完成后显示 `toast.fileCreated`，含“撤销”（`common.undo`）。原文件所在位置为只读或未连接时，按钮不可用，工具提示见[只读与未连接](operations.md#只读与未连接)。生成完成前不显示该按钮。
- **操作：** 单击或拖动波形定位，单击一段文字从该处播放。播放时按钮改为 `pause`，提示由 `tooltip.play` 改为 `tooltip.pause`，另两个按钮的提示为 `tooltip.back10`、`tooltip.forward10`。播放期间，转写文本自动滚动至当前段落；手动滚动后停止跟随，再次定位后恢复。

转写文本的状态：

| 状态 | 表现 |
|---|---|
| 尚未生成 | 文字按钮“生成转写文本”（`preview.generateTranscript`） |
| 生成中 | 标题右侧为文字按钮“停止”（`common.stop`）。标题下方为 14 px 进度环和 `preview.transcribing`，12 / 20 `text-tertiary`，间距 6，其下逐段显示已生成的内容 |
| 已停止 | 保留已生成的内容，末尾显示文字按钮“重新生成”（`ai.regenerate`）。未完成的内容不保存，选择其他文件后清除 |
| 已完成 | 显示全部段落。文件过长、只处理了部分内容时，标题下方显示 `ai.truncated`，样式见[其他 AI 命令](ai.md#共同行为) |
| 没有语音 | `preview.transcriptEmpty`，13 / 20 `text-tertiary` |
| 不能读取 | 文件中没有声音或格式不支持（`unsupported`）时为 `preview.transcriptUnsupported`，文件损坏（`corrupt`）时为 `preview.transcriptCorrupt`，仅在线的文件（`onlyInCloud`）为 `preview.transcriptOnline`，13 / 20 `text-tertiary`，没有操作 |
| 失败 | 错误说明，13 / 20 `danger`，其下为对应操作的文字按钮，文案见 [AI 页面的共同规则](ai.md#状态)。已生成的内容保留在其后 |

- 完成比例为最后一段的结束时间与总时长之比，取整数百分比，完成前最高显示 99%。没有总时长时改为 `preview.transcribingUnknown`。
- 重试或重新生成时，先清除已显示的内容，再显示返回的段落。
- 生成期间选择其他文件时继续生成，返回后显示当前进度。完成时该文件不在预览中的，显示通知 `toast.transcriptReady`，含“查看”（`common.view`），点击后转到所在文件夹并选中该文件。关闭窗口后停止生成。
- 文件更改后，原有的转写文本失效，恢复为“尚未生成”。

### 视频

- **预览底：** 画面铺满预览底，居中裁切，未播放时取第 10% 处的画面。中央为 56 × 56 圆形播放按钮，图标 24，底色见[基础规范第 8 节](../foundations.md#8-文件夹与缩略图)。底部为控制条，高 64，左右内边距 14，下内边距 12，底色为渐变，见[基础规范第 8 节](../foundations.md#8-文件夹与缩略图)。控制条中为当前时间、进度条与总时长，底部对齐，间距 10，时间为 12 / 16 / 400，白色。进度条高 4，已播放部分为白色，其余为白色，不透明度 0.42。
- **属性：** `preview.type`（`preview.typeWithDuration`）、`preview.dimensions`（`preview.dimensionsWithFps`）、`preview.codecs`（`preview.codecPair`）、`preview.modified`、`preview.size`。尺寸与编码的图标为 `frame-corners`、`film-strip`。有标签时，标签为第一项。
- **附加区域：** 依次为“关键画面”（`preview.keyFrames`）与“字幕”（`preview.subtitles`），两者之间为分隔线。关键画面为 5 张缩略图，平均分配宽度，高 46，圆角 6，间距 6，在全片中等距选取。字幕每行为 `subtitles` 图标、文件名、条数（`preview.subtitleCount`），包括同名字幕文件与内嵌字幕，没有字幕时不显示该部分。
- **操作：** 单击播放按钮或画面开始播放，播放时隐藏按钮，再次单击暂停。单击关键画面跳转至该处。单击字幕显示或隐藏该字幕，显示中的字幕为当前行。

### 代码与结构化文本

- **预览底：** 内边距为上下 16、左右 18，JetBrains Mono，13 / 24 / 400。行号宽 18，右对齐，`text-tertiary`，间隔 16 为内容，行号位数增加时加宽。键名与关键字为 `tag-rose`，字符串、数字与布尔值为 `tag-blue`，注释为 `text-tertiary`，其余为 `text-primary`。不自动换行，内容超出时在预览底内滚动。
- **属性：** `preview.type`（`preview.typeWithEncoding`）、`preview.lines`（`preview.lineCount`）、`preview.modified`、`preview.size`。行数的图标为 `list-numbers`。有标签时，标签为第一项。
- **附加区域：** “结构”（`preview.structure`），用于 JSON、XML 与 YAML。首行为 `brackets-square` 图标、“根节点”（`preview.structureRoot`）与项数（`common.itemCountShort`）。其下为各字段的名称与类型，类型相同且相邻的字段合并为一行，名称以 `format.listEnd` 连接。数字为 `hash` 图标与 `preview.structureNumber`，文本为 `text-t` 图标与 `preview.structureText`，布尔值为 `toggle-left` 图标与 `preview.structureBoolean`，其他类型使用 `preview.structureArray`、`preview.structureObject`、`preview.structureNull`，图标为 `brackets-square`。其他代码文件不显示该区域。
- **操作：** 单击字段，预览底滚动至该字段首次出现的位置。Ctrl F 在预览中查找，占位文字为 `preview.findPlaceholder`，匹配数量为 `preview.findMatches`。预览内容可选择和复制。

### 压缩包

- **预览底：** 居中显示 236 × 164 的文件夹图形，露出其中的图片与文档，规则见[基础规范第 8 节](../foundations.md#8-文件夹与缩略图)。前片中央为拉链图形，宽 12，高 96，链齿为 `text-tertiary`，拉头为 `text-secondary`。
- **属性：** `preview.type`、`preview.size`（`preview.sizeExtracted`）、`preview.modified`。有标签时，标签为第一项。
- **附加区域：** 标题为 `preview.archiveContents`，数量包含各级文件夹中的全部文件。列表显示第一级内容，文件夹在前，每行为 18 px 文件夹图标、20 px 文件类型图标或 20 × 20 图片缩略图，名称，项目数（`common.itemCountShort`）或大小。没有当前行。
- **底部操作：** 主要按钮为“解压到…”（`preview.extractTo`），次要按钮为“浏览内容”（`preview.browseContents`），不显示“AI 操作”和 Enter 键帽。
- **操作：** “浏览内容”与双击列表中的文件夹，均在当前标签页中以文件夹形式显示压缩包内容，不解压。列表中的文件可拖出，或以右键菜单中的“解压到…”（`menu.context.extractTo`）提取单个文件。
- **受密码保护：** 文件名未加密时正常显示列表，解压时要求输入密码。文件名已加密时，附加区域显示 `archive.passwordDescription`、密码输入框与“确定”（`archive.passwordConfirm`）。

### 原型未画出的类型

结构与上文相同，按下表显示。

| 类型 | 预览底 | 属性 | 附加区域与操作 |
|---|---|---|---|
| PDF | 当前页按比例居中，其下为 4 个页面缩略图，见[组件第 10 节](../components.md#10-预览面板) | 标签、类型（`preview.typeWithPages`）、大小、修改日期、位置 | 有目录时显示“目录”，规则同 Word 文档。Ctrl F 查找 |
| 演示文稿 | 可以逐页绘制时，当前幻灯片按比例居中，其下为 4 个幻灯片缩略图；其他情况见[文档的显示方式](#文档的显示方式-preview-documents) | 标签、类型（`preview.typeWithSlides`）、修改日期、作者 | 不显示 |
| 图片 | 图片按比例居中，完整显示 | 标签、类型、尺寸（`preview.dimensionsWithDpi`）、拍摄日期、大小 | 亮度直方图与拍摄信息，样式同[图片查看](#图片查看-image-viewer) |
| PSD | 图片按比例居中，完整显示 | 标签、类型、尺寸（`preview.dimensions`）、大小、修改日期、位置 | 标题为 `preview.layers`，其下为图层列表，样式见[分栏](browse.md#分栏-browse-columns) |
| 文本 | 同代码，不着色 | 同代码 | 不显示 |
| RTF | 见[文档的显示方式](#文档的显示方式-preview-documents) | 标签、类型、修改日期、大小 | 有标题时显示“目录”，规则同 Word 文档 |
| Markdown | 见[排版内容](#排版内容) | 同代码 | 有标题时显示“目录”，单击标题滚动至该处 |
| 字体 | 字形样张，居中，64 px，使用该字体 | 标签、类型、大小、修改日期 | `preview.fontWeights` 与字重列表，单击切换样张。主要按钮为“安装字体”（`preview.fontInstall`），次要按钮为“打开” |
| 文件夹 | 大文件夹图形，宽 236 | 标签、内容（`column.contents`）、大小、修改日期、位置 | 不显示。大小计算完成前显示已计算的数值，统计规则见[组件第 10 节](../components.md#10-预览面板) |
| 其他 | 已安装的 Windows 预览程序，见[预览程序](#预览程序)；没有时为 96 px 文件图标与 `error.previewUnsupported` | 类型、大小、修改日期、位置 | 不显示 |

### 数据

- 属性没有数据时不显示该行。没有标签时不显示标签行，通过右键菜单或标签菜单添加。
- 修改日期与拍摄日期为今天、昨天时，显示为“今天 10:42”的形式，更早时使用完整日期，格式见[文案第 4 节](../copy.md)。大小、时长与帧率的格式见同一节。
- 备注位于附加区域之后，标题为 `preview.notes`。没有备注时不显示备注区域和占位文字，由更多操作菜单中的“添加备注”（`preview.notesPlaceholder`）显示，焦点移至备注。备注清空并离开后，该区域再次隐藏。编辑与保存见[组件第 10 节](../components.md#10-预览面板)。

### 状态

提示位于预览底中央，13 / 20 / 400，`text-secondary`，最多 3 行，按钮位于其下 12。文件名、属性与底部操作保持可用。

| 状态 | 预览底 |
|---|---|
| 读取超过 300 ms | `preview.loading` 与 24 px 进度环 |
| 文件损坏，或隔离进程无响应 | 48 px 文件图标、`error.previewFailed`，按钮为 `error.previewFailedAction` |
| 文档受密码保护 | 48 px 文件图标、`error.previewProtected` |
| 编码不受支持 | 48 px 文件图标、`error.mediaUnsupported`，不显示播放控制 |
| 网络位置中的文件超过设定大小 | 48 px 文件图标、`preview.networkHint`，按空格键后加载 |
| 仅在线 | 48 px `cloud` 图标、`preview.onlineOnlyHint`，按钮为 `preview.download` |
| 设置中已关闭该类型的预览 | 96 px 文件图标，不显示附加区域 |
| 应用不能显示该文件，且没有可用的预览程序 | 96 px 文件图标与 `error.previewUnsupported`，不显示附加区域 |

### 操作

- 焦点保留在文件区域。Enter 打开文件，空格键打开快速预览。
- 预览面板为一个 Tab 停留位置，规则见[操作第 6 节](../interaction.md#6-焦点)。↑ ↓ 依次移至工具行、页面缩略图、标签、附加区域的各行和底部操作，← → 在同一行的控件之间移动，Enter 执行与单击相同的操作。波形、视频进度条、可滚动的预览内容和备注自身使用方向键，各为一个停留位置。Esc 使焦点返回文件区域。
- 波形与视频进度条按[滑块](../components.md#3-选择控件)操作，1 步为 1 秒。
- 选中音频或视频时，按设置决定是否播放，默认不自动播放。选择其他文件时停止播放。
- 快速预览中的音频与视频，在播放控制右侧增加播放速度（`tooltip.playbackSpeed`）、音量（`tooltip.volume`）与全屏（`tooltip.fullScreen`）。预览面板中不显示这三项。

### 窗口尺寸与语言

- 面板宽度见[布局第 2 节](../layout.md#2-宽度分级)。预览底、属性与附加区域随面板加宽，逐页绘制的页面与波形按比例放大，左右边距不变。排版内容的规则见[文档的显示方式](#排版内容)。
- 高度低于 800 时，预览底高 226，内边距与属性间距见[布局第 3 节](../layout.md#3-高度分级)。
- 属性与附加区域超出高度时一同滚动，工具行、预览底、文件名与底部操作固定，底部操作上方显示渐隐。
- 英文界面的属性名称区域宽 138。转写文本换行显示，时间与首行对齐。

## 文档的显示方式 `preview-documents`

Word 文档、演示文稿、RTF 与 Markdown 文件在预览面板和快速预览中的内容。原型展示没有可用的预览程序时的状态。

- 原型：[中文](../prototypes/preview-documents.html)、[英文](../prototypes/en/preview-documents.html)
- 参考截图：[浅色](../screenshots/preview-documents.webp)、[深色](../screenshots/preview-documents-dark.webp)
- 功能清单：9.1、9.2、9.11、9.15；负责模块：G，文档内容由 E 提供，预览程序由 F 提供

原型为 1932 × 900 的展示页，自左至右为 Word 文档与演示文稿的预览面板，以及 Word 文档的快速预览。底色与并列方式仅用于展示。

### 选择显示方式

Word 文档、演示文稿与 RTF 文件按下表从上到下采用首个符合的方式：

| 条件 | 预览底 | 目录、缩略图与页码 |
|---|---|---|
| 可以逐页绘制（`Preview::Pages`） | 当前页，规则同 PDF | 同 PDF |
| 有可用的预览程序（`Preview::Document` 的 `program` 为 `true`） | 先显示[排版内容](#排版内容)，程序就绪后由程序按原版式显示，见[预览程序](#预览程序) | 程序的画面显示期间，目录仅供查看，不响应单击，不标出当前标题；其他时间同下一行。不显示缩略图与页码 |
| 没有可用的预览程序（`program` 为 `false`） | 排版内容 | 单击目录中的标题滚动至该处。不显示缩略图与页码 |
| 应用自身不能读取此类文件（`Preview::Program`） | 按[原型未画出的类型](#原型未画出的类型)中的“其他”显示 | 不显示 |
| 没有可显示的内容、已关闭此类预览（`Preview::None`）或读取失败 | 按[状态](#状态-6)显示，不启动预览程序 | 不显示 |

- **说明：** 显示排版内容，且不会再由预览程序显示时，在预览底下方说明未显示原有版式，包括没有可用的程序，以及启动已取消、失败或程序中途退出。说明为 14 px `info` 图标，间隔 6 为 `preview.layoutNotice`，12 / 16，`text-tertiary`，单行，位于预览底下方 8、面板 x 24 处，文件名及其后的内容下移 20。程序启动期间不显示说明。原文件由底部的“打开”以默认应用打开。
- 不能确定页码时，目录不显示页码，类型不显示页数或幻灯片数。
- Markdown 文件始终以排版内容显示，不显示上述说明。

### 预览程序

用于[选择显示方式](#选择显示方式)中的第二种情况，以及应用自身不能预览、但已安装 Windows 预览程序的其他文件（`Preview::Program`）。程序的画面由 `shell.placePreview` 置于页面之上，外观由程序决定。

- **位置：** 预览面板中，画面距预览底四边各 12，四周为 `surface-well`。快速预览中，画面占满内容区。
- **启动：** 停留 300 ms 后启动，连续切换文件时不启动。启动期间继续显示排版内容；没有排版内容的文件按[预览面板](../components.md#10-预览面板)的读取规则显示。程序就绪后直接替换，不使用动画。用户已在排版内容中滚动、选择文字或单击目录时，取消启动，保留排版内容。
- **不启动：** 带有互联网来源标记的文件按没有可用的预览程序处理。来源标记由应用的后台检查：对此类文件返回 `program` 为 `false`，只能由预览程序显示的文件返回 `Preview::None`，并拒绝启动程序。界面不自行判断；`shell.placePreview` 返回 `unsupported` 时，同样按没有可用的预览程序处理，不显示“重试”。指令栏的预览中同样不启动。设置中已关闭“文档与表格”预览的文件只显示图标与属性，不读取内容。
- **失败：** 程序在 5 秒内未就绪、无响应或异常退出时，关闭程序，显示排版内容与说明；没有排版内容时显示 `error.previewFailed` 与 `error.previewFailedAction`。重新选择该文件前不再自动启动。
- **关闭：** 切换文件、收起面板或关闭快速预览时立即关闭程序，不降低不透明度。在本应用中重命名、移动、替换或删除该文件或其上级文件夹前，由应用的后台先关闭程序，避免占用文件，包括由其他窗口、AI 或 MCP 发起的操作。完成后按文件的当前状态重新显示。
- **重叠：** 菜单、对话框、通知或其他浮层与画面重叠时，暂时隐藏程序，显示排版内容；没有排版内容时显示 48 px 文件图标。面板工具行与快速预览顶部按钮的工具提示显示在按钮上方，避免与画面重叠；上方空间不足时按重叠处理。拖动窗口或面板的边缘时同样隐藏，松开后按新的位置显示。
- **焦点：** 启动后焦点保留在原处，方向键继续切换文件。单击程序的画面后，焦点移入程序。使用键盘时，在预览面板的预览底取得焦点后按 Enter，或在快速预览中按 F6（`preview.enterProgram`），焦点移入程序；快速预览中的 Enter 始终为打开文件。按 Esc 或 F6 返回，从预览面板返回文件区域，从快速预览返回对话框，不关闭快速预览。

### 排版内容

使用界面字体重新排列文档中的文字、图片和表格，用于上述文档与 Markdown 文件。全部内容位于 `paper` 底上，两种主题下均使用 `paper-text`。

| 位置 | 页面 | 字号基准 |
|---|---|---|
| 预览面板 | 宽为预览底减 88，不小于 272，预览底不足 312 时为预览底减 40；水平居中，顶部距预览底 26，四周内边距 24，圆角 5。滚轮在预览底内滚动 | 12 px |
| 快速预览 | 宽 760，不超过内容区宽度减 96，上下内边距 64，左右内边距 72，水平居中，顶部距内容区 32，圆角 4 | 15 px |

- 预览面板加宽时，页面随之加宽，字号与内边距不变。
- Word 文档、RTF 与 Markdown 文件的内容较少时，页面延伸至显示区域的下沿。滚动至末尾时，页面下方的留白与顶部相同。

下表的数值为字号基准的倍数，各项字号不小于 12 px。连续两项之间取较大的间距，页面首项没有上间距。

| 内容 | 字号、行高与字重 | 间距与样式 |
|---|---|---|
| 标题 1 级 | 1.9（预览面板 1.6）/ 1.3 / 700 | 上 1.9，下 0.5 |
| 标题 2 级 | 1.4（预览面板 1.3）/ 1.4 / 600 | 上 1.7，下 0.5 |
| 标题 3 级 | 1.15 / 1.5 / 600 | 上 1.5，下 0.5 |
| 标题 4 至 6 级 | 1 / 1.65 / 600 | 上 1.2，下 0.4 |
| 正文 | 1 / 1.65 / 400 | 上下 0.6 |
| 列表 | 同正文 | 项目间距 0.2，每级缩进 1.6，编号与符号位于缩进区域内，左对齐，`paper-text-secondary`。编号按文件中的内容显示，符号为“•”。任务使用 `square`（regular）与 `check-square`（fill）图标，预览面板中为 14 px，快速预览中为 19 px |
| 引用 | 同正文，`paper-text-secondary` | 上下 0.8，左侧为宽 0.2 的 `paper-line` 竖线，间隔 1 |
| 代码 | JetBrains Mono，0.9 / 1.6 / 400 | 上下 0.8，内边距 0.8，1 px `paper-line` 描边，圆角 0.4，超出宽度时换行。行内代码只更改字体 |
| 表格 | 1 / 1.5 / 400，表头 600 | 上下 0.8，单元格内边距上下 0.4、左右 0.6，首列左侧与末列右侧为 0，每行下方为 1 px `paper-line`。列宽按内容分配，文字换行，文字区域不小于 4。总宽超出页面时，表格在页面内横向滚动，可使用 Shift 加滚轮，或在预览底、快速预览的内容区取得焦点时按 Shift ← →，滚动首个超出宽度的可见表格 |
| 图片 | — | 上下 0.8，左对齐，按原比例显示，不超过页面宽度，不放大。就绪前按比例显示 1 px `paper-line` 描边的占位，说明文字作为无障碍名称。不能显示的图片以页面宽、高 6 的占位代替，中央为 20 px `image` 图标，`paper-text-secondary` |
| 分隔线 | — | 上下 1.4，1 px `paper-line` |

- Word 文档与 Markdown 文件为一个连续的页面，不分页。
- 演示文稿的每张幻灯片为一个单独的页面，间距为基准的 1.4 倍，高度不小于宽度的 9 / 16。幻灯片标题使用标题 2 级。右下角为幻灯片编号，距右侧 12、下沿 8，12 / 16，`paper-text-secondary`。文件含有首页图片，且图片的像素宽度不小于显示宽度的一半时，第一张幻灯片显示该图片，不显示编号。
- 粗体、斜体、下划线与删除线按文件显示。链接显示下划线，工具提示为网址，单击不打开。
- 预览底为单独的 Tab 停留位置，取得焦点后以 ↑ ↓、Page Up、Page Down、Home 与 End 滚动。快速预览中的方向键仍切换文件，见[快速预览](library.md#快速预览-quick-preview)。
- 滚动至距已读取内容的末尾不足一屏时，以 `media.richText` 读取后续内容，不改变滚动位置。单击目录中尚未读取的标题时，从该标题所在的段落开始读取并显示，向上滚动时再读取其前的内容。当前标题随滚动更新。
- 读取后续内容失败时，在已读取内容的末尾显示 `error.previewFailed` 与 `error.previewFailedAction`。文件已更改时（`changed`）重新读取预览，从开头显示。
- 快速预览中可以选择文字并按 Ctrl C 复制。
