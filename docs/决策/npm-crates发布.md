# npm + crates.io 发布决策

> 观测平台对外包发布（2026-08-01 落地）的锁定决策。外部应用接入见「包清单」节；发布配置细节见各包 `package.json` / `Cargo.toml` + `vite.config.ts`。

## 包清单

| registry | 包 | 版本 | 给谁用 |
| --- | --- | --- | --- |
| npm | `@prism-obs/rrweb` | 2.4.0-prism.2 | rrweb fork（P27 主线程削峰）：MutationBuffer opt-in 时间切片（`asyncMutationProcessing`，缺省关=原路径逐字）。**不直接依赖**——经 observer-sdk dependencies 传递安装；基线 = 上游 2.4.0（commit f992c03），fork 仓独立（GitHub zxc125/rrweb，分支 prism/2.4.0），dist-tag 一律 `prism`（`latest` 被首发占位，勿用）；上游跟踪 triage 见 [rrweb-fork-triage.md](../上游跟踪/rrweb-fork-triage.md) |
| npm | `@prism-obs/observer-sdk` | 0.7.0 | 外部 Web 应用采集（P17 起 `signal()` 注入 + flush 串行化；P22 起 `SessionMeta.user` 会话归属 + endSession 捕获即解绑；P24 起 `uploadBundle`/`probeRequestGzip`/`OfflineController.upload` bundle 一键上传 + `/whoami requestGzip` 压缩协商；P26 起 `Sink.appendEventsRaw?` 可选 raw 批直写 + `SegmentRecorder` 段级轮转旋钮 `maxSegmentDurationMs`/`maxSegmentBytes`，字节计数来自 raw 批——无 raw 能力的 Sink 字节维不触发；P27 起 `RecordingOptions.mutationSlice` 削峰旋钮（缺省开，`{enabled:false}`=原路径逐字）+ scheduling 遥测信号 + dependencies 精确钉 `@prism-obs/rrweb@2.4.0-prism.2`） |
| npm | `@prism-obs/observer-tauri` | 0.10.0 | 外部 Tauri 应用 JS 驱动（P16 双模式；P17 起手动档 controller `startSegment`/`stopSegment`/`signal`/`active` + `gating: "manual"`；P18 起 `exportSessionToFile` 插件直写落盘；P22 起 controller `startSession(meta)`/`stopSession` 会话级启停；P24 起 `uploadSessions` 批量打包上传 + upload 类型 re-export；P25 起 `exportSessionToFile(id, path, opts?)` 加 `opts.compress`（缺省 false 明文 `.json`，true 落 `.json.zst`）+ 返回值=实际落盘字节数口径；P26 起 `TauriSink.appendEventsRaw`（raw invoke，需插件 ≥0.8.0，失败回退旧路径+日志）+ `InitTauriOptions` 三键透传 `flushIntervalMs`/`maxSegmentDurationMs`/`maxSegmentBytes`；P27 起 rrweb peer 删除——rrweb 经 observer-sdk dependencies 传递） |
| crates.io | `observer-storage` | 0.3.0 | 存储层（plugin 的传递依赖）。0.2.0 分两批增量：①P19 六个读路径 API（`read_session_meta`/`read_segment_json`/`read_session_signals_json`/`read_segment_first_line`/`read_segment_last_line`/`segment_path`——git main 自 2026-09-10 已有、registry 0.1.0 缺，本次搭车发布）；②P23 `enforce_retention_protect`（protect 名单变体 + `orphan_max_age_days` 孤儿维 + 删除纪律：`Some(0)` 防呆 / `validate_session_id` 前置 / 实际成功计数）+ `RetentionPolicy` 新字段。0.3.0：P25 `write_export_bundle_streaming` 流式导出（segments 字典序逐段流式、gz 流式解压、行级剔行/流级停段保留已解出行）。**P26 零发版**（写路径改动全部在插件 crate 内消化，零 API 增量——终审 T2 维持） |
| crates.io | `tauri-plugin-observer` | 0.8.0 | 外部 Tauri 应用 Rust 协调插件（P16 起 Local 泛化 + list/export 只读命令；P17 起 `append_events` async 化脱主线程，0.2.2 补 `export_session` 同类遗漏；P18 起新增 `export_session_to_file` 插件代执行落盘；P20 起落盘根可配 `dir_base`/`dir_name` + `recordings_root_with`；P22 起 `start_session(meta)` 宿主 meta 注入 + stop 只补 endedAt；P23 起 `ObserverConfig.retention` 保留策略自动清扫线程（30s/1h·catch_unwind·活跃会话豁免）+ 根 re-export `RetentionPolicy`；P25 起 `export_session_to_file` 流式写（内存 O(缓冲)）+ `compress: Option<bool>`（缺省 false 明文，true `.json.zst` zstd level 3——0.7.0 起含 C 编译依赖 zstd-sys，见 README 依赖披露）+ 失败 `.tmp` 清理；P26 起新命令 `append_events_raw`（raw 字节直写 + 常驻段写句柄，宿主零值树——内存棘轮治理 G1，JS 回退保底旧 `append_events`）+ ACL `allow-append-events-raw` 入 `observer:default`） |

