# 2026-12-08 rrweb MutationBuffer 主线程削峰：fork 内时间切片（上游 fork 改造提案 v3）

| | |
| --- | --- |
| 状态 | v3 修订稿（按上游回执 §6 十一项 + 附录 B 终版归因全面修订，回传 prism 验收） |
| 提案方 | bond-sat-frontend 宿主团队 |
| 针对 | 上游回执 `P27-主线程削峰-核验回执（致bond-sat）.md`（G6/G1/G3/G5/G8/H1/H5/H6/H7 + 基线改判）· 附录 B 终版归因 |
| 基线 | **rrweb@2.4.0**（上游 D5=B 改判；v2 的 2.1.4 拍板 D14 作废）· 锚定方式改**热区文本锚**（2.4.0 bundle 重排，行号无对齐意义） |
| 归因口径 | **v2 全部 692ms 主张作废**（附录 B 终审判决①）；rrweb 真实份额 3.9-6.8%（采样×名集交集，205733）；卡顿大头 EP 41.8%（bond-sat 独立立项，不在本提案范围） |
| 补证③ | **通过**（上游已判 ✅）· 采集协议 `2026-12-08-P27补证③trace重采协议.md` · 三轨（trace/采样/埋点日志）已对齐 |
| 宿主测量补丁 | `patches/rrweb@2.1.4.patch` v2（hash=e6e7e5fd）：**v1 批级 T0 埋错位（附录 B 缺口①）已修正**——T0 移至 `processMutations` 入口，dur 覆盖收集+组包+序列化全程 |

---

## 0. 拍板结论（v3 裁决表，承接 v2 D1-D17）

| # | 拍板 | v3 修订 |
|---|---|---|
| D1 | 主路径=fork 内双切片 | 维持 |
| D2 | 回放端守卫为启发式非不变式 | 维持 |
| D3 | sdk 收编 fork 为 dependencies，**精确钉版本不带 caret** | 维持（版本号随基线改 `2.4.0-prism.1`） |
| D4 | drainSync 同步内嵌 stopFn | 维持 |
| D5 | rrweb 键 `asyncMutationProcessing` / sdk 键 `mutationSlice` | 维持（上游补证①已确认 main 零占用） |
| D6 | 批界保持 | 维持 |
| D7 | finalize 打戳默认，collect 留参 | 维持 |
| D8 | scheduler.yield→MessageChannel→setTimeout 降级链；禁 queueMicrotask/rIC | 维持 |
| D9 | ~~bail 跨会话重排队~~ | **整条删除**（G3/基线改判连带：2.4.0 bail 已替换为 warn+丢弃，切片丢弃语义与现版对齐，deferredAdd 机制不存在了） |
| D10 | 分级预算爬梯 8/16/32/48ms，永不 ∞ | 维持 |
| D11 | mutationBuffers 泄漏 Star 项 | 维持 |
| D12 | 上游影子轨道 | 维持（PR 材料按 2.4.0 算法重写） |
| D13 | finalizeSession 用 `finalizing` 重入守卫 | 维持 |
| D14 | ~~fork 基线钉 2.1.4~~ | **作废**（基线改判 2.4.0，见 §1） |
| D15 | 承重接线 S5/S6/T3 | 维持 |
| D16 | 取消 pnpm bundle patch 载体，fork 物化前置 | 维持（宿主测量补丁 patches/rrweb@2.1.4.patch 是另一回事——纯测量、随 fork 交付拆除，见 §9） |
| D17 | 组包段切片 + 终段原子 + 实测进验收门 | 维持 |
| **D18（新）** | **G6 修复：`resumePipeline` 的 `hasCollected()` 分支删除** | 收集态非空且队列空 = 塌缩竞态残留，**不开空会话**，收集态留待下一批真实 mutation 的会话自然带出（原版语义：收集态本就跨批累积、emit 时统一清，无泄漏） |
| **D19（新）** | **G1 修复：drainSync 超时路径 inline 补完 case4/5，语义=不丢条目** | 超时补完无界声明，量级有实测支撑：组包尾部段（styleDiff stringify+派发）在 1.36MB/9425-adds 最大批直测 ≤10ms（宿主 v1 埋点恰好孤立了该段），drainBudgetMs=50 覆盖后残余条目通常已排空 |
| **D20（新）** | **G5 修复：T1 golden 引入塌缩白名单 + 塌缩专项用例** | 见 §8.1 T1b/T1c |
| **D21（新）** | **G8 修复：escalateCheck 伪代码级完整定义** | 见 §5 闸① |
| **D22（新）** | **H5 执行：应急桥整节删除** | §9 对应位置已移除；宿主测量补丁不属应急桥（纯测量不改行为，不触 D16） |
| **D23（新）** | **H6 执行：验收门改 `enabled:false` A/B 同机同场景差值归因** | 见 §8.3；diag 增 per-phase 计时 |
| **D24（新）** | **H1 结案：case0 逐条预算降级为可选加固** | 宿主实测单条慢样本 max 10ms（24 条 ≥2ms，live-walk 候选 10 条 max 10ms，零 ≥50ms）——爬梯预算余量充足 |
| **D25（新）** | **预期管理（附录 B 终审判决③）** | P27 收益上界 ≈ 长任务时长 4-7%；价值定位=消除 74-212ms 同步突发 + 批界保持零影响面 + 高频场景兜底；**卡顿大头 EP 41.8% 由宿主独立立项**（row-update-flash 动画 ×7 页实锤 + za 深递归 + 数据量 13 万 adds/5min），不在本提案范围、不构成对 P27 的验收约束 |
| **D26（新）** | **H7 执行：S0 = types.ts `RecordingOptions` 加 `mutationSlice` 键（前置于 S1）** | 上游已实施 D8/D9，v3 仅同步编号 |

