use super::*;
use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::atomic::{AtomicBool, Ordering};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PowerAction {
    Sleep,
    Shutdown,
}

impl PowerAction {
    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Sleep => "休眠电脑",
            Self::Shutdown => "关闭电脑",
        }
    }
}

pub(crate) fn power_command_spec(action: PowerAction) -> (&'static str, &'static [&'static str]) {
    #[cfg(target_os = "windows")]
    match action {
        PowerAction::Shutdown => ("shutdown", &["/s", "/t", "60"]),
        PowerAction::Sleep => ("rundll32.exe", &["powrprof.dll,SetSuspendState", "0,1,0"]),
    }
    #[cfg(target_os = "macos")]
    match action {
        PowerAction::Shutdown => (
            "osascript",
            &["-e", "tell app \"System Events\" to shut down"],
        ),
        PowerAction::Sleep => ("pmset", &["sleepnow"]),
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    match action {
        PowerAction::Shutdown => ("shutdown", &["-h", "+1"]),
        PowerAction::Sleep => ("systemctl", &["suspend"]),
    }
}

pub(crate) fn execute_power_action(action: PowerAction) -> Result<(), String> {
    if std::env::var_os("ANYTHING_GPUI_DRY_RUN_POWER").is_some() {
        return Ok(());
    }
    let (program, args) = power_command_spec(action);
    let mut cmd = std::process::Command::new(program);
    cmd.args(args);
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    cmd.spawn()
        .map(|_| ())
        .map_err(|e| format!("执行{}失败 ({:?})", action.label(), e.kind()))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TaskbarState {
    None,
    Indeterminate,
    Normal { done: u64, total: u64 },
    Paused { done: u64, total: u64 },
}

impl TaskbarState {
    fn bucket_eq(self, other: Self) -> bool {
        match (self, other) {
            (Self::None, Self::None) | (Self::Indeterminate, Self::Indeterminate) => true,
            (
                Self::Normal {
                    done: d1,
                    total: t1,
                },
                Self::Normal {
                    done: d2,
                    total: t2,
                },
            )
            | (
                Self::Paused {
                    done: d1,
                    total: t1,
                },
                Self::Paused {
                    done: d2,
                    total: t2,
                },
            ) => {
                let p1 = if t1 == 0 {
                    0
                } else {
                    (d1.min(t1) as u128 * 100 / t1 as u128) as u64
                };
                let p2 = if t2 == 0 {
                    0
                } else {
                    (d2.min(t2) as u128 * 100 / t2 as u128) as u64
                };
                p1 == p2
            }
            _ => false,
        }
    }
}

pub(crate) fn compute_taskbar_state(records: &[Record]) -> TaskbarState {
    let mut active = false;
    let mut active_done = 0u64;
    let mut active_total = 0u64;
    let mut all_sized = true;
    let mut paused_done = 0u64;
    let mut paused_total = 0u64;
    for r in records {
        if r.status == 1 {
            active = true;
            if let Some(t) = r.total.filter(|&v| v > 0) {
                active_done = active_done.saturating_add(r.downloaded.min(t));
                active_total = active_total.saturating_add(t);
            } else {
                all_sized = false;
            }
        } else if r.status == 3
            && let Some(t) = r.total.filter(|&v| v > 0)
            && r.downloaded > 0
        {
            paused_done = paused_done.saturating_add(r.downloaded.min(t));
            paused_total = paused_total.saturating_add(t);
        }
    }
    if active {
        if all_sized && active_total > 0 {
            TaskbarState::Normal {
                done: active_done,
                total: active_total,
            }
        } else {
            TaskbarState::Indeterminate
        }
    } else if paused_total > 0 {
        TaskbarState::Paused {
            done: paused_done,
            total: paused_total,
        }
    } else {
        TaskbarState::None
    }
}

#[cfg_attr(
    not(any(target_os = "windows", target_os = "macos", target_os = "linux", test)),
    allow(dead_code)
)]
pub(crate) fn reveal_target_path(dir: &str, filename: Option<&str>) -> Option<PathBuf> {
    let dir_path = Path::new(dir.trim());
    if !dir_path.is_absolute() {
        return None;
    }
    let name = filename?.trim();
    if name.is_empty() || name == "." || name == ".." {
        return None;
    }
    let rel = Path::new(name);
    let mut comps = rel.components();
    match (comps.next(), comps.next()) {
        (Some(std::path::Component::Normal(_)), None) => Some(dir_path.join(rel)),
        _ => None,
    }
}

#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
enum TrayAction {
    Show,
    Hide,
    Quit,
}

pub(super) struct State {
    inited: bool,
    tray: Option<platform::TrayHandle>,
    taskbar: platform::TaskbarHandle,
    balloon: platform::BalloonHandle,
    last_taskbar: TaskbarState,
    notify_enabled: bool,
    seen_statuses: HashMap<String, usize>,
    seeded_statuses: bool,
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
            taskbar: platform::TaskbarHandle::new(),
            balloon: platform::BalloonHandle::new(),
            last_taskbar: TaskbarState::None,
            notify_enabled: true,
            seen_statuses: HashMap::new(),
            seeded_statuses: false,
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

    pub(super) fn sys_panel(&self, cx: &mut Context<Self>) -> GroupBox {
        let fg = cx.theme().foreground;
        let muted = cx.theme().muted_foreground;
        let border = cx.theme().border;
        let surface = cx.theme().list_head;
        let d = &self.desktop;
        let tray_on = d.tray.is_some();
        let close_hide = tray_on && d.close_to_tray_armed.load(Ordering::Acquire);

        let mut card = panel(cx)
            .child(
                Label::new("桌面集成（可选）")
                    .text_sm()
                    .font_semibold()
                    .text_color(fg),
            )
            .child(
                Label::new("所有桌面能力均需手动启用；不会擅自修改系统配置或自动开始下载。")
                    .text_xs()
                    .text_color(muted),
            );

        if platform::TRAY_SUPPORTED {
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
                        cx,
                        |s, w, _cx| s.hide_to_tray(w),
                    )
                    .small(),
                );
            }
            card = card.child(tray_row);
        } else {
            card = card.child(
                Label::new("系统托盘仅在 Windows 平台可用，当前平台已自动降级。")
                    .text_xs()
                    .text_color(muted),
            );
        }

        if platform::AUTOSTART_SUPPORTED {
            card = card.child(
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
                        line()
                            .gap_2()
                            .child(Tag::secondary().xsmall().child("独立预览自启项"))
                            .child(Label::new("不影响正式版").text_xs().text_color(muted)),
                    ),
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
                    Switch::new("desktop-popup-completed-switch")
                        .label("独立完成弹窗")
                        .checked(self.popups.auto_completed)
                        .on_change(cx.listener(|s, checked: &bool, _, cx| {
                            s.popups.auto_completed = *checked;
                            let on = *checked;
                            s.save_setting_kv(
                                "gpui_popup_completed",
                                if on { "on" } else { "off" }.to_string(),
                            );
                            s.desktop.status_msg = if on {
                                "已开启独立完成弹窗（已自动保存）".into()
                            } else {
                                "已关闭自动弹出独立完成窗（已自动保存）".into()
                            };
                            cx.notify();
                        })),
                )
                .child(
                    Switch::new("desktop-notify-switch")
                        .label("下载完成通知")
                        .checked(d.notify_enabled)
                        .on_change(cx.listener(|s, checked: &bool, _, cx| {
                            let on = *checked;
                            s.desktop.notify_enabled = on;
                            s.save_setting_kv("gpui_notify", if on { "on" } else { "off" }.into());
                            s.desktop.status_msg = if on {
                                "已开启下载完成/失败通知（已自动保存）".into()
                            } else {
                                "已关闭下载完成/失败通知（已自动保存）".into()
                            };
                            cx.notify();
                        })),
                )
                .child(
                    btn(
                        "desktop-clip-scan",
                        "检测剪贴板",
                        false,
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
                    .bg(surface)
                    .border_1()
                    .border_color(border)
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(
                        Label::new(format!("检测到链接：{}", clip_preview(url)))
                            .text_xs()
                            .text_color(fg),
                    )
                    .child(
                        line()
                            .child(btn(
                                "desktop-clip-fill",
                                "填入新建草稿",
                                true,
                                cx,
                                |s, w, cx| s.fill_clip_draft(w, cx),
                            ))
                            .child(btn(
                                "desktop-clip-dismiss",
                                "忽略",
                                false,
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
            card = card.child(Label::new(d.status_msg.clone()).text_xs().text_color(muted));
        }
        card
    }

    pub(super) fn apply_persisted_desktop(
        &mut self,
        tray: bool,
        close_to_tray: bool,
        notify: bool,
    ) {
        self.desktop.notify_enabled = notify;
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

    pub(super) fn sync_task_feedback(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.service.is_none() {
            return;
        }
        let next_tb = compute_taskbar_state(&self.records);
        if !next_tb.bucket_eq(self.desktop.last_taskbar) {
            self.desktop.taskbar.apply(w, next_tb);
            self.desktop.last_taskbar = next_tb;
        }

        if !self.desktop.seeded_statuses {
            if !self.records.is_empty() {
                for r in &self.records {
                    self.desktop.seen_statuses.insert(r.id.clone(), r.status);
                }
                self.desktop.seeded_statuses = true;
            }
            return;
        }

        let hidden = platform::is_window_hidden(w);
        let mut events: Vec<(String, String, bool)> = Vec::new();
        for r in &self.records {
            let prev = self.desktop.seen_statuses.insert(r.id.clone(), r.status);
            if matches!(prev, Some(1 | 2)) {
                match r.status {
                    4 => events.push(("下载完成".into(), r.name.clone(), false)),
                    5 => events.push(("下载失败".into(), r.name.clone(), true)),
                    _ => {}
                }
            }
        }
        if !self.desktop.notify_enabled {
            return;
        }
        for (title, body, is_err) in events {
            if hidden {
                self.desktop.balloon.send(w, &title, &body, is_err);
            } else if self.page != 0 {
                toast(format!("{title}：{body}"), is_err, w, cx);
            }
        }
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

pub(super) fn prompt_folder(initial: String, cx: &App) -> Task<Option<String>> {
    #[cfg(target_os = "windows")]
    {
        cx.background_executor()
            .spawn(async move { platform::pick_folder_blocking(&initial) })
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = initial;
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("选择保存目录".into()),
        });
        cx.background_executor().spawn(async move {
            rx.await
                .ok()?
                .ok()??
                .into_iter()
                .next()
                .map(|p| p.display().to_string())
        })
    }
}

pub(super) fn prompt_exe(title: &'static str, initial: String, cx: &App) -> Task<Option<String>> {
    #[cfg(target_os = "windows")]
    {
        cx.background_executor()
            .spawn(async move { platform::pick_exe_blocking(title, &initial) })
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = initial;
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(title.into()),
        });
        cx.background_executor().spawn(async move {
            rx.await
                .ok()?
                .ok()??
                .into_iter()
                .next()
                .map(|p| p.display().to_string())
        })
    }
}

pub(super) fn prompt_json_open(cx: &App) -> Task<Option<PathBuf>> {
    #[cfg(target_os = "windows")]
    {
        cx.background_executor()
            .spawn(async move { platform::pick_json_open_blocking() })
    }
    #[cfg(not(target_os = "windows"))]
    {
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("导入任务 JSON".into()),
        });
        cx.background_executor()
            .spawn(async move { rx.await.ok()?.ok()??.into_iter().next() })
    }
}

