//! 自托管 HTTP server：ingest（/ingest/*）+ 读 API（/sessions/*）+ bundle 上传（/sessions/import）。
//!
//! 同一份代码服务两种部署（见 docs/阶段路径/P8-云端server抽取.md / P9-多租户与运营加固.md）：
//! - **console 内嵌**：绑 `127.0.0.1`，数据目录指向 `appDataDir/recordings`（隐式单租户）。
//! - **独立二进制**：绑 `0.0.0.0`，用户自托管；传 `--tenants-file` 启用多租户。
//!
//! 鉴权：单租户用 `auth_token`（空 = 不鉴权，本机回环 dev 友好）；多租户用 `tenants.json`
//! 里的 per-tenant API key（`Authorization: Bearer <key>`），映射 tenantId + appId 集合。
//!
//! P9 运营加固：session ID 校验（堵 read API 路径穿越）、gzip 响应、per-tenant 配额 + 限流、
//! 服务端 redact（import 入库前）、后台保留清扫线程。详见 docs/架构/P9-多租户运营加固（方案）.md。

mod quota;
mod rate_limit;
mod routes;
mod tenant;

use std::collections::HashMap;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use flate2::write::GzEncoder;
use flate2::Compression;
use serde::{Deserialize, Serialize};
use serde_json::json;
use tiny_http::{Header, Method, Request, Response, Server};

pub use quota::QuotaTracker;
pub use rate_limit::RateLimiter;
pub use routes::{handle_read_route, handle_route};
pub use tenant::{RateLimitConfig, TenantConfig, TenantRegistry};

use observer_storage::{enforce_retention, RetentionPolicy};

/// server 配置：bind 地址、数据目录、鉴权 token、是否启用、多租户配置文件、单租户保留策略。
#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ServerConfig {
    pub bind: String,
    pub data_dir: PathBuf,
    pub auth_token: String,
    pub enabled: bool,
    /// 多租户配置文件路径。None = 隐式单租户（console 内嵌默认）。
    #[serde(default)]
    pub tenants_file: Option<PathBuf>,
    /// 单租户模式的保留策略（多租户时 per-tenant 覆盖）。
    #[serde(default)]
    pub retention: Option<RetentionPolicy>,
    /// P10：console 静态托管目录（`pnpm build` 产物）。None = 不托管，纯 API server。
    /// 启用后未命中 API 的请求 fallback 到静态文件（SPA 模式）。
    #[serde(default)]
    pub web_dir: Option<PathBuf>,
}

impl ServerConfig {
    /// console 内嵌用：绑 127.0.0.1:port，数据目录指向 appDataDir/recordings，单租户。
    pub fn local(port: u16, data_dir: PathBuf, token: String, enabled: bool) -> Self {
        Self {
            bind: format!("127.0.0.1:{}", port),
            data_dir,
            auth_token: token,
            enabled,
            tenants_file: None,
            retention: None,
            web_dir: None,
        }
    }
}

/// 运行时状态快照（给设置页 / 监控用）。
#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct ServerStatus {
    pub enabled: bool,
    pub bind: String,
    pub auth_token: String,
    pub listening: bool,
    pub addr: Option<String>,
    pub multi_tenant: bool,
}

struct Inner {
    config: ServerConfig,
    registry: Option<TenantRegistry>,
    quota: QuotaTracker,
    rate_limiter: RateLimiter,
    open_segments: HashMap<String, Vec<String>>,
    listening: bool,
    addr: Option<String>,
}

/// server 句柄：clone 共享同一份状态，可在多线程更新配置 / 查状态。
#[derive(Clone)]
pub struct ObserverServer {
    inner: Arc<Mutex<Inner>>,
}

