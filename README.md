本地模型转发代理。

给模型客户端（如 Qoder）接入 OpenCode Go 网关用：客户端的自定义模型请求不带 `x-opencode-session` 头，而网关强制要求该头。本代理转发时自动注入，并自报身份 UA（`rust-model-proxy/0.0.1`）。SSE 流式透传，瞬时网络错误自动重试 2 次。

## 使用

### Windows

双击 `rust_model_proxy.exe`：托盘图标常驻，无命令行黑窗。

- 左键 / 右键托盘图标：打开设置、复制 URL、开机自启动、退出
- 设置窗口：复制 API 地址、开关开机自启动、修改监听端口（默认 9377，重启程序生效）
- 客户端 API 地址填 `http://127.0.0.1:9377/openai/v1`（协议选 OpenAI 兼容），转发到 `https://opencode.ai/inference/go/...`
- 会话 ID 首次生成后存 exe 同目录 `.session-id`，保持稳定用于网关路由与缓存

### macOS（Intel / Apple Silicon）

双击 `rust_model_proxy`：托盘图标常驻（菜单栏），无命令行窗口。

- 托盘菜单：复制 URL、开机自启动（LaunchAgent）、退出
- 客户端 API 地址填 `http://127.0.0.1:9377/openai/v1`（协议选 OpenAI 兼容）
- 首次运行如被 Gatekeeper 拦截：`右键 → 打开`，或执行 `xattr -d com.apple.quarantine rust_model_proxy`
- 修改端口：`./rust_model_proxy 9380`（自启动场景在 LaunchAgent plist 里加参数）

## 构建

```bash
cargo build --release
```

## 说明

- 只监听 127.0.0.1，不对外网开放
- 上游需要 OpenCode Go 的 API key，由客户端请求自带
- 日志写 exe 同目录 `proxy.log`
