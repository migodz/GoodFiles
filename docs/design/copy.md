# 文案与国际化

界面文案以 [copy/zh-CN.json](copy/zh-CN.json) 和 [copy/en.json](copy/en.json) 为准。两个文件键名相同、顺序相同，采用 ICU MessageFormat。界面中出现的每个字符串都应从目录读取，不在代码中书写文案。

应用中的文案按功能分为多个文件，保存在各功能目录的 `messages/` 下。实现某一功能时，从本目录取用对应条目，键名按该功能的命名空间调整，文字保持一致。目录中没有的文案，按第 1 节的规则撰写，并补充到本目录。

原型中的文件名、文件夹名、标签名、人名和文档正文是示例内容，不在目录中。`components.html` 中的分组标题（按钮、控件、列表行状态等）是标注，同样不在目录中。

## 1. 写作规则

### 中文

- 使用书面软件用语，简洁、准确，不使用口语、语气词、感叹号和营销用语。
- 按钮与菜单项用动词或动宾短语，不加句号。需要进一步输入或选择的操作以“…”结尾，立即执行的操作不加。
- 说明文字与错误信息为完整句子时加句号。单句通知（例如“路径已复制”）不加句号；通知包含两个及以上句子时，每句均加句号。
- 错误信息依次说明原因和下一步，不超过两个短句。不使用“出错了”“哎呀”“抱歉”。
- “请”仅用于需要用户执行的步骤。“您”仅在必须指明用户时使用。
- 使用全角标点和“ ”引号，名称加引号。中文与拉丁字母、数字之间保留一个半角空格。
- 数量写法为“{count} 个项目”“{count} 张图片”。空间不足时写“{count} 项”“{count} 张”。

### 英文

- 句首字母大写（sentence case），美式拼写，不使用感叹号。
- 使用 can’t、don’t、isn’t 等缩写形式和弯引号、弯撇号。
- 名称加 “ ”，省略号用单个字符 …。
- 按钮用动词开头。说明文字为完整句子时加句号。
- 操作失败的通知采用 `Can’t {动词} “{name}”. {原因}` 结构。
- Pinyin、Recycle Bin、File Explorer、Windows 及产品名按专有名称大写。

### 对照

| 场景 | 采用 | 不采用 |
|---|---|---|
| 移动完成 | 已将 3 个项目移到“版式设计”<br>Moved 3 items to “Layouts” | 搞定！文件已经移动成功啦<br>Success! Your files were moved |
| 文件占用 | “印刷预算.xlsx”正在使用，无法移动<br>Can’t move “Print budget.xlsx”. It’s in use. | 操作失败<br>Error: operation failed |
| 名称无效 | 名称不能包含下列字符：\ / : * ? " < > \|<br>A name can’t contain any of these characters: \ / : * ? " < > \| | 您输入的名称有误，请重新输入哦<br>Invalid name |
| 永久删除 | 标题“永久删除 3 个项目？”，按钮“永久删除”<br>Permanently delete 3 items? / Delete permanently | 标题“提示”，按钮“确定”<br>Are you sure? / Yes |
| 空文件夹 | 将文件拖放到此处，或新建项目。<br>Drag files here or create a new item. | 这里空空如也，快来添加文件吧<br>Nothing to see here |
| 设置说明 | 比对源文件与目标文件的内容，所需时间会增加。<br>Compares the copy with the source. Takes longer. | 开启后，将为您提供更安心的复制体验<br>Enjoy safer copying |
| AI 更改 | 应用 10 项更改<br>Rename 10 files | 让 AI 帮您一键搞定<br>Let the magic happen |
| 需进一步操作 | 移动到…<br>Move to… | 移动到...<br>Move to |

## 2. 术语