pub(super) fn prompt_json_save(default_dir: PathBuf, cx: &App) -> Task<Option<PathBuf>> {
    #[cfg(target_os = "windows")]
    {
        let _ = default_dir;
        cx.background_executor()
            .spawn(async move { platform::pick_json_save_blocking() })
    }
    #[cfg(not(target_os = "windows"))]
    {
        let rx = cx.prompt_for_new_path(&default_dir, Some("anything-tasks.json"));
        cx.background_executor()
            .spawn(async move { rx.await.ok()?.ok()? })
    }
}

#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn xml_escape(raw: &str) -> String {
    raw.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn desktop_exec_escape(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len() + 2);
    out.push('"');
    for ch in raw.chars() {
        match ch {
            '\\' | '"' | '`' | '$' => {
                out.push('\\');
                out.push(ch);
            }
            '%' => out.push_str("%%"),
            '\r' | '\n' => {}
            _ => out.push(ch),
        }
    }
    out.push('"');
    out
}

#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(crate) fn macos_launch_agent_plist(exe: &Path) -> String {
    let escaped = xml_escape(&exe.to_string_lossy());
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n\
<plist version=\"1.0\">\n\
<dict>\n\
  <key>Label</key>\n\
  <string>com.anythingdownloader.gpui-preview</string>\n\
  <key>ProgramArguments</key>\n\
  <array>\n\
    <string>{escaped}</string>\n\
  </array>\n\
  <key>RunAtLoad</key>\n\
  <true/>\n\
</dict>\n\
</plist>\n"
    )
}

