use super::*;
use std::path::Path;

const TABS: [(&str, &str); 5] = [
    ("prefs-tab-common", "常规"),
    ("prefs-tab-proxy", "代理"),
    ("prefs-tab-media", "媒体"),
    ("prefs-tab-advanced", "高级"),
    ("prefs-tab-about", "关于"),
];
const BPS_PRESETS: [(&str, &str, &str); 4] = [
    ("prefs-bps-0", "不限", "0"),
    ("prefs-bps-1m", "1 MB/s", "1024"),
    ("prefs-bps-5m", "5 MB/s", "5120"),
    ("prefs-bps-10m", "10 MB/s", "10240"),
];
const PROXY_MODES: [(&str, &str, &str); 3] = [
    ("prefs-proxy-system", "系统代理", "system"),
    ("prefs-proxy-direct", "直连", "direct"),
    ("prefs-proxy-custom", "自定义", "custom"),
];
const QUALITIES: [(&str, &str, &str); 4] = [
    ("prefs-q-best", "最佳", "best"),
    ("prefs-q-1080", "1080p", "1080p"),
    ("prefs-q-720", "720p", "720p"),
    ("prefs-q-audio", "仅音频", "audio"),
];

pub(super) struct State {
    pub(super) loaded: bool,
    tab: usize,
    limit_input: Entity<InputState>,
    seg_input: Entity<InputState>,
    _num_subs: Vec<Subscription>,
    bps: Entity<InputState>,
    yt_dlp: Entity<InputState>,
    ffmpeg: Entity<InputState>,
    quality: Entity<InputState>,
    proxy_mode: &'static str,
    subs: bool,
    meta: bool,
    conflict: &'static str,
    preserve_mtime: bool,
    saving: bool,
    status: String,
    checking: bool,
    latest: String,
    update_entry: Option<updater::ManifestEntry>,
    update_busy: bool,
    update_progress: Option<(u64, Option<u64>)>,
    update_staged: Option<PathBuf>,
    update_err: Option<String>,
}

impl State {
    pub(super) fn new(w: &mut Window, cx: &mut Context<MainView>) -> Self {
        let limit_input = cx.new(|cx| {
            InputState::new(w, cx)
                .default_value("4")
                .step(1.0)
                .min(1.0)
                .max(16.0)
        });
        let seg_input = cx.new(|cx| {
            InputState::new(w, cx)
                .default_value("8")
                .step(1.0)
                .min(1.0)
                .max(32.0)
        });
        let limit_sub = cx.subscribe(&limit_input, |this, state, ev: &InputEvent, cx| {
            if matches!(ev, InputEvent::Change)
                && let Ok(v) = state.read(cx).value().trim().parse::<usize>()
            {
                this.limit = v.clamp(1, 16);
                cx.notify();
            }
        });
        let seg_sub = cx.subscribe(&seg_input, |this, state, ev: &InputEvent, cx| {
            if matches!(ev, InputEvent::Change)
                && let Ok(v) = state.read(cx).value().trim().parse::<usize>()
            {
                this.segments = v.clamp(1, 32);
                cx.notify();
            }
        });
        Self {
            loaded: false,
            tab: 0,
            limit_input,
            seg_input,
            _num_subs: vec![limit_sub, seg_sub],
            bps: cx.new(|cx| InputState::new(w, cx).placeholder("0 为不限")),
            yt_dlp: cx
                .new(|cx| InputState::new(w, cx).placeholder("留空则自动查找 PATH 中的 yt-dlp")),
            ffmpeg: cx
                .new(|cx| InputState::new(w, cx).placeholder("留空则自动查找 PATH 中的 ffmpeg")),
            quality: cx
                .new(|cx| InputState::new(w, cx).placeholder("如 best / 1080p / 720p / audio")),
            proxy_mode: "system",
            subs: false,
            meta: false,
            conflict: "rename",
            preserve_mtime: true,
            saving: false,
            status: String::new(),
            checking: false,
            latest: "尚未检查".into(),
            update_entry: None,
            update_busy: false,
            update_progress: None,
            update_staged: None,
            update_err: None,
        }
    }

    pub(super) fn any_input_focused(&self, w: &Window, cx: &App) -> bool {
        self.limit_input.read(cx).focus_handle(cx).is_focused(w)
            || self.seg_input.read(cx).focus_handle(cx).is_focused(w)
            || self.bps.read(cx).focus_handle(cx).is_focused(w)
            || self.yt_dlp.read(cx).focus_handle(cx).is_focused(w)
            || self.ffmpeg.read(cx).focus_handle(cx).is_focused(w)
            || self.quality.read(cx).focus_handle(cx).is_focused(w)
    }
}

struct Loaded {
    dir: String,
    limit: usize,
    segments: usize,
    bps: u64,
    proxy_mode: &'static str,
    proxy: String,
    yt_dlp: String,
    ffmpeg: String,
    quality: String,
    subs: bool,
    meta: bool,
    conflict: &'static str,
    preserve_mtime: bool,
    dark: Option<bool>,
    compact: Option<bool>,
    popup_progress: Option<bool>,
    popup_completed: Option<bool>,
    after_done: Option<String>,
    tray: bool,
    close_to_tray: bool,
    notify: bool,
    remote_enabled: bool,
    remote_port: u16,
    remote_token: Option<String>,
    bridge_auto: bool,
    bridge_token: Option<String>,
    had_err: bool,
}