---

## 1. 问题定义（v3 口径）

bond-sat（Tauri+Vue3，observer-sdk 0.6.0 + observer-tauri 0.9.0，产线 rrweb@2.1.4，升级目标 fork `@prism-obs/rrweb@2.4.0-prism.1`）生产环境 trace（205733，60.1s，主线程采样 20.8 万样本，三轨仪表随包）实证：

- 长任务 65 个（>50ms）累计 9.2s / 40s 交互期；最大 996ms，由 `transitionend`（873ms）派发引爆；
- 构成：**EP+Vue runtime 41.8%（主犯，宿主独立立项）** · 其他 app+原生 ~41% · GC 3.6% · **rrweb 3.9-6.8%**；
- rrweb 特征：**阵发同步突发**——9 次 >80ms 单块（max 212ms）全部锚定 `processMutations`/`emit`（sourcemap + minify 名集双验证），mutation 流量实测 130,754 adds / 5min（~435 条/s），单批最大 9425 adds / 1.36MB；
- **削峰需求不变**：`processMutations` 在 2.4.0 仍同步一把梭（上游实查），同步突发在交易桌面的操作瞬间仍造成可感冻结；
- **v2 口径作废声明**：「单批 692ms」为容器重复计数产物（FunctionCall 嵌套父调用 dur 重复计入），非实测；`⌈692/8⌉≈87 tick` 等派生推导一并作废，tick 数量级估算改用 212ms 批 ÷ budgetMs。

## 2. 方案总览（骨架不变，标靶换 2.4.0）

fork（`@prism-obs/rrweb`，基线 **2.4.0**）内改造 MutationBuffer：

1. **Phase1 收集切片**：`processMutations` 改 intake 队列驱动器，逐条按预算消费（收集态实例字段本就跨批存活，零额外状态）；
2. **Phase2 emit 会话化切片**：2.4.0 的 emit 已重构为**内联序列化主循环**（pushAdd/DoubleLinkedList/bail 已删除，新增 `missingParents`/`droppedSet`/`removesSubTreeCache`/`ancestorBad` 承载去重语义）——组包主循环拉为多 tick 状态机：`mapRemoves → movedSet → addedSet → texts → attributes` 五段逐段续扫，**仅终段（filters+装配+九字段清空+mutationCb）原子**；
3. **P27-K1 批界保持**：切片只改时间分布不改事件流形态，一批一 payload；texts→attributes 排空顺序锁定（genTextAreaValueMutation 反写 `this.attributes` 的副作用链在 2.4.0 仍在，上游实查确认）；
4. **intake 挂起**：会话在飞新批整批 FIFO 入队；快速路径=无会话时小批首 tick 同步吃尽零让渡；
5. **三道闸**：水位分级爬梯闸 / stop 限时同步排空闸（drainSync）/ 冻结锁闸；
6. **开关缺省**：rrweb option `asyncMutationProcessing` 缺省=原路径逐字零 diff；sdk 键 `mutationSlice` 缺省注入 `enabled:true`，bond-sat 升级即得，可配关。

