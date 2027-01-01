use super::*;
use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicBool, Ordering};

const MAX_TRACKED_PROGRESS: usize = 32;
const SPARK_SAMPLES: usize = 36;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum DoneAction {
    #[default]
    None,
    OpenFolder,
    AutoClose,
    Sleep,
    Shutdown,
}

impl DoneAction {
    pub(crate) fn next(self) -> Self {
        match self {
            Self::None => Self::OpenFolder,
            Self::OpenFolder => Self::AutoClose,
            Self::AutoClose => Self::Sleep,
            Self::Sleep => Self::Shutdown,
            Self::Shutdown => Self::None,
        }
    }

    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::None => "完成后：无操作",
            Self::OpenFolder => "完成后：打开目录",
            Self::AutoClose => "完成后：自动关闭",
            Self::Sleep => "完成后：休眠电脑",
            Self::Shutdown => "完成后：关闭电脑",
        }
    }

    pub(crate) fn as_setting(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::OpenFolder => "open_folder",
            Self::AutoClose => "auto_close",
            Self::Sleep => "sleep",
            Self::Shutdown => "shutdown",
        }
    }

    pub(crate) fn from_setting(raw: Option<&str>) -> Self {
        match raw.map(str::trim) {
            Some("open_folder") => Self::OpenFolder,
            Some("auto_close") => Self::AutoClose,
            Some("sleep") => Self::Sleep,
            Some("shutdown") => Self::Shutdown,
            _ => Self::None,
        }
    }

    pub(crate) fn power_action(self) -> Option<desktop::PowerAction> {
        match self {
            Self::Sleep => Some(desktop::PowerAction::Sleep),
            Self::Shutdown => Some(desktop::PowerAction::Shutdown),
            _ => None,
        }
    }
}

