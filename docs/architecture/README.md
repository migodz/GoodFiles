# 技术架构

本目录是跨模块设计决策的唯一来源。

| 文档 | 内容 |
| --- | --- |
| 本文 | 技术选型、进程、数据流、仓库结构 |
| [modules.md](modules.md) | 模块清单、目录与负责方、依赖顺序、各模块验收条件 |
| [features.md](features.md) | 功能清单：每项功能的快捷键、负责模块和验证方式 |
| [performance.md](performance.md) | 性能预算、测量方法、实测数据、编码规则 |

## 1. 技术选型

**结论：Rust 宿主进程直接承载 WebView2，界面使用 React 与 TypeScript。**

| 方案 | 设计稿还原 | 速度与内存 | 系统集成 | 并行开发与验证 | 结论 |
| --- | --- | --- | --- | --- | --- |
| Rust + WebView2 | 设计稿即网页结构，可直接还原 | 实测达到全部已测目标，见 [performance.md](performance.md) | Rust 可直接调用 Win32 与 COM | 界面可在任意浏览器中运行、截图和测试 | 采用 |
| Tauri | 同上 | 与上一方案使用同一渲染组件 | 多窗口、共享内存和自绘标题栏仍需绕过框架自行实现 | 同上 | 框架带来的约束多于收益 |
| Electron | 同上 | 自带完整浏览器，安装体积与内存占用更高 | 需要另写原生模块 | 同上 | 不采用 |
| WinUI 3 | 需重写全部样式，默认控件的风格与设计方向不符 | 未实测 | 良好 | 只能在 Windows 上运行和截图 | 不采用 |
| 自绘界面（GPU） | 文字排版、输入法、无障碍支持均需自行实现 | 未实测，理论上限最高 | 良好 | 组件与测试工具少 | 保留为备选 |

选型以 Windows 实测为依据。若 WebView2 在后续验收中无法达到滚动或启动预算，则以自绘列表做对照测试，再决定是否替换列表部分。

其他选择：

| 用途 | 选择 | 说明 |
| --- | --- | --- |
| 窗口与 WebView2 | `windows`、`webview2-com` | 两者版本须一并升级 |
| 契约类型 | `ts-rs` | 由 Rust 类型生成 TypeScript，检查时比对是否过期 |
| 界面状态 | `zustand` | 组件只订阅所需的部分 |
| 多语言 | ICU MessageFormat | 每个功能各自保存中文和英文文案 |
| 本地数据 | JSON（设置）、SQLite（标签、操作记录、索引） | SQLite 由目录、设置与资料模块（B）首先引入，其他模块使用同一版本 |
| 许可证 | 只使用可在 Apache-2.0 应用中分发的依赖 | 由 `deny.toml` 与 `tools/licenses.ts` 检查 |

## 2. 进程

```mermaid
flowchart LR
  subgraph host["goodfiles.exe"]
    window["窗口线程<br/>窗口、消息、WebView2 调用"]
    pool["命令线程池"]
    modules["功能模块"]
  end
  mcp["goodfiles-mcp.exe<br/>供其他应用连接"]
  web["WebView2 进程<br/>界面"]
  worker["goodfiles-worker.exe<br/>第三方扩展、预览、解码"]
  model["llama-server.exe<br/>本地模型，启用后按需运行"]
  launcher["启动程序<br/>选择版本，启动失败时恢复"]
  elevated["goodfiles-elevated.exe<br/>提升权限的一次性进程"]
  mcp <-->|管道| modules
  web <-->|"请求、应答、事件（JSON）"| window
  window -->|"文件夹内容（共享内存）"| web
  window <--> pool --> modules
  modules <-->|管道| worker
  modules <-->|"本机 HTTP"| model
  launcher -->|启动| host
  modules -->|"单次操作，由用户确认"| elevated
```

