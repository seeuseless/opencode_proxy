// rust_model_proxy — 本地模型转发代理
// 给模型客户端接入 OpenCode Go 网关用：转发请求时自动注入 x-opencode-session
// 头（网关强制要求，客户端自身不带），SSE 流式透传。
//
// Windows：托盘常驻 GUI（无命令行黑窗），右键托盘：设置 / 复制 URL / 开机自启动 / 退出
// macOS：命令行运行（无界面），端口用第一个参数或 PROXY_PORT 环境变量
#![cfg_attr(windows, windows_subsystem = "windows")]

use std::env;
use std::fs::{self, OpenOptions};
use std::io::{self, Read, Write};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU16, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use tiny_http::{Header, Response, Server, StatusCode};
use ureq::{Agent, AgentBuilder};

#[cfg(windows)]
mod winui;
#[cfg(target_os = "macos")]
mod macui;

// 逐跳头：由每一段连接自己管理，不能跨代理透传（透传 transfer-encoding/connection 会破坏流式转发）
const HOP_BY_HOP: [&str; 8] = [
    "connection",
    "keep-alive",
    "proxy-authenticate",
    "proxy-authorization",
    "te",
    "trailer",
    "transfer-encoding",
    "upgrade",
];

// 自报身份的 UA：稳定的带版本自定义客户端名（不冒充通用 SDK / 浏览器，避免撞名被拦）
const USER_AGENT: &str = "rust-model-proxy/0.0.2";

pub static PORT: AtomicU16 = AtomicU16::new(9377);

// ---------- 通用工具 ----------

pub fn exe_dir() -> PathBuf {
    env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|p| p.to_path_buf()))
        .unwrap_or_else(|| PathBuf::from("."))
}

// UTC 时间串（不引入 chrono，保持依赖最小）
fn now_string() -> String {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let days = secs / 86400;
    let rem = secs % 86400;
    let (h, mi, s) = (rem / 3600, (rem % 3600) / 60, rem % 60);
    let z = days as i64 + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    format!("{:04}-{:02}-{:02} {:02}:{:02}:{:02} UTC", y, m, d, h, mi, s)
}

// GUI 进程没有控制台，日志只落文件；写失败静默忽略，绝不 panic
fn flog(file: &PathBuf, msg: &str) {
    let line = format!("[{}] {}", now_string(), msg);
    if let Ok(mut f) = OpenOptions::new().create(true).append(true).open(file) {
        let _ = writeln!(f, "{}", line);
    }
}

// 稳定会话 ID：首次生成并落盘，之后一直用同一个（opencode 用它做路由和 prompt 缓存，要求稳定）
fn load_session_id(path: &PathBuf) -> String {
    if let Ok(s) = fs::read_to_string(path) {
        let t = s.trim();
        if !t.is_empty() {
            return t.to_string();
        }
    }
    let s = uuid::Uuid::new_v4().to_string();
    let _ = fs::write(path, &s);
    s
}

pub fn proxy_url() -> String {
    format!("http://127.0.0.1:{}/openai/v1", PORT.load(Ordering::Relaxed))
}

fn load_port() -> u16 {
    // 优先级：命令行参数 > PROXY_PORT 环境变量 > 注册表（仅 Windows）> 默认 9377
    if let Some(a) = env::args().nth(1) {
        if let Ok(p) = a.parse() {
            return p;
        }
    }
    if let Ok(s) = env::var("PROXY_PORT") {
        if let Ok(p) = s.parse() {
            return p;
        }
    }
    #[cfg(windows)]
    if let Ok(s) = winui::reg_read(winui::SETTINGS_KEY, "Port") {
        if let Ok(p) = s.parse::<u16>() {
            if p > 0 {
                return p;
            }
        }
    }
    9377
}

// ---------- 代理引擎 ----------

// 记录客户端请求携带的 max_tokens，判断"输出达到长度上限"是谁的限制（手工提取，不引 serde）
fn parse_max_tokens(body: &[u8]) -> String {
    let hay = match std::str::from_utf8(body) {
        Ok(h) => h,
        Err(_) => return "-".into(),
    };
    let key = "\"max_tokens\"";
    let i = match hay.find(key) {
        Some(i) => i,
        None => return "-".into(),
    };
    let rest = match hay[i + key.len()..].find(':') {
        Some(j) => &hay[i + key.len() + j + 1..],
        None => return "-".into(),
    };
    let rest = rest.trim_start();
    let end = rest
        .find(|c: char| !(c.is_ascii_digit() || c == '-'))
        .unwrap_or(rest.len());
    if end == 0 {
        "-".into()
    } else {
        rest[..end].to_string()
    }
}