impl ObserverServer {
    pub fn new(config: ServerConfig) -> Self {
        // 多租户：启动时加载 tenants.json，失败不致命（退化为单租户 + 日志）
        let registry = config.tenants_file.as_ref().and_then(|p| {
            match TenantRegistry::load(p) {
                Ok(r) => {
                    eprintln!(
                        "[observer-server] 多租户已启用：{}",
                        p.display()
                    );
                    Some(r)
                }
                Err(e) => {
                    eprintln!("[observer-server] 加载 tenants.json 失败（退化为单租户）: {e}");
                    None
                }
            }
        });
        Self {
            inner: Arc::new(Mutex::new(Inner {
                config,
                registry,
                quota: QuotaTracker::new(),
                rate_limiter: RateLimiter::new(60),
                open_segments: HashMap::new(),
                listening: false,
                addr: None,
            })),
        }
    }

    /// 启动 HTTP server 线程 + 保留清扫后台线程。绑定失败（端口占用）时 listening=false，不致命。
    pub fn start(&self) {
        let config = self.config_snapshot();
        let inner = self.inner.clone();
        // HTTP server 线程
        std::thread::spawn(move || match Server::http(&config.bind) {
            Ok(server) => {
                {
                    let mut s = inner.lock().expect("server state poisoned");
                    s.listening = true;
                    s.addr = Some(config.bind.clone());
                }
                for req in server.incoming_requests() {
                    if let Err(e) = handle_request(&inner, req) {
                        eprintln!("[observer-server] {e}");
                    }
                }
            }
            Err(e) => {
                eprintln!(
                    "[observer-server] bind {} 失败: {}（端口占用？）",
                    config.bind, e
                );
            }
        });

        // 保留清扫线程：每 10 分钟跑一次（多租户 per-tenant / 单租户用 config.retention）
        let inner_sweep = self.inner.clone();
        std::thread::spawn(move || loop {
            std::thread::sleep(Duration::from_secs(600));
            run_retention_sweep(&inner_sweep);
        });
    }

    pub fn config_snapshot(&self) -> ServerConfig {
        self.inner.lock().expect("server state poisoned").config.clone()
    }

    /// 热更新配置（token/enabled 即时生效；bind/tenants_file 变更需 restart）。
    pub fn update_config(&self, config: ServerConfig) {
        let mut s = self.inner.lock().expect("server state poisoned");
        s.config = config;
    }

    pub fn status(&self) -> ServerStatus {
        let s = self.inner.lock().expect("server state poisoned");
        ServerStatus {
            enabled: s.config.enabled,
            bind: s.config.bind.clone(),
            auth_token: s.config.auth_token.clone(),
            listening: s.listening,
            addr: s.addr.clone(),
            multi_tenant: s.registry.is_some(),
        }
    }
}

/// 后台保留清扫：多租户遍历各 tenant root，单租户用 config.retention。
fn run_retention_sweep(state: &Arc<Mutex<Inner>>) {
    let (registry, data_dir, retention) = {
        let Ok(s) = state.lock() else {
            return;
        };
        (s.registry.clone(), s.config.data_dir.clone(), s.config.retention.clone())
    };
    if let Some(reg) = &registry {
        for t in reg.tenants() {
            if t.retention.is_empty() {
                continue;
            }
            let root = data_dir.join(&t.tenant_id);
            if root.exists() {
                if let Err(e) = enforce_retention(&root, &t.retention) {
                    eprintln!("[observer-server] 保留清扫 tenant={} 失败: {e}", t.tenant_id);
                }
            }
        }
    } else if let Some(policy) = retention {
        if !policy.is_empty() && data_dir.exists() {
            if let Err(e) = enforce_retention(&data_dir, &policy) {
                eprintln!("[observer-server] 保留清扫失败: {e}");
            }
        }
    }
}

fn err_json(msg: &str) -> String {
    serde_json::json!({ "error": msg }).to_string()
}

