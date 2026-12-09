import { record } from "@prism-obs/rrweb";
import type { PrismStopHandler } from "@prism-obs/rrweb";
import { emitSignal, installSignalHooks } from "./signals";
import { resolveRecordOptions } from "./recording-profile";
import type {
  RecordingOptions,
  RREvent,
  SignalPlugin,
  SignalSet,
  Sink,
} from "./types";

const batchEncoder = new TextEncoder();

/**
 * P26 ⑤（D1）：整批拼为「头行 JSON 元数据 + 事件行」UTF-8 字节块。逐事件
 * JSON.stringify 与旧结构化路径（invoke serde 序列化）产出同构 JSONL 行（G3：
 * 产物逐行一致）；头行 segmentId 经 JSON.stringify 转义。
 */
function encodeBatch(segmentId: string, events: RREvent[]): Uint8Array {
  const parts: string[] = [`{"segmentId":${JSON.stringify(segmentId)}}`];
  for (const e of events) parts.push(JSON.stringify(e));
  return batchEncoder.encode(parts.join("\n") + "\n");
}

export interface SegmentRecorderOptions {
  sink: Sink;
  /** 段标签，作为 segmentId 前缀：self-obs 用窗口 label，web SDK 用 "web"。 */
  label: string;
  signals?: SignalSet;
  /** 录制量控（P14）：档位 + 免录区。缺省 = full 档，与全量录制等价。 */
  recording?: RecordingOptions;
  flushInterval?: number; // 默认 1000ms
  /**
   * P26 ⑥：段级轮转旋钮（G2 磁盘侧）——当前段时长超阈（ms）即 stop→start 开新段
   * （record() 重挂载自带 Meta + FullSnapshot，新段自洽可独立回放；段文件复用
   * `<label>#<n>` 递增，Rust 零改动）。缺省 undefined = 不轮转（现行为零 diff）。
   */
  maxSegmentDurationMs?: number;
  /**
   * P26 ⑥：当前段累计写入字节超阈即轮转。缺省 undefined = 不轮转。注意：字节计数
   * 来自 raw 批 body（Sink 实现 `appendEventsRaw` 时累加）；无 raw 能力的 Sink
   * （如 HttpSink）字节维恒不触发——时长维（maxSegmentDurationMs）不受影响。
   */
  maxSegmentBytes?: number;
}

/**
 * 单段录制器：beginSegment -> 启动 rrweb record + 信号 hook + 定时 flush；
 * stop -> 卸载 hook、flush 残留事件。同一实例可多次 start/stop（self-obs 复用窗口）。
 *
 * self-obs（useRecorder）与外部 SDK 共用此类：差别仅在 Sink 注入与驱动方式
 *（self-obs 由 Rust 事件驱动 start/stop；SDK 自驱）。
 */
export class SegmentRecorder {
  private segmentId: string | null = null;
  private stopFn: (() => void) | null = null;
  private stopHooks: (() => void) | null = null;
  private buffer: RREvent[] = [];
  /** P26 ⑥：当前段累计写入字节数（raw 批 body 长度累加；start/轮转归零）。 */
  private batchBytes = 0;
  /** 在途 flush（P17 D2）：非 null 表示有一批 appendEvents 未完成，新事件留在 buffer 并入下一批。 */
  private flushing: Promise<void> | null = null;
  private flushTimer: number | null = null;
  private segStart = 0;
  private destroyed = false;

  constructor(private opts: SegmentRecorderOptions) {}

  get active(): boolean {
    return this.segmentId != null;
  }

  /**
   * 更新录制量控/信号配置（P14）：对下一段生效（start() 时才读取）。
   * self-obs 在每次开段前从持久化设置刷新，无需重建实例。
   */
  configure(next: { recording?: RecordingOptions; signals?: SignalSet }): void {
    if ("recording" in next) this.opts.recording = next.recording;
    if ("signals" in next) this.opts.signals = next.signals;
  }