pub(crate) fn should_trigger_power_action(records: &[Record], done_id: &str) -> bool {
    !records
        .iter()
        .any(|r| r.id != done_id && matches!(r.status, 1..=3))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct PowerCountdown {
    pub(crate) action: desktop::PowerAction,
    pub(crate) remaining_secs: u8,
    pub(crate) sub_ticks: u8,
}

pub(crate) fn build_speed_series(samples: &[u64]) -> Vec<(SharedString, f64)> {
    if samples.is_empty() {
        return Vec::new();
    }
    if samples.len() == 1 {
        return vec![
            (SharedString::from("0"), 0.0),
            (SharedString::from("1"), samples[0] as f64),
        ];
    }
    samples
        .iter()
        .enumerate()
        .map(|(i, &v)| (SharedString::from((i + 1).to_string()), v as f64))
        .collect()
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ProbeInfo {
    pub(crate) filename: Option<String>,
    pub(crate) total_bytes: Option<u64>,
    pub(crate) mime: Option<String>,
    pub(crate) segmented: bool,
}

#[derive(Debug, Clone)]
pub(crate) struct ConfirmSnapshot {
    pub(crate) id: u64,
    pub(crate) queue_len: usize,
    pub(crate) single: bool,
    pub(crate) can_probe: bool,
    pub(crate) can_defer: bool,
    pub(crate) previews: Vec<String>,
    pub(crate) source_url: String,
    pub(crate) initial_name: String,
    pub(crate) initial_dir: String,
}

#[derive(Debug, Clone)]
pub(crate) struct TrackedTask {
    pub(crate) id: String,
    pub(crate) label: String,
    pub(crate) finished: bool,
    pub(crate) idle: bool,
}

#[derive(Debug, Default, Clone)]
pub(crate) struct ProgressTargets {
    pub(crate) selected: Option<String>,
    pub(crate) tasks: Vec<TrackedTask>,
}

impl ProgressTargets {
    pub(crate) fn track(&mut self, id: &str, label: &str, select: bool) {
        let should_select = select
            || self.selected.is_none()
            || self.selected.as_deref().is_some_and(|sel| {
                self.tasks
                    .iter()
                    .any(|t| t.id == sel && (t.finished || t.idle))
            });
        if let Some(t) = self.tasks.iter_mut().find(|t| t.id == id) {
            t.label = label.to_string();
            t.finished = false;
            if !select {
                t.idle = false;
            }
        } else {
            if self.tasks.len() >= MAX_TRACKED_PROGRESS
                && let Some(pos) = self.tasks.iter().position(|t| t.finished || t.idle)
            {
                let removed = self.tasks.remove(pos);
                if self.selected.as_deref() == Some(removed.id.as_str()) {
                    self.selected = None;
                }
            }
            self.tasks.push(TrackedTask {
                id: id.to_string(),
                label: label.to_string(),
                finished: false,
                idle: false,
            });
        }
        if should_select {
            self.selected = Some(id.to_string());
        }
    }

    pub(crate) fn select(&mut self, id: &str) {
        if self.tasks.iter().any(|t| t.id == id) {
            self.selected = Some(id.to_string());
        }
    }

    pub(crate) fn remove(&mut self, id: &str) {
        self.tasks.retain(|t| t.id != id);
        if self.selected.as_deref() == Some(id) {
            self.selected = self.tasks.first().map(|t| t.id.clone());
        }
    }

    pub(crate) fn sync_record(&mut self, rec: &Record) {
        if let Some(t) = self.tasks.iter_mut().find(|t| t.id == rec.id) {
            t.label = rec.name.clone();
            t.finished = matches!(rec.status, 4..=6);
            t.idle = matches!(rec.status, 3 | 5 | 6);
        }
    }
}

pub(super) struct PopupHandle<V> {
    pub(super) window: AnyWindowHandle,
    pub(super) view: Entity<V>,
}

pub(super) struct State {
    pub(super) main_window: Option<AnyWindowHandle>,
    pub(super) auto_progress: bool,
    pub(super) auto_completed: bool,
    pub(super) done_action: DoneAction,
    pub(super) power_countdown: Option<PowerCountdown>,
    confirm: Option<PopupHandle<ConfirmPopup>>,
    confirm_opening: bool,
    progress: Option<PopupHandle<ProgressPopup>>,
    progress_opening: bool,
    pub(super) completed_queue: completed_popup::CompletedQueue,
    pub(super) completed: Option<PopupHandle<completed_popup::CompletedPopup>>,
    pub(super) completed_opening: bool,
    pub(super) speed: Option<PopupHandle<speed_popup::SpeedTestPopup>>,
    pub(super) speed_opening: bool,
    pub(super) targets: ProgressTargets,
}

impl State {
    pub(super) fn new(main_window: AnyWindowHandle) -> Self {
        Self {
            main_window: Some(main_window),
            auto_progress: true,
            auto_completed: true,
            done_action: DoneAction::None,
            power_countdown: None,
            confirm: None,
            confirm_opening: false,
            progress: None,
            progress_opening: false,
            completed_queue: completed_popup::CompletedQueue::default(),
            completed: None,
            completed_opening: false,
            speed: None,
            speed_opening: false,
            targets: ProgressTargets::default(),
        }
    }

    pub(super) fn has_progress(&self) -> bool {
        self.progress.is_some()
    }

    pub(super) fn sync_theme(&mut self, dark: bool, cx: &mut App) {
        apply_app_theme(dark, None, cx);
        if let Some(h) = &self.confirm {
            let view = h.view.clone();
            let _ = h.window.update(cx, |_, w, cx| {
                sync_titlebar_theme(w, dark);
                view.update(cx, |v, cx| {
                    v.dark = dark;
                    cx.notify();
                });
            });
        }
        if let Some(h) = &self.progress {
            let view = h.view.clone();
            let _ = h.window.update(cx, |_, w, cx| {
                sync_titlebar_theme(w, dark);
                view.update(cx, |v, cx| {
                    v.dark = dark;
                    cx.notify();
                });
            });
        }
        if let Some(h) = &self.completed {
            let view = h.view.clone();
            let _ = h.window.update(cx, |_, w, cx| {
                sync_titlebar_theme(w, dark);
                view.update(cx, |v, cx| {
                    v.set_dark(dark);
                    cx.notify();
                });
            });
        }
        if let Some(h) = &self.speed {
            let view = h.view.clone();
            let _ = h.window.update(cx, |_, w, cx| {
                sync_titlebar_theme(w, dark);
                view.update(cx, |v, cx| {
                    v.set_dark(dark);
                    cx.notify();
                });
            });
        }
    }
}

pub(crate) fn fmt_eta(downloaded: u64, total: Option<u64>, bps: u64) -> String {
    let Some(t) = total.filter(|&v| v > downloaded) else {
        return "—".to_string();
    };
    if bps == 0 {
        return "—".to_string();
    }
    let secs = (t - downloaded).div_ceil(bps);
    if secs >= 3600 {
        format!("{}h {}m", secs / 3600, (secs % 3600) / 60)
    } else if secs >= 60 {
        format!("{}m {}s", secs / 60, secs % 60)
    } else {
        format!("{secs}s")
    }
}

fn popup_btn(
    id: impl Into<SharedString>,
    label: impl Into<SharedString>,
    primary: bool,
    disabled: bool,
    action: impl Fn(&mut Window, &mut App) + 'static,
) -> Button {
    let b = Button::new(ElementId::Name(id.into()))
        .label(label)
        .disabled(disabled)
        .on_click(move |_, w, cx| action(w, cx));
    if primary { b.primary() } else { b }
}

fn short_url(raw: &str) -> String {
    let clean = raw.split(['?', '#']).next().unwrap_or(raw);
    let mut chars = clean.chars();
    let head: String = chars.by_ref().take(76).collect();
    if chars.next().is_some() {
        format!("{head}…")
    } else {
        head
    }
}

fn fmt_size(bytes: u64) -> String {
    MainView::fmt_bytes(bytes)
}

fn status_tag_for(status: usize, label: impl Into<SharedString>) -> Tag {
    let text = label.into();
    match status {
        1 => Tag::color(ColorName::Blue).small().child(text),
        4 => Tag::color(ColorName::Green).small().child(text),
        5 => Tag::color(ColorName::Red).small().child(text),
        3 => Tag::color(ColorName::Amber).small().child(text),
        _ => Tag::secondary().small().child(text),
    }
}

fn seg_status_label(status: usize, written: u64, size: u64) -> &'static str {
    if written >= size && size > 0 {
        "已完成"
    } else if status == 1 {
        if written == 0 {
            "等待中"
        } else {
            "接收中"
        }
    } else if status == 4 {
        "已完成"
    } else if status == 3 {
        "已暂停"
    } else if status == 5 {
        "已失败"
    } else {
        "排队中"
    }
}

const RATE_PRESETS: [(&str, &str, Option<u64>); 5] = [
    ("pp-rate-inherit", "默认", None),
    ("pp-rate-unlim", "不限速", Some(0)),
    ("pp-rate-512k", "512 KB/s", Some(512 * 1024)),
    ("pp-rate-2m", "2 MB/s", Some(2 * 1024 * 1024)),
    ("pp-rate-5m", "5 MB/s", Some(5 * 1024 * 1024)),
];

pub(super) struct ConfirmPopup {
    main_view: WeakEntity<MainView>,
    dark: bool,
    batch_id: u64,
    queue_len: usize,
    single: bool,
    can_probe: bool,
    can_defer: bool,
    previews: Vec<String>,
    source_url: String,
    name_in: Entity<InputState>,
    dir_in: Entity<InputState>,
    probing: bool,
    probe: Option<ProbeInfo>,
    probe_err: Option<String>,
    submitting: bool,
    error: Option<String>,
    resolved: Arc<AtomicBool>,
    _enter_subs: Vec<Subscription>,
}

impl ConfirmPopup {
    fn new(
        main_view: WeakEntity<MainView>,
        dark: bool,
        snap: ConfirmSnapshot,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        sync_titlebar_theme(w, dark);
        w.set_window_title("确认下载 · Anything Downloader");
        desktop::show_window_raw(w);

        let name_val = snap.initial_name.clone();
        let dir_val = snap.initial_dir.clone();
        let name_in = cx.new(|cx| {
            let mut s = InputState::new(w, cx).placeholder("留空则由服务端或链接自动命名");
            if !name_val.is_empty() {
                s.set_value(name_val, w, cx);
            }
            s
        });
        let dir_in = cx.new(|cx| {
            let mut s = InputState::new(w, cx).placeholder("本地绝对保存路径");
            if !dir_val.is_empty() {
                s.set_value(dir_val, w, cx);
            }
            s
        });

        let resolved = Arc::new(AtomicBool::new(false));
        let resolved_close = Arc::clone(&resolved);
        let main_close = main_view.clone();
        let bid_close = snap.id;
        let this_weak = cx.entity().downgrade();
        w.on_window_should_close(cx, move |_w, cx| {
            let resolved_flag = resolved_close.load(Ordering::Acquire);
            let main_c = main_close.clone();
            let weak_c = this_weak.clone();
            cx.defer(move |cx| {
                let pending_bid = weak_c.read_with(cx, |v, _| v.batch_id).unwrap_or(bid_close);
                let _ = main_c.update(cx, |main, cx| {
                    main.popups.confirm = None;
                    main.popups.confirm_opening = false;
                    if !resolved_flag {
                        main.reject_batch(pending_bid);
                    }
                    cx.notify();
                });
            });
            true
        });

        let name_sub = cx.subscribe_in(&name_in, w, |this, _, ev: &InputEvent, w, cx| {
            if matches!(ev, InputEvent::PressEnter { .. }) {
                this.submit(false, w, cx);
            }
        });
        let dir_sub = cx.subscribe_in(&dir_in, w, |this, _, ev: &InputEvent, w, cx| {
            if matches!(ev, InputEvent::PressEnter { .. }) {
                this.submit(false, w, cx);
            }
        });
        let _enter_subs = vec![name_sub, dir_sub];

        let own_win = w.window_handle().window_id();
        cx.observe_keystrokes(move |this, ev, w, cx| {
            if w.window_handle().window_id() != own_win {
                return;
            }
            if ev.keystroke.key == "escape" {
                this.cancel(w, cx);
            }
        })
        .detach();

        Self {
            main_view,
            dark,
            batch_id: snap.id,
            queue_len: snap.queue_len,
            single: snap.single,
            can_probe: snap.can_probe,
            can_defer: snap.can_defer,
            previews: snap.previews,
            source_url: snap.source_url,
            name_in,
            dir_in,
            probing: false,
            probe: None,
            probe_err: None,
            submitting: false,
            error: None,
            resolved,
            _enter_subs,
        }
    }

    fn load_snapshot(&mut self, snap: ConfirmSnapshot, w: &mut Window, cx: &mut Context<Self>) {
        self.batch_id = snap.id;
        self.queue_len = snap.queue_len;
        self.single = snap.single;
        self.can_probe = snap.can_probe;
        self.can_defer = snap.can_defer;
        self.previews = snap.previews;
        self.source_url = snap.source_url;
        self.probing = false;
        self.probe = None;
        self.probe_err = None;
        self.submitting = false;
        self.error = None;
        self.resolved.store(false, Ordering::Release);
        self.name_in
            .update(cx, |i, cx| i.set_value(snap.initial_name, w, cx));
        self.dir_in
            .update(cx, |i, cx| i.set_value(snap.initial_dir, w, cx));
        cx.notify();
    }

    fn start_probe(&mut self, cx: &mut Context<Self>) {
        if self.probing || !self.can_probe {
            return;
        }
        self.probing = true;
        self.probe_err = None;
        let bid = self.batch_id;
        let ok = self
            .main_view
            .update(cx, |main, _cx| main.probe_pending_batch(bid))
            .unwrap_or(false);
        if !ok {
            self.probing = false;
            self.probe_err = Some("无法发起探测，请稍后重试".into());
        }
        cx.notify();
    }

    fn pick_dir(&mut self, cx: &mut Context<Self>) {
        let initial = self.dir_in.read(cx).value().to_string();
        let task = desktop::prompt_folder(initial, cx);
        let ok = self
            .main_view
            .update(cx, |main, cx| {
                let ui = main.ui.clone();
                cx.background_executor()
                    .spawn(async move {
                        if let Some(dir) = task.await {
                            ui.post(move |main, _w, cx| {
                                if let Some(h) = &main.popups.confirm {
                                    let view = h.view.clone();
                                    let _ = h.window.update(cx, |_, w, cx| {
                                        view.update(cx, |v, cx| {
                                            v.dir_in.update(cx, |i, cx| i.set_value(dir, w, cx));
                                            v.error = None;
                                            cx.notify();
                                        });
                                    });
                                }
                            });
                        }
                    })
                    .detach();
                true
            })
            .unwrap_or(false);
        if !ok {
            self.error = Some("无法打开目录选择器，请重试".into());
            cx.notify();
        }
    }

    fn submit(&mut self, later: bool, w: &mut Window, cx: &mut Context<Self>) {
        if self.submitting {
            return;
        }
        let raw_dir = self.dir_in.read(cx).value().to_string();
        let dir = match bridge::resolve_local_dir(&raw_dir) {
            Ok(d) => d,
            Err(msg) => {
                self.error = Some(msg.into());
                cx.notify();
                return;
            }
        };
        let single_name = if self.single {
            let raw = self.name_in.read(cx).value().to_string();
            let trimmed = raw.trim();
            if trimmed.is_empty() {
                None
            } else {
                match bridge::validate_safe_filename(trimmed) {
                    Ok(clean) => Some(clean),
                    Err(msg) => {
                        self.error = Some(msg);
                        cx.notify();
                        return;
                    }
                }
            }
        } else {
            None
        };
        self.submitting = true;
        self.error = None;
        let bid = self.batch_id;
        let res = self.main_view.update(cx, |main, cx| {
            let r = main.submit_pending_batch(bid, dir, single_name, later, cx);
            let next = if r.is_ok() {
                main.next_confirm_snapshot(cx)
            } else {
                None
            };
            (r, next)
        });
        match res {
            Ok((Ok(()), Some(next))) => {
                self.load_snapshot(next, w, cx);
            }
            Ok((Ok(()), None)) => {
                self.resolved.store(true, Ordering::Release);
                let _ = self.main_view.update(cx, |main, _| {
                    main.popups.confirm = None;
                    main.popups.confirm_opening = false;
                });
                w.remove_window();
            }
            Ok((Err(err), _)) => {
                self.submitting = false;
                self.error = Some(err);
                cx.notify();
            }
            Err(_) => {
                self.resolved.store(true, Ordering::Release);
                w.remove_window();
            }
        }
    }

    fn cancel(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let bid = self.batch_id;
        let next = self
            .main_view
            .update(cx, |main, cx| {
                main.reject_batch(bid);
                let next = main.next_confirm_snapshot(cx);
                cx.notify();
                next
            })
            .ok()
            .flatten();
        if let Some(snap) = next {
            self.load_snapshot(snap, w, cx);
        } else {
            self.resolved.store(true, Ordering::Release);
            let _ = self.main_view.update(cx, |main, _| {
                main.popups.confirm = None;
                main.popups.confirm_opening = false;
            });
            w.remove_window();
        }
    }
}

impl Render for ConfirmPopup {
    fn render(&mut self, _w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let bg = cx.theme().muted;
        let fg = cx.theme().foreground;
        let muted = cx.theme().muted_foreground;
        let border = cx.theme().border;
        let header_bg = cx.theme().title_bar;
        let warn_fg = cx.theme().warning;
        let view = cx.entity().clone();
        let view_probe = view.clone();
        let view_pick = view.clone();
        let view_cancel = view.clone();
        let view_later = view.clone();
        let view_go = view;

        let mut header = div()
            .flex()
            .items_center()
            .justify_between()
            .gap_2()
            .px(px(18.0))
            .py(px(12.0))
            .bg(header_bg)
            .border_b_1()
            .border_color(border)
            .flex_shrink_0()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(4.0))
                    .child(
                        Label::new("确认下载")
                            .text_size(px(17.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(fg),
                    )
                    .child(
                        Label::new(format!(
                            "来自浏览器扩展 · {} 项待确认（强制本地保存，禁用代理与后处理）",
                            self.previews.len()
                        ))
                        .text_size(px(12.0))
                        .text_color(muted),
                    ),
            );
        if self.queue_len > 1 {
            header = header.child(
                Tag::color(ColorName::Blue)
                    .small()
                    .child(format!("队列 1 / {}", self.queue_len)),
            );
        }

        let mut body = div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .px(px(18.0))
            .pt(px(16.0))
            .pb(px(24.0))
            .gap(px(14.0));

        if self.single {
            let mut file_card = panel(cx);
            let title = self
                .previews
                .first()
                .cloned()
                .unwrap_or_else(|| "下载文件".into());
            file_card = file_card
                .child(
                    div()
                        .text_size(px(13.5))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(fg)
                        .truncate()
                        .child(title),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(muted)
                        .truncate()
                        .child(short_url(&self.source_url)),
                );
            if self.can_probe {
                let mut probe_row = line();
                probe_row = probe_row.child(
                    popup_btn(
                        "cp-probe",
                        if self.probing {
                            "探测中..."
                        } else {
                            "探测大小"
                        },
                        false,
                        self.probing || self.submitting,
                        move |_, cx| {
                            view_probe.update(cx, |v, cx| v.start_probe(cx));
                        },
                    )
                    .icon(LucideIcon::Search)
                    .loading(self.probing),
                );
                if let Some(info) = &self.probe {
                    let size_txt = info.total_bytes.map_or_else(|| "大小未知".into(), fmt_size);
                    let resume_txt = if info.segmented {
                        "支持断点续传"
                    } else {
                        "单连接下载"
                    };
                    let mime_txt = info
                        .mime
                        .as_deref()
                        .and_then(|m| m.split(';').next())
                        .unwrap_or("—");
                    probe_row = probe_row
                        .child(Tag::color(ColorName::Blue).small().child(size_txt))
                        .child(Tag::secondary().small().child(mime_txt.to_string()))
                        .child(if info.segmented {
                            Tag::color(ColorName::Green).small().child(resume_txt)
                        } else {
                            Tag::secondary().small().child(resume_txt)
                        });
                } else if let Some(err) = &self.probe_err {
                    probe_row =
                        probe_row.child(Label::new(err.clone()).text_xs().text_color(warn_fg));
                } else {
                    probe_row = probe_row.child(
                        Label::new("按需发送 HEAD/Range 查询文件大小与续传能力")
                            .text_xs()
                            .text_color(muted),
                    );
                }
                file_card = file_card.child(probe_row);
            }
            body = body.child(file_card).child(
                panel(cx).child(
                    v_form().child(
                        field()
                            .label("文件名（可修改）")
                            .child(field_input(&self.name_in)),
                    ),
                ),
            );
        } else {
            let mut list_card = panel(cx).child(
                Label::new(format!("待添加条目（{}）", self.previews.len()))
                    .text_xs()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(fg),
            );
            for item in &self.previews {
                list_card = list_card.child(
                    div()
                        .text_xs()
                        .text_color(muted)
                        .truncate()
                        .child(item.clone()),
                );
            }
            body = body.child(list_card);
        }

        body = body.child(
            panel(cx).child(
                v_form().child(
                    field().label("保存目录").child(
                        line()
                            .child(div().flex_1().min_w_0().child(path_input(&self.dir_in)))
                            .child(
                                popup_btn(
                                    "cp-pick-dir",
                                    "浏览...",
                                    false,
                                    self.submitting,
                                    move |_, cx| {
                                        view_pick.update(cx, |v, cx| v.pick_dir(cx));
                                    },
                                )
                                .icon(LucideIcon::FolderOpen),
                            ),
                    ),
                ),
            ),
        );

        if let Some(err) = &self.error {
            body = body.child(Alert::warning("cp-err", SharedString::from(err.clone())));
        }

        let mut right_actions = div().flex().items_center().gap_2();
        if self.can_defer {
            right_actions = right_actions.child(
                popup_btn(
                    "cp-later",
                    "稍后下载",
                    false,
                    self.submitting,
                    move |w, cx| {
                        view_later.update(cx, |v, cx| v.submit(true, w, cx));
                    },
                )
                .icon(LucideIcon::Clock),
            );
        }
        right_actions = right_actions.child(
            popup_btn(
                "cp-start",
                if self.submitting {
                    "提交中..."
                } else {
                    "立即下载"
                },
                true,
                self.submitting,
                move |w, cx| {
                    view_go.update(cx, |v, cx| v.submit(false, w, cx));
                },
            )
            .icon(LucideIcon::Download)
            .loading(self.submitting),
        );

        let footer = div()
            .flex()
            .items_center()
            .justify_between()
            .gap_2()
            .px_4()
            .py_3()
            .bg(header_bg)
            .border_t_1()
            .border_color(border)
            .flex_shrink_0()
            .child(
                popup_btn(
                    "cp-cancel",
                    "取消",
                    false,
                    self.submitting,
                    move |w, cx| {
                        view_cancel.update(cx, |v, cx| v.cancel(w, cx));
                    },
                )
                .icon(LucideIcon::X),
            )
            .child(right_actions);

        let title_bar = TitleBar::new().child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(img(brand_logo()).w(px(16.0)).h(px(16.0)).rounded(px(4.0)))
                .child(
                    Label::new("确认下载")
                        .text_size(px(12.5))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(fg),
                )
                .child(Tag::secondary().xsmall().child("独立弹窗")),
        );

        div()
            .size_full()
            .font_family(UI_FONT)
            .bg(bg)
            .text_color(fg)
            .flex()
            .flex_col()
            .child(title_bar)
            .child(header)
            .child(body.overflow_y_scrollbar().id("confirm-popup-body"))
            .child(footer)
    }
}

