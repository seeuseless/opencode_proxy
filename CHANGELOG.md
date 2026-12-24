# 更新日志

## 0.0.2 - 2026-12-24

- 设置窗口重做：打开即最大化、可自由缩放，白色卡片分区布局 + 运行状态显示
- macOS 同样提供托盘界面（复制 URL / 开机自启动 / 退出），不再使用命令行
- 应用图标重制为透明背景多尺寸 ICO
- CI：macOS runner 改用 macos-26 / macos-26-intel；清理编译警告

## 0.0.1 - 2026-12-24

首个版本。

- Rust 实现：转发时注入 `x-opencode-session` 头，SSE 流式透传，瞬时网络错误自动重试
- Windows：托盘常驻（无命令行黑窗），设置窗口支持复制 API 地址、开机自启动、端口修改
- macOS：Intel / Apple Silicon 版本
- GitHub Actions 按 tag（`v*`）自动构建三平台产物并发布 Release，Windows 附 NSIS 安装包
