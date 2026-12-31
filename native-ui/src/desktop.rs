use super::*;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::atomic::{AtomicBool, Ordering};

#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
enum TrayAction {
    Show,
    Hide,
    Quit,
}

pub(super) struct State {
    inited: bool,
    tray: Option<platform::TrayHandle>,
    close_to_tray_armed: Arc<AtomicBool>,
    autostart: bool,
    clip_watch: bool,
    clip_ticks: u8,
    last_clip_hash: Option<u64>,
    clip_suggestion: Option<String>,
    status_msg: String,
}

impl State {
    pub(super) fn new(_w: &mut Window, _cx: &mut Context<MainView>) -> Self {
        Self {
            inited: false,
            tray: None,
            close_to_tray_armed: Arc::new(AtomicBool::new(false)),
            autostart: false,
            clip_watch: false,
            clip_ticks: 0,
            last_clip_hash: None,
            clip_suggestion: None,
            status_msg: String::new(),
        }
    }
}

impl MainView {
    pub(super) fn desktop_init(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.desktop.inited {
            return;
        }
        self.desktop.inited = true;
        self.desktop.autostart = platform::read_autostart().unwrap_or(false);
        let armed = Arc::clone(&self.desktop.close_to_tray_armed);
        w.on_window_should_close(cx, move |w: &mut Window, _cx: &mut App| -> bool {
            !(armed.load(Ordering::Acquire) && platform::hide_window(w))
        });
    }

    pub(super) fn desktop_tick(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if let Some(action) = self.desktop.tray.as_ref().and_then(platform::poll_tray) {
            match action {
                TrayAction::Show => {
                    if platform::show_window(w) {
                        self.desktop.status_msg = "已从系统托盘恢复窗口".into();
                        cx.notify();
                    }
                }
                TrayAction::Hide => {
                    if platform::hide_window(w) {
                        self.desktop.status_msg = "窗口已隐藏至系统托盘".into();
                        cx.notify();
                    }
                }
                TrayAction::Quit => {
                    self.desktop
                        .close_to_tray_armed
                        .store(false, Ordering::Release);
                    self.desktop.tray = None;
                    cx.quit();
                    return;
                }
            }
        }
        if self.desktop.clip_watch {
            if self.desktop.clip_ticks == 0 {
                self.poll_clipboard(cx, false);
            }
            self.desktop.clip_ticks = (self.desktop.clip_ticks + 1) % 5;
        }
    }

