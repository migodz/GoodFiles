# 设计规范

本目录是界面的开发依据，包括 56 个界面。开发、审核与验收均以此为准。

## 1. 内容

| 文件 | 内容 |
|---|---|
| [foundations.md](foundations.md) | 设计原则、颜色、文字、间距、圆角、阴影、图标、文件夹与缩略图 |
| [layout.md](layout.md) | 窗口结构、宽度与高度分级、滚动区域、浮层尺寸、双窗格 |
| [components.md](components.md) | 各组件的尺寸、状态与行为 |
| [interaction.md](interaction.md) | 选择、筛选、拖放、滚动、焦点、反馈与读取 |
| [motion.md](motion.md) | 动效令牌、各场景的动画、减少动态效果 |
| [keyboard.md](keyboard.md)、[keymap.json](keymap.json) | 键盘操作规则与快捷键 |
| [copy.md](copy.md)、[copy/](copy/) | 文案写作规则、术语表、日期与数字格式，中英文界面文案 |
| [screens/](screens/) | 各页面的规范：尺寸、内容、状态、操作与快捷键，以及使用的契约 |
| [screenshots/](screenshots/) | 56 个界面及组件页的参考截图，浅色为 `<编号>.webp`，深色为 `<编号>-dark.webp` |
| [visual-review.md](visual-review.md) | 界面审核的步骤、检查项与允许误差 |
| [tokens.json](tokens.json) | 颜色、文字、圆角、尺寸、层级与动效的取值 |
| [icons.json](icons.json)、[icons/](icons/) | 界面图标清单，本项目绘制的文件夹、文件类型与应用图标 |
| [prototypes/](prototypes/) | 56 个界面及组件页的 HTML 原型 |
| [tools/](tools/) | 令牌生成与比对、截图、尺寸测量、示例图片生成 |

各页面的规范按功能分为八个文件，各界面使用的契约及尚缺的数据见 [screens/data.md](screens/data.md)：

| 文件 | 页面 |
|---|---|
| [browse.md](screens/browse.md) | 列表、紧凑列表、图库、分栏、时间线、多选、双窗格、主页 |
| [images.md](screens/images.md) | 图片库、等高排列、瀑布流、图片查看、裁剪、调整、比较，各类型文件的预览，以及文档的显示方式 |
| [search.md](screens/search.md) | 全局搜索、命令、移动到文件夹、无结果、拼音匹配、文件夹内筛选 |
| [ai.md](screens/ai.md) | 用描述查找文件、整理建议、AI 重命名 |
| [operations.md](screens/operations.md) | 右键菜单、同名文件处理、删除确认、传输任务、属性、各类菜单 |
| [library.md](screens/library.md) | 最近使用、回收站、标签、快速预览、按规则批量重命名，以及补充对话框 |
| [states.md](screens/states.md) | 首次使用、空文件夹、正在读取、没有权限、网络位置不可用 |
| [settings.md](screens/settings.md) | 设置的各个页面、快捷键速查表 |

## 2. 依据的先后顺序

内容不一致时，按以下顺序确定，并修正有误的文件：

1. 功能范围与快捷键：[功能清单](../architecture/features.md)
2. 时间与帧率：[性能预算](../architecture/performance.md)
3. 颜色、尺寸与时长：`tokens.json`
4. 外观与排布：`prototypes/`
5. 状态与行为：本目录的 Markdown 文件

规范没有覆盖的情况，先按已有组件和原则处理，再将结论补充到规范中，不自行增加新的样式。

## 3. 查看原型

直接在浏览器中打开 `prototypes/` 下的文件，无需构建。窗口大小应与页面标注的尺寸一致。

- 深色主题：在地址后添加 `?theme=dark`。
- 中文界面位于 `prototypes/`，英文界面位于 `prototypes/en/`。
- 其他窗口尺寸：`1280x720/`（常见的 150% 缩放）、`1920x1080/`、`960x1040/`（窗口占半个屏幕）。
- 页面清单见 [prototypes/screens.json](prototypes/screens.json)，其中 `board` 为架构文档引用的设计稿编号，全部组件与状态见 [prototypes/components.html](prototypes/components.html)，全部菜单见 [prototypes/menus.html](prototypes/menus.html)。

原型是静态页面，用于说明外观，不包含交互。其中的类名、内联样式和标签结构不是实现建议，不应直接复制到应用中。字体由在线地址加载，仅用于原型，应用从本地加载字体。

## 4. 令牌

`tokens.json` 的分组和名称与 `ui/packages/tokens/src/tokens.json` 相同。应用以代码中的令牌为准，本目录说明应有的取值。

```sh
node docs/design/tools/tokens.mjs                                                  # 生成 prototypes/tokens.css
node docs/design/tools/tokens.mjs --check                                          # 检查 tokens.css 是否为最新
node docs/design/tools/tokens.mjs --compare ui/packages/tokens/src/tokens.json     # 与代码比对
```

`--compare` 会列出代码中尚缺的令牌，包括 `layer`、`delay` 两组，标签圆点、窗口关闭按钮、滑块与波形的颜色，以及部分字号、圆角和尺寸，由界面基础模块添加。

列表行高的命名与密度的对应关系：`size-row` 为舒适，`size-row-compact` 为标准，`size-row-dense` 为紧凑。

## 5. 工具

以下工具使用 Playwright 与 Chromium。

```sh
# 生成截图，默认包含浅色与深色主题
node docs/design/tools/render.cjs --out <目录> [--theme light] [--set en] [页面 ...]

# 输出各元素的位置、尺寸和文字样式
node docs/design/tools/measure.cjs [--set en] browse-list
```

## 6. 修改规范

- 设计标准属于受控内容，须以单独的合并请求提交，不与实现代码一同修改。
- 修改外观时，同时更新原型、令牌和说明，并附修改前后的截图。
- 改变已批准界面的布局、配色或操作方式，须先取得产品负责人的批准。修正错误、补充遗漏的状态无需批准，在合并请求中说明即可。

## 7. 素材与许可

| 素材 | 来源 | 许可 |
|---|---|---|
| 示例照片 | 由 [tools/samples/](tools/samples/) 中的程序生成 | 与本仓库相同 |
| 文件夹、文件类型与应用图标 | 本项目绘制 | 与本仓库相同 |
| 界面图标 | [Phosphor Icons](https://phosphoricons.com/) 2.1.1 | MIT，许可文本见 [icons/LICENSE-phosphor.txt](icons/LICENSE-phosphor.txt) |
| Inter、Noto Sans SC、JetBrains Mono，以及仅用于示例文档的 Noto Serif SC | 原型从在线地址加载，仓库中不含字体文件 | SIL Open Font License 1.1 |

原型中的文件名、人名与文档内容均为虚构。