impl MainView {
    pub(super) fn live_settings(&self, cx: &mut Context<Self>) -> AnyElement {
        let muted = cx.theme().muted_foreground;
        let tabs = div().flex().child(
            TabBar::new("prefs-tabs")
                .segmented()
                .selected_index(self.prefs.tab)
                .on_click(cx.listener(|s, ix: &usize, _, cx| {
                    s.prefs.tab = *ix;
                    cx.notify();
                }))
                .children(TABS.iter().map(|(_, name)| Tab::new().label(*name))),
        );
        let mut body = div().flex().flex_col().gap(px(16.0)).child(tabs);
        body = match self.prefs.tab {
            0 => body.child(self.common_tab(cx)),
            1 => body.child(self.proxy_tab(cx)),
            2 => body.child(self.media_tab(cx)),
            3 => body
                .child(self.advanced_tab(cx))
                .child(self.sys_panel(cx))
                .child(self.remote_panel(cx)),
            _ => body.child(self.about_tab(cx)),
        };
        if self.prefs.tab < 4 {
            let save_lbl = if self.prefs.saving {
                "保存中..."
            } else {
                "保存并应用"
            };
            let mut bar = line()
                .child(
                    btn("prefs-save", save_lbl, true, cx, |s, _w, cx| {
                        s.save_settings(cx)
                    })
                    .icon(LucideIcon::Check)
                    .loading(self.prefs.saving),
                )
                .child(
                    btn("prefs-reload", "重新加载", false, cx, |s, _w, _cx| {
                        s.load_settings()
                    })
                    .icon(LucideIcon::RotateCcw),
                );
            if !self.prefs.status.is_empty() {
                bar = bar.child(
                    Label::new(self.prefs.status.clone())
                        .text_xs()
                        .text_color(muted),
                );
            }
            body = body.child(panel(cx).child(bar));
        }
        live_page("设置", "下载参数、网络代理、媒体工具与系统配置", body, cx)
    }

    pub(super) fn load_settings(&mut self) {
        let queued = self.job(move |engine, ui| async move {
            let mut had_err = false;
            let dir = get_key(&engine, "default_dir", &mut had_err)
                .await
                .map(|v| v.trim().to_string())
                .filter(|v| !v.is_empty() && Path::new(v).is_absolute())
                .unwrap_or_else(default_dir);
            let limit = get_key(&engine, "max_concurrent", &mut had_err)
                .await
                .and_then(|v| v.trim().parse::<usize>().ok())
                .unwrap_or(1)
                .clamp(1, 16);
            let segments = get_key(&engine, "segments", &mut had_err)
                .await
                .and_then(|v| v.trim().parse::<usize>().ok())
                .unwrap_or(8)
                .clamp(1, 32);
            let raw_bps = get_key(&engine, "global_bps", &mut had_err).await;
            let bps = raw_bps
                .as_deref()
                .and_then(|v| v.trim().parse::<u64>().ok())
                .unwrap_or(0);
            if raw_bps.is_some() {
                engine.set_global_rate_override(bps);
            }
            let proxy_mode = norm_proxy_mode(get_key(&engine, "proxy_mode", &mut had_err).await);
            let proxy = get_key(&engine, "proxy", &mut had_err)
                .await
                .and_then(|v| validate_proxy(&v, false).ok())
                .unwrap_or_default();
            let yt_dlp = get_key(&engine, "yt_dlp_path", &mut had_err)
                .await
                .unwrap_or_default()
                .trim()
                .to_string();
            let ffmpeg = get_key(&engine, "ffmpeg_path", &mut had_err)
                .await
                .unwrap_or_default()
                .trim()
                .to_string();
            let quality = get_key(&engine, "yt_dlp_quality", &mut had_err)
                .await
                .unwrap_or_default()
                .trim()
                .to_string();
            let subs =
                parse_on_off(get_key(&engine, "yt_dlp_subs", &mut had_err).await).unwrap_or(false);
            let meta =
                parse_on_off(get_key(&engine, "yt_dlp_meta", &mut had_err).await).unwrap_or(false);
            let conflict = norm_conflict(get_key(&engine, "conflict", &mut had_err).await);
            let preserve_mtime =
                parse_on_off(get_key(&engine, "preserve_mtime", &mut had_err).await)
                    .unwrap_or(true);
            let dark = parse_on_off(get_key(&engine, "gpui_dark", &mut had_err).await);
            let compact = parse_on_off(get_key(&engine, "gpui_compact", &mut had_err).await);
            let popup_progress =
                parse_on_off(get_key(&engine, "gpui_popup_progress", &mut had_err).await);
            let popup_completed =
                parse_on_off(get_key(&engine, "gpui_popup_completed", &mut had_err).await);
            let after_done = get_key(&engine, "after_done", &mut had_err).await;
            let tray =
                parse_on_off(get_key(&engine, "gpui_tray", &mut had_err).await).unwrap_or(false);
            let close_to_tray =
                parse_on_off(get_key(&engine, "gpui_close_to_tray", &mut had_err).await)
                    .unwrap_or(false);
            let notify =
                parse_on_off(get_key(&engine, "gpui_notify", &mut had_err).await).unwrap_or(true);
            let remote_enabled =
                parse_on_off(get_key(&engine, "remote_enabled", &mut had_err).await)
                    .unwrap_or(false);
            let remote_port = get_key(&engine, "remote_port", &mut had_err)
                .await
                .and_then(|v| v.trim().parse::<u16>().ok())
                .filter(|&p| p > 0)
                .unwrap_or(dl_remote::DEFAULT_PORT);
            let remote_token = get_key(&engine, "remote_token", &mut had_err).await;
            let bridge_auto =
                parse_on_off(get_key(&engine, "gpui_bridge_auto", &mut had_err).await)
                    .unwrap_or(false);
            let bridge_token = get_key(&engine, "gpui_bridge_token", &mut had_err).await;
            let data = Loaded {
                dir,
                limit,
                segments,
                bps,
                proxy_mode,
                proxy,
                yt_dlp,
                ffmpeg,
                quality,
                subs,
                meta,
                conflict,
                preserve_mtime,
                dark,
                compact,
                popup_progress,
                popup_completed,
                after_done,
                tray,
                close_to_tray,
                notify,
                remote_enabled,
                remote_port,
                remote_token,
                bridge_auto,
                bridge_token,
                had_err,
            };
            ui.post(move |s, w, cx| {
                s.limit = data.limit;
                s.segments = data.segments;
                s.prefs
                    .limit_input
                    .update(cx, |i, cx| i.set_value(data.limit.to_string(), w, cx));
                s.prefs
                    .seg_input
                    .update(cx, |i, cx| i.set_value(data.segments.to_string(), w, cx));
                s.dir.update(cx, |i, cx| i.set_value(data.dir, w, cx));
                s.proxy.update(cx, |i, cx| i.set_value(data.proxy, w, cx));
                s.prefs
                    .bps
                    .update(cx, |i, cx| i.set_value(bps_to_kb_display(data.bps), w, cx));
                s.prefs
                    .yt_dlp
                    .update(cx, |i, cx| i.set_value(data.yt_dlp, w, cx));
                s.prefs
                    .ffmpeg
                    .update(cx, |i, cx| i.set_value(data.ffmpeg, w, cx));
                s.prefs
                    .quality
                    .update(cx, |i, cx| i.set_value(data.quality, w, cx));
                s.prefs.proxy_mode = data.proxy_mode;
                s.prefs.subs = data.subs;
                s.prefs.meta = data.meta;
                s.prefs.conflict = data.conflict;
                s.prefs.preserve_mtime = data.preserve_mtime;
                if let Some(d) = data.dark {
                    s.set_dark(d, w, cx);
                }
                if let Some(c) = data.compact {
                    s.compact = c;
                }
                if let Some(pp) = data.popup_progress {
                    s.popups.auto_progress = pp;
                }
                if let Some(pc) = data.popup_completed {
                    s.popups.auto_completed = pc;
                }
                if data.after_done.is_some() {
                    s.popups.done_action =
                        popups::DoneAction::from_setting(data.after_done.as_deref());
                }
                s.prefs.loaded = true;
                s.apply_persisted_desktop(data.tray, data.close_to_tray, data.notify);
                s.apply_persisted_remote(
                    data.remote_enabled,
                    data.remote_port,
                    data.remote_token,
                    cx,
                );
                s.apply_persisted_bridge(data.bridge_auto, data.bridge_token);
                if data.had_err {
                    s.set_status("部分设置读取失败，已使用默认值");
                }
            });
        });
        if !queued {
            self.set_status("后台任务繁忙，未能加载设置");
        }
    }

