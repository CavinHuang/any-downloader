use super::*;
use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::atomic::{AtomicBool, Ordering};

const MAX_TRACKED_PROGRESS: usize = 32;
const SPARK_SAMPLES: usize = 36;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum DoneAction {
    #[default]
    None,
    OpenFolder,
    AutoClose,
}

impl DoneAction {
    pub(crate) fn next(self) -> Self {
        match self {
            Self::None => Self::OpenFolder,
            Self::OpenFolder => Self::AutoClose,
            Self::AutoClose => Self::None,
        }
    }

    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::None => "完成后：无操作",
            Self::OpenFolder => "完成后：打开目录",
            Self::AutoClose => "完成后：自动关闭",
        }
    }
}

pub(crate) fn sparkline_curve_points(
    samples: &[u64],
    left: f32,
    top: f32,
    width: f32,
    height: f32,
) -> Vec<(f32, f32)> {
    if samples.is_empty() || width <= 8.0 || height <= 8.0 {
        return Vec::new();
    }
    let pad_x = 6.0;
    let pad_top = 8.0;
    let pad_bottom = 6.0;
    let x0 = left + pad_x;
    let inner_w = (width - pad_x * 2.0).max(1.0);
    let y_top = top + pad_top;
    let y_bottom = top + height - pad_bottom;
    let inner_h = (y_bottom - y_top).max(1.0);
    let peak = samples.iter().copied().max().unwrap_or(0);
    let y_scale = if peak == 0 { 1.0 } else { peak as f32 * 1.12 };
    let map_y = |v: u64| y_bottom - (v as f32 / y_scale).clamp(0.0, 1.0) * inner_h;

    if samples.len() == 1 {
        return vec![(x0, y_bottom), (x0 + inner_w, map_y(samples[0]))];
    }
    let denom = (samples.len() - 1) as f32;
    samples
        .iter()
        .enumerate()
        .map(|(i, &v)| (x0 + (i as f32 / denom) * inner_w, map_y(v)))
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

struct PopupHandle<V> {
    window: AnyWindowHandle,
    view: Entity<V>,
}

pub(super) struct State {
    main_window: Option<AnyWindowHandle>,
    pub(super) auto_progress: bool,
    confirm: Option<PopupHandle<ConfirmPopup>>,
    confirm_opening: bool,
    progress: Option<PopupHandle<ProgressPopup>>,
    progress_opening: bool,
    pub(super) targets: ProgressTargets,
}

impl State {
    pub(super) fn new(main_window: AnyWindowHandle) -> Self {
        Self {
            main_window: Some(main_window),
            auto_progress: true,
            confirm: None,
            confirm_opening: false,
            progress: None,
            progress_opening: false,
            targets: ProgressTargets::default(),
        }
    }

    pub(super) fn has_progress(&self) -> bool {
        self.progress.is_some()
    }

    pub(super) fn sync_theme(&mut self, dark: bool, cx: &mut App) {
        let mode = if dark {
            ThemeMode::Dark
        } else {
            ThemeMode::Light
        };
        if let Some(h) = &self.confirm {
            let view = h.view.clone();
            let _ = h.window.update(cx, |_, w, cx| {
                Theme::change(mode, Some(w), cx);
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
                Theme::change(mode, Some(w), cx);
                sync_titlebar_theme(w, dark);
                view.update(cx, |v, cx| {
                    v.dark = dark;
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
    dark: bool,
    action: impl Fn(&mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    let p = Palette::of(dark);
    let (bg, hover_bg, border, fg) = if primary {
        (
            p.active_bar,
            if dark { 0x2563eb } else { 0x1d4ed8 },
            p.active_bar,
            0xffffff,
        )
    } else {
        (p.card, p.header, p.border, p.fg)
    };
    let mut el = div()
        .id(id.into())
        .h(px(30.0))
        .px_3()
        .rounded(px(6.0))
        .border_1()
        .border_color(rgb(border))
        .bg(rgb(bg))
        .text_xs()
        .font_weight(FontWeight::MEDIUM)
        .text_color(rgb(fg))
        .flex()
        .items_center()
        .justify_center()
        .flex_shrink_0()
        .whitespace_nowrap()
        .child(label.into());
    if disabled {
        el = el.opacity(0.62);
    } else {
        el = el
            .hover(move |s| s.bg(rgb(hover_bg)))
            .cursor_pointer()
            .on_click(move |_, w, cx| action(w, cx));
    }
    el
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

fn status_badge_colors(status: usize, p: &Palette) -> (u32, u32) {
    match status {
        1 => p.active_badge,
        4 => p.done_badge,
        5 => (0x3f1d24, 0xf87171),
        _ => p.idle_badge,
    }
}

fn status_badge_colors_light(status: usize, dark: bool, p: &Palette) -> (u32, u32) {
    if status == 5 && !dark {
        (0xfee2e2, 0xb91c1c)
    } else {
        status_badge_colors(status, p)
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
        let mode = if dark {
            ThemeMode::Dark
        } else {
            ThemeMode::Light
        };
        Theme::change(mode, Some(w), cx);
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

        cx.observe_keystrokes(|this, ev, w, cx| {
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
        let ok = self
            .main_view
            .update(cx, |main, _cx| {
                main.job(move |_eng, ui| async move {
                    let picked = tokio::task::spawn_blocking(move || {
                        desktop::pick_folder_blocking(&initial)
                    })
                    .await
                    .ok()
                    .flatten();
                    if let Some(dir) = picked {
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
            })
            .unwrap_or(false);
        if !ok {
            self.error = Some("后台繁忙，未能打开目录选择器".into());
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
        let p = Palette::of(self.dark);
        let dark = self.dark;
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
            .px_4()
            .py_3()
            .bg(rgb(p.header))
            .border_b_1()
            .border_color(rgb(p.border))
            .flex_shrink_0()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(2.0))
                    .child(
                        div()
                            .text_base()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(p.fg))
                            .child("确认下载"),
                    )
                    .child(div().text_xs().text_color(rgb(p.muted)).child(format!(
                        "来自浏览器扩展 · {} 项待确认（强制本地保存，禁用代理与后处理）",
                        self.previews.len()
                    ))),
            );
        if self.queue_len > 1 {
            header = header.child(
                div()
                    .px_2()
                    .py(px(2.0))
                    .rounded(px(10.0))
                    .bg(rgb(p.active_badge.0))
                    .text_color(rgb(p.active_badge.1))
                    .text_xs()
                    .font_weight(FontWeight::MEDIUM)
                    .flex_shrink_0()
                    .child(format!("队列 1 / {}", self.queue_len)),
            );
        }

        let mut body = div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .p_4()
            .pb_6()
            .gap_3();

        if self.single {
            let mut file_card = panel(&p);
            let title = self
                .previews
                .first()
                .cloned()
                .unwrap_or_else(|| "下载文件".into());
            file_card = file_card
                .child(
                    div()
                        .text_sm()
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(rgb(p.fg))
                        .truncate()
                        .child(title),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(rgb(p.muted))
                        .truncate()
                        .child(short_url(&self.source_url)),
                );
            if self.can_probe {
                let mut probe_row = line();
                probe_row = probe_row.child(popup_btn(
                    "cp-probe",
                    if self.probing {
                        "探测中..."
                    } else {
                        "探测大小"
                    },
                    false,
                    self.probing || self.submitting,
                    dark,
                    move |_, cx| {
                        view_probe.update(cx, |v, cx| v.start_probe(cx));
                    },
                ));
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
                        .child(
                            div()
                                .text_xs()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(rgb(p.fg))
                                .child(size_txt),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(rgb(p.muted))
                                .child(mime_txt.to_string()),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(rgb(if info.segmented { p.done_bar } else { p.muted }))
                                .child(resume_txt),
                        );
                } else if let Some(err) = &self.probe_err {
                    probe_row = probe_row
                        .child(div().text_xs().text_color(rgb(0xf59e0b)).child(err.clone()));
                } else {
                    probe_row = probe_row.child(
                        div()
                            .text_xs()
                            .text_color(rgb(p.muted))
                            .child("按需发送 HEAD/Range 查询文件大小与续传能力"),
                    );
                }
                file_card = file_card.child(probe_row);
            }
            body = body.child(file_card).child(
                panel(&p)
                    .child(
                        div()
                            .text_xs()
                            .text_color(rgb(p.muted))
                            .child("文件名（可修改）"),
                    )
                    .child(Input::new(&self.name_in).small()),
            );
        } else {
            let mut list_card = panel(&p).child(
                div()
                    .text_xs()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(rgb(p.fg))
                    .child(format!("待添加条目（{}）", self.previews.len())),
            );
            for item in &self.previews {
                list_card = list_card.child(
                    div()
                        .text_xs()
                        .text_color(rgb(p.muted))
                        .truncate()
                        .child(item.clone()),
                );
            }
            body = body.child(list_card);
        }

        body = body.child(
            panel(&p)
                .child(div().text_xs().text_color(rgb(p.muted)).child("保存目录"))
                .child(
                    line()
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .child(Input::new(&self.dir_in).small()),
                        )
                        .children(cfg!(target_os = "windows").then(|| {
                            popup_btn(
                                "cp-pick-dir",
                                "浏览...",
                                false,
                                self.submitting,
                                dark,
                                move |_, cx| {
                                    view_pick.update(cx, |v, cx| v.pick_dir(cx));
                                },
                            )
                        })),
                ),
        );

        if let Some(err) = &self.error {
            body = body.child(
                div()
                    .px_3()
                    .py_2()
                    .rounded(px(6.0))
                    .border_1()
                    .border_color(rgb(0xf59e0b))
                    .bg(rgb(if dark { 0x2b2112 } else { 0xfffbeb }))
                    .text_xs()
                    .text_color(rgb(if dark { 0xfcd34d } else { 0x92400e }))
                    .child(err.clone()),
            );
        }

        let mut right_actions = div().flex().items_center().gap_2();
        if self.can_defer {
            right_actions = right_actions.child(popup_btn(
                "cp-later",
                "稍后下载",
                false,
                self.submitting,
                dark,
                move |w, cx| {
                    view_later.update(cx, |v, cx| v.submit(true, w, cx));
                },
            ));
        }
        right_actions = right_actions.child(popup_btn(
            "cp-start",
            if self.submitting {
                "提交中..."
            } else {
                "立即下载"
            },
            true,
            self.submitting,
            dark,
            move |w, cx| {
                view_go.update(cx, |v, cx| v.submit(false, w, cx));
            },
        ));

        let footer = div()
            .flex()
            .items_center()
            .justify_between()
            .gap_2()
            .px_4()
            .py_3()
            .bg(rgb(p.header))
            .border_t_1()
            .border_color(rgb(p.border))
            .flex_shrink_0()
            .child(popup_btn(
                "cp-cancel",
                "取消",
                false,
                self.submitting,
                dark,
                move |w, cx| {
                    view_cancel.update(cx, |v, cx| v.cancel(w, cx));
                },
            ))
            .child(right_actions);

        div()
            .size_full()
            .font_family("Microsoft YaHei UI")
            .bg(rgb(p.bg))
            .text_color(rgb(p.fg))
            .flex()
            .flex_col()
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
    confirm_cancel: bool,
    rate_in: Entity<InputState>,
    rate_status: String,
    last_title: String,
    speed_history: HashMap<String, VecDeque<u64>>,
    done_action: DoneAction,
    done_handled: HashSet<String>,
}

impl ProgressPopup {
    fn new(
        main_window: AnyWindowHandle,
        main_view: WeakEntity<MainView>,
        dark: bool,
        targets: ProgressTargets,
        records: HashMap<String, Record>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let mode = if dark {
            ThemeMode::Dark
        } else {
            ThemeMode::Light
        };
        Theme::change(mode, Some(w), cx);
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

        cx.observe_keystrokes(|this, ev, w, cx| {
            if ev.keystroke.key == "escape" {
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
            confirm_cancel: false,
            rate_in,
            rate_status: String::new(),
            last_title: String::new(),
            speed_history,
            done_action: DoneAction::None,
            done_handled: HashSet::new(),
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
        let mut auto_open_dir: Option<String> = None;
        let mut auto_close = false;
        if let Some(sel) = targets.selected.as_deref()
            && let Some(rec) = records.get(sel)
            && rec.status == 4
            && self.done_handled.insert(rec.id.clone())
        {
            match self.done_action {
                DoneAction::OpenFolder if !rec.dir.trim().is_empty() => {
                    auto_open_dir = Some(rec.dir.clone());
                }
                DoneAction::AutoClose => {
                    auto_close = true;
                }
                _ => {}
            }
        }
        self.targets = targets;
        self.records = records;
        if let Some(rec) = self.selected_record()
            && matches!(rec.status, 4..=6)
            && self.tab != 0
        {
            self.tab = 0;
        }
        self.refresh_title(w);
        if let Some(dir) = auto_open_dir {
            let _ = self.main_view.update(cx, |main, _| {
                main.job(move |_eng, _ui| async move {
                    let _ = tokio::task::spawn_blocking(move || open::that(&dir)).await;
                });
            });
        }
        if auto_close {
            self.close_popup(w, cx);
            return;
        }
        cx.notify();
    }

    fn open_main_window(&self) -> AnyWindowHandle {
        self.main_window
    }

    fn control_selected(&mut self, next: usize, cx: &mut Context<Self>) {
        let Some(id) = self.targets.selected.clone() else {
            return;
        };
        self.confirm_cancel = false;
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
        if dir.trim().is_empty() {
            return;
        }
        let _ = self.main_view.update(cx, |main, _| {
            main.job(move |_eng, _ui| async move {
                let _ = tokio::task::spawn_blocking(move || open::that(&dir)).await;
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
        let p = Palette::of(self.dark);
        let dark = self.dark;
        let view = cx.entity().clone();
        let rec_opt = self.selected_record().cloned();

        let mut top = div()
            .flex()
            .flex_col()
            .gap_2()
            .px_4()
            .py_3()
            .bg(rgb(p.header))
            .border_b_1()
            .border_color(rgb(p.border))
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
                    dark,
                    move |_, cx| {
                        let id = tid.clone();
                        v.update(cx, |s, cx| {
                            s.targets.select(&id);
                            s.confirm_cancel = false;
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
        let v_tab0 = view.clone();
        let v_tab1 = view.clone();
        let mut tabs = line()
            .child(popup_btn(
                "pp-tab-0",
                "传输进度",
                self.tab == 0,
                false,
                dark,
                move |_, cx| {
                    v_tab0.update(cx, |s, cx| {
                        s.tab = 0;
                        cx.notify();
                    });
                },
            ))
            .child(popup_btn(
                "pp-tab-1",
                "单任务限速",
                self.tab == 1,
                terminal,
                dark,
                move |_, cx| {
                    v_tab1.update(cx, |s, cx| {
                        s.tab = 1;
                        cx.notify();
                    });
                },
            ));
        if let Some(r) = &rec_opt {
            let (bg, fg) = status_badge_colors_light(r.status, dark, &p);
            tabs = tabs.child(
                div()
                    .px_2()
                    .py(px(2.0))
                    .rounded(px(4.0))
                    .bg(rgb(bg))
                    .text_color(rgb(fg))
                    .text_xs()
                    .font_weight(FontWeight::MEDIUM)
                    .child(r.phase.clone()),
            );
        }

        top = top
            .child(
                div()
                    .text_base()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(rgb(p.fg))
                    .truncate()
                    .child(name_title),
            )
            .when(!url_sub.is_empty(), |el| {
                el.child(
                    div()
                        .text_xs()
                        .text_color(rgb(p.muted))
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
            .p_4()
            .pb_6()
            .gap_3();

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
                let kv = |k: &'static str, v: String| {
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .w(px(270.0))
                        .child(
                            div()
                                .w(px(64.0))
                                .flex_shrink_0()
                                .text_xs()
                                .text_color(rgb(p.muted))
                                .child(k),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_xs()
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(rgb(p.fg))
                                .child(v),
                        )
                };
                let metric_card = panel(&p).child(
                    div()
                        .flex()
                        .flex_wrap()
                        .gap_x_4()
                        .gap_y_2()
                        .child(kv("当前状态", rec.phase.clone()))
                        .child(kv("文件大小", total_txt))
                        .child(kv("已下载", dl_txt))
                        .child(kv("当前速度", speed_txt))
                        .child(kv("预计剩余", eta_txt))
                        .child(kv("断点续传", resume_txt)),
                );

                let bar_color = match rec.status {
                    4 => p.done_bar,
                    5 => 0xef4444,
                    1 => p.active_bar,
                    _ => p.idle_bar,
                };
                let spark_el = (rec.status == 1)
                    .then(|| self.speed_history.get(&rec.id))
                    .flatten()
                    .filter(|h| !h.is_empty())
                    .map(|hist| {
                        let vals: Vec<u64> = hist.iter().copied().collect();
                        let peak = vals.iter().copied().max().unwrap_or(0);
                        let accent = p.active_bar;
                        let border_color = p.border;
                        let chart = canvas(
                            |_, _, _| (),
                            move |bounds, _, window, _| {
                                let left = f32::from(bounds.origin.x);
                                let top = f32::from(bounds.origin.y);
                                let w = f32::from(bounds.size.width);
                                let h = f32::from(bounds.size.height);
                                if w <= 8.0 || h <= 8.0 {
                                    return;
                                }
                                let y_top = top + 8.0;
                                let y_bottom = top + h - 6.0;
                                let y_mid = (y_top + y_bottom) * 0.5;
                                let guide_color =
                                    rgba((border_color << 8) | if dark { 0x66 } else { 0x99 });
                                for gy in [y_top, y_mid, y_bottom] {
                                    let mut g = PathBuilder::stroke(px(1.0));
                                    g.move_to(point(px(left + 6.0), px(gy)));
                                    g.line_to(point(px(left + w - 6.0), px(gy)));
                                    if let Ok(path) = g.build() {
                                        window.paint_path(path, guide_color);
                                    }
                                }
                                let pts = sparkline_curve_points(&vals, left, top, w, h);
                                if pts.len() < 2 {
                                    return;
                                }
                                let first = pts[0];
                                let last = pts[pts.len() - 1];

                                let mut area = PathBuilder::fill();
                                area.move_to(point(px(first.0), px(y_bottom)));
                                area.line_to(point(px(first.0), px(first.1)));
                                for pair in pts.windows(2) {
                                    let p0 = pair[0];
                                    let p1 = pair[1];
                                    let mid_x = (p0.0 + p1.0) * 0.5;
                                    area.cubic_bezier_to(
                                        point(px(p1.0), px(p1.1)),
                                        point(px(mid_x), px(p0.1)),
                                        point(px(mid_x), px(p1.1)),
                                    );
                                }
                                area.line_to(point(px(last.0), px(y_bottom)));
                                area.close();
                                if let Ok(path) = area.build() {
                                    let fill_alpha = if dark { 0x3a } else { 0x24 };
                                    window.paint_path(path, rgba((accent << 8) | fill_alpha));
                                }

                                let mut stroke = PathBuilder::stroke(px(2.0)).with_style(
                                    PathStyle::Stroke(StrokeOptions {
                                        line_width: 2.0,
                                        line_cap: LineCap::Round,
                                        line_join: LineJoin::Round,
                                        ..Default::default()
                                    }),
                                );
                                stroke.move_to(point(px(first.0), px(first.1)));
                                for pair in pts.windows(2) {
                                    let p0 = pair[0];
                                    let p1 = pair[1];
                                    let mid_x = (p0.0 + p1.0) * 0.5;
                                    stroke.cubic_bezier_to(
                                        point(px(p1.0), px(p1.1)),
                                        point(px(mid_x), px(p0.1)),
                                        point(px(mid_x), px(p1.1)),
                                    );
                                }
                                if let Ok(path) = stroke.build() {
                                    window.paint_path(path, rgb(accent));
                                }

                                let (lx, ly) = last;
                                let halo_r = 5.0;
                                window.paint_quad(PaintQuad {
                                    corner_radii: Corners::all(px(halo_r)),
                                    ..fill(
                                        Bounds::new(
                                            point(px(lx - halo_r), px(ly - halo_r)),
                                            size(px(halo_r * 2.0), px(halo_r * 2.0)),
                                        ),
                                        rgba((accent << 8) | 0x3c),
                                    )
                                });
                                let dot_r = 2.8;
                                window.paint_quad(PaintQuad {
                                    corner_radii: Corners::all(px(dot_r)),
                                    ..fill(
                                        Bounds::new(
                                            point(px(lx - dot_r), px(ly - dot_r)),
                                            size(px(dot_r * 2.0), px(dot_r * 2.0)),
                                        ),
                                        rgb(accent),
                                    )
                                });
                            },
                        )
                        .size_full();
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
                                    .text_color(rgb(p.muted))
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
                                    .h(px(58.0))
                                    .rounded(px(6.0))
                                    .bg(rgb(p.bg))
                                    .border_1()
                                    .border_color(rgb(p.border))
                                    .overflow_hidden()
                                    .child(chart),
                            )
                    });
                let prog_card = panel(&p)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_3()
                            .child(
                                div()
                                    .flex_1()
                                    .h(px(14.0))
                                    .rounded(px(7.0))
                                    .bg(rgb(p.track))
                                    .overflow_hidden()
                                    .child(
                                        div()
                                            .h_full()
                                            .rounded(px(7.0))
                                            .bg(rgb(bar_color))
                                            .w(relative(rec.percent as f32 / 100.0)),
                                    ),
                            )
                            .child(
                                div()
                                    .w(px(44.0))
                                    .text_right()
                                    .text_sm()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(rgb(p.fg))
                                    .child(format!("{}%", rec.percent)),
                            ),
                    )
                    .children(spark_el);
                body = body.child(metric_card).child(prog_card);

                if !rec.error.is_empty() {
                    body = body.child(
                        div()
                            .px_3()
                            .py_2()
                            .rounded(px(6.0))
                            .border_1()
                            .border_color(rgb(0xef4444))
                            .bg(rgb(if dark { 0x35171c } else { 0xfef2f2 }))
                            .text_xs()
                            .text_color(rgb(if dark { 0xfca5a5 } else { 0x991b1b }))
                            .child(format!("错误：{}", rec.error)),
                    );
                }
                if rec.status == 4 && !rec.dir.is_empty() {
                    body = body.child(
                        panel(&p)
                            .child(div().text_xs().text_color(rgb(p.muted)).child("保存目录"))
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(rgb(p.fg))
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
                        .bg(rgb(p.track))
                        .overflow_hidden()
                        .flex()
                        .flex_row()
                        .gap(px(1.0));
                    for seg in &rec.segments {
                        let span = seg.end.saturating_sub(seg.start).max(1);
                        let frac = (seg.written as f32 / span as f32).clamp(0.0, 1.0);
                        let seg_color = if rec.status == 4 || seg.written >= span {
                            p.done_bar
                        } else {
                            p.active_bar
                        };
                        map_bar = map_bar.child(
                            div()
                                .h_full()
                                .flex_grow(span as f32)
                                .bg(rgb(p.track))
                                .overflow_hidden()
                                .child(div().h_full().bg(rgb(seg_color)).w(relative(frac))),
                        );
                    }
                    let mut seg_card = panel(&p)
                        .child(
                            div()
                                .text_xs()
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(rgb(p.muted))
                                .child(format!(
                                    "分段进度（{} 线程 · 总计 {}）",
                                    rec.segments.len(),
                                    fmt_size(total)
                                )),
                        )
                        .child(map_bar);
                    if self.show_segments {
                        for (i, seg) in rec.segments.iter().enumerate() {
                            let span = seg.end.saturating_sub(seg.start);
                            let pct = if span > 0 {
                                (seg.written as f32 / span as f32 * 100.0).min(100.0)
                            } else {
                                0.0
                            };
                            seg_card = seg_card.child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .gap_2()
                                    .text_size(px(11.0))
                                    .text_color(rgb(p.muted))
                                    .child(format!("#{} · 偏移 {}", i + 1, fmt_size(seg.start)))
                                    .child(format!(
                                        "{} / {}（{pct:.0}%）",
                                        fmt_size(seg.written),
                                        fmt_size(span)
                                    ))
                                    .child(
                                        div()
                                            .text_color(rgb(if seg.written >= span && span > 0 {
                                                p.done_bar
                                            } else {
                                                p.fg
                                            }))
                                            .child(seg_status_label(rec.status, seg.written, span)),
                                    ),
                            );
                        }
                    }
                    body = body.child(seg_card);
                }
            } else {
                let mut preset_row = line();
                for (id, label, bps) in RATE_PRESETS {
                    let v = view.clone();
                    preset_row =
                        preset_row.child(popup_btn(id, label, false, false, dark, move |_, cx| {
                            v.update(cx, |s, cx| s.apply_rate(bps, cx));
                        }));
                }
                let v_apply = view.clone();
                body = body.child(
                    panel(&p)
                        .child(
                            div()
                                .text_xs()
                                .text_color(rgb(p.muted))
                                .child("单任务限速（仅对该任务生效，支持下载中实时调整）"),
                        )
                        .child(preset_row)
                        .child(
                            line()
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .child(Input::new(&self.rate_in).small()),
                                )
                                .child(popup_btn(
                                    "pp-rate-apply",
                                    "应用 KB/s",
                                    true,
                                    false,
                                    dark,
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
                                div()
                                    .text_xs()
                                    .text_color(rgb(p.muted))
                                    .child(self.rate_status.clone()),
                            )
                        }),
                );
            }
        } else {
            body = body.child(
                panel(&p).child(
                    div()
                        .text_sm()
                        .text_color(rgb(p.muted))
                        .child("当前没有正在追踪的任务。"),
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
                dark,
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
                dark,
                move |_, cx| {
                    v_done.update(cx, |s, cx| {
                        s.done_action = s.done_action.next();
                        cx.notify();
                    });
                },
            ));
        if self.tab == 0 && rec_opt.as_ref().is_some_and(|r| !r.segments.is_empty()) {
            left_actions = left_actions.child(popup_btn(
                "pp-toggle-seg",
                if self.show_segments {
                    "收起分段"
                } else {
                    "展开分段"
                },
                false,
                false,
                dark,
                move |_, cx| {
                    v_seg.update(cx, |s, cx| {
                        s.show_segments = !s.show_segments;
                        cx.notify();
                    });
                },
            ));
        }

        let mut right_actions = div().flex().items_center().gap_2();
        if let Some(rec) = &rec_opt {
            match rec.status {
                1 | 2 => {
                    let v_pause = view.clone();
                    right_actions = right_actions.child(popup_btn(
                        "pp-pause",
                        "暂停",
                        false,
                        false,
                        dark,
                        move |_, cx| {
                            v_pause.update(cx, |s, cx| s.control_selected(3, cx));
                        },
                    ));
                    if self.confirm_cancel {
                        let v_yes = view.clone();
                        let v_no = view.clone();
                        right_actions = right_actions
                            .child(popup_btn(
                                "pp-cancel-yes",
                                "确认取消",
                                true,
                                false,
                                dark,
                                move |_, cx| {
                                    v_yes.update(cx, |s, cx| s.control_selected(6, cx));
                                },
                            ))
                            .child(popup_btn(
                                "pp-cancel-no",
                                "保留",
                                false,
                                false,
                                dark,
                                move |_, cx| {
                                    v_no.update(cx, |s, cx| {
                                        s.confirm_cancel = false;
                                        cx.notify();
                                    });
                                },
                            ));
                    } else {
                        let v_ask = view.clone();
                        right_actions = right_actions.child(popup_btn(
                            "pp-cancel",
                            "取消",
                            false,
                            false,
                            dark,
                            move |_, cx| {
                                v_ask.update(cx, |s, cx| {
                                    s.confirm_cancel = true;
                                    cx.notify();
                                });
                            },
                        ));
                    }
                    let v_hide = view;
                    right_actions = right_actions.child(popup_btn(
                        "pp-close",
                        "隐藏",
                        false,
                        false,
                        dark,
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
                            dark,
                            move |_, cx| {
                                v_res.update(cx, |s, cx| s.control_selected(1, cx));
                            },
                        ))
                        .child(popup_btn(
                            "pp-close",
                            "关闭",
                            false,
                            false,
                            dark,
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
                            dark,
                            move |_, cx| {
                                v_dir.update(cx, |s, cx| s.open_folder(cx));
                            },
                        ))
                        .child(popup_btn(
                            "pp-close",
                            "关闭",
                            false,
                            false,
                            dark,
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
                            dark,
                            move |_, cx| {
                                v_retry.update(cx, |s, cx| s.control_selected(1, cx));
                            },
                        ))
                        .child(popup_btn(
                            "pp-close",
                            "关闭",
                            false,
                            false,
                            dark,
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
                dark,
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
            .bg(rgb(p.header))
            .border_t_1()
            .border_color(rgb(p.border))
            .flex_shrink_0()
            .child(left_actions)
            .child(right_actions);

        div()
            .size_full()
            .font_family("Microsoft YaHei UI")
            .bg(rgb(p.bg))
            .text_color(rgb(p.fg))
            .flex()
            .flex_col()
            .child(top)
            .child(body.overflow_y_scrollbar().id("progress-popup-body"))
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
            window_bounds: Some(WindowBounds::centered(None, size(px(600.0), px(490.0)), cx)),
            window_min_size: Some(size(px(460.0), px(380.0))),
            focus: true,
            show: true,
            ..WindowOptions::default()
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
                        Err(_) => {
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
        let view = h.view.clone();
        let alive = h
            .window
            .update(cx, |_, w, cx| {
                view.update(cx, |v, cx| v.sync_state(targets, records, w, cx));
            })
            .is_ok();
        if !alive {
            self.popups.progress = None;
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
            let view = h.view.clone();
            let alive = h
                .window
                .update(cx, |_, w, cx| {
                    if raise {
                        desktop::show_window_raw(w);
                    }
                    view.update(cx, |v, cx| v.sync_state(targets, records, w, cx));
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
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::centered(None, size(px(640.0), px(560.0)), cx)),
            window_min_size: Some(size(px(500.0), px(400.0))),
            focus: raise,
            show: true,
            ..WindowOptions::default()
        };
        let open_task = gpui_kit::open_window(options, cx, move |w, cx| {
            cx.new(|cx| {
                ProgressPopup::new(
                    main_window,
                    main_view.clone(),
                    dark,
                    targets.clone(),
                    records.clone(),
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
                        Err(_) => {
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
    use super::{DoneAction, ProgressTargets, fmt_eta, sparkline_curve_points};

    #[test]
    fn done_action_cycles_cleanly() {
        assert_eq!(DoneAction::None.next(), DoneAction::OpenFolder);
        assert_eq!(DoneAction::OpenFolder.next(), DoneAction::AutoClose);
        assert_eq!(DoneAction::AutoClose.next(), DoneAction::None);
    }

    #[test]
    fn sparkline_curve_points_handles_empty_single_and_peaks() {
        assert!(sparkline_curve_points(&[], 0.0, 0.0, 200.0, 58.0).is_empty());
        assert!(sparkline_curve_points(&[100], 0.0, 0.0, 6.0, 58.0).is_empty());

        let single = sparkline_curve_points(&[100], 10.0, 20.0, 100.0, 58.0);
        assert_eq!(single.len(), 2);
        assert!((single[0].0 - 16.0).abs() < 1e-3);
        assert!((single[0].1 - 72.0).abs() < 1e-3);
        assert!((single[1].0 - 104.0).abs() < 1e-3);
        assert!(single[1].1 < single[0].1 && single[1].1 >= 28.0);

        let flat = sparkline_curve_points(&[0, 0, 0], 0.0, 0.0, 100.0, 58.0);
        assert_eq!(flat.len(), 3);
        for &(_, y) in &flat {
            assert!((y - 52.0).abs() < 1e-3);
        }

        let multi = sparkline_curve_points(&[0, 50, 100, 40], 10.0, 20.0, 200.0, 58.0);
        assert_eq!(multi.len(), 4);
        for w in multi.windows(2) {
            assert!(w[1].0 > w[0].0);
        }
        for &(_, y) in &multi {
            assert!((28.0..=72.0).contains(&y));
        }
        assert!(multi[2].1 < multi[1].1 && multi[1].1 < multi[0].1);
        assert!(multi[3].1 > multi[2].1);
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