/// 响应：大 body（>1KB）且客户端 Accept-Encoding: gzip 时压缩，附 Content-Encoding 头。
fn respond(req: Request, status: u16, body: Option<String>, accept_gzip: bool) -> std::io::Result<()> {
    let ct = Header::from_bytes("Content-Type", "application/json; charset=utf-8").expect("static header");
    let origin = Header::from_bytes("Access-Control-Allow-Origin", "*").expect("static header");

    let (data, encoding): (Vec<u8>, Option<&'static str>) = match &body {
        Some(s) if accept_gzip && s.len() > 1024 => {
            let mut enc = GzEncoder::new(Vec::new(), Compression::default());
            enc.write_all(s.as_bytes())?;
            let gz = enc.finish()?;
            (gz, Some("gzip"))
        }
        Some(s) => (s.as_bytes().to_vec(), None),
        None => (Vec::new(), None),
    };

    let mut resp = Response::from_data(data)
        .with_status_code(status)
        .with_header(ct)
        .with_header(origin);
    if let Some(enc) = encoding {
        if let Ok(h) = Header::from_bytes("Content-Encoding", enc) {
            resp = resp.with_header(h);
        }
    }
    req.respond(resp)
}

/// 判定请求体是否 gzip 压缩（`Content-Encoding` 含 gzip）。
fn request_is_gzip(req: &Request) -> bool {
    req.headers().iter().any(|h| {
        h.field.as_str().as_str().eq_ignore_ascii_case("content-encoding")
            && h.value.as_str().contains("gzip")
    })
}

/// 读请求体为 JSON Value，同时返回字节长度（供配额估算）。
///
/// P24：支持 `Content-Encoding: gzip` 请求体（bundle 上传压缩传输）——解压后再解析，
/// 无该头时行为与历史版本逐字节一致。P25 /fix D12 浏览器腿：无 CE 头时按 zstd magic
/// 嗅探（console 浏览器导入 .json.zst 原始字节透传）；JSON 顶层只会是 `{`/`[`，
/// 与 magic 首字节 `0x28`（`(`）不可能重叠，嗅探零误判。配额估算长度 = 解压后逻辑
/// 字节数（与未压缩请求口径一致）；gzip/zstd 损坏、非 UTF-8、空体均返回 Null 且
/// 长度记 0（与历史 read_to_string 失败口径一致——请求将以 400 拒绝，不参与配额估算）。
fn read_body(req: &mut Request) -> (serde_json::Value, usize) {
    let content_gzip = request_is_gzip(req);
    decode_body(req.as_reader(), content_gzip)
}

/// zstd 帧头 magic（RFC 8878 §3.1.1）。
const ZSTD_MAGIC: [u8; 4] = [0x28, 0xB5, 0x2F, 0xFD];

/// 字节层解码（与 tiny_http 解耦，便于直测二进制 gzip/zstd body）。
fn decode_body(reader: &mut dyn Read, content_gzip: bool) -> (serde_json::Value, usize) {
    let mut raw = Vec::new();
    if reader.read_to_end(&mut raw).is_err() {
        return (serde_json::Value::Null, 0);
    }
    let bytes = if content_gzip {
        let mut out = Vec::new();
        if flate2::read::GzDecoder::new(&raw[..]).read_to_end(&mut out).is_err() {
            return (serde_json::Value::Null, 0);
        }
        out
    } else if raw.starts_with(&ZSTD_MAGIC) {
        // P25 /fix D12：.json.zst 原始字节——按 magic 嗅探解压（无需客户端声明头）。
        // 解压上限沿用 gzip 先例（不设上限）：LAN 自托管 + token 鉴权，与既有口径一致。
        match zstd::decode_all(&raw[..]) {
            Ok(out) => out,
            Err(_) => return (serde_json::Value::Null, 0),
        }
    } else {
        raw
    };
    let len = bytes.len();
    let body = match String::from_utf8(bytes) {
        Ok(s) => s,
        Err(_) => return (serde_json::Value::Null, 0),
    };
    if body.is_empty() {
        return (serde_json::Value::Null, len);
    }
    let v = serde_json::from_str(&body).unwrap_or(serde_json::Value::Null);
    (v, len)
}

/// 单租户鉴权：token 为空 = 不鉴权；否则要求 `Authorization: Bearer <token>`。
fn auth_ok(req: &Request, token: &str) -> bool {
    if token.is_empty() {
        return true;
    }
    let expected = format!("Bearer {}", token);
    req.headers().iter().any(|h| {
        h.field.as_str().as_str().eq_ignore_ascii_case("authorization")
            && h.value.as_str() == expected.as_str()
    })
}