  async start(): Promise<string> {
    if (this.destroyed) return "";
    // 防止重复开段：先停掉已有录制与信号 hook
    if (this.stopFn || this.stopHooks) {
      this.stopFn?.();
      this.stopFn = null;
      this.stopHooks?.();
      this.stopHooks = null;
    }
    const id = await this.opts.sink.beginSegment(this.opts.label);
    if (this.destroyed) return id;
    this.segmentId = id;
    this.buffer = [];
    this.batchBytes = 0;
    this.segStart = Date.now();
    const emit = (e: RREvent) => {
      this.buffer.push(e);
    };
    // 量控参数在 start() 时 resolve（P14）：configure() 的变更对下一段生效
    const stop = record({ emit, ...resolveRecordOptions(this.opts.recording) });
    this.stopFn = typeof stop === "function" ? (stop as () => void) : null;
    this.stopHooks = installSignalHooks(emit, this.segStart, this.opts.signals);
    if (this.flushTimer == null) {
      this.flushTimer = window.setInterval(
        () => {
          void this.flush();
        },
        this.opts.flushInterval ?? 1000,
      );
    }
    return id;
  }

  async stop(): Promise<void> {
    this.stopHooks?.();
    this.stopHooks = null;
    if (this.stopFn) {
      const stop = this.stopFn;
      this.stopFn = null;
      stop();
      // P27 S3：slice 启用时 stop 闭包同步段挂 __prismScheduling（drainSync
      // 同步跑完在 stopFn 内），转发 scheduling 信号——此处 push 进尾批，
      // 随下方 sendBatch(false) 一次发出
      this.forwardSchedulingStats(stop);
    }
    // 先等在途批完成（P17 D2）：在途批在 flush 起点已抓取段 id、归属当前段；
    // 不等则两批并发 invoke，async 化后的 append_events 到达序不再保证
    if (this.flushing) {
      try {
        await this.flushing;
      } catch {
        // flush() 内已记日志
      }
    }
    // P26 ⑥：尾批发送禁止轮转（allowRotate=false）——正在停段；若 flush 内递归
    // stop→start，外层收尾的 `this.segmentId = null` 会误杀轮转开出的新段
    await this.sendBatch(false);
    this.segmentId = null;
  }

  /**
   * 注入 type:6 诊断信号进当前段流（P17 D1）：与 installSignalHooks 的产出同构
   * （同一条 emit buffer、共享时间轴）。段未活跃时丢弃——宿主门控的「空闲异常兜底」
   * 应先 startSegment() 再 signal()。
   */
  signal(plugin: SignalPlugin, payload: unknown): void {
    if (this.segmentId == null) return;
    emitSignal((e) => this.buffer.push(e), this.segStart, plugin, payload);
  }

  /**
   * 同步停止：卸载 hook 并把残留事件塞进 Sink 的缓冲（HttpSink.appendEvents 的
   * 入队是同步的），用于 beforeunload 等无法 await 的路径。配合 HttpSink.flushBeacon。
   */
  stopSync(): void {
    this.stopHooks?.();
    this.stopHooks = null;
    if (this.stopFn) {
      const stop = this.stopFn;
      this.stopFn = null;
      stop();
      this.forwardSchedulingStats(stop);
    }
    if (this.segmentId && this.buffer.length) {
      const events = this.buffer;
      this.buffer = [];
      void this.opts.sink.appendEvents(this.segmentId, events);
    }
    this.segmentId = null;
  }

  /**
   * P27 S3：转发 fork stop 闭包挂载的 __prismScheduling 遥测（drainSync 产物，
   * dropped/escalateHistogram/per-phase 计时等）为 scheduling 信号。仅 slice
   * 启用时存在（原路径 stop 无此属性——T7 零 diff 面不含本分支）。段未活跃时
   * 丢弃（与 signal() 同语义）。
   */
  private forwardSchedulingStats(stop: () => void): void {
    const stats = (stop as PrismStopHandler).__prismScheduling;
    if (stats && this.segmentId != null) {
      emitSignal((e) => this.buffer.push(e), this.segStart, "scheduling", stats);
    }
  }

