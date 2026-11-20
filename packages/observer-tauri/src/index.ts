/**
 * tauri-plugin-observer 的采集端驱动。
 *
 * 在被观测 Tauri 2 应用的每个窗口调用一次：监听插件 `recording-session` / `segment`
 * 事件驱动 `SegmentRecorder`。
 *
 * 两种模式（P16，`mode` 默认 `"remote"`）：
 * - `"remote"`：经 `HttpSink` 上报 console 本地 server（跨进程靠墙上时钟对齐）；sessionId
 *   由主窗口从 console server 取得后经插件 `bind_session` 广播，子窗口共享；窗口生命周期
 *   （hidden/focus）由 Rust 检测后 emit 事件，前端转发为 HttpSink lifecycle 上报。
 * - `"local"`：插件 Rust 直接落盘到宿主应用自己的 `appDataDir/recordings/`。Sink 为
 *   `TauriSink`（进程内 invoke，零序列化）；会话状态在插件 Rust 侧，前端无需 sessionId
 *   注入；hidden/focus 由 Rust 直接落 windows.jsonl。只读命令 `list_sessions`/
 *   `export_session` 供闭环：导出 `prism-session` bundle -> console 导入回放。
 */

import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { getCurrentWebviewWindow } from "@tauri-apps/api/webviewWindow";
import {
  HttpSink,
  SegmentRecorder,
  probeRequestGzip,
  uploadBundle,
  type Bundle,
  type RecordingOptions,
  type SessionMeta,
  type SignalPlugin,
  type SignalSet,
  type Sink,
} from "@prism-obs/observer-sdk";
import { TauriSink } from "./sink";

export interface InitTauriOptions {
  /**
   * 部署模式。默认 `"remote"`：经 HttpSink 上报 console。
   * `"local"`：插件 Rust 直接落盘到本应用 appDataDir/recordings/。
   */
  mode?: "remote" | "local";
  /**
   * 应用标识。remote：随会话上报，console 侧区分来源；local：仅运行时标识——本地
   * session.json 的 source/appId 由宿主 Rust 侧 ObserverConfig 决定（D8 保持必填）。
   */
  appId: string;
  /** console 本地 HTTP server 地址，如 http://127.0.0.1:1421。remote 必填，local 忽略。 */
  endpoint?: string;
  /** 本地鉴权 token（console 设置页可查）。remote 用，local 忽略。 */
  token?: string;
  env?: string;
  release?: string;
  /**
   * 主窗口传 true：启动会话。remote 走 HttpSink.startSession + 插件 bind_session 广播；
   * local 走插件 start_session（Rust 建目录并广播 recording-session，各窗口自启）。
   * 子窗口不传：等广播或兜底自启。
   */
  autoStart?: boolean;
  signals?: SignalSet;
  /** 录制量控（P14）：档位 + domBlocks 免录区。缺省 = 全量录制。 */
  recording?: RecordingOptions;
  /**
   * P26 ⑦：flush 间隔 ms 透传 SegmentRecorder（SDK 既有选项，此前未透传恒为
   * 缺省 1000ms）。缺省 undefined = 1000ms 现行为。
   */
  flushIntervalMs?: number;
  /**
   * P26 ⑥：段级轮转——当前段时长（ms）/累计字节超阈即 stop→start 开新段
   * （新段自带全量快照可独立回放；段文件复用 `<label>#<n>` 递增）。与手动档
   * （gating:"manual"）并用时依赖既有 rec.active 幂等守卫。缺省 undefined =
   * 不轮转（现行为零 diff）。轮转会加密段首快照流量（≈1.6MB/份），阈值过小有
   * 体积反弹，慎重调低。
   */
  maxSegmentDurationMs?: number;
  maxSegmentBytes?: number;
  /**
   * 段门控（P17 手动档）。`"manual"`：`recording-session{active}` 广播与挂载兜底
   * 不再自动开段（只置会话态/绑 sessionId），段边界由宿主经 controller 的
   * `startSegment`/`stopSegment`/`signal` 驱动（交互/判闲/异常兜底策略全在宿主）；
   * 窗口可见性驱动的 `segment{start/stop}` 事件不受影响（复用显示/隐藏仍自动开停段）。
   * 缺省 = 现行为（会话活跃即持续录制），存量零 diff。
   */
  gating?: "manual";
  /** 透传到 session meta 的额外字段。 */
  meta?: Partial<SessionMeta>;
}

