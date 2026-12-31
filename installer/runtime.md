# Visual C++ 运行库

核对日期：2026-12-30。本文依据微软公开的文档整理，不构成法律意见。

## 建议

1. **GoodFiles 自身的程序不依赖运行库。** 静态链接 vcruntime，UCRT 使用 Windows 自带的版本（微软称为 Hybrid CRT）。在 `.cargo/config.toml` 中，为 `x86_64-pc-windows-msvc` 和 `aarch64-pc-windows-msvc` 设置 `-C target-feature=+crt-static -C link-arg=/NODEFAULTLIB:libucrt.lib -C link-arg=/DEFAULTLIB:ucrt.lib`。
2. **为 `llama-server.exe` 随安装包提供运行库。** 将 `msvcp140.dll`、`vcruntime140.dll` 和 `vcruntime140_1.dll`（仅 x64）列入发布清单，由 GoodFiles 复制到 `llama-server.exe` 所在的文件夹，并在 GoodFiles 更新后同步替换。
3. **首次发布前由发布负责人确认两项：** 持有有效的 Visual Studio 许可（开源项目可使用 Community）；阅读 [Community 2026 许可条款](https://visualstudio.microsoft.com/vs2026-ga-community/)原文，确认下文“附带条件”仍然适用。

## 分发 DLL 的规定

| 问题 | 结论 | 来源 |
| --- | --- | --- |
| 能否放在应用自己的文件夹中 | 可以，且不需要管理员权限。微软允许但不推荐，因为更新由应用负责 | [选择部署方法](https://learn.microsoft.com/en-us/cpp/windows/choosing-a-deployment-method) |
| 可分发的文件 | `VC\Redist` 中的文件，不得修改；`debug_nonredist` 除外 | [Visual Studio 2026 REDIST 清单](https://learn.microsoft.com/en-us/visualstudio/releases/2026/redistribution) |
| 是否需要 Visual Studio 许可 | 需要。清单适用于持有 Enterprise、Professional、Community 或 Build Tools 有效许可的用户。Community 可免费用于采用 OSI 认可许可证的开源软件 | 同上；[许可指南](https://www.microsoft.com/licensing/guidance/Visual-Studio) |
| 能否取自构建机 | 可以取自 `VC\Redist\MSVC\<版本>\<架构>\Microsoft.VC145.CRT`（推论：来源页面以占位符表示文件夹名称，`VC145` 依据 REDIST 清单中合并模块的名称得出，须在构建机上确认）。GitHub 的 `windows-latest` 已安装该组件和 ARM64 工具。许可依据是发布者自己的 Visual Studio 许可，不是构建机的安装（推论：来源未直接说明这种情况）。不得取自 `System32` 或其他软件 | [确定要分发的 DLL](https://learn.microsoft.com/en-us/cpp/windows/determining-which-dlls-to-redistribute)；[构建机软件清单](https://github.com/actions/runner-images/blob/main/images/windows/Windows2025-VS2026-Readme.md) |
| 版本 | 不得低于编译程序所用的工具集版本 | [最新的运行库](https://learn.microsoft.com/en-us/cpp/windows/latest-supported-vc-redist) |
| 安全更新 | 由应用负责，更新前用户可能受到影响。每次发布使用构建机上的最新版本；运行库有安全更新时，应发布新版本 | [重新分发 Visual C++ 文件](https://learn.microsoft.com/en-us/cpp/windows/redistributing-visual-cpp-files) |

**附带条件。** 应用须有自己的主要功能；分发者和最终用户须同意对这些文件的保护不低于微软条款；因分发或使用应用引起的索赔由发布者承担；不得修改或分发其源代码，使之受到要求公开源代码或允许修改的许可证约束。以上内容依据 [Visual Studio 2017 条款的第三方存档](https://scancode-licensedb.aboutcode.org/ms-visual-studio-2017.html)，其中没有规定必须显示的声明文字。2026 版条款仅提供 Word 文件，本次未能读取，须按建议第 3 项核对。

**与 Apache-2.0 并存。** 两者可以并存：[Apache-2.0](https://www.apache.org/licenses/LICENSE-2.0) 只适用于 GoodFiles 自身，第 1 节将可以分离的作品排除在衍生作品之外，因此一并分发的 DLL 仍适用微软条款。这是依据许可证文字得出的推论，微软和 Apache 软件基金会没有直接说明这种组合。DLL 不得提交到仓库，并在“开源许可”和安装程序的许可说明中单独注明：

> 本软件附带 Microsoft Visual C++ 运行库。该文件不适用 Apache-2.0，仅可随本软件原样使用和分发，并受 Microsoft Visual Studio 许可条款约束。

加入 DLL 的合并请求须同时在 [`licenses/entries.ts`](licenses/entries.ts) 中登记该运行库。制作安装包时以 `--application` 核对应用文件夹，未登记的 DLL 会使生成失败。

## `llama-server.exe` 的来源

llama.cpp b13368 的 Windows 压缩包不含上述 DLL：[发布脚本](https://github.com/ggml-org/llama.cpp/blob/b13368/.github/workflows/release.yml)只打包编译结果，也未设置静态链接。Windows 先在程序所在的文件夹中查找 DLL，其次是 `System32`，最后是 `PATH`（[查找顺序](https://learn.microsoft.com/en-us/windows/win32/dlls/dynamic-link-library-search-order)）。由此推论，必须将其放在程序旁边；仅设置 `PATH` 时，系统中的旧版本会优先加载。

| 其他方案 | 不采用的原因 |
| --- | --- |
| 运行微软的安装程序 `vc_redist` | 微软推荐，更新不由应用负责，但写入 `System32`，需要管理员权限。可作为备选 |
| 与模型一并从自有地址下载 | 仍属于分发，条件相同，另需维护下载地址和更新 |
| 自行编译静态链接的 llama.cpp | 不再是官方程序，须自行维护构建、签名和安全更新 |

## 自身程序的链接方式

Rust 默认动态链接运行库（[Rust 参考](https://doc.rust-lang.org/reference/linkage.html)），因此推论，在没有安装运行库的 Windows 上无法启动。安装程序和卸载程序是单个文件，无法附带 DLL，因此必须静态链接；其他程序采用相同设置。

- **体积：** 微软的实例增加 37 KB，理论上限约 200 KB；完全静态链接常增加 1 MB 以上（[Hybrid CRT](https://github.com/microsoft/WindowsAppSDK/blob/main/docs/Coding-Guidelines/HybridCRT.md)）。
- **安全更新：** UCRT 由 Windows 更新维护；静态链接的部分须重新编译并发布。微软因此一般不推荐静态链接。GoodFiles 自动更新，且静态链接的部分很小，本项目判断可以接受。
- **启动时间：** 少加载一个 DLL，预计差异很小（推论）。微软指出静态链接几乎不会明显提高性能；本项目尚未实测，不作为选择依据。