    pub(super) fn sys_panel(&self, cx: &mut Context<Self>) -> Div {
        let p = Palette::of(self.dark);
        let d = &self.desktop;
        let tray_on = d.tray.is_some();
        let close_hide = tray_on && d.close_to_tray_armed.load(Ordering::Acquire);

        let mut card = panel(&p)
            .child(
                div()
                    .text_sm()
                    .font_semibold()
                    .text_color(rgb(p.fg))
                    .child("桌面集成（可选）"),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(rgb(p.muted))
                    .child("所有桌面能力均需手动启用；不会擅自修改系统配置或自动开始下载。"),
            );

        if platform::SUPPORTED {
            let mut tray_row = line()
                .gap_4()
                .child(
                    Switch::new("desktop-tray-switch")
                        .label("系统托盘")
                        .checked(tray_on)
                        .on_change(cx.listener(|s, _, _, cx| {
                            s.toggle_tray();
                            cx.notify();
                        })),
                )
                .child(
                    Switch::new("desktop-close-tray-switch")
                        .label("关闭时隐藏到托盘")
                        .checked(close_hide)
                        .on_change(cx.listener(|s, _, _, cx| {
                            s.toggle_close_to_tray();
                            cx.notify();
                        })),
                );
            if tray_on {
                tray_row = tray_row.child(
                    btn(
                        "desktop-hide-now",
                        "立即隐藏到托盘",
                        false,
                        self.dark,
                        cx,
                        |s, w, _cx| s.hide_to_tray(w),
                    )
                    .small(),
                );
            }
            card = card.child(tray_row).child(
                line()
                    .gap_4()
                    .child(
                        Switch::new("desktop-autostart-switch")
                            .label("开机自启")
                            .checked(d.autostart)
                            .on_change(cx.listener(|s, _, _, cx| {
                                s.toggle_autostart();
                                cx.notify();
                            })),
                    )
                    .child(
                        div()
                            .font_family(MONO_FONT)
                            .text_size(px(11.5))
                            .text_color(rgb(p.muted))
                            .child("HKCU\\...\\Run (AnythingGPUIpreview)"),
                    ),
            );
        } else {
            card = card.child(
                div()
                    .text_xs()
                    .text_color(rgb(p.muted))
                    .child("系统托盘与开机自启仅在 Windows 平台可用，当前平台已自动降级。"),
            );
        }

        card = card.child(
            line()
                .gap_4()
                .child(
                    Switch::new("desktop-clip-watch-switch")
                        .label("剪贴板链接建议")
                        .checked(d.clip_watch)
                        .on_change(cx.listener(|s, _, _, cx| {
                            s.toggle_clip_watch(cx);
                            cx.notify();
                        })),
                )
                .child(
                    Switch::new("desktop-popup-progress-switch")
                        .label("独立进度弹窗")
                        .checked(self.popups.auto_progress)
                        .on_change(cx.listener(|s, checked: &bool, _, cx| {
                            s.popups.auto_progress = *checked;
                            let on = *checked;
                            s.save_setting_kv(
                                "gpui_popup_progress",
                                if on { "on" } else { "off" }.to_string(),
                            );
                            s.desktop.status_msg = if on {
                                "已开启独立进度弹窗（已自动保存）".into()
                            } else {
                                "已关闭自动弹出独立进度窗（已自动保存）".into()
                            };
                            cx.notify();
                        })),
                )
                .child(
                    btn(
                        "desktop-clip-scan",
                        "检测剪贴板",
                        false,
                        self.dark,
                        cx,
                        |s, _w, cx| s.poll_clipboard(cx, true),
                    )
                    .icon(LucideIcon::Search)
                    .small(),
                ),
        );

        if let Some(url) = &d.clip_suggestion {
            card = card.child(
                div()
                    .p_2()
                    .rounded_md()
                    .bg(rgb(p.header))
                    .border_1()
                    .border_color(rgb(p.border))
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(
                        div()
                            .text_xs()
                            .text_color(rgb(p.fg))
                            .child(format!("检测到链接：{}", clip_preview(url))),
                    )
                    .child(
                        line()
                            .child(btn(
                                "desktop-clip-fill",
                                "填入新建草稿",
                                true,
                                self.dark,
                                cx,
                                |s, w, cx| s.fill_clip_draft(w, cx),
                            ))
                            .child(btn(
                                "desktop-clip-dismiss",
                                "忽略",
                                false,
                                self.dark,
                                cx,
                                |s, _w, _cx| {
                                    s.desktop.clip_suggestion = None;
                                    s.desktop.status_msg = "已忽略当前剪贴板链接".into();
                                },
                            )),
                    ),
            );
        }

        if !d.status_msg.is_empty() {
            card = card.child(
                div()
                    .text_xs()
                    .text_color(rgb(p.muted))
                    .child(d.status_msg.clone()),
            );
        }
        card
    }

    pub(super) fn apply_persisted_desktop(&mut self, tray: bool, close_to_tray: bool) {
        if (tray || close_to_tray) && self.desktop.tray.is_none() {
            if let Ok(handle) = platform::create_tray() {
                self.desktop.tray = Some(handle);
            } else {
                self.desktop
                    .close_to_tray_armed
                    .store(false, Ordering::Release);
                return;
            }
        }
        self.desktop.close_to_tray_armed.store(
            close_to_tray && self.desktop.tray.is_some(),
            Ordering::Release,
        );
    }