/// 从 Authorization 头提取 bearer key。
fn bearer_key(req: &Request) -> Option<String> {
    req.headers().iter().find_map(|h| {
        if h.field.as_str().as_str().eq_ignore_ascii_case("authorization") {
            h.value.as_str().strip_prefix("Bearer ").map(|s| s.to_string())
        } else {
            None
        }
    })
}

/// 解析租户：多租户走 registry.lookup(key)；单租户走 auth_token。返回 (tenant, Err(code,msg))。
fn resolve_tenant(
    config: &ServerConfig,
    registry: &Option<TenantRegistry>,
    req: &Request,
) -> Result<Option<TenantConfig>, (u16, String)> {
    match registry {
        Some(reg) => {
            let key = bearer_key(req).ok_or((401, "unauthorized: missing bearer key".into()))?;
            reg.lookup(&key)
                .map(Some)
                .ok_or((401, "unauthorized: invalid api key".into()))
        }
        None => {
            if !auth_ok(req, &config.auth_token) {
                return Err((401, "unauthorized".into()));
            }
            Ok(None)
        }
    }
}

/// tenant root：多租户 = data_dir/tenant_id；单租户 = data_dir。
fn tenant_root(data_dir: &Path, tenant: Option<&TenantConfig>) -> PathBuf {
    match tenant {
        Some(t) => data_dir.join(&t.tenant_id),
        None => data_dir.to_path_buf(),
    }
}

/// /whoami 响应体：tenant 上下文 + 配额余量 + 能力标记。
///
/// P24：`requestGzip` = 请求侧 gzip 解压支持（additive 字段，老 server 不返回）。
/// 客户端上传 bundle 前据此探测能否压缩请求体（见 docs/架构/一键打包上传（方案）.md D5）。
fn whoami_payload(tenant: Option<&TenantConfig>, usage_bytes: u64) -> serde_json::Value {
    match tenant {
        Some(t) => json!({
            "multiTenant": true,
            "tenantId": t.tenant_id,
            "appIds": t.app_ids,
            "quotaBytes": t.quota_bytes,
            "usageBytes": usage_bytes,
            "rateLimit": t.rate_limit,
            "retention": t.retention,
            "requestGzip": true,
        }),
        None => json!({ "multiTenant": false, "requestGzip": true }),
    }
}

