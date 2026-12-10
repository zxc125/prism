# nextSibling `-1` 弃录 bug 回执（致 bond-sat）

| | |
| --- | --- |
| 日期 | 2026-12-10 |
| 回执方 | prism 上游仓（联系人：guozhehong，随回链确认） |
| 收文方 | bond-sat-frontend 宿主团队 |
| 针对 bug 单 | `docs/observer-recording/2026-12-10-rrweb-mirror-id-nextSibling-bug单.md`（含七A trace 附录） |
| 回执结论 | **定性：非预期行为，已修复并发版。** `-1` 分支本体是上游 rrweb 2.4.0 原生代码（非 fork 写错），但高频触发确系 P27 C2 切片的跨批让出窗口放大（bug 单 §四假设③成立）——上游同步路径下该状态结构上不可达，只能 fork 修。已发 `@prism-obs/rrweb@2.4.0-prism.3` + `@prism-obs/observer-sdk@0.7.1` + `@prism-obs/observer-tauri@0.10.1`（**宿主须双包升级，见 §6.1**——单升 sdk 到不了录制链路）；bug 单三处机制表述失实一并纠正（§3）；存量数据口径见 §6.3；A/B 量化归因并轨 P27 阶段 4（§7） |
| 核验方式 | 两轮：归因轮 10-agent（4 事实核查 + 3 对抗验证 + 方案对抗 + 完整性批评）；回执契约比对轮 4-agent（代码锚点 25+ 处逐行比对 / 发版 registry+git+测试实跑 / 纠正自身对抗攻击 / 下游视角完整性）——揪出升级指引断链 blocker（observer-tauri 0.10.0 精确死钉 sdk 0.7.0）后补发 0.10.1 再定稿 |
| 上游侧已落盘 | fork 修复 @74aab78（已推 GitHub zxc125/rrweb prism/2.4.0）· tauri 依赖范围修正 @171cd4b · [P27 修复记录 + D11 决策点](../阶段路径/P27-主线程削峰.md) · [上游跟踪 triage](../上游跟踪/rrweb-fork-triage.md) |

---

## 0. 四诉求逐条回应总表

| bug 单 §六 | 回应 | 落点 |
| --- | --- | --- |
| ① 定性：`-1` 弃录是否预期 | 分支本体=上游 stock（基线 f992c03 mutation.ts L289-303 逐字在位）；**触发频率=fork 责任**（C2 切片跨批窗口放大，§2）。非预期行为，当前频率下弃录不可接受 | §1 §2 |
| ② 降噪 | 已落实：warn 降 debug、5s 限频窗口、累计计数、**去除 DOM 节点参数**（改紧凑字符串摘要）——三条管道（DevTools/宿主 IPC/录制流）同时降噪，机制 §4.3、管道分析 §5.3 | §4.3 §5.3 |
| ③ 弃录兜底 | 已落实，但采用**walk 吸收**而非 previousSibling 重定位：把未登记兄弟当 IGNORED_NODE 一样越过，锚到下一个已登记兄弟；链尾退 append-at-end。节点保录入 mirror，级联自愈。previousSibling 路案被否（§4.4） | §4 |
| ④ 切片一致性 | 确认：切片调度下存在跨批滞后窗口（宏任务级让出 + intake suspension），`-1` 命中被系统性放大。已**在切片路径内消化**——walk 吸收本身就是逐节点消费时的实时校验，比「tick 前二次校验兄弟链」粒度更细且零新增状态机 | §4.1 |

---

## 1. 定性：分支是上游的，频率是 fork 的

**双重归属，两层都要说清楚：**

