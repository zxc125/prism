# P27 主线程削峰：下游提案核验回执（致 bond-sat）

| | |
| --- | --- |
| 回执方 | prism 上游仓 |
| 收文方 | bond-sat-frontend 宿主团队 |
| 针对提案 | `docs/observer-recording/2026-12-08-rrweb主线程削峰时间切片（上游fork改造提案）.md`（v2） |
| 回执结论 | **方向认可，条件放行**——升级为上游正式阶段 P27 立项（/cycle 已走 spec/plan），但 v2 不可直接实施：1 blocker + 6 major + 文档级出入 ×6 + 基线改判，须按本文修订出 **v3** 后进 impl |
| 核验方式 | 20-agent 双轮核验（7 路事实核查 + 2 路对抗评审 + 终审归并；2 路首轮限流补跑）+ 两份 trace 流式解析 + 上游 npm pack 实查 4 版本（2.1.1/2.2.2/2.3.1/2.4.0）+ 上游 main 克隆 grep |
| 上游侧已落盘 | [决策](../决策/主线程削峰.md) · [方案](../架构/主线程削峰（方案）.md) · [P27 文档](../阶段路径/P27-主线程削峰.md) · [上游跟踪 triage](../上游跟踪/rrweb-fork-triage.md) · CLAUDE.md 锁定决策 #5 |

---

## 0. 总计票

| 维度 | 结果 |
| --- | --- |
| 事实主张 55 条 | **44 确认 / 10 出入 / 0 推翻 / 1 无法验证**（trace 原件缺失，本轮已由我方解析补上） |
| 设计评审 | **1 blocker（G6）+ 8 major（G1/G3/G5/G8/H1/H5/H6/H7）** + 4 minor + 3 note |
| 出入性质 | 全部为行号锚漂移、计数口径、文件归属类文档失实，**无一条机制定性被推翻** |
| 方案骨架 | 单飞 FIFO / 批界保持 / finalizing 守卫 / drainSync 防缝隙 finalize 四大机制获多路代码实证 |

## 1. 必须修订（blocker + major，v3 硬 gate）

### G6 · blocker · 伪代码同步无限递归 → 录制黑屏

`resumePipeline` 的 `else if (this.hasCollected()) { beginSession([]) }` 分支必须**删除**。反例链（源码级推演）：空 payload 早退不清收集态（你方自保留的原版语义）× 队列空但收集态非空即开空会话 → 新会话组包仍空 → 再开 → **同步无限递归**，pendingBatches 无界增长，录制永久黑屏。触发前件恰是你方 §7.2②(a) 自认的塌缩竞态。

### G1 · major · drainSync 超时路径语义未定义

1. case4/5 组包排到一半被强制 finalize：未排空 texts/attributes 条目**丢/留未指定**——只组已消费游标 = 静默丢弃且节点在 mirror（值域分叉）；须写死语义（建议：inline 补完 case4/5，保持 texts→attributes 顺序）。
2. 「新增 ≤50ms 阻塞」声明只对**预算内**成立；超时路径 `finalizeSession` 内 buildPayload 无 deadline 检查，数千 style 的 styleDiff 双 JSON.stringify 一次性重付——W8 口径须改为「预算内切片 ≤50ms、超时路径无界（或补 deadline）」。
3. 伪代码 drainSync 调用 `this.emit()`——该符号被 F2 拆分后已不存在，改调新入口。

### G5 · major · T1 golden 与塌缩例外自相矛盾

「budget=1 vs ∞ deep-equal 除 timestamp」与 §7.2②(a) 塌缩例外直接冲突：构造验证——「先加后删」用例 budget=∞ 出 2 事件（add+remove）、budget=1 出 0 事件（add 走 inDom 早退、remove 被 isSerialized 滤掉）。§8.1 的 T1 按现文要么跑不过要么空洞通过。**修法：T1 引入塌缩白名单**（§8.3.3 只给 bond-sat 验收写了，fork vitest T1 必须同样写）+ 测试时序纪律（塌缩路径专项断言）。

### G8 · major · escalateCheck 无定义而验收门压在其上