| 中文 | English | 说明 |
|---|---|---|
| 项目 | item | 文件与文件夹的统称 |
| 文件 | file | 不含文件夹 |
| 文件夹 | folder | 不写“目录”。“目录”指文档大纲（Outline） |
| 标签页 | tab | 窗口顶部的页签，不写“选项卡” |
| 标签 | tag | 文件标签，不与“标签页”混用 |
| 侧栏 | sidebar | |
| 收藏 | Favorites | 侧栏分组。操作为“添加到收藏” |
| 位置 | location | 磁盘与网络位置的统称 |
| 磁盘 | drive | C:、D: 等 |
| 网络位置 | network location | |
| 主页 | Home | 应用首页 |
| 最近使用 | Recent | |
| 常用文件夹 | frequent folders | 主页中的分区，先显示收藏的文件夹，再按使用频率补足 |
| 智能文件夹 | smart folder | 保存的搜索条件 |
| 回收站 | Recycle Bin | |
| 传输 | transfer | 复制、移动、压缩、解压任务的统称 |
| 列表 | List | 视图 |
| 图库 | Gallery | 视图 |
| 分栏 | Columns | 视图。列表中的列写“列”（column） |
| 时间线 | Timeline | 视图 |
| 等高、瀑布流、网格 | Rows, Masonry, Grid | 图片排列方式 |
| 双窗格 | split view | 每一侧写“窗格”（pane） |
| 密度 | density | 舒适、标准、紧凑：Comfortable, Standard, Compact |
| 预览 | preview | 面板写“预览”，不写“预览窗格” |
| 属性 | properties | |
| 备注 | notes | 用户填写的说明 |
| 指令栏 | command bar | Ctrl K 打开。其中的条目写“命令”（command） |
| 筛选 | filter | 不写“过滤” |
| 排序、分组 | sort, group | |
| 升序、降序 | ascending, descending | |
| 索引 | index | 动词写“建立索引”“编入索引” |
| 全拼、首字母 | full Pinyin, initials | |
| 模糊音 | fuzzy Pinyin | z / zh 等发音近似项 |
| 多音字 | character with multiple readings | |
| 匹配 | match | |
| 新建 | New | 创建文件或文件夹 |
| 重命名 | rename | 多个文件写“批量重命名”（batch rename） |
| 移动到、复制到 | move to, copy to | 完成状态写“已将…移到…”“已将…复制到…” |
| 移到回收站 | move to Recycle Bin | 可还原 |
| 永久删除 | delete permanently | 不可还原 |
| 还原 | restore | 回收站项目、历史版本、原图 |
| 恢复默认 | restore defaults | 设置与快捷键 |
| 撤销、重做 | undo, redo | |
| 压缩、解压 | compress, extract | |
| 同名文件 | file with the same name | 不写“冲突文件” |
| 替换、保留两个文件、跳过 | replace, keep both files, skip | 同名文件的处理方式 |
| 校验 | verify | 校验值写 checksum |
| 脱机 | offline | 已脱机保存写 Available offline。不写“离线” |
| 读取、加载 | load | 文件夹和磁盘内容用“读取”，预览用“加载”。不用“载入” |
| 仅在线 | Online | 云端占位文件，完整提示见 `tooltip.onlineOnly` |
| 以管理员身份打开 | open as administrator | |
| 权限 | permission | |
| 本机 | this PC | GoodFiles 运行所在的设备。隐私说明可写“此设备”（this device） |
| AI 操作 | AI actions | |
| 生成摘要 | summarize | 结果写“摘要”（summary） |
| 整理 | organize | |
| 本地模型、云端模型 | local model, cloud model | |
| 服务商 | provider | 云端模型的提供方 |
| API 密钥 | API key | |
| MCP 服务 | MCP server | |
| 拍摄信息 | camera details | 不写 EXIF |
| 直方图 | histogram | |
| 精选 | pick | 图片筛选标记，区别于“收藏” |
| 关键画面 | key frames | |
| 转写文本 | transcript | |
| 工作表 | sheet | Excel 文件中的单张表 |
| 快捷键 | shortcut | 键盘。文件写“快捷方式”（shortcut） |
| 登录 | sign in | 不写 log in |

## 3. 消息与参数