**分支本体 100% 上游 stock。** 上游 rrweb 2.4.0（fork 基线 commit f992c03）的 `packages/rrweb/src/record/mutation.ts` L289-303 逐字在位三段：`-2`（IGNORED_NODE）沿兄弟链 walk（L290-293）、`-1` 时 `console.warn("Couldn't record new node. Couldn't find mirror id for nextSibling:", nextSibling)`（L297-300，含完整 DOM 节点参数）、`n = null` 弃录（L301-302）。fork 两个提交均未改其语义：C1（67d0be4，emit 拆段纯重构）仅变量上提 `s.*`；C2（c4e4a91，时间切片）在同一个大 hunk 内逐字搬移（仅 +2 缩进）。实发 dist（prism.2）`dist/rrweb.cjs` L6410-6414 与 bug 单 §三 引用精确一致（warn 在 L6411）。

**但上游打不出这个告警——频率是 fork 切片放的。** 上游 `processMutations` 是「records 分类 + addedSet 消费 + 序列化」一个同步调用栈跑完（基线 L149-152 `mutations.forEach(this.processMutation); this.emit()`），mutation 路径无 throttle/rAF（observer 直挂 callbackWrapper）——「消费时读到的 DOM ≠ 采集时的 DOM」这个状态在同步路径**结构上不可达**。需要精确化的是：`missingParents`/`ancestorBad` 早退与 blocked 子树内部节点虽同样产生「无 id 节点」，但早退检查先于 nextId 判定、且向左重锚复用投毒值（详见 §3.4）——它们构成的是**静默弃录面**，不是 `-1` 的可达触发源。故上游同步路径下 `-1` 实际只剩「异常的、从未被任何批记录的节点」这一退化来源，对虚拟滚动场景基本不触发；上游社区对该文案零 issue/PR（2026-12-10 全网检索），upstream/main 自 2.4.0 发布后零提交（= f992c03，实查）——**上游不可能自愈，只有 fork 修**。

**宿主侧证据已闭环：** bug 单 §三 调用栈行号（mutation.ts:557 warn / 781 advance / 832+835 两级 `Promise.resolve(yielded).then` 让出续体）与 fork 未压缩源逐行吻合，且**含两级让出续体帧**——这个栈形状只在切片路径下出现，等于运行时自证宿主走了切片路径（另：sdk 0.7.0 缺省注入 `asyncMutationProcessing{enabled:true}`，recording-profile.ts L83-86，「升级即削峰」）。

## 2. 机理：跨批窗口 + 级联放大（比 bug 单 §四 推断的更严重一档）

> 本节及 §3.2 的 mutation.ts 行号均按 **prism.2 源（c4e4a91，与 58198d8 同内容）**；prism.3（74aab78）因 walk 吸收块插入整体后移——pendingBatches.push 在 L316、实时读 nextSibling 在 L536、addedSet.delete 在 L561，下游按行号对源码时注意版本口径。

交错链六环节，全部代码实证：

1. **让出是宏任务级**：`yieldToMain` 链 scheduler.yield → MessageChannel → setTimeout(0)，`queueMicrotask` 被刻意排除（mutation-scheduler.ts L16-18）——窗口比「微任务让出」更大，整个事件轮都让给宿主；
2. **窗口内宿主可改 DOM**：Vue 3 flushJobs 以微任务调度，滚动 handler 每轮 `queueJob → flushJobs → DOM patch`，全部落进让出窗口（宏任务续体前，事件循环先清微任务）；
3. **新节点的 record 被隔离**：intake suspension——session 在飞时，新 MutationObserver 批**整批**排进 `pendingBatches`（prism.2 源 mutation.ts L278-285），不进在途 session 的 addedSet、不进 mirror；
4. **pack 段读实时 DOM**：`s.nextSibling` 经 `dom.nextSibling()` 现读（prism.2 源 L499），不是采集时快照——读到的正是窗口内插入、尚未登记的新节点；
5. **同批爬链防不住跨批**：L492-507 的爬链只认 `addedSet.has(·)`，跨批成员不在其中 → 放行 → `getId = -1` → 旧版 warn + 弃录；
6. **级联放大（bug 单未发现的乘法因子）**：被弃录节点已从 addedSet 删除（L524）又**不进 mirror**，同 run 左侧兄弟随后把它当 nextSibling 再撞 `-1`、再弃录——**一次窗口命中废一串，每节点各产出一条 warn**。宿主「滚动不停、输出不停」的刷屏量级由此解释：乘法效应，非线性。