伪代码使用 `this.escalateCheck()` 但全文无定义（档位判定公式、回落时机、直方图记录点），而 §8.3.1 验收门「escalateHistogram ≤L1」悬空。**修法：补完整定义**（§5 闸①已有阈值骨架，落到伪代码级）。

### H1 · major · 「单记录越界 <50ms」是断言非测量

mapRemoves 的 removeNodeFromMap live-walk（递归整棵子树）发生在**单条 remove 记录内**，无逐条界；48+50=98ms 距 100ms 验收门仅 2ms 余量，全压在未测量断言上。**修法：T12 仪表加单条 processMutation 耗时直方图（尤其 remove 记录），验收机实测 p99.9**；>50ms 则 case0 纳入逐条预算。

### H6 · major · 验收门内部矛盾 + 归因方法学缺失

§8.3.1「无 >100ms」绝对门 vs §8.3.7「Vue 残余豁免」低配机上两门给出相反判决，豁免同时构成掩盖通道（切片 tick 与 Vue 工作融合进同一长任务后无归因手段）。**修法：门改写为 `enabled:false` A/B 同机同场景双跑差值归因**（P14 先例），diag 增 per-phase 计时（case4/5 单 tick 直方图——现 diag 只有 dropped/escalateHistogram，测不了）。

### H7 · major · mutationSlice 宿主入参通道断链（编译级）

S1 把 mutationSlice 加在 RecordTuning（resolveRecordOptions **返回类型**）上，宿主输入 `RecordingOptions`（types.ts:71-75）只有 profile/domBlocks 两键——S1→T1 透传链在 sdk 类型层断链，**B1/B2 五层透传与 kill switch 编译不过**。**修法（上游已拍 D8/D9）**：types.ts RecordingOptions 加 mutationSlice 键；resolveRecordOptions 内循 domBlocks 既有模式——PRESETS spread 之后写入（宿主显式恒生效、full 档也生效）；组合用例进 §8.2。此三项由上游实施，v3 只需同步 §3.2 改动清单编号（S0=types.ts 加键，前置于 S1）。

### H5 · major · 应急桥字面不可执行 → 已否决