改造面：fork ~6 函数 ~180 行（2.4.0 内联化后比 v2 的 ~220 行更少：bail/deferredAdd 全套消失）+ `mutation-scheduler.ts`；sdk 6 处（含 S0）；tauri 3 处；bond-sat 2 处可选。

## 3. 文件：函数级改动清单（2.4.0，热区文本锚定）

> 锚定口径：2.4.0 bundle 重排，行号无意义；以下锚文本以 `processMutations = (mutations) =>`、`console.warn("Couldn't record new node`（bail 替代处）、`freeze() {`/`unfreeze() {`/`lock() {`/`unlock() {` 等**特征串**定位，fork 物化（P27-a 首日）现场重导并回填本表。

### 3.1 fork（源码 `packages/rrweb/src/records/mutation.ts`）

| # | 落点（文本锚） | 改动 |
|---|---|---|
| F1 | `processMutations` 箭头函数体 | 队列驱动器：`stopped`→丢；会话在飞→整批入队 + `escalateCheck()`；`!enabled`→原路径逐字（`mutations.forEach(this.processMutation); this.emit()`）；否则 `beginSession([mutations])` + `runSliceTick()`（首 tick 同步启动）。入口起 `__p27T0` 计时（v2 patch 已验证该口径），出口统一上报批级 stats |
| F2 | `emit` 主循环（2.4.0 内联序列化） | 拆 `beginSession`/`advance`/`finalizeSession`：组包主循环按 **mapRemoves → movedSet → addedSet → texts → attributes** 五段状态机续扫（`iterCursor`/`packIdx` 游标跨 tick 存活于会话态）；**终段（filters 折叠 + payload 装配 + 九字段清空 + `mutationCb(payload)`）原子**；texts 段完全排空才进 attributes 段（genTextAreaValueMutation 反写副作用序）；空 payload 早退不清收集态（原版语义保留，G6 修复的前提） |
| F4 | init 键表白名单 | 追加 `asyncMutationProcessing`（无键走原路径零 diff） |
| F5 | `unfreeze`/`unlock` | 直调 emit 改路由 `resumePipeline()`（含 finalizing/draining/stopped 守卫）；置位逻辑不动 |
| F6 | record 返回的 stop 闭包 | handlers.forEach 断连后、`processedNodeManager.destroy()` 前插 `mutationBuffers.forEach(buf => buf.drainSync(opts))`；先置 `stopped=true`；挂 `stop.__prismScheduling = { dropped, escalateHistogram, pendingSlices, phaseHistogram }` |
| F7 | wrappedEmit / mutationCb 打戳区 | 可选 `timestampMode:"collect"` 用（D7 默认 finalize 打戳）；锚点 fork 物化时现场导 |
| F8 | 新文件 `mutation-scheduler.ts` | yield 原语链、爬梯阈值、tick 助手、MessageChannel 单例 |
| F10 | 新增 `drainSync` | 见 §4 完整规格（G1 三点全修） |
| ~~F3~~ | ~~bail → addList 重排队~~ | **作废**（2.4.0 bail=warn+丢弃，切片超时丢弃语义与现版自然对齐） |

### 3.2 observer-sdk

| # | 落点 | 改动 |
|---|---|---|
| **S0（新，承重）** | `src/types.ts` `RecordingOptions` | 加 `mutationSlice?: {...}` 键（**宿主入参通道**——v2 的 S1 把键放 `RecordTuning` 返回类型上，透传链编译不过，上游 D8/D9 已实施，v3 同步编号） |
| S1 | recording-profile.ts `RecordTuning` | 加 `mutationSlice` 键（返回侧类型，S0 之后） |
| S2 | `resolveRecordOptions` | 组装映射；**循 domBlocks 既有模式：PRESETS spread 之后写入**（宿主显式恒生效、full 档也生效）；缺省 `enabled:true` |
| S3 | segment-recorder.ts | stop()/stopSync() 零改动（drainSync 在 stopFn 同步段）；**type:6 队列深度/爬梯档位/per-phase 计时遥测 soak 必选**；stop 后读 `stop.__prismScheduling` 转发诊断事件 |
| S4 | segment-recorder.test.ts | `vi.mock("rrweb")` → `vi.mock("@prism-obs/rrweb")`；既有用例全绿 + 新增（§8.2） |
| S5（承重） | segment-recorder.ts:1 | `import { record } from "rrweb"` → `"@prism-obs/rrweb"` |
| S6（承重） | vite.config.ts | `external: ["rrweb"]` → `["@prism-obs/rrweb"]` |