#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub(crate) fn linux_autostart_desktop(exe: &Path) -> String {
    let exec = desktop_exec_escape(&exe.to_string_lossy());
    format!(
        "[Desktop Entry]\n\
Type=Application\n\
Name=Anything Downloader (GPUI Preview)\n\
Comment=Isolated GPUI preview client\n\
Exec={exec}\n\
Terminal=false\n\
X-GNOME-Autostart-enabled=true\n"
    )
}

#[cfg_attr(not(any(target_os = "macos", target_os = "linux")), allow(dead_code))]
fn read_file_autostart(path: &Path) -> bool {
    path.is_file()
}

#[cfg_attr(not(any(target_os = "macos", target_os = "linux")), allow(dead_code))]
fn write_file_autostart(path: &Path, enable: bool, content: &str) -> Result<(), String> {
    if enable {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("创建自启目录失败 ({:?})", e.kind()))?;
        }
        std::fs::write(path, content).map_err(|e| format!("写入开机自启配置失败 ({:?})", e.kind()))
    } else {
        match std::fs::remove_file(path) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(format!("移除开机自启配置失败 ({:?})", e.kind())),
        }
    }
}

#[cfg(target_os = "windows")]
mod platform {
    use super::{Path, PathBuf, TaskbarState, TrayAction, Window, reveal_target_path};
    use core::ffi::c_void;
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use std::os::windows::process::CommandExt;
    use std::process::Command;
    use std::ptr::null_mut;
    use tray_icon::menu::{Menu, MenuEvent, MenuId, MenuItem, PredefinedMenuItem};
    use tray_icon::{
        Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent,
    };
    use windows_sys::Win32::System::Com::{
        CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
    };
    use windows_sys::Win32::UI::Shell::{
        NIF_INFO, NIF_TIP, NIIF_ERROR, NIIF_INFO, NIIF_RESPECT_QUIET_TIME, NIM_ADD, NIM_DELETE,
        NIM_MODIFY, NOTIFYICONDATAW, Shell_NotifyIconW, TBPF_INDETERMINATE, TBPF_NOPROGRESS,
        TBPF_NORMAL, TBPF_PAUSED,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        IsIconic, IsWindow, IsWindowVisible, SW_HIDE, SW_RESTORE, SW_SHOW, SetForegroundWindow,
        ShowWindow,
    };
    use windows_sys::core::GUID;
    use winreg::RegKey;
    use winreg::enums::{HKEY_CURRENT_USER, KEY_READ, KEY_SET_VALUE};