// ---- 一键打包上传（P24，仅 Local 模式）：批量导出 + POST /sessions/import ----

/** 单会话上传进度回调载荷（onProgress：每会话开始时触发）。 */
export interface UploadProgress {
  /** 本地会话 id。 */
  sessionId: string;
  /** 0 起序号。 */
  index: number;
  /** 批量总数。 */
  total: number;
}

/** 单会话上传结果（失败不中断批量，逐会话聚合）。 */
export interface UploadSessionResult {
  /** 本地会话 id。 */
  sessionId: string;
  ok: boolean;
  /** 成功时：观测端分配的新会话 id（import 换新 id 语义，不跨机保留）。 */
  remoteId?: string;
  /** 失败时：错误文案（含 HTTP 状态/服务端 error）。 */
  error?: string;
}

export interface UploadSessionsOptions {
  /** 观测端地址（去尾斜杠），如 "http://127.0.0.1:1421" 或自托管 server。 */
  endpoint: string;
  /** 观测端鉴权 token；缺省不带 Authorization 头。 */
  token?: string;
  /**
   * 请求体 gzip。默认 `"auto"`：批量开始前经 probeRequestGzip 探测一次
   * （老 server 无标记则全批明文）；`true` 强制压缩；`false` 强制明文。
   */
  gzip?: "auto" | boolean;
  /** 每会话开始时回调（进度）。 */
  onProgress?: (p: UploadProgress) => void;
  /** 每会话结束时回调（成功/失败均触发）。 */
  onResult?: (r: UploadSessionResult) => void;
}

export interface TauriController {
  /**
   * 显式停止：卸载监听、flush 残留事件。Local 模式主窗口额外 stop_session
   * （Rust 写 endedAt 并广播停各窗）；remote 保持原行为（会话结束由 stop_session
   * 广播 -> 主窗口 endSession 链路驱动）。
   */
  stop(): Promise<void>;
  /**
   * 会话级启动（P22 D5，幂等）：已活跃先 `stop_session` 收口（各窗经历一次
   * `active:false→true` 广播；manual gating 宿主无感，默认 gating 有一次 <100ms
   * 空段窗口）。`meta` 注入会话 meta：Local 由插件写入 session.json（基础键
   * id/source/appId/startedAt 不可覆盖）；Remote 经 `HttpSink.startSession`
   * merge 后随 `/ingest/session` body 上报。宿主以调用时机表达会话边界
   * （如登录~登出区间）。
   */
  startSession(meta?: SessionMeta): Promise<void>;
  /**
   * 会话级停止（P22 D5，双模统一）：即 invoke `stop_session`——Local 写 endedAt
   * （read-modify-write 只补 endedAt，start 期注入的 user 等宿主字段天然保留）；
   * Remote 清态 + 广播（主窗 endSession 由既有监听驱动）。不 unlisten、不销毁——
   * 进程内可再次 `startSession`。
   */
  stopSession(): Promise<void>;
  /** 当前段是否活跃（P17）：宿主门控策略的判据（如空闲异常兜底只在段未活跃时注入）。 */
  readonly active: boolean;
  /** 仅 Local 模式可用（remote 抛错）：列出本应用本地会话元信息。 */
  listSessions(): Promise<unknown[]>;
  /** 仅 Local 模式可用（remote 抛错）：导出 prism-session bundle JSON，宿主自行落盘/传输。 */
  exportSession(sessionId: string): Promise<unknown>;
  /**
   * 仅 Local 模式可用（remote 抛错）：导出 bundle 由插件直写 `path`，返回**实际落盘
   * 文件字节数**（P18，D5 扩展；P25 起压缩时为压缩后字节）。大会话推荐——P25 流式导出
   * （内存 O(缓冲+最长单事件行)，GB 级会话不再峰值 10GB 级），Rust 侧直接落盘，避开宿主 JS 主线程
   * 与大载荷 IPC；`.tmp` + rename 原子写，失败自动清理。`path` 通常经系统 save 对话框
   * 取得，**产物后缀由调用方决定**：`opts.compress` 缺省 false 落明文 `.json`（console
   * 可直接导入回放）；true 落 `.json.zst`（zstd level 3 压缩，预期 5-12x，研发侧
   * `zstd -d` 解压后即 v1 bundle 原文，可回导 console）。
   */
  exportSessionToFile(
    sessionId: string,
    path: string,
    opts?: { compress?: boolean },
  ): Promise<number>;
  /**
   * 一键打包上传（P24，仅 Local 模式，remote 抛错）：把本地落盘会话逐个导出为
   * prism-session bundle 并 POST 到观测端 `/sessions/import`。
   *
   * - `ids` 缺省 = 全部本地会话（`list_sessions` 全集）；接受重复：重复上传/重试
   *   会在观测端产生重复会话（import 换新 id，不做去重——见 决策/一键打包上传.md D4）。
   * - 串行逐会话（server 单线程串行，并发会阻塞 /ingest 实时流）；单会话失败记入
   *   结果数组（ok:false）不中断后续。
   * - 上传执行器在 SDK（uploadBundle），插件 Rust 侧零改动（复用只读 list/export 命令）。
   * - 超大会话（172MB 级）IPC + 上行较慢：失败时引导宿主走 exportSessionToFile 人工路径（D8）。
   */
  uploadSessions(
    ids: string[] | undefined,
    opts: UploadSessionsOptions,
  ): Promise<UploadSessionResult[]>;
  /**
   * 手动开段（P17 D4，幂等）：段已活跃时早退。门控策略（交互监听/判闲/异常兜底）
   * 由宿主实现——本方法只提供机制。配 `gating: "manual"` 使用；不开 gating 时
   * 调用也无害（事件驱动路径仍在，见各宿主职责权衡）。
   */
  startSegment(): Promise<void>;
  /**
   * 手动停段（P17 D4/D5，幂等）：段未活跃时早退。不补 hidden lifecycle——
   * 窗口隐藏语义归 Rust on_window_event（Local 落 windows.jsonl）与
   * `segment{stop}` 事件（Remote 补报），手动停段是宿主策略边界、非窗口隐藏。
   */
  stopSegment(): Promise<void>;
  /**
   * 注入 type:6 诊断信号进当前段流（P17 D1）：与信号 hook 产出同构，交错进
   * 同一条事件流。段未活跃时丢弃——「空闲异常兜底」应先 `startSegment()` 再注入。
   */
  signal(plugin: SignalPlugin, payload: unknown): void;
}

