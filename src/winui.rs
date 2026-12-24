// Windows 专属：托盘图标 + 设置窗口 + 注册表（开机自启动 / 端口）
// 注：windows-sys 0.52 的句柄类型均为 isize
use crate::{exe_dir, proxy_url, PORT};
use std::sync::atomic::{AtomicIsize, Ordering};

// 注册表路径
const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
pub const SETTINGS_KEY: &str = r"Software\rust_model_proxy";
const APP_VALUE: &str = "rust_model_proxy";

// 少量自定义常量
const BM_SETCHECK: u32 = 0x00F1;
const BM_GETCHECK: u32 = 0x00F2;
const BST_CHECKED: isize = 1;
const BST_UNCHECKED: isize = 0;
const CF_UNICODETEXT: u32 = 13;
const RRF_RT_REG_SZ: u32 = 2;
const IMAGE_ICON: u32 = 1;
const LR_LOADFROMFILE: u32 = 0x0010;
const TPM_LEFTALIGN: u32 = 0x0000;
const TPM_BOTTOMALIGN: u32 = 0x0020;
const TPM_RETURNCMD: u32 = 0x0100;
const MF_STRING: u32 = 0x0000;
const MF_SEPARATOR: u32 = 0x0800;
const MF_CHECKED: u32 = 0x0008;
const WM_TRAYICON: u32 = 0x0400 + 1; // WM_USER + 1
const WM_LBUTTONUP: u32 = 0x0202;
const WM_RBUTTONUP: u32 = 0x0205;
const WM_SETFONT: u32 = 0x0030;
const GWLP_HINSTANCE: i32 = -6;

// 控件 / 菜单 ID
const ID_BTN_COPY: usize = 1001;
const ID_CHK_AUTO: usize = 1002;
const ID_EDIT_PORT: usize = 1003;
const ID_BTN_SAVE: usize = 1004;
const MENU_SETTINGS: i32 = 2001;
const MENU_COPY: i32 = 2002;
const MENU_AUTOSTART: i32 = 2003;
const MENU_EXIT: i32 = 2004;

static SETTINGS_HWND: AtomicIsize = AtomicIsize::new(0);
static CTRL_CHK_AUTO: AtomicIsize = AtomicIsize::new(0);
static CTRL_EDIT_PORT: AtomicIsize = AtomicIsize::new(0);

fn w(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

// ---------- 注册表 ----------

pub fn reg_read(sub: &str, name: &str) -> Result<String, ()> {
    use windows_sys::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER};
    unsafe {
        let mut buf = [0u16; 512];
        let mut cb: u32 = (buf.len() * 2) as u32;
        let sub_w = w(sub);
        let name_w = w(name);
        let rc = RegGetValueW(
            HKEY_CURRENT_USER,
            sub_w.as_ptr(),
            name_w.as_ptr(),
            RRF_RT_REG_SZ,
            std::ptr::null_mut(),
            buf.as_mut_ptr() as *mut core::ffi::c_void,
            &mut cb,
        );
        if rc != 0 {
            return Err(());
        }
        let len = (cb as usize / 2).min(buf.len());
        let s: String = String::from_utf16_lossy(&buf[..len]).trim_matches('\0').to_string();
        if s.is_empty() {
            Err(())
        } else {
            Ok(s)
        }
    }
}

fn reg_write(sub: &str, name: &str, value: &str) -> bool {
    use windows_sys::Win32::System::Registry::{
        RegCloseKey, RegCreateKeyW, RegSetValueExW, HKEY, HKEY_CURRENT_USER, REG_SZ,
    };
    unsafe {
        let sub_w = w(sub);
        let name_w = w(name);
        let mut hk: HKEY = 0;
        if RegCreateKeyW(HKEY_CURRENT_USER, sub_w.as_ptr(), &mut hk) != 0 {
            return false;
        }
        let v: Vec<u16> = value.encode_utf16().chain([0]).collect();
        let rc = RegSetValueExW(hk, name_w.as_ptr(), 0, REG_SZ, v.as_ptr() as *const u8, (v.len() * 2) as u32);
        RegCloseKey(hk);
        rc == 0
    }
}

