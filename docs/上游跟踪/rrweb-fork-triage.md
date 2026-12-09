# rrweb fork 上游跟踪 triage 记录

> 锁定决策 #5（CLAUDE.md「fork 时刻跟踪上游」）的可执行产物。每月一次 diff 上游 rrweb 四个热区，按三档 triage 记账。
>
> **四个热区**（fork 改造落点）：`processMutations` / `emit` / freeze 族（freeze/unfreeze/lock/unlock）/ `record` stop 闭包。
>
> **triage 三档**：
> - **L1 逐字未变** → 记账不动，重放窗口仍开
> - **L2 小改** → 评估重放成本（人日级），择机重放
> - **L3 结构性重写** → 触发 re-anchor 决策点：重移植 or 吃旧基线 + backport 安全修复
>
> **安全红线**：上游 CVE 修复无法 backport 时，立即 re-anchor（不等月度周期）。
> **节奏口径**：2.1.x 线内 = 重放；跨 minor = 重移植（2.2.0 实测先例：emit 整体重写）。

## 记录表

| 日期 | 上游版本（npm latest） | 四热区 diff 结论 | triage 档 | 动作 | 记录人 |
|---|---|---|---|---|---|
| 2026-12-08 | 2.4.0（2026-12-07 发） | **L3**：2.2.0 结构性重写 emit——删除 DoubleLinkedList/`__ln`/pushAdd/bail 重排队，改 `missingParents`/`removesSubTreeCache`/`ancestorBad` 新算法；`processMutations` 仍同步一把梭（问题仍在）；freeze 族仍直调 emit；bail 机制已不存在（改 console.warn + 丢弃） | **L3 结构性重写** | P27 基线钉 2.4.0（D5 拍板 B），切片按新算法重实现；下游原案 F2/F3 伪代码作废，G3 major 免修 | prism 上游（20-agent 核验 + npm pack 实查 2.1.1/2.2.2/2.3.1/2.4.0 四版本） |
| 2026-12-09 | 2.4.0（latest 未变） | **L1**：`git log f992c03..upstream/main -- <四个热区文件>` 零提交（fork 基线以来上游 main 未动热区）；六条锚文本（processMutations/emit/freeze/unfreeze/lock/unlock）在 upstream/main 的 mutation.ts 全部命中 | **L1 逐字未变** | 记账不动；机器守卫已落成——fork 仓 `scripts/hotzone-diff.sh`（exit 0=L1/L2，exit 1=L3 告警）+ `.github/workflows/prism-hotzone-triage.yml`（push 热区路径 + 月度 cron 8 日 03:00 UTC；**fork Actions 页需手动启用 schedule**） | prism 上游（脚本实跑 + git fetch upstream 实证） |

## 勘察方法（供后续月度复用）

1. `npm view rrweb version time --json` 看最新版与发布时间
2. `npm pack rrweb@<ver>` + 解包，对四热区 grep 定位（`processMutations = ` / `emit = () => {` / `freeze()` 族 / `processedNodeManager.destroy`）
3. 与 fork 基线对应段 diff——逐字比对，不做行号对齐（bundle 行号跨版本漂移无意义）
4. 出 triage 档 + 动作，填表