    const CLSID_TASKBAR_LIST: GUID = GUID {
        data1: 0x56fd_f344,
        data2: 0xfd6d,
        data3: 0x11d0,
        data4: [0x95, 0x8a, 0x00, 0x60, 0x97, 0xc9, 0xa0, 0x90],
    };
    const IID_ITASKBAR_LIST3: GUID = GUID {
        data1: 0xea1a_fb91,
        data2: 0x9e28,
        data3: 0x4b86,
        data4: [0x90, 0xe9, 0x9e, 0x9f, 0x8a, 0x5e, 0xef, 0xaf],
    };

    #[derive(Default)]
    pub struct TaskbarHandle {
        ptr: *mut c_void,
        init_failed: bool,
        last_hwnd: Option<*mut c_void>,
    }

    impl TaskbarHandle {
        pub fn new() -> Self {
            Self::default()
        }

        fn ensure(&mut self) -> *mut c_void {
            if !self.ptr.is_null() {
                return self.ptr;
            }
            if self.init_failed {
                return null_mut();
            }
            // SAFETY: COM apartment init is idempotent per UI thread; we intentionally do not
            // call CoUninitialize because GPUI/rfd/tray-icon share this thread apartment.
            unsafe {
                let _ = CoInitializeEx(null_mut(), COINIT_APARTMENTTHREADED as u32);
                let mut raw: *mut c_void = null_mut();
                let hr = CoCreateInstance(
                    &CLSID_TASKBAR_LIST,
                    null_mut(),
                    CLSCTX_INPROC_SERVER,
                    &IID_ITASKBAR_LIST3,
                    &mut raw,
                );
                if hr < 0 || raw.is_null() {
                    self.init_failed = true;
                    return null_mut();
                }
                let vtbl = *(raw as *const *const *const c_void);
                let hr_init: extern "system" fn(*mut c_void) -> i32 =
                    std::mem::transmute(*vtbl.add(3));
                if hr_init(raw) < 0 {
                    let release: extern "system" fn(*mut c_void) -> u32 =
                        std::mem::transmute(*vtbl.add(2));
                    let _ = release(raw);
                    self.init_failed = true;
                    return null_mut();
                }
                self.ptr = raw;
                raw
            }
        }