fn reg_delete_value(sub: &str, name: &str) {
    use windows_sys::Win32::System::Registry::{
        RegCloseKey, RegDeleteValueW, RegOpenKeyExW, HKEY, HKEY_CURRENT_USER, KEY_SET_VALUE,
    };
    unsafe {
        let sub_w = w(sub);
        let name_w = w(name);
        let mut hk: HKEY = 0;
        if RegOpenKeyExW(HKEY_CURRENT_USER, sub_w.as_ptr(), 0, KEY_SET_VALUE, &mut hk) == 0 {
            RegDeleteValueW(hk, name_w.as_ptr());
            RegCloseKey(hk);
        }
    }
}

fn autostart_enabled() -> bool {
    reg_read(RUN_KEY, APP_VALUE).is_ok()
}

fn set_autostart(enable: bool) -> bool {
    let exe = std::env::current_exe().unwrap_or_default();
    if enable {
        reg_write(RUN_KEY, APP_VALUE, &format!("\"{}\"", exe.display()))
    } else {
        reg_delete_value(RUN_KEY, APP_VALUE);
        true
    }
}

// ---------- 界面动作 ----------

unsafe fn send_msg(ctrl: isize, msg: u32, wp: usize, lp: isize) -> isize {
    unsafe { windows_sys::Win32::UI::WindowsAndMessaging::SendMessageW(ctrl, msg, wp, lp) }
}

fn copy_to_clipboard(hwnd: isize, text: &str) -> bool {
    use windows_sys::Win32::System::DataExchange::{CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData};
    use windows_sys::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};
    unsafe {
        if OpenClipboard(hwnd) == 0 {
            return false;
        }
        EmptyClipboard();
        let mut data: Vec<u16> = text.encode_utf16().collect();
        data.push(0);
        let h = GlobalAlloc(GMEM_MOVEABLE, data.len() * 2);
        let mut ok = false;
        if !h.is_null() {
            let p = GlobalLock(h);
            if !p.is_null() {
                std::ptr::copy_nonoverlapping(data.as_ptr(), p as *mut u16, data.len());
                GlobalUnlock(h);
            }
            ok = SetClipboardData(CF_UNICODETEXT, h as _) != 0;
        }
        CloseClipboard();
        ok
    }
}

fn msgbox(hwnd: isize, text: &str, warning: bool) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{MB_ICONINFORMATION, MB_ICONWARNING, MB_OK, MessageBoxW};
    unsafe {
        MessageBoxW(
            hwnd,
            w(text).as_ptr(),
            w("rust_model_proxy").as_ptr(),
            MB_OK | if warning { MB_ICONWARNING } else { MB_ICONINFORMATION },
        );
    }
}

fn do_copy(hwnd: isize) {
    if copy_to_clipboard(hwnd, &proxy_url()) {
        msgbox(hwnd, "API 地址已复制到剪贴板", false);
    }
}

fn toggle_autostart(hwnd: isize) {
    let enable = !autostart_enabled();
    let ok = set_autostart(enable);
    let chk = CTRL_CHK_AUTO.load(Ordering::Relaxed);
    if chk != 0 {
        unsafe { send_msg(chk, BM_SETCHECK, if enable && ok { BST_CHECKED as usize } else { BST_UNCHECKED as usize }, 0) };
    }
    let text = if ok && enable {
        "已开启开机自启动"
    } else if ok {
        "已关闭开机自启动"
    } else {
        "设置失败（注册表写入被拒绝）"
    };
    msgbox(hwnd, text, false);
}

fn save_port(hwnd: isize) {
    use windows_sys::Win32::UI::WindowsAndMessaging::GetWindowTextW;
    let edit = CTRL_EDIT_PORT.load(Ordering::Relaxed);
    if edit == 0 {
        return;
    }
    unsafe {
        let mut buf = [0u16; 16];
        let n = GetWindowTextW(edit, buf.as_mut_ptr(), 16).max(0) as usize;
        let s = String::from_utf16_lossy(&buf[..n.min(buf.len())]);
        match s.trim().parse::<u16>() {
            Ok(p) if p > 0 => {
                let ok = reg_write(SETTINGS_KEY, "Port", &p.to_string());
                let text = if ok {
                    format!("端口已保存为 {}\n重启程序后生效", p)
                } else {
                    "保存失败".to_string()
                };
                msgbox(hwnd, &text, false);
            }
            _ => msgbox(hwnd, "端口无效（1-65535）", true),
        }
    }
}