1. 一句话对应一条消息。不拼接片段，不在代码中追加标点、量词或单位。
2. 英文的数量使用 `plural`，中文直接使用 `{count}`。`plural` 的数量参数传数值，不传字符串。
3. 直接引用的数值参数（如中文的 `{count}`）也要按区域设置加千位分隔符，与英文 `#` 的结果一致。部分 ICU 实现不自动处理，应在统一的格式化函数中完成。dpi、ISO、错误代码、年份等不加分隔符，传字符串。
4. 日期、时间、大小、速度、时长先按第 4 节格式化为字符串，再作为参数传入。
5. 中文消息在参数边界自动处理空格：参数与相邻文字一侧为汉字、另一侧为拉丁字母或数字，且模板中没有空格时，插入一个半角空格。只处理边界，不改动参数值。例：`{time}使用` 得到“5 分钟前使用”和“昨天 16:20 使用”。
6. 文件名、路径等用户内容按纯文本插入，不解析其中的标记或花括号。
7. 键名为点分路径，任何键都不是其他键的前缀，可展开为嵌套结构。

常用参数：

| 参数 | 内容 |
|---|---|
| `count` `total` `done` `failed` | 数值；`transfer.completedValue` 中为大小字符串 |
| `name` `folder` `location` `path` `drive` | 用户内容或位置名称 |
| `size` `free` `used` `needed` | 格式化后的大小 |
| `date` `time` | 格式化后的日期或时间。句中使用 `format.*Inline` |
| `percent` `speed` `duration` | 格式化后的字符串，含单位 |
| `shortcut` `keys` | 键名以半角空格连接，例如 Ctrl Z |
| `app` `provider` `version` `code` | 原样显示 |
| `characters` | 固定为 `\ / : * ? " < > \|` |

列表：`format.listMiddle` 连接中间项，`format.listEnd` 连接末两项。中文全部使用顿号，英文末项前使用 and，三项及以上不加末位逗号。多选时的“类型”，中文列出类型名称（PDF 文档、PSD 图像、PNG 图像），英文只列出大写扩展名（PDF, PSD and PNG）。

错误信息：`error.<名称>` 为正文，`error.<名称>Action` 为操作按钮。没有 Action 键时只显示关闭。通知中的占用提示使用 `error.moveInUse` 等短句，对话框与传输列表使用 `error.fileInUse`。

## 4. 日期、数字与大小

语言决定格式，不读取 Windows 区域设置。中文为 24 小时制，英文为 12 小时制。

| 内容 | 规则 | 中文 | English |
|---|---|---|---|
| 今天、昨天 | 词语加时间，用于列表与预览面板 | 今天 10:42 | Today, 10:42 AM |
| 句中的今天、昨天 | `format.todayAtInline` | 上次检查：今天 09:30 | Last checked today at 9:30 AM |
| 今年 | 月、日 | 12 月 28 日 | Dec 28 |
| 今年，含时间 | 月、日、时间 | 12 月 22 日 13:45 | Dec 22, 1:45 PM |
| 往年，列表 | 年、月、日 | 2025 年 9 月 3 日 | Sep 3, 2025 |
| 往年，指令栏结果 | 年、月 | 2025 年 9 月 | Sep 2025 |
| 完整日期 | 属性、同名文件、按日期分组的列表，以及预览面板中更早的日期 | 2026 年 12 月 28 日 18:30 | Dec 28, 2026, 6:30 PM |
| 时间线标题 | 年、月，英文月份不缩写 | 2026 年 12 月 | December 2026 |
| 时间线日期 | 日、星期 | 28 周一 | 28 Mon |
| 绝对日期（设置项） | 数字日期 | 2026/12/29 11:08 | 12/29/2026, 11:08 AM |
| 时间 | 中文小时补零，英文不补 | 09:14 | 9:14 AM |
| 相对时间 | 1 分钟内、1 小时内、当天；更早改用日期 | 刚刚、2 分钟前、3 小时前 | just now, 2 minutes ago, 3 hours ago |
| 媒体时长 | 分:秒；满 1 小时为 时:分:秒 | 3:42、1:02:05 | 3:42, 1:02:05 |
| 时长描述 | 满 1 小时省略秒 | 3 分 42 秒 | 3 min 42 sec |
| 剩余时间 | 不足 1 分钟用秒，不足 1 小时用分钟，向上取整 | 剩余约 11 分钟 | About 11 min left |
| 大小 | 见下 | 24.6 MB | 24.6 MB |
| 大小与字节数 | 仅属性 | 24.6 MB（25,794,304 字节） | 24.6 MB (25,794,304 bytes) |
| 已完成大小 | 英文单位相同时省略前一个单位 | 115 GB，共 186 GB | 115 of 186 GB |
| 速度 | 大小加 /s | 112 MB/s | 112 MB/s |
| 整数 | 每三位一个逗号 | 1,284,306 | 1,284,306 |
| 百分比 | 整数，无空格 | 62% | 62% |
| 范围 | 半字线，无空格 | 第 1–11 页 | Pages 1–11 |
| 尺寸 | 乘号两侧各一个空格 | 7008 × 4672 | 7008 × 4672 |
| 负值、调整量 | 减号为 U+2212，正值加 + | −24、+0.35 | −24, +0.35 |