- **窗口线程**不读写文件，不等待其他线程。需要窗口线程的系统调用（如拖放）通过 `Context::on_window_thread` 执行。
- **`goodfiles-worker.exe`** 运行第三方代码和有风险的解析。它崩溃或失去响应时，由宿主终止并重启，界面不受影响。由媒体模块建立，系统集成模块共用。
- **`goodfiles-mcp.exe`** 只实现 MCP 协议，所有读取与更改都交由宿主检查权限后执行。
- **`llama-server.exe`** 为 llama.cpp 的官方程序（MIT），不随安装包提供。用户在首次使用或设置中选择本地模型时，显示大小并取得同意，再与模型文件一并下载；来源固定，下载后核对校验值，移除本地模型时一并删除。程序只在启用本地模型后按需运行，只监听 `127.0.0.1` 的随机端口，每次启动使用新的访问密钥，并随宿主进程结束而退出。
- **启动程序**选择版本并启动宿主，新版本启动失败时恢复旧版本，不常驻。其耗时计入启动预算；L 加入启动程序时，须同时使 `pnpm perf` 从启动程序开始计时。
- **`goodfiles-elevated.exe`** 以管理员权限执行单次操作，由 Windows 请用户确认，操作结束后随即退出；应用本身的权限不变。由文件操作模块建立。它须与应用的 `goodfiles.exe` 同在版本文件夹中，不是安装文件夹根目录的启动程序，并且只接受该文件夹中 `goodfiles.exe` 的指令。应用在启动它之前核对其签名，它在执行任何操作前核对应用的签名；任何一方已签名时，另一方没有签名、签名无效或发布者不同，均拒绝执行。开发版本没有签名，只核对位置与进程。安装包须包含此程序，发布前须检查两者的签名有效且发布者相同。
- 目前有 `goodfiles.exe` 与 `goodfiles-worker.exe`，其余进程由对应模块添加。

## 3. 数据流

**请求。** 界面调用 `call("browse.open", …)`，宿主在线程池中执行，每个请求必有一次应答。请求默认同时执行，慢的请求不会延迟其他请求。后发的请求不得早于先发的请求生效时（如更改同一文件夹的排序），以 `Builder::ordered` 注册，同一对象的请求按发出的顺序执行。失败时返回错误代码，界面据此显示说明原因和处理方法的文案。

**事件。** 模块调用 `Context::emit` 发送给所有窗口，或用 `emit_to_window` 只发送给当前窗口。其他模块可以订阅同一事件。

**文件夹内容。** 每个打开的文件夹对应一个 `ListingId`，数据按列保存在二进制帧中：

1. `Entries` 帧包含名称、大小、日期、属性和类型。大文件夹分多帧发送，第一帧应在首屏可绘制时立即发出。
2. `Order` 帧包含要显示的条目编号及顺序。排序和筛选在 Rust 中完成，改变排序时只需重新发送此帧。分组时，各组的起始行由 `browse.groups` 事件先行发送，与相同修订号的 `Order` 帧一并生效，帧的格式不变。
3. 界面绘制某一行时直接从内存读取，不等待宿主，因此滚动时不出现空白行。

引用文件时优先使用 `ItemRef::Entry`，它能够表示无法转换为 Unicode 文本的文件名。模块通过 `Context::path_of` 取得实际路径。

**图片。** 缩略图和预览通过保留域名的地址加载，不经过 JSON：

1. 界面在图片元素中使用 `https://thumb.goodfiles.example/<标识>?w=<像素>` 形式的地址。标识由宿主生成，不包含路径。
2. 宿主在窗口线程拦截请求，按域名交给对应的处理函数，并立即返回。处理函数由模块通过 `Builder` 登记，拦截与登记由工程骨架提供。
3. 处理函数在线程池中执行，优先读取缓存；没有缓存时由隔离进程解码，完成后回到窗口线程应答。
4. WebView2 不会告知宿主图片请求已取消。图片在显示前离开屏幕时，界面调用 `media.release`，尚未开始的解码随之取消；窗口关闭时，全部请求自动取消。视频和音频按范围请求读取，不整体载入内存。