pub(super) struct ProgressPopup {
    main_window: AnyWindowHandle,
    main_view: WeakEntity<MainView>,
    dark: bool,
    targets: ProgressTargets,
    records: HashMap<String, Record>,
    tab: usize,
    show_segments: bool,
    rate_in: Entity<InputState>,
    rate_status: String,
    last_title: String,
    speed_history: HashMap<String, VecDeque<u64>>,
    done_action: DoneAction,
    power_countdown: Option<PowerCountdown>,
}

impl ProgressPopup {
    #[allow(clippy::too_many_arguments)]
    fn new(
        main_window: AnyWindowHandle,
        main_view: WeakEntity<MainView>,
        dark: bool,
        targets: ProgressTargets,
        records: HashMap<String, Record>,
        done_action: DoneAction,
        power_countdown: Option<PowerCountdown>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        sync_titlebar_theme(w, dark);
        w.set_window_title("下载进度 · Anything Downloader");
        desktop::show_window_raw(w);

        let rate_in = cx.new(|cx| InputState::new(w, cx).placeholder("输入限速值（单位 KB/s）"));
        let main_close = main_view.clone();
        w.on_window_should_close(cx, move |_w, cx| {
            let main_c = main_close.clone();
            cx.defer(move |cx| {
                let _ = main_c.update(cx, |main, _| {
                    main.popups.progress = None;
                    main.popups.progress_opening = false;
                });
            });
            true
        });

        let own_win = w.window_handle().window_id();
        cx.observe_keystrokes(move |this, ev, w, cx| {
            if w.window_handle().window_id() != own_win {
                return;
            }
            if ev.keystroke.key == "escape" {
                if w.has_active_dialog(cx) {
                    w.close_dialog(cx);
                    return;
                }
                let _ = this.main_view.update(cx, |main, _| {
                    main.popups.progress = None;
                    main.popups.progress_opening = false;
                });
                w.remove_window();
            }
        })
        .detach();

        let mut speed_history: HashMap<String, VecDeque<u64>> = HashMap::new();
        for rec in records.values() {
            if rec.status == 1 {
                let mut hist = VecDeque::with_capacity(SPARK_SAMPLES);
                hist.push_back(0);
                if rec.bps > 0 {
                    hist.push_back(rec.bps);
                }
                speed_history.insert(rec.id.clone(), hist);
            }
        }

        let mut popup = Self {
            main_window,
            main_view,
            dark,
            targets,
            records,
            tab: 0,
            show_segments: false,
            rate_in,
            rate_status: String::new(),
            last_title: String::new(),
            speed_history,
            done_action,
            power_countdown,
        };
        popup.refresh_title(w);
        popup
    }

