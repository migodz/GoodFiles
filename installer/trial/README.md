# 试用版

不需要安装的文件夹，供试用 `main` 的当前状态。不是发行版，没有签名，不能自动更新。

- **制作：** 在 GitHub 的 Actions 中运行 [Trial](../../.github/workflows/trial.yml)，约 10 分钟。更改本文件夹的合并请求也会运行。结果是该次运行的附件 `GoodFiles-trial-x64`，保留 30 天，登录 GitHub 后可以下载。
- **检查：** `test.ps1` 先在一次性的构建服务器上移走 Visual C++ 运行库，再以 `check.ts` 逐项操作说明中列出的功能，并运行 `pnpm test:host`。
- **每次制作前：** 按 `main` 的实际状态更新 `readme.zh-CN.txt` 中“可以试用”“尚未包含”和“对文件的影响”三节。有尚未通过审核的文件操作时，不得制作。