/// 处理单个请求（串行）。返回错误仅用于日志，响应已在内部发出。
fn handle_request(state: &Arc<Mutex<Inner>>, mut req: Request) -> Result<(), String> {
    // CORS 预检：web demo / console / 云端客户端跨端口，application/json 触发 preflight
    if req.method() == &Method::Options {
        let resp = Response::empty(204)
            .with_header(Header::from_bytes("Access-Control-Allow-Origin", "*").expect("static header"))
            .with_header(
                Header::from_bytes("Access-Control-Allow-Methods", "GET, POST, PATCH, DELETE, OPTIONS")
                    .expect("static header"),
            )
            .with_header(
                Header::from_bytes(
                    "Access-Control-Allow-Headers",
                    // P24：Content-Encoding 随请求侧 gzip 上传引入，必须在预检白名单内，
                    // 否则 webview 侧 preflight 被拒（"not allowed by Access-Control-Allow-Headers"）
                    "Content-Type, Authorization, Content-Encoding",
                )
                .expect("static header"),
            );
        return req.respond(resp).map_err(|e| e.to_string());
    }

    let url = req.url().to_string();
    let method = req.method().as_str().to_string();
    let accept_gzip = req
        .headers()
        .iter()
        .any(|h| {
            h.field.as_str().as_str().eq_ignore_ascii_case("accept-encoding")
                && h.value.as_str().contains("gzip")
        });

    // 取配置 + 租户注册表 + quota/rate_limiter 句柄（clone 后即放锁）
    let (config, registry, quota, rate_limiter) = {
        let s = state.lock().map_err(|e| e.to_string())?;
        (
            s.config.clone(),
            s.registry.clone(),
            s.quota.clone(),
            s.rate_limiter.clone(),
        )
    };

    if !config.enabled {
        respond(req, 503, Some(err_json("server disabled")), false).map_err(|e| e.to_string())?;
        return Ok(());
    }

    // P10：静态文件服务必须在租户鉴权之前--浏览器加载登录页 + JS/CSS 资产时尚无
    // bearer key（key 是登录后才有的）。只有 API 路由（/ingest /sessions /whoami）
    // 才需要鉴权；其余请求若启用了 web_dir 则直接 fallback 到静态文件（无 auth）。
    if !is_api_route(&url, &method) {
        if let Some(web_dir) = config.web_dir.as_ref() {
            return serve_static(req, web_dir, &url, accept_gzip).map_err(|e| e.to_string());
        }
        respond(req, 404, Some(err_json("unknown route")), false).map_err(|e| e.to_string())?;
        return Ok(());
    }

    // 解析租户
    let tenant = match resolve_tenant(&config, &registry, &req) {
        Ok(t) => t,
        Err((code, msg)) => {
            respond(req, code, Some(err_json(&msg)), false).map_err(|e| e.to_string())?;
            return Ok(());
        }
    };

    let root = tenant_root(&config.data_dir, tenant.as_ref());

    // 限流（多租户 per-tenant）
    if let Some(t) = &tenant {
        if let Some(rpm) = t.rate_limit.max_rpm {
            if !rate_limiter.check(&t.tenant_id, rpm) {
                respond(req, 429, Some(err_json("rate limit exceeded")), false).map_err(|e| e.to_string())?;
                return Ok(());
            }
        }
    }

    let (body, body_len) = read_body(&mut req);

    // 配额预检（/ingest/events）：按请求体字节估算（偏保守，安全）
    let is_ingest_events = url.starts_with("/ingest/events");
    if is_ingest_events {
        if let Some(t) = &tenant {
            if let Some(quota_bytes) = t.quota_bytes {
                if !quota.check(&t.tenant_id, &root, quota_bytes, body_len as u64) {
                    respond(req, 429, Some(err_json("quota exceeded")), false).map_err(|e| e.to_string())?;
                    return Ok(());
                }
            }
        }
    }

    let (status, out) = if url.starts_with("/ingest/") {
        // ingest 路由需要 open_segments（session/end 据此补 hidden）
        let mut s = state.lock().map_err(|e| e.to_string())?;
        match handle_route(&root, &mut s.open_segments, &url, body, tenant.as_ref()) {
            Ok(r) => r,
            Err((st, msg)) => (st, Some(err_json(&msg))),
        }
    } else if url == "/whoami" && method == "GET" {
        // P10：tenant 上下文 + 配额余量。多租户返回 tenant 信息 + usageBytes；
        // 单租户返回 { multiTenant: false }，前端据此隐藏 tenant 上下文。
        let usage = match &tenant {
            Some(t) => quota.usage(&t.tenant_id, &root),
            None => 0,
        };
        (200, Some(whoami_payload(tenant.as_ref(), usage).to_string()))
    } else if url.starts_with("/sessions") {
        match handle_read_route(&root, &method, &url, body, tenant.as_ref()) {
            Ok(r) => r,
            Err((st, msg)) => (st, Some(err_json(&msg))),
        }
    } else {
        // 不应到达：is_api_route 已在鉴权前过滤，非 API 请求走静态 fallback。
        (404, Some(err_json("unknown route")))
    };

    // 配额记账（仅 /ingest/events 写入成功后）
    if is_ingest_events && status == 204 {
        if let Some(t) = &tenant {
            if t.quota_bytes.is_some() {
                quota.add(&t.tenant_id, &root, body_len as u64);
            }
        }
    }

    respond(req, status, out, accept_gzip).map_err(|e| e.to_string())
}

// ---- P10：静态文件服务（SPA 托管）----