        pub fn apply(&mut self, w: &Window, state: TaskbarState) {
            let Some(hwnd) = live_hwnd(w) else {
                return;
            };
            let ptr = self.ensure();
            if ptr.is_null() {
                return;
            }
            self.last_hwnd = Some(hwnd);
            // SAFETY: `ptr` is an initialized ITaskbarList3 COM pointer on this UI thread, and
            // `hwnd` passed `IsWindow`. Vtable indices 9/10 match ITaskbarList3 ABI.
            unsafe {
                let vtbl = *(ptr as *const *const *const c_void);
                let set_value: extern "system" fn(*mut c_void, *mut c_void, u64, u64) -> i32 =
                    std::mem::transmute(*vtbl.add(9));
                let set_state: extern "system" fn(*mut c_void, *mut c_void, i32) -> i32 =
                    std::mem::transmute(*vtbl.add(10));
                match state {
                    TaskbarState::None => {
                        let _ = set_state(ptr, hwnd, TBPF_NOPROGRESS);
                    }
                    TaskbarState::Indeterminate => {
                        let _ = set_state(ptr, hwnd, TBPF_INDETERMINATE);
                    }
                    TaskbarState::Normal { done, total } => {
                        let _ = set_state(ptr, hwnd, TBPF_NORMAL);
                        let _ = set_value(ptr, hwnd, done.min(total), total.max(1));
                    }
                    TaskbarState::Paused { done, total } => {
                        let _ = set_state(ptr, hwnd, TBPF_PAUSED);
                        let _ = set_value(ptr, hwnd, done.min(total), total.max(1));
                    }
                }
            }
        }
    }

    impl Drop for TaskbarHandle {
        fn drop(&mut self) {
            if !self.ptr.is_null() {
                // SAFETY: clears taskbar state if HWND is still live, then releases our COM ref.
                unsafe {
                    let vtbl = *(self.ptr as *const *const *const c_void);
                    if let Some(hwnd) = self.last_hwnd
                        && IsWindow(hwnd) != 0
                    {
                        let set_state: extern "system" fn(*mut c_void, *mut c_void, i32) -> i32 =
                            std::mem::transmute(*vtbl.add(10));
                        let _ = set_state(self.ptr, hwnd, TBPF_NOPROGRESS);
                    }
                    let release: extern "system" fn(*mut c_void) -> u32 =
                        std::mem::transmute(*vtbl.add(2));
                    let _ = release(self.ptr);
                }
                self.ptr = null_mut();
            }
        }
    }

    fn copy_wide(dst: &mut [u16], text: &str) {
        let max_chars = dst.len().saturating_sub(1);
        for (i, ch) in text.encode_utf16().take(max_chars).enumerate() {
            dst[i] = ch;
        }
    }