### 3.3 observer-tauri

| # | 落点 | 改动 |
|---|---|---|
| T1 | index.ts `InitTauriOptions`（实际 :34-84，v2 的 :58-80 定位表述错，B1 已纠正） | 加 mutationSlice 透传 |
| T2 | index.ts new SegmentRecorder | 透传 recording |
| T3（承重） | package.json + vite.config.ts | 删 peerDependencies.rrweb、devDeps 改 fork、external 摘 "rrweb"（两仓 autoInstallPeers:true，不摘则下游永被装上游 rrweb） |

### 3.4 bond-sat（可选 hardening）

B1 `prism-recording-config.ts` 三型加 mutationSlice 键+白名单校验；B2 `observer-recording.ts` initTauri 加字段。最小接入=只升 sdk 版本（vue-tsc 过即发版）。

## 4. 切片核心伪代码（v3，按 2.4.0 重写；G6/G1/G8 全修）

```ts
// 实例字段（新增）
sliceOpts; pendingBatches=[]; session=null;
finalizing=false; draining=false; stopped=false;
diag={ dropped:0, escalateHistogram:[0,0,0,0], phaseHistogram:[[0,0,0,0,0,0],[0,0,0,0,0,0]] };

// G8 修复：escalateCheck 完整定义
escalateCheck() {
  // 入队时调用；档位=队列深度或滞龄任一越限取高
  const depth = pendingBatches.reduce((n,b)=>n+b.length, 0);
  const delay = now() - (pendingBatches[0]?.enqueuedAt ?? now());
  let lv = 0;
  if (depth > this.sliceOpts.maxPendingRecords || delay > this.sliceOpts.maxQueueDelayMs) lv = 3;
  else if (depth > this.sliceOpts.maxPendingRecords/2 || delay > this.sliceOpts.maxQueueDelayMs*2/3) lv = 2;
  else if (depth > this.sliceOpts.maxPendingRecords/4 || delay > this.sliceOpts.maxQueueDelayMs/3) lv = 1;
  this.diag.escalateHistogram[lv]++;
  this.escalationLevel = lv;   // runSliceTick 每次消费前重算（队列排空自然回落 L0）
}

processMutations = (mutations) => {
  if (this.stopped) return;
  if (this.session) { this.pendingBatches.push({mutations, enqueuedAt: now()}); this.escalateCheck(); return; }
  if (!this.sliceOpts.enabled) { mutations.forEach(this.processMutation); this.emit(); return; }
  this.beginSession([mutations]); this.runSliceTick();
};

beginSession(batches) {
  this.session = { batches, batchIdx:0, recordIdx:0, phase: batches.length?"collect":"pack",
                   step:0, cursor:null, packIdx:0, startedAt:performance.now() };
  /* 2.4.0 内联主循环的工作态（missingParents 等）随会话态管理，物化时按实际结构落位 */
}

runSliceTick = () => {
  const s=this.session;
  if (!s || this.finalizing || this.draining) return;
  if (this.stopped) { this.finalizeSession(); return; }
  if (this.frozen || this.locked) return;
  const lv = this.escalationLevel ?? 0;
  const deadline = performance.now() + Math.min(this.sliceOpts.budgetMs + LADDER[lv], this.sliceOpts.maxTickMs); // 8/16/32/48
  let done;
  try { done = this.advance(s, deadline); }
  catch (err) { this.handleSliceError(err); return; }   // 中止不出包、收集态全额保留
  if (done) this.finalizeSession();
  else Promise.resolve(this.yieldToMain()).then(this.runSliceTick);
};

advance(s, deadline): boolean {
  // Phase1 收集：逐条预算消费（D24：单条实测 max10ms < 预算，case0 无需逐条预算——可选加固不做默认）
  while (s.phase === "collect") {
    const batch = s.batches[s.batchIdx];
    while (s.recordIdx < batch.length) {
      this.processMutation(batch.mutations[s.recordIdx++]);
      if (performance.now() >= deadline) return false;
    }
    if (++s.batchIdx >= s.batches.length) { s.phase = "pack"; break; }
    s.recordIdx = 0;
  }
  // Phase2 五段状态机（2.4.0 内联主循环切段；各段以游标记位跨 tick 续扫）
  switch (s.step) {
    case 0: /* mapRemoves 排空（removeNodeFromMap live-walk 逐条预算——可选加固，见 D24） */
            s.step=1; s.cursor=this.movedSet.values(); /* fallthrough */
    case 1: /* movedSet 循环：内联序列化（原 pushAdd 体）逐节点推进，cursor 续扫 */
    case 2: /* addedSet 循环：同上（missingParents/ancestorBad 过滤照抄现版） */
            s.step=3; s.packIdx=0;
    case 3: /* texts.map 切片（含 TEXTAREA 特判 genTextAreaValueMutation 反写 this.attributes）
               —— 本段完全排空才进 case4（副作用序锁定，上游确认 2.4.0 仍成立） */
            if (!排空 && 超预算) return false; s.step=4; s.packIdx=0;
    case 4: /* attributes.map 切片（styleDiff 双 stringify 在此，逐条推进可中断） */
            if (!排空 && 超预算) return false; s.step=5;
    case 5: return true;   // 终段就绪：filters 折叠已在逐条循环内完成，装配+清空+mutationCb 原子
  }
}

finalizeSession() {
  if (this.finalizing) return;                  // D13 再入守卫
  this.finalizing = true;
  const s = this.session; this.session = null;
  const payload = this.buildPayload(s);         // 原子终段
  if (非空) { this.clearCollectedState(); this.mutationCb(payload); }   // 清空先于 cb（原版次序）
  /* 空 payload 早退不清收集态（原版语义，G6 修复的前提） */
  this.finalizing = false;
  this.resumePipeline();                        // 尾部取批唯一入口
}

// G6 修复（D18）：hasCollected 分支删除
resumePipeline() {
  if (this.finalizing || this.draining || this.stopped) return;
  if (this.session) { this.runSliceTick(); return; }
  if (this.pendingBatches.length) { this.beginSession([this.pendingBatches.shift().mutations]); this.runSliceTick(); }
  /* 收集态非空但队列空：不开空会话（v2 的 hasCollected→beginSession([]) 是同步无限递归——
     空 payload 早退不清收集态 × 空会话组包仍空 × 再开。收集态留待下一批真实 mutation 的
     会话自然带出，符合原版跨批累积语义，无泄漏。 */
}

handleSliceError(err) { this.session=null; this.errorHandler ? this.errorHandler(err) : throw err; }

// G1 修复（D19）：drainSync 完整规格
drainSync(budgetMs) {
  this.draining = true;                          // finalize 尾部 resumePipeline 被挡 → 无双消费
  try {
    const deadline = performance.now() + budgetMs;
    // 故意绕过 frozen/locked（声明：stop 无条件冲刷，优于原版 frozen 态静默丢收集态）
    while (this.session && performance.now() < deadline) {
      if (this.advance(this.session, Math.min(deadline, performance.now()+this.sliceOpts.maxTickMs)))
        this.finalizeSession();                  // done 即 finalize，防 case5 幂等 true 忙等自旋
    }
    if (this.session) this.finishPackInline(this.session), this.finalizeSession();
    // ↑ G1.1 超时语义：inline 补完未排空的 texts/attributes（保持 texts→attributes 顺序），不丢条目；
    //   buildPayload/补完无 deadline 检查=声明"超时路径无界"，量级实测有界：尾部段（stringify+派发）
    //   在 1.36MB 最大批直测 ≤10ms（宿主 v1 埋点恰好孤立该段），风险可接受（G1.2 W8 口径改写）
    while (this.pendingBatches.length && performance.now() < deadline) {
      const b = this.pendingBatches.shift().mutations;
      b.forEach(this.processMutation); this.emit();   // G1.3：新入口（F2 拆分后 this.emit 原语义由
                                                       // beginSession+runSliceTick 组合承载；此处走
                                                       // 原路径收尾=直调原 emit 等价物）
    }
    this.diag.dropped = 剩余 records 总数; this.pendingBatches = [];
  } finally { this.draining = false; }
}
```

