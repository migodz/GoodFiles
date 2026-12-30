# 智能体循环与并行开发调研

查阅日期：2026-12-30。范围以 2026 年下半年的一手资料为主；较早但仍被引用的官方资料单独标明。“启示”一列为本项目的推断，不代表原作者的结论。

## 共同结论

1. **瓶颈是验证，不是生成代码。** Anthropic 在迁移 Messages API 时得出这一结论：Rust 版本已通过约 98% 的测试，但在生产流量中仅约四分之一的输入一致。
2. **循环须有明确的完成条件、验证依据和上限。** Anthropic、OpenAI 和 xAI 的目标模式均包含这一思路，且完成判断不依赖执行者的自我评价。
3. **编写与评判应当分离。** Anthropic 指出，智能体评价自己的成果时明显偏向正面，设计类任务尤为突出。
4. **并行的前提是工作相互独立。** 各家普遍使用独立工作树。工作树可以避免互相覆盖，但不能解决设计分歧；Cursor 认为后者须由规划方统一决策。
5. **审核应由多个角度并行进行。** Anthropic 文档建议将安全、性能和测试交由不同的审核代理；Cursor 推测，多个相互独立的审核角度是质量得以保持的重要原因。

## 2026 年下半年资料

| 来源 | 日期 | 官方内容 | 对本项目的启示 |
| --- | --- | --- | --- |
| Anthropic：[Migrating our Messages API to Rust](https://www.anthropic.com/research/migrating-api-to-rust) | 11-25 | 内层循环在本地以不足 1 秒的检查验证输入，外层循环在生产流量中确认，记忆循环把纠正转为规则和检查。审计发现 100 多处测试断言被削弱。验证工具能够判断结果是否一致，不能判断修复是否值得发布 | 三层验证；审核测试是否被削弱；同类问题转为规则 |
| Anthropic：[Redesigning source control](https://www.anthropic.com/research/redesigning-source-control) | 10-13 | 9 月每日合入超过 30,000 次。未能在此规模下沿用合并队列的全局锁，转而加强合入后与部署前的自动测试。冲突由 Claude 处理 | 不等待全局排队；合入后立即完整检查，失败时优先恢复 `main` |
| Anthropic：[The AI-native SDLC playbook](https://claude.com/resources/articles/the-ai-native-sdlc-playbook) | 08-21 | 每个阶段提交下一阶段可读取的文件。修复缺陷先提交失败测试，且修复时不得修改。界面以截图反复比对，通常 2 至 3 轮。编写代码的代理不能批准自己的改动。建议从 2 至 3 个会话开始，随审核能力增加。发现的问题不自动决定是否合入，仍由代码负责人批准 | 任务说明、测试先行、界面循环和职责分离。本项目由产品负责人授权，以独立审核替代逐一批准，这一点与原文不同 |
| Anthropic：[Building verification loops with skills](https://claude.com/resources/articles/building-verification-loops-in-claude-code-with-skills) | 07-22 | 把反复进行的人工检查写成可重复执行的流程，先小范围试用，再用于全部合并请求 | 审核流程固定为仓库中的代理定义 |
| Anthropic：[Large-scale code migrations](https://claude.com/resources/articles/ai-code-migration) | 07-16 | 先验证评判工具，确认它在代码被故意破坏时会失败。两个审核代理使用独立上下文，分歧交由第三个代理。重复错误修改规则而非单个文件。构建由单一进程集中执行 | 第三方裁定；实机测量串行进行；先验证测试本身 |
| OpenAI：[Performance Factory](https://openai.com/index/how-openai-performance-factory-keeps-chatgpt-fast/) | 11-19 | 代理调查性能退化，另一个会话尝试推翻诊断。抽查 100 条根因建议，70% 准确。修复同样须经对抗性审核，部署后再次确认性能是否恢复 | 性能结论须独立复核；修复后重新测量 |
| OpenAI：[Codex best practices](https://learn.chatgpt.com/guides/best-practices)、[Long-running work](https://learn.chatgpt.com/docs/long-running-work) | 页面未标日期 | 任务写明目标、背景、约束和完成条件。不同会话不应修改相同文件，应使用工作树 | 任务说明格式；目录负责制 |
| OpenAI：[Multi-agent](https://developers.openai.com/api/docs/guides/responses-multi-agent) | 页面未标日期 | 适合可拆分且边界明确的任务，不适合前后依赖或频繁写入共享状态的任务。接口默认同时运行 3 个子代理 | 仅拆分独立工作 |
| xAI：[Workflows in Grok Build](https://grok.com/news/workflows) | 07-23 | 由脚本定义阶段和代理。每个代理使用全新上下文，可由独立的质疑者核实发现。每次运行默认最多 128 个代理 | 审核独立启动，意见须经核实 |
| xAI：[Grok Build 使用指南](https://github.com/xai-org/grok-build/blob/main/crates/codegen/xai-grok-pager/docs/user-guide/04-slash-commands.md) | 仓库当前版本 | 目标须经独立的证据审核才标记为完成；无法复现时保持进行或暂停，并列出差距。[子代理](https://github.com/xai-org/grok-build/blob/main/crates/codegen/xai-grok-pager/docs/user-guide/16-subagents.md)修改文件时使用独立工作树 | 完成须有可复现的证据 |
| Cursor：[Agent swarms and the new model economics](https://cursor.com/blog/agent-swarm-model-economics) | 07-20 | 规划者不实现，执行者不规划。使用同一模型时，旧方案约两小时产生超过 70,000 次合并冲突，新方案低于 1,000 次（运行时长不同，不能直接按比例比较）。改进包括统一设计决策、共享设计文档、中立的冲突处理和拆分过大的文件 | 决策单一来源；消除热点文件 |
| Google：[Autonomous codebase optimization](https://antigravity.google/blog/autonomous-codebase-optimization-with-teamwork/) | 12-03 | 独立的评估者在干净基线上复测并检查作弊。快速替代指标会逐渐失真，须重新校准。最终由独立审计者从头验证 | 性能基线与候选版本对比；批次验收从头构建 |
| Google：[/swarm](https://antigravity.google/blog/gemini-4-carbon-in-google-antigravity/) | 11-10 | 协调者在独立工作树中启动专门的代理，并设置对抗性验证者 | 同上 |

## 较早的官方资料

| 来源 | 日期 | 采用的内容 |
| --- | --- | --- |
| Anthropic：[Harness design for long-running apps](https://www.anthropic.com/research/harness-design-long-running-apps) | 2026-03-24 | 界面实验按设计质量、独特性、工艺、功能四项评分，迭代 5 至 15 次；完整应用实验按产品深度、功能、视觉设计、代码质量评分，任何一项低于硬性下限即不通过。两者均由评判者操作实际运行的应用 |
| OpenAI：[Using Goals in Codex](https://learn.chatgpt.com/cookbook/examples/codex/using_goals_in_codex) | 2026-05-09 | 目标包括结果、验证依据、约束、边界、迭代方式和受阻时的停止条件；达到预算不等于完成 |
| xAI：[Introducing /goal](https://grok.com/news/introducing-goal) | 2026-06-22 | 规划、执行并持续至完成且经过验证 |
| Anthropic：[Getting started with loops](https://claude.com/resources/articles/getting-started-with-loops) | 2026-06-30 | 明确完成条件和次数上限；使用全新上下文的审核代理；大规模运行前先小范围试行 |
| Cursor：[Towards self-driving codebases](https://cursor.com/blog/self-driving-codebases) | 2026-02-05 | 执行者以交接说明反馈发现；多个代理同时编译时，磁盘读写成为瓶颈 |
| Claude Code 文档：[Agent teams](https://code.claude.com/docs/en/agent-teams) | 持续更新 | 多数工作从 3 至 5 名成员开始；各成员负责不同的文件；按角度并行审核 |

## 本项目自行设定的内容

以下没有官方依据，应根据实际情况调整：

- 首批 4 至 6 个讨论串及扩展条件。官方建议从 2 至 5 个开始；本项目模块较多，且以独立审核代替人工逐一审核，因此起点略高。
- 3 次修复、3 轮一般审核、5 轮界面审核的上限，以及连续两轮无阻断问题的验收条件。
- 全部性能预算和 5% 的退化阈值。微软将右键菜单等操作归为 [100 至 200 毫秒的“快速”级别](https://learn.microsoft.com/en-us/windows/apps/develop/performance/responsive)，本项目取其下限，其余由实测修订。
- 美观评分中的“动态与操作响应”维度和 4 分下限。

## 资料限制

- OpenAI、Cursor、Google 的文章和 xAI 的新闻通过网页摘要工具查阅，未逐字核对原文，因此仅转述。Anthropic 的文章和 xAI 的仓库文档已核对原文。
- 厂商披露的数字来自其自有项目和专用基础设施，不能直接推及本项目。