    #[derive(Default)]
    pub struct BalloonHandle {
        added: bool,
        hwnd: Option<*mut c_void>,
    }

    impl BalloonHandle {
        pub fn new() -> Self {
            Self::default()
        }

        pub fn send(&mut self, w: &Window, title: &str, body: &str, is_error: bool) {
            let Some(hwnd) = live_hwnd(w) else {
                return;
            };
            let mut nid = NOTIFYICONDATAW {
                cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
                hWnd: hwnd,
                uID: 2,
                uFlags: NIF_INFO | NIF_TIP,
                dwInfoFlags: (if is_error { NIIF_ERROR } else { NIIF_INFO })
                    | NIIF_RESPECT_QUIET_TIME,
                ..Default::default()
            };
            copy_wide(&mut nid.szTip, "Anything Downloader");
            copy_wide(&mut nid.szInfoTitle, title);
            copy_wide(&mut nid.szInfo, body);
            let msg = if self.added && self.hwnd == Some(hwnd) {
                NIM_MODIFY
            } else {
                NIM_ADD
            };
            // SAFETY: `nid` is fully zero-initialized with valid `cbSize` and live `hWnd`.
            let ok = unsafe { Shell_NotifyIconW(msg, &nid) != 0 };
            if ok && msg == NIM_ADD {
                self.added = true;
                self.hwnd = Some(hwnd);
            }
        }
    }

    impl Drop for BalloonHandle {
        fn drop(&mut self) {
            if self.added
                && let Some(hwnd) = self.hwnd
            {
                let nid = NOTIFYICONDATAW {
                    cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
                    hWnd: hwnd,
                    uID: 2,
                    ..Default::default()
                };
                // SAFETY: deletes the notification icon added by this handle.
                unsafe {
                    let _ = Shell_NotifyIconW(NIM_DELETE, &nid);
                }
                self.added = false;
            }
        }
    }

    pub fn reveal_path_blocking(dir: &str, filename: Option<&str>) -> bool {
        if let Some(target) = reveal_target_path(dir, filename)
            && target.exists()
        {
            let clean = target.display().to_string().replace('"', "");
            if Command::new("explorer.exe")
                .raw_arg(format!("/select,\"{clean}\""))
                .spawn()
                .is_ok()
            {
                return true;
            }
        }
        let dir_path = Path::new(dir.trim());
        dir_path.is_dir() && open::that(dir_path).is_ok()
    }

    const ICON_PNG: &[u8] = include_bytes!("../../src-tauri/icons/32x32.png");
    const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
    const RUN_VAL: &str = "AnythingGPUIpreview";
    pub const TRAY_SUPPORTED: bool = true;
    pub const AUTOSTART_SUPPORTED: bool = true;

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
    use super::{Path, PathBuf, TaskbarState, TrayAction, Window};
    pub const TRAY_SUPPORTED: bool = false;
    pub const AUTOSTART_SUPPORTED: bool = cfg!(any(target_os = "macos", target_os = "linux"));
    pub struct TrayHandle;
    #[derive(Default)]
    pub struct TaskbarHandle;
    impl TaskbarHandle {
        pub fn new() -> Self {
            Self
        }

        pub fn apply(&mut self, _: &Window, _: TaskbarState) {}
    }
    #[derive(Default)]
    pub struct BalloonHandle;
    impl BalloonHandle {
        pub fn new() -> Self {
            Self
        }