    fn toggle_tray(&mut self) {
        if self.desktop.tray.is_some() {
            self.desktop
                .close_to_tray_armed
                .store(false, Ordering::Release);
            self.desktop.tray = None;
            self.save_setting_kv("gpui_tray", "off".into());
            self.save_setting_kv("gpui_close_to_tray", "off".into());
            self.desktop.status_msg = "已关闭系统托盘（已自动保存）".into();
        } else {
            match platform::create_tray() {
                Ok(tray) => {
                    self.desktop.tray = Some(tray);
                    self.save_setting_kv("gpui_tray", "on".into());
                    self.desktop.status_msg = "已启用系统托盘（已自动保存）".into();
                }
                Err(err) => {
                    self.desktop
                        .close_to_tray_armed
                        .store(false, Ordering::Release);
                    self.desktop.status_msg = err;
                }
            }
        }
        self.notice = self.desktop.status_msg.clone();
    }

    fn toggle_close_to_tray(&mut self) {
        if self.desktop.close_to_tray_armed.load(Ordering::Acquire) {
            self.desktop
                .close_to_tray_armed
                .store(false, Ordering::Release);
            self.save_setting_kv("gpui_close_to_tray", "off".into());
            self.desktop.status_msg = "已关闭“关闭窗口时隐藏到托盘”（已自动保存）".into();
            self.notice = self.desktop.status_msg.clone();
            return;
        }
        if self.desktop.tray.is_none() {
            match platform::create_tray() {
                Ok(tray) => {
                    self.desktop.tray = Some(tray);
                    self.save_setting_kv("gpui_tray", "on".into());
                }
                Err(err) => {
                    self.desktop.status_msg = err;
                    self.notice = self.desktop.status_msg.clone();
                    return;
                }
            }
        }
        self.desktop
            .close_to_tray_armed
            .store(true, Ordering::Release);
        self.save_setting_kv("gpui_close_to_tray", "on".into());
        self.desktop.status_msg = "已开启：关闭窗口时将隐藏到系统托盘（已自动保存）".into();
        self.notice = self.desktop.status_msg.clone();
    }

    fn hide_to_tray(&mut self, w: &Window) {
        self.desktop.status_msg = if self.desktop.tray.is_none() {
            "请先启用系统托盘".into()
        } else if platform::hide_window(w) {
            "窗口已隐藏至系统托盘".into()
        } else {
            "当前窗口句柄无效，无法隐藏".into()
        };
        self.notice = self.desktop.status_msg.clone();
    }

    fn toggle_autostart(&mut self) {
        let next = !self.desktop.autostart;
        match platform::set_autostart(next) {
            Ok(()) => {
                self.desktop.autostart = next;
                self.desktop.status_msg = if next {
                    "已开启当前用户开机自启".into()
                } else {
                    "已关闭开机自启".into()
                };
            }
            Err(err) => self.desktop.status_msg = err,
        }
        self.notice = self.desktop.status_msg.clone();
    }

    fn toggle_clip_watch(&mut self, cx: &mut Context<Self>) {
        self.desktop.clip_watch = !self.desktop.clip_watch;
        self.desktop.clip_ticks = 0;
        if self.desktop.clip_watch {
            self.desktop.last_clip_hash = None;
            self.desktop.status_msg = "已开启剪贴板链接建议（仅提示，不自动下载）".into();
            self.poll_clipboard(cx, false);
        } else {
            self.desktop.status_msg = "已关闭剪贴板链接建议".into();
        }
        self.notice = self.desktop.status_msg.clone();
    }

    fn poll_clipboard(&mut self, cx: &mut Context<Self>, manual: bool) {
        let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) else {
            if manual {
                self.desktop.status_msg = "剪贴板为空或不含文本".into();
                cx.notify();
            }
            return;
        };
        let hash = clip_hash(&text);
        if !manual && self.desktop.last_clip_hash == Some(hash) {
            return;
        }
        self.desktop.last_clip_hash = Some(hash);
        if let Some(url) = extract_url(&text) {
            self.desktop.clip_suggestion = Some(url);
            self.desktop.status_msg = "检测到有效链接，可点击“填入新建草稿”".into();
            cx.notify();
        } else if manual {
            self.desktop.status_msg = "剪贴板中未检测到有效的 HTTP/HTTPS 链接".into();
            cx.notify();
        }
    }

    fn fill_clip_draft(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(url) = self.desktop.clip_suggestion.take() else {
            return;
        };
        self.link.update(cx, |i, cx| i.set_value(url, w, cx));
        self.go(1);
        self.desktop.status_msg = "已将链接填入新建任务草稿（未自动下载）".into();
        self.notice = self.desktop.status_msg.clone();
    }
}

