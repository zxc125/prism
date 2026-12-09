import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { SegmentRecorder } from "./segment-recorder";
import type { RREvent, Sink } from "./types";

// rrweb 桩：node 环境无 document，且单测聚焦 SegmentRecorder 自身的
// 缓冲/串行/信号逻辑，不关心 rrweb 产出的事件。record 返回 stop 函数。
vi.mock("@prism-obs/rrweb", () => ({ record: () => () => {} }));

type Batch = { segmentId: string; events: RREvent[] };

/**
 * 可控 Sink：默认 appendEvents 立即 resolve；hold() 后返回挂起 promise，
 * release() 释放——用于构造「在途批」场景。串行化保证同时至多一批在途。
 * network hook 引用 XMLHttpRequest（node 无此全局），测试统一跳过。
 */
function createSink() {
  let holding = false;
  let held: (() => void) | null = null;
  const batches: Batch[] = [];
  const appendEvents = vi.fn((segmentId: string, events: RREvent[]) => {
    batches.push({ segmentId, events });
    if (!holding) return Promise.resolve();
    return new Promise<void>((resolve) => {
      held = resolve;
    });
  });
  const sink: Sink = {
    startSession: async () => "s",
    beginSegment: async () => "main#0",
    appendEvents,
    appendLifecycle: async () => {},
    endSession: async () => {},
    isRecordingActive: async () => false,
  };
  return {
    sink,
    appendEvents,
    batches,
    /** 之后到达的批挂起（至多一批，串行化保证） */
    hold: () => {
      holding = true;
    },
    /** 释放挂起批并恢复正常 resolve */
    release: () => {
      holding = false;
      const h = held;
      held = null;
      h?.();
    },
    signals: { network: false } as const,
  };
}

// start() 内部用 window.setInterval 起 flush 定时器（node 环境无 window）
function stubWindow() {
  vi.stubGlobal("window", {
    setInterval: globalThis.setInterval.bind(globalThis),
    clearInterval: globalThis.clearInterval.bind(globalThis),
    addEventListener: () => {},
    removeEventListener: () => {},
  });
}

describe("SegmentRecorder flush 串行化（P17 D2）", () => {
  beforeEach(stubWindow);
  afterEach(() => {
    vi.unstubAllGlobals();
    vi.clearAllMocks();
  });

  it("在途批未完成时新事件并入下一批，invoke 到达序 = 发送序", async () => {
    const { sink, appendEvents, hold, release, signals } = createSink();
    const rec = new SegmentRecorder({ sink, label: "main", signals });
    await rec.start();

    rec.signal("console", { n: 1 });
    hold();
    const first = rec.flush();
    expect(appendEvents).toHaveBeenCalledTimes(1);

    // 在途期间注入新事件再 flush：早退不并发，事件留在 buffer
    rec.signal("console", { n: 2 });
    await rec.flush();
    expect(appendEvents).toHaveBeenCalledTimes(1);

    release();
    await first;

    // 下一批发出，且晚于第一批（到达序 = 发送序）
    await rec.flush();
    expect(appendEvents).toHaveBeenCalledTimes(2);
    expect(appendEvents.mock.calls[0][0]).toBe("main#0");
    expect(appendEvents.mock.calls[1][0]).toBe("main#0");
  });

  it("stop() 先等在途批再尾 flush，段残留不丢", async () => {
    const { sink, appendEvents, hold, release, signals } = createSink();
    const rec = new SegmentRecorder({ sink, label: "main", signals });
    await rec.start();

    rec.signal("console", { n: 1 });
    hold();
    const first = rec.flush();
    rec.signal("console", { n: 2 }); // 在途期间到达

    const stopped = rec.stop();
    // stop 不与在途批并发
    expect(appendEvents).toHaveBeenCalledTimes(1);

    release();
    await first;
    await stopped;

    // 尾 flush 补发在途期间到达的事件，仍归属原段
    expect(appendEvents).toHaveBeenCalledTimes(2);
    expect(appendEvents.mock.calls[1][1]).toHaveLength(1);
    expect(
      JSON.parse(JSON.stringify(appendEvents.mock.calls[1][1][0])),
    ).toMatchObject({
      type: 6,
      data: { plugin: "console", payload: { n: 2 } },
    });
    expect(rec.active).toBe(false);
  });
});