        pub fn send(&mut self, _: &Window, title: &str, body: &str, is_err: bool) {
            #[cfg(target_os = "macos")]
            {
                let _ = is_err;
                let _ = std::process::Command::new("osascript")
                    .arg("-e")
                    .arg("on run argv\ndisplay notification (item 2 of argv) with title (item 1 of argv)\nend run")
                    .arg("--")
                    .arg(title)
                    .arg(body)
                    .spawn();
            }
            #[cfg(target_os = "linux")]
            {
                let _ = std::process::Command::new("notify-send")
                    .arg("--app-name=Anything Downloader (GPUI Preview)")
                    .arg(if is_err {
                        "--urgency=critical"
                    } else {
                        "--urgency=normal"
                    })
                    .arg("--")
                    .arg(title)
                    .arg(body)
                    .spawn();
            }
            #[cfg(not(any(target_os = "macos", target_os = "linux")))]
            {
                let _ = (title, body, is_err);
            }
        }
    }
    pub fn reveal_path_blocking(dir: &str, filename: Option<&str>) -> bool {
        #[cfg(target_os = "macos")]
        if let Some(target) = super::reveal_target_path(dir, filename)
            && target.exists()
            && std::process::Command::new("open")
                .arg("-R")
                .arg(&target)
                .spawn()
                .is_ok()
        {
            return true;
        }
        #[cfg(target_os = "linux")]
        if let Some(target) = super::reveal_target_path(dir, filename)
            && target.exists()
            && let Ok(file_url) = url::Url::from_file_path(&target)
            && std::process::Command::new("dbus-send")
                .args([
                    "--session",
                    "--print-reply",
                    "--dest=org.freedesktop.FileManager1",
                    "/org/freedesktop/FileManager1",
                    "org.freedesktop.FileManager1.ShowItems",
                    &format!("array:string:{}", file_url.as_str()),
                    "string:",
                ])
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .status()
                .is_ok_and(|st| st.success())
        {
            return true;
        }
        let _ = filename;
        let p = Path::new(dir.trim());
        p.is_dir() && open::that(p).is_ok()
    }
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
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    fn autostart_path() -> Option<PathBuf> {
        #[cfg(target_os = "macos")]
        {
            dirs::home_dir()
                .map(|h| h.join("Library/LaunchAgents/com.anythingdownloader.gpui-preview.plist"))
        }
        #[cfg(target_os = "linux")]
        {
            std::env::var_os("XDG_CONFIG_HOME")
                .map(PathBuf::from)
                .filter(|p| p.is_absolute())
                .or_else(|| dirs::home_dir().map(|h| h.join(".config")))
                .map(|c| c.join("autostart/anything-downloader-gpui-preview.desktop"))
        }
    }
    pub fn read_autostart() -> Result<bool, String> {
        #[cfg(any(target_os = "macos", target_os = "linux"))]
        {
            Ok(autostart_path().is_some_and(|p| super::read_file_autostart(&p)))
        }
        #[cfg(not(any(target_os = "macos", target_os = "linux")))]
        {
            Ok(false)
        }
    }
    pub fn set_autostart(enable: bool) -> Result<(), String> {
        #[cfg(any(target_os = "macos", target_os = "linux"))]
        {
            let path = autostart_path().ok_or_else(|| "无法定位用户自启配置目录".to_string())?;
            let content = if enable {
                let exe = std::env::current_exe()
                    .map_err(|e| format!("获取程序路径失败 ({:?})", e.kind()))?;
                #[cfg(target_os = "macos")]
                {
                    super::macos_launch_agent_plist(&exe)
                }
                #[cfg(target_os = "linux")]
                {
                    super::linux_autostart_desktop(&exe)
                }
            } else {
                String::new()
            };
            super::write_file_autostart(&path, enable, &content)
        }
        #[cfg(not(any(target_os = "macos", target_os = "linux")))]
        {
            let _ = enable;
            Err("当前平台不支持开机自启".into())
        }
    }
}

pub(super) fn reveal_path_blocking(dir: &str, filename: Option<&str>) -> bool {
    platform::reveal_path_blocking(dir, filename)
}

#[cfg(test)]
mod tests {
    use super::{
        PathBuf, Record, TaskbarState, clip_preview, compute_taskbar_state, extract_url,
        reveal_target_path,
    };

    fn mk_rec(id: &str, status: usize, downloaded: u64, total: Option<u64>) -> Record {
        Record {
            id: id.into(),
            name: "a.bin".into(),
            url: "https://example.com/a.bin".into(),
            dir: String::new(),
            percent: 0,
            status,
            phase: String::new(),
            downloaded,
            total,
            bps: 0,
            priority: 0,
            queue_order: 0,
            error: String::new(),
            segments: Vec::new(),
        }
    }