不变式（review 第一检查项）：①会话期新批整批入队；②每 tick 重查 frozen/locked/stopped/finalizing/draining，finalize 尾部为唯一开新会话入口；③**texts→attributes 段序锁定**；④收集态只在 finalize 原子段清空；⑤`resumePipeline` 无 `hasCollected` 分支（G6，结构性排除递归）。

## 5. 三道闸与参数表

**闸① 水位分级爬梯（G8 已定义，见 §4 escalateCheck）**：L1/L2/L3 判定式、回落时机（tick 消费前重算、排空自然回落）、直方图记录点（escalateHistogram 入队时 + stop 导出）全部落伪代码级。预算爬升 8/16/32/48（maxTickMs=48 硬顶），最坏单任务 ≤48ms + 单记录越界（实测 max 10ms）< 100ms 验收线。

**闸② 排空闸**：drainSync 内嵌 stopFn 同步段（sdk stop 链 :119→:124→:133 先于两个 await）；预算内 ≤50ms 新增阻塞；超时路径补完语义见 D19。

**闸③ 冻结/锁闸**：tick 挂起现场保留，frozen/locked 期新批照常入队，unfreeze/unlock 路由 resumePipeline。

**参数表**（rrweb 键 `asyncMutationProcessing` / sdk 键 `mutationSlice`）：