    fn selected_record(&self) -> Option<&Record> {
        let id = self.targets.selected.as_deref()?;
        self.records.get(id)
    }

    fn refresh_title(&mut self, w: &mut Window) {
        let next = if let Some(rec) = self.selected_record() {
            if rec.status == 4 {
                format!("已完成 {} · Anything Downloader", rec.name)
            } else if rec.status == 5 {
                format!("失败 {} · Anything Downloader", rec.name)
            } else if rec.status == 3 {
                format!("已暂停 {}% {} · Anything Downloader", rec.percent, rec.name)
            } else {
                format!("{}% {} · Anything Downloader", rec.percent, rec.name)
            }
        } else {
            "下载进度 · Anything Downloader".to_string()
        };
        if next != self.last_title {
            self.last_title = next.clone();
            w.set_window_title(&next);
        }
    }

    fn sync_state(
        &mut self,
        targets: ProgressTargets,
        records: HashMap<String, Record>,
        done_action: DoneAction,
        power_countdown: Option<PowerCountdown>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        for rec in records.values() {
            if rec.status == 1 {
                let hist = self.speed_history.entry(rec.id.clone()).or_default();
                if hist.is_empty() && rec.bps > 0 {
                    hist.push_back(0);
                }
                if hist.len() >= SPARK_SAMPLES {
                    hist.pop_front();
                }
                hist.push_back(rec.bps);
            }
        }
        self.targets = targets;
        self.records = records;
        self.done_action = done_action;
        self.power_countdown = power_countdown;
        if let Some(rec) = self.selected_record()
            && matches!(rec.status, 4..=6)
            && self.tab != 0
        {
            self.tab = 0;
        }
        self.refresh_title(w);
        cx.notify();
    }

    fn open_main_window(&self) -> AnyWindowHandle {
        self.main_window
    }

    fn control_selected(&mut self, next: usize, cx: &mut Context<Self>) {
        let Some(id) = self.targets.selected.clone() else {
            return;
        };
        let _ = self.main_view.update(cx, |main, _| {
            if let Some(&idx) = main.index.get(&id) {
                main.control(idx, next);
            }
        });
        cx.notify();
    }

    fn open_folder(&self, cx: &mut Context<Self>) {
        let Some(rec) = self.selected_record() else {
            return;
        };
        let dir = rec.dir.clone();
        let name = rec.name.clone();
        if dir.trim().is_empty() {
            return;
        }
        let _ = self.main_view.update(cx, |main, _| {
            main.job(move |_eng, _ui| async move {
                let _ = tokio::task::spawn_blocking(move || {
                    desktop::reveal_path_blocking(&dir, Some(&name))
                })
                .await;
            });
        });
    }

    fn apply_rate(&mut self, rate_bps: Option<u64>, cx: &mut Context<Self>) {
        let Some(id) = self.targets.selected.clone() else {
            return;
        };
        let label = match rate_bps {
            None => "已恢复默认限速",
            Some(0) => "已设置为不限速",
            Some(_) => "已应用单任务限速",
        };
        let ok = self
            .main_view
            .update(cx, |main, _| {
                main.job(move |engine, ui| async move {
                    let ok = engine.set_task_rate(&id, rate_bps).await.is_ok();
                    ui.post(move |main, _, cx| {
                        if let Some(h) = &main.popups.progress {
                            let view = h.view.clone();
                            let _ = h.window.update(cx, |_, _, cx| {
                                view.update(cx, |v, cx| {
                                    v.rate_status = if ok {
                                        label.into()
                                    } else {
                                        "设置限速失败（仅运行中任务生效）".into()
                                    };
                                    cx.notify();
                                });
                            });
                        }
                    });
                })
            })
            .unwrap_or(false);
        self.rate_status = if ok {
            "正在应用限速...".into()
        } else {
            "后台繁忙，请稍后重试".into()
        };
        cx.notify();
    }

    fn close_popup(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let _ = self.main_view.update(cx, |main, _| {
            main.popups.progress = None;
            main.popups.progress_opening = false;
        });
        w.remove_window();
    }
}