**bug 样本自身构成跨批窗口的逻辑证明**：样本是被弃录的空文本节点（`data:""`）。一个新增节点若已被任何批处理过，序列化时会拿到真实 id（fork 序列化调用未传 `preserveWhiteSpace`，snapshot.ts L986 缺省 true，空白文本走真实 genId）——不可能以 `-1` 出现在 getId 里。`-1` 的主来源因此收窄为「该节点从未入任何批处理 = 还在 pendingBatches 或未投递」，恰是窗口存在的直接后果（残余口径见 §3.4）。

## 3. bug 单失实纠正 ×3 + 措辞校准 ×1

以纠正为使命的文档不得自带错误，以下各条均给代码锚点：

### 3.1 §一/§三「`-2` = 已在 mirror 但已断连：沿兄弟链 walk 兜底」——失实

`-2` 是 `IGNORED_NODE` 常量（rrweb-snapshot/src/snapshot.ts L39）：**被 rrweb 判定忽略的节点**（实践中 = slimDOM 排除项；序列化时登记为 -2 且照样 `mirror.add`，snapshot.ts L1026-1039，注释明言登记目的就是「track next sibling」），`-2` walk 的目的是**跳过被忽略的兄弟**找第一个正常登记的锚点。与「节点断连」无关：已登记但断连的节点 `getId` 返回其原 id（meta 表不清除，见 3.3），不返回 `-2`。

### 3.2 §四假设①「同批尚未轮到序列化（还在 addedSet 待处理队列）→ `-1`」——不成立

同批 addedSet 成员有三道锚定 walk 保证先序处理（行号按 §2 口径 prism.2 源）：处理完节点后向左重锚（L447-450）、向上爬到 added 树顶（L463-471）、lastChild 跳跃 + 沿 addedSet 成员向前爬到新增 run 末尾（L492-507，注释即「can't serialize a node before its next sibling」）——**同批内撞不出 `-1`**，这三道与上游逐字相同。

### 3.3 §四假设②「采集与处理窗口内被移除/重插导致 mirror 滞后 → `-1`」——证伪

`removeNodeFromMap` 只删 `idNodeMap`、**不删 `nodeMetaMap`**（WeakMap，rrweb-snapshot/src/utils.ts L217-233，注释自证有意保留），而 `getId` 恰恰读 meta（L196-203，`id ?? -1`）——已移除节点的 getId 返回 **stale 正 id 而非 -1**。「移除重插」会产生错 id 类问题，但**不会**产生 `-1`。

### 3.4 措辞校准（bug 单方向正确，口径收紧）

- 假设③「切片时序放大」**成立**（§2 全链成立），量化倍数须 A/B 实测（§7）；
- 「`-1` 唯一来源=跨批」收窄为：**主来源**=窗口内插入、record 在 pendingBatches/未投递（fork 切片新增面）；上游同步路径仅剩「异常的、从未被任何批记录的节点」退化来源。`missingParents`/`ancestorBad`/blocked 子树内部节点是**静默弃录面**而非 `-1` 触发源：早退检查先于 nextId 判定（prism.2 源 L526-534 早于 L549）、向左重锚复用上一迭代的投毒值（parentId=-1/ancestorBad=true，注释 "reuse parentNode, parentId, ancestorBad"）使其左侧同排兄弟同样早退、向前爬链不会终止在早退成员上、blocked target 上的 childList 记录整条跳过（基线 L595）。唯一例外：ancestorBad 与 movedSet carve-out 按节点不对称时（右侧弃录无 id、左侧豁免），左侧兄弟会撞出**有声** `-1`——修复后同样被 walk 吸收；
- §五-2「完整 DOM 节点参数全量序列化」实为**每条 4KB 封顶**（client-log.ts L50 `CONSOLE_LINE_MAX=4*1024`、L371-373 truncate）——IPC 开销方向不变，膨胀量级有硬上界，回执口径按 4KB/条 校准；
- 「生产构建同构预期」已由七A 生产 trace 实证（§5），bug 单此条从「预期」转「已证实」。