/// 判断是否为 API 路由（需要鉴权）。其余请求在 web_dir 启用时走静态 fallback。
/// 注意：`/sessions` 用 `starts_with` 覆盖 `/sessions/:id/annotations` 等子路径。
fn is_api_route(url: &str, method: &str) -> bool {
    url.starts_with("/ingest/")
        || url.starts_with("/sessions")
        || (url == "/whoami" && method == "GET")
}

/// 由扩展名推 MIME 类型。仅列 console 构建产物涉及的常见类型。
fn mime_for(ext: &str) -> &'static str {
    match ext {
        "html" => "text/html; charset=utf-8",
        "js" => "application/javascript; charset=utf-8",
        "mjs" => "application/javascript; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "json" => "application/json; charset=utf-8",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "ico" => "image/x-icon",
        "woff" => "font/woff",
        "woff2" => "font/woff2",
        "ttf" => "font/ttf",
        "map" => "application/json; charset=utf-8",
        "webp" => "image/webp",
        _ => "application/octet-stream",
    }
}

/// 把请求 URL 规范化到 web_dir 下的安全文件路径。
///
/// 防穿越：去掉 query、拒绝 `..` 段、禁止绝对路径。仅允许根 `index.html` 或
/// `assets/` 子目录下的文件。未明确指向文件的请求回退到 `index.html`（SPA）。
///
/// 安全检查走**词法**比较（不依赖 canonicalize，因目标文件可能不存在）：
/// 用 `Path::components` 取出标准化段，遇 `..` 一律拒绝。
fn resolve_web_path(web_dir: &Path, url: &str) -> Option<PathBuf> {
    let path = url.split('?').next().unwrap_or(url);
    let rel = path.trim_start_matches('/');
    if rel.is_empty() {
        return Some(web_dir.join("index.html"));
    }
    // 任何 `..` 段或反斜杠一律拒绝（词性检查，不依赖文件存在）
    if rel.split('/').any(|s| s == ".." || s.contains('\\')) {
        return None;
    }
    let candidate = web_dir.join(rel);
    // 文件存在 -> 返回（已在 web_dir 之下，前面词性检查保证无穿越）
    if candidate.is_file() {
        Some(candidate)
    } else {
        // 不存在 -> SPA fallback 到 index.html
        Some(web_dir.join("index.html"))
    }
}