// ---------- 托盘 ----------

fn tray_data(hwnd: isize, icon: isize) -> windows_sys::Win32::UI::Shell::NOTIFYICONDATAW {
    let mut nid: windows_sys::Win32::UI::Shell::NOTIFYICONDATAW = unsafe { std::mem::zeroed() };
    nid.cbSize = std::mem::size_of::<windows_sys::Win32::UI::Shell::NOTIFYICONDATAW>() as u32;
    nid.hWnd = hwnd;
    nid.uID = 1;
    nid.uFlags = windows_sys::Win32::UI::Shell::NIF_MESSAGE
        | windows_sys::Win32::UI::Shell::NIF_ICON
        | windows_sys::Win32::UI::Shell::NIF_TIP;
    nid.uCallbackMessage = WM_TRAYICON;
    nid.hIcon = icon;
    let tip = "rust_model_proxy 已启动";
    let tip_w: Vec<u16> = tip.encode_utf16().collect();
    let n = tip_w.len().min(nid.szTip.len() - 1);
    nid.szTip[..n].copy_from_slice(&tip_w[..n]);
    nid
}

fn show_tray_menu(hwnd: isize) {
    use windows_sys::Win32::Foundation::POINT;
    use windows_sys::Win32::UI::Shell::{Shell_NotifyIconW, NIM_DELETE};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        AppendMenuW, CreatePopupMenu, DestroyMenu, DestroyWindow, GetCursorPos, PostMessageW,
        PostQuitMessage, SetForegroundWindow, TrackPopupMenu, WM_NULL, SW_SHOW,
    };
    unsafe {
        let menu = CreatePopupMenu();
        AppendMenuW(menu, MF_STRING, MENU_SETTINGS as usize, w("打开设置").as_ptr());
        AppendMenuW(menu, MF_STRING, MENU_COPY as usize, w("复制 URL").as_ptr());
        AppendMenuW(menu, MF_SEPARATOR, 0, std::ptr::null());
        AppendMenuW(
            menu,
            MF_STRING | if autostart_enabled() { MF_CHECKED } else { 0 },
            MENU_AUTOSTART as usize,
            w("开机自启动").as_ptr(),
        );
        AppendMenuW(menu, MF_SEPARATOR, 0, std::ptr::null());
        AppendMenuW(menu, MF_STRING, MENU_EXIT as usize, w("退出").as_ptr());

        SetForegroundWindow(hwnd);
        let mut pt = POINT { x: 0, y: 0 };
        GetCursorPos(&mut pt);
        let cmd = TrackPopupMenu(
            menu,
            TPM_RETURNCMD | TPM_LEFTALIGN | TPM_BOTTOMALIGN,
            pt.x,
            pt.y,
            0,
            hwnd,
            std::ptr::null(),
        );
        DestroyMenu(menu);
        PostMessageW(hwnd, WM_NULL, 0, 0);

        match cmd {
            MENU_SETTINGS => {
                let sw = SETTINGS_HWND.load(Ordering::Relaxed);
                if sw != 0 {
                    windows_sys::Win32::UI::WindowsAndMessaging::ShowWindow(sw, SW_SHOW);
                    SetForegroundWindow(sw);
                }
            }
            MENU_COPY => do_copy(hwnd),
            MENU_AUTOSTART => toggle_autostart(hwnd),
            MENU_EXIT => {
                Shell_NotifyIconW(NIM_DELETE, &tray_data(hwnd, 0));
                PostQuitMessage(0);
                DestroyWindow(hwnd);
            }
            _ => {}
        }
    }
}

// ---------- 设置窗口 ----------