    fn save_settings(&mut self, cx: &mut Context<Self>) {
        if self.prefs.saving {
            return;
        }
        let raw_dir = self.dir.read(cx).value().to_string();
        let dir = if raw_dir.trim().is_empty() {
            default_dir()
        } else {
            raw_dir.trim().to_string()
        };
        if !Path::new(&dir).is_absolute() {
            self.set_status("默认下载目录必须为绝对路径");
            return;
        }
        let raw_bps = self.prefs.bps.read(cx).value().to_string();
        let bps = match parse_kb_to_bps(&raw_bps) {
            Ok(v) => v,
            Err(msg) => {
                self.set_status(msg);
                return;
            }
        };
        let proxy_mode = self.prefs.proxy_mode;
        let raw_proxy = self.proxy.read(cx).value().to_string();
        let proxy = match validate_proxy(&raw_proxy, proxy_mode == "custom") {
            Ok(v) => v,
            Err(msg) => {
                self.set_status(msg);
                return;
            }
        };
        let limit = match self
            .prefs
            .limit_input
            .read(cx)
            .value()
            .trim()
            .parse::<usize>()
        {
            Ok(v) if (1..=16).contains(&v) => v,
            _ => {
                self.set_status("最大并发数必须为 1–16 的整数");
                return;
            }
        };
        let segments = match self
            .prefs
            .seg_input
            .read(cx)
            .value()
            .trim()
            .parse::<usize>()
        {
            Ok(v) if (1..=32).contains(&v) => v,
            _ => {
                self.set_status("单任务分片必须为 1–32 的整数");
                return;
            }
        };
        let pairs: [(&str, String); 18] = [
            ("default_dir", dir.clone()),
            ("max_concurrent", limit.to_string()),
            ("segments", segments.to_string()),
            ("global_bps", bps.to_string()),
            ("proxy_mode", proxy_mode.to_string()),
            ("proxy", proxy.clone()),
            (
                "yt_dlp_path",
                self.prefs.yt_dlp.read(cx).value().trim().to_string(),
            ),
            (
                "ffmpeg_path",
                self.prefs.ffmpeg.read(cx).value().trim().to_string(),
            ),
            (
                "yt_dlp_quality",
                self.prefs.quality.read(cx).value().trim().to_string(),
            ),
            ("yt_dlp_subs", on_off(self.prefs.subs).to_string()),
            ("yt_dlp_meta", on_off(self.prefs.meta).to_string()),
            ("conflict", self.prefs.conflict.to_string()),
            (
                "preserve_mtime",
                on_off(self.prefs.preserve_mtime).to_string(),
            ),
            ("gpui_dark", on_off(self.dark).to_string()),
            ("gpui_compact", on_off(self.compact).to_string()),
            (
                "gpui_popup_progress",
                on_off(self.popups.auto_progress).to_string(),
            ),
            (
                "gpui_popup_completed",
                on_off(self.popups.auto_completed).to_string(),
            ),
            (
                "after_done",
                self.popups.done_action.as_setting().to_string(),
            ),
        ];
        self.prefs.saving = true;
        self.prefs.status = "正在保存设置...".into();
        let queued = self.job(move |engine, ui| async move {
            let mut ok = true;
            for (k, v) in pairs {
                if engine.set_setting(k, &v).await.is_err() {
                    ok = false;
                    break;
                }
            }
            if ok {
                engine.set_global_rate_override(bps);
            }
            ui.post(move |s, w, cx| {
                s.prefs.saving = false;
                if ok {
                    s.limit = limit;
                    s.segments = segments;
                    s.dir.update(cx, |i, cx| i.set_value(dir, w, cx));
                    s.proxy.update(cx, |i, cx| i.set_value(proxy, w, cx));
                    s.prefs
                        .bps
                        .update(cx, |i, cx| i.set_value(bps_to_kb_display(bps), w, cx));
                    s.set_status("设置已保存并生效");
                } else {
                    s.set_status("保存设置失败，请检查存储权限后重试");
                }
            });
        });
        if !queued {
            self.prefs.saving = false;
            self.set_status("后台任务繁忙，请稍后重试");
        }
    }