| 参数 | 默认 | 说明 |
|---|---|---|
| enabled | **true**（sdk 注入；rrweb 缺省 false=原路径） | 总开关/回滚，H6 A/B 验收的开关面 |
| budgetMs | **8** | L0 基础预算 |
| maxTickMs | **48** | 爬梯硬顶 |
| yieldMode | "auto" | scheduler.yield→MessageChannel→setTimeout(0) |
| maxPendingRecords | **50000** | 次闸（触顶=L3 非 ∞） |
| maxQueueDelayMs | **3000** | 主闸 |
| drainBudgetMs | **50** | stop 排空预算 |
| timestampMode | "finalize" | D7 |
| ~~deferredAddMaxSessions~~ | — | **随 D9 删除** |

热更新：start() 时 resolve、configure 对下一段生效；盘中热调不做。

## 6. P17/P26 交互（结论维持，上游已逐字核对）

stop 链零改动（drainSync 在 stopFn 同步段，先于两个 await）；健康自愈 `void this.stop()` 零改动；批界保持=每 MO 投递恰一次 mutationCb、空 payload 早退、FIFO 一批一 payload → 条数/字节 1:1 同形，P26 的 encodeBatch/append_events_raw/BufWriter/段轮转全按现节奏，Rust 零改动跑回归。唯一微差=payload 到达时刻后移 ≤会话时长。

## 7. 回放无损性（v3 口径）

**7.1 顺序**：payload 发射序=finalize 序=MO 投递序（FIFO 单飞）；W7 声明保留（lock 窗口 N 批合 1 payload vs 本方案 N 批 N payload，prism 不可达路径，上游 PR 材料必附）。

**7.2 mirror 一致性（2.4.0 读点现场重导）**：v2 的读点清单中，③⑤⑥维持语义（live-walk 收窄窗口 / TEXTAREA 移除兜底 / takeFullSnapshot finalizing 守卫），①②④随 bail/DoubleLinkedList 删除由 2.4.0 新结构（missingParents/ancestorBad）承载，fork 物化时按实际源码逐条复核并回填本节。

**7.3 时间戳**：发射序不变→单调；后移 ≤会话时长；collect 模式留后手默认关。

**7.4 H1 结案（D24）**：宿主 patch 直测单条 processMutation 慢样本 24 条（≥2ms），max **10ms**（live-walk 候选 10 条 max 10ms），**零 ≥50ms**——case0 逐条预算从必修降级为可选加固；爬梯预算余量充足。

## 8. 测试与验收

### 8.1 fork vitest