**拖放。** WebView2 使用窗口模式。界面取消网页自身的拖动，通过 `shell.beginDrag` 由宿主在窗口线程发起系统拖放；从其他应用拖入的文件由宿主接收，再以 `shell.dragOver` 事件告知界面。

**安全边界。** 页面只能停留在应用自身的地址，其他导航和新窗口一律拒绝。文件内容不作为网页在界面中执行。界面传来的参数均视为不可信，由模块校验。

## 4. 仓库结构

| 目录 | 内容 |
| --- | --- |
| `crates/contracts` | 命令、事件与数据类型。模块之间唯一的耦合点 |
| `crates/runtime` | 模块注册、调用、事件、线程池、取消、计时。不含 Windows 代码 |
| `crates/app` | 窗口、WebView2 与模块列表 |
| `crates/<模块>` | 各功能模块，彼此不直接依赖。`matcher`（文字匹配）、`worker`（隔离进程的启动与调用）与 `install`（安装位置、版本状态与安装包格式）是公共库，可供其他模块引用 |
| `crates/devtools` | 生成契约类型与测试数据 |
| `ui/packages/tokens` | 设计令牌，修改 `tokens.json` 后运行 `pnpm tokens` |
| `ui/packages/i18n` | 文案、数字、日期与大小的格式 |
| `ui/packages/kit` | 基础组件 |
| `ui/packages/contracts` | 生成的类型与文件夹内容的读取 |
| `ui/app/src/core` | 与宿主通信、导航、命令、设置、功能注册 |
| `ui/app/src/features/<功能>` | 各功能的界面、文案、命令与示例数据 |
| `tools/host` | 驱动真实应用的测试 |
| `tools/perf` | 性能测量与对比 |

### 添加功能

1. **Rust 模块：** 在对应的 crate 中实现 `Module`，用 `builder.command::<命令>()` 注册。注册表由类型约束，参数或返回值不符时无法编译。
2. **界面功能：** 新建 `features/<功能>/index.ts` 并导出 `defineFeature({ … })`。页面、命令、快捷键、设置默认值、设置分区和窗口中的位置均在此声明，无需修改其他文件。没有功能提供页面的入口不会显示。命令执行失败时统一显示通知；`enabled` 依赖的状态在 `watch` 中列出，按钮据此启用或停用。对话框打开时，其后方命令的快捷键不生效；需要继续生效的命令使用 `overDialog` 声明。页面中接收键盘操作的元素标记 `data-page-focus`，隐藏侧栏、关闭标签页或按 `F6` 时由它获得焦点。位置的显示名称由 `core/locations.ts` 中的 `useLocationName` 提供。
3. **文案：** 写入 `features/<功能>/messages/zh-CN.json` 与 `en.json`，键名以功能名开头。测试检查两种语言的键与参数是否一致。
4. **示例数据：** 写入 `features/<功能>/mock.ts`，使界面在宿主尚未实现时即可开发和截图。
5. **截图：** 在 `features/<功能>/states.ts` 中登记每个界面状态及其必须显示的内容，对话框、菜单等浮层同样适用，自动检查并生成浅色、深色、中文、英文、不同缩放和窗口宽度的截图。`shows.message` 可使用本功能或公共文案的键名，按文案中不含参数的最长一段查找；全部由参数组成的文案改用 `shows.role`。

地址参数用于复现状态：`?theme=dark&lang=en&page=folder&path=D:\示例&state=loading&rows=100000&now=2026-12-30T11:00`。`page` 为页面类型，`path`、`tag`、`text` 和 `section` 对应该页面的各项参数，例如 `?page=search&text=报告`。`?settings=<分区 id>` 打开指定的设置分区，例如 `?settings=settings.appearance`。

### 契约变更

修改 `crates/contracts` 后运行 `pnpm contracts`，并提交生成的文件。契约变更使用单独的合并请求，先行合入。