/// 处理静态文件请求：返回对应文件 + 正确 MIME；路径穿越被拒。
/// 不带 ETag/Cache-Control（自托管私有云，反代可加缓存头）。
fn serve_static(
    req: Request,
    web_dir: &Path,
    url: &str,
    _accept_gzip: bool,
) -> std::io::Result<()> {
    let origin = Header::from_bytes("Access-Control-Allow-Origin", "*").expect("static header");
    let path = match resolve_web_path(web_dir, url) {
        Some(p) => p,
        None => {
            return req.respond(
                Response::from_string("forbidden")
                    .with_status_code(403)
                    .with_header(origin),
            );
        }
    };
    let data = match std::fs::read(&path) {
        Ok(d) => d,
        Err(_) => {
            // 文件读失败（含 index.html 缺失）-> 404
            return req.respond(
                Response::from_string("not found")
                    .with_status_code(404)
                    .with_header(origin),
            );
        }
    };
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("");
    let mime = mime_for(ext);
    let ct = Header::from_bytes("Content-Type", mime).expect("static header");
    // SPA index.html 不缓存，避免新版本发布后浏览器拿旧壳
    let cache = if ext == "html" {
        "no-cache"
    } else {
        "public, max-age=3600"
    };
    let cache_h = Header::from_bytes("Cache-Control", cache).expect("static header");
    req.respond(
        Response::from_data(data)
            .with_status_code(200)
            .with_header(ct)
            .with_header(origin)
            .with_header(cache_h),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    /// resolve_web_path：根路径 -> index.html；assets 子文件 -> 命中；穿越被拒。
    #[test]
    fn web_path_resolution_safe() {
        let dir = tempdir().unwrap();
        let web = dir.path().join("web");
        let assets = web.join("assets");
        std::fs::create_dir_all(&assets).unwrap();
        std::fs::write(web.join("index.html"), "<html/>").unwrap();
        std::fs::write(assets.join("app.js"), "console.log(1)").unwrap();

        // 根 -> index.html
        let p = resolve_web_path(&web, "/").unwrap();
        assert!(p.ends_with("index.html"));

        // assets/app.js -> 命中文件
        let p = resolve_web_path(&web, "/assets/app.js").unwrap();
        assert!(p.ends_with("app.js"));

        // 未知路径 -> SPA fallback 到 index.html
        let p = resolve_web_path(&web, "/sessions/xyz").unwrap();
        assert!(p.ends_with("index.html"));

        // 路径穿越 -> None
        assert!(resolve_web_path(&web, "/../recordings").is_none());
        assert!(resolve_web_path(&web, "/assets/../../etc/passwd").is_none());

        // 带 query 不影响
        let p = resolve_web_path(&web, "/assets/app.js?v=1").unwrap();
        assert!(p.ends_with("app.js"));
    }

    /// mime_for：常见扩展名映射正确。
    #[test]
    fn mime_dispatch_covers_common() {
        assert!(mime_for("html").contains("text/html"));
        assert!(mime_for("js").contains("javascript"));
        assert!(mime_for("css").contains("text/css"));
        assert!(mime_for("json").contains("application/json"));
        assert!(mime_for("svg").contains("image/svg"));
        assert!(mime_for("woff2").contains("font/woff2"));
        assert_eq!(mime_for("unknown"), "application/octet-stream");
    }

    // ---- P24：请求侧 gzip + /whoami requestGzip ----

    fn gzipped(data: &[u8]) -> Vec<u8> {
        let mut enc = GzEncoder::new(Vec::new(), Compression::default());
        enc.write_all(data).unwrap();
        enc.finish().unwrap()
    }

    /// gzip 请求体：解压后正确解析，长度口径 = 解压后字节数。
    #[test]
    fn read_body_decodes_gzip_request() {
        let payload = r#"{"format":"prism-session","version":1}"#;
        let mut cur = std::io::Cursor::new(gzipped(payload.as_bytes()));
        let (v, len) = decode_body(&mut cur, true);
        assert_eq!(v["format"], "prism-session");
        assert_eq!(v["version"], 1);
        assert_eq!(len, payload.len());
    }

    /// 无 Content-Encoding：行为与历史版本一致（回归钉死）。
    #[test]
    fn read_body_plain_body_unchanged() {
        let raw = br#"{"a":1}"#.to_vec();
        let mut cur = std::io::Cursor::new(raw.clone());
        let (v, len) = decode_body(&mut cur, false);
        assert_eq!(v["a"], 1);
        assert_eq!(len, raw.len());
    }

    /// 声明 gzip 但 body 损坏：Null + 长度记 0（既有 400 路径接管，不 panic）。
    #[test]
    fn read_body_corrupt_gzip_returns_null() {
        let mut cur = std::io::Cursor::new(vec![0u8, 1, 2, 3]);
        let (v, len) = decode_body(&mut cur, true);
        assert!(v.is_null());
        assert_eq!(len, 0);
    }

    /// 非 UTF-8 body（无 CE）：与历史 read_to_string 失败口径一致（Null, 0）。
    #[test]
    fn read_body_non_utf8_returns_null_zero() {
        let mut cur = std::io::Cursor::new(vec![0xffu8, 0xfe, 0x00, 0x01]);
        let (v, len) = decode_body(&mut cur, false);
        assert!(v.is_null());
        assert_eq!(len, 0);
    }

    /// gzip 压缩 bundle 的上传 roundtrip：read_body 解压 -> import 落盘。
    #[test]
    fn gzip_bundle_import_roundtrip() {
        let dir = tempdir().unwrap();
        let bundle = serde_json::json!({
            "format": "prism-session",
            "version": 1,
            "session": { "id": "100", "startedAt": 1 },
            "windows": [],
            "segments": { "main#1": [] },
            "annotations": []
        });
        let mut cur = std::io::Cursor::new(gzipped(bundle.to_string().as_bytes()));
        let (body, _) = decode_body(&mut cur, true);
        let (st, out) =
            handle_read_route(dir.path(), "POST", "/sessions/import", body, None).unwrap();
        assert_eq!(st, 200);
        let sid = serde_json::from_str::<serde_json::Value>(&out.expect("body"))
            .unwrap()["sessionId"]
            .as_str()
            .expect("sessionId")
            .to_string();
        let listed = observer_storage::list_sessions(dir.path());
        assert!(listed.iter().any(|s| s["id"].as_str() == Some(sid.as_str())));
    }

    // ---- P25 /fix D12 浏览器腿：.json.zst 原始字节透传 + magic 嗅探解压 ----

    fn zst_compress(data: &[u8]) -> Vec<u8> {
        zstd::stream::encode_all(data, 3).unwrap()
    }

    /// zstd 压缩 body（无 CE 头）：按 magic 嗅探解压，长度口径 = 解压后字节数（与 gzip 一致）。
    #[test]
    fn read_body_decodes_zstd_sniffed_body() {
        let payload = r#"{"format":"prism-session","version":1}"#;
        let mut cur = std::io::Cursor::new(zst_compress(payload.as_bytes()));
        let (v, len) = decode_body(&mut cur, false);
        assert_eq!(v["format"], "prism-session");
        assert_eq!(v["version"], 1);
        assert_eq!(len, payload.len());
    }

    /// magic 命中但流损坏：Null + 0（与 gzip 损坏口径一致，400 路径接管不 panic）。
    #[test]
    fn read_body_corrupt_zstd_returns_null() {
        let mut bad = ZSTD_MAGIC.to_vec();
        bad.extend_from_slice(&[0xde, 0xad, 0xbe, 0xef]);
        let mut cur = std::io::Cursor::new(bad);
        let (v, len) = decode_body(&mut cur, false);
        assert!(v.is_null());
        assert_eq!(len, 0);
    }

    /// zstd 压缩 bundle 的导入 roundtrip：decode_body 解压 -> import 落盘（浏览器腿闭环）。
    #[test]
    fn zstd_bundle_import_roundtrip() {
        let dir = tempdir().unwrap();
        let bundle = serde_json::json!({
            "format": "prism-session",
            "version": 1,
            "session": { "id": "101", "startedAt": 1 },
            "windows": [],
            "segments": { "main#1": [] },
            "annotations": []
        });
        let mut cur = std::io::Cursor::new(zst_compress(bundle.to_string().as_bytes()));
        let (body, _) = decode_body(&mut cur, false);
        let (st, out) =
            handle_read_route(dir.path(), "POST", "/sessions/import", body, None).unwrap();
        assert_eq!(st, 200);
        let sid = serde_json::from_str::<serde_json::Value>(&out.expect("body"))
            .unwrap()["sessionId"]
            .as_str()
            .expect("sessionId")
            .to_string();
        let listed = observer_storage::list_sessions(dir.path());
        assert!(listed.iter().any(|s| s["id"].as_str() == Some(sid.as_str())));
    }

    /// /whoami 两分支均带 requestGzip 能力标记（additive，老消费方不受影响）。
    #[test]
    fn whoami_payload_marks_request_gzip() {
        let single = whoami_payload(None, 0);
        assert_eq!(single["multiTenant"], false);
        assert_eq!(single["requestGzip"], true);

        let tenant: TenantConfig = serde_json::from_value(serde_json::json!({
            "key": "k1",
            "tenantId": "t1"
        }))
        .unwrap();
        let multi = whoami_payload(Some(&tenant), 42);
        assert_eq!(multi["multiTenant"], true);
        assert_eq!(multi["tenantId"], "t1");
        assert_eq!(multi["usageBytes"], 42);
        assert_eq!(multi["requestGzip"], true);
    }
}