**不发布**：`src-tauri/app`（主应用——桌面客户端与 console web 走 GitHub Releases 分发，见下节）、`examples/*`（示例）、`site`（官网）、`crates/observer-server`（自托管二进制，暂不发，见「未做」）。

## scope 改名决策

- **`@prism` npm org 被他人注册**（org 名与包名独立抢注——`@prism/observer-sdk` 包名虽 404 但 org 名被占）→ 改用 `@prism-obs`。
- crates.io 无 scope/org 机制，名字全局唯一；`observer-storage` / `tauri-plugin-observer` / `observer-server` 三者均未被占，沿用 `observer-*` 系列（不改名）。
- 全库（代码 import / workspace 依赖 / vite alias / 官网文案 / 文档 / skill）统一改名 `@prism/observer-sdk` → `@prism-obs/observer-sdk`、`@prism/observer-tauri` → `@prism-obs/observer-tauri`。

## npm 发布配置决策

- **入口指向 dist**：`main`/`types`/`exports` 从 `src/index.ts` 改为 `dist/index.js` + `dist/index.d.ts`；`files` 收窄为 `["dist"]`。
- **d.ts 生成**：`vite-plugin-dts`（`rollupTypes: true` 合并单文件 d.ts）+ `sourcemap: true`。
- **内部 dev 与发布入口分离**：根 [vite.config.ts](../../vite.config.ts) + [examples/tauri-demo/vite.config.ts](../../examples/tauri-demo/vite.config.ts) 加 `resolve.alias`，内部 dev/build 直连 src 源码（热更新），npm 发布的消费方走 `exports` → dist。**2026-09-17 补全**：alias 扩到 observer-tauri + 根 tsconfig.json 加 `paths`（两包类型直连 src）——CI 全新 checkout 无 dist 时，此前 observer-tauri 运行时走 node_modules→dist、类型解析撞 dist/index.d.ts，双挂。
- **observer-tauri external 用正则**：`/^@tauri-apps\/api/` 匹配子路径（`/core`、`/event` 等），否则整个 `@tauri-apps/api` 被打进 bundle（80KB → 2.4KB）。
- **observer-tauri 发布用 `pnpm publish`**（非 `npm publish`）：pnpm 自动把 `workspace:*` 解析成精确版本（`0.1.0`），否则消费方装不了。下次发版改 `workspace:^` 可得 `^0.1.0` 更灵活。
- **rrweb 依赖别名处置（P27，2026-12-09）**：sdk `peerDependencies.rrweb` 删除（两仓 autoInstallPeers 会向消费方泄漏上游 rrweb@2.1.x）→ 改 `dependencies: { "@prism-obs/rrweb": "精确版" }`（**不带 caret**——caret 漂浮会让消费方拿到非 fork 构建的版本；fork 发版走 fork 仓 `scripts/pack-prism.sh` staging + `npm publish --tag prism --registry https://registry.npmjs.org/`，tarball 相对路径须加 `./` 前缀防 npm 误判 GitHub shorthand）；observer-tauri `peerDependencies.rrweb` 删、devDeps 留 fork exact 仅作类型解析（打包面 rrweb 经 observer-sdk 传递，external 已摘）。examples/根 package.json 的 `rrweb: ^2.1.0` 是 console 回放腿直用上游——**双实例 by design（fork 录制 / 上游回放），禁止顺手统一**（P27 关键陷阱）。
- **fork 仓不入 workspace（声明）**：`@prism-obs/rrweb` 源码在独立仓 `D:/demo/rrweb-fork`（GitHub zxc125/rrweb，分支 `prism/2.4.0`，基线上游 commit f992c03），不在本 monorepo——上游构建链依赖其自身 monorepo 结构。上游跟踪（月度热区 diff + triage 三档）见 [rrweb-fork-triage.md](../上游跟踪/rrweb-fork-triage.md)，机器守卫 `scripts/hotzone-diff.sh` 在 fork 仓。
- **国内镜像分离**：全局 registry 是 `npmmirror`（只读镜像），登录/发布都加 `--registry https://registry.npmjs.org/` 指定官方源。
- **发布鉴权走 granular token + 2FA bypass**（2026-09-01 起）：账号开了 2FA 强制后，登录 token 发布会 403——需在 npmjs.com 生成 **Granular Access Token**（勾选 `@prism-obs/observer-sdk` + `@prism-obs/observer-tauri` 读写 + **Bypass two-factor authentication for API or CI**），替换 `~/.npmrc` 的 `//registry.npmjs.org/:_authToken=` 值。注意 token 有过期时间，过期后 401/403 需重新生成。

