/** rrweb 事件 + 交错 type:6 诊断信号的统一事件类型（采集/传输/回放共用）。 */
export type RREvent = { timestamp: number } & Record<string, unknown>;

/** 会话来源：本机自录 / web SDK / tauri plugin。 */
export type Source = "self" | "web" | "tauri";

/** 宿主注入的会话归属用户（P22）。建议仅 id + 姓名，不带账号/手机号等敏感字段。 */
export interface SessionUserInfo {
  id: string;
  name?: string;
}

export interface SessionMeta {
  source?: Source;
  appId?: string;
  env?: string;
  release?: string;
  userAgent?: string;
  viewport?: string;
  url?: string;
  /** 会话归属用户（P22）：会话级 `startSession(meta)` 注入，Local 写入 session.json / Remote 随 `/ingest/session` body 上报。 */
  user?: SessionUserInfo;
}

export interface LifecycleEvent {
  type: "shown" | "hidden" | "focus";
  label: string;
  segmentId?: string;
  t: number;
}

/**
 * 采集端与落盘/上报之间的传输抽象。同一份采集逻辑（rrweb record + 信号 hook + 缓冲 flush）
 * 可对接不同 Sink：
 * - TauriSink：console 自录，进程内 invoke，零序列化；
 * - HttpSink：外部 SDK（web / tauri plugin）上报到 console 本地 HTTP server；
 * - IndexedDBSink：纯 web 独立回放场景，本地缓存（预留）。
 *
 * 会话级命令（startSession/endSession/appendLifecycle）在 self-obs 由 Rust/MainView 驱动，
 * useRecorder 只用 beginSegment/appendEvents/isRecordingActive；外部 SDK 用完整接口。
 */
export interface Sink {
  startSession(meta?: SessionMeta): Promise<string>;
  beginSegment(label?: string): Promise<string>;
  appendEvents(segmentId: string, events: RREvent[]): Promise<void>;
  /**
   * P26 ⑤：raw 批直写（可选能力）。body = 头行 JSON 元数据 + 事件行的 UTF-8
   * 字节块（SegmentRecorder.encodeBatch 组装）。实现此方法时 SegmentRecorder 的
   * flush 优先走 raw 路径（宿主零 serde 值树——内存棘轮治理 G1），失败由调用方
   * 回退 appendEvents 重发同一批（行为保底，仅性能回退）。HttpSink 暂不实现
   * （HTTP 上报链不受 P26 影响）。
   */
  appendEventsRaw?(body: Uint8Array): Promise<void>;
  appendLifecycle(ev: LifecycleEvent): Promise<void>;
  endSession(): Promise<void>;
  isRecordingActive(): Promise<boolean>;
}

export type SignalPlugin = "error" | "console" | "network" | "scheduling";

/** 诊断信号开关：默认全开；外部 SDK 可按需只开部分。 */
export type SignalSet = "all" | Partial<Record<SignalPlugin, boolean>>;

/** 录制档位（P14）：full=全量（默认，与旧版零差异）；balanced=高频通道收紧；minimal=仅关键交互。 */
export type RecordProfile = "full" | "balanced" | "minimal";

/**
 * 主线程削峰切片配置（P27 D8）：宿主入参键，经 resolveRecordOptions 映射为
 * fork record() 的 asyncMutationProcessing 键（v3 §5 参数表）。
 * 刻意用结构化局部类型（与 RecordTuning 同一策略），不 re-export fork 类型面。
 */
export interface MutationSliceOptions {
  /** 总开关 / 回滚（H6 A/B 归因翻转此键）。缺省 true（sdk 注入层缺省开）。 */
  enabled?: boolean;
  /** L0 基础 tick 预算 ms（fork 缺省 8）。 */
  budgetMs?: number;
  /** 爬梯硬顶 ms（fork 缺省 48）。 */
  maxTickMs?: number;
  /** 让渡原语：auto = scheduler.yield → MessageChannel → setTimeout(0)。 */
  yieldMode?: "auto" | "scheduler-yield" | "message-channel" | "set-timeout";
  /** 次闸：入队记录数阈值（fork 缺省 50000）。 */
  maxPendingRecords?: number;
  /** 主闸：队首滞龄 ms 阈值（fork 缺省 3000）。 */
  maxQueueDelayMs?: number;
  /** stop 排空预算 ms（fork 缺省 50）。 */
  drainBudgetMs?: number;
}

/**
 * 录制量控配置（P14）：解决高频页面（行情推送 → 密集 DOM mutation）下录制开销与无效数据。
 * 全缺省 = full 档，与全量录制等价。
 */
export interface RecordingOptions {
  profile?: RecordProfile;
  /** 免录区域：CSS selector 列表，命中元素及其子树的 DOM 变更不进事件流（rrweb blockSelector），回放显示占位。 */
  domBlocks?: string[];
  /**
   * 主线程削峰切片（P27 D8/D9）：缺省 { enabled: true }（升级即削峰）；
   * 显式 { enabled: false } = 完全省略 fork 键 = 原路径逐字（H6 A/B 归因的
   * false 腿 + T7 零 diff 锚点）。宿主显式参数恒生效（PRESETS spread 后写入）。
   */
  mutationSlice?: MutationSliceOptions;
}

/** 用户标注（与 annotations.jsonl 一行对应）。session 级，与事件流分离。 */
export interface Annotation {
  id: string;
  t: number; // 时间码（session 内 ms，相对 startedAt）
  label?: string; // 关联窗口/段标签
  text: string;
  author?: string;
  createdAt?: number;
}

/**
 * 离线会话的内存形态：IndexedDBSink 读路径产出 / parseBundle 解析后得到。
 * 与磁盘布局（session.json + windows.jsonl + segments/*.jsonl + annotations.jsonl）一一对应。
 */
export interface OfflineSessionData {
  session: SessionMeta & {
    id: string;
    startedAt: number;
    endedAt?: number;
    importedAt?: number;
  };
  windows: LifecycleEvent[];
  segments: Record<string, RREvent[]>;
  annotations: Annotation[];
}
