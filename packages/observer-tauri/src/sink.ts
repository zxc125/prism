/**
 * Local 模式 Sink：包装 tauri-plugin-observer 的命令（`plugin:observer|*`）。
 *
 * Rust 直接落盘到宿主应用自己的 `appDataDir/recordings/`；窗口生命周期（hidden/focus）
 * 由插件 on_window_event 直接落 windows.jsonl，故 appendLifecycle 为 no-op。
 *
 * P16 起由 console（src/composables/sink.ts）下沉至此：console self-obs 与外部应用
 * Local 模式共用同一实现，经 index.ts re-export。
 */

import { invoke } from "@tauri-apps/api/core";
import type {
  LifecycleEvent,
  RREvent,
  SessionMeta,
  Sink,
} from "@prism-obs/observer-sdk";

export class TauriSink implements Sink {
  async startSession(_meta?: SessionMeta): Promise<string> {
    return invoke<string>("plugin:observer|start_session");
  }
  async beginSegment(_label?: string): Promise<string> {
    // label 由 Rust 按调用窗口推导，无需前端传
    return invoke<string>("plugin:observer|begin_segment");
  }
  async appendEvents(segmentId: string, events: RREvent[]): Promise<void> {
    await invoke("plugin:observer|append_events", { segmentId, events });
  }
  /**
   * P26 ⑤：raw 批直写。Uint8Array invoke args = raw body（@tauri-apps/api
   * `InvokeArgs` 含 `Uint8Array` → `InvokeBody::Raw`），宿主零 serde 值树
   * （内存棘轮治理 G1）；失败由 SegmentRecorder 回退 appendEvents 重发同一批（D5，
   * 回退日志在 SDK 侧）。需插件 ≥0.8.0（含 `allow-append-events-raw` ACL）——
   * 旧插件上本方法 invoke 被拒，回退路径兜底。
   *
   * ⚠ 调用契约（P26 终审 T4）：本方法**必须**经理 SegmentRecorder 的 flush 串行链
   * 调用（同段至多一个在途批，保序依据）。绕过直调（同段并发两批）会破坏段内事件
   * 顺序且绕开回退语义——插件 Rust 侧无单写者强制。
   */
  async appendEventsRaw(body: Uint8Array): Promise<void> {
    await invoke("plugin:observer|append_events_raw", body);
  }
  async appendLifecycle(_ev: LifecycleEvent): Promise<void> {
    // Local 模式窗口生命周期由 Rust on_window_event 直接落 windows.jsonl，前端不上报
  }
  async endSession(): Promise<void> {
    await invoke("plugin:observer|stop_session");
  }
  async isRecordingActive(): Promise<boolean> {
    return invoke<boolean>("plugin:observer|is_recording_active");
  }
}