## 4. 修复内容（fork @74aab78，prism.3）

### 4.1 诉求③④：walk 吸收 `-1`（主修）

`-2` walk 扩展为 `while (nextId === IGNORED_NODE || nextId === -1)`：把「尚未登记」的兄弟**当作被忽略节点一样越过**，锚到下一个已登记的后续兄弟；走到链尾 `s.nextSibling = null` → `nextId = null` → 正常序列化、以 append-at-end 语义入流（回放侧 `nextId` falsy → appendChild，replay/index.ts L1772-1785 既有分支，无契约变更）。关键效果：**节点本身被序列化并登记进 mirror**——级联从根上反转成自愈（后一个兄弟锚到它，不再 `-1`）。

修复后同 run 收敛顺序可证：n2（越过 pending 的 X → append）→ n1（锚到刚登记的 n2）→ X 自己的 add 事件（append）→ 回放最终序 `[n1, n2, X]` 与同步路径逐字段一致（金标等价断言，§8）。

### 4.2 诉求④：这就是「切片内消化」

walk 吸收发生在 pack 逐节点消费时，对 `s.nextSibling` 实时查证——比 bug 单建议的「tick 前二次校验兄弟链连通性」粒度更细（逐节点 vs 逐 tick），且零新增状态机。备选的「pendingBatches 非空时延迟 addedSet 消费」已评估并否决：系统性牺牲削峰预算，违背 C2 设计目标。

### 4.3 诉求②：降噪 + 去 DOM 参数

残余命中路径（walk 步数守卫 256 步超限的病态长链）不再 `console.warn` 裸 DOM 节点，改 **debug 级 + 紧凑字符串摘要**（`nodeName/nodeType/isConnected`）+ 模块级 5s 限频窗口 + 累计计数。宿主日志管道看到的从「每节点一条 4KB 序列化对象」变为「每 5s 至多一条一行摘要」。

### 4.4 为什么不用 previousSibling / 父节点重定位（bug 单 §六.3 的原案）

级联场景里 previousSibling **同样可能无 id**（整条 run 都 pending 时它也没登记），不比 walk 稳；且回放侧插入锚定 previous-优先于 next 的既有语义会给存量流带来行为面变化。walk 吸收沿用上游 `-2` walk 同一形状（同形状同终止性：`dom.nextSibling` 每步前进、null 收尾），diff 最小、triage 成本最低。

### 4.5 残余边界披露（诚实清单）

- walk 守卫超限时走 append-at-end：插入位置在父容器末尾，可能错位——由该节点后续 add 事件的锚定趋向修正；若后续事件永不到来（静态 DOM），错位持久。**内容保全 + mirror 缺口闭合**显著优于旧版的**永久缺失 + 级联放大**，两害相权取其轻；
- walk 循环内部无 deadline 检查，单个节点挂长链可在一次迭代内超出 tick 预算（与上游 `-2` walk 同形状，终止性有保证，256 步守卫封顶）；
- §3.4 的静默弃录面（missingParents/ancestorBad 早退、blocked 内部节点）本次未动——它们是上游共有的既有面，`-1` warn 只是已排查的唯一**有声**暴露点。

## 5. 七A trace 附录回应（成本归因）