export async function initTauri(opts: InitTauriOptions): Promise<TauriController> {
  const label = getCurrentWebviewWindow().label;
  const isMain = !!opts.autoStart;
  const local = opts.mode === "local";
  const manualGating = opts.gating === "manual";
  if (!local && !opts.endpoint) {
    throw new Error("[observer-tauri] endpoint is required in remote mode");
  }

  const meta: SessionMeta = {
    source: "tauri",
    appId: opts.appId,
    env: opts.env,
    release: opts.release,
    userAgent: navigator.userAgent,
    viewport: `${window.innerWidth}x${window.innerHeight}`,
    url: location.href,
    ...opts.meta,
  };
  // remote 专属调用（useSessionId 等）走 httpSink（local 下为 null，分支已隔离）；
  // Sink 接口共有的方法走 sink。
  const httpSink = local
    ? null
    : new HttpSink({ endpoint: opts.endpoint!, token: opts.token, meta });
  const sink: Sink = local ? new TauriSink() : httpSink!;
  const rec = new SegmentRecorder({
    sink,
    label,
    signals: opts.signals,
    recording: opts.recording,
    // P26 ⑦⑥：flush 间隔与段轮转旋钮透传（缺省 undefined = 现行为零 diff）
    flushInterval: opts.flushIntervalMs,
    maxSegmentDurationMs: opts.maxSegmentDurationMs,
    maxSegmentBytes: opts.maxSegmentBytes,
  });

  let currentSegmentId: string | null = null;
  let sessionBound = false;
  const unlistens: UnlistenFn[] = [];

  async function startSegment() {
    if (rec.active) return;
    const id = await rec.start();
    currentSegmentId = id;
  }
  async function stopSegment(reportHidden: boolean) {
    if (!rec.active) return;
    await rec.stop();
    if (reportHidden && currentSegmentId) {
      // local：TauriSink.appendLifecycle 为 no-op（hidden 已由 Rust 落 windows.jsonl），
      // 调用无害且保持 remote 路径逐行为等价
      await sink.appendLifecycle({
        type: "hidden",
        label,
        segmentId: currentSegmentId,
        t: Date.now(),
      });
    }
    currentSegmentId = null;
  }

  // 会话广播：active -> 开段（remote 注入 bind_session 广播的 sessionId；local 忽略会话
  // 字段——TauriSink 无需 sessionId，会话状态与 id 生命周期在插件 Rust 侧）。
  // !active -> 停段 +（仅 remote 主窗口）endSession：local 的会话结束即 stop_session
  // 本身（endedAt 已由 Rust 落盘），再调只会空转第二次 stop_session。
  unlistens.push(
    await listen<{ active: boolean; sessionId?: string; id?: string }>(
      "recording-session",
      async (e) => {
        if (e.payload.active) {
          if (!local && e.payload.sessionId && !sessionBound) {
            httpSink?.useSessionId(e.payload.sessionId);
            sessionBound = true;
          }
          // manual 门控（P17）：会话活跃只置态/绑 sessionId，段由宿主策略开
          if (!manualGating) await startSegment();
        } else {
          // P22 D6a：重置一次性守卫，下一会话的 bind_session 广播才能被各窗重新
          // 消费——否则段事件继续上报已 endSession 的旧 sessionId
          sessionBound = false;
          await stopSegment(false);
          if (isMain && !local) await sink.endSession();
        }
      },
    ),
  );

  // 段事件：start 开新段；stop 停段。remote 需补报 hidden（server 侧无 Rust 落盘）；
  // local 同路径调用 no-op appendLifecycle，保持逐行为等价。
  unlistens.push(
    await listen<{ action: "start" | "stop" }>("segment", async (e) => {
      if (e.payload.action === "start") {
        await startSegment();
      } else {
        await stopSegment(true);
      }
    }),
  );

  // 窗口聚焦：仅 remote 注册。local 的 focus 由 Rust on_window_event 直接落盘，
  // 插件 Local 分支不 emit observer-lifecycle，监听了也收不到。
  if (!local) {
    unlistens.push(
      await listen<{ type: "focus"; label: string; t: number }>(
        "observer-lifecycle",
        async (e) => {
          if (e.payload.type === "focus") {
            await sink.appendLifecycle({
              type: "focus",
              label: e.payload.label,
              t: e.payload.t,
            });
          }
        },
      ),
    );
  }

  // 兜底：挂载时会话已进行（主窗口已 start/bind），取会话状态自启。
  // remote：is_recording_active + session_id（bind 广播过的 sessionId）；
  // local：session_id 恒 null（Remote 专用命令，读 remote_session_id）——勿调，
  // 只查 is_recording_active 即开段。
  try {
    const active = await invoke<boolean>("plugin:observer|is_recording_active");
    if (active) {
      if (!local) {
        const sid = await invoke<string | null>("plugin:observer|session_id");
        if (sid) {
          httpSink?.useSessionId(sid);
          sessionBound = true;
          if (!manualGating) await startSegment();
        }
      } else if (!manualGating) {
        await startSegment();
      }
    }
  } catch (e) {
    console.error("[observer-tauri] fallback start failed", e);
  }

  // 主窗口 autoStart。remote：HttpSink.startSession 拿 sessionId + bind_session 广播；
  // local：插件 start_session 建目录并广播 recording-session{active:true,id}
  // （各窗口含主窗自启），无需 bind_session。
  if (opts.autoStart) {
    try {
      if (local) {
        await invoke("plugin:observer|start_session");
      } else {
        const sid = await sink.startSession();
        sessionBound = true;
        await invoke("plugin:observer|bind_session", { sessionId: sid });
      }
    } catch (e) {
      console.error("[observer-tauri] autoStart failed", e);
    }
  }

  return {
    get active() {
      return rec.active;
    },
    async stop() {
      unlistens.forEach((fn) => fn?.());
      unlistens.length = 0;
      await rec.destroy();
      // Local 主窗口：显式结束会话（stop_session 写 endedAt + 广播停各窗）。
      // remote 保持原行为不动：其会话结束由 stop_session 广播 -> 主窗口 endSession 驱动。
      if (local && isMain) {
        try {
          await invoke("plugin:observer|stop_session");
        } catch (e) {
          console.error("[observer-tauri] stop_session failed", e);
        }
      }
    },
    // 会话级启停（P22 D5）：不 unlisten、不销毁，监听链跨会话复用。startSession 幂等
    // 收口借插件的 is_recording_active/stop_session（双模统一）；remote 分支先置
    // sessionBound 再 bind 广播（本窗已绑，广播回来被 !sessionBound 守卫跳过）。
    async startSession(meta?: SessionMeta) {
      if (await invoke<boolean>("plugin:observer|is_recording_active")) {
        await invoke("plugin:observer|stop_session");
      }
      if (local) {
        // Rust 建目录/写 meta（merged_meta 保留键保护）/广播，各窗自启段
        await invoke("plugin:observer|start_session", { meta });
      } else {
        const sid = await sink.startSession(meta);
        httpSink?.useSessionId(sid);
        sessionBound = true;
        await invoke("plugin:observer|bind_session", { sessionId: sid });
      }
    },
    async stopSession() {
      // 双模同一 invoke：Local 写 endedAt；Remote 清态 + 广播
      // （主窗 endSession 由既有 recording-session{active:false} 监听驱动）。
      await invoke("plugin:observer|stop_session");
    },
    async listSessions() {
      if (!local) throw new Error("[observer-tauri] listSessions 仅 Local 模式可用");
      return invoke<unknown[]>("plugin:observer|list_sessions");
    },
    async exportSession(sessionId: string) {
      if (!local) throw new Error("[observer-tauri] exportSession 仅 Local 模式可用");
      return invoke<unknown>("plugin:observer|export_session", { sessionId });
    },
    async exportSessionToFile(sessionId: string, path: string, opts?: { compress?: boolean }) {
      if (!local) throw new Error("[observer-tauri] exportSessionToFile 仅 Local 模式可用");
      return invoke<number>("plugin:observer|export_session_to_file", {
        sessionId,
        path,
        compress: opts?.compress ?? false,
      });
    },
    // 一键打包上传（P24 D6/D7/D10）：ids 缺省取 list_sessions 全集；gzip "auto"
    // 批前探测一次（失败回退明文）；串行 for-await，单会话失败不中断（catch 继续）。
    async uploadSessions(ids, opts) {
      if (!local) throw new Error("[observer-tauri] uploadSessions 仅 Local 模式可用");
      const targets =
        ids ??
        (await invoke<unknown[]>("plugin:observer|list_sessions"))
          .map((s) => (typeof (s as { id?: unknown })?.id === "string" ? (s as { id: string }).id : ""))
          .filter(Boolean);
      const useGzip =
        opts.gzip === true
          ? true
          : opts.gzip === false
            ? false
            : await probeRequestGzip(opts.endpoint, opts.token);
      const total = targets.length;
      const results: UploadSessionResult[] = [];
      for (let i = 0; i < total; i++) {
        const sessionId = targets[i];
        opts.onProgress?.({ sessionId, index: i, total });
        try {
          const bundle = await invoke<Bundle>("plugin:observer|export_session", { sessionId });
          const { sessionId: remoteId } = await uploadBundle(bundle, {
            endpoint: opts.endpoint,
            token: opts.token,
            gzip: useGzip,
          });
          const r: UploadSessionResult = { sessionId, ok: true, remoteId };
          results.push(r);
          opts.onResult?.(r);
        } catch (e) {
          const r: UploadSessionResult = {
            sessionId,
            ok: false,
            error: e instanceof Error ? e.message : String(e),
          };
          results.push(r);
          opts.onResult?.(r);
        }
      }
      return results;
    },
    // 手动档（P17 D4/D5）：方法体引用的是上方同名局部闭包（对象方法名不入词法
    // 作用域，无递归风险）。startSegment/stopSegment 闭包自带 rec.active 幂等守卫。
    async startSegment() {
      await startSegment();
    },
    async stopSegment() {
      // 手动停段是宿主策略边界：不补 hidden lifecycle（D5）
      await stopSegment(false);
    },
    signal(plugin: SignalPlugin, payload: unknown) {
      rec.signal(plugin, payload);
    },
  };
}

// 复用 SDK 构件导出 + Local 模式 Sink（P16 下沉，console 侧 re-export 复用）
export { TauriSink } from "./sink";
export { HttpSink, SegmentRecorder, uploadBundle, probeRequestGzip } from "@prism-obs/observer-sdk";
export type {
  InitOptions,
  RecordingOptions,
  RecordProfile,
  UploadOptions,
  UploadResult,
} from "@prism-obs/observer-sdk";
