// macOS 专属：托盘图标 + 菜单（复制 URL / 开机自启动 / 退出）
// 自启动用 LaunchAgent plist；剪贴板用系统 pbcopy
use crate::proxy_url;
use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use tray_icon::menu::{CheckMenuItem, Menu, MenuEvent, MenuItem};
use tray_icon::{Icon, TrayIcon, TrayIconBuilder};

const PLIST_LABEL: &str = "com.rust-model-proxy";

fn plist_path() -> PathBuf {
    let home = std::env::var("HOME").unwrap_or_default();
    PathBuf::from(home)
        .join("Library")
        .join("LaunchAgents")
        .join(format!("{}.plist", PLIST_LABEL))
}

fn autostart_enabled() -> bool {
    plist_path().exists()
}

fn set_autostart(enable: bool) {
    let path = plist_path();
    if enable {
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let exe = std::env::current_exe().unwrap_or_default();
        let xml = format!(
            r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>Label</key><string>{}</string>
<key>ProgramArguments</key><array><string>{}</string></array>
<key>RunAtLoad</key><true/>
</dict></plist>
"#,
            PLIST_LABEL,
            exe.display()
        );
        if std::fs::write(&path, xml).is_ok() {
            let _ = Command::new("launchctl").args(["load", &path.to_string_lossy()]).status();
        }
    } else {
        let _ = Command::new("launchctl").args(["unload", &path.to_string_lossy()]).status();
        let _ = std::fs::remove_file(&path);
    }
}

fn copy_to_clipboard(text: &str) {
    if let Ok(mut child) = Command::new("pbcopy").stdin(Stdio::piped()).spawn() {
        if let Some(stdin) = child.stdin.as_mut() {
            let _ = stdin.write_all(text.as_bytes());
        }
        let _ = child.wait();
    }
}

pub fn ui_main() {
    let event_loop = winit::event_loop::EventLoop::new().expect("event loop");

    // 菜单项（macOS 上托盘图标须在事件循环启动后创建，菜单可先建）
    let copy_item = MenuItem::new("复制 URL", true, None);
    let auto_item = CheckMenuItem::new("开机自启动", true, autostart_enabled(), None);
    let quit_item = MenuItem::new("退出", true, None);
    let menu = Menu::new();
    let _ = menu.append(&copy_item);
    let _ = menu.append(&auto_item);
    let _ = menu.append(&quit_item);

    let mut tray: Option<TrayIcon> = None;
    let url = proxy_url();

    #[allow(deprecated)] // winit 0.30 仍保留 run()；升级 run_app 需 ApplicationHandler，功能等价
    event_loop
        .run(move |event, elwt| {
            // 首次事件：创建托盘图标（macOS 要求主线程且事件循环已启动）
            if let winit::event::Event::Resumed = event {
                if tray.is_none() {
                    let icon_data = include_bytes!("assets/icon32.rgba");
                    let icon = Icon::from_rgba(icon_data.to_vec(), 32, 32).expect("icon");
                    tray = Some(
                        TrayIconBuilder::new()
                            .with_menu(Box::new(menu.clone()))
                            .with_tooltip("rust_model_proxy")
                            .with_icon(icon)
                            .build()
                            .expect("tray"),
                    );
                }
            }
            if let winit::event::Event::AboutToWait = event {
                while let Ok(ev) = MenuEvent::receiver().try_recv() {
                    if ev.id == copy_item.id() {
                        copy_to_clipboard(&url);
                    } else if ev.id == auto_item.id() {
                        let enable = !autostart_enabled();
                        set_autostart(enable);
                        auto_item.set_checked(enable);
                    } else if ev.id == quit_item.id() {
                        elwt.exit();
                    }
                }
            }
        })
        .expect("event loop error");
}