describe("SegmentRecorder.signal（P17 D1）", () => {
  beforeEach(stubWindow);
  afterEach(() => {
    vi.unstubAllGlobals();
    vi.clearAllMocks();
  });

  it("段未活跃时丢弃，活跃时以 type:6 进 buffer", async () => {
    const { sink, appendEvents, signals } = createSink();
    const rec = new SegmentRecorder({ sink, label: "main", signals });

    rec.signal("error", { m: "idle" }); // 未开段：丢弃
    await rec.start();
    await rec.flush(); // buffer 空，不发送
    expect(appendEvents).not.toHaveBeenCalled();

    rec.signal("console", { n: 1 });
    await rec.flush();
    expect(appendEvents).toHaveBeenCalledTimes(1);
    expect(
      JSON.parse(JSON.stringify(appendEvents.mock.calls[0][1][0])),
    ).toMatchObject({
      type: 6,
      data: { plugin: "console", payload: { n: 1 } },
    });
  });
});

// ---- P26 ⑤：raw 批直写 + 回退 ----

/** raw 能力 Sink：appendEventsRaw 可控失败；beginSegment 产出递增段 id。 */
function createRawSink(opts?: {
  rawFail?: boolean;
  beginFailAfterFirst?: boolean;
}) {
  let seq = 0;
  const batches: Batch[] = [];
  const rawBodies: Uint8Array[] = [];
  const beginSegment = vi.fn(async () => {
    seq += 1;
    if (opts?.beginFailAfterFirst && seq > 1) {
      throw new Error("session not active");
    }
    return `main#${seq - 1}`;
  });
  const appendEvents = vi.fn(async (segmentId: string, events: RREvent[]) => {
    batches.push({ segmentId, events });
  });
  const appendEventsRaw = vi.fn(async (body: Uint8Array) => {
    if (opts?.rawFail) {
      throw new Error("not allowed: append_events_raw");
    }
    rawBodies.push(body);
  });
  const sink: Sink = {
    startSession: async () => "s",
    beginSegment,
    appendEvents,
    appendEventsRaw,
    appendLifecycle: async () => {},
    endSession: async () => {},
    isRecordingActive: async () => false,
  };
  return {
    sink,
    beginSegment,
    appendEvents,
    appendEventsRaw,
    batches,
    rawBodies,
    signals: { network: false } as const,
  };
}

function headerOf(body: Uint8Array): string {
  return new TextDecoder().decode(body).split("\n")[0];
}

describe("SegmentRecorder raw 批（P26 ⑤）", () => {
  beforeEach(stubWindow);
  afterEach(() => {
    vi.unstubAllGlobals();
    vi.clearAllMocks();
    vi.restoreAllMocks();
  });

  it("flush 走 raw 路径，批 = 头行 meta + 事件行，与结构化路径产物语义同构（G3 规范锚点在 Rust 侧）", async () => {
    const plain = createSink();
    const raw = createRawSink();
    const recA = new SegmentRecorder({
      sink: plain.sink,
      label: "main",
      signals: plain.signals,
    });
    const recB = new SegmentRecorder({
      sink: raw.sink,
      label: "main",
      signals: raw.signals,
    });
    await recA.start();
    await recB.start();
    for (const p of [{ n: 1 }, { n: 2 }]) {
      recA.signal("console", p);
      recB.signal("console", p);
    }
    await recA.flush();
    await recB.flush();

    expect(raw.appendEventsRaw).toHaveBeenCalledTimes(1);
    expect(raw.appendEvents).not.toHaveBeenCalled();
    const structured = plain.appendEvents.mock.calls[0][1].map((e) =>
      JSON.stringify(e),
    );
    const text = new TextDecoder().decode(raw.appendEventsRaw.mock.calls[0][0]);
    const lines = text.split("\n").filter((l) => l.length > 0);
    expect(lines[0]).toBe('{"segmentId":"main#0"}');
    expect(lines.slice(1)).toEqual(structured);
  });

  it("raw 失败回退旧路径重发同一批，且回退日志可观测（D5）", async () => {
    const errSpy = vi
      .spyOn(console, "error")
      .mockImplementation(() => {});
    const { sink, appendEventsRaw, appendEvents, signals } = createRawSink({
      rawFail: true,
    });
    const rec = new SegmentRecorder({ sink, label: "main", signals });
    await rec.start();
    rec.signal("console", { n: 1 });
    await rec.flush();

    expect(appendEventsRaw).toHaveBeenCalledTimes(1);
    expect(appendEvents).toHaveBeenCalledTimes(1);
    expect(appendEvents.mock.calls[0][0]).toBe("main#0");
    expect(appendEvents.mock.calls[0][1]).toHaveLength(1);
    expect(errSpy).toHaveBeenCalledWith(
      "[recorder] append_events_raw failed, falling back",
      expect.any(Error),
    );
  });
});

