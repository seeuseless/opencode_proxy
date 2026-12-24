# 更新日志

## 0.0.1 - 2026-12-24

首个版本。

- Rust 实现：转发时注入 `x-opencode-session` 头，SSE 流式透传，瞬时网络错误自动重试
- Windows：托盘常驻（无命令行黑窗），设置窗口支持复制 API 地址、开机自启动、端口修改
- macOS：Intel / Apple Silicon 命令行版本
- GitHub Actions 按 tag（`v*`）自动构建三平台产物并发布 Release，Windows 附 NSIS 安装包
