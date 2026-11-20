//! 录制会话状态。active 期间所有窗口的 rrweb 事件按 segment 落盘（Local）
//! 或仅协调（Remote，前端走 HttpSink 上报）。

use std::collections::HashMap;
use std::fs::File;
use std::io::BufWriter;
use std::path::PathBuf;

use crate::config::ObserverConfig;

pub struct Session {
    pub config: ObserverConfig,
    pub id: Option<String>,
    pub started_at: i64,
    /// Local 模式：会话目录 `<dir_base>/<dir_name>/<id>/`（`start_session` 按配置解析一次）。
    pub dir: Option<PathBuf>,
    pub active: bool,
    /// label -> 下一段序号（Local 模式生成 segmentId `<label>#<n>`）。
    pub segment_seq: HashMap<String, u64>,
    /// label -> 当前活跃 segmentId（Local 模式 hide 时据此记 hidden）。
    pub current: HashMap<String, String>,
    /// Remote 模式：前端从 console server 拿到并绑定的 sessionId（跨窗口共享）。
    pub remote_session_id: Option<String>,
    /// P26 ⑤：活跃段常驻写句柄（segmentId -> BufWriter）。消除每批 open/append/close
    /// 的系统调用开销（G1 内存棘轮治理的一部分）。取/还纪律（P26 D3/D4）：插件自持
    /// 既有 `segment_path` 路径语义、storage 零 API 变更；锁内只做 map 增删，open/
    /// 写入/冲刷全在锁外（P23 锁纪律）；回收点 = 段停（hide / `begin_segment` 换段）、
    /// 会话停（`stop_session` 全 drain）、会话开（`start_session` 防御清空）。
    pub writers: HashMap<String, BufWriter<File>>,
}

impl Session {
    pub fn new(config: ObserverConfig) -> Self {
        Self {
            config,
            id: None,
            started_at: 0,
            dir: None,
            active: false,
            segment_seq: HashMap::new(),
            current: HashMap::new(),
            remote_session_id: None,
            writers: HashMap::new(),
        }
    }

    /// P26：借出指定段句柄（锁内 remove，锁外写入/冲刷）。None = 尚无句柄，调用方
    /// 锁外按 `segment_path` 同款路径 open。
    pub fn take_writer(&mut self, segment_id: &str) -> Option<BufWriter<File>> {
        self.writers.remove(segment_id)
    }

    /// P26：全量回收句柄（`stop_session` / `start_session`）；返回值在**锁外**逐个
    /// drop（BufWriter drop 时尽力冲刷残留缓冲，迟到批不丢数据）。
    pub fn drain_writers(&mut self) -> Vec<BufWriter<File>> {
        self.writers.drain().map(|(_, w)| w).collect()
    }
}