- **T1 批界等价 golden（G5 修正）**：budget=1 vs ∞ deep-equal **除 timestamp 与塌缩白名单**；白名单=「先加后删 × tick 边界」类用例（budget=∞ 出 add+remove 2 事件、budget=1 出 0 事件），逐用例声明预期差异；基线=上游 2.4.0 原路径；
- **T1b 塌缩专项（G5）**：tick 间手动移除节点的时序用例，断言「mirror 终态一致 + 事件流终态等价」，非逐字段相等；
- T2 intake 合流 FIFO；T3 freeze/lock/takeFullSnapshot 交错；T3b checkout 再入（D13）；T4 drainSync（超时丢尾/全保/零续段/无自旋/**inline 补完 texts→attributes 序**）；T6 爬梯按验收场景参数复演；T7 开关 off/存量组合零 diff；T8 errorHandler 中止不出包；T9 时间戳单调；T10 jsdom MO 冒烟；T11 组包段切片等价（数千条 style 批）；T12 ×5 切页+忙帧断言 escalateHistogram + **per-phase 直方图（H6）**；T13 detached DOM 钉住窗口；T14 move/live-walk 场景；
- CI gate：上游 `yarn retest`（fork 物化依据）全绿 + 快照零变更 + benchmark:mutation 无回归。

### 8.2 sdk/Rust

segment-recorder.test.ts 既有用例全绿 + 新增：**S0 组合用例（mutationSlice 经 RecordingOptions 入参 → resolveRecordOptions 输出，含 full 档显式生效——H7 回归）**、drain 产物入尾批、轮转排水、无键兼容、遥测形态；Rust commands.rs 21 + config.rs 2 复跑；examples/tauri-demo 回归。

### 8.3 bond-sat 验收锚点（**H6 改判：A/B 差值归因**）

1. **方法**：`mutationSlice.enabled=true/false` 同机同场景双跑，`[lt]` 长任务总时长差值 = P27 净收益（P14 先例）；复现配方：主窗 credit-all ↔ quote-remind-v2 连切 ×5 + 盘口滚动 30s；
2. **门**：差值显著（rrweb 份额段消失，diag per-phase 计时佐证 case1-4 tick 直方图归零段）；**不再设绝对 >100ms 门**（EP 41.8% 残余属独立立项，不构成对 P27 的否决通道）；
3. 事件流 diff：静态窗口段 diff=0 + mirror 终态 hash 一致 + 塌缩白名单计数 + 字节 diff <+1%；
4. 回放端：上游 replayer 放 fork 录制为标准验收姿势（prism console 仓语境，非 bond-sat——E1 纠正）；
5. 三条 stop 路径手测 + beforeunload 手测 + drainSync 实测耗时入报告；
6. 低配机含最低配产线终端；**预期管理入报告**（D25）：净收益上界 ≈ 该场景长任务时长的 4-7%，主要价值=消除 74-212ms 同步突发与微任务冻结段。

## 9. 发版与 bond-sat 接线

- **fork 物化（前置）**：fork rrweb-io/rrweb 于 tag **`rrweb@2.4.0`**，源码级提交 C1/C2/C3，走上游构建链产 dist，retest 为 gate，发 `@prism-obs/rrweb@2.4.0-prism.1`；
- **sdk 切换**：peerDependencies.rrweb 删 → `dependencies:{"@prism-obs/rrweb":"2.4.0-prism.1"}`（精确钉死，caret 漂浮 guardrail=只许 fork CI 发版）；S0/S5/S6 三承重件同批；
- **observer-tauri（T3）**：删 peer、devDeps 改 fork、external 摘 rrweb；
- **ops**：npm token 覆盖 `@prism-obs/rrweb` 读写（`docs/决策/npm-crates发布.md` 增补）；
- **bond-sat**：零 rrweb 条目（autoInstallPeers），sdk 切 dependencies 后升级即得；**注意 rrweb 2.1.4→2.4.0 行为差异回归**（bail 删除等，T10/T1 覆盖）；宿主测量补丁 `patches/rrweb@2.1.4.patch` 随 P27-c 拆除（patchedDependencies 版本漂移 pnpm 报错=天然 guardrail）；
- ~~应急桥~~：**已否决（D22/H5）**，本节不再包含。

**9.3 文档交付**：本稿 + `docs/决策/主线程削峰.md`（§0 裁决表按决策模板拆写）+ `docs/测试/P27-测试流程.md`；site/docs 版本锚点更新。

## 10. 上游影子轨道（C1/C2/C3 按 2.4.0 重写）

| Commit | 内容 | 去向 |
|---|---|---|
| C1 | 纯重构：emit 主循环拆段/会话态提升/unfreeze/unlock 收口；零行为变化（快照零变更+golden） | 上游 PR-1+fork |
| C2 | opt-in 切片：`asyncMutationProcessing`/scheduler/intake 队列/单飞守卫/**G6 修复（无 hasCollected 分支）**/drainSync（G1 语义）/per-phase diag | 上游 PR-2+fork |
| C3 | prism 私有：诊断计数/stop.__prismScheduling/版本脚本 | 仅 fork |