    fn check_release(&mut self) {
        if self.prefs.checking || self.prefs.update_busy {
            return;
        }
        self.prefs.checking = true;
        self.prefs.latest = "正在检查官方签名清单...".into();
        self.prefs.update_entry = None;
        self.prefs.update_staged = None;
        self.prefs.update_err = None;
        self.prefs.update_progress = None;
        let queued = self.job(move |engine, ui| async move {
            let proxy = engine.effective_proxy().await.ok().flatten();
            let result = updater::check_update(proxy.as_deref()).await;
            ui.post(move |s, _w, _cx| {
                s.prefs.checking = false;
                match result {
                    updater::UpdateCheck::Available(entry) => {
                        s.prefs.latest = format!("发现新版本 v{}（可下载并验签）", entry.version);
                        s.prefs.update_entry = Some(entry);
                    }
                    updater::UpdateCheck::UpToDate { latest } => {
                        s.prefs.latest = format!("已是最新版本（v{latest}）");
                    }
                    updater::UpdateCheck::PreviewAhead { stable } => {
                        s.prefs.latest = format!(
                            "当前版本 v{} 高于最新正式版 v{stable}",
                            env!("CARGO_PKG_VERSION")
                        );
                    }
                    updater::UpdateCheck::Error(err) => {
                        s.prefs.latest = err;
                    }
                }
            });
        });
        if !queued {
            self.prefs.checking = false;
            self.prefs.latest = "后台任务繁忙，请稍后重试".into();
        }
    }

    fn download_verified_update(&mut self) {
        if self.prefs.update_busy {
            return;
        }
        let Some(entry) = self.prefs.update_entry.clone() else {
            return;
        };
        let pubkey = match updater::embedded_pubkey() {
            Ok(k) => k,
            Err(e) => {
                self.prefs.update_err = Some(e);
                return;
            }
        };
        self.prefs.update_busy = true;
        self.prefs.update_progress = Some((0, None));
        self.prefs.update_err = None;
        self.prefs.update_staged = None;
        let staging_root = service::root().join("updates");
        let queued = self.job(move |engine, ui| async move {
            let ui_prog = ui.clone();
            let res = updater::download_and_verify_staging_with_progress(
                &engine,
                &entry.url,
                &pubkey,
                &entry.signature,
                Some(&entry.version),
                &staging_root,
                move |done, total| {
                    ui_prog.post(move |s, _w, _cx| {
                        s.prefs.update_progress = Some((done, total));
                    });
                },
            )
            .await;
            ui.post(move |s, _w, _cx| {
                s.prefs.update_busy = false;
                s.prefs.update_progress = None;
                match res {
                    Ok(path) => {
                        s.prefs.latest = format!("v{} 已下载并通过签名校验", entry.version);
                        s.prefs.update_staged = Some(path);
                        s.notice = format!("更新包 v{} 验签通过，可手动定位安装", entry.version);
                    }
                    Err(err) => {
                        s.prefs.update_err = Some(err.clone());
                        s.notice = err;
                    }
                }
            });
        });
        if !queued {
            self.prefs.update_busy = false;
            self.prefs.update_progress = None;
            self.prefs.update_err = Some("后台任务繁忙，请稍后重试".into());
        }
    }

    fn set_status(&mut self, msg: &str) {
        self.prefs.status = msg.into();
        self.notice = msg.into();
    }

