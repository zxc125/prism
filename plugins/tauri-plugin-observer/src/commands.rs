//! 录制协调命令。Local 模式落盘（console self-obs / 外部应用 opt-in 本地落盘，P16），
//! Remote 模式仅管状态 + 事件驱动；`list_sessions`/`export_session` 只读命令 Local 限定。
//!
//! 命令泛型 `R: Runtime` 以适配任意宿主 runtime（与 tauri-plugin-opener 一致）。

use std::fs::File;
use std::io::{BufWriter, Write as _};
use std::path::Path;
use std::sync::Mutex;

use serde_json::{json, Value};
use tauri::{AppHandle, Emitter, Manager, Runtime, State, Window};

use crate::config::{Mode, ObserverConfig};
use crate::session::Session;
use crate::storage::{
    append_events_file, append_lifecycle, build_export_bundle, finalize_session, now_ms,
    recordings_root_with, validate_session_id, write_export_bundle_streaming,
};
use crate::storage::list_sessions as storage_list_sessions;

type SessionState = Mutex<Session>;

/// session.json 内容组装（P22 起 start 专用；stop 走 `finalize_session` 只补 endedAt，
/// 不再经此重建）。`app_id` 为 None 时省键（P16 D9，与 console 现网 session.json 形态一致）。
fn session_meta_payload(
    source: &str,
    app_id: Option<&str>,
    id: &str,
    started_at: i64,
    ended_at: Option<i64>,
) -> Value {
    let mut m = serde_json::Map::new();
    m.insert("id".into(), json!(id));
    m.insert("source".into(), json!(source));
    if let Some(app) = app_id {
        m.insert("appId".into(), json!(app));
    }
    m.insert("startedAt".into(), json!(started_at));
    if let Some(ended) = ended_at {
        m.insert("endedAt".into(), json!(ended));
    }
    Value::Object(m)
}

/// 宿主 meta 合并进 session.json 载荷（P22 D3 保留键保护）：extra 逐键并入后**再插
/// 基础键**——id/source/appId/startedAt 是平台身份字段，宿主不可覆盖。extra 非 object
/// 报 Err（防呆）；`null` 视同 None（JS `invoke(..., { meta: null })` 反序列化为
/// `Some(Value::Null)`，不应误报）。
fn merged_meta(base: Value, extra: Option<&Value>) -> Result<Value, String> {
    let mut m = match extra {
        None | Some(Value::Null) => serde_json::Map::new(),
        Some(Value::Object(map)) => map.clone(),
        Some(_) => return Err("observer: session meta must be a JSON object".into()),
    };
    if let Value::Object(base_map) = base {
        for (k, v) in base_map {
            m.insert(k, v);
        }
    }
    Ok(Value::Object(m))
}

/// Local：建目录、写 session.json（宿主 `meta` 经 [`merged_meta`] 合并，P22）、置 active、
/// 补记初始 focus、广播 `recording-session{active:true,id}`。
/// Remote：仅置 active（会话目录由前端 HttpSink 在 console server 侧建），等 [`bind_session`]
/// 绑定 sessionId 后广播；`meta` 由前端随 `/ingest/session` body 上报，此处忽略。
/// `meta` 为 Option（P22 D1）：缺省 None = 存量调用零 diff。
#[tauri::command]
pub fn start_session<R: Runtime>(
    app: AppHandle<R>,
    state: State<'_, SessionState>,
    meta: Option<Value>,
) -> Result<String, String> {
    let id = format!("{}", now_ms());
    let started_at = now_ms();
    // P20：第一段锁内整 clone config——下方解析落盘根在锁外，无法持 `&s.config`
    // P26 ⑤（D4）：防御性回收上一会话残留句柄（stop_session 已 drain，此处兜底
    // 强杀/异常路径）；drain 出的句柄在锁外 drop（BufWriter drop 冲刷是 IO，不持锁）。
    let (cfg, stale_writers) = {
        let mut s = state.lock().map_err(|e| e.to_string())?;
        let stale_writers = s.drain_writers();
        s.id = Some(id.clone());
        s.started_at = started_at;
        s.active = true;
        s.segment_seq.clear();
        s.current.clear();
        s.remote_session_id = None;
        s.dir = None;
        (s.config.clone(), stale_writers)
    };
    drop(stale_writers);

    let dir = if cfg.mode == Mode::Local {
        // meta 合并在建目录前：非 object 宿主 meta 干净失败，不留半目录（P22）
        let payload = merged_meta(
            session_meta_payload(&cfg.source, cfg.app_id.as_deref(), &id, started_at, None),
            meta.as_ref(),
        )?;
        let dir = recordings_root_with(&app, &cfg).join(&id);
        std::fs::create_dir_all(dir.join("segments")).map_err(|e| e.to_string())?;
        std::fs::write(dir.join("session.json"), payload.to_string())
            .map_err(|e| e.to_string())?;
        state.lock().map_err(|e| e.to_string())?.dir = Some(dir.clone());
        Some(dir)
    } else {
        None
    };

    // 补记初始 focus：会话开始时当前聚焦窗口，避免 focus 时间线在 t=0 为空
    if let Some(dir) = dir {
        let skip_prefix = state
            .lock()
            .map_err(|e| e.to_string())?
            .config
            .skip_focus_prefix
            .clone();
        for (label, w) in app.webview_windows() {
            if !skip_prefix.is_empty() && label.starts_with(&skip_prefix) {
                continue;
            }
            if w.is_focused().unwrap_or(false) {
                let _ = append_lifecycle(
                    &dir,
                    json!({ "type": "focus", "label": label, "t": now_ms() }),
                );
                break;
            }
        }
    }

    app.emit("recording-session", json!({ "active": true, "id": id }))
        .map_err(|e| e.to_string())?;
    Ok(id)
}