    #[test]
    fn reveal_target_path_rejects_traversal_and_resolves_clean_file() {
        let base = if cfg!(windows) {
            r"C:\Temp\Downloads"
        } else {
            "/tmp/downloads"
        };
        assert_eq!(
            reveal_target_path(base, Some("demo.bin")),
            Some(PathBuf::from(base).join("demo.bin"))
        );
        assert!(reveal_target_path("relative/dir", Some("demo.bin")).is_none());
        assert!(reveal_target_path(base, Some("../evil.exe")).is_none());
        assert!(reveal_target_path(base, Some("sub/demo.bin")).is_none());
        assert!(reveal_target_path(base, Some("..")).is_none());
        assert!(reveal_target_path(base, Some("  ")).is_none());
        assert!(reveal_target_path(base, None).is_none());
    }

    #[test]
    fn compute_taskbar_state_tracks_active_indeterminate_paused_and_idle() {
        assert_eq!(compute_taskbar_state(&[]), TaskbarState::None);
        assert_eq!(
            compute_taskbar_state(&[mk_rec("1", 4, 100, Some(100))]),
            TaskbarState::None
        );
        assert_eq!(
            compute_taskbar_state(&[
                mk_rec("1", 1, 50, Some(200)),
                mk_rec("2", 1, 100, Some(200)),
            ]),
            TaskbarState::Normal {
                done: 150,
                total: 400
            }
        );
        assert_eq!(
            compute_taskbar_state(&[mk_rec("1", 1, 50, Some(200)), mk_rec("2", 1, 10, None),]),
            TaskbarState::Indeterminate
        );
        assert_eq!(
            compute_taskbar_state(&[mk_rec("1", 3, 40, Some(100))]),
            TaskbarState::Paused {
                done: 40,
                total: 100
            }
        );
        assert_eq!(
            compute_taskbar_state(&[mk_rec("1", 3, 0, Some(100))]),
            TaskbarState::None
        );
    }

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

    #[test]
    fn cross_platform_autostart_files_escape_and_roundtrip() {
        let weird_exe = PathBuf::from("/Applications/A&B <App> \"v1\" 'x'$100%/bin");
        let plist = super::macos_launch_agent_plist(&weird_exe);
        assert!(plist.contains("com.anythingdownloader.gpui-preview"));
        assert!(plist.contains("A&amp;B &lt;App&gt; &quot;v1&quot; &apos;x&apos;$100%/bin"));
        assert!(!plist.contains("<App>"));

        let desktop = super::linux_autostart_desktop(&weird_exe);
        assert!(desktop.contains("Name=Anything Downloader (GPUI Preview)"));
        assert!(desktop.contains("Exec=\"/Applications/A&B <App> \\\"v1\\\" 'x'\\$100%%/bin\""));

        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("sub").join("preview.desktop");
        assert!(!super::read_file_autostart(&file));
        super::write_file_autostart(&file, true, &desktop).unwrap();
        assert!(super::read_file_autostart(&file));
        assert_eq!(std::fs::read_to_string(&file).unwrap(), desktop);
        super::write_file_autostart(&file, false, "").unwrap();
        assert!(!super::read_file_autostart(&file));
        // Deleting an already absent entry is idempotent
        super::write_file_autostart(&file, false, "").unwrap();
    }

    #[test]
    fn power_command_spec_returns_expected_platform_command() {
        let (shut_prog, shut_args) = super::power_command_spec(super::PowerAction::Shutdown);
        let (sleep_prog, sleep_args) = super::power_command_spec(super::PowerAction::Sleep);
        assert!(!shut_prog.is_empty());
        assert!(!shut_args.is_empty());
        assert!(!sleep_prog.is_empty());
        assert!(!sleep_args.is_empty());
        #[cfg(target_os = "windows")]
        {
            assert_eq!(shut_prog, "shutdown");
            assert_eq!(shut_args, &["/s", "/t", "60"]);
            assert_eq!(sleep_prog, "rundll32.exe");
        }
        #[cfg(target_os = "macos")]
        {
            assert_eq!(shut_prog, "osascript");
            assert_eq!(sleep_prog, "pmset");
        }
        #[cfg(all(unix, not(target_os = "macos")))]
        {
            assert_eq!(shut_prog, "shutdown");
            assert_eq!(sleep_prog, "systemctl");
        }
    }
}