    fn common_tab(&self, cx: &mut Context<Self>) -> GroupBox {
        let muted = cx.theme().muted_foreground;
        let cur_bps = self.prefs.bps.read(cx).value().trim().to_string();
        let mut bps_row = line().child(
            Input::new(&self.prefs.bps)
                .w(px(196.0))
                .suffix(Label::new("KB/s").text_xs().text_color(muted)),
        );
        for (id, name, val) in BPS_PRESETS {
            let active = cur_bps == val || (val == "0" && cur_bps.is_empty());
            bps_row = bps_row.child(btn(id, name, active, cx, move |s, w, cx| {
                s.prefs
                    .bps
                    .update(cx, |i, cx| i.set_value(val.to_string(), w, cx));
            }));
        }
        let form = v_form()
            .gap_y(px(16.0))
            .child(
                field().label("默认下载目录（绝对路径）").child(
                    line()
                        .child(div().flex_1().min_w_0().child(path_input(&self.dir)))
                        .child(btn(
                            "prefs-dir-pick",
                            "浏览...",
                            false,
                            cx,
                            |s, _w, cx| {
                                let initial = s.dir.read(cx).value().to_string();
                                let task = desktop::prompt_folder(initial, cx);
                                let ui = s.ui.clone();
                                cx.background_executor()
                                    .spawn(async move {
                                        if let Some(dir) = task.await {
                                            ui.post(move |s, w, cx| {
                                                s.dir.update(cx, |i, cx| i.set_value(dir, w, cx));
                                            });
                                        }
                                    })
                                    .detach();
                            },
                        ))
                        .child(btn(
                            "prefs-dir-default",
                            "恢复默认",
                            false,
                            cx,
                            |s, w, cx| {
                                let d = default_dir();
                                s.dir.update(cx, |i, cx| i.set_value(d, w, cx));
                            },
                        )),
                ),
            )
            .child(
                field().label("并发与分片").child(
                    line()
                        .gap_4()
                        .child(
                            line()
                                .child(field_label("最大并发数", cx))
                                .child(NumberInput::new(&self.prefs.limit_input).w(px(108.0))),
                        )
                        .child(
                            line()
                                .child(field_label("单任务分片", cx))
                                .child(NumberInput::new(&self.prefs.seg_input).w(px(108.0))),
                        ),
                ),
            )
            .child(field().label("全局限速（KB/s，0 为不限）").child(bps_row))
            .child(
                field().label("外观（即时生效并自动保存）").child(
                    line()
                        .gap_4()
                        .child(
                            Switch::new("prefs-theme-switch")
                                .label("深色主题")
                                .checked(self.dark)
                                .on_change(cx.listener(|s, checked: &bool, w, cx| {
                                    s.set_dark(*checked, w, cx);
                                })),
                        )
                        .child(
                            Switch::new("prefs-compact-switch")
                                .label("紧凑列表行高")
                                .checked(self.compact)
                                .on_change(cx.listener(|s, checked: &bool, _, cx| {
                                    s.compact = *checked;
                                    s.save_setting_kv(
                                        "gpui_compact",
                                        if s.compact { "on" } else { "off" }.to_string(),
                                    );
                                    cx.notify();
                                })),
                        ),
                ),
            );
        panel(cx).child(form)
    }

    fn proxy_tab(&self, cx: &mut Context<Self>) -> GroupBox {
        let mode_idx = PROXY_MODES
            .iter()
            .position(|(_, _, mode)| *mode == self.prefs.proxy_mode)
            .unwrap_or(0);
        let modes = div().flex().child(
            TabBar::new("prefs-proxy-mode")
                .segmented()
                .selected_index(mode_idx)
                .on_click(cx.listener(|s, ix: &usize, _, cx| {
                    if let Some((_, _, mode)) = PROXY_MODES.get(*ix) {
                        s.prefs.proxy_mode = mode;
                        cx.notify();
                    }
                }))
                .children(
                    PROXY_MODES
                        .iter()
                        .map(|(_, name, _)| Tab::new().label(*name)),
                ),
        );
        let is_custom = self.prefs.proxy_mode == "custom";
        let input_wrap = if is_custom {
            div().w_full().min_w_0().child(field_input(&self.proxy))
        } else {
            div()
                .w_full()
                .min_w_0()
                .rounded(cx.theme().radius)
                .bg(cx.theme().secondary)
                .child(Input::new(&self.proxy).disabled(true))
        };
        let form = v_form()
            .gap_y(px(16.0))
            .child(field().label("代理模式").child(modes))
            .child(
                field()
                    .label("代理地址（仅“自定义”模式生效；支持 http/https/socks5/socks5h，禁止含账号密码）")
                    .child(div().w_full().min_w_0().child(input_wrap)),
            );
        let mut card = panel(cx).child(form);
        if !is_custom {
            card = card.child(helper_text(
                "当前模式下无需填写代理地址，切换为“自定义”后生效",
                cx,
            ));
        }
        card
    }