1. **切片在跑的第四层实锤收下**：热点链 `tickScheduled → advance` 与栈帧行号、源码、dist 三层证据互证；
2. **4.7×（33→157ms/s）不能当定责数字用**——bug 单自己也声明了。场景强度是最大混杂（滚动重场景 rrweb 成本 ∝ DOM 变更量）；从七A 自身数据看，切片调度叶子开销（299+272ms）占 rrweb 自耗（6048ms）不足 10%，大头是序列化本体，大概率场景主导——但**谁占多少必须 A/B 定案，这正是 P27 阶段 4 的验收主业**（§7）；
3. **第三条管道确认**：七A 里 client-log 369ms 自耗的调用方是 sdk console 信号捕获层——每条 warn 除 DevTools/宿主 IPC 外还作为 type:6 事件进**录制流本身**（宿主 prod 该链路活跃，七A 已实证）。本次降噪（§4.3）三条管道同时受益；录制流侧的进一步量控（采样/上限）已落档为 P27 决策表 **D11（待决，阶段 4 并议）**——方案须重审 P14 边界（[docs/决策/录制事件量控.md](../决策/录制事件量控.md) 明文「type:6 诊断信号永不随 DOM 采样降级」豁免锁定）；
4. **长任务口径**：max 507→364ms 与削峰方向一致，总量未降与「场景更重」自洽——同样等 A/B，不预支结论。

## 6. 升级指引

### 6.1 正路：双包升级（两行依赖，显式命令）

宿主的录制运行时由 `initTauri`（observer-tauri）驱动——它经**自己依赖边的 sdk 副本**内部 `new SegmentRecorder`，与宿主直依的 sdk 是两条依赖边。**observer-tauri 0.10.0 把 sdk 精确死钉在 0.7.0**，宿主单升 sdk 会并存双实例、录制链仍解析到带 bug 的 rrweb prism.2，warn 不会消失。因此两包一起升：

```jsonc
// package.json
"@prism-obs/observer-sdk": "^0.7.0",      // 解析到 0.7.1（dependencies 精确钉 rrweb 2.4.0-prism.3，npmjs 实查）
"@prism-obs/observer-tauri": "^0.10.1"    // 0.10.1 起依赖范围 ^0.7.1（workspace:^ 发版，代码零改动）
```

```bash
pnpm add @prism-obs/observer-sdk@^0.7.1 @prism-obs/observer-tauri@^0.10.1
```

注意三点：

- **用显式 `pnpm add`/`pnpm update`**——已有 lockfile 钉着满足 `^` 范围的旧版时，裸 `pnpm install` 不会浮动；
- 两包发版面极小，无 API/行为变量：sdk 0.7.1 相对 0.7.0 **仅改 rrweb 钉版**（prism.2→prism.3）；tauri 0.10.1 相对 0.10.0 **仅改 sdk 依赖范围**（0.7.0→^0.7.1）；
- 升级后自验：`pnpm why @prism-obs/rrweb`（或 `ls node_modules/.pnpm | grep prism-obs+rrweb`）应只见 **2.4.0-prism.3 单实例**——见到 prism.2 就是双副本没收敛。

### 6.2 升级前的止血选项（可选，不升级 sdk/tauri 时的临时方案）

- **pnpm overrides 强制单实例**（tauri 暂不能动时的兜底）：package.json 加 `"pnpm": { "overrides": { "@prism-obs/observer-sdk": "0.7.1" } }` 后重装——强制 tauri 0.10.0 的依赖边也解析 0.7.1（0.7.1 相对 0.7.0 仅改 rrweb 钉版，API 完全兼容）；
- **关切片回同步路径**：`initTauri` 传 `recording: { mutationSlice: { enabled: false } }`——逐字回到上游同步行为，warn 归零，代价是放弃 P27 削峰收益；
- **client-log 按文案去重**：宿主 `wrapConsole` 加一个按消息前缀的去重窗口（约 3 行）——只压日志管道，**不压**录制流与 DevTools 刷屏。

**推荐直接双包升级**——止血档是为「升级排期等不了」准备的。

### 6.3 存量数据说明（升级前必读）

- 修复前被 `-1` 弃录的节点**从未写入任何 segment 文件**——数据永久缺失，升级**不可回补**；
- 历史会话回放仍按当时录到的内容呈现（缺行持续存在，不因升级改变）；
- **零迁移**：`prism-session` bundle 契约与事件格式零变更（fork 74aab78 仅触碰采集行为，未动 rrweb-snapshot 序列化格式与 bundle 任何字段），新旧会话互放兼容——walk 吸收产出的 `nextSibling=null` append-at-end 由既有 rrweb 2.x 回放器的 appendChild 分支消费（replay/index.ts L1772-1785）。

