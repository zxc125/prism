# CLAUDE.md

This file provides guidance to Claude Code (claude.ai/code) when working with code in this repository.

## 命令

包管理器为 **pnpm**（由 [src-tauri/tauri.conf.json](src-tauri/tauri.conf.json) 中的 `beforeDevCommand`/`beforeBuildCommand` 使用）。

| 任务 | 命令 |
| --- | --- |
| 仅启动前端 dev 服务器（端口 1520） | `pnpm dev` |
| 类型检查 + 构建前端到 `dist/` | `pnpm build` |
| 以开发模式运行完整 Tauri 桌面应用 | `pnpm tauri dev`（自动执行 `pnpm dev`） |
| 构建可安装的桌面安装包 | `pnpm tauri build`（自动执行 `pnpm build`） |
| Rust 检查/测试（在 `src-tauri/` 内执行） | `cargo check` / `cargo test` |

`pnpm build` 会先执行 `vue-tsc --noEmit` - 类型错误会导致构建失败。JS 测试仅 [packages/observer-sdk](packages/observer-sdk) 有（vitest，`pnpm --filter @prism-obs/observer-sdk test`，P17 引入）；Rust 测试为各 crate 的 `cargo test`。

## 平台演进方向

本项目正从「自录 + 回放工具」演进为**本地优先的前端观测平台**（支持 web / tauri 外部观测，闭环到「回放 + 诊断 + 导出/标注/分享」）。架构与阶段规划见 [docs/架构/](docs/架构/) 与 [docs/阶段路径/](docs/阶段路径/)。

五条锁定决策：
1. **本地优先** - Tauri App 当分析台（console），零云依赖，不建云后端 RUM。自托管私有云为 opt-in 拓扑（用户 own 数据，非 SaaS RUM），见 [P8](docs/阶段路径/P8-云端server抽取.md)。
2. **观测外部** - Web SDK（npm，单 tab）+ `tauri-plugin-observer`（多窗口对齐）：默认 HTTP sink -> console 本地 server；Tauri 侧可 opt-in 本地落盘（Local 模式泛化给外部应用，bundle 导出闭环回 console，见 [P16](docs/阶段路径/P16-外部应用本地落盘.md)）。
3. **闭环到回放+诊断** - 不做告警/生产 RUM；诊断 = 回放带 error/console/network 上下文 + 导出/标注/分享。
4. **交错事件模型** - error/console/network 以 rrweb plugin 事件（`type:6`）交错进同一条事件流，与 DOM 共享时间轴。
5. **fork 时刻跟踪上游** - prism 若为削峰（P27）fork rrweb（`@prism-obs/rrweb`），必须建立持续的上游跟踪机制而非一次性 fork：每月一次 diff 四个热区（`processMutations`/`emit`/freeze 族/`record` stop 闭包），triage 三档——逐字未变→记账不动 / 小改→评估重放成本 / 结构性重写（如 2.2.0 删除 `DoubleLinkedList`/`pushAdd` 改新算法，实测先例）→触发 re-anchor 决策点。安全红线：上游 CVE 修复无法 backport 时立即 re-anchor。上游发布节奏实测 ~2.7 版/月（2026-09~12 八个版本），热区重写可能发生，fork diff 重放预算按「2.1.x 线内=重放、跨 minor=重移植」计。

阶段路径：P1 分析端页面改造 -> P2 诊断信号采集 -> P3 sink 抽象 -> P4 Web SDK -> P5 Tauri Plugin -> P6 导出/标注/分享 -> P7 离线采集与 bundle 契约 -> P8 云端 server 抽取 -> P9 多租户与运营加固 -> P10 console 2.0 重设计 + 浏览器化 -> P11 官网与品牌 -> P12 官网 i18n -> P13 官网文档站 -> P14 录制事件量控 -> P15 手册小白化 -> P16 外部应用本地落盘 -> P17 段控制上收与性能加固 -> P18 导出to-file变体 -> P19 大文件回放性能 -> P20 外部落盘根自定义 -> P21 会话列表表格化与视觉统一 -> P22 会话用户归属与会话级启停 -> P23 落盘保留期自动清理 -> P24 一键打包上传 -> P25 导出流式化与压缩交付 -> P26 录制链路内存治理 -> P27 主线程削峰。各阶段实现细节见 [docs/阶段路径/](docs/阶段路径/)，架构方案见 [docs/架构/](docs/架构/)，品牌见 [docs/品牌/](docs/品牌/)。