- “今天”“昨天”按本地日历日判断，午夜后刷新。未来日期按完整日期显示。
- 日期中的空格按上表保留。CLDR 默认的“12月28日”不含空格，需使用自定义格式。
- 大小以 1024 为进制，单位为 KB、MB、GB、TB。数值小于 100 时最多保留 1 位小数，不小于 100 时取整，末尾的 0 省略，有效数字不超过 3 位：2 KB、8.4 MB、24.6 MB、312 MB、1.1 GB。舍入后达到 1000 时改用上一级单位。不足 1 KB 时使用 `format.bytes`。
- 数值与单位之间使用不换行空格。
- 排序使用原始数值，不使用格式化后的字符串。

## 5. 键名

键名在两种语言中相同：Ctrl、Shift、Alt、Win、Enter、Esc、Space、Tab、Delete、Backspace、Home、End、Page Up、Page Down、F1 至 F12，方向键为 ← → ↑ ↓。

- 每个键单独显示为一个键帽，之间不写加号。两组可选的快捷键之间用“/”。
- 顺序为 Win、Ctrl、Alt、Shift、主键。
- 句中引用时以半角空格连接：“应用后可按 Ctrl Z 撤销”。中文句中 Space 写作“空格键”。
- 键名不进入目录，也不翻译。读屏文本使用 `aria.shortcutKeys`。

## 6. 长度与截断

- 控件宽度按中文长度预留 40% 余量。按钮、菜单和标签随内容增宽，不使用固定宽度。
- 文件名在中间截断，保留扩展名及其前两个字符：`2026-10-22_湖…01.jpg`。原型仅保留扩展名，实现以本节为准。其他文本在末尾截断。
- 路径保留首段和末两段，中间折叠为“…”。
- 截断的文本悬停时显示完整内容。
- 按钮、菜单项、标签页菜单、键帽和表头不换行。说明文字最多两行，通知最多两行。
- 界面空间不足时，先隐藏次要信息（快捷键提示、数量），再截断文本。

## 7. 布局注意

| 位置 | 要求 |
|---|---|
| 列表的日期列 | 中文 92 px，英文 138 px |
| 预览面板的属性名 | 中文 92 px，英文 138 px |
| 同名文件对话框的属性名 | 中文 72 px，英文 88 px |
| 底部操作栏 | 宽度取内容宽度（`max-content`），项目不压缩。超过可用宽度时先隐藏快捷键提示，再将末尾项目收入“更多操作” |
| 图片查看工具栏 | 宽度取内容宽度，右侧内边距不小于 12 px |
| 视图选项中的密度分段控件 | 每段左右内边距不小于 5 px，不足时菜单随之增宽 |
| 拖放提示 | 单行显示，不换行 |
| 状态列 | 图标与文字同行，不换行 |
| 通知 | 正文最多两行，操作按钮不压缩 |

## 8. 增加语言