describe("SegmentRecorder 段轮转（P26 ⑥）", () => {
  beforeEach(stubWindow);
  afterEach(() => {
    vi.unstubAllGlobals();
    vi.clearAllMocks();
    vi.restoreAllMocks();
  });

  it("累计字节超阈触发轮转（显式 stop→start，批归属旧段/新段正确）", async () => {
    const { sink, beginSegment, appendEventsRaw, signals } = createRawSink();
    const rec = new SegmentRecorder({
      sink,
      label: "main",
      signals,
      maxSegmentBytes: 10,
    });
    await rec.start(); // main#0

    rec.signal("console", { n: 1 }); // 批字节 > 10
    await rec.flush(); // 发送 → 超阈 → stop → start(main#1)
    expect(beginSegment).toHaveBeenCalledTimes(2);
    expect(rec.active).toBe(true);

    // 新批归属新段
    rec.signal("console", { n: 2 });
    await rec.flush();
    expect(headerOf(appendEventsRaw.mock.calls[0][0])).toBe(
      '{"segmentId":"main#0"}',
    );
    expect(headerOf(appendEventsRaw.mock.calls[1][0])).toBe(
      '{"segmentId":"main#1"}',
    );
  });

  it("轮转时在途批后的残留事件随旧段尾批发出（陷阱 1：显式 await stop→start，裸 start 会丢）", async () => {
    const { sink, beginSegment, appendEventsRaw, signals } = createRawSink();
    const rec = new SegmentRecorder({
      sink,
      label: "main",
      signals,
      maxSegmentBytes: 10,
    });
    await rec.start(); // main#0

    // 批 1 在途，事件 2 在途期间到达（stop() 时 buffer 非空——尾批场景）
    const holding: Array<() => void> = [];
    appendEventsRaw.mockImplementationOnce(
      (body: Uint8Array) =>
        new Promise<void>((resolve) => {
          void body;
          holding.push(resolve);
        }),
    );
    rec.signal("console", { n: 1 });
    const first = rec.flush();
    rec.signal("console", { n: 2 }); // 在途期间到达 → buffer 残留
    holding.forEach((r) => r());
    await first; // 批 1 送达 → 超阈 → stop()（尾批 n:2 归 main#0）→ start(main#1)

    expect(headerOf(appendEventsRaw.mock.calls[0][0])).toBe(
      '{"segmentId":"main#0"}',
    );
    // 残留事件应作为旧段尾批发出，不得丢弃
    expect(headerOf(appendEventsRaw.mock.calls[1][0])).toBe(
      '{"segmentId":"main#0"}',
    );
    expect(beginSegment).toHaveBeenCalledTimes(2);
    expect(rec.active).toBe(true);
  });

  it("会话已停时轮转 start 失败被捕获记日志，不抛出（陷阱 3：不静默停摆）", async () => {
    const errSpy = vi.spyOn(console, "error").mockImplementation(() => {});
    const { sink, beginSegment, appendEventsRaw, signals } = createRawSink({
      beginFailAfterFirst: true,
    });
    const rec = new SegmentRecorder({
      sink,
      label: "main",
      signals,
      maxSegmentBytes: 1,
    });
    await rec.start(); // main#0
    rec.signal("console", { n: 1 });
    await expect(rec.flush()).resolves.toBeUndefined(); // 不抛

    expect(appendEventsRaw).toHaveBeenCalledTimes(1); // 批已送达
    expect(beginSegment).toHaveBeenCalledTimes(2); // 轮转尝试过
    expect(rec.active).toBe(false); // 段停（会话已停）
    expect(errSpy).toHaveBeenCalledWith(
      "[recorder] segment rotation failed",
      expect.any(Error),
    );
  });

  it("旋钮缺省不轮转（现行为零 diff）", async () => {
    const { sink, beginSegment, signals } = createRawSink();
    const rec = new SegmentRecorder({ sink, label: "main", signals });
    await rec.start();
    rec.signal("console", { n: 1 });
    await rec.flush();
    rec.signal("console", { n: 2 });
    await rec.flush();
    expect(beginSegment).toHaveBeenCalledTimes(1);
  });

  it("连续 stop 幂等（stop 不重开段的不变量；manual 判闲/停会话重复触发的兜底）", async () => {
    const { sink, beginSegment, signals } = createRawSink();
    const rec = new SegmentRecorder({
      sink,
      label: "main",
      signals,
      maxSegmentBytes: 1,
    });
    await rec.start();
    rec.signal("console", { n: 1 });
    await rec.flush(); // 轮转 → main#1
    await rec.stop(); // 判闲停段
    await rec.stop(); // 停会话路径重复触发：no-op 不抛
    expect(rec.active).toBe(false);
    expect(beginSegment).toHaveBeenCalledTimes(2);
  });
});