fn create_controls(hwnd: isize, hinstance: isize) {
    use windows_sys::Win32::Graphics::Gdi::CreateFontW;
    use windows_sys::Win32::UI::WindowsAndMessaging::{CreateWindowExW, WS_BORDER, WS_CHILD, WS_TABSTOP, WS_VISIBLE};
    const BS_AUTOCHECKBOX: u32 = 3; // button style
    const ES_NUMBER: u32 = 0x2000;

    unsafe {
        // 控件字体：微软雅黑 9pt
        let font = CreateFontW(
            -13, 0, 0, 0, 400, 0, 0, 0, 1, // DEFAULT_CHARSET
            0, 0, 5, // CLEARTYPE_QUALITY
            0,
            w("Microsoft YaHei UI").as_ptr(),
        );

        let st = WS_CHILD | WS_VISIBLE;
        let btn = st | WS_TABSTOP;

        let mk = |class: &[u16], text: &[u16], style: u32, x: i32, y: i32, w_: i32, h: i32, id: i32| -> isize {
            CreateWindowExW(
                0,
                class.as_ptr(),
                text.as_ptr(),
                style,
                x,
                y,
                w_,
                h,
                hwnd,
                id as _,
                hinstance,
                std::ptr::null(),
            )
        };

        let url = proxy_url();
        let url_static = mk(w("STATIC").as_slice(), w(&url).as_slice(), st, 14, 14, 300, 20, 2001);
        let btn_copy = mk(w("BUTTON").as_slice(), w("复制 API 地址").as_slice(), btn, 14, 40, 140, 26, ID_BTN_COPY as i32);
        let chk_auto = mk(
            w("BUTTON").as_slice(),
            w("开机自启动（登录后自动运行）").as_slice(),
            st | BS_AUTOCHECKBOX | WS_TABSTOP,
            14,
            76,
            240,
            20,
            ID_CHK_AUTO as i32,
        );
        let lbl_port = mk(w("STATIC").as_slice(), w("监听端口").as_slice(), st, 14, 112, 60, 20, 0);
        let edit_port = mk(
            w("EDIT").as_slice(),
            w(&PORT.load(Ordering::Relaxed).to_string()).as_slice(),
            st | WS_BORDER | ES_NUMBER | WS_TABSTOP,
            76,
            110,
            80,
            22,
            ID_EDIT_PORT as i32,
        );
        let btn_save = mk(w("BUTTON").as_slice(), w("保存端口").as_slice(), btn, 166, 108, 80, 26, ID_BTN_SAVE as i32);
        let _hint = mk(w("STATIC").as_slice(), w("端口修改后重启程序生效").as_slice(), st, 14, 144, 200, 18, 0);

        for c in [url_static, btn_copy, chk_auto, lbl_port, edit_port, btn_save] {
            send_msg(c, WM_SETFONT, font as usize, 1);
        }

        // 勾选框初始状态
        send_msg(chk_auto, BM_SETCHECK, if autostart_enabled() { BST_CHECKED as usize } else { BST_UNCHECKED as usize }, 0);

        CTRL_CHK_AUTO.store(chk_auto, Ordering::Relaxed);
        CTRL_EDIT_PORT.store(edit_port, Ordering::Relaxed);
    }
}