// 从 SSE 流里抓上游返回的 finish_reason（length=模型/网关上限，stop=正常结束）
fn extract_finish_reason(hay: &str) -> Option<String> {
    let key = "\"finish_reason\"";
    let i = hay.find(key)?;
    let rest = &hay[i + key.len()..];
    let j = rest.find(':')?;
    let rest2 = &rest[j + 1..];
    let a = rest2.find('"')?;
    let rest3 = &rest2[a + 1..];
    let b = rest3.find('"')?;
    let v = &rest3[..b];
    if v.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
        Some(v.to_string())
    } else {
        None
    }
}

// 流式透传包装：边转发边抓 finish_reason
struct ScanReader<R: Read> {
    inner: R,
    tail: Vec<u8>,
    finish: Arc<Mutex<Option<String>>>,
}

impl<R: Read> Read for ScanReader<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let n = self.inner.read(buf)?;
        if n > 0 && self.finish.lock().unwrap().is_none() {
            self.tail.extend_from_slice(&buf[..n]);
            // 只保留末尾 256 字节，足够跨块拼接 "finish_reason" 键
            if self.tail.len() > 4096 {
                let cut = self.tail.len() - 256;
                self.tail.drain(..cut);
            }
            if let Ok(hay) = std::str::from_utf8(&self.tail) {
                if let Some(v) = extract_finish_reason(hay) {
                    *self.finish.lock().unwrap() = Some(v);
                }
            }
        }
        Ok(n)
    }
}

fn is_transient(msg: &str) -> bool {
    let m = msg.to_lowercase();
    ["tls", "reset", "broken pipe", "socket hang up", "timed out", "timeout",
     "eai_again", "connection refused", "connection closed", "dns", "io error"]
        .iter()
        .any(|k| m.contains(k))
}

fn send(
    agent: &Agent,
    method: &str,
    url: &str,
    headers: &[(String, String)],
    body: &[u8],
) -> Result<ureq::Response, String> {
    let mut req = agent.request(method, url);
    for (k, v) in headers {
        req = req.set(k, v);
    }
    match req
        .timeout(Duration::from_secs(600))
        .send_bytes(body)
    {
        Ok(r) => Ok(r),
        // ureq 对非 2xx 返回 Err(Status)，这里也当作正常响应透传给客户端
        Err(ureq::Error::Status(_, r)) => Ok(r),
        Err(e) => Err(e.to_string()),
    }
}