fn clip_hash(text: &str) -> u64 {
    let mut h = DefaultHasher::new();
    text.hash(&mut h);
    h.finish()
}

fn extract_url(raw: &str) -> Option<String> {
    let s = raw.trim();
    if s.is_empty() || s.len() > 2048 || s.chars().any(char::is_whitespace) {
        return None;
    }
    let parsed = url::Url::parse(s).ok()?;
    (matches!(parsed.scheme(), "http" | "https") && parsed.has_host()).then(|| parsed.into())
}

fn clip_preview(raw: &str) -> String {
    let safe = url::Url::parse(raw).map_or_else(
        |_| raw.to_string(),
        |mut u| {
            if u.password().is_some() {
                let _ = u.set_password(Some("***"));
            }
            u.into()
        },
    );
    let mut chars = safe.chars();
    let head: String = chars.by_ref().take(72).collect();
    if chars.next().is_some() {
        format!("{head}…")
    } else {
        head
    }
}

pub(super) fn show_window_raw(w: &Window) -> bool {
    platform::show_window(w)
}

pub(super) fn is_window_hidden(w: &Window) -> bool {
    platform::is_window_hidden(w)
}

pub(super) fn pick_folder_blocking(initial: &str) -> Option<String> {
    platform::pick_folder_blocking(initial)
}

pub(super) fn pick_exe_blocking(title: &str, initial: &str) -> Option<String> {
    platform::pick_exe_blocking(title, initial)
}

pub(super) fn pick_json_open_blocking() -> Option<PathBuf> {
    platform::pick_json_open_blocking()
}

pub(super) fn pick_json_save_blocking() -> Option<PathBuf> {
    platform::pick_json_save_blocking()
}

#[cfg(target_os = "windows")]
mod platform {
    use super::{Path, PathBuf, TrayAction, Window};
    use core::ffi::c_void;
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use tray_icon::menu::{Menu, MenuEvent, MenuId, MenuItem, PredefinedMenuItem};
    use tray_icon::{
        Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        IsIconic, IsWindow, IsWindowVisible, SW_HIDE, SW_RESTORE, SW_SHOW, SetForegroundWindow,
        ShowWindow,
    };
    use winreg::RegKey;
    use winreg::enums::{HKEY_CURRENT_USER, KEY_READ, KEY_SET_VALUE};

    const ICON_PNG: &[u8] = include_bytes!("../../src-tauri/icons/32x32.png");
    const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
    const RUN_VAL: &str = "AnythingGPUIpreview";
    pub const SUPPORTED: bool = true;

    pub struct TrayHandle {
        _tray: TrayIcon,
        show_id: MenuId,
        hide_id: MenuId,
        quit_id: MenuId,
    }

    pub fn create_tray() -> Result<TrayHandle, String> {
        let rgba = image::load_from_memory_with_format(ICON_PNG, image::ImageFormat::Png)
            .map_err(|_| "托盘图标解码失败".to_string())?
            .into_rgba8();
        let (w, h) = rgba.dimensions();
        let icon =
            Icon::from_rgba(rgba.into_raw(), w, h).map_err(|_| "托盘图标初始化失败".to_string())?;
        let menu = Menu::new();
        let show = MenuItem::new("显示窗口", true, None);
        let hide = MenuItem::new("隐藏到托盘", true, None);
        let quit = MenuItem::new("退出程序", true, None);
        let (show_id, hide_id, quit_id) = (show.id().clone(), hide.id().clone(), quit.id().clone());
        menu.append(&show)
            .and_then(|()| menu.append(&hide))
            .and_then(|()| menu.append(&PredefinedMenuItem::separator()))
            .and_then(|()| menu.append(&quit))
            .map_err(|_| "托盘菜单创建失败".to_string())?;
        let tray = TrayIconBuilder::new()
            .with_menu(Box::new(menu))
            .with_tooltip("Anything 下载器")
            .with_icon(icon)
            .build()
            .map_err(|_| "系统托盘创建失败".to_string())?;
        Ok(TrayHandle {
            _tray: tray,
            show_id,
            hide_id,
            quit_id,
        })
    }