**进度**：P1-P12 全部 ✅；P13 官网文档站 Phase 1 ✅（[方案](docs/架构/官网文档站（方案）.md) · [P13](docs/阶段路径/P13-官网文档站.md)）；P14 录制事件量控 ✅（A/B + 发版 + 实测 + 3.3 手册 ✅；2.3 手动对照以 3.1 实测覆盖收口（2026-11-20 用户拍板），[P14](docs/阶段路径/P14-录制事件量控.md)）；P15 手册小白化 ✅（[P15](docs/阶段路径/P15-手册小白化.md)，全链路 live run 留手动场景）；P16 外部应用本地落盘 ✅（[P16](docs/阶段路径/P16-外部应用本地落盘.md)，实测 + 发版 crates 0.2.0 / npm 0.3.0）；P17 段控制上收与性能加固 ✅（[P17](docs/阶段路径/P17-段控制上收与性能加固.md)，上游含发版 crates 0.2.1（+0910 补丁 0.2.2：`export_session` async 化）/ npm 0.3.0·0.4.0 + 下游对接验收完成 2026-09-10）；P18 导出 to-file 变体 ✅（[P18](docs/阶段路径/P18-导出to-file变体.md)，发版 crates 0.3.0 / npm 0.5.0，2026-09-10）；P19 大文件回放性能 ✅（[P19](docs/阶段路径/P19-大文件回放性能.md)，落地 + 运行时验收通过 2026-09-10；Phase D 延后）；P20 外部落盘根自定义 ✅（[P20](docs/阶段路径/P20-外部落盘根自定义.md)，subagent 独立复核零问题 + 发版 crates 0.4.0，2026-09-17；bond-sat 依赖锁定回改已随其锁 0.5.0 收敛，2026-10-21 实查确认）；P21 会话列表表格化与视觉统一 ✅（[P21](docs/阶段路径/P21-会话列表表格化与视觉统一.md)，el-table-v2 通道台账 + 时长语义修复 + EP 字体统一 + 批量删除，subagent 独立复核零阻断，2026-09-17）；P22 会话用户归属与会话级启停 ✅（[P22](docs/阶段路径/P22-会话用户归属与会话级启停.md)，sdk `SessionMeta.user` + controller 会话级启停 + 插件 meta 注入/stop 只补 endedAt + console 用户列，/regress 复核与用户实测 + 发版 npm 0.4.0·0.6.0 / crates 0.5.0，2026-09-18；bond-sat 依赖锁已回改 0.5.0，2026-10-21 实查确认）；P23 落盘保留期自动清理 ✅（[P23](docs/阶段路径/P23-落盘保留期自动清理.md)，storage `enforce_retention_protect`（protect 名单 + 孤儿维）+ 插件 `ObserverConfig.retention` 清扫线程，/regress fresh subagent 复核（「双清扫不重叠」失实已修为同根拓扑）+ 发版 crates 0.2.0/0.6.0，2026-10-21；bond-sat 联调回执已收 2026-11-04，运行时场景 5.1–5.7 留手动）；P24 一键打包上传 ✅（[P24](docs/阶段路径/P24-一键打包上传.md)，P16 遗留「真需求出现再议」的手动腿兑现：sdk `uploadBundle`/`OfflineController.upload` + observer-tauri `uploadSessions`（串行+逐会话回执）+ server 请求侧 gzip/`whoami requestGzip` 协商 + demo 一键按钮 + console 导入通道托盘（拖放/多选/逐文件状态机）+ 文档落差 ×7 收敛，spec→impl→regress 全过：subagent 独立复核无阻断 + 4 条建议已修 + 发版 npm sdk 0.5.0 / tauri 0.7.0 registry 可拉取 + 运行时实测通过（2026-11-04；实测修复 CORS 预检 Content-Encoding 等 3 处，见 P24 修复记录））；P25 导出流式化与压缩交付 ✅（[P25](docs/阶段路径/P25-导出流式化与压缩交付.md)，storage `write_export_bundle_streaming` 流式导出（内存 O(缓冲+最长事件行)，GB 级会话不再 10GB 峰值）+ 插件 `export_session_to_file` `compress` opt-in `.json.zst`（缺省 false 保 console 闭环；0.7.0 起含 C 依赖 zstd-sys，披露见插件 README），/regress fresh subagent 零阻断 + 8 agents 正反论证改判单版三包/B′ 两阶段接线 + 发版 crates 0.3.0/0.7.0 / npm 0.8.0（2026-11-18）+ /fix db9a76a D12 浏览器腿（server zstd 嗅探解压 + 浏览器字节透传）；bond-sat B′ 两阶段联调回执已收 2026-11-20，阶段二回导 console 经 /fix 修复后通道）；P26 录制链路内存治理 🚧（[P26](docs/阶段路径/P26-录制链路内存治理.md)，下游 bond-sat 2026-11-19 提案转上游正式阶段：⑤ 插件 `append_events_raw` raw 字节直写 + `Session` 常驻 BufWriter 段句柄（宿主零 serde 值树，治高频分配 churn 的堆碎片棘轮——宿主实测 6.6GB/8h）+ ⑥ SDK 段级轮转旋钮 `maxSegmentDurationMs`/`maxSegmentBytes`（缺省关闭）+ ⑦ `flushIntervalMs` 透传；storage 零发版；33 条提案主张上游核验 30 确认/3 细出入/0 推翻 + impl/两轮回归/终审论证（10 agents 正反对抗 5 议题全维持）全过 + 发版 crates 0.8.0 / npm 0.6.0·0.9.0 registry 可拉取（2026-11-20）——余 6.4 宿主联调 8h RSS 归因终审）。下表只列「是什么 + 1-2 个核心指针 + 验证状态」，实现细节归各阶段文档（零信息丢失，已逐一核对指针落在对应 P 文档内）。

