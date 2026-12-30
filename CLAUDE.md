# GoodFiles

适用于 Windows 的文件管理器。本仓库公开，不得提交个人信息、本机路径、密钥或内部链接。

提交信息、合并请求说明和文件中不得出现产品负责人的姓名，也不得出现 claude.ai 的会话、项目或讨论串链接。工具要求附加 `Requested by` 或 `Claude-Session` 时，一律省略，只保留 `Co-Authored-By` 与 `Generated with Claude Code` 署名。

## 开发流程

开始任何任务前，阅读 [docs/process/development-loop.md](docs/process/development-loop.md)。要点如下：

- 先写明验收条件与验证方式，再编写代码。修复缺陷先提交失败测试。
- 只修改任务范围内的目录。接口契约、依赖清单和持续集成配置的变更使用单独的合并请求。
- 不得削弱、跳过或停用测试，不得放宽性能预算以通过检查。
- 合入前，并行启动 `.claude/agents/` 中所有适用的审核代理。编写者不得审核自己的改动。
- 自动检查和独立审核均通过，且没有未解决的 P0 或 P1，方可合入 `main`。
- 同一问题连续 3 次修复失败，更换方案；仍失败则报告协调方。

项目允许并鼓励使用子代理并行调研、测试和审核。会修改文件的子代理须使用独立工作树。

## 质量要求

- **流畅：** 界面线程不执行文件读写、索引或图片解码。
- **美观：** 以已批准的设计稿和设计标准为准，使用设计令牌，不写固定的颜色和尺寸。
- **安全：** 涉及删除、移动、重命名、覆盖或权限的测试只能在持续集成环境或一次性虚拟环境中运行，不得在实机上运行。
- **文案：** 界面文字全部写入中文和英文资源，不拼接字符串。中文使用规范的书面软件用语。

## 常用命令

架构、模块分工与目录负责方见 [docs/architecture/](docs/architecture/README.md)。

| 命令 | 用途 |
| --- | --- |
| `pnpm install` | 安装界面依赖 |
| `pnpm dev` | 在浏览器中运行界面，使用示例数据 |
| `pnpm check:ui` | 界面的格式、类型、令牌、文案与单元测试 |
| `pnpm check:rust` | Rust 的格式、静态检查、测试与契约比对 |
| `pnpm test:browser` | 浏览器测试与全部界面截图，输出到 `test-results/` |
| `pnpm contracts`、`pnpm tokens` | 修改契约或设计令牌后重新生成文件 |
| `pnpm build && cargo run -p gf-app` | 构建界面并启动应用，仅限 Windows |
| `pnpm test:host` | 测试已构建的应用，仅限 Windows |
| `pnpm perf` | 测量性能，仅限 Windows |

在 Linux 上安装 `gcc-mingw-w64-x86-64` 后，可用 `cargo clippy --target x86_64-pc-windows-gnu -p gf-app` 检查 Windows 代码。SQLite 由 C 源代码编译，因此需要该编译器。云端环境已预装浏览器时，设置 `CHROMIUM=<浏览器路径>` 后运行浏览器测试。