## 7. A/B 量化归因：并轨 P27 阶段 4（一次实测两用）

bug 单 §四 的量化诉求、七A 的成本归因诉求、P27 阶段 4 验收，三方合流为一次三腿实测（配方 = [P27 测试流程](../测试/P27-测试流程.md) §2-§8，同机同场景）：

| 腿 | 配置 | 回答什么 |
| --- | --- | --- |
| 切片腿 | sdk 0.7.0 + tauri 0.10.0，缺省（切片开） | 现网基线：warn 条数、ms/s、长任务数/max |
| 对照腿 | 同一安装仅翻转 `recording.mutationSlice.enabled=false` | 切片放大倍数 = 两腿差值（上游同步口径） |
| 修复腿 | **sdk 0.7.1 + tauri 0.10.1**（换包重装），缺省 | 修复效果：warn 归零 + 回放行序完整性核对 |

实操口径：① 腿1/腿2 **无需重装**——同一 0.7.0 安装仅翻 initTauri 配置（P27 测试流程 §3 配方）；② 修复腿是**换包重装的顺序腿**（0.7.0 与 0.7.1 无法同机并存，除非 overrides/alias），同机逐腿跑即可；③ 跨腿无非受控变量——0.7.1 相对 0.7.0 仅钉版差异、0.10.1 相对 0.10.0 仅依赖范围差异；④ 腿1/腿2 测得的是**修复前**放大倍数（bug 单问的正是现网版本的定量）。

指标口径：warn 条数（宿主现成通道——**client-log 落盘文件按文案统计**，bug 单 §七 自提，2026-12-08 部署以来的数据即可作升级前基线）、归一化 ms/s + 长任务数/max（七A sourcemap 区域法）、回放端逐帧核对滚动时段无缺行/无持久错位。产出互落：上游侧 `docs/回执/`，宿主侧建议镜像到 `docs/observer-recording/`（沿用日期前缀命名，与 bug 单及 trace 归因文档惯例一致）。

## 8. 验证记录（上游侧）

| 项 | 结果 |
| --- | --- |
| 红测试复现 | jsdom + manual yield 跨批插 X：`warn ×2`（X 绊倒 n2 → 被弃录的 n2 级联绊倒 n1），与宿主机理逐字吻合 |
| 修复验证 | 同场景金标等价 `sliced ≡ sync`（canonicalize 逐字段）；jsdom **27/27** 全绿（原 25 用例零回归，契约比对 agent 实跑复现）；tsc 0 错 |
| 热区守卫 | hotzone-diff L1（上游零提交），exit 0 |
| 发版 | `@prism-obs/rrweb@2.4.0-prism.3`（tag prism，shasum `e60f88c6…`，npmjs 实查）+ `@prism-obs/observer-sdk@0.7.1`（dependencies 实查=prism.3）+ `@prism-obs/observer-tauri@0.10.1`（依赖范围 ^0.7.1）；demo console `pnpm build` + sdk vitest 20/20 绿 |
| 运行时冒烟 | demo console（同 el-table-v2 组件族 + 同缺省切片）滚动会话列表场景留待阶段 4 与宿主 A/B 同批做 |

## 9. 请宿主侧做的事

1. **双包升级**（§6.1）：`pnpm add @prism-obs/observer-sdk@^0.7.1 @prism-obs/observer-tauri@^0.10.1`，自验 `pnpm why @prism-obs/rrweb` 单实例 prism.3；
2. 升级前如需基线数据：client-log 落盘文件按「Couldn't find mirror id for nextSibling」统计条数（现成通道，同时就是 §7 腿1 基线）；
3. 按 §7 三腿跑一轮实测（配方 §2-§8），产出互落到双方 `docs/`（§7 末段路径约定）；
4. bug 单 §八 联系人补全后回链本回执（镜像建议：宿主 `docs/observer-recording/2026-12-10-rrweb-mirror-id-nextSibling-bug回执（致bond-sat）.md`）。