impl Render for ProgressPopup {
    fn render(&mut self, _w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let dark = self.dark;
        let bg = cx.theme().muted;
        let fg = cx.theme().foreground;
        let muted = cx.theme().muted_foreground;
        let border = cx.theme().border;
        let header_bg = cx.theme().title_bar;
        let primary = cx.theme().primary;
        let success = cx.theme().success;
        let danger = cx.theme().danger;
        let track = cx.theme().secondary;
        let view = cx.entity().clone();
        let rec_opt = self.selected_record().cloned();

        let mut top = div()
            .flex()
            .flex_col()
            .gap(px(10.0))
            .px(px(18.0))
            .py(px(12.0))
            .bg(header_bg)
            .border_b_1()
            .border_color(border)
            .flex_shrink_0();

        if self.targets.tasks.len() > 1 {
            let mut pills = line();
            for item in &self.targets.tasks {
                let tid = item.id.clone();
                let active = self.targets.selected.as_deref() == Some(tid.as_str());
                let v = view.clone();
                pills = pills.child(popup_btn(
                    format!("pp-task-{tid}"),
                    item.label.clone(),
                    active,
                    false,
                    move |_, cx| {
                        let id = tid.clone();
                        v.update(cx, |s, cx| {
                            s.targets.select(&id);
                            s.rate_status.clear();
                            let _ = s.main_view.update(cx, |main, _| {
                                main.popups.targets.select(&id);
                            });
                            cx.notify();
                        });
                    },
                ));
            }
            top = top.child(pills);
        }

        let (name_title, url_sub, terminal) = if let Some(r) = &rec_opt {
            (r.name.clone(), short_url(&r.url), matches!(r.status, 4..=6))
        } else {
            ("等待下载任务...".into(), String::new(), false)
        };
        let v_tab = view.clone();
        let mut tabs = line().child(
            TabBar::new("pp-tabs")
                .segmented()
                .selected_index(self.tab)
                .on_click(move |ix: &usize, _, cx| {
                    let next = *ix;
                    v_tab.update(cx, |s, cx| {
                        s.tab = next;
                        cx.notify();
                    });
                })
                .child(Tab::new().label("传输进度"))
                .child(Tab::new().label("单任务限速").disabled(terminal)),
        );
        if let Some(r) = &rec_opt {
            tabs = tabs.child(status_tag_for(r.status, r.phase.clone()));
        }

        top = top
            .child(
                div()
                    .text_size(px(17.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(fg)
                    .truncate()
                    .child(name_title),
            )
            .when(!url_sub.is_empty(), |el| {
                el.child(
                    div()
                        .text_size(px(12.0))
                        .text_color(muted)
                        .truncate()
                        .child(url_sub),
                )
            })
            .child(tabs);

        let mut body = div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .px(px(18.0))
            .pt(px(16.0))
            .pb(px(24.0))
            .gap(px(14.0));

        if let Some(pc) = self.power_countdown {
            let v_abort = view.clone();
            body = body.child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(div().flex_1().min_w_0().child(Alert::warning(
                        "pp-power-countdown",
                        format!(
                            "全部下载已完成，将在 {} 秒后{}",
                            pc.remaining_secs,
                            pc.action.label()
                        ),
                    )))
                    .child(popup_btn(
                        "pp-power-abort",
                        "立即取消",
                        false,
                        false,
                        move |_, cx| {
                            v_abort.update(cx, |s, cx| {
                                s.power_countdown = None;
                                let _ = s.main_view.update(cx, |main, cx| {
                                    main.cancel_power_countdown(cx);
                                });
                                cx.notify();
                            });
                        },
                    )),
            );
        }

        if let Some(rec) = &rec_opt {
            if self.tab == 0 {
                let total_txt = rec.total.map_or_else(|| "—".into(), fmt_size);
                let dl_txt = format!("{}（{}%）", fmt_size(rec.downloaded), rec.percent);
                let speed_txt = if rec.status == 1 || rec.bps > 0 {
                    format!("{}/s", fmt_size(rec.bps))
                } else {
                    "—".into()
                };
                let eta_txt = if rec.status == 1 {
                    fmt_eta(rec.downloaded, rec.total, rec.bps)
                } else {
                    "—".into()
                };
                let resume_txt = if !rec.segments.is_empty() {
                    format!("支持（{} 线程）", rec.segments.len())
                } else if rec.status == 4 {
                    "已完成".into()
                } else {
                    "—".into()
                };
                let mono_val = |v: String| {
                    div()
                        .font_family(MONO_FONT)
                        .text_size(px(12.5))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(fg)
                        .truncate()
                        .child(v)
                        .into_any_element()
                };
                let metric_card = panel(cx).child(
                    DescriptionList::horizontal()
                        .bordered(false)
                        .columns(2)
                        .label_width(px(68.0))
                        .small()
                        .item("当前状态", rec.phase.clone(), 1)
                        .child(DescriptionItem::new("文件大小").value(mono_val(total_txt)))
                        .child(DescriptionItem::new("已下载").value(mono_val(dl_txt)))
                        .child(DescriptionItem::new("当前速度").value(mono_val(speed_txt)))
                        .child(DescriptionItem::new("预计剩余").value(mono_val(eta_txt)))
                        .item("断点续传", resume_txt, 1),
                );

                let bar_color = match rec.status {
                    4 => success,
                    5 => danger,
                    1 => primary,
                    _ => muted,
                };
                let spark_el = (rec.status == 1)
                    .then(|| self.speed_history.get(&rec.id))
                    .flatten()
                    .filter(|h| !h.is_empty())
                    .map(|hist| {
                        let vals: Vec<u64> = hist.iter().copied().collect();
                        let peak = vals.iter().copied().max().unwrap_or(0);
                        let data = build_speed_series(&vals);
                        let fill_grad = linear_gradient(
                            180.,
                            linear_color_stop(primary.opacity(if dark { 0.34 } else { 0.22 }), 0.),
                            linear_color_stop(primary.opacity(0.02), 1.),
                        );
                        let chart = AreaChart::new(data)
                            .id("pp-speed-area-chart")
                            .x(|d: &(SharedString, f64)| d.0.clone())
                            .y(|d: &(SharedString, f64)| d.1)
                            .name("下载速率")
                            .stroke(primary)
                            .fill(fill_grad)
                            .natural()
                            .x_axis(false)
                            .grid(true)
                            .grid_dashed(false)
                            .y_tick_count(3)
                            .y_padding(8.0, 4.0)
                            .appear(false)
                            .tooltip_value(|_, _, v| {
                                SharedString::from(format!("{}/s", fmt_size(v.max(0.0) as u64)))
                            });
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(6.0))
                            .pt(px(6.0))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .text_size(px(11.0))
                                    .text_color(muted)
                                    .child("实时速率曲线")
                                    .child(format!(
                                        "当前 {}/s · 峰值 {}/s",
                                        fmt_size(rec.bps),
                                        fmt_size(peak)
                                    )),
                            )
                            .child(
                                div()
                                    .w_full()
                                    .h(px(72.0))
                                    .rounded(px(6.0))
                                    .bg(bg)
                                    .border_1()
                                    .border_color(border)
                                    .overflow_hidden()
                                    .child(chart),
                            )
                    });
                let prog_card = panel(cx)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_3()
                            .child(
                                div().flex_1().child(
                                    Progress::new("pp-main-prog")
                                        .large()
                                        .value(rec.percent as f32)
                                        .color(bar_color),
                                ),
                            )
                            .child(
                                div()
                                    .w(px(46.0))
                                    .text_right()
                                    .font_family(MONO_FONT)
                                    .text_size(px(14.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(fg)
                                    .child(format!("{}%", rec.percent)),
                            ),
                    )
                    .children(spark_el);
                body = body.child(metric_card).child(prog_card);

                if !rec.error.is_empty() {
                    body = body.child(Alert::error(
                        "pp-err",
                        SharedString::from(format!("错误：{}", rec.error)),
                    ));
                }
                if rec.status == 4 && !rec.dir.is_empty() {
                    body = body.child(
                        panel(cx)
                            .child(Label::new("保存目录").text_xs().text_color(muted))
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(fg)
                                    .truncate()
                                    .child(rec.dir.clone()),
                            ),
                    );
                }

                if !rec.segments.is_empty()
                    && let Some(total) = rec.total.filter(|&t| t > 0)
                {
                    let mut map_bar = div()
                        .w_full()
                        .h(px(10.0))
                        .rounded(px(4.0))
                        .bg(cx.theme().background)
                        .overflow_hidden()
                        .flex()
                        .flex_row()
                        .gap(px(2.0));
                    for seg in &rec.segments {
                        let span = seg.end.saturating_sub(seg.start).max(1);
                        let frac = (seg.written as f32 / span as f32).clamp(0.0, 1.0);
                        let seg_color = if rec.status == 4 || seg.written >= span {
                            success
                        } else {
                            primary
                        };
                        map_bar = map_bar.child(
                            div()
                                .h_full()
                                .flex_grow(span as f32)
                                .bg(track)
                                .overflow_hidden()
                                .child(div().h_full().bg(seg_color).w(relative(frac))),
                        );
                    }
                    let mut seg_rows = div().flex().flex_col().gap_1().pt_2();
                    for (i, seg) in rec.segments.iter().enumerate() {
                        let span = seg.end.saturating_sub(seg.start);
                        let pct = if span > 0 {
                            (seg.written as f32 / span as f32 * 100.0).min(100.0)
                        } else {
                            0.0
                        };
                        seg_rows = seg_rows.child(
                            div()
                                .flex()
                                .items_center()
                                .justify_between()
                                .gap_2()
                                .text_size(px(11.0))
                                .text_color(muted)
                                .child(format!("#{} · 偏移 {}", i + 1, fmt_size(seg.start)))
                                .child(format!(
                                    "{} / {}（{pct:.0}%）",
                                    fmt_size(seg.written),
                                    fmt_size(span)
                                ))
                                .child(
                                    div()
                                        .text_color(if seg.written >= span && span > 0 {
                                            success
                                        } else {
                                            fg
                                        })
                                        .child(seg_status_label(rec.status, seg.written, span)),
                                ),
                        );
                    }
                    let seg_card = panel(cx).child(
                        Collapsible::new()
                            .open(self.show_segments)
                            .motion_id("pp-seg-collapsible")
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap_2()
                                    .child(
                                        Label::new(format!(
                                            "分段进度（{} 线程 · 总计 {}）",
                                            rec.segments.len(),
                                            fmt_size(total)
                                        ))
                                        .text_xs()
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(muted),
                                    )
                                    .child(map_bar),
                            )
                            .content(seg_rows),
                    );
                    body = body.child(seg_card);
                }
            } else {
                let mut preset_row = line();
                for (id, label, bps) in RATE_PRESETS {
                    let v = view.clone();
                    preset_row =
                        preset_row.child(popup_btn(id, label, false, false, move |_, cx| {
                            v.update(cx, |s, cx| s.apply_rate(bps, cx));
                        }));
                }
                let v_apply = view.clone();
                body = body.child(
                    panel(cx)
                        .child(
                            Label::new("单任务限速（仅对该任务生效，支持下载中实时调整）")
                                .text_xs()
                                .text_color(muted),
                        )
                        .child(preset_row)
                        .child(
                            line()
                                .child(div().flex_1().min_w_0().child(field_input(&self.rate_in)))
                                .child(popup_btn(
                                    "pp-rate-apply",
                                    "应用 KB/s",
                                    true,
                                    false,
                                    move |_, cx| {
                                        v_apply.update(cx, |s, cx| {
                                            let raw = s.rate_in.read(cx).value().trim().to_string();
                                            match raw.parse::<u64>() {
                                                Ok(kb) => {
                                                    s.apply_rate(Some(kb.saturating_mul(1024)), cx)
                                                }
                                                Err(_) => {
                                                    s.rate_status = "请输入有效的非负整数".into();
                                                    cx.notify();
                                                }
                                            }
                                        });
                                    },
                                )),
                        )
                        .when(!self.rate_status.is_empty(), |el| {
                            el.child(
                                Label::new(self.rate_status.clone())
                                    .text_xs()
                                    .text_color(muted),
                            )
                        }),
                );
            }
        } else {
            body = body.child(
                panel(cx).child(
                    Label::new("当前没有正在追踪的任务。")
                        .text_sm()
                        .text_color(muted),
                ),
            );
        }

        let v_main = view.clone();
        let v_seg = view.clone();
        let v_done = view.clone();
        let mut left_actions = div()
            .flex()
            .items_center()
            .gap_2()
            .child(popup_btn(
                "pp-open-main",
                "打开主界面",
                false,
                false,
                move |_, cx| {
                    let main_w = v_main.read(cx).open_main_window();
                    let _ = main_w.update(cx, |_, w, _| {
                        desktop::show_window_raw(w);
                    });
                },
            ))
            .child(popup_btn(
                "pp-done-action",
                self.done_action.label(),
                self.done_action != DoneAction::None,
                false,
                move |_, cx| {
                    v_done.update(cx, |s, cx| {
                        let next = s.done_action.next();
                        s.done_action = next;
                        let _ = s.main_view.update(cx, |main, cx| {
                            main.popups.done_action = next;
                            if next.power_action().is_some() {
                                main.notice = format!(
                                    "已设置{}（仅在所有任务结束后触发，含 30 秒倒计时）",
                                    next.label()
                                );
                            }
                            if next != DoneAction::AutoClose {
                                main.save_setting_kv("after_done", next.as_setting().to_string());
                            }
                            cx.notify();
                        });
                        cx.notify();
                    });
                },
            ));
        if self.tab == 0 && rec_opt.as_ref().is_some_and(|r| !r.segments.is_empty()) {
            left_actions = left_actions.child(
                popup_btn(
                    "pp-toggle-seg",
                    if self.show_segments {
                        "收起明细"
                    } else {
                        "分段明细"
                    },
                    false,
                    false,
                    move |_, cx| {
                        v_seg.update(cx, |s, cx| {
                            s.show_segments = !s.show_segments;
                            cx.notify();
                        });
                    },
                )
                .icon(if self.show_segments {
                    LucideIcon::ChevronUp
                } else {
                    LucideIcon::ChevronDown
                }),
            );
        }

        let mut right_actions = div().flex().items_center().gap_2();
        if let Some(rec) = &rec_opt {
            match rec.status {
                1 | 2 => {
                    let v_pause = view.clone();
                    let v_cancel = view.clone();
                    let cancel_name = rec.name.clone();
                    let v_hide = view;
                    right_actions = right_actions
                        .child(popup_btn(
                            "pp-pause",
                            "暂停",
                            false,
                            false,
                            move |_, cx| {
                                v_pause.update(cx, |s, cx| s.control_selected(3, cx));
                            },
                        ))
                        .child(popup_btn(
                            "pp-cancel",
                            "取消",
                            false,
                            false,
                            move |w, cx| {
                                let vc = v_cancel.clone();
                                let desc = format!(
                                    "确定要取消下载「{cancel_name}」吗？已写入的临时进度将被中止。"
                                );
                                w.open_alert_dialog(cx, move |alert, _, _| {
                                    let v_ok = vc.clone();
                                    alert
                                        .confirm()
                                        .centered()
                                        .title("确认取消下载")
                                        .description(desc.clone())
                                        .ok_text("确认取消")
                                        .ok_variant(ButtonVariant::Danger)
                                        .cancel_text("保留")
                                        .on_ok(move |_, _, cx| {
                                            v_ok.update(cx, |s, cx| s.control_selected(6, cx));
                                            true
                                        })
                                });
                            },
                        ))
                        .child(popup_btn(
                            "pp-close",
                            "隐藏",
                            false,
                            false,
                            move |w, cx| {
                                v_hide.update(cx, |s, cx| s.close_popup(w, cx));
                            },
                        ));
                }
                3 => {
                    let v_res = view.clone();
                    let v_close = view;
                    right_actions = right_actions
                        .child(popup_btn(
                            "pp-resume",
                            "恢复下载",
                            true,
                            false,
                            move |_, cx| {
                                v_res.update(cx, |s, cx| s.control_selected(1, cx));
                            },
                        ))
                        .child(popup_btn(
                            "pp-close",
                            "关闭",
                            false,
                            false,
                            move |w, cx| {
                                v_close.update(cx, |s, cx| s.close_popup(w, cx));
                            },
                        ));
                }
                4 => {
                    let v_dir = view.clone();
                    let v_close = view;
                    right_actions = right_actions
                        .child(popup_btn(
                            "pp-open-dir",
                            "打开目录",
                            true,
                            false,
                            move |_, cx| {
                                v_dir.update(cx, |s, cx| s.open_folder(cx));
                            },
                        ))
                        .child(popup_btn(
                            "pp-close",
                            "关闭",
                            false,
                            false,
                            move |w, cx| {
                                v_close.update(cx, |s, cx| s.close_popup(w, cx));
                            },
                        ));
                }
                _ => {
                    let v_retry = view.clone();
                    let v_close = view;
                    right_actions = right_actions
                        .child(popup_btn(
                            "pp-retry",
                            "重试",
                            true,
                            false,
                            move |_, cx| {
                                v_retry.update(cx, |s, cx| s.control_selected(1, cx));
                            },
                        ))
                        .child(popup_btn(
                            "pp-close",
                            "关闭",
                            false,
                            false,
                            move |w, cx| {
                                v_close.update(cx, |s, cx| s.close_popup(w, cx));
                            },
                        ));
                }
            }
        } else {
            let v_close = view;
            right_actions = right_actions.child(popup_btn(
                "pp-close",
                "关闭",
                false,
                false,
                move |w, cx| {
                    v_close.update(cx, |s, cx| s.close_popup(w, cx));
                },
            ));
        }

        let footer = div()
            .flex()
            .items_center()
            .justify_between()
            .gap_2()
            .px_4()
            .py_3()
            .bg(header_bg)
            .border_t_1()
            .border_color(border)
            .flex_shrink_0()
            .child(left_actions)
            .child(right_actions);

        let title_bar = TitleBar::new().child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(img(brand_logo()).w(px(16.0)).h(px(16.0)).rounded(px(4.0)))
                .child(
                    Label::new("下载进度")
                        .text_size(px(12.5))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(fg),
                )
                .child(Tag::secondary().xsmall().child("独立弹窗")),
        );

        let animated_body = EffectTransition::new(std::time::Duration::from_millis(120))
            .ease(ease_out_cubic)
            .fade(0.88, 1.0)
            .apply(
                body.overflow_y_scrollbar().id("progress-popup-body"),
                ("pp-tab-body", self.tab),
            );

        div()
            .size_full()
            .font_family(UI_FONT)
            .bg(bg)
            .text_color(fg)
            .flex()
            .flex_col()
            .child(title_bar)
            .child(top)
            .child(animated_body)
            .child(footer)
    }
}