| 阶段 | 主题 | 关键产出指针 | 验证 |
| --- | --- | --- | --- |
| P1 | 分析端页面改造 | 源监控机架 + 会话浏览器 + 诊断信号流 | — |
| P2 | 诊断信号采集 | error/console/network hook，`type:6` 交错进事件流 | — |
| P3 | sink 抽象 | [sink.ts](src/composables/sink.ts) `Sink` 接口 + `TauriSink` | — |
| P4 | Web SDK | [ingest.rs](src-tauri/src/ingest.rs) + [packages/observer-sdk](packages/observer-sdk)（`@prism-obs/observer-sdk` · ✅ [npm](https://www.npmjs.com/package/@prism-obs/observer-sdk) 0.1.0） | — |
| P5 | Tauri Plugin | [plugins/tauri-plugin-observer](plugins/tauri-plugin-observer) Local/Remote 双模式 · ✅ [crates.io](https://crates.io/crates/tauri-plugin-observer) + [npm](https://www.npmjs.com/package/@prism-obs/observer-tauri) `@prism-obs/observer-tauri` 0.1.0 | — |
| P6 | 导出/标注/分享 | session 级 `annotations.jsonl` + 单文件 bundle（`format: prism-session`） | — |
| P7 | 离线采集 + bundle 契约 | [bundle.ts](packages/observer-sdk/src/bundle.ts) + [bundle-规范.md](docs/架构/bundle-规范.md) + 路径穿越防护 | `cargo test` 9 |
| P8 | 云端 server 抽取 | [crates/observer-storage](crates/observer-storage) + [crates/observer-server](crates/observer-server) + [backend.ts](src/composables/backend.ts) | `cargo test` 13 |
| P9 | 多租户运营加固 | per-tenant 配额/保留 + gzip + 服务端 redact + 限流 | `cargo test` 45 |
| P10 | console 2.0 + 浏览器化 | App shell + 视觉刷新 + [tauri.ts](src/composables/tauri.ts) 抽象 + `--web-dir` 静态托管 + `/whoami` | `cargo test` 52 |
| P11 | 官网与品牌 | [site/](site/) 12 节 + 菱形折射 logo + GH Pages 上线 + 全库改名 `prism` | `cargo test` 53 + site build |
| P12 | 官网 i18n | [useLang](site/src/composables/useLang.ts) + zh-CN/en 字典 + 13 组件接 `t()` | `vue-tsc` 0 + site build 184.7KB |
| P13 | 官网文档站 | VitePress 接管 `site/` + 5 篇手册（web/tauri/deploy）zh/en · [方案](docs/架构/官网文档站（方案）.md) | Phase 1 ✅ `vitepress build` 通过 |
| P14 | 录制事件量控 | [recording-profile.ts](packages/observer-sdk/src/recording-profile.ts) 三档预设 + `domBlocks` 免录区 · [方案](docs/架构/录制事件量控（方案）.md) · [测试流程](docs/测试/P14-测试流程.md) | ✅ A/B ✅ 三包 typecheck 0 错 + build ✓；3.2 ✅ npm 0.2.0×2；3.1 ✅ 实测（报价 mutation -100%）；3.3 ✅ 手册随 P15；2.3 以实测覆盖收口（2026-11-20 用户拍板） |
| P15 | 手册小白化 | [site/docs/](site/docs/) zh/en ×5 重写加深（五段式 + 选项全集表 + recording 量控章节）+ examples README ×2 · [P15](docs/阶段路径/P15-手册小白化.md) · [测试流程](docs/测试/P15-测试流程.md) | `pnpm build:site` ✅ 死链 0；fresh subagent 契约比对 ✅（5 处失实已修） |
| P16 | 外部应用本地落盘 | 插件 [commands.rs](plugins/tauri-plugin-observer/src/commands.rs) Local 限定 list/export 只读命令 + `ObserverConfig` source/appId · [observer-tauri](packages/observer-tauri) `initTauri(mode)` + TauriSink 下沉 · [方案](docs/架构/外部应用本地落盘（方案）.md) · [测试流程](docs/测试/P16-测试流程.md) | `cargo test` 5+22+31 全过 · subagent 契约复核 + 3.2 实测 ✅ · 发版 crates 0.2.0 + npm 0.3.0 |
| P17 | 段控制上收与性能加固 | [segment-recorder.ts](packages/observer-sdk/src/segment-recorder.ts) `signal()` + flush 串行化 · [observer-tauri](packages/observer-tauri/src/index.ts) controller 手动档（`startSegment`/`stopSegment`/`signal`/`active` + `gating: "manual"`）· 插件 `append_events` async 化（脱主线程；`export_session` 同类遗漏由 0.2.2 补，含 console 自有命令）· [方案](docs/架构/段控制上收与性能加固（方案）.md) · [测试流程](docs/测试/P17-测试流程.md) | ✅ cargo test 5 + vitest 3 + console/site build ✅ + subagent 复核全过 · 发版 crates 0.2.1+0.2.2 + npm 0.3.0·0.4.0 · 下游对接验收完成 2026-09-10 |
| P18 | 导出 to-file 变体 | 插件 `export_session_to_file`（async + spawn_blocking + `.tmp` 原子写，Local 限定）+ [observer-tauri](packages/observer-tauri/src/index.ts) `exportSessionToFile` · [方案](docs/架构/导出to-file变体（方案）.md) · [测试流程](docs/测试/P18-测试流程.md) | cargo test 8 + vitest 3 + console/site build ✅ + subagent 复核（1 阻断已修）· 发版 crates 0.3.0 + npm 0.5.0（2026-09-10）|
| P19 | 大文件回放性能 | 读路径分段化（[bundle.rs](crates/observer-storage/src/bundle.rs) `read_session_meta`/`read_segment_json`/`read_session_signals_json` + raw IPC）+ 回放按需加载（[usePlayer.ts](src/composables/usePlayer.ts) 懒建/回收 Replayer、`activeAt` 按 label 去重、预览态 seek、信号流虚拟滚动、废弃播放中纠偏）· [方案](docs/架构/大文件回放性能（方案）.md) · [测试流程](docs/测试/P19-测试流程.md) | ✅ storage 33 + server 23+9 + vitest 3 + 两轮 subagent 复核（首轮 3 严重已修）+ 运行时验收（用户实测；172MB 首屏 14.8KB/31ms，全片 play() 11.6万→27）· Phase D 延后 |
| P20 | 外部落盘根自定义 | 插件 `ObserverConfig` `dir_base`/`dir_name`（[config.rs](plugins/tauri-plugin-observer/src/config.rs) `DirBase` 枚举）+ [storage.rs](plugins/tauri-plugin-observer/src/storage.rs) `recordings_root_with`（原函数委托保留，console 13 处调用点零改动；切根不迁移）· [方案](docs/架构/外部落盘根自定义（方案）.md) · [测试流程](docs/测试/P20-测试流程.md) | ✅ 插件 11 + storage 33 + server 32 全绿 + build:site ✅ + subagent 独立复核零问题 · 发版 crates 0.4.0（2026-09-17） |
| P21 | 会话列表表格化与视觉统一 | [SessionList.vue](src/components/sessions/SessionList.vue) el-table-v2 通道台账（选择列/来源色点/未结束徽标/appId 列/批量删除）+ [format.ts](src/components/common/format.ts) `sessionDur` 废 now 兜底 + theme.css `--el-font-family` 覆写 · [方案](docs/架构/会话列表表格化与视觉统一（方案）.md) · [测试流程](docs/测试/P21-测试流程.md) | ✅ `pnpm build` 0 错 + dist 含 table-v2 样式 + subagent 独立复核零阻断（named ellipsis 失效已修）；SessionCard 删、渲染并入 List（D5 偏离已记档） |
| P22 | 会话用户归属与会话级启停 | sdk `SessionMeta.user` + [observer-tauri](packages/observer-tauri/src/index.ts) controller `startSession(meta)`/`stopSession`（幂等收口 + D6a 重绑）+ 插件 `start_session(meta)` + stop 直用 `finalize_session` 只补 endedAt + console 会话列表「用户」列（D8 后并入 1.9）· [方案](docs/架构/会话用户归属与会话级启停（方案）.md) · [决策](docs/决策/会话用户归属与会话级启停.md) · [测试流程](docs/测试/P22-测试流程.md) | ✅ 插件 13 + storage 33 + server 23+9 + vitest 3 + console/site build ✅ + 两轮 subagent 复核（Remote 幂等 end 竞态收窄记档）+ 用户实测 · 发版 sdk 0.4.0 / tauri 0.6.0 / crates 0.5.0，registry 可拉取（2026-09-18；bond-sat 依赖锁已回改 0.5.0，2026-10-21 实查确认） |
| P23 | 落盘保留期自动清理 | storage [retention.rs](crates/observer-storage/src/retention.rs) `enforce_retention_protect`（protect 三路跳过 + `orphan_max_age_days` 孤儿维 + `Some(0)` 防呆 / `validate_session_id` 前置 / 实际成功计数，`enforce_retention` 委托兼容）+ 插件 [lib.rs](plugins/tauri-plugin-observer/src/lib.rs) `ObserverConfig.retention` 字段 + 清扫线程（首跑 30s·周期 1h·catch_unwind·锁内 filter(active)·被删 id 日志）· [方案](docs/架构/落盘保留期自动清理（方案）.md) · [决策](docs/决策/落盘保留期自动清理.md) · [测试流程](docs/测试/P23-测试流程.md) | ✅ storage 41 + 插件 15 + server 23+9 全绿 + build:site ✅ + fresh subagent 独立复核（「双清扫不重叠」失实已修为同根拓扑）· 发版 crates 0.2.0 / 0.6.0 registry 可拉取（2026-10-21）· bond-sat 联调回执已收（2026-11-04），运行时场景 5.1–5.7 留手动 |
| P24 | 一键打包上传 | sdk [upload.ts](packages/observer-sdk/src/upload.ts) `uploadBundle`/`probeRequestGzip` + `OfflineController.upload` · [observer-tauri](packages/observer-tauri/src/index.ts) `uploadSessions`（仅 Local/串行/失败不中断/gzip auto 协商）+ server 请求侧 gzip 解压 + `/whoami requestGzip` · [ImportTray.vue](src/components/sessions/ImportTray.vue) 导入通道托盘（拖放接收框 + 多选 + 逐文件状态机）· [决策](docs/决策/一键打包上传.md) · [方案](docs/架构/一键打包上传（方案）.md) · [测试流程](docs/测试/P24-测试流程.md) | ✅ server cargo 29+10 + sdk vitest 13/13 + console build / build:site 0 错全绿 + 文档落差 ×7 收敛 + fresh subagent 独立复核全过无阻断（4 条建议已修）· 发版 npm sdk 0.5.0 / tauri 0.7.0 registry 可拉取 · 运行时实测 ✅（2026-11-04，批量+文件上传端到端；实测修复 CORS 预检 Content-Encoding 等 3 处 → 5a98600） |
| P25 | 导出流式化与压缩交付 | storage [bundle.rs](crates/observer-storage/src/bundle.rs) `write_export_bundle_streaming`（segments 字典序逐段流式 + parse 校验直写原文行 + 行级剔行/流级停段保留已解出行）+ 插件 [commands.rs](plugins/tauri-plugin-observer/src/commands.rs) `compress: Option<bool>`（缺省 false 保 console 闭环，true `.json.zst` zstd level 3）+ 失败 `.tmp` 清理 · [决策](docs/决策/导出流式化与压缩交付.md) · [方案](docs/架构/导出流式化与压缩交付（方案）.md) · [测试流程](docs/测试/P25-测试流程.md) | ✅ 上游侧全绿：storage cargo 48 + plugin 17 + console 编译含 zstd-sys / npm typecheck / console build / build:site + fresh subagent 独立复核零阻断（建议 4 条已收敛）+ 8 agents 正反论证（发版改判单版三包·zstd 维持·D6 维持·下游 B′ 两阶段）· 发版 crates 0.3.0 / 0.7.0 + npm 0.8.0 registry 可拉取（2026-11-18）· /fix db9a76a（2026-11-20）D12 浏览器腿：server `/sessions/import` zstd magic 嗅探解压 + 浏览器 `.zst` 二进制透传（server cargo 32+10）· bond-sat B′ 两阶段联调回执已收（2026-11-20，阶段二回导 console 经 db9a76a 修复后通道）· **✅ 全部完成** |
| P26 | 录制链路内存治理 | 插件 [commands.rs](plugins/tauri-plugin-observer/src/commands.rs) `append_events_raw`（raw IPC 直写 + json_balanced 行校验整批拒 + 常驻 `BufWriter` 段句柄四回收点/三条件回插守卫）+ [segment-recorder.ts](packages/observer-sdk/src/segment-recorder.ts) `encodeBatch` 拼批/raw 失败回退（D5 可观测日志）/⑥ 段轮转（显式 stop→start 防三坑）+ [observer-tauri](packages/observer-tauri/src/index.ts) 三键透传 · [决策](docs/决策/录制链路内存治理.md) · [方案](docs/架构/录制链路内存治理（方案）.md) · [测试流程](docs/测试/P26-测试流程.md) | 🚧 上游侧全绿：插件 cargo 23 + storage 48 + sdk vitest 20 + console build / build:site / src-tauri check ✅ + 两轮 fresh subagent 回归（2 阻断 + 5 建议全修，含 hide 句柄回收/跨会话回插守卫）+ 终审论证 10 agents 正反对抗（5 议题全维持，8 处缺口文档级收口）· 发版 crates 0.8.0 + npm 0.6.0/0.9.0 registry 可拉取（2026-11-20；storage 零发版）· 余 6.4 宿主联调 8h RSS 归因终审 |
| P27 | 主线程削峰 | 下游 bond-sat 2026-12-08 提案转上游正式阶段：fork `@prism-obs/rrweb` 基线 **2.4.0**（D5=B，commit 口径 f992c03）内 MutationBuffer 时间切片 + sdk/tauri 接线发版 · [决策](docs/决策/主线程削峰.md) · [方案](docs/架构/主线程削峰（方案）.md) · [P27](docs/阶段路径/P27-主线程削峰.md)（含阶段完成归档表）· [测试流程](docs/测试/P27-测试流程.md)（含 bond-sat 验收配方，3-agent 契约比对 5 失实已修）· [核验回执](docs/回执/P27-主线程削峰-核验回执（致bond-sat）.md)（附录 B 终版归因 / C v3 验收）· [上游跟踪 triage](docs/上游跟踪/rrweb-fork-triage.md) · fork 仓 `D:/demo/rrweb-fork`（GitHub zxc125/rrweb，分支 prism/2.4.0） | 🚧 **上游侧阶段 0-3 ✅ 全部完工（2026-12-09）**：三包上线 `@prism-obs/rrweb@2.4.0-prism.2`（tag prism）+ `observer-sdk@0.7.0`（mutationSlice 旋钮缺省开，dependencies 精确钉 fork）+ `observer-tauri@0.10.0`（rrweb peer 删），registry 实查可拉取；fork C1/C2/资产 @67d0be4·c4e4a91·c0c6aa2·58198d8 全推；验证全绿（jsdom 32/32 + 金标快照零 diff + 对照实验零回归 + Rust 插件 23/storage 48 + tauri-demo 冒烟特征串实锤）；对抗评审 32-agent（C2）+ 21-agent（阶段 2 资产）+ 3-agent（验收文档契约比对）全闭环 · **/fix 2026-12-10（bond-sat bug 单：切片跨批窗口 `-1` 弃录级联刷屏）**：fork @74aab78 walk 吸收 `-1` + 链尾 append 兜底 + 256 步守卫 + 限频 debug 去 DOM 参数（红测试 warn×2 级联复现 → 绿，jsdom 27/27 金标等价 sliced≡sync）+ 发版 **`@prism-obs/rrweb@2.4.0-prism.3`**（tag prism）+ **`observer-sdk@0.7.1`**（钉版 bump）+ **`observer-tauri@0.10.1`**（@171cd4b：`workspace:*`→`workspace:^`——0.10.0 精确死钉 sdk 0.7.0 使宿主单升 sdk 到不了录制链路，10-agent 回执契约比对 3 路独立命中；两包发布均走 publishConfig.registry 路由，tauri 须 `pnpm publish`）· [bug 回执](docs/回执/2026-12-10-rrweb-mirror-id-nextSibling-bug回执（致bond-sat）.md) 已定稿（纠 bug 单失实×3 + 存量数据口径 + 双包升级指引）· 决策表落 D11（录制流 console 量控待决）· **余阶段 4：bond-sat A/B 差值归因验收（下游执行，配方=测试流程 §2-§8；bug 单量化诉求与七A 成本归因并轨本阶段，三腿=切片/对照/修复；回执落 docs/回执/ 后转 ✅）** |

## 架构

Tauri 2 桌面应用：Vue 3 + Vite 6 前端位于 [src/](src/)，Rust 后端位于 [src-tauri/](src-tauri/)。基于 rrweb 2 实现**多窗口录制与回放**。

### 录制 / 回放系统（横跨前端 + 后端）

rrweb 在前端 webview 里跑，每个窗口各一个 `record()` 实例；事件按 segment 流式落盘到落盘根（P20 起 `<dir_base>/<dir_name>` 可配，默认 `appDataDir/recordings`）下的 `<sessionId>/`：

```
recordings/<sessionId>/
  session.json          # { id, startedAt, endedAt?, source?, appId?, user?, name?, note?, tags?, importedAt? }
  windows.jsonl         # 窗口生命周期: shown/hidden/focus，带 segmentId
  segments/<label>#<n>.jsonl   # 每段 rrweb 事件流（一次 show ~ hide = 一段）
  annotations.jsonl     # 用户标注（P6，session 级，与事件流分离）
```

关键机制（需结合多文件理解）：

- **会话与段**：`start_session` 置 active 并广播 `recording-session` 事件；各窗口的 `useRecorder`（[src/composables/useRecorder.ts](src/composables/useRecorder.ts)，由 [App.vue](src/App.vue) 挂载）收到后 `invoke("plugin:observer|begin_segment")` 分配 segmentId `<label>#<n>` 并启动 rrweb。`player-*` 窗口跳过录制；P10 起 in-app player 路由 `/s/:id` 也跳过（hash 路由守卫 `isPlayerRoute()` + `hashchange` 监听，进入 player 暂停当前段、离开若会话仍活跃则开新段）。
- **录制协调已抽成插件**：`start_session`/`stop_session`/`is_recording_active`/`begin_segment`/`append_events` 等录制命令与 `on_window_event` 生命周期拦截已搬进独立 crate [`plugins/tauri-plugin-observer`](plugins/tauri-plugin-observer)（`tauri-plugin-observer`）。两种模式：**Local**（Rust 直接落盘到 `<dir_base>/<dir_name>`（默认 `appDataDir/recordings/`，P20 起可配；P23 起可声明 `retention` 保留策略自动清扫——活跃会话豁免、缺省不清扫）——console self-obs 与外部应用 opt-in 本地落盘，[P16](docs/阶段路径/P16-外部应用本地落盘.md)）与 **Remote**（外部 Tauri 应用，Rust 只管窗口协调 + 事件驱动，前端 `HttpSink` 上报到 console）。console 装插件 Local 模式（`skip_focus_prefix: "player-"`），前端 `TauriSink`（P16 起下沉到 [packages/observer-tauri](packages/observer-tauri)，console 侧 re-export）调 `plugin:observer|*` 命令；`read_session`/`delete_session`/`open_window`/ingest 仍留 [src-tauri/src/lib.rs](src-tauri/src/lib.rs)，插件侧另有 Local 限定的 `list_sessions`/`export_session` 只读命令（导出 bundle 闭环回 console 导入）。插件命令需在 capabilities 授权 `observer:default`（[default.json](src-tauri/capabilities/default.json)）；console 自定义 command（`open_window` 等）仍无需授权。
- **子窗口关闭=隐藏**：录制期间，子窗口的 `CloseRequested` 被拦截为 `hide()` + 记 `hidden` + `emit_to` segment:stop；再次 `open_window` 复用已隐藏窗口时 `show()` + 插件 `emit_segment_start_if_active` 开新段。主窗口关闭不拦截 = 退出进程。见插件 [lifecycle.rs](plugins/tauri-plugin-observer/src/lifecycle.rs)（Tauri 2 plugin Builder 无 `on_window_event`，用 `on_window_ready` 给每窗口挂 `Window::on_window_event`）。
- **跨窗口对齐**：rrweb 事件带绝对 `timestamp`，所有窗口共享墙上时钟，回放时按 `shown.t ~ hidden.t` 区间在主时间轴上同步驱动各 segment 的 `Replayer`。见 [src/composables/usePlayer.ts](src/composables/usePlayer.ts)。
- **回放**：[PlayerShell](src/components/player/PlayerShell.vue)（路由 `/s/:id`，P10 起 in-app + 面包屑，不再开独立窗口）用底层 `Replayer`（rrweb-player 是 Vue 2，不能用）+ 自建 Element Plus 控制条，平铺显示当前活跃窗口。子组件 [ReplayGrid](src/components/player/ReplayGrid.vue)/[Timeline](src/components/player/Timeline.vue)/[DiagnosisPanel](src/components/player/DiagnosisPanel.vue) 通过 `provide/inject`（`PLAYER_CTX`）共享 usePlayer 实例。
- **bundle 契约与离线采集**（P7）：会话可序列化为 `prism-session` bundle（`{ format, version, session, windows, segments, annotations }`），是跨进程/跨机迁移唯一契约（本地文件 / 本地 server / 云端上传 / 外部应用本地落盘导出四路共用），规范见 [bundle-规范.md](docs/架构/bundle-规范.md)。SDK `IndexedDBSink` + `recordOffline()` 支持脱离 console 离线录 -> 导出 bundle 或 `upload()` 直传观测端（P24）；`import_session`/`import_session_path` 校验 segmentId（`^[A-Za-z0-9_-]+#[0-9]+$`）防路径穿越 + 原子写（先 `.tmp` 再 rename）。
- **存储层与 server 抽取 + Backend 抽象**（P8）：纯存储逻辑（落盘 + annotations + bundle 契约 + 读/列举/导入导出）抽到独立 crate [`crates/observer-storage`](crates/observer-storage)（零 tauri 依赖，全吃 `&Path`），[`tauri-plugin-observer::storage`](plugins/tauri-plugin-observer/src/storage.rs) 只留 `recordings_root` + re-export。HTTP server（ingest `/ingest/*` + 读 API `/sessions/*` + `POST /sessions/import`）抽到 [`crates/observer-server`](crates/observer-server)（`ObserverServer` + 独立二进制 `observer-server`，可绑 `0.0.0.0`）；console [ingest.rs](src-tauri/src/ingest.rs) 退化为绑 127.0.0.1 的薄封装，同一份代码。console 前端加 `Backend` 抽象（[backend.ts](src/composables/backend.ts)：`TauriBackend`=invoke / `HttpBackend`=HTTP），设置页切换，默认 Tauri；**录制 Sink 与 Backend 正交**。单租户 Bearer token 鉴权，多租户留 P9。P10 起：`GET /whoami` 暴露 tenant 上下文 + 配额余量（`QuotaTracker.usage` 读 AtomicU64）；`ServerConfig.web_dir` 启用后未命中 API 的请求 fallback 到静态文件（SPA 模式 + 路径穿越防护 + MIME 分派），`observer-server --web-dir <dir>` 单二进制零安装托管 console；浏览器模式 `getBackend()` 强制 HttpBackend + `UnconfiguredBackend` 占位（LoginGate 拦截）。
- 新增的 Tauri command：console 自有命令（`greet`/`open_window`/`list_sessions`/`read_session`/`read_session_meta`/`read_segment`/`read_session_signals`/`delete_session`/`list_annotations`/`save_annotations`/`update_session_meta`/`export_session`/`import_session`/`import_session_path`/`read_text_file`/`get_ingest_config`/`set_ingest_config`）注册在 [src-tauri/src/lib.rs](src-tauri/src/lib.rs) `generate_handler![]`，均为 observer-storage 薄封装，无需 capabilities 授权（P19 的三个分段读命令为 `async fn` + `spawn_blocking`，`read_segment`/`read_session_signals` 走 `tauri::ipc::Response` raw 字节）；插件命令（`plugin:observer|*`）注册在插件 `Builder::invoke_handler`，需 `observer:default` 权限。

### 多窗口系统（横跨前端 + 后端）

这是核心机制，需要结合多个文件一起理解：

1. **前端** 调用 `invoke("open_window", { route })` - 见 [src-tauri/src/lib.rs](src-tauri/src/lib.rs)。P10 起多数导航走 in-app 路由（`router.push`），`open_window` 仅用于「新窗口打开」场景。
2. **后端** [src-tauri/src/lib.rs](src-tauri/src/lib.rs) 的 `window_label()` 由路由推导窗口 label：`/settings` -> `settings`，`/s/abc` -> `s-abc`，`/` -> `main`。**相同 label = 单实例（聚焦已有窗口）；不同 label = 多实例。**
3. 新窗口加载 `index.html#{route}` - **hash 模式路由**（[src/router/index.ts](src/router/index.ts)）据此解析并渲染对应视图。此处必须用 hash 模式：Tauri 通过自定义协议 / 本地文件提供服务，`createWebHistory` 在刷新或深链时会 404。P10 浏览器化同样依赖 hash 模式（observer-server 静态托管 SPA fallback）。
4. **Capabilities** [src-tauri/capabilities/default.json](src-tauri/capabilities/default.json) 必须列出每个窗口 label 或 glob（`"player-*"`、`"s-*"`、`"tenants-*"` 等），否则窗口缺少权限。新增带新 label 模式的路由时需要同步修改此文件。

### 前端约定

- **已开启自动导入**（[vite.config.ts](vite.config.ts)）：`unplugin-auto-import` 全局提供 Vue API（`ref`、`reactive`、`computed`、`useRoute` 等）与 Element Plus API（`ElMessage`、`ElMessageBox`），**无需手动 import**。`unplugin-vue-components` 自动注册 Element Plus 组件（`el-button`、`el-card`…）。不要为这些添加手动导入 - 缺少 import 是有意为之，不是 bug。
- 类型声明生成到 [src/auto-imports.d.ts](src/auto-imports.d.ts) 与 [src/components.d.ts](src/components.d.ts)。这两个是构建产物 - 不要手动编辑；运行 `pnpm dev`/`pnpm build` 即可重新生成。
- UI 文案为中文（zh-CN）。新增用户可见文本时请保持一致的语言。
- **P10 组件结构**（见 [docs/架构/P10-console2.0重设计（方案）.md](docs/架构/P10-console2.0重设计（方案）.md) §5）：`src/components/{shell,sessions,live,player,tenants,settings,common}/`，每视图 < 200 行、单一职责。视图（`src/views/`）薄包装 AppShell + 组件；composable（usePlayer/useAnnotations/useRecorder）不动，组件消费。Player 子组件通过 `provide/inject`（[context.ts](src/components/player/context.ts) 的 `PLAYER_CTX`）共享 usePlayer 实例。
- **Tauri 抽象**（P10）：对 Tauri API 的依赖收敛到 [src/composables/tauri.ts](src/composables/tauri.ts)（`isTauri()` + `openRoute`/`pickBundleFile`/`onWindowFocus`/`currentWindowLabel` dispatch），`@tauri-apps/api` 动态 import。新代码不要直接 `import { invoke } from "@tauri-apps/api/core"`，走 tauri.ts 抽象。

### 记忆与决策存放约定

- **项目事实/决策/状态**（i18n 决策、命名决策、阶段产出）进仓库，不进本地 memory：
  - 高频必知 + 锁定决策 → 本文件「五条锁定决策」段或上方进度表。
  - 阶段实现细节 → `docs/阶段路径/P*n.md`；架构方案 → `docs/架构/`；品牌 → `docs/品牌/`；决策日志 → `docs/决策/`。
- **个人偏好/机器相关/未定草稿** → 本地 `~/.claude/.../memory/` 或 `.claude.local.md`（均 gitignored，不跨机）。
- 遇到决策类问题，先查本文件「五条锁定决策」+ `docs/决策/`，再动手。

### 开发流程 harness

本项目以「P 阶段」为开发单位（P1–P20，见进度表）。开发流已工具化为 7 个 slash commands + 4 份模板 + 2 个非阻断 hooks，完整方案见 [开发流harness（方案）](docs/架构/开发流harness（方案）.md)。

**7 个命令入口**：

| 命令 | 阶段 | 何时用 |
|---|---|---|
| `/cycle <需求>` | 全流程 | 新需求，串起 spec→plan→impl→regress→sync-docs 五步，每步 gate 通过才进下一步 |
| `/spec <需求>` | 评审 | 单独做需求评审（产出决策 + 方案文档） |
| `/plan` | 拆阶段 | 单独起草 P 文档 + TodoWrite |
| `/impl` | 开发 | 按 plan 实施（dispatch `frontend-design` / `rrweb-recording` skill） |
| `/regress` | 回归 | spawn fresh subagent 独立验证 + 产出测试流程文档 |
| `/sync-docs` | 同步 | 更新 CLAUDE.md 进度表 + P 文档状态 |
| `/fix <bug>` | 修复 | **既有产出的局部 bug 修复**（回写原 P 文档修复记录，不重走 cycle） |

**`/fix` vs `/cycle` 升格准则**：单 P 内局部修 = `/fix`；跨阶段 / 动锁定决策 / 改 bundle 契约 / 改对外 API = 升格新 P 走 `/cycle`。

**subagent 边界**：仅 `/spec`（spawn `Explore` 全文档库对照）+ `/regress`（spawn `general-purpose` fresh context 独立复核）两点用 subagent；其余主 agent 执行。

**文档模板**：起草新 P 文档 / 决策 / 架构方案 / 测试流程时，用 `docs/模板/` 对应模板。`/fix` 修复记录追加到原 P 文档的 `## 修复记录` 段，格式 `YYYY-MM-DD <commit> <一句话>`。

**hooks**（全非阻断，见 [settings.json](.claude/settings.json)）：`git commit` 前提醒跑回归；会话结束时若有未提交改动提醒 `/sync-docs`。阻断型 gate 在各 command 内显式执行，不挂全局 hook。

### 视觉设计约定

任何涉及视觉/样式的变更（新增视图、改配色、改排版、重做交互形态）**必须先调用 `/frontend-design` skill**，按其流程（brainstorm -> critique -> build -> critique again）做出有意图的设计选择，不要直接套用 Element Plus 默认样式或通用暗色模板。

现有设计语言（P10 「现代科技感」）已落地，变更需与之保持一致：

- **设计 token** 集中在 [src/styles/theme.css](src/styles/theme.css)：**中性偏冷暗底**（`--ink: #0A0C10` / `--slate` 深空感，替代旧暖褐）、**偏冷白文字** `--bone`、**琥珀信号主色** `--amber`（收敛为信号/激活/实时数据流，带 `--amber-glow` 发光）、**冷青数据辅色** `--teal`（网络/信息流，与琥珀暖冷对比）、**牛血红** `--oxblood` 用于 REC/危险。等宽字体严格限定时间码/ID/技术值。不要退回暖褐胶片底、中性纯黑或 acid-green/vermilion 等通用暗色模板配色。
- **Element Plus 深色化** 通过在 `:root:root` 覆盖 `--el-*` 变量实现（双 specificity 压过 EP 内置 `:root`）；新组件沿用此方式，避免 `el-card shadow="hover"` 之类默认包装，视图为平铺布局。
- **轨道色** 集中在 [src/composables/usePlayer.ts](src/composables/usePlayer.ts) 的 `LANE_COLORS`，新增窗口轨道色在此扩展。**来源色**：本机=`--amber`、web=`--teal`、tauri=`--lane-5`。
- **签名元素**：Sessions = 会话浏览器（表列行 + 来源色点，P21 起表格化——措辞保持形态中性，勿再绑定具体组件形态）；Live = 源机架（多通道控制室输入 bay，本机通道承袭 REC 脉冲 DNA）；Player = 多轨时间轴 + 真实播放头 + 诊断信号流；TopBar = tenant 上下文 + 配额余量条。新视图应贡献自己的一个签名元素，而非复刻通用模板。

### 后端约定

- 应用入口为 [src-tauri/src/lib.rs](src-tauri/src/lib.rs) 的 `run()`；[src-tauri/src/main.rs](src-tauri/src/main.rs) 仅在 release 模式下屏蔽 Windows 控制台窗口并委托调用。新增 Tauri command 必须在 `lib.rs` 的 `generate_handler![]` 中注册。
- 每个路由的窗口标题/尺寸在 `open_window` 中按路由首段匹配决定 - 新增需要自定义尺寸的路由时，扩展该 match 分支。

### 环境说明

- [src-tauri/.cargo/config.toml](src-tauri/.cargo/config.toml) 将 crates.io 重定向到 **rsproxy.cn** 镜像（国内）。若 Rust 依赖拉取失败，问题/解法均在此镜像配置 - 无充分理由不要移除。
- Vite 固定使用端口 1520 且 `strictPort: true`（Tauri 依赖此端口；1520 为避让 Tauri 生态默认 1420，多 Tauri 项目并行开发用）；`src-tauri/**` 已被排除出 Vite 文件监听。