unsafe extern "system" fn wndproc(
    hwnd: windows_sys::Win32::Foundation::HWND,
    msg: u32,
    wparam: windows_sys::Win32::Foundation::WPARAM,
    lparam: windows_sys::Win32::Foundation::LPARAM,
) -> windows_sys::Win32::Foundation::LRESULT {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        DefWindowProcW, PostQuitMessage, ShowWindow, SW_HIDE, WM_CLOSE, WM_COMMAND, WM_CREATE,
        WM_DESTROY,
    };
    unsafe {
        let hwnd_i = hwnd;
        let settings = SETTINGS_HWND.load(Ordering::Relaxed);

        match msg {
            // 托盘图标消息（左键/右键都弹出菜单）
            WM_TRAYICON => {
                let lp = lparam as u32;
                if lp == WM_LBUTTONUP || lp == WM_RBUTTONUP {
                    show_tray_menu(hwnd_i);
                }
                0
            }
            WM_COMMAND => {
                let id = (wparam & 0xFFFF) as usize;
                match id {
                    ID_BTN_COPY => do_copy(hwnd_i),
                    ID_CHK_AUTO => {
                        let checked = send_msg(CTRL_CHK_AUTO.load(Ordering::Relaxed), BM_GETCHECK, 0, 0) == BST_CHECKED;
                        let _ = set_autostart(checked);
                    }
                    ID_BTN_SAVE => save_port(hwnd_i),
                    _ => {}
                }
                0
            }
            WM_CREATE => {
                if settings == 0 {
                    SETTINGS_HWND.store(hwnd_i, Ordering::Relaxed);
                    let hinstance = windows_sys::Win32::UI::WindowsAndMessaging::GetWindowLongPtrW(hwnd, GWLP_HINSTANCE);
                    create_controls(hwnd_i, hinstance);
                }
                0
            }
            WM_CLOSE => {
                if hwnd_i == settings && settings != 0 {
                    // 设置窗口点关闭：隐藏而不是退出
                    ShowWindow(hwnd, SW_HIDE);
                    0
                } else {
                    PostQuitMessage(0);
                    0
                }
            }
            WM_DESTROY => {
                PostQuitMessage(0);
                0
            }
            _ => DefWindowProcW(hwnd, msg, wparam, lparam),
        }
    }
}

// ---------- 入口 ----------

pub fn ui_main() {
    use windows_sys::Win32::Graphics::Gdi::{GetStockObject, GRAY_BRUSH};
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::UI::Shell::{Shell_NotifyIconW, NIM_ADD};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DispatchMessageW, GetMessageW, LoadIconW, LoadImageW, RegisterClassW,
        TranslateMessage, CW_USEDEFAULT, IDI_APPLICATION, MSG, WNDCLASSW,
        WS_CAPTION, WS_MINIMIZEBOX, WS_OVERLAPPED, WS_OVERLAPPEDWINDOW, WS_SYSMENU,
    };

    unsafe {
        let hinstance = GetModuleHandleW(std::ptr::null());

        // 托盘图标：优先用 exe 同目录的 app.ico
        let icon_path = exe_dir().join("app.ico");
        let icon_w = w(icon_path.to_string_lossy().as_ref());
        let icon = LoadImageW(0, icon_w.as_ptr(), IMAGE_ICON, 16, 16, LR_LOADFROMFILE);
        let icon = if icon == 0 { LoadIconW(0, IDI_APPLICATION) } else { icon };

        // 托盘宿主窗口（隐藏）
        let cls_tray = w("rust_model_proxy_tray");
        let mut wc: WNDCLASSW = std::mem::zeroed();
        wc.lpfnWndProc = Some(wndproc);
        wc.hInstance = hinstance;
        wc.hIcon = icon;
        wc.hCursor = 0;
        wc.lpszClassName = cls_tray.as_ptr();
        wc.hbrBackground = GetStockObject(GRAY_BRUSH);
        RegisterClassW(&wc);
        let main_hwnd = CreateWindowExW(
            0,
            cls_tray.as_ptr(),
            w("rust_model_proxy").as_ptr(),
            WS_OVERLAPPEDWINDOW,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            10,
            10,
            0,
            0 as _,
            hinstance,
            std::ptr::null(),
        );

        // 设置窗口
        let cls_ui = w("rust_model_proxy_ui");
        let mut wc2: WNDCLASSW = std::mem::zeroed();
        wc2.lpfnWndProc = Some(wndproc);
        wc2.hInstance = hinstance;
        wc2.hIcon = icon;
        wc2.hCursor = 0;
        wc2.lpszClassName = cls_ui.as_ptr();
        wc2.hbrBackground = GetStockObject(GRAY_BRUSH);
        RegisterClassW(&wc2);
        CreateWindowExW(
            0,
            cls_ui.as_ptr(),
            w("代理设置").as_ptr(),
            WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            340,
            210,
            main_hwnd,
            0 as _,
            hinstance,
            std::ptr::null(),
        );

        // 注册托盘图标
        let mut nid = tray_data(main_hwnd, icon);
        Shell_NotifyIconW(NIM_ADD, &mut nid);

        // 消息循环
        let mut msg: MSG = std::mem::zeroed();
        while GetMessageW(&mut msg, 0, 0, 0) > 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}