impl MainView {
    pub(super) fn open_confirm_popup(&mut self, cx: &mut Context<Self>) {
        if self.service.is_none() {
            return;
        }
        let Some(snap) = self.next_confirm_snapshot(cx) else {
            return;
        };
        if let Some(h) = &self.popups.confirm {
            let view = h.view.clone();
            let alive = h
                .window
                .update(cx, |_, w, cx| {
                    desktop::show_window_raw(w);
                    view.update(cx, |v, cx| v.load_snapshot(snap.clone(), w, cx));
                })
                .is_ok();
            if alive {
                return;
            }
            self.popups.confirm = None;
        }
        if self.popups.confirm_opening {
            return;
        }
        self.popups.confirm_opening = true;
        let main_view = cx.entity().downgrade();
        let dark = self.dark;
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::centered(None, size(px(600.0), px(520.0)), cx)),
            window_min_size: Some(size(px(460.0), px(410.0))),
            focus: true,
            show: true,
            ..TitleBar::window_options()
        };
        let open_task = gpui_kit::open_window(options, cx, move |w, cx| {
            cx.new(|cx| ConfirmPopup::new(main_view.clone(), dark, snap.clone(), w, cx))
        });
        let main_done = cx.entity().downgrade();
        cx.spawn(async move |_, cx| {
            let res = open_task.await;
            cx.update(|cx| {
                let _ = main_done.update(cx, |main, _| {
                    main.popups.confirm_opening = false;
                    match res {
                        Ok((window, view)) => {
                            main.popups.confirm = Some(PopupHandle { window, view });
                        }
                        _ => {
                            main.notice = "独立确认弹窗打开失败，请在浏览器扩展页确认".into();
                        }
                    }
                });
            });
        })
        .detach();
    }

    pub(super) fn deliver_confirm_probe(
        &mut self,
        bid: u64,
        res: Result<ProbeInfo, String>,
        cx: &mut Context<Self>,
    ) {
        if let Some(h) = &self.popups.confirm {
            let view = h.view.clone();
            let _ = h.window.update(cx, |_, _, cx| {
                view.update(cx, |v, cx| {
                    if v.batch_id != bid {
                        return;
                    }
                    v.probing = false;
                    match res {
                        Ok(info) => {
                            v.probe_err = None;
                            v.probe = Some(info);
                        }
                        Err(err) => {
                            v.probe_err = Some(err);
                        }
                    }
                    cx.notify();
                });
            });
        }
    }

    fn tracked_records_snapshot(&self) -> HashMap<String, Record> {
        let mut map = HashMap::new();
        for t in &self.popups.targets.tasks {
            if let Some(&idx) = self.index.get(&t.id)
                && let Some(rec) = self.records.get(idx)
            {
                map.insert(t.id.clone(), rec.clone());
            }
        }
        map
    }

    pub(super) fn sync_progress_popup(&mut self, cx: &mut Context<Self>) {
        let Some(h) = &self.popups.progress else {
            return;
        };
        let ids: Vec<String> = self
            .popups
            .targets
            .tasks
            .iter()
            .map(|t| t.id.clone())
            .collect();
        for id in ids {
            if let Some(&idx) = self.index.get(&id)
                && let Some(rec) = self.records.get(idx).cloned()
            {
                self.popups.targets.sync_record(&rec);
            }
        }
        let targets = self.popups.targets.clone();
        let records = self.tracked_records_snapshot();
        let done_action = self.popups.done_action;
        let power_countdown = self.popups.power_countdown;
        let win = h.window;
        if !cx.windows().contains(&win) {
            self.popups.progress = None;
            return;
        }
        let view = h.view.clone();
        if win
            .update(cx, |_, w, cx| {
                let targets_c = targets.clone();
                let records_c = records.clone();
                view.update(cx, |v, cx| {
                    v.sync_state(targets_c, records_c, done_action, power_countdown, w, cx)
                });
            })
            .is_err()
        {
            cx.defer(move |cx| {
                let _ = win.update(cx, |_, w, cx| {
                    view.update(cx, |v, cx| {
                        v.sync_state(targets, records, done_action, power_countdown, w, cx)
                    });
                });
            });
        }
    }

    pub(super) fn handle_completed_task(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(&idx) = self.index.get(id) else {
            return;
        };
        let Some(rec) = self.records.get(idx).cloned() else {
            return;
        };
        let action = self.popups.done_action;
        match action {
            DoneAction::AutoClose => {
                if let Some(h) = self.popups.progress.take() {
                    self.popups.progress_opening = false;
                    let _ = h.window.update(cx, |_, w, _| w.remove_window());
                }
            }
            DoneAction::OpenFolder => {
                if !rec.dir.trim().is_empty() {
                    let dir = rec.dir.clone();
                    let name = rec.name.clone();
                    let _ = self.job(move |_eng, _ui| async move {
                        let _ = tokio::task::spawn_blocking(move || {
                            desktop::reveal_path_blocking(&dir, Some(&name))
                        })
                        .await;
                    });
                }
            }
            DoneAction::Sleep | DoneAction::Shutdown => {
                if let Some(power) = action.power_action()
                    && should_trigger_power_action(&self.records, id)
                {
                    let done_id = id.to_string();
                    let _ = self.job(move |engine, ui| async move {
                        let unfinished = [
                            dl_model::TaskStatus::Queued,
                            dl_model::TaskStatus::Probing,
                            dl_model::TaskStatus::Downloading,
                            dl_model::TaskStatus::Paused,
                            dl_model::TaskStatus::WaitingRetry,
                            dl_model::TaskStatus::Merging,
                            dl_model::TaskStatus::Verifying,
                            dl_model::TaskStatus::Decrypting,
                        ];
                        let mut busy = false;
                        for st in unfinished {
                            if let Ok(list) = engine.list_tasks(Some(st)).await
                                && list.iter().any(|t| t.id != done_id)
                            {
                                busy = true;
                                break;
                            }
                        }
                        if !busy {
                            ui.post(move |s, _w, cx| {
                                if s.popups.done_action.power_action() == Some(power)
                                    && should_trigger_power_action(&s.records, &done_id)
                                {
                                    s.popups.power_countdown = Some(PowerCountdown {
                                        action: power,
                                        remaining_secs: 30,
                                        sub_ticks: 0,
                                    });
                                    s.notice = format!(
                                        "全部下载已完成，将在 30 秒后{}（可随时取消）",
                                        power.label()
                                    );
                                    s.sync_progress_popup(cx);
                                }
                            });
                        }
                    });
                }
            }
            DoneAction::None => {}
        }
        if action != DoneAction::AutoClose && self.popups.auto_completed {
            self.popups
                .completed_queue
                .push(completed_popup::CompletedFile::from_record(&rec), true);
            self.open_or_sync_completed_popup(cx, true);
        }
    }

    pub(super) fn cancel_power_countdown(&mut self, cx: &mut Context<Self>) {
        if self.popups.power_countdown.take().is_some() {
            self.notice = "已取消自动关机/休眠倒计时".into();
            self.sync_progress_popup(cx);
            cx.notify();
        }
    }

    pub(super) fn tick_power_countdown(&mut self, cx: &mut Context<Self>) {
        let Some(mut pc) = self.popups.power_countdown else {
            return;
        };
        if self.records.iter().any(|r| r.status == 1) {
            self.popups.power_countdown = None;
            self.notice = "检测到新任务运行，已自动取消关机/休眠倒计时".into();
            self.sync_progress_popup(cx);
            cx.notify();
            return;
        }
        pc.sub_ticks = pc.sub_ticks.saturating_add(1);
        if pc.sub_ticks < 10 {
            self.popups.power_countdown = Some(pc);
            return;
        }
        pc.sub_ticks = 0;
        if pc.remaining_secs > 1 {
            pc.remaining_secs -= 1;
            self.popups.power_countdown = Some(pc);
            self.sync_progress_popup(cx);
            cx.notify();
        } else {
            let action = pc.action;
            self.popups.power_countdown = None;
            self.sync_progress_popup(cx);
            let _ = self.job(move |_eng, ui| async move {
                let res =
                    tokio::task::spawn_blocking(move || desktop::execute_power_action(action))
                        .await
                        .unwrap_or_else(|_| Err("执行电源动作任务异常".into()));
                ui.post(move |s, _w, cx| {
                    match res {
                        Ok(()) => {
                            s.notice = format!("已触发{}指令", action.label());
                        }
                        Err(err) => {
                            s.notice = err;
                        }
                    }
                    cx.notify();
                });
            });
            cx.notify();
        }
    }

    pub(super) fn open_or_sync_progress_popup(&mut self, cx: &mut Context<Self>, raise: bool) {
        if self.service.is_none() {
            return;
        }
        let Some(main_window) = self.popups.main_window else {
            return;
        };
        if let Some(h) = &self.popups.progress {
            let targets = self.popups.targets.clone();
            let records = self.tracked_records_snapshot();
            let done_action = self.popups.done_action;
            let power_countdown = self.popups.power_countdown;
            let view = h.view.clone();
            let alive = h
                .window
                .update(cx, |_, w, cx| {
                    if raise {
                        desktop::show_window_raw(w);
                    }
                    view.update(cx, |v, cx| {
                        v.sync_state(targets, records, done_action, power_countdown, w, cx)
                    });
                })
                .is_ok();
            if alive {
                return;
            }
            self.popups.progress = None;
        }
        if self.popups.progress_opening {
            return;
        }
        self.popups.progress_opening = true;
        let main_view = cx.entity().downgrade();
        let dark = self.dark;
        let targets = self.popups.targets.clone();
        let records = self.tracked_records_snapshot();
        let done_action = self.popups.done_action;
        let power_countdown = self.popups.power_countdown;
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::centered(None, size(px(640.0), px(590.0)), cx)),
            window_min_size: Some(size(px(500.0), px(430.0))),
            focus: raise,
            show: true,
            ..TitleBar::window_options()
        };
        let open_task = gpui_kit::open_window(options, cx, move |w, cx| {
            cx.new(|cx| {
                ProgressPopup::new(
                    main_window,
                    main_view.clone(),
                    dark,
                    targets.clone(),
                    records.clone(),
                    done_action,
                    power_countdown,
                    w,
                    cx,
                )
            })
        });
        let main_done = cx.entity().downgrade();
        cx.spawn(async move |_, cx| {
            let res = open_task.await;
            cx.update(|cx| {
                let _ = main_done.update(cx, |main, cx| {
                    main.popups.progress_opening = false;
                    match res {
                        Ok((window, view)) => {
                            main.popups.progress = Some(PopupHandle { window, view });
                            main.sync_progress_popup(cx);
                        }
                        _ => {
                            main.notice = "独立进度弹窗打开失败".into();
                        }
                    }
                });
            });
        })
        .detach();
    }

    pub(super) fn open_progress_popup_for_idx(&mut self, idx: usize, cx: &mut Context<Self>) {
        let Some(rec) = self.records.get(idx) else {
            return;
        };
        self.popups.targets.track(&rec.id, &rec.name, true);
        self.popups.targets.sync_record(rec);
        self.open_or_sync_progress_popup(cx, true);
    }
}