    pub fn poll_tray(tray: &TrayHandle) -> Option<TrayAction> {
        let mut act = None;
        while let Ok(ev) = MenuEvent::receiver().try_recv() {
            if ev.id() == &tray.quit_id {
                return Some(TrayAction::Quit);
            }
            if ev.id() == &tray.show_id {
                act = Some(TrayAction::Show);
            } else if ev.id() == &tray.hide_id {
                act = Some(TrayAction::Hide);
            }
        }
        while let Ok(ev) = TrayIconEvent::receiver().try_recv() {
            if matches!(
                ev,
                TrayIconEvent::Click {
                    button: MouseButton::Left,
                    button_state: MouseButtonState::Up,
                    ..
                } | TrayIconEvent::DoubleClick {
                    button: MouseButton::Left,
                    ..
                }
            ) {
                act = Some(TrayAction::Show);
            }
        }
        act
    }

    fn live_hwnd(w: &Window) -> Option<*mut c_void> {
        let handle = HasWindowHandle::window_handle(w).ok()?;
        match handle.as_raw() {
            RawWindowHandle::Win32(h) => {
                let hwnd = h.hwnd.get() as *mut c_void;
                // SAFETY: IsWindow checks whether the HWND refers to an existing live window.
                (unsafe { IsWindow(hwnd) } != 0).then_some(hwnd)
            }
            _ => None,
        }
    }

    pub fn hide_window(w: &Window) -> bool {
        let Some(hwnd) = live_hwnd(w) else {
            return false;
        };
        // SAFETY: hwnd was verified live via IsWindow on the UI thread.
        unsafe { ShowWindow(hwnd, SW_HIDE) };
        true
    }

    pub fn show_window(w: &Window) -> bool {
        let Some(hwnd) = live_hwnd(w) else {
            return false;
        };
        // SAFETY: hwnd was verified live via IsWindow on the UI thread.
        unsafe {
            ShowWindow(
                hwnd,
                if IsIconic(hwnd) != 0 {
                    SW_RESTORE
                } else {
                    SW_SHOW
                },
            );
            SetForegroundWindow(hwnd);
        }
        true
    }

    pub fn is_window_hidden(w: &Window) -> bool {
        let Some(hwnd) = live_hwnd(w) else {
            return false;
        };
        // SAFETY: hwnd was verified live via IsWindow on the UI thread.
        unsafe { IsIconic(hwnd) != 0 || IsWindowVisible(hwnd) == 0 }
    }

    pub fn pick_folder_blocking(initial: &str) -> Option<String> {
        let mut dialog = rfd::FileDialog::new().set_title("选择保存目录");
        let trimmed = initial.trim();
        if !trimmed.is_empty() && Path::new(trimmed).is_dir() {
            dialog = dialog.set_directory(trimmed);
        }
        dialog.pick_folder().map(|p| p.display().to_string())
    }

    pub fn pick_exe_blocking(title: &str, initial: &str) -> Option<String> {
        let mut dialog = rfd::FileDialog::new()
            .set_title(title)
            .add_filter("可执行文件", &["exe", "cmd", "bat"]);
        let trimmed = initial.trim();
        if let Some(parent) = Path::new(trimmed).parent().filter(|p| p.is_dir()) {
            dialog = dialog.set_directory(parent);
        }
        dialog.pick_file().map(|p| p.display().to_string())
    }

    pub fn pick_json_open_blocking() -> Option<PathBuf> {
        rfd::FileDialog::new()
            .set_title("导入任务 JSON")
            .add_filter("JSON 文件", &["json"])
            .pick_file()
    }

    pub fn pick_json_save_blocking() -> Option<PathBuf> {
        rfd::FileDialog::new()
            .set_title("导出任务 JSON")
            .set_file_name("anything-tasks.json")
            .add_filter("JSON 文件", &["json"])
            .save_file()
    }