    fn media_tab(&self, cx: &mut Context<Self>) -> GroupBox {
        let cur_q = self
            .prefs
            .quality
            .read(cx)
            .value()
            .trim()
            .to_ascii_lowercase();
        let mut qrow = line();
        for (id, name, val) in QUALITIES {
            let active = cur_q == val || (val == "best" && cur_q.is_empty());
            qrow = qrow.child(btn(id, name, active, cx, move |s, w, cx| {
                s.prefs
                    .quality
                    .update(cx, |i, cx| i.set_value(val.to_string(), w, cx));
            }));
        }
        let form = v_form()
            .gap_y(px(16.0))
            .child(
                field().label("yt-dlp 可执行文件路径").child(
                    line()
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .child(path_input(&self.prefs.yt_dlp)),
                        )
                        .child(btn(
                            "prefs-ytdlp-pick",
                            "浏览...",
                            false,
                            cx,
                            |s, _w, cx| {
                                let initial = s.prefs.yt_dlp.read(cx).value().to_string();
                                let task =
                                    desktop::prompt_exe("选择 yt-dlp 可执行文件", initial, cx);
                                let ui = s.ui.clone();
                                cx.background_executor()
                                    .spawn(async move {
                                        if let Some(p) = task.await {
                                            ui.post(move |s, w, cx| {
                                                s.prefs
                                                    .yt_dlp
                                                    .update(cx, |i, cx| i.set_value(p, w, cx));
                                            });
                                        }
                                    })
                                    .detach();
                            },
                        )),
                ),
            )
            .child(
                field().label("ffmpeg 可执行文件路径").child(
                    line()
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .child(path_input(&self.prefs.ffmpeg)),
                        )
                        .child(btn(
                            "prefs-ffmpeg-pick",
                            "浏览...",
                            false,
                            cx,
                            |s, _w, cx| {
                                let initial = s.prefs.ffmpeg.read(cx).value().to_string();
                                let task =
                                    desktop::prompt_exe("选择 ffmpeg 可执行文件", initial, cx);
                                let ui = s.ui.clone();
                                cx.background_executor()
                                    .spawn(async move {
                                        if let Some(p) = task.await {
                                            ui.post(move |s, w, cx| {
                                                s.prefs
                                                    .ffmpeg
                                                    .update(cx, |i, cx| i.set_value(p, w, cx));
                                            });
                                        }
                                    })
                                    .detach();
                            },
                        )),
                ),
            )
            .child(
                field()
                    .label("默认媒体画质")
                    .child(field_input(&self.prefs.quality)),
            )
            .child(field().child(qrow))
            .child(
                field().child(
                    line()
                        .gap_4()
                        .child(
                            Switch::new("prefs-subs-switch")
                                .label("下载字幕")
                                .checked(self.prefs.subs)
                                .on_change(cx.listener(|s, checked: &bool, _, cx| {
                                    s.prefs.subs = *checked;
                                    cx.notify();
                                })),
                        )
                        .child(
                            Switch::new("prefs-meta-switch")
                                .label("嵌入元数据")
                                .checked(self.prefs.meta)
                                .on_change(cx.listener(|s, checked: &bool, _, cx| {
                                    s.prefs.meta = *checked;
                                    cx.notify();
                                })),
                        ),
                ),
            );
        panel(cx).child(form)
    }

    fn advanced_tab(&self, cx: &mut Context<Self>) -> Div {
        let fg = cx.theme().foreground;
        div()
            .flex()
            .flex_col()
            .gap(px(16.0))
            .child(
                panel(cx)
                    .child(field_label("同名文件冲突策略与文件属性", cx))
                    .child(
                        line()
                            .gap_4()
                            .child(
                                TabBar::new("prefs-conflict-mode")
                                    .segmented()
                                    .selected_index(usize::from(self.prefs.conflict == "skip"))
                                    .on_click(cx.listener(|s, ix: &usize, _, cx| {
                                        s.prefs.conflict = if *ix == 1 { "skip" } else { "rename" };
                                        cx.notify();
                                    }))
                                    .child(Tab::new().label("自动重命名"))
                                    .child(Tab::new().label("跳过已存在")),
                            )
                            .child(
                                Switch::new("prefs-mtime-switch")
                                    .label("保留修改时间")
                                    .checked(self.prefs.preserve_mtime)
                                    .on_change(cx.listener(|s, checked: &bool, _, cx| {
                                        s.prefs.preserve_mtime = *checked;
                                        cx.notify();
                                    })),
                            ),
                    ),
            )
            .child(
                panel(cx)
                    .child(field_label("全部下载完成后默认动作", cx))
                    .child(
                        div().flex().child(
                            TabBar::new("prefs-after-done")
                                .segmented()
                                .selected_index(match self.popups.done_action {
                                    popups::DoneAction::OpenFolder => 1,
                                    popups::DoneAction::Sleep => 2,
                                    popups::DoneAction::Shutdown => 3,
                                    _ => 0,
                                })
                                .on_click(cx.listener(|s, ix: &usize, _, cx| {
                                    let next = match *ix {
                                        1 => popups::DoneAction::OpenFolder,
                                        2 => popups::DoneAction::Sleep,
                                        3 => popups::DoneAction::Shutdown,
                                        _ => popups::DoneAction::None,
                                    };
                                    s.popups.done_action = next;
                                    s.sync_progress_popup(cx);
                                    cx.notify();
                                }))
                                .child(Tab::new().label("无操作"))
                                .child(Tab::new().label("打开目录"))
                                .child(Tab::new().label("休眠电脑"))
                                .child(Tab::new().label("关闭电脑")),
                        ),
                    )
                    .child(helper_text(
                        "休眠与关机仅在所有未完成任务结束后触发，并附带 30 秒可取消倒计时。",
                        cx,
                    )),
            )
            .child(
                panel(cx)
                    .child(
                        Label::new("任务备份与导入导出")
                            .text_size(px(14.0))
                            .font_semibold()
                            .text_color(fg),
                    )
                    .child(helper_text(
                        "导出仅包含链接、目录、文件名与类型，不含 Cookie、令牌或请求头；导入任务默认保存为暂停态。",
                        cx,
                    ))
                    .child(
                        line()
                            .child(btn("prefs-export-json", "导出任务 (JSON)", false, cx, |s, _w, cx| {
                                let raw_dir = s.dir.read(cx).value().trim().to_string();
                                let dir = if !raw_dir.is_empty() && Path::new(&raw_dir).is_absolute()
                                {
                                    PathBuf::from(raw_dir)
                                } else {
                                    service::downloads()
                                };
                                let task = desktop::prompt_json_save(dir, cx);
                                let ui = s.ui.clone();
                                cx.background_executor()
                                    .spawn(async move {
                                        if let Some(path) = task.await {
                                            ui.post(move |s, _w, _cx| {
                                                s.job(move |engine, ui| async move {
                                                    let res =
                                                        migrate::export_tasks_json(&engine, &path)
                                                            .await;
                                                    ui.post(move |s, _w, _cx| match res {
                                                        Ok(n) => s.set_status(&format!(
                                                            "已导出 {n} 条任务到 JSON"
                                                        )),
                                                        Err(e) => {
                                                            s.set_status(&format!("导出失败：{e}"))
                                                        }
                                                    });
                                                });
                                            });
                                        }
                                    })
                                    .detach();
                            }))
                            .child(btn("prefs-import-json", "导入任务 (JSON)", false, cx, |s, _w, cx| {
                                let raw_dir = s.dir.read(cx).value().trim().to_string();
                                let fallback_dir = if !raw_dir.is_empty()
                                    && Path::new(&raw_dir).is_absolute()
                                {
                                    raw_dir
                                } else {
                                    default_dir()
                                };
                                let task = desktop::prompt_json_open(cx);
                                let ui = s.ui.clone();
                                cx.background_executor()
                                    .spawn(async move {
                                        if let Some(path) = task.await {
                                            ui.post(move |s, _w, _cx| {
                                                s.job(move |engine, ui| async move {
                                                    let res = migrate::import_tasks_json(
                                                        &engine,
                                                        &path,
                                                        &fallback_dir,
                                                    )
                                                    .await;
                                                    ui.post(move |s, _w, _cx| match res {
                                                        Ok((imp, skip)) => {
                                                            s.resync();
                                                            s.set_status(&format!(
                                                                "已导入 {imp} 条任务（暂停态），跳过 {skip} 条"
                                                            ));
                                                        }
                                                        Err(e) => {
                                                            s.set_status(&format!("导入失败：{e}"))
                                                        }
                                                    });
                                                });
                                            });
                                        }
                                    })
                                    .detach();
                            })),
                    ),
            )
    }

    fn about_tab(&self, cx: &mut Context<Self>) -> GroupBox {
        let fg = cx.theme().foreground;
        let muted = cx.theme().muted_foreground;
        let check_lbl = if self.prefs.checking {
            "检查中..."
        } else {
            "检查最新稳定版"
        };
        let mut card = panel(cx)
            .child(
                Label::new("Anything Downloader")
                    .text_sm()
                    .font_semibold()
                    .text_color(fg),
            )
            .child(
                DescriptionList::horizontal()
                    .bordered(false)
                    .columns(1)
                    .label_width(px(80.0))
                    .small()
                    .item("当前版本", format!("v{}", env!("CARGO_PKG_VERSION")), 1)
                    .child(
                        DescriptionItem::new("开源仓库").value(
                            Link::new("about-repo-link")
                                .href("https://github.com/CavinHuang/any-downloader")
                                .child("CavinHuang/any-downloader")
                                .into_any_element(),
                        ),
                    ),
            )
            .child(
                line()
                    .justify_between()
                    .child(
                        line()
                            .child(
                                btn("prefs-check-release", check_lbl, true, cx, |s, _w, _cx| {
                                    s.check_release()
                                })
                                .icon(LucideIcon::RefreshCw)
                                .loading(self.prefs.checking)
                                .disabled(self.prefs.update_busy),
                            )
                            .child(Label::new(self.prefs.latest.clone()).text_xs().text_color(
                                if self.prefs.latest == "尚未检查" {
                                    muted
                                } else {
                                    fg
                                },
                            )),
                    )
                    .child(
                        btn(
                            "prefs-open-logs",
                            "打开日志目录",
                            false,
                            cx,
                            |s, _w, _cx| {
                                let dir = s.log_dir.clone();
                                s.job(move |_engine, ui| async move {
                                    let ok = tokio::task::spawn_blocking(move || {
                                        let _ = std::fs::create_dir_all(&dir);
                                        open::that(&dir).is_ok()
                                    })
                                    .await
                                    .unwrap_or(false);
                                    ui.post(move |s, _w, _cx| {
                                        s.notice = if ok {
                                            "已打开启动日志目录".into()
                                        } else {
                                            "无法打开启动日志目录".into()
                                        };
                                    });
                                });
                            },
                        )
                        .icon(LucideIcon::FolderOpen),
                    ),
            );
        if self.prefs.update_busy {
            let (done, total) = self.prefs.update_progress.unwrap_or((0, None));
            let pct = total
                .filter(|&t| t > 0)
                .map_or(0.0, |t| (done as f32 / t as f32 * 100.0).min(100.0));
            let label = match total {
                Some(t) if t > 0 => format!(
                    "正在下载并准备验签：{} / {}（{pct:.0}%）",
                    Self::fmt_bytes(done),
                    Self::fmt_bytes(t)
                ),
                _ => format!("正在下载并准备验签：{}", Self::fmt_bytes(done)),
            };
            card = card.child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(Label::new(label).text_xs().text_color(muted))
                    .child(Progress::new("about-upd-prog").small().value(pct)),
            );
        } else if let Some(staged) = self.prefs.update_staged.clone() {
            let install_target = staged.clone();
            card = card.child(
                line()
                    .child(
                        btn(
                            "prefs-install-update",
                            "立即安装更新",
                            true,
                            cx,
                            move |s, _w, _cx| {
                                let target = install_target.clone();
                                s.job(move |_engine, ui| async move {
                                    let ok = tokio::task::spawn_blocking(move || {
                                        target.is_file() && open::that(&target).is_ok()
                                    })
                                    .await
                                    .unwrap_or(false);
                                    ui.post(move |s, _w, _cx| {
                                        s.notice = if ok {
                                            "已启动已验签安装程序，请按向导完成更新".into()
                                        } else {
                                            "无法启动安装程序，请尝试手动定位安装".into()
                                        };
                                    });
                                });
                            },
                        )
                        .icon(LucideIcon::Download),
                    )
                    .child(
                        btn(
                            "prefs-reveal-update",
                            "定位已验签安装包",
                            false,
                            cx,
                            move |s, _w, _cx| {
                                let target = staged.clone();
                                s.job(move |_engine, ui| async move {
                                    let ok = tokio::task::spawn_blocking(move || {
                                        let dir = target
                                            .parent()
                                            .and_then(|p| p.to_str())
                                            .unwrap_or_default();
                                        let name = target.file_name().and_then(|n| n.to_str());
                                        desktop::reveal_path_blocking(dir, name)
                                    })
                                    .await
                                    .unwrap_or(false);
                                    ui.post(move |s, _w, _cx| {
                                        s.notice = if ok {
                                            "已定位验签通过的安装包".into()
                                        } else {
                                            "无法定位安装包文件".into()
                                        };
                                    });
                                });
                            },
                        )
                        .icon(LucideIcon::FolderOpen),
                    ),
            );
        } else if let Some(entry) = &self.prefs.update_entry {
            card = card.child(
                line().child(
                    btn(
                        "prefs-dl-update",
                        format!("下载并验签 v{}", entry.version),
                        true,
                        cx,
                        |s, _w, _cx| s.download_verified_update(),
                    )
                    .icon(LucideIcon::Download),
                ),
            );
        }
        if let Some(err) = &self.prefs.update_err {
            card = card.child(Alert::warning("about-upd-err", err.clone()));
        }
        card.child(
            Label::new(
                "仅手动查询官方签名清单；发现新版本后下载并通过内置 minisign 公钥验签，经你确认后启动安装程序。",
            )
            .text_xs()
            .text_color(muted),
        )
    }
}