/// Remote 模式专用：前端从 console `/ingest/session` 拿到 sessionId 后绑定，
/// 广播 `recording-session{active:true,sessionId}` 让各窗口共享同一 sessionId。
#[tauri::command]
pub fn bind_session<R: Runtime>(
    app: AppHandle<R>,
    state: State<'_, SessionState>,
    session_id: String,
) -> Result<(), String> {
    {
        let mut s = state.lock().map_err(|e| e.to_string())?;
        s.active = true;
        s.remote_session_id = Some(session_id.clone());
    }
    app.emit(
        "recording-session",
        json!({ "active": true, "sessionId": session_id }),
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

/// Remote 模式：子窗口取已绑定的 sessionId（主窗口尚未绑定时返回 null）。
#[tauri::command]
pub fn session_id(state: State<'_, SessionState>) -> Result<Option<String>, String> {
    Ok(state
        .lock()
        .map_err(|e| e.to_string())?
        .remote_session_id
        .clone())
}

/// 停止会话。Local：关闭活跃段记 hidden、`finalize_session` 只补 endedAt（P22 D2：
/// read-modify-write，宿主在 start 期注入的 user 等字段与 console `update_session_meta`
/// 写入的 name/note/tags 天然保留；旧实现整文件重建会全部冲掉）。Remote：清 sessionId。
/// 两者都广播 `recording-session{active:false}`。
#[tauri::command]
pub fn stop_session<R: Runtime>(app: AppHandle<R>, state: State<'_, SessionState>) -> Result<(), String> {
    let (dir, mode, retired_writers) = {
        let mut s = state.lock().map_err(|e| e.to_string())?;
        s.active = false;
        s.remote_session_id = None;
        let open_segs: Vec<(String, String)> = s.current.drain().collect();
        // P26 ⑤（D4）：句柄全量回收——写侧本无事件缓存，这里冲刷的是各段 BufWriter
        // 残留缓冲（≤256KB/段）；锁内只收集，drop 冲刷在锁外。
        let retired_writers = s.drain_writers();
        if let Some(dir) = &s.dir {
            let now = now_ms();
            for (label, seg) in open_segs {
                let _ = append_lifecycle(
                    dir,
                    json!({ "type": "hidden", "label": label, "segmentId": seg, "t": now }),
                );
            }
        }
        (s.dir.clone(), s.config.mode, retired_writers)
    };
    drop(retired_writers); // 锁外冲刷
    if mode == Mode::Local {
        if let Some(dir) = dir {
            // finalize_session 即 read-modify-write 只补 endedAt（storage.rs），等价于方案
            // §4.1 的 merge_session_meta 而少一轮文件读写。session.json 由 start 必建，
            // 缺失时失败 best-effort（与原写回同级容忍）。
            let _ = finalize_session(&dir, now_ms());
        }
    }
    app.emit("recording-session", json!({ "active": false }))
        .map_err(|e| e.to_string())?;
    Ok(())
}

#[tauri::command]
pub fn is_recording_active(state: State<'_, SessionState>) -> bool {
    state.lock().map(|s| s.active).unwrap_or(false)
}

/// 由窗口挂载时调用（首次创建）或收到 segment:start 后调用（复用显示）。
/// Local：分配 segmentId `<label>#<n>`、记 shown、返回给前端。
/// Remote：no-op（segmentId 由前端 HttpSink 自分配并上报），仅保留命令以兼容统一 Sink 接口。
#[tauri::command]
pub fn begin_segment<R: Runtime>(
    app: AppHandle<R>,
    state: State<'_, SessionState>,
    window: Window<R>,
) -> Result<String, String> {
    let label = window.label().to_string();
    let (seg, dir, mode, retired_writer) = {
        let mut s = state.lock().map_err(|e| e.to_string())?;
        if !s.active {
            return Err("session not active".into());
        }
        if s.config.mode == Mode::Local {
            let n = s.segment_seq.entry(label.clone()).or_insert(0);
            let seg = format!("{}#{}", label, n);
            *n += 1;
            // P26 ⑤（D4）：同窗口换段回收旧段句柄——⑥ SDK 轮转 / 手动 stop→start
            // 会在无 hide 事件时重入 begin_segment，不回收则句柄随轮转无界积累
            // （新常驻态必须有界）。
            let retired_writer = match s.current.get(&label).cloned() {
                Some(old) if old != seg => s.take_writer(&old),
                _ => None,
            };
            s.current.insert(label.clone(), seg.clone());
            (seg, s.dir.clone(), Mode::Local, retired_writer)
        } else {
            (String::new(), None, Mode::Remote, None)
        }
    };
    drop(retired_writer); // 锁外冲刷（旧段残留缓冲落盘）
    if mode == Mode::Local {
        if let Some(dir) = dir {
            append_lifecycle(
                &dir,
                json!({ "type": "shown", "label": label, "segmentId": seg, "t": now_ms() }),
            )?;
        }
    }
    let _ = app; // 保留以备扩展
    Ok(seg)
}

/// Local 模式：追加事件到 segment 文件。Remote 模式 no-op（前端走 HttpSink）。
///
/// `(async)`（P17 D3）：非 async 命令默认执行在主线程（macOS = NSApplication 事件
/// 循环线程），加 `(async)` 后 serde 反序列化 + 写盘脱离主线程，不再阻塞全进程窗口
/// 事件循环。保序论证：① 同窗口——SDK flush 串行化（observer-sdk SegmentRecorder）
/// 保证同一 recorder 至多一个在途 invoke，下一批发送在前一批响应之后，到达序 = 发送序；
/// ② 跨窗口——segmentId 不同即文件不同，`append(true)` 只保单文件完整性且互不交叉；
/// ③ begin/append 无竞态——`rec.start()` await `begin_segment` 之后才启动 rrweb 与
/// flush 定时器。命令名不变，`observer:default` 权限与 `generate_handler![]` 注册零改动。
#[tauri::command(async)]
pub fn append_events(
    state: State<'_, SessionState>,
    segment_id: String,
    events: Vec<Value>,
) -> Result<(), String> {
    let (dir, mode) = {
        let s = state.lock().map_err(|e| e.to_string())?;
        (s.dir.clone(), s.config.mode)
    };
    if mode == Mode::Local {
        if let Some(dir) = dir {
            append_events_file(&dir, &segment_id, &events)?;
        }
    }
    Ok(())
}

// ---- P26 ⑤：raw 批直写（原始字节 IPC，宿主零值树） ----

/// P26 ⑤：廉价残行校验——括号配平（感知字符串与转义），字节级单遍扫描。
/// 与 observer-storage bundle.rs `json_balanced`（P19 读路径直拼校验）**同构的私有
/// 副本**：不为校验手段给 storage 加 pub API 逼出 0.4.0 发版（P26 D3 storage 零发版）；
/// 两处语义如有演进须同步（出处锚：bundle.rs:116-144）。
fn json_balanced(line: &str) -> bool {
    let mut depth: i32 = 0;
    let mut in_str = false;
    let mut escaped = false;
    for b in line.bytes() {
        if in_str {
            if escaped {
                escaped = false;
            } else if b == b'\\' {
                escaped = true;
            } else if b == b'"' {
                in_str = false;
            }
            continue;
        }
        match b {
            b'"' => in_str = true,
            b'{' | b'[' => depth += 1,
            b'}' | b']' => {
                depth -= 1;
                if depth < 0 {
                    return false;
                }
            }
            _ => {}
        }
    }
    !in_str && depth == 0
}

/// P26 ⑤：解析 raw 批头行 `{"segmentId":"..."}`（P26 D1：元数据与字节体同行程——
/// Tauri 2 raw body 下 JS 侧不传命名参数，头行是唯一通道）。每批一次小反序列化，
/// 事件行不建值树（G1 主刀）。
fn raw_batch_segment_id(body: &[u8]) -> Result<String, String> {
    #[derive(serde::Deserialize)]
    struct RawBatchMeta {
        #[serde(rename = "segmentId")]
        segment_id: String,
    }
    let text =
        std::str::from_utf8(body).map_err(|_| "raw batch: not valid UTF-8".to_string())?;
    let meta_line = text
        .lines()
        .next()
        .filter(|l| !l.trim().is_empty())
        .ok_or_else(|| "raw batch: empty body".to_string())?;
    let meta: RawBatchMeta =
        serde_json::from_str(meta_line).map_err(|e| format!("raw batch: bad meta line: {e}"))?;
    if meta.segment_id.is_empty() {
        return Err("raw batch: meta missing segmentId".into());
    }
    Ok(meta.segment_id)
}

/// P26 ⑤：事件行校验 + 缓冲直写（跳过头行）。**校验先行于任何写入**（P26 D2）：
/// 任一行括号不配平 → Err 且一行不落 → JS 回退旧 [`append_events`] 重发同一批
/// （结构化路径重序列化是安全兜底，写路径零剔行零丢数据——P14「append 链路零过滤」
/// 红线继承）。返回写入字节数。
fn write_raw_events(writer: &mut BufWriter<File>, body: &[u8]) -> Result<usize, String> {
    let text =
        std::str::from_utf8(body).map_err(|_| "raw batch: not valid UTF-8".to_string())?;
    let mut checked: Vec<&str> = Vec::with_capacity(64);
    for line in text.lines().skip(1) {
        let line = line.trim_end();
        if line.is_empty() {
            continue; // 尾部换行产生的空行
        }
        if !json_balanced(line) {
            return Err(format!(
                "raw batch: unbalanced JSON line: {:?}",
                &line[..line.len().min(48)]
            ));
        }
        checked.push(line);
    }
    let mut n = 0usize;
    for line in &checked {
        writer.write_all(line.as_bytes()).map_err(|e| e.to_string())?;
        writer.write_all(b"\n").map_err(|e| e.to_string())?;
        n += line.len() + 1;
    }
    Ok(n)
}

/// P26 ⑤：打开/复用段文件追加句柄（BufWriter 常驻 256KB 写缓冲）。路径拼装与
/// storage `append_events_file_with` 的 plain 分支同款（P26 D3：插件用既有
/// `segment_path` 语义自持句柄，storage 零 API 变更零发版）。
fn open_segment_writer(dir: &Path, segment_id: &str) -> Result<BufWriter<File>, String> {
    let seg_dir = dir.join("segments");
    std::fs::create_dir_all(&seg_dir).map_err(|e| e.to_string())?;
    let f = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(seg_dir.join(format!("{segment_id}.jsonl")))
        .map_err(|e| e.to_string())?;
    Ok(BufWriter::with_capacity(256 * 1024, f))
}

/// Local 模式：原始字节直写（P26 ⑤，G1 主刀）。JS 把整批拼成「头行 JSON 元数据 +
/// 事件行」UTF-8 字节块经 `invoke(cmd, Uint8Array)` 送达（`InvokeBody::Raw`），宿主
/// 全程不构建 serde 值树——单批分配从「IPC 字符串 + `Vec<Value>` 反序列化树（5-8×
/// 膨胀）+ writeln 重序列化」降为「单块 raw 缓冲 + 行写缓冲」，治高频分配 churn 的
/// 堆碎片棘轮。
///
/// 锁纪律（P23：持锁不跨 IO/panic）：锁内只做门禁判定与句柄 map 增删；句柄 open/
/// 写入全在锁外。常驻句柄（D3/D4）：写完回插仅当会话仍活跃——`stop_session` 之后
/// 到达的迟批随 drop 冲刷落盘（不丢数据）；段停/换段回收点见 session.rs `writers`。
///
/// 行校验（D2）：见 [`write_raw_events`]——任一行失败整批 Err，JS 回退旧
/// [`append_events`]（行为保底，仅性能回退；回退日志在 JS 侧，D5）。旧命令原样保留。
/// Remote 返回 Err（前端 HttpSink 无 raw 路径，协议零变化）；产物 = 与旧路径同构
/// JSONL 行流（G3：bundle 契约/console 回放/retention/P19 读/P25 导出零变化）。
#[tauri::command(async)]
pub fn append_events_raw(
    state: State<'_, SessionState>,
    request: tauri::ipc::Request<'_>,
) -> Result<(), String> {
    let body: &[u8] = match request.body() {
        tauri::ipc::InvokeBody::Raw(bytes) => &bytes[..],
        _ => return Err("observer: append_events_raw requires a raw body".into()),
    };
    let segment_id = raw_batch_segment_id(body)?;

    // 锁 1：门禁 + 借出既有句柄（None = 该段首批，锁外 open）+ 捕获会话身份
    //（P26 回归修复 ②：锁 2 回插须比对会话身份，防跨会话写串段——见下）
    let (dir, taken, session_id) = {
        let mut s = state.lock().map_err(|e| e.to_string())?;
        if s.config.mode != Mode::Local {
            return Err("observer: append_events_raw is Local-mode only".into());
        }
        if !s.active {
            return Err("observer: session not active".into());
        }
        let dir = s
            .dir
            .clone()
            .ok_or_else(|| "observer: session dir missing".to_string())?;
        (dir, s.take_writer(&segment_id), s.id.clone())
    };
    let mut writer = match taken {
        Some(w) => w,
        None => open_segment_writer(&dir, &segment_id)?,
    };
    write_raw_events(&mut writer, body)?;
    // 锁 2：活跃**且同一会话**且 segmentId 仍为某窗口当前段才回插常驻；否则 writer
    // 在此 drop = 冲刷（迟到/尾批落盘不丢）。仅查 active 不够：
    // - stop→start 连发（P22 controller.startSession）横跨批在途窗口时，新会话
    //   active=true 且 segment_seq 已清零——旧会话 writer 按同名 segmentId（如
    //   "main#0"）插进新会话 map，后续批追加进旧会话段文件 = 跨会话数据污染
    //   （P26 回归 ②）；
    // - hide 尾批（segment:stop 后 rec.stop() 的收尾批）到达时 current 已无该段——
    //   回插会滞留孤儿句柄，每「hide(尾批非空)→reshow」周期净增 1 条 fd+缓冲
    //   （P26 回归复核增补）。
    let mut s = state.lock().map_err(|e| e.to_string())?;
    if s.active && s.id == session_id && s.current.values().any(|v| v == &segment_id) {
        s.writers.insert(segment_id, writer);
    }
    Ok(())
}

/// 只读命令的模式闸门：list/export 仅 Local 模式可用（Remote 数据不在本机，P16 D6）。
fn ensure_local(config: &ObserverConfig) -> Result<(), String> {
    if config.mode == Mode::Local {
        Ok(())
    } else {
        Err("observer: list/export commands are Local-mode only".into())
    }
}

/// Local 模式：列出本应用 `<dir_base>/<dir_name>`（默认 `appDataDir/recordings/`，
/// P20 可配）下的会话元信息（不含事件流）。与 console 自有 `list_sessions` 同源
/// （observer-storage），供外部应用本地落盘后自行选择会话导出（P16）。
#[tauri::command]
pub fn list_sessions<R: Runtime>(
    app: AppHandle<R>,
    state: State<'_, SessionState>,
) -> Result<Vec<Value>, String> {
    let cfg = state.lock().map_err(|e| e.to_string())?.config.clone();
    ensure_local(&cfg)?;
    Ok(storage_list_sessions(&recordings_root_with(&app, &cfg)))
}

/// Local 模式：导出会话为 `prism-session` bundle（JSON，契约 version 1 不变，P16 D5）。
/// 前端拿到后自行落盘/传输；session_id 纯数字校验防路径穿越（复用 P7 防护）。
///
/// `(async)`（2026-09-10，bond 0910 提案改动 A）：与 [`append_events`]（P17 D3）同类——
/// 读全部段文件 + 组装 bundle 是秒级操作，非 async 命令默认跑主线程（macOS =
/// NSApplication 事件循环）会冻结全进程窗口。只读命令无保序约束，加 `(async)` 脱离
/// 主线程即可；命令名/返回类型不变，权限与注册零改动。
#[tauri::command(async)]
pub fn export_session<R: Runtime>(
    app: AppHandle<R>,
    state: State<'_, SessionState>,
    session_id: String,
) -> Result<Value, String> {
    let cfg = state.lock().map_err(|e| e.to_string())?.config.clone();
    ensure_local(&cfg)?;
    if !validate_session_id(&session_id) {
        return Err(format!("invalid session id: {session_id}"));
    }
    build_export_bundle(&recordings_root_with(&app, &cfg).join(&session_id))
}

/// bundle 流式写盘（P25）：[`write_export_bundle_streaming`] 直接写 `.tmp`，成功后
/// rename（P7 惯例原子写）；**任一步失败清理 `.tmp`**（旧全量实现失败会残留，顺手治理）。
/// 返回值 = 实际落盘文件字节数（经 metadata 取，压缩与否均成立——D7）。
///
/// `compress=true` 时外套 [`zstd::Encoder`]（level 3，与下游宿主 client_log 同款）——
/// 落盘即 `.json.zst`，解压后 = v1 bundle 原文（D2 交付文件层，契约零变化）；后缀由
/// 调用方 `path` 决定，插件不改名（P18 边界：path 是调用方责任）。
///
/// 内存 O(缓冲+最长单事件行)：不再 build 全量 Value 树 + 全量 JSON String 副本
/// （旧实现 3GB 会话峰值 ≈10GB，换页抖动/OOM——P25 的事故源）。
/// 独立纯函数便于单测（命令外壳只做门禁 + 丢线程池）。
fn write_bundle_to_file(
    dir: &std::path::Path,
    path: &str,
    compress: bool,
) -> Result<u64, String> {
    let tmp = format!("{path}.tmp");
    let res = (|| -> Result<u64, String> {
        let f = std::fs::File::create(&tmp).map_err(|e| e.to_string())?;
        let wtr = std::io::BufWriter::new(f);
        if compress {
            let mut enc =
                zstd::Encoder::new(wtr, 3).map_err(|e| e.to_string())?;
            write_export_bundle_streaming(dir, &mut enc)?;
            let mut inner = enc.finish().map_err(|e| e.to_string())?;
            inner.flush().map_err(|e| e.to_string())?;
        } else {
            let mut wtr = wtr;
            write_export_bundle_streaming(dir, &mut wtr)?;
            wtr.flush().map_err(|e| e.to_string())?;
        }
        Ok(std::fs::metadata(&tmp).map_err(|e| e.to_string())?.len())
    })();
    match res {
        Ok(n) => std::fs::rename(&tmp, path).map(|_| n).map_err(|e| {
            let _ = std::fs::remove_file(&tmp);
            e.to_string()
        }),
        Err(e) => {
            let _ = std::fs::remove_file(&tmp);
            Err(e)
        }
    }
}

/// Local 模式：导出会话 bundle 并由插件直接写盘（P18，D5 扩展——落盘目标仍由宿主传
/// `path` 决定，插件代执行大 JSON 序列化与文件写入，避开宿主 JS 主线程与大载荷 IPC，
/// bond 0910 提案改动 B）。返回**实际落盘文件字节数**（P25 起压缩时为压缩后字节）。
/// `path` 天然任意（通常经 save 对话框取得，不做白名单——`observer:default` 已含
/// `allow-export-session`，数据面无能力升级）；`session_id` 仍走 P7 穿越防护。
///
/// P25 两处升级：
/// - **执行模型**：导出链从 build 全量 Value + 全量 JSON String 切为
///   [`write_export_bundle_streaming`] 流式写——内存 O(缓冲+最长单事件行)，GB 级会话
///   不再峰值 10GB 级（换页抖动/OOM 根治）；
/// - **compress opt-in**（D1）：`compress: Option<bool>` 缺省 None = false = 明文
///   `.json`（console「导出→导入」闭环零变化，老调用方零改动）；`Some(true)` 落盘
///   `.json.zst`（zstd level 3，解压后即 v1 bundle 原文，后缀由调用方 path 决定）。
///
/// 执行模型（P18 D3）：`async fn` + [`tauri::async_runtime::spawn_blocking`]——导出为
/// 秒级操作，丢阻塞线程池不占 async worker；`State` 不可 move 进闭包，门禁与路径拼装
/// 在闭包外完成且锁不跨 await。带借用参数（`State`）的 async 命令默认跑主线程，
/// `(async)` 属性强制上异步运行时（与 P17 D3 属性语义同源）。
#[tauri::command(async)]
pub async fn export_session_to_file<R: Runtime>(
    app: AppHandle<R>,
    state: State<'_, SessionState>,
    session_id: String,
    path: String,
    compress: Option<bool>,
) -> Result<u64, String> {
    let cfg = state.lock().map_err(|e| e.to_string())?.config.clone();
    ensure_local(&cfg)?;
    if !validate_session_id(&session_id) {
        return Err(format!("invalid session id: {session_id}"));
    }
    let dir = recordings_root_with(&app, &cfg).join(&session_id);
    let compress = compress.unwrap_or(false);
    tauri::async_runtime::spawn_blocking(move || write_bundle_to_file(&dir, &path, compress))
        .await
        .map_err(|e| e.to_string())?
}

/// 窗口复用时由宿主 `open_window` 调用：若录制中，定向 emit `segment{start}` 驱动
/// 该窗口开新段。委托 [`crate::emit_segment_start_if_active`]，命令形式供 JS 调用。
#[tauri::command]
pub fn notify_segment_start<R: Runtime>(app: AppHandle<R>, label: String) -> Result<bool, String> {
    Ok(crate::emit_segment_start_if_active(&app, &label))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::DirBase;

    #[test]
    fn session_meta_omits_app_id_and_ended_when_none() {
        let v = session_meta_payload("tauri", None, "123", 1000, None);
        assert_eq!(v["id"], "123");
        assert_eq!(v["source"], "tauri");
        assert!(v.get("appId").is_none(), "appId None 时省键（D9）");
        assert!(v.get("endedAt").is_none());
    }

    #[test]
    fn session_meta_includes_app_id_and_ended() {
        let v = session_meta_payload("self", Some("demo"), "123", 1000, Some(2000));
        assert_eq!(v["appId"], "demo");
        assert_eq!(v["endedAt"], 2000);
    }

    // ---- P22：宿主 meta 注入（merged_meta） ----

    #[test]
    fn merged_meta_merges_user() {
        let base = session_meta_payload("tauri", Some("demo"), "123", 1000, None);
        let merged = merged_meta(base, Some(&json!({ "user": { "id": "u1", "name": "阿真" } })))
            .unwrap();
        assert_eq!(merged["user"]["id"], "u1");
        assert_eq!(merged["user"]["name"], "阿真");
        // 基础键齐全
        assert_eq!(merged["id"], "123");
        assert_eq!(merged["source"], "tauri");
        assert_eq!(merged["appId"], "demo");
        assert_eq!(merged["startedAt"], 1000);
    }

    #[test]
    fn merged_meta_base_keys_win() {
        // D3 保留键保护：宿主 meta 不得覆盖平台身份键（先 merge extra 后插基础键）
        let base = session_meta_payload("tauri", Some("demo"), "123", 1000, None);
        let merged = merged_meta(
            base,
            Some(&json!({
                "id": "fake",
                "startedAt": 0,
                "source": "web",
                "appId": "evil",
                "user": { "id": "u1" }
            })),
        )
        .unwrap();
        assert_eq!(merged["id"], "123");
        assert_eq!(merged["startedAt"], 1000);
        assert_eq!(merged["source"], "tauri");
        assert_eq!(merged["appId"], "demo");
        // 非保留键照常并入
        assert_eq!(merged["user"]["id"], "u1");
    }

    #[test]
    fn merged_meta_rejects_non_object() {
        let base = session_meta_payload("tauri", None, "123", 1000, None);
        assert!(merged_meta(base.clone(), Some(&json!("str"))).is_err());
        assert!(merged_meta(base.clone(), Some(&json!([1, 2]))).is_err());
        assert!(merged_meta(base.clone(), Some(&json!(42))).is_err());
        // null 视同 None：原样返回 base（appId None 省键不变）
        assert_eq!(merged_meta(base.clone(), None).unwrap(), base);
        assert_eq!(merged_meta(base.clone(), Some(&Value::Null)).unwrap(), base);
    }

    #[test]
    fn ensure_local_gates_by_mode() {
        assert!(ensure_local(&ObserverConfig::default()).is_ok()); // 默认 Local
        let remote = ObserverConfig {
            mode: Mode::Remote,
            ..Default::default()
        };
        assert!(ensure_local(&remote).is_err());
    }

    #[test]
    fn export_session_id_guard_rejects_traversal() {
        // export_session 命令以此闸门防路径穿越（P7 防护复用）
        assert!(!validate_session_id("../etc"));
        assert!(!validate_session_id("1/../../x"));
        assert!(!validate_session_id(""));
        assert!(validate_session_id("1730000000000"));
    }

    /// 最小会话目录 fixture：session.json + 一段两事件（导出内容比对够用）。
    fn fixture_session(dir: &std::path::Path) {
        std::fs::create_dir_all(dir.join("segments")).unwrap();
        std::fs::write(
            dir.join("session.json"),
            r#"{"id":"1730000000000","source":"tauri","startedAt":1000}"#,
        )
        .unwrap();
        std::fs::write(
            dir.join("segments").join("main#0.jsonl"),
            "{\"type\":2,\"t\":1}\n{\"type\":3,\"t\":2}\n",
        )
        .unwrap();
    }

    #[test]
    fn to_file_matches_export_ignoring_exported_at() {
        // P18 验收：to-file 产物与 export_session 返回内容「除 exportedAt 外逐字节一致」
        // （exportedAt: now_ms() 每次调用必变，直接比字节必失败）
        let root = tempfile::tempdir().unwrap();
        let dir = root.path().join("1730000000000");
        fixture_session(&dir);
        let target = root.path().join("out.bundle.json");

        let mut expect = build_export_bundle(&dir).unwrap();
        let n = write_bundle_to_file(&dir, target.to_str().unwrap(), false).unwrap();
        let written: Value =
            serde_json::from_str(&std::fs::read_to_string(&target).unwrap()).unwrap();
        expect["exportedAt"] = written["exportedAt"].clone(); // 对齐时间戳后比 canonical 文本
        assert_eq!(
            serde_json::to_string(&expect).unwrap(),
            serde_json::to_string(&written).unwrap()
        );
        assert_eq!(n, std::fs::metadata(&target).unwrap().len());
        // 原子写：.tmp 已被 rename 消费，不留残件
        assert!(!root.path().join("out.bundle.json.tmp").exists());
    }

    #[test]
    fn to_file_overwrites_existing_target() {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path().join("1730000000000");
        fixture_session(&dir);
        let target = root.path().join("out.bundle.json");
        std::fs::write(&target, "stale").unwrap();

        write_bundle_to_file(&dir, target.to_str().unwrap(), false).unwrap();
        let written: Value =
            serde_json::from_str(&std::fs::read_to_string(&target).unwrap()).unwrap();
        assert_eq!(written["format"], "prism-session");
    }

    #[test]
    fn to_file_errors_when_session_dir_missing() {
        let root = tempfile::tempdir().unwrap();
        let target = root.path().join("out.bundle.json");
        let err = write_bundle_to_file(&root.path().join("nope"), target.to_str().unwrap(), false);
        assert!(err.is_err());
        // 失败不落任何文件（含 .tmp）
        assert!(!target.exists());
        assert!(!root.path().join("out.bundle.json.tmp").exists());
    }

    /// P25 compress=true：落盘为 zstd 帧（magic 28 B5 2F FD），解码后与 export_session
    /// bundle Value 级相等（exportedAt 对齐）；返回值 = 压缩后文件字节数（D7）；
    /// `.tmp` 中间态被 rename 消费。
    #[test]
    fn to_file_compress_produces_zstd_bundle() {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path().join("1730000000000");
        fixture_session(&dir);
        let target = root.path().join("out.bundle.json.zst");

        let n = write_bundle_to_file(&dir, target.to_str().unwrap(), true).unwrap();
        let raw = std::fs::read(&target).unwrap();
        assert_eq!(
            &raw[..4],
            &[0x28, 0xB5, 0x2F, 0xFD],
            "落盘应为 zstd 帧格式（magic bytes）"
        );
        // 返回值 = 压缩后文件字节数
        assert_eq!(n, std::fs::metadata(&target).unwrap().len());
        assert!(!root.path().join("out.bundle.json.zst.tmp").exists());
        // 解码后 = 合法 v1 bundle（D2：交付文件层，解压即原文）
        let plain = zstd::decode_all(raw.as_slice()).unwrap();
        let written: Value = serde_json::from_slice(&plain).unwrap();
        let mut expect = build_export_bundle(&dir).unwrap();
        expect["exportedAt"] = written["exportedAt"].clone();
        assert_eq!(
            serde_json::to_string(&expect).unwrap(),
            serde_json::to_string(&written).unwrap()
        );
    }

    /// compress=true 失败同样清理 `.tmp` 残件。
    #[test]
    fn to_file_compress_errors_clean_tmp() {
        let root = tempfile::tempdir().unwrap();
        let target = root.path().join("out.bundle.json.zst");
        let err =
            write_bundle_to_file(&root.path().join("nope"), target.to_str().unwrap(), true);
        assert!(err.is_err());
        assert!(!target.exists());
        assert!(!root.path().join("out.bundle.json.zst.tmp").exists());
    }

    // ---- P20：落盘根配置（dir_base/dir_name） ----

    #[test]
    fn observer_config_default_uses_app_data() {
        let cfg = ObserverConfig::default();
        assert_eq!(cfg.dir_base, DirBase::AppData);
        assert_eq!(cfg.dir_name, "recordings");
    }

    #[test]
    fn observer_config_serde_backward_compat() {
        // 存量宿主 JSON（无新字段）反序列化得默认值 = 现状行为（P20 D5）
        let cfg: ObserverConfig = serde_json::from_str("{}").unwrap();
        assert_eq!(cfg.dir_base, DirBase::AppData);
        assert_eq!(cfg.dir_name, "recordings");
    }

    #[test]
    fn dir_base_serde_camel_case() {
        let cfg = ObserverConfig {
            dir_base: DirBase::ResourceDir,
            ..Default::default()
        };
        let json = serde_json::to_string(&cfg).unwrap();
        assert!(json.contains("\"dirBase\":\"resourceDir\""), "{json}");
        let back: ObserverConfig = serde_json::from_str(&json).unwrap();
        assert_eq!(back.dir_base, DirBase::ResourceDir);
        // 未知枚举值必须报错，不得静默吞成默认
        assert!(serde_json::from_str::<ObserverConfig>("{\"dirBase\":\"nope\"}").is_err());
    }

    // ---- P26 ⑤：raw 批直写 + 常驻句柄 ----

    /// 组装 raw 批 body：头行 meta + 事件行。
    fn raw_body(segment_id: &str, lines: &[&str]) -> Vec<u8> {
        let mut s = format!("{{\"segmentId\":\"{segment_id}\"}}\n");
        for l in lines {
            s.push_str(l);
            s.push('\n');
        }
        s.into_bytes()
    }

    #[test]
    fn json_balanced_matches_storage_semantics() {
        // 与 storage bundle.rs json_balanced 单测同款用例（同构副本须语义一致）
        assert!(json_balanced(r#"{"a":"{ not a brace","b":1}"#));
        assert!(json_balanced(r#"{"a":"}","b":[1,2]}"#));
        assert!(json_balanced(r#"{"a":"esc \" quote {","b":1}"#));
        assert!(!json_balanced(r#"{"a":{"b":1}"#), "缺右括号");
        assert!(!json_balanced(r#"{"a":"unterminated}"#), "字符串未闭合");
        assert!(!json_balanced(r#"{"a":1}}"#), "多余右括号");
    }

    #[test]
    fn raw_batch_segment_id_parses_and_rejects() {
        assert_eq!(
            raw_batch_segment_id(&raw_body("main#0", &["{}"])).unwrap(),
            "main#0"
        );
        // 空体 / 缺头行 / 坏 JSON / 空 segmentId / 非 UTF-8
        assert!(raw_batch_segment_id(b"").is_err());
        assert!(raw_batch_segment_id(b"   \n{}\n").is_err());
        assert!(raw_batch_segment_id(b"not-json\n{}\n").is_err());
        assert!(raw_batch_segment_id(b"{\"segmentId\":\"\"}\n{}\n").is_err());
        assert!(raw_batch_segment_id(&[0xff, 0xfe, b'\n']).is_err());
    }

    #[test]
    fn write_raw_events_lines_verbatim_and_persistent_writer() {
        // 常驻句柄语义（D3/D4）：同一 writer 跨调用追加、逐字节 verbatim（零重序列化）
        let root = tempfile::tempdir().unwrap();
        let dir = root.path();
        let mut writer = open_segment_writer(dir, "main#0").unwrap();

        let n1 = write_raw_events(
            &mut writer,
            &raw_body("main#0", &[r#"{"type":2,"t":1}"#, r#"{"type":3,"t":2}"#]),
        )
        .unwrap();
        let n2 = write_raw_events(&mut writer, &raw_body("main#0", &[r#"{"type":3,"t":3}"#]))
            .unwrap();
        drop(writer); // BufWriter drop 冲刷（段停/会话停的回收路径）

        let text = std::fs::read_to_string(dir.join("segments").join("main#0.jsonl")).unwrap();
        assert_eq!(
            text,
            "{\"type\":2,\"t\":1}\n{\"type\":3,\"t\":2}\n{\"type\":3,\"t\":3}\n",
            "raw 行应逐字节直写（零重序列化）且跨调用累积"
        );
        assert_eq!(n1 + n2, text.len());
    }

    #[test]
    fn write_raw_events_rejects_whole_batch_on_bad_line() {
        // D2：任一行不配平 → 整批 Err 且一行不落（写路径零剔行，JS 回退重发）
        let root = tempfile::tempdir().unwrap();
        let dir = root.path();
        let mut writer = open_segment_writer(dir, "main#1").unwrap();

        let err = write_raw_events(
            &mut writer,
            &raw_body("main#1", &[r#"{"type":2,"t":1}"#, r#"{"a":{"b":1}"#]),
        );
        assert!(err.is_err());
        drop(writer);
        let text = std::fs::read_to_string(dir.join("segments").join("main#1.jsonl")).unwrap();
        assert_eq!(text, "", "校验失败整批拒绝：一行都不落");
    }

    #[test]
    fn write_raw_events_tolerates_blank_trailing_lines() {
        let root = tempfile::tempdir().unwrap();
        let mut writer = open_segment_writer(root.path(), "main#2").unwrap();
        // 尾部多余换行（空行）跳过不报错
        write_raw_events(&mut writer, b"{\"segmentId\":\"main#2\"}\n{}\n\n").unwrap();
        drop(writer);
        let text =
            std::fs::read_to_string(root.path().join("segments").join("main#2.jsonl")).unwrap();
        assert_eq!(text, "{}\n");
    }

    #[test]
    fn raw_and_structured_lines_semantically_equal() {
        // P26 回归 ③（G3 锚点口径收敛）：raw 与结构化路径产物「语义同构」——逐行
        // parse 后 Value 相等。字节级不保证一致：结构化路径经 serde_json Value 重
        // 序列化（未启 preserve_order → 键序排序），raw 路径保留 JS 插入序 verbatim；
        // 消费方全部按行 parse/括号配平，语义等价即足（本测试即 G3 锚点）。
        let root = tempfile::tempdir().unwrap();
        let dir = root.path();
        // 插入序 ≠ 排序序的事件行（模拟 JS JSON.stringify 产物键序）
        let raw_line = r#"{"zz":1,"aa":2,"type":3}"#;
        let mut writer = open_segment_writer(dir, "r#0").unwrap();
        write_raw_events(&mut writer, &raw_body("r#0", &[raw_line])).unwrap();
        drop(writer);
        // 同一事件走结构化路径（serde Value 重序列化）
        let v: Value = serde_json::from_str(raw_line).unwrap();
        append_events_file(dir, "r#1", &[v]).unwrap();

        let raw_text =
            std::fs::read_to_string(dir.join("segments").join("r#0.jsonl")).unwrap();
        let structured_text =
            std::fs::read_to_string(dir.join("segments").join("r#1.jsonl")).unwrap();
        assert_eq!(raw_text.trim_end(), raw_line, "raw 保留 JS 插入序 verbatim");
        let a: Value = serde_json::from_str(raw_text.trim_end()).unwrap();
        let b: Value = serde_json::from_str(structured_text.trim_end()).unwrap();
        assert_eq!(a, b, "两路径产物逐行 parse 后 Value 相等（语义同构）");
        assert_ne!(
            raw_text.trim_end(),
            structured_text.trim_end(),
            "字节级本就不同（键序），此处钉死已知差异防误当回归"
        );
    }
}