1. 复制 `en.json`，以 BCP 47 语言标记命名，例如 `ja-JP.json`。
2. 翻译全部键值。参数名不变，`plural` 分支按该语言的 CLDR 规则补全。`settings.appearance.language.selfName` 填写该语言的自称。
3. 在第 4 节的格式函数中登记该语言的日期、时制和列表规则。
4. 检查键名集合、参数名、空值和花括号是否与 `en.json` 一致。缺少的键回退到 `en`。
5. 以该语言渲染全部界面，检查截断、换行和重叠。优先缩短译文，其次调整宽度。
6. 语言列表以各语言的自称显示，不翻译。从右向左书写的语言需另行设计布局。

## 9. 查找字符串

按原型中的文字在 `zh-CN.json` 内搜索。含数字、名称或日期的文字对应带参数的消息，按其固定部分搜索。同一文字对应多个键时，按下表选用该界面的命名空间。

| 命名空间 | 内容 |
|---|---|
| `common` | 通用按钮与数量 |
| `nav` `tab` `toolbar` `tooltip` | 侧栏、标签页菜单、工具栏文字、图标按钮的提示 |
| `view` `list` `group` `column` `filter` `sort` `tag` | 视图选项、列表摘要与选择、分组标题、列名、筛选、排序、标签 |
| `split` `home` | 双窗格、主页 |
| `preview` `image` `viewer` `editor` | 预览面板、图片信息、图片查看、裁剪与调整 |
| `search` `palette` | 搜索结果、指令栏 |
| `ai` `mcp` | AI 面板与授权、MCP 应用请求 |
| `transfer` `conflict` `archive` `delete` | 传输、同名文件、压缩与解压、回收站 |
| `dialog` | 确认对话框。永久删除为 `dialog.delete.*` |
| `properties` `menu` | 属性、右键菜单（`menu.context`）、新建菜单（`menu.new`）、操作栏（`menu.actionBar`） |
| `settings` `shortcuts` `onboarding` | 设置各页、快捷键名称、首次使用 |
| `state` | 空状态、无权限、脱机、读取中 |
| `toast` `undo` `error` `dragDrop` | 通知、撤销与重做、错误、拖放提示 |
| `aria` | 不显示的无障碍文本。`aria.live.*` 为动态播报 |
| `format` `fileType` | 日期词语与单位、文件类型名称 |

图标按钮的 `tooltip` 同时作为无障碍名称。设置中的开关以该项的 `title` 作为无障碍名称。

| 界面 | 命名空间 |
|---|---|
| 全部主窗口界面 | `nav` `tab` `toolbar` `tooltip` |
| browse-list、browse-compact、browse-columns、browse-gallery、browse-timeline | `view` `list` `group` `column` `preview` `fileType` `menu.actionBar` `format` |
| browse-multiselect | `list` `preview`（`multi*`） `menu.actionBar` |
| browse-split | `split` `column` |
| home | `home` |
| images-justified、images-masonry | `view`（`gallery*`） `image` `list` |
| image-viewer、image-compare | `viewer` `image` `aria` |
| image-crop、image-adjust | `editor` `aria` |
| preview-types | `preview` `fileType` `tooltip` |
| search-pinyin、search-empty | `search` `palette`（`key*` `detail*`） |
| palette、palette-command、palette-move | `palette` `ai` `menu.context` |
| folder-filter | `filter` |
| ai-search、ai-rename、ai-organise | `ai` |
| context-menu | `menu.context` `ai` |
| menus | `menu.new` `sort` `column` `filter` `tag` `view` `tab` |
| transfers | `transfer` |
| conflict | `conflict` |
| delete-confirm | `dialog.delete` |
| properties | `properties` |
| settings-general 至 settings-about | `settings.general` `settings.appearance` `settings.files` `settings.index` `settings.preview` `settings.ai` `settings.mcp` `settings.shortcuts` `settings.privacy` `settings.about` |
| settings-shortcuts、shortcuts-cheatsheet | `shortcuts`，设置页的控件为 `settings.shortcuts` |
| onboarding | `onboarding` |
| state-empty、state-denied、state-offline、state-loading | `state` |
| components | `toast` `error` `dragDrop` `list` `tooltip` |

英文原型中 search-pinyin、palette-command、palette-move、folder-filter 四个界面的文件名保留中文，因为它们展示拼音匹配结果。界面文字仍为英文。