fn bps_to_kb_display(bps: u64) -> String {
    (bps / 1024).to_string()
}

fn parse_kb_to_bps(raw: &str) -> Result<u64, &'static str> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(0);
    }
    trimmed
        .parse::<u64>()
        .map(|kb| kb.saturating_mul(1024))
        .map_err(|_| "全局限速必须为非负整数（单位 KB/s）")
}

fn default_dir() -> String {
    service::downloads().to_string_lossy().into_owned()
}

fn on_off(v: bool) -> &'static str {
    if v { "on" } else { "off" }
}

fn parse_on_off(v: Option<String>) -> Option<bool> {
    match v.as_deref().map(str::trim) {
        Some("on") => Some(true),
        Some("off") => Some(false),
        _ => None,
    }
}

fn norm_proxy_mode(v: Option<String>) -> &'static str {
    match v.as_deref().map(str::trim) {
        Some("direct") => "direct",
        Some("custom") => "custom",
        _ => "system",
    }
}

fn norm_conflict(v: Option<String>) -> &'static str {
    if v.as_deref().map(str::trim) == Some("skip") {
        "skip"
    } else {
        "rename"
    }
}

fn validate_proxy(raw: &str, required: bool) -> Result<String, &'static str> {
    let v = raw.trim();
    if v.is_empty() {
        return if required {
            Err("自定义代理地址不能为空")
        } else {
            Ok(String::new())
        };
    }
    let parsed = url::Url::parse(v).map_err(|_| "代理地址格式无效")?;
    if !matches!(parsed.scheme(), "http" | "https" | "socks5" | "socks5h") {
        return Err("代理协议仅支持 http/https/socks5/socks5h");
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err("代理地址禁止包含账号或密码");
    }
    if parsed.host_str().is_none() {
        return Err("代理地址缺少主机名");
    }
    Ok(v.to_string())
}