  async flush(): Promise<void> {
    await this.sendBatch(true);
  }

  /**
   * P26 ⑥：sendBatch(allowRotate)——flush 路径允许轮转；stop() 的尾批禁止
   * （见 stop() 注释）。
   */
  private async sendBatch(allowRotate: boolean): Promise<void> {
    // 串行化（P17 D2）：在途批未完成时早退，buffer 里的新事件并入下一批（调用方
    // 不能把「await flush() 返回」理解为「已送达」——在途时本调用只入队等待）；
    // 因此批次 N+1 的 invoke 发生在批次 N 响应之后，到达序 = 发送序——
    // Sink 侧（TauriSink -> async 命令）即使脱离主线程执行也不会乱序
    if (this.flushing || !this.segmentId || this.buffer.length === 0) return;
    const events = this.buffer;
    this.buffer = [];
    const segmentId = this.segmentId;
    const rawBody =
      typeof this.opts.sink.appendEventsRaw === "function"
        ? encodeBatch(segmentId, events)
        : null;
    try {
      // Promise.resolve 包一层：同步抛异常的自定义 Sink 也走 catch（与 P17 前语义一致），
      // 不让定时器路径（void this.flush()）变成 unhandled rejection
      const send =
        rawBody && this.opts.sink.appendEventsRaw
          ? this.opts.sink.appendEventsRaw(rawBody)
          : this.opts.sink.appendEvents(segmentId, events);
      const pending = Promise.resolve(send);
      this.flushing = pending.finally(() => {
        this.flushing = null;
      });
      await this.flushing;
      this.batchBytes += rawBody?.byteLength ?? 0;
    } catch (rawErr) {
      if (!rawBody || typeof this.opts.sink.appendEventsRaw !== "function") {
        console.error("[recorder] append_events failed", rawErr);
        return;
      }
      // P26 ⑤（D5）：raw 失败回退旧结构化路径重发同一批（行为保底，仅性能回退）。
      // 回退必须可观测——ACL 漏 allow-append-events-raw / raw 通道异常时唯一症状
      // 在这里，静默 = 优化失效且无从发现。
      console.error(
        "[recorder] append_events_raw failed, falling back",
        rawErr,
      );
      try {
        await this.opts.sink.appendEvents(segmentId, events);
        this.batchBytes += rawBody.byteLength;
      } catch (e) {
        console.error("[recorder] append_events failed", e);
      }
    }
    // P26 ⑥（D6）：轮转检查在批次送达之后——此时在途批已清（finally）、buffer 已空，
    // stop() 内部的 sendBatch(false) 早退，无重入无死锁。轮转必须显式 await stop()
    // → start()：裸 start() 靠守卫重开会丢旧段残留 buffer（P26 陷阱 1）；
    // 会话已停时 beginSegment reject（P26 陷阱 3），捕获记日志防静默停摆。
    if (allowRotate && this.shouldRotate()) {
      try {
        await this.stop();
        await this.start();
      } catch (e) {
        console.error("[recorder] segment rotation failed", e);
      }
    }
  }

  /** P26 ⑥：轮转判定（时长/字节两维，旋钮缺省 undefined = 永不轮转）。 */
  private shouldRotate(): boolean {
    if (this.segmentId == null) return false;
    const { maxSegmentDurationMs, maxSegmentBytes } = this.opts;
    if (
      maxSegmentDurationMs != null &&
      Date.now() - this.segStart >= maxSegmentDurationMs
    ) {
      return true;
    }
    if (maxSegmentBytes != null && this.batchBytes >= maxSegmentBytes) {
      return true;
    }
    return false;
  }

  destroy(): void {
    this.destroyed = true;
    void this.stop();
    if (this.flushTimer != null) {
      clearInterval(this.flushTimer);
      this.flushTimer = null;
    }
  }
}