rrweb npm 包 files=["umd","dist","package.json"] **无 src/**，pnpm patchedDependencies 只能改 dist 产物——「对 rrweb@2.1.4 打同 diff（源码级 ~220 行）」字面不可执行；真要做 = dist 产物级重实现，恰触 D16 自我否决逻辑。**处置（上游已拍 D4）：§9.1 应急桥整节删除/标记否决**。

### G3 · major · 免修（基线改判连带）

bail 重排队双重 add / moved 节点回灌判死两条反例均锚定在 2.1.x 的 addList/DoubleLinkedList/bail 机制上——**2.2.0 已删除该机制**（见 §2），G3 自动消失。v3 删除 D9/B3 相关修订段。

## 2. 基线改判：2.1.4 → 2.4.0（上游已拍 D5=B，2026-12-08）

上游 npm pack 实查 + main 克隆（main=2.4.0 同步）证实：

| 你方 v2 依赖的 2.1.4 架构 | 2.4.0 现状（2026-12-07 发布） |
| --- | --- |
| DoubleLinkedList + `__ln` 链表 | **删除**（grep 0 命中） |
| pushAdd 闭包（F2 要求逐字搬入） | **删除**——新增序列化内联进 emit 主循环 |
| bail → addList 重排队（F3/B3 全套） | **替换**为 `console.warn("Couldn't record new node...")` + 丢弃 |
| addedSet 去重注释（垫片否决书证据 L11595-11611） | 注释删除；语义改由 `missingParents`/`droppedSet`/`removesSubTreeCache`/`ancestorBad` 新结构承载 |
| getNextId/pushAdd/inDom 三闭包 | 只剩内联代码 |

**继续成立**（v3 可保留）：`processMutations` 仍同步一把梭（问题仍在，削峰需求不变）；freeze/unfreeze/lock/unlock 仍直调 emit；genTextAreaValueMutation 反写副作用链仍在（texts→attributes 排空顺序约束继续适用）；空 payload 早退不清收集态仍在（**G6 对 2.4.0 基线同样成立**）；清空先于 mutationCb 次序未变；init 键表白名单机制未变且 **`asyncMutationProcessing` 键名在上游 main 零占用**（补证① 已完成）。

**v3 动作**：§1 行号锚点全部按 2.4.0 重导（提案「全线 +3」声明作废——2.1.4 实测分段偏移 +3/+4，2.4.0 bundle 重排无对齐意义，改用热区文本锚定）；§4 伪代码按新算法重写（intake 队列 + 状态机骨架保留，F2/F3 具体段作废）；§10 影子轨道 PR 材料按新算法重写；§11 分期表时序重估。

## 3. 触发证据与归因（上游已拍 D3/D7）

两份 trace 我方已解析（137MB/151MB 流式全量）：

| | dev trace 133600 | UAT trace 171312 |
| --- | --- | --- |
| 构建形态 | vite dev（localhost:1569） | **生产构建**（tauri.localhost/assets） |
| 长任务 | 788/679/434ms ← 你方 v2 数字来源 | **743/612ms** + 中长任务 10 个 |
| transitionend 引爆链 | ✅ 731/617/375ms | ✅ 578/549ms |
| rrweb 归因 | 全程 self ≈783ms（2.2%）；窗口内 Vue/EP ≈1021ms > rrweb ≈268ms；最长连续 rrweb 突发 ≈83ms | **不可能**（CPU profile 全在 worker 线程，主线程零采样） |

**作废项**：①「单批 692ms」为 788−96 倒推分账非实测（两份 trace 均无直接证据）；②「Vue 残余 96ms」大概率低估（dev trace 反向证据）；③「78.5s」与两份 trace 实际跨度（35.4s/46.7s）均不符，口径需写明；④⌈692/8⌉=87 tick 等推导降级为量级参考。

**补证③（bond-sat 动作，v3 随附）**：生产构建 + DevTools **主线程 CPU 采样确认开启**（171312 那份采样丢了，全挂 worker 上）+ PerformanceObserver longtask + **rrweb 侧 mutationCb 包 performance.now() 计时埋点**（P14 仪表先例）；原始 trace 归档进仓（建议 `docs/observer-recording/traces/`），附采集环境说明（机型/页面/rrweb 版本/录制时长/采样档/构建形态/trace 实际跨度）。**此为验收门数字基线唯一来源**。

## 4. 文档级出入（v3 顺手修）

| # | v2 表述 | 实况 |
| --- | --- | --- |
| E1 | §8.3.4 usePlayer.ts:1 写进「bond-sat 验收锚点」 | 该文件属 prism console 仓；bond-sat 全仓无 usePlayer、零 rrweb import（E2 实查）——整条挪到上游仓语境，标注「fork 录制 → console 上游 replayer 回放」为上游验收姿势 |
| B1 | InitTauriOptions（:58-80） | 实际 :34-84（:58-80 是透传字段簇中段，落点可用但定位表述错） |
| A5 | 测试分类「合流 2」 | 合流仅 1 例（:71），分类加总 11≠10 |
| C4 | removeNode 清 `__ln`（L11529-11545） | 该区间是 addNode **置** `__ln`；removeNode 实锚 L11558-11582（2.1.1 口径）——基线换 2.4.0 后此项随 §1 重导一并处理 |
| C5 | addedSet 去重注释（L11590-11597） | 实际 L11595-11611（2.1.1 口径；2.4.0 注释已删，§2 处理） |
| C2 | 「getNextId/pushAdd/inDom 闭包」 | inDom 是模块级函数非 emit 闭包（2.1.1 口径；2.4.0 三者皆无，§2 处理） |

## 5. bond-sat 宿主侧确认（不用改的）

- **宿主零代码改动成立**：全仓 rg 零 rrweb import（E2）、package.json 无 rrweb 条目（E3）、rrweb@2.1.4 纯 autoInstallPeers 挂载（E4 lock 实链）——sdk 删 peer 后升级即得。
- §9.1 「bond-sat 无直接 import」「autoInstallPeers」表述正确，保留。
- §6 P17/P26 交互分析结论成立（stop 链 :119/:124/:133 逐字核对；drainSync 内嵌 stopFn 同步段先于两个 await，fire-and-forget 零改动）。
- 垫片否决书（§0.3）四条理由全部有代码支撑，保留（v3 中回放端行号引用随基线重导）。
- D7 打戳默认 / D8 降级链 / D13 finalizing 守卫等拍板项继续有效。

## 6. v3 交付清单与回执路径

**v3 必含**：①G6 分支删除；②G1 三点语义定义；③G5 塌缩白名单进 T1；④G8 escalateCheck 完整定义；⑤H1 单记录耗时直方图仪表项；⑥H6 验收门改 A/B 差值归因 + diag per-phase 计时；⑦H7 同步 §3.2 改动清单（S0 前置）；⑧§9.1 应急桥删除；⑨§1/§3.1/§10/§11 按 2.4.0 重写；⑩§4 出入 ×6 纠正；⑪补证③ trace 归档 + 采集协议说明。

**上游侧已完成**：补证①（main 键名零命中）✅、补证②（npm latest=2.4.0）✅、spec/plan 落盘 ✅、.npmrc scope 路由 ✅、triage 模板（含本次 L3 记录）✅、site/docs 版本锚点清欠账 ✅。

**回执路径**：v3 修订稿回传 prism（任意通道，落 `docs/回执/` 归档）→ 上游 /impl 阶段 1（fork 物化）连跑 2→3→4。

—— prism 上游仓 2026-12-08

---

## 附录 B · 终版归因（2026-12-08 深夜补，基于第四份 trace 205733 + 补证③ 埋点日志）

下游当晚补交四件材料：生产构建 trace `Trace-20261208T205733.json`（20:57 采集）+ 同构建 sourcemap（dist 20:54）+ `patches/rrweb@2.1.4.patch`（mutationCb 批次计时 + processMutationInner 单记录计时）+ `logs/20261208/client.log`（`[perf][mutation]`/`[lt]` 埋点日志）。四层证据链闭环：

| 层 | 测量方式 | 结果 |
| --- | --- | --- |
| 单条记录（H1 担心的 live-walk 最坏路径） | patch 直测 processMutationInner，≥2ms 才报 | 24 条慢样本，**max 10ms**（其中 removed≠0 的 live-walk 候选 10 条，max 10ms）；**零 ≥50ms** |
| 单批（stringify+清态+mutationCb 回调） | patch 直测，≥5ms 或 >20KB 才报 | 69 批，**max 10ms**，合计 89ms；最大批 9425 adds / 1.36MB 仅 5-10ms |
| rrweb 在长任务中的份额 | CPU 采样 × MutationBuffer 区间 minify 名集交集（136 名，同构建验证） | 22 个 ≥100ms 长任务合计 **412ms ≈ 3.9%**；最大单任务 996ms 中 rrweb 74.3ms（**7.5%**） |
| 长任务总账 | [lt] observer（多会话） | 382 条 ≥100ms（max 1049ms，合计 ~46s）；构成：EP 41.8% / 其他 app+原生 ~41% / GC 3.6% / **rrweb 3.9%** |

### 终审判决

1. **「单批 692ms 引爆」最终证伪**——采样与直测双通道一致：rrweb 最大单批 10ms、长任务内最大参与 74.3ms（7.5%）。v3 中该主张及全部派生推导（⌈692/8⌉≈87 tick 等）删除。
2. **H1 结案**——live-walk 路径实测 max 10ms，爬梯预算余量充足；case0 逐条预算从「必修」降级为「可选加固」。
3. **rrweb 份额定论**：3.9-6.8%（口径见上表）。P27 削峰仍做（74-83ms 同步突发真实存在、批界保持零影响面），但**预期管理**：削峰收益上界 ≈ 长任务时长的 4-7%；**卡顿大头是 Element Plus（41.8%，`za` 深递归 = EP table-v2 组件递归 + row-update-flash 动画 + 数据量），建议 bond-sat 独立立项排查 EP 侧**（虚拟滚动参数 / 数据分页 / 动画策略），勿将改善预期押在 P27。
4. **两处残余缺口（不阻塞，记档）**：①批次 hook 不含序列化段（patch 点在 payload 组装后），序列化总成本以 CPU 采样 412ms 为界；②credit-all 场景（20:10-20:43，224 条 LT 最重的会话）早于 hook 安装（20:57），无 mutation 埋点数据——如需该场景闭环，装 hook 重跑一次即可。

### 补证③ 判定

**通过** ✅。采集协议四要素齐备（生产构建 / 主线程采样 / sourcemap 同构建 / 埋点日志），宿主侧临时 patch（af9e063c）质量良好（只包计时不动数据流、慢样本阈值上报、热路径零额外分配），上游验收门数字基线以本附录为准。阶段 0 三件补证全部收齐，剩 v3 修订文档一件。

---

## 附录 C · v3 验收 + v2 patch 直测（2026-12-08 深夜二补）

### v3 提案验收：**通过** ✅

回执 §6 十一项清单逐条核对**全部落实**（G6=D18 删分支+递归归因注释 / G1=D19 inline 补完+无界声明+量级引用 v1 埋点 / G5=T1 白名单+T1b 塌缩专项 / G8=escalateCheck 伪代码级定义 / H1=D24 结案 / H5=D22 应急桥删除 / H6=D23 A/B 差值归因+per-phase / H7=S0 前置 / 基线 2.4.0 全文重写+热区文本锚 / 出入 ×6 纠正（B1/E1 实改，C4/C5/C2 随基线换锚自然消解）/ 补证③ 归档+协议 §13）。加分项：v2 口径作废根因（容器重复计数）、「宿主测量补丁」与 D16 fork 载体的边界辨析、2.1.4→2.4.0 升级行为差异独立风险项。

**impl 级两处小瑕疵（不阻断 gate，阶段 1 物化时处理）**：①§4 注释称「escalationLevel 每次消费前重算」但 runSliceTick 伪代码无重算调用——物化时在 runSliceTick 取 deadline 前落一行重算；②advance case1 注释「movedSet 循环：内联序列化（原 pushAdd 体）」与 2.4.0 实际不符（movedSet 段是并入 addedSet 的集合操作，序列化发生在 addedSet 循环）——五段边界以源码为准（v3 风险 #5 已自我声明）。

### v2 patch（e6e7e5fd）直测：序列化段真实成本

| 口径 | v1（只含尾部段） | **v2（processMutations 入口起全程）** |
| --- | --- | --- |
| 批数 | 69 | 226 |
| dur max / p99 / p95 | 10 / 10 / 5ms | **109 / 101 / 48ms** |
| ≥50ms / ≥100ms 批 | 0 / 0 | **10 批 / 3 批** |
| 最大批 | 9425 adds / 1.36MB → 5-10ms | 9141 adds / 1.36MB → **109ms** |

**修正两点**：①序列化段真实成本 ≈ 109−10 ≈ **~99ms/最大批**（v1 恰好孤立尾部段的推断成立）；②附录 B 的「74-83ms 突发」（采样口径）偏低 1.5×——采样归因把序列化内的原生 DOM 读（parentNode/childNodes getter）计入「无URL原生」桶，**份额口径（3.9-6.8%）与绝对突发口径（60-109ms）并存，预期管理（D25）应引用绝对突发口径**：P27 消除的是「3 批 ≥100ms + 10 批 ≥50ms」的验收线级同步冻结，价值高于纯份额占比。单记录慢样本 v2 会话 32 条 max 7ms——H1 结论（≤10ms）再次确认。

**D25 微修建议（上游已采纳，v3 定稿随附）**：预期管理表述改为双口径——份额（长任务总量的 3.9-6.8%）+ 绝对突发（消除 3×≥100ms + 10×≥50ms 同步批，tick 化后单批 ≤48ms）。

### 阶段 0 gate 状态

**收口** ✅（2026-12-08）。三件补证 + v3 修订全部验收通过。P27 进入阶段 1（fork 物化）开工条件。