分支 `prism/2.4.0`；CI `git range-diff`+`git cherry` 防双基漂移；PR-2 材料必附：upstream/main 键名占用 grep（已补证①零命中）、W7 payload 边界差异声明、主/影 buffer 跨 tick 交错用例、trace 证据包（引 #1447/#749）。时间表 T0 fork 交付→+2 周 issue+PR-1→+4~6 周 PR-2→季度健康检查；12 周无回应 dormant；fork 不追 3.x。

## 11. 实施分期（2.4.0 基线重估）

| 阶段 | 内容 | 出口 |
|---|---|---|
| P27-a（2~3 周） | fork 创建于 **2.4.0** + C1/C2/C3 + vitest T1-T14 + 热区文本锚回填 §3.1 | T1 全绿；retest 基建就绪 |
| P27-b（1~2 周） | fork CI + retest gate + 发 2.4.0-prism.1（npm token ops） | gate 全绿 |
| P27-c（1 周） | sdk dependencies 精确钉 + S0/S5/S6 切换、tauri T3、两包发版、bond-sat 升级 | 升级即生效；**2.1.4→2.4.0 行为差异回归通过** |
| P27-d（1~2 周） | §8.3 A/B 差值归因验收 + 灰度全量 | rrweb 份额段消失（diag 佐证） |
| 宿主测量补丁拆除 | patches/rrweb@2.1.4.patch 随 P27-c 拆 | patchedDependencies 条目删除 |

## 12. 风险清单（v3）

1. intake 挂起不紧→终态清空抹中途进账：整批入队硬不变式，T2 专测；
2. 让渡原语退化 setTimeout clamp：tick 间隙直方图进诊断；
3. 爬梯失配：L3 48ms 仍致 3 帧级掉帧——escalateHistogram ≤L1 门保留（A/B 差值归因内）；
4. fork 升级冲突：patch 重放同一 diff、range-diff；上游同名能力落地即让位；
5. **2.4.0 内联主循环切段边界与现实现耦合度**：五段状态机的段边界需 fork 物化时按实际源码复核（上游架构变化表已给方向，但段间依赖细节以源码为准）；
6. **bond-sat rrweb 2.1.4→2.4.0 升级行为差异**（bail 丢弃语义等）：T10/T1 golden 覆盖，升级回归单独跑；
7. errorHandler 续段语义：T8 固化；
8. caret 漂浮 guardrail：精确钉死版本；
9. pendingBatches 钉住 detached DOM：上限=条数+时间闸（×5 瞬时 ~100MB 级数秒，有界无棘轮），T13 固化，type:6 队列深度遥测 soak 必选。

## 13. 补证③ 归档与采集协议

- 采集协议：`docs/observer-recording/2026-12-08-P27补证③trace重采协议.md`（采集前后 checklist + 埋点清单 + 补丁管理）；
- trace 原件（122-140MB ×4）不入 git，归档于本地 `D:\Downloads\Trace-2026120*.json` + 摘要行入本节：133600（dev 35.4s）/ 171312（UAT 46.7s，采样丢失作废）/ 201043（UAT 49.2s，采样合格）/ **205733（UAT 60.1s，全仪表，终版归因基线）**；
- 埋点日志 `logs/20261208/client.log`（[lt] 382 条 + [mutation] 批级/单条）与 trace 三轨已对齐（[lt] 64 条/9.5s/max995 ≈ trace 65 个/9151ms/max996）；
- **缺口①闭环**：宿主 patch v2（e6e7e5fd）已将批级 T0 移至 `processMutations` 入口（覆盖收集+组包+序列化全程），P27-c 前任一次采集即可产出真实批级 dur 直方图；v1 的 dur 数据作废，但**恰孤立了尾部段成本**（stringify+派发 ≤10ms/1.36MB 批）——已引用为 D19 超时补完无界声明的量级支撑；
- 采集环境：Windows 10 / bond-sales-UAT 生产包 / rrweb@2.1.4（patch af9e063c→e6e7e5fd）/ 采样档默认 / tauri.localhost 生产构建。