    pub fn read_autostart() -> Result<bool, String> {
        let hkcu = RegKey::predef(HKEY_CURRENT_USER);
        let key = match hkcu.open_subkey_with_flags(RUN_KEY, KEY_READ) {
            Ok(k) => k,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(false),
            Err(e) => return Err(format!("读取开机自启状态失败 ({:?})", e.kind())),
        };
        match key.get_value::<String, _>(RUN_VAL) {
            Ok(v) => Ok(!v.trim().is_empty()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
            Err(e) => Err(format!("读取开机自启项失败 ({:?})", e.kind())),
        }
    }

    pub fn set_autostart(enable: bool) -> Result<(), String> {
        let hkcu = RegKey::predef(HKEY_CURRENT_USER);
        if enable {
            let exe = std::env::current_exe()
                .map_err(|e| format!("获取程序路径失败 ({:?})", e.kind()))?;
            let (key, _) = hkcu
                .create_subkey_with_flags(RUN_KEY, KEY_SET_VALUE)
                .map_err(|e| format!("打开注册表启动项失败 ({:?})", e.kind()))?;
            key.set_value(RUN_VAL, &format!("\"{}\"", exe.display()))
                .map_err(|e| format!("写入开机自启失败 ({:?})", e.kind()))
        } else {
            let key = match hkcu.open_subkey_with_flags(RUN_KEY, KEY_SET_VALUE) {
                Ok(k) => k,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
                Err(e) => return Err(format!("打开注册表启动项失败 ({:?})", e.kind())),
            };
            match key.delete_value(RUN_VAL) {
                Ok(()) => Ok(()),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
                Err(e) => Err(format!("移除开机自启失败 ({:?})", e.kind())),
            }
        }
    }
}

#[cfg(not(target_os = "windows"))]
mod platform {
    use super::{PathBuf, TrayAction, Window};
    pub const SUPPORTED: bool = false;
    pub struct TrayHandle;
    pub fn create_tray() -> Result<TrayHandle, String> {
        Err("当前平台不支持系统托盘".into())
    }
    pub fn poll_tray(_: &TrayHandle) -> Option<TrayAction> {
        None
    }
    pub fn hide_window(_: &Window) -> bool {
        false
    }
    pub fn show_window(_: &Window) -> bool {
        false
    }
    pub fn is_window_hidden(_: &Window) -> bool {
        false
    }
    pub fn pick_folder_blocking(_: &str) -> Option<String> {
        None
    }
    pub fn pick_exe_blocking(_: &str, _: &str) -> Option<String> {
        None
    }
    pub fn pick_json_open_blocking() -> Option<PathBuf> {
        None
    }
    pub fn pick_json_save_blocking() -> Option<PathBuf> {
        None
    }
    pub fn read_autostart() -> Result<bool, String> {
        Ok(false)
    }
    pub fn set_autostart(_: bool) -> Result<(), String> {
        Err("当前平台不支持开机自启".into())
    }
}

#[cfg(test)]
mod tests {
    use super::{clip_preview, extract_url};

    #[test]
    fn extract_url_filters_invalid_inputs() {
        assert_eq!(
            extract_url("  https://example.com/file.zip  ").as_deref(),
            Some("https://example.com/file.zip")
        );
        assert!(extract_url("").is_none());
        assert!(extract_url("https://example.com/a b").is_none());
        assert!(extract_url("file:///C:/secret.txt").is_none());
        assert!(extract_url(&format!("https://example.com/{}", "a".repeat(2050))).is_none());
    }

    #[test]
    fn clip_preview_redacts_password_and_truncates() {
        let redacted = clip_preview("https://alice:hunter2@example.com/file.bin");
        assert!(!redacted.contains("hunter2"));
        assert!(redacted.contains("***"));
        let long = format!("https://example.com/{}", "x".repeat(120));
        let preview = clip_preview(&long);
        assert!(preview.ends_with('…'));
        assert_eq!(preview.chars().count(), 73);
    }
}