#[cfg(test)]
mod tests {
    use super::{DoneAction, ProgressTargets, build_speed_series, fmt_eta};

    #[test]
    fn done_action_cycles_cleanly() {
        assert_eq!(DoneAction::None.next(), DoneAction::OpenFolder);
        assert_eq!(DoneAction::OpenFolder.next(), DoneAction::AutoClose);
        assert_eq!(DoneAction::AutoClose.next(), DoneAction::Sleep);
        assert_eq!(DoneAction::Sleep.next(), DoneAction::Shutdown);
        assert_eq!(DoneAction::Shutdown.next(), DoneAction::None);
        assert_eq!(DoneAction::from_setting(Some("sleep")), DoneAction::Sleep);
        assert_eq!(
            DoneAction::from_setting(Some("shutdown")),
            DoneAction::Shutdown
        );
        assert_eq!(DoneAction::from_setting(None), DoneAction::None);
        assert_eq!(
            DoneAction::Sleep.power_action(),
            Some(super::desktop::PowerAction::Sleep)
        );
        assert_eq!(DoneAction::OpenFolder.power_action(), None);
    }

    #[test]
    fn speed_series_normalizes_empty_single_and_multi() {
        assert!(build_speed_series(&[]).is_empty());

        let single = build_speed_series(&[1024]);
        assert_eq!(single.len(), 2);
        assert_eq!(single[0].0.as_ref(), "0");
        assert_eq!(single[0].1, 0.0);
        assert_eq!(single[1].0.as_ref(), "1");
        assert_eq!(single[1].1, 1024.0);

        let multi = build_speed_series(&[100, 300, 200]);
        assert_eq!(multi.len(), 3);
        assert_eq!(multi[0].0.as_ref(), "1");
        assert_eq!(multi[1].1, 300.0);
        assert_eq!(multi[2].0.as_ref(), "3");
        assert_eq!(multi[2].1, 200.0);
    }

    #[test]
    fn progress_targets_track_select_and_replace_finished() {
        let mut t = ProgressTargets::default();
        t.track("a", "alpha.bin", false);
        assert_eq!(t.selected.as_deref(), Some("a"));
        t.tasks[0].idle = true;
        t.track("b", "beta.bin", false);
        assert_eq!(t.tasks.len(), 2);
        assert_eq!(t.selected.as_deref(), Some("b"));
        t.select("a");
        assert_eq!(t.selected.as_deref(), Some("a"));
        t.remove("a");
        assert_eq!(t.selected.as_deref(), Some("b"));
        t.remove("b");
        assert!(t.selected.is_none());
    }

    #[test]
    fn eta_formatting_handles_zero_done_and_units() {
        assert_eq!(fmt_eta(0, None, 1024), "—");
        assert_eq!(fmt_eta(100, Some(100), 1024), "—");
        assert_eq!(fmt_eta(50, Some(100), 0), "—");
        assert_eq!(fmt_eta(0, Some(5000), 1000), "5s");
        assert_eq!(fmt_eta(0, Some(125_000), 1000), "2m 5s");
        assert_eq!(fmt_eta(0, Some(3_720_000), 1000), "1h 2m");
    }
}