## crates.io 发布配置决策

- **path 依赖加 version 双指定**：`observer-storage = { version = "0.1.0", path = "..." }`——crates.io 不接受纯 path 依赖；path 供 monorepo 本地开发，version 供 crates.io 解析。
- **发布顺序**：`observer-storage`（无内部依赖）→ `tauri-plugin-observer`（依赖前者，需等 crates.io 索引传播 ~25s）。
- **tauri-plugin-observer 发布用 `--no-verify`**：Tauri plugin 的 build.rs 在验证编译时生成 `permissions/autogenerated/`，被 cargo 检测为「源目录被修改」而拒绝发布。`--no-verify` 跳过验证（发布前已 `cargo check` 全量通过）。
- **`cargo login` / `publish` 需 `--registry crates-io`**：全局 `~/.cargo/config.toml` 把 crates.io 替换成 rsproxy-sparse 镜像，镜像不支持登录/发布。
- **crates.io 要求已验证邮箱**：发布前需在 settings/profile 设置并验证邮箱。

## 桌面客户端 / console web 发布（GitHub Releases，2026-09-17）

- **触发**：推 `app-v*` tag（如 `app-v0.1.0`）→ `.github/workflows/release.yml`：tauri-action 三平台矩阵（macOS aarch64/x86_64 + Windows + Linux）+ console web dist 打包 job（`needs: tauri` 免建 Release 竞态）。
- **版本口径**：客户端版本 = `src-tauri/tauri.conf.json` 的 `version`（与根 package.json 同步改），**与 npm/crates 版本线完全独立**；打 tag 前核对 tag 后缀与 conf version 一致（workflow 用 `app-v__VERSION__` 模板建 Release）。
- **产物**：macOS dmg（aarch64/x86_64）+ Windows NSIS exe/msi + Linux AppImage/deb；`prism-console-web-vX.Y.Z.zip`（dist/ 全量，解压给 `observer-server --web-dir` 自托管；浏览器模式需自备后端，hash 路由任意静态目录可跑）。
- **CI 特殊处理**：runner 上移除 `src-tauri/.cargo/config.toml`（rsproxy 镜像对境外 runner 慢且不稳）——仅 CI 环境行为，仓库镜像配置不动。
- **不做**：tauri updater 自动更新（未配签名密钥）；macOS 签名/公证（未签名包首次打开需右键 → 打开，Release notes 已注明）。

## 未做（留后续）

- `crates/observer-server` 发布到 crates.io（自托管 `cargo install observer-server` 单二进制）。
- npm `workspace:*` → `workspace:^`（observer-tauri 依赖 observer-sdk 的版本灵活性）。
- observer-storage / observer-server 改名带 `prism` 品牌前缀（crates.io 无 scope，目前 `observer-*` 一致系列暂不改）。
- tauri updater 自动更新（需 Tauri 签名密钥 + updater 配置）与 macOS 签名/公证（Apple Developer 账号）——正式对外分发时再上，见上节「不做」。
- console web 经 GH Pages 直托管（vite `base` 构建变体，在线即开免下载 zip）——可选进阶，未排期。

## git remote 布局（2026-09-17 调整）

- **`origin` = GitHub `zxc125/prism`**（主：push/fetch + Actions release + GH Pages 触发）；main 跟踪 `origin/main`。
- **`gitee` = 备推**（`git push gitee main` 手动同步，不自动）。