async fn get_key(engine: &Engine, key: &str, had_err: &mut bool) -> Option<String> {
    match engine.get_setting(key).await {
        Ok(v) => v,
        Err(_) => {
            *had_err = true;
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{
        bps_to_kb_display, norm_conflict, norm_proxy_mode, parse_kb_to_bps, parse_on_off,
        validate_proxy,
    };

    #[test]
    fn kb_to_bps_and_display_roundtrip() {
        assert_eq!(parse_kb_to_bps("").unwrap(), 0);
        assert_eq!(parse_kb_to_bps("0").unwrap(), 0);
        assert_eq!(parse_kb_to_bps("1024").unwrap(), 1_048_576);
        assert_eq!(bps_to_kb_display(1_048_576), "1024");
        assert_eq!(bps_to_kb_display(5_242_880), "5120");
        assert!(parse_kb_to_bps("-5").is_err());
        assert!(parse_kb_to_bps("abc").is_err());
    }

    #[test]
    fn validate_proxy_enforces_scheme_host_and_no_creds() {
        assert_eq!(validate_proxy("", false).unwrap(), "");
        assert!(validate_proxy("", true).is_err());
        assert_eq!(
            validate_proxy("socks5h://127.0.0.1:1080", true).unwrap(),
            "socks5h://127.0.0.1:1080"
        );
        assert_eq!(
            validate_proxy("https://proxy.local:8443", true).unwrap(),
            "https://proxy.local:8443"
        );
        assert!(validate_proxy("http://user:pass@127.0.0.1:7890", true).is_err());
        assert!(validate_proxy("ftp://127.0.0.1:21", true).is_err());
        assert!(validate_proxy("http://", true).is_err());
    }

    #[test]
    fn preference_normalizers_match_defaults() {
        assert_eq!(parse_on_off(Some("on".into())), Some(true));
        assert_eq!(parse_on_off(Some(" off ".into())), Some(false));
        assert_eq!(parse_on_off(Some("yes".into())), None);
        assert_eq!(norm_proxy_mode(Some("direct".into())), "direct");
        assert_eq!(norm_proxy_mode(Some("custom".into())), "custom");
        assert_eq!(norm_proxy_mode(None), "system");
        assert_eq!(norm_conflict(Some("skip".into())), "skip");
        assert_eq!(norm_conflict(None), "rename");
    }
}
