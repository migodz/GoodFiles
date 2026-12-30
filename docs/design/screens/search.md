# 搜索与指令栏页面规范

本文规定指令栏、搜索结果、智能文件夹、移动到文件夹和文件夹内筛选的页面结构、数据、状态与行为。

页面：[拼音搜索](#拼音搜索-search-pinyin)、[结果标签页](#结果标签页)、[指令栏](#指令栏-palette)、[以拼音执行命令](#以拼音执行命令-palette-command)、[移动到文件夹](#移动到文件夹-palette-move)、[筛选当前文件夹](#筛选当前文件夹-folder-filter)、[无搜索结果](#无搜索结果-search-empty)。

坐标与尺寸均为 1440 × 900 中文原型的实测值，单位为像素，以窗口左上角为原点。文字样式按字号、行高、字重书写。

## 指令栏的共同规则

适用于除“结果标签页”和“筛选当前文件夹”以外的 5 个页面。各区域高度、行高与匹配文字的外观见[指令栏](../components.md#23-指令栏)，浮层尺寸见[浮层尺寸](../layout.md#6-浮层尺寸)，动画见[各场景](../motion.md#3-各场景)，按键见[指令栏与搜索](../keyboard.md#指令栏与搜索)。

### 结构

| 区域 | 1440 × 900 | 1280 × 720 | 内容 |
|---|---|---|---|
| 遮罩 | 整个窗口 | 相同 | `scrim`，其下的页面保持原状 |
| 对话框 | 260, 92，920 × 640 | 180, 56，920 × 610 | `surface-raised`，`radius-dialog`，`shadow-overlay` |
| 输入 | 260, 92，920 × 60 | 180, 56，920 × 60 | 左内边距 20，右内边距 14，间距 12。依次为 `magnifying-glass` 20、输入内容（`text-size-search`，18 / 20 / 500）、Esc [键帽](../components.md#20-键帽) |
| 范围与条件 | 260, 152，920 × 43 | 180, 116，920 × 43 | 左右内边距 20，条件高 28，间距 7，下沿 1 px `line`。样式见[筛选条件](../components.md#21-筛选条件) |
| 结果列表 | 260, 195，512 × 490 | 180, 159，460 × 460 | 左右内边距 10，独立滚动 |
| 预览 | 772, 195，408 × 490 | 640, 159，460 × 460 | 左沿 1 px `line` |
| 页脚 | 260, 685，920 × 47 | 180, 619，920 × 47 | 左右内边距 16，文字 12 / 20 / 400 `text-tertiary`；按键组间距 18，键帽与文字间距 7 |

- 分组标题高 38，内边距为上 12、左右 12、下 6。
- 结果行宽 492，左右内边距 12。图标在宽 24 的区域内居中，文字起点距行左沿 48，右侧信息右对齐。名称为 14 / 20 / 500 `text-primary`，扩展名为 400 `text-tertiary`，第二行为 12 / 20 / 400 `text-tertiary`，两行间距 1。当前行的第二行与右侧信息改为 `text-secondary`。

### 数据

- **范围与条件行：** 有所选项目，并且输入为空、首个结果为命令或正在选择移动、复制的目标时，显示所选项目；其他情况显示筛选条件。
- **所选项目：** 高 28，`surface-selected` 底，无描边，依次为 18 px 文件图标和完整文件名（13 / 20 / 500 `text-primary`）。选中多项时显示 `common.itemCount`。文字最宽 240，超出时在中间截断。
- **筛选条件：** 依次为范围、类型（`search.filterType`）、修改日期（`search.filterModified`）、标签（`search.filterTags`）。类型的选项为 `filter.typeFolders`、`filter.typeDocuments`、`filter.typeImages`、`filter.typeMedia`、`filter.typeArchives`、`filter.typeCode`、`filter.typeOther`；修改日期的选项为 `filter.dateToday`、`filter.dateLast7Days`、`filter.dateLast30Days`、`filter.dateCustom`；标签的选项为全部标签。选中后以所选内容代替条件名称。大小和扩展名通过[搜索语法](#搜索语法)输入。点击已选中条件的 `x` 移除该条件，点击其余部分打开选项菜单。
- **搜索范围内的内容：** 默认只搜索名称。搜索文件内容须按 Ctrl Shift F，或选择命令“搜索文件内容”，见[拼音搜索](#拼音搜索-search-pinyin)。
- **范围：** 选项依次为“全部位置”（`search.scopeAll`，默认）、当前文件夹（显示文件夹名称，没有当前文件夹时不显示）、侧栏中的各个磁盘与网络位置、“选择文件夹…”（`search.scopeChoose`）。选择文件夹时，范围包括其子文件夹。
- **在文件夹中搜索：** 执行“在“秋季画册项目”中搜索”（`toolbar.searchHere`，`magnifying-glass`）时打开指令栏，范围为该文件夹。该命令在文件夹的右键菜单中位于“在双窗格中打开”（`menu.context.openInSplitView`）之后，在空白处的右键菜单中位于“粘贴快捷方式”（`menu.context.pasteShortcut`）之后。
- 启用类型、修改日期或标签条件后，只显示文件和文件夹，不显示命令与设置。
- 结果中的日期不含时间：今天和昨天为 `format.today`、`format.yesterday`，往年只显示年、月。其余格式见[日期、数字与大小](../copy.md#4-日期数字与大小)，位置的折叠与文件名的截断见[长度与截断](../copy.md#6-长度与截断)。

### 状态

- 首个结果始终为当前结果，结果更新后重新定位到首项。使用 ↑ 或 ↓ 选择后，结果更新时保留当前项；该项已不在结果中时回到首项。
- 结果可能不完整或需要更多时间时，列表顶部显示[横幅](#横幅)，结果照常显示。搜索未编入索引的位置时，结果陆续加入，页脚左侧按下述规则显示进度。
- 索引状态只考虑与搜索范围重叠的已启用位置，即位于范围内或包含该范围的位置。各位置的状态不同时，按[搜索与索引](settings.md#搜索与索引-settings-index)规定的顺序采用首个符合的状态。重建期间使用原有索引，可以继续搜索。
- 输入中有不能识别或不支持的条件时，页脚左侧在结果数量之后间隔 12 显示“未生效的条件：{conditions}”（`search.ignoredConditions`），12 px `text-secondary`，多个条件按[列表](../copy.md#3-消息与参数)的格式连接。为避免输入过程中闪烁，停止输入 500 ms 后显示，条件有效后立即移除。超出可用宽度时在末尾截断，工具提示显示全部内容。这些条件不影响结果。[结果标签页](#结果标签页)中显示在摘要行的结果数量之后。
- 文件与文件夹合计最多显示 40 项，命令与设置各最多 20 项。
- 显示搜索结果时，页脚左侧为结果数量（`search.resultCount`），各页面另有规定的除外。已显示的行少于全部匹配项时，改为“显示前 40 项，共 60 项结果”（`search.resultCountListed`），前一个数量为各分组已显示的行数之和。
- 搜索超过 300 ms 仍未完成时，页脚左侧改为 14 px 进度环与“正在搜索”（`search.inProgress`），间距 6；已得到部分结果时，文字为 `search.searching`。
- 结果更新的规则见[反馈与读取](../interaction.md#7-反馈与读取)。更新后以 `aria.live.searchResults` 播报数量。

### 横幅

每次只显示一个横幅。多种情况同时存在时，显示下表中靠前的一项。

| 情况 | 样式与图标 | 内容 | 操作 |
|---|---|---|---|
| 搜索提前中止，保留已有结果 | 警告，`warning-circle` | “搜索未完成，结果可能不完整。”（`search.stoppedEarly`） | “重试”（`common.retry`） |
| 搜索结束后，有无法读取的文件夹 | 警告，`warning-circle` | “{count} 个文件夹无法读取，结果可能不完整。”（`search.skippedFolders`） | 无 |
| 搜索范围未编入索引 | 一般，`magnifying-glass` | ““{folder}”未编入索引，搜索所需时间会增加。”（`search.notIndexedNotice`） | “编入索引”（`search.addToIndex`） |
| 索引已暂停（`IndexStatus.paused` 为真） | 一般，`pause`（fill），16 px | “索引已暂停，搜索结果可能不完整。”（`error.indexPaused`） | “继续索引”（`error.indexPausedAction`） |
| 索引更新失败 | 警告，`warning-circle` | “索引未能更新，搜索结果可能不完整。”（`error.indexFailed`） | “重建索引”（`error.indexFailedAction`），须先经[确认](settings.md#搜索与索引-settings-index) |
| 正在重建索引 | 一般，14 px 进度环 | “正在重建索引，已完成 {percent}。搜索结果可能不是最新。”（`error.indexRebuilding`），没有进度时为 `error.indexRebuildingUnknown`。百分比的算法见[搜索与索引](settings.md#搜索与索引-settings-index) | 无 |
| 索引建立中（包括尚未开始）或更新中 | 一般，14 px 进度环 | “索引正在更新，结果可能不完整。”（`search.indexingNotice`） | 无 |

- 采用列表内部的[横幅](../components.md#22-选项卡横幅与设置行)样式。一般样式为 `tag-gray-soft` 底、`tag-gray` 文字，警告样式为 `tag-amber-soft` 底、`tag-amber` 文字，图标与文字颜色相同。图标为 20 px，表中另有规定的除外，均在 20 px 宽的区域内居中。
- 宽度与结果行相同，1440 × 900 时为 492，1280 × 720 时为 440，与上方内容间隔 10。左内边距 14，右内边距 12，间距 12。文字为 14 / 20 / 500，最多两行。`{folder}` 超过 20 个字符时在末尾截断，工具提示显示全部内容。操作为高 32 的次要按钮，垂直居中。
- 横幅显示或自行移除后，结果的位置随之改变，不使用过渡效果。此后 500 ms 内，在结果上按下的鼠标按键不执行操作，以免误选；键盘操作不受影响。
- 横幅随列表滚动。搜索完成且没有匹配项时不显示横幅，改用[无搜索结果](#无搜索结果-search-empty)中的说明。

### 操作

- 打开时焦点位于输入框，选择结果时保持在输入框内；当前结果以 `aria-activedescendant` 标明。对话框的名称为 `aria.commandBar`。
- Tab 的顺序为输入框、范围与条件、预览，然后回到输入框。范围与条件为一个停留位置，左右方向键在其中移动，Enter 打开选项菜单，Delete 移除已选中的条件。焦点位于已选中的条件时，页脚为“更改”（`common.change`，Enter）和“移除”（`common.remove`，Delete）。
- 在输入框中按 Shift Tab，焦点直接移至预览中的最后一个控件，显示所选项目时同样有效。预览为一个停留位置，方向键在页码、按钮等控件之间移动，Enter 执行，Tab 或 Esc 返回输入框。预览中没有控件时，两个方向均跳过预览。
- 范围与条件显示所选项目时，在输入框中按 Tab 为“更改对象”：输入框清空，结果列表改为供选择的文件与文件夹，输入为空时显示 `palette.groupRecent`，输入后显示 `palette.groupFiles` 和 `palette.groupFolders`，没有匹配时显示 `palette.noResults`。Enter 替换处理对象并恢复原输入，Esc 返回且不更改。页脚显示“选择”（`palette.keySelect`）和“更改对象”（`palette.keyChangeTarget`）。
- 单击结果等同于选中该项后按 Enter。鼠标悬停显示 `surface-hover`，不改变当前结果。右键单击文件或文件夹，或按菜单键，显示与文件区域相同的[右键菜单](operations.md#右键菜单-context-menu)；菜单键作用于当前结果。
- 使用 ↑ 或 ↓ 选择结果后，按空格键打开[快速预览](../components.md#11-快速预览)，关闭后返回指令栏，输入与当前结果不变。未使用 ↑ 或 ↓ 选择，或选择后继续输入文字时，空格键输入空格，见[指令栏与搜索](../keyboard.md#指令栏与搜索)。
- Ctrl J 的作用见 [AI 操作菜单](ai.md#ai-操作菜单)。
- 执行后关闭指令栏，焦点位于文件区域。输入不为空时，Esc 先清除输入，显示[指令栏](#指令栏-palette)的初始内容，范围与条件保持不变；再次按下时关闭，焦点返回打开指令栏的控件。再次打开时，输入与条件为空。

### 窗口尺寸与语言

- 指令栏宽度小于 920 时，结果列表宽 460；小于 780 时不显示预览，列表占满宽度，输入框的占位文字改为 `palette.placeholderShort`。
- 页脚宽度不足时，自左侧起依次隐藏按键说明，始终保留 Enter 一组。
- 窗口宽度大于 1440 时，指令栏尺寸不变。
- 英文界面的框架尺寸不变，条件与页脚按键随文字增宽。

## 搜索语法

- 功能清单：10.11；负责模块：D

以下写法用于指令栏的全部搜索和结果标签页。条件名称与取值可使用中文或英文，不区分大小写，冒号可使用全角或半角。`AND`、`OR` 与 `NOT` 须为大写，小写时按普通文字处理。取值含有空格时须加引号，例如 `标签:"2027 年度"`；日期和大小除外，例如 `日期:最近 7 天`。冒号之后不加空格：加空格时，只有明确属于该条件的取值有效，例如 `日期: 今天`，其余按普通文字搜索，不列入未生效的条件。分隔多个取值的符号之后同样不加空格，空格之后的内容一律按普通文字搜索。

| 写法 | 含义 | 示例 |
|---|---|---|
| 空格 | 同时包含各个词 | `画册 版式` |
| `""` | 只按原文匹配，不使用拼音和近似匹配 | `"秋季画册"` |
| `*`、`?` | 任意多个字符、任意一个字符，须与整个名称匹配。只识别半角，全角的 ＊、？ 为普通文字 | `IMG_*.jpg` |
| `OR`、`\|` | 包含其中任意一项 | `版式 OR 封面` |
| `NOT`、`-`、`!` | 不包含该词或条件，只排除与原文匹配的名称，不使用拼音，括号中的词相同 | `画册 -草稿` |
| `()` | 组合条件 | `(版式 OR 封面) 2026` |
| `\` | 限定所在的文件夹，文件夹名称中不能使用通配符 | `项目\预算` |
| `扩展名:`、`ext:` | 扩展名 | `ext:pdf,docx` |
| `类型:`、`type:`、`种类:`、`kind:` | 文件类型，也可以填写扩展名。`种类:` 与 `kind:` 中的扩展名须为常见的扩展名，或以 `.`、`*` 开头 | `类型:图片` |
| `大小:`、`size:` | 大小，可使用 `>`、`<`、`>=`、`<=` 和 `..` | `大小:>10MB` |
| `日期:`、`date:` | 修改日期，可使用具体日期、比较符号、`..` 和“今天”“上周”“最近7天”等相对日期 | `日期:上周` |
| `位置:`、`in:` | 所在文件夹及其子文件夹 | `位置:D:\工作` |
| `标签:`、`tag:` | 标签 | `标签:待审核` |

- **文字与符号：** `-` 和 `!` 只在词的开头表示排除，`TCP-IP` 为普通文字；查找以 `-` 或 `!` 开头的名称时须加引号。`/` 在相对写法中为普通符号，`TCP/IP` 同时查找名称中以其他符号代替 `/` 的项目，例如“TCP-IP”；以盘符或网络位置开头的路径，以及“位置”条件的取值，`\` 与 `/` 均可作为分隔符。
- **文件夹：** `\` 之前连续的文字均视为文件夹的名称，`2026 项目\预算` 查找名为“2026 项目”的文件夹。同时搜索其他词时，将其写在路径之后。
- **多个取值：** 扩展名、类型、位置和标签可以列出多个取值，符合其中任意一项即可，以逗号、顿号、分号或 `|` 分隔，全角与半角均可。日期与大小只能以 `|` 分隔，例如 `日期:今天|昨天`。标签或文件夹的名称本身含有逗号等符号时，优先按完整名称匹配。“位置”的首个取值为完整路径而其后的取值不是时，全部文字视为一个路径。
- **`|` 与空格：** 两侧不加空格时分隔取值，加空格时表示“或”。`标签:重要|报告` 为两个标签，`标签:重要 | 报告` 为标签“重要”或文字“报告”。其后的内容不能作为该条件的取值时，同样表示“或”，例如 `类型:图片|标签:重要`。
- **范围：** 大小的起止颠倒时自动交换。日期只有两端均为确定的日期时才交换，即写明年份，或使用“今天”“昨天”等写法。终点为确定的日期，而起点没有年份或只写明星期时，起点为最近的一次；该日期晚于终点时，改为终点当天或之前最近的一次，例如 `日期:周三到昨天`。
- **日期的写法：** 没有年份的日期和星期为最近一次的该日期。作为范围的结束日期时，为开始日期之后的首个该日期，例如 `日期:12-20..1-5` 跨越两个年份，`日期:周一到周五` 中的周五为该周一之后的首个周五。`3/5/2026` 为 2026 年 3 月 5 日。
- **以前与以后：** “以后”“之后”包含所写的日期，“以前”“之前”不包含。“三天前”为三天前的那一天，“两周前”“3个月前”“一年前”分别为那一整周、整月和整年；早于该日期写作“三天以前”。
- **全角冒号：** 文件名可以包含全角冒号。取值可以识别时仍为条件，查找名称中含有相同文字的文件时须加引号，例如 `"日期：2026-12-30 会议"`。取值不能识别，或没有对应的标签或文件夹时，全部按文字搜索，例如“标签：重点.txt”。“作者”“内容”“标题”“所有者”“备注”“修改”“创建”“格式”“目录”“路径”使用全角冒号时，始终按文字搜索。
- **未生效的条件：** 取值不能识别的条件，以及创建日期、拍摄日期、作者、内容等不支持的条件不影响其余结果，显示方式见[状态](#状态)。
- 通过语法输入的条件与“范围与条件”中的选项同时生效，不改变选项的显示。
- 命令与设置以输入的全部文字匹配，不解析搜索语法。

## 拼音搜索 `search-pinyin`

输入文字后显示搜索结果。按 Ctrl K 或点击侧栏的“搜索”打开指令栏，输入内容且首个结果为文件或文件夹时出现。

- 原型：[中文](../prototypes/search-pinyin.html)、[英文](../prototypes/en/search-pinyin.html)、[1280 × 720](../prototypes/1280x720/search-pinyin.html)
- 参考截图：[浅色](../screenshots/search-pinyin.webp)、[深色](../screenshots/search-pinyin-dark.webp)
- 功能清单：10.1 至 10.7、10.9 至 10.12、10.17；负责模块：H、D

### 结构

| 区域 | 位置与尺寸 | 内容 |
|---|---|---|
| 筛选条件 | 280, 152，高 28 | “全部位置” `folder-simple`、“类型” `file`、“修改日期” `calendar-blank`、“标签” `tag`，图标 15，末尾为 11 px `caret-down` |
| 结果行 | 270, 233，492 × 52 | 文件图标 28；图片为 26 × 26 缩略图，`radius-key`，0.5 px `paper-ring`。右侧为修改日期，12 / 20 / 400 |
| 在标签页中显示 | 列表最后，492 × 40 | `arrow-square-out` 17 和“在标签页中显示全部结果”（`search.openAsTab`），14 / 20 / 500，与前一行间隔 6。原型未显示该行 |
| 预览底 | 773, 195，407 × 262 | `surface-well`。文档显示首页，宽 268，水平居中，距顶部 26，上方圆角 6，`shadow-paper`，下方裁切 |
| 文件名 | 795, 475，行高 26 | 18 / 26 / 600，信息区内边距为上 18、左右 22、下 16，各项间距 14 |
| 拼音对照 | 795, 515，高 48 | 每字宽 40，间距 2。上为拼音，12 / 20 `text-tertiary`，匹配的字母为 600 `match-text`；下为汉字，18 / 26 / 600。右侧间隔 14 为匹配方式，13 / 20 `text-secondary` |
| 属性 | 795, 577，行高 20 | 3 行，行间距 9，13 px。名称宽 64 `text-tertiary`，间距 12，值为 `text-primary` |

### 数据

- 结果依次分为“最佳匹配”（`search.groupBest`，仅 1 项）、“拼音匹配”（`search.groupPinyin`）、“原文与模糊匹配”（`search.groupFuzzy`，包括单词首字母匹配与近似匹配）和“文件内容匹配”（`search.groupContent`，只在搜索文件内容时显示），组内按匹配程度排列，指令栏中不提供其他排序方式。没有结果的分组不显示。匹配的命令与设置位于文件分组之后，标题为 `palette.groupCommands` 和 `palette.groupSettings`。
- 名称中的匹配文字分段标出。例如输入“xmjh”时，“厦门集美海湾.jpg”标出“厦门集”和“海”。
- 第二行为所在位置。文件内容匹配的第二行为匹配段落，单行，匹配文字居于可见范围，右侧以 `preview.page` 代替日期。
- 拼音对照只显示匹配的文字，拼音带声调。匹配文字超过 6 个时自动换行，匹配方式移至对照下方。
- 匹配方式由 `MatchMethod` 决定，只有前四种显示拼音对照：

| 匹配方式 | `MatchMethod` | 适用情况 |
|---|---|---|
| “拼音首字母匹配”（`search.matchInitials`） | `PinyinInitials` | 输入内容为拼音首字母 |
| “全拼匹配”（`search.matchFullPinyin`） | `PinyinFull` | 输入内容为完整拼音 |
| “全拼与首字母混合匹配”（`search.matchMixed`） | `PinyinMixed` | 同时包含完整拼音与首字母 |
| “模糊音匹配”（`search.matchFuzzySound`） | `SimilarSound` | 设置中已启用的模糊音，或同音字 |
| “单词首字母匹配”（`search.matchWordInitials`） | `WordInitials` | 英文单词的首字母，例如以“gfs”匹配“GoodFilesSetup” |
| “近似匹配”（`search.matchFuzzy`） | `Fuzzy` | 输入有误、有遗漏，或分隔符号不同 |
| “原文匹配”（`search.matchExact`） | `Exact`、`Prefix`、`Substring` | 与名称中的文字相同，不区分简体与繁体 |
| “文件内容匹配”（`search.matchContent`） | `Content` | 匹配位于文件内容中 |

- 属性依次为“位置”（`palette.detailLocation`）、“修改日期”（`palette.detailModified`，含时间）、“大小”（`palette.detailSize`）。文件夹以 `palette.detailContents` 代替大小，值为 `common.itemCountSize`。
- 页脚左侧为“7 项结果”（`search.resultCount`），数量为全部匹配项，不含“在标签页中显示全部结果”。未全部显示时的文字见[共同规则](#状态)。
- 有匹配的文件或文件夹时，列表最后始终为“在标签页中显示全部结果”，随列表滚动。

### 状态

- 预览随当前结果更新，时间规则与[预览面板](../components.md#10-预览面板)相同。图片在预览底内按比例居中；没有预览程序的文件显示 96 px 文件图标；文件夹显示大文件夹，见[移动到文件夹](#移动到文件夹-palette-move)。
- 文件已移动或删除时，执行后显示错误通知，并从结果中移除该项。

### 操作

- 页脚依次为“选择”（`palette.keySelect`，↑ ↓）、“预览”（`palette.keyPreview`，空格键）、“打开所在位置”（`search.openLocation`，Ctrl Enter）、“打开”（`palette.keyOpen`，Enter）。当前行为“在标签页中显示全部结果”时，只显示“选择”和“打开”。
- Enter 使用默认应用打开文件，或在当前标签页中打开文件夹。Ctrl Enter 打开所在文件夹并选中该项。
- 选中“在标签页中显示全部结果”后按 Enter，或随时按 Ctrl Shift Enter，在[结果标签页](#结果标签页)中显示全部结果，并关闭指令栏。
- Ctrl Shift F 打开指令栏并只搜索文件内容，“搜索文件内容”（`search.searchContents`）以标签显示在输入内容之前，标签样式见[移动到文件夹](#移动到文件夹-palette-move)，占位文字为“输入要查找的文字”（`search.contentsPlaceholder`）。指令栏已打开时保留输入内容；输入内容用于查找该命令本身时除外，此时清空输入。搜索记录的说明改为“在文件内容中搜索此文字。”（`search.contentsHistoryDescription`）。输入为空时按 Backspace 移除标签，恢复为搜索名称。

### 窗口尺寸与语言

- 1280 × 720：行高 48，预览底高 196，文件名位于 y 373，对照位于 y 413，属性自 y 475 起。列表超出时滚动。
- 英文界面仍显示拼音对照。

## 结果标签页

以新标签页显示全部搜索结果，也用于打开智能文件夹。没有单独的原型，结构、尺寸、状态与操作同 [AI 搜索](ai.md#ai-搜索-ai-search)，以下各项除外。

- 功能清单：10.10、10.12、10.13；负责模块：H、D

| 项目 | 搜索结果 | 智能文件夹 |
|---|---|---|
| 打开方式 | 指令栏中的“在标签页中显示全部结果”（`search.openAsTab`） | 侧栏“智能文件夹”（`nav.smartFolders`）分组，或在指令栏中按名称打开 |
| 标签页名称与标题 | ““画册”的搜索结果”（`search.resultsTitle`） | 智能文件夹的名称 |
| 标签页与类别的图标 | `magnifying-glass` | `folder-simple-star` |
| 路径栏与类别 | “搜索结果”（`ai.searchResults`） | “智能文件夹”（`nav.smartFolders`） |
| 侧栏的选中项 | 无 | 该智能文件夹。未固定到侧栏时，无选中项 |
| “保存为智能文件夹…” | 可用，保存后不可用，更改条件后恢复 | 不可用，更改条件后恢复，保存为新的智能文件夹 |

### 数据

- 条件依次为搜索内容（`magnifying-glass`）、范围（`folder-simple`）、类型（`file`）、修改日期（`calendar-blank`）和标签（`tag`），只列出已设置的条件，选项见[共同规则](#指令栏的共同规则)。
- 结果包括文件和文件夹，不含命令与设置，不分组。摘要行左侧为 `search.resultCount`。
- 结果行的名称以 `match` 标出匹配文字。文件内容匹配时，匹配说明为匹配段落；其他匹配方式不显示该行，名称与位置在行内垂直居中。
- 预览面板的内容与文件区域相同，不显示“匹配依据”及其上方的分隔线。
- 结果默认按相关程度排列，排序按钮与菜单同 AI 搜索。没有搜索内容、只有其他条件时，“相关程度”不可用，默认按修改日期降序排列。

### 状态与操作

- 更改搜索内容后，搜索结果的标题随之更改；智能文件夹的标题不变。
- 打开智能文件夹时重新搜索，相对日期按当日计算。更改条件不影响已保存的智能文件夹。
- 按 F5 重新搜索。横幅的内容与[指令栏的共同规则](#指令栏的共同规则)相同，位于条件下方，宽度与内容列相同。
- 没有结果时，条件、横幅与摘要行保持显示，其下显示 `search.emptyTitle`；没有搜索内容时显示 `state.filterEmpty.title`。搜索提前中止且没有结果时，不显示横幅，摘要行不显示数量，其下显示 `search.failedTitle`、`search.failedDescription` 和“重试”（`common.retry`），样式见[搜索失败](#无搜索结果-search-empty)。均不显示预览面板。

## 指令栏 `palette`

打开指令栏且尚未输入内容时显示。

- 原型：[中文](../prototypes/palette.html)、[英文](../prototypes/en/palette.html)、[1280 × 720](../prototypes/1280x720/palette.html)
- 参考截图：[浅色](../screenshots/palette.webp)、[深色](../screenshots/palette-dark.webp)
- 功能清单：10.1、10.14、10.18、10.19；负责模块：H、D

### 结构

| 区域 | 位置与尺寸 | 内容 |
|---|---|---|
| 输入 | 312, 111 | 光标 2 × 22，其后为占位文字“搜索文件、执行命令，或描述需要完成的操作”（`palette.placeholder`），18 / 20 / 400 `text-tertiary`。AI 功能关闭时，占位文字为“搜索文件、命令和设置”（`palette.placeholderBasic`） |
| 所选项目 | 280, 152，141.5 × 28 | “画册版式 V3.pdf” |
| 命令行 | 270, 233，492 × 40 | 图标 18，名称，右侧为快捷键[键帽](../components.md#20-键帽) |
| 文件行 | 270, 431，492 × 40 | 单行。文件与文件夹图标 22，名称，右侧为修改日期 |
| 命令说明 | 797, 217，宽 359 | 预览区内边距为 22、24。命令名称 18 / 26 / 600，间隔 4 为说明，14 / 22 `text-secondary` |
| 最近使用的目标 | 797, 322 | 位于 1 px `line` 之后，分隔线上间距 18、下间距 12。标题 12 / 20 `text-tertiary`，其下每行高 44，文件夹图标 24，名称 14 / 20 / 500，位置 12 / 20 `text-tertiary` |

### 数据

- “所选项目的常用操作”（`palette.groupSuggested`）为 4 项：“移动到…”（`menu.context.moveTo`，`folder-simple`）、“重命名”（`menu.context.rename`，`cursor-text`）、“复制路径”（`menu.context.copyPath`，`copy`）、“生成摘要”（`ai.summarize`，`sparkle`）。没有快捷键的 AI 命令，右侧显示“AI”（`palette.aiTag`），12 px `text-tertiary`。
- 选中多项时，“重命名”改为 `menu.context.batchRename`。所选项目不是文档，或 AI 功能关闭时，不显示“生成摘要”。
- “最近打开”（`palette.groupRecent`）为最近打开的 3 个文件或文件夹，按打开时间从晚到早排列。右侧为修改日期，含时间，使用 `format.todayAt`、`format.yesterdayAt`。没有记录时不显示该分组。
- “转到”（`palette.groupGoTo`）为“设置”（`nav.settings`，`gear-six`）和“键盘快捷键”（`shortcuts.title`，`keyboard`）。
- 没有所选项目时，范围与条件行显示筛选条件，首个分组改为“搜索记录”（`search.history`），最多 5 项，图标为 `clock-counter-clockwise`，标题右侧为 `search.clearHistory`。当前行或悬停行的右侧为 28 px `x` 按钮，工具提示为 `search.removeFromHistory`。没有记录或已关闭搜索记录时，不显示该分组。
- “最近使用的目标”（`palette.recentDestinations`）最多 3 项，没有记录时隐藏分隔线与该部分。

### 状态

- 预览区随当前行改变。搜索记录显示该内容与说明“以此内容搜索文件、命令和设置。”（`palette.historyDescription`）。“移动到…”和“复制到…”显示说明（`palette.moveDescription`、`palette.copyDescription`）与最近使用的目标；其他命令只显示名称与说明；文件和文件夹与[拼音搜索](#拼音搜索-search-pinyin)相同，不显示拼音对照和匹配方式。
- 页脚左侧为 15 px `info` 和“输入内容即可同时搜索文件、命令和设置”（`palette.hintType`），间距 7。占位文字为 `palette.placeholderBasic` 时，两处文字含义相同，页脚左侧不显示内容。

### 操作

- 页脚依次为“选择”（`palette.keySelect`，↑ ↓）、“更改对象”（`palette.keyChangeTarget`，Tab）、“执行”（`palette.keyRun`，Enter）。没有所选项目时不显示“更改对象”。当前行为文件或文件夹时，“执行”改为“打开所在位置”（`search.openLocation`，Ctrl Enter）和“打开”（`palette.keyOpen`，Enter）；当前行为搜索记录时，改为“搜索”（`palette.keySearch`，Enter）。
- 执行“移动到…”进入[移动到文件夹](#移动到文件夹-palette-move)。点击最近使用的目标，直接移动到该文件夹。
- 选择搜索记录后按 Enter，以该内容搜索，指令栏不关闭。
- 显示快捷键的命令，在指令栏打开时按其快捷键同样执行。[指令栏的按键](../keyboard.md#指令栏与搜索)始终作用于指令栏。Ctrl A、Ctrl C、Ctrl X、Ctrl V、Ctrl Z、Ctrl Y，以及其余不含 Ctrl 和 Alt 的按键（例如 Delete、Shift Delete、Shift Insert），始终作用于输入框，功能键除外。命令有多个快捷键时，不属于上述按键的组合均有效，并显示其中首个，例如“移到回收站”显示 Ctrl D；没有这样的组合时，不显示快捷键，仍可选择后执行。

### 窗口尺寸与语言

- 1280 × 720：行高仍为 40，末行超出列表高度，通过滚动显示。
- 英文界面的说明最多两行。

## 以拼音执行命令 `palette-command`

输入文字且首个结果为命令时显示。命令支持与文件相同的拼音匹配。

- 原型：[中文](../prototypes/palette-command.html)、[英文](../prototypes/en/palette-command.html)、[1280 × 720](../prototypes/1280x720/palette-command.html)
- 参考截图：[浅色](../screenshots/palette-command.webp)、[深色](../screenshots/palette-command-dark.webp)
- 功能清单：10.1、10.3、10.6、10.19、11.6、11.10；负责模块：H、K

### 结构

| 区域 | 位置与尺寸 | 内容 |
|---|---|---|
| 命令行 | 270, 233，492 × 52 | 图标 18，名称，第二行为来源，右侧为键帽 |
| 文件行 | 270, 427，492 × 52 | 文件与文件夹图标 28，第二行为位置，右侧为修改日期 |
| 处理对象 | 773, 195，407 × 126 | `surface-well`，内边距为上 20、左右 22、下 18，间距 14。缩略图 132 × 88，圆角 4，`shadow-paper`；文件名 14 / 20 / 600；页数与大小 12 / 20 `text-secondary`；处理位置为 15 px `shield-check` 和文字，12 / 20 `success`，间距 6 |
| 摘要 | 795, 341，宽 363 | 内边距为 20、22，间距 14。标题“摘要”（`ai.summary`）15 / 20 / 600；概述 13 / 22；要点每行左侧为文字，右侧为页码 |
| 页码 | 右对齐至 1158，高 22 | `surface-well` 底，`text-secondary`，12 / 22 / 400，样式见[标签](../components.md#17-标签) |
| 摘要的操作 | 795, 633，高 32 | “复制”（`common.copy`，`copy`）、“写入备注”（`ai.addToNotes`，`note-pencil`），[次要按钮](../components.md#2-按钮)，图标 15，间距 8，固定于底部 |

### 数据

- 分组依次为“命令”（`palette.groupCommands`）、“设置”（`palette.groupSettings`）、“文件”（`palette.groupFiles`）。文件与文件夹同在“文件”分组中。
- 来源为“AI，本地模型”（`palette.sourceAiLocal`）、`palette.sourceAiCloud`、“系统”（`palette.sourceSystem`）或“导航”（`palette.sourceNavigation`）。
- 图中的命令为“生成摘要”（`ai.summarize`，`sparkle`）、“在文件资源管理器中打开”（`palette.commandOpenInExplorer`，`app-window`）和“转到主页”（`palette.commandGoHome`，`house`，Alt Home）。
- 命令有快捷键时显示快捷键；没有快捷键时，仅当前行显示 Enter。
- 页数与大小使用 `preview.pagesAndSize`，没有页数的文件只显示大小。处理位置为“在本机处理”（`ai.processedLocally`）或 `ai.processedInCloud`，后者使用 `cloud` 图标与 `text-secondary`。
- 页码使用 `preview.page` 或 `preview.pageRange`。没有分页的文件不显示页码。
- 选中多个文件时，不显示“生成摘要”。

### 状态

- 选中“生成摘要”但尚未执行时，只显示处理对象。按 Enter 后开始读取文件，需要授权时先显示[读取权限](ai.md#读取权限)对话框。“文件内容”设为“不允许”时，该命令显示但不可用。
- 生成期间，标题处显示 14 px 进度环和 `ai.generating`，其下为 3 行占位；文字陆续显示，Esc 停止。完成后显示操作按钮，再次按 Enter 不重复执行。只处理了部分内容时的提示见[其他 AI 命令](ai.md#共同行为)。
- 生成失败时，在摘要处显示错误说明与操作，内容见 [AI 页面的共同规则](ai.md#ai-页面的共同规则)。
- 翻译文档、提取表格、建议名称等命令使用相同的版式，结果见[其他 AI 命令](ai.md#其他-ai-命令)。
- 当前行为其他命令、文件或文件夹时，预览区与[指令栏](#指令栏-palette)相同。

### 操作

- 页脚左侧为 `search.resultCount`，右侧与[指令栏](#指令栏-palette)相同。有匹配的文件或文件夹时，列表最后同样显示[在标签页中显示全部结果](#拼音搜索-search-pinyin)。
- 执行“生成摘要”后指令栏保持打开，其他命令执行后关闭。
- “复制”将概述与要点复制为纯文本，并显示 `toast.textCopied`。“写入备注”追加到该文件的备注末尾，保留原有内容，并显示 `toast.notesSaved`。
- 点击页码，在快速预览中打开对应页面。摘要生成后，在输入框中按 Shift Tab 移至“写入备注”，再以方向键移至“复制”和各页码，按键规则见[共同规则](#指令栏的共同规则)。

### 窗口尺寸与语言

- 1280 × 720：命令行与文件行高 48，首个命令行位于 y 197，首个文件行位于 y 379；处理对象高 126；操作按钮位于 y 567。
- 英文概述与要点按内容换行，页码与首行对齐。摘要超出高度时在内部滚动。
- 指令栏不显示预览时，摘要占用结果列表的位置，Esc 返回列表。

## 移动到文件夹 `palette-move`

选择移动或复制的目标文件夹。选中项目后按 Ctrl Shift M、Ctrl Shift D，或执行“移动到…”“复制到…”时显示。

- 原型：[中文](../prototypes/palette-move.html)、[英文](../prototypes/en/palette-move.html)、[1280 × 720](../prototypes/1280x720/palette-move.html)
- 参考截图：[浅色](../screenshots/palette-move.webp)、[深色](../screenshots/palette-move-dark.webp)
- 功能清单：5.4、10.3、10.6；负责模块：H、C

### 结构

| 区域 | 位置与尺寸 | 内容 |
|---|---|---|
| 命令标签 | 312, 106，87 × 32 | `action` 底，`action-text` 文字，`radius-control`，左右内边距 11，间距 7。`folder-simple` 16 和“移动到”（`palette.modeMove`），14 / 20 / 500；复制时为 `copy-simple` 和 `palette.modeCopy`。间隔 10 为输入内容 |
| 所选项目 | 280, 152，141.5 × 28 | 始终显示 |
| 文件夹行 | 270, 233，492 × 56 | 文件夹图标 28，名称，第二行为位置，右侧为“12 项”（`common.itemCountShort`） |
| 新建文件夹 | 270, 495，492 × 56 | `folder-plus` 19，“新建文件夹“bssj””（`palette.newFolder`），第二行为“在“秋季画册项目”中创建”（`palette.newFolderIn`） |
| 预览底 | 773, 195，407 × 218 | `surface-well`，居中显示 230 × 150 的[大文件夹](../foundations.md#大文件夹图库主页列表顶部) |
| 信息 | 795, 433，宽 363 | 内边距为上 20、左右 22、下 16，间距 14。依次为文件夹名称、拼音对照、属性，样式与[拼音搜索](#拼音搜索-search-pinyin)相同 |
| 同名检查 | 795, 627 | `check-circle` 16 和“目标位置没有同名文件”（`palette.noConflict`），13 / 20 `success`，间距 7 |

### 数据

- 分组依次为“文件夹”（`palette.groupFolders`）和“其他”（`palette.groupOther`）。同名文件夹以第二行的位置区分。
- 输入为空时只显示“最近使用的目标”（`palette.recentDestinations`），最多 8 项，不显示“新建文件夹”。
- 不列出：所选文件夹自身及其子文件夹、回收站、只读位置。移动时另不列出所选项目当前所在的文件夹。
- 新建文件夹的名称为输入内容，创建在当前文件夹中。当前文件夹已有同名文件夹，或名称无效时，不显示该行。
- 属性依次为“位置”（`palette.detailLocation`）、“内容”（`palette.detailContents`，值为 `common.itemCountSize`）、“移动后”（`palette.detailResult`，复制时为 `palette.detailResultCopy`）。“移动后”的值为目标文件夹与文件名；选中多项时，文件名改为 `common.itemCount`。
- 页脚左侧为 `common.folderCount`，数量为全部匹配的文件夹，不含“新建文件夹”。匹配的文件夹超过 40 个时，改为 `search.resultCountListed`。

### 状态

- 目标位置有同名文件时，同名检查改为 `warning-circle` 和 `palette.conflictCount`，颜色为 `tag-amber`。仍允许执行，执行后关闭指令栏，并在开始传输前显示[同名文件](operations.md#同名文件-conflict)对话框。开始传输后发现的同名文件，按[拖放的结束规则](../interaction.md#结束)处理。
- 目标位置尚未读取完成时，内容与同名检查显示占位。网络位置脱机时，该行文字为 `text-tertiary`，不能执行。
- 当前行为“新建文件夹”时，预览底显示空文件夹，信息区只显示名称、位置和“移动后”。

### 操作

- 页脚依次为“选择”（`palette.keySelect`，↑ ↓）、“更改对象”（`palette.keyChangeTarget`，Tab）、“复制到此处”（`palette.keyCopyHere`，Ctrl Enter）、“移动到此处”（`palette.keyMoveHere`，Enter）。复制时，Enter 为“复制到此处”，不显示 Ctrl Enter 一组。
- 更改对象的过程见[共同规则](#指令栏的共同规则)。
- 输入为空时按 Backspace 移除命令标签，返回[指令栏](#指令栏-palette)。
- 执行后关闭指令栏，停留在原文件夹，显示含撤销的 `toast.movedOne`、`toast.moved`、`toast.copiedOne` 或 `toast.copied`。
- 选择“新建文件夹”时，创建文件夹与移动作为一次操作，一并撤销。

### 窗口尺寸与语言

- 1280 × 720：文件夹行高仍为 56，首行位于 y 197；预览底高 218；同名检查位于 y 591。
- 英文命令标签宽 98.8。

## 筛选当前文件夹 `folder-filter`

文件区域获得焦点后直接输入文字时显示。筛选规则与按键见[直接输入以筛选](../interaction.md#2-直接输入以筛选)，页面其余部分与[列表](../prototypes/browse-list.html)相同。

- 原型：[中文](../prototypes/folder-filter.html)、[英文](../prototypes/en/folder-filter.html)、[1280 × 720](../prototypes/1280x720/folder-filter.html)
- 参考截图：[浅色](../screenshots/folder-filter.webp)、[深色](../screenshots/folder-filter-dark.webp)
- 功能清单：10.2 至 10.6、10.8；负责模块：A、H、B、D

### 结构

| 区域 | 位置与尺寸 | 内容 |
|---|---|---|
| 文件夹卡片 | 300, 246，每行 4 个 | 没有匹配的卡片为 0.45 不透明度，位置不变 |
| 列表表头 | 300, 404，高 36 | “文件，10 项”（`list.filesHeading`），数量为筛选前的总数 |
| 匹配行 | 290, 440，736 × 40 | 排在最前，匹配文字使用 `match` 底和 `match-text` 文字 |
| 其余行 | 自 y 520 起 | 整行为 0.45 不透明度，包括标签、日期与大小 |
| 操作栏 | 358, 842，600 × 46 | 左内边距 16，右内边距 14，间距 10，水平中心与内容列一致。外观见[底部操作栏](../components.md#12-底部操作栏) |
| 预览面板 | 1044, 56，384 × 832 | 显示选中的匹配项。图中为 PSD 图像，属性后为 1 px `line`，其后为图层 |

操作栏自左向右为：`funnel-simple` 17，输入内容 15 / 20 / 500（`text-size-heading`），2 × 18 光标，“2 项匹配”（`filter.matchCount`，13 / 20 `text-tertiary`）；右侧为 Ctrl Enter 与“搜索全部位置”（`filter.searchAllLocations`）、Esc 与“清除”（`filter.clear`），文字 12 px `text-tertiary`，两组间距 16。

### 数据

- 预览面板的属性依次为标签（`preview.tags`）、类型（`preview.type`）、尺寸（`preview.dimensions`）、大小（`preview.size`）、修改日期（`preview.modified`）、位置（`preview.location`）。没有标签时不显示标签行，图中的文件没有标签。没有备注时不显示备注。
- 图层标题为“图层，18 个”（`preview.layers`），13 / 20 `text-tertiary`。图层标签高 28，圆角 7，`surface-well` 底，左右内边距 10，标签间距 8；图标 14，文字图层为 `text-t`，图片图层为 `image`，形状图层为 `square`。最多显示一行，其余不显示。
- 筛选文字过长时，输入内容向左滚动，光标保持可见；匹配数量与右侧按键不移位。

### 状态

- 首个匹配项自动选中，底色为 `surface-selected`，匹配文字的高亮保持不变，扩展名、日期与大小改为 `text-secondary`。
- 没有匹配项时，匹配数量为 0，全部行与卡片为 0.45 不透明度，预览面板显示当前文件夹的信息。
- 结果变化后以 `aria.live.filterResults` 播报，清除后以 `aria.live.filterCleared` 播报。
- 已启用视图栏的筛选条件时，两者同时生效，表头数量为条件筛选后的数量。

### 操作

- 点击“搜索全部位置”与 Ctrl Enter 相同：以当前文字打开[拼音搜索](#拼音搜索-search-pinyin)，范围为全部位置。
- 点击操作栏的空白处，光标移至文字末尾，不改变选择。
- 筛选文字与文件共用一个焦点位置，Tab 移至下一个区域，筛选保持不变。

### 窗口尺寸与语言

- 1280 × 720：操作栏位于 282, 662，尺寸不变；列表行高 36，首行位于 y 355.5。
- 内容宽度小于 600 时，操作栏的收缩规则见[浮层尺寸](../layout.md#6-浮层尺寸)。先隐藏键帽，再依次隐藏“清除”和“搜索全部位置”，匹配数量始终显示。
- 英文界面的操作栏宽度不变。

## 无搜索结果 `search-empty`

搜索完成且没有任何匹配的文件、文件夹、命令和设置时显示。搜索尚未完成时不显示。

- 原型：[中文](../prototypes/search-empty.html)、[英文](../prototypes/en/search-empty.html)、[1280 × 720](../prototypes/1280x720/search-empty.html)
- 参考截图：[浅色](../screenshots/search-empty.webp)、[深色](../screenshots/search-empty-dark.webp)
- 功能清单：10.7、10.9、10.15、11.7；负责模块：H

### 结构

不分左右两栏，内容在对话框内水平居中。

| 区域 | 位置与尺寸 | 内容 |
|---|---|---|
| 范围 | 280, 152，136 × 28 | 已选中，`folder-simple` 与文件夹名称，末尾为 11 px `x`，点击区域 24 × 28。其后为“类型”“修改日期”“标签” |
| 图标 | 688, 247，64 × 64 | 圆角 20，`surface-selected` 底，`magnifying-glass` 28 `text-secondary`。上边距 52 |
| 标题 | y 329 | “没有与“htzx”匹配的项目”（`search.emptyTitle`），18 / 26 / 600，上间距 18 |
| 说明 | y 359 | “搜索范围为“秋季画册项目”及其子文件夹。”（`search.emptyScope`），14 px `text-secondary`，上间距 4 |
| 操作项 | 480, 407，480 × 56 | 3 项，间距 10，首项上间距 28。`radius-preview`，1 px `ring`，左右内边距 14，间距 14。图标 20 `text-secondary`，名称 14 / 20 / 500，说明 12 / 20 `text-tertiary`，右侧为键帽 |
| 页脚 | 260, 685，920 × 47 | 左侧为“0 项结果”（`search.resultCount`），右侧为 Esc 与“清除”（`common.clear`） |

### 数据

| 操作项 | 图标 | 名称与说明 | 按键 |
|---|---|---|---|
| 搜索全部位置 | `globe-hemisphere-east` | `search.searchAll`、`search.searchAllDescription` | Ctrl Enter |
| 搜索文件内容 | `file-magnifying-glass` | `search.searchContents`、`search.searchContentsDescription` | Ctrl Shift F |
| 使用 AI 查找 | `sparkle` | `search.searchAi`、`search.searchAiDescription` | Ctrl J |

- 标题中的输入内容超过 24 个字符时，在末尾截断。
- 存在应以[横幅](#横幅)显示的情况时，说明优先显示横幅的内容，不再显示搜索范围。横幅有操作时，该操作作为首个操作项，图标与横幅相同，颜色为 `text-secondary`，只有名称，在行内垂直居中，没有键帽。位置未编入索引时除外，说明仍为搜索范围，也不列出“编入索引”。
- 范围为全部位置时，搜索范围的说明为 `search.emptyScopeAll`，不显示“搜索全部位置”，Ctrl Enter 不执行操作。
- 已搜索文件内容时，不显示“搜索文件内容”。AI 功能关闭时，不显示“使用 AI 查找”。

### 状态

- 操作项悬停为 `surface-hover`，当前项为 `surface-selected`，描边不变。显示时没有当前项。操作项列表的无障碍名称为 `aria.searchActions`。
- **搜索失败：** 搜索提前中止，并且没有任何匹配项时，沿用本页图标、标题与说明的位置和样式，图标改为 28 px `warning-circle`，颜色仍为 `text-secondary`。标题为“搜索未完成”（`search.failedTitle`），说明为“暂时无法读取搜索结果，请重试。”（`search.failedDescription`），操作项改为居中的“重试”次要按钮（`common.retry`），高 32，上间距 28。页脚左侧不显示数量，右侧为 Enter 与“重试”、Esc 与“清除”。在输入框中按 Enter 执行“重试”，焦点保持在输入框；Ctrl Enter、Ctrl Shift F、Ctrl J 不执行操作。已有部分匹配项时，以列表与[横幅](#横幅)显示。
- 继续输入并得到结果后，立即改为结果列表，对话框尺寸不变。

### 操作

- 焦点保持在输入框。↓ 选中首个操作项，↑ ↓ 在操作项之间循环，Enter 执行当前项。没有当前项时，Enter 不执行操作。
- Esc 清除输入，再次按下时关闭指令栏。
- “搜索全部位置”将范围改为全部位置，保留输入内容与其他条件。“搜索文件内容”保留输入内容、范围与条件。
- “使用 AI 查找”以输入内容作为描述，打开 [AI 搜索](ai.md#ai-搜索-ai-search)。在本页中，Ctrl J 直接执行该项，不打开“AI 操作”菜单。“文件名和属性”设为“不允许”时，该项不可用，表现见[读取权限](ai.md#读取权限)。
- 移除范围或其他条件后，立即重新搜索。

### 窗口尺寸与语言

- 1280 × 720：图标位于 608, 211，首个操作项位于 400, 371，尺寸与间距不变。有 4 个操作项时，图标的上边距由 52 改为 32，其后内容相应上移。
- 指令栏高度小于 600 时，不显示图标，标题的上边距为 20，首项上间距为 12，操作项在标题与说明下方独立滚动，未滚动到末尾时底部显示 24 px 渐隐，↑ ↓ 选中的操作项始终完整可见。搜索失败时同样不显示图标，标题的上边距为 20。
- 英文界面的操作项尺寸不变，名称与说明各为一行，在末尾截断。