fn handle(
    mut request: tiny_http::Request,
    agent: &Agent,
    session_id: &str,
    log_file: &PathBuf,
) {
    let url_path = request.url().to_string();
    let method = request.method().as_str().to_string();

    let mut body = Vec::new();
    if request.as_reader().read_to_end(&mut body).is_err() {
        flog(log_file, &format!("客户端请求体读取失败，放弃: {} {}", method, url_path));
        return;
    }
    let max_tokens = parse_max_tokens(&body);

    // 复制请求头（剥逐跳头与 host/content-length，后者由客户端库按实际 body 重设；
    // user-agent 跳过——ureq 的 set() 是追加不是替换，不跳会双头发送）
    let mut headers: Vec<(String, String)> = Vec::new();
    for h in request.headers() {
        let name = h.field.as_str().as_str().to_string();
        let skip = name.eq_ignore_ascii_case("host")
            || name.eq_ignore_ascii_case("content-length")
            || name.eq_ignore_ascii_case("user-agent")
            || HOP_BY_HOP.iter().any(|x| x.eq_ignore_ascii_case(&name));
        if !skip {
            headers.push((name, h.value.as_str().to_string()));
        }
    }
    headers.push(("x-opencode-session".into(), session_id.to_string())); // 核心注入
    headers.push(("user-agent".into(), USER_AGENT.into())); // 自报身份

    // 上游默认 opencode.ai；联调时可用环境变量指向本地 mock
    let host = env::var("PROXY_UPSTREAM").unwrap_or_else(|_| "opencode.ai".into());
    let upstream_port: u16 = env::var("PROXY_UPSTREAM_PORT")
        .ok()
        .and_then(|p| p.parse().ok())
        .unwrap_or(443);
    let proto = env::var("PROXY_UPSTREAM_PROTO").unwrap_or_else(|_| "https".into());
    let upstream_url = format!("{}://{}:{}/inference/go{}", proto, host, upstream_port, url_path);

    // 网络抖动导致的瞬时失败（握手被断、连接被重置）：请求体已完整缓冲，重发安全
    let t0 = Instant::now();
    let mut attempt = 0;
    let result = loop {
        match send(agent, &method, &upstream_url, &headers, &body) {
            Ok(r) => break Ok(r),
            Err(e) => {
                if attempt < 2 && is_transient(&e) {
                    attempt += 1;
                    flog(log_file, &format!("上游瞬时错误，重试: {} (剩 {} 次)", e, 2 - attempt));
                    std::thread::sleep(Duration::from_millis(500));
                } else {
                    break Err(e);
                }
            }
        }
    };

    let resp = match result {
        Ok(r) => r,
        Err(e) => {
            flog(log_file, &format!("上游错误: {}", e));
            let resp = Response::from_string(format!(
                "{{\"error\":{{\"message\":\"proxy upstream error: {}\"}}}}",
                e.replace('\\', "\\\\").replace('"', "\\\"")
            ))
            .with_status_code(502)
            .with_header(Header::from_bytes(&b"content-type"[..], &b"application/json"[..]).unwrap());
            let _ = request.respond(resp);
            return;
        }
    };

    flog(
        log_file,
        &format!(
            "{} /inference/go{} -> {} max_tokens={} (耗时 {}ms)",
            method,
            url_path,
            resp.status(),
            max_tokens,
            t0.elapsed().as_millis()
        ),
    );

    // 复制响应头（剥逐跳头；content-encoding 原样保留，因为没开 gzip 自动解压）
    let mut res_headers = Vec::new();
    for name in resp.headers_names() {
        for v in resp.all(&name) {
            if !HOP_BY_HOP.iter().any(|x| x.eq_ignore_ascii_case(&name)) {
                if let Ok(hdr) = Header::from_bytes(name.as_bytes(), v.as_bytes()) {
                    res_headers.push(hdr);
                }
            }
        }
    }

    let finish: Arc<Mutex<Option<String>>> = Arc::new(Mutex::new(None));
    let status = resp.status();
    let reader = ScanReader {
        inner: resp.into_reader(),
        tail: Vec::new(),
        finish: Arc::clone(&finish),
    };
    let response = Response::new(
        StatusCode(status),
        res_headers,
        Box::new(reader) as Box<dyn Read + Send + 'static>,
        None,
        None,
    );

    // SSE 流式透传；respond 返回即代表流已发完（或客户端断开）
    if let Err(e) = request.respond(response) {
        flog(log_file, &format!("客户端断开: {}", e));
    }
    let finished = finish.lock().unwrap().take();
    if let Some(v) = finished {
        flog(log_file, &format!("完成: /inference/go{} finish_reason={}", url_path, v));
    }
}

fn proxy_engine(port: u16, log_file: PathBuf, session_file: PathBuf) {
    let session_id = load_session_id(&session_file);
    // keepAlive 复用已建立的 TLS 连接，减少握手次数（链路抖动时握手失败率最高）
    let agent = AgentBuilder::new()
        .timeout_connect(Duration::from_secs(15))
        .max_idle_connections(16)
        .max_idle_connections_per_host(16)
        .build();

    let server = match Server::http(("127.0.0.1", port)) {
        Ok(s) => s,
        Err(e) => {
            flog(&log_file, &format!("监听 127.0.0.1:{} 失败: {}", port, e));
            eprintln!("监听 127.0.0.1:{} 失败: {}", port, e);
            std::process::exit(1);
        }
    };

    flog(&log_file, &format!("代理已启动: http://127.0.0.1:{}", port));
    flog(&log_file, &format!("客户端 API 地址填: http://127.0.0.1:{}/openai/v1", port));
    flog(&log_file, &format!("注入 x-opencode-session: {}（存在 {:?}）", session_id, session_file));

    for request in server.incoming_requests() {
        handle(request, &agent, &session_id, &log_file);
    }
}

fn main() {
    let dir = exe_dir();
    let log_file = dir.join("proxy.log");
    let session_file = dir.join(".session-id");

    let port = load_port();
    PORT.store(port, Ordering::Relaxed);

    #[cfg(windows)]
    {
        // 代理引擎跑在后台线程，主线程跑 Win32 消息循环（托盘 + 设置窗口）
        let engine = std::thread::Builder::new()
            .name("proxy-engine".into())
            .spawn(move || proxy_engine(port, log_file, session_file));
        if engine.is_err() {
            std::process::exit(1);
        }
        winui::ui_main();
    }

    #[cfg(target_os = "macos")]
    {
        // 代理引擎跑在后台线程，主线程跑事件循环（托盘）
        let engine = std::thread::Builder::new()
            .name("proxy-engine".into())
            .spawn(move || proxy_engine(port, log_file, session_file));
        if engine.is_err() {
            std::process::exit(1);
        }
        macui::ui_main();
    }

    #[cfg(not(any(windows, target_os = "macos")))]
    {
        // 其他平台：无界面，前台运行（Ctrl-C 退出）
        proxy_engine(port, log_file, session_file);
    }
}
