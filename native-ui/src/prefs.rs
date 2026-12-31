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
}

impl State {
    pub(super) fn new(w: &mut Window, cx: &mut Context<MainView>) -> Self {
        Self {
            loaded: false,
            tab: 0,
            bps: cx.new(|cx| InputState::new(w, cx).placeholder("0 表示不限速（单位 KB/s）")),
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
        }
    }

    pub(super) fn any_input_focused(&self, w: &Window, cx: &App) -> bool {
        self.bps.read(cx).focus_handle(cx).is_focused(w)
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
    tray: bool,
    close_to_tray: bool,
    bridge_auto: bool,
    bridge_token: Option<String>,
    had_err: bool,
}

impl MainView {
    pub(super) fn live_settings(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = Palette::of(self.dark);
        let mut tabs = line();
        for (idx, (id, name)) in TABS.iter().enumerate() {
            tabs = tabs.child(btn(
                *id,
                *name,
                self.prefs.tab == idx,
                self.dark,
                cx,
                move |s, _w, _cx| {
                    s.prefs.tab = idx;
                },
            ));
        }
        let mut body = div().flex().flex_col().gap_2().child(tabs);
        body = match self.prefs.tab {
            0 => body.child(self.common_tab(&p, cx)),
            1 => body.child(self.proxy_tab(&p, cx)),
            2 => body.child(self.media_tab(&p, cx)),
            3 => body
                .child(self.advanced_tab(&p, cx))
                .child(self.sys_panel(cx)),
            _ => body.child(self.about_tab(&p, cx)),
        };
        if self.prefs.tab < 4 {
            let save_lbl = if self.prefs.saving {
                "保存中..."
            } else {
                "保存并应用"
            };
            let mut bar = line()
                .child(btn(
                    "prefs-save",
                    save_lbl,
                    true,
                    self.dark,
                    cx,
                    |s, _w, cx| s.save_settings(cx),
                ))
                .child(btn(
                    "prefs-reload",
                    "重新加载",
                    false,
                    self.dark,
                    cx,
                    |s, _w, _cx| s.load_settings(),
                ));
            if !self.prefs.status.is_empty() {
                bar = bar.child(lbl(self.prefs.status.clone(), p.muted));
            }
            body = body.child(panel(&p).child(bar));
        }
        live_page("设置", "下载参数、网络代理、媒体工具与系统配置", body, &p)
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
            let tray =
                parse_on_off(get_key(&engine, "gpui_tray", &mut had_err).await).unwrap_or(false);
            let close_to_tray =
                parse_on_off(get_key(&engine, "gpui_close_to_tray", &mut had_err).await)
                    .unwrap_or(false);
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
                tray,
                close_to_tray,
                bridge_auto,
                bridge_token,
                had_err,
            };
            ui.post(move |s, w, cx| {
                s.limit = data.limit;
                s.segments = data.segments;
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
                s.prefs.loaded = true;
                s.apply_persisted_desktop(data.tray, data.close_to_tray);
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
        let limit = self.limit.clamp(1, 16);
        let segments = self.segments.clamp(1, 32);
        let pairs: [(&str, String); 16] = [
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
        if self.prefs.checking {
            return;
        }
        self.prefs.checking = true;
        self.prefs.latest = "正在检查最新稳定版本...".into();
        let queued = self.job(move |engine, ui| async move {
            let proxy = engine.effective_proxy().await.ok().flatten();
            let msg = updater::check_latest_release(proxy.as_deref()).await;
            ui.post(move |s, _w, _cx| {
                s.prefs.checking = false;
                s.prefs.latest = msg;
            });
        });
        if !queued {
            self.prefs.checking = false;
            self.prefs.latest = "后台任务繁忙，请稍后重试".into();
        }
    }

    fn set_status(&mut self, msg: &str) {
        self.prefs.status = msg.into();
        self.notice = msg.into();
    }

    fn common_tab(&self, p: &Palette, cx: &mut Context<Self>) -> Div {
        let cur_bps = self.prefs.bps.read(cx).value().trim().to_string();
        let mut bps_row = line();
        for (id, name, val) in BPS_PRESETS {
            let active = cur_bps == val || (val == "0" && cur_bps.is_empty());
            bps_row = bps_row.child(btn(id, name, active, self.dark, cx, move |s, w, cx| {
                s.prefs
                    .bps
                    .update(cx, |i, cx| i.set_value(val.to_string(), w, cx));
            }));
        }
        panel(p)
            .child(lbl("默认下载目录（绝对路径）", p.muted))
            .child(
                line()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(Input::new(&self.dir).small()),
                    )
                    .children(cfg!(target_os = "windows").then(|| {
                        btn(
                            "prefs-dir-pick",
                            "浏览...",
                            false,
                            self.dark,
                            cx,
                            |s, _w, cx| {
                                let initial = s.dir.read(cx).value().to_string();
                                s.job(move |_engine, ui| async move {
                                    let picked = tokio::task::spawn_blocking(move || {
                                        desktop::pick_folder_blocking(&initial)
                                    })
                                    .await
                                    .ok()
                                    .flatten();
                                    if let Some(dir) = picked {
                                        ui.post(move |s, w, cx| {
                                            s.dir.update(cx, |i, cx| i.set_value(dir, w, cx));
                                        });
                                    }
                                });
                            },
                        )
                    }))
                    .child(btn(
                        "prefs-dir-default",
                        "恢复默认",
                        false,
                        self.dark,
                        cx,
                        |s, w, cx| {
                            let d = default_dir();
                            s.dir.update(cx, |i, cx| i.set_value(d, w, cx));
                        },
                    )),
            )
            .child(
                line()
                    .child(lbl(format!("最大并发数：{}", self.limit), p.fg))
                    .child(btn(
                        "prefs-limit-dec",
                        "-",
                        false,
                        self.dark,
                        cx,
                        |s, _w, _cx| s.limit = s.limit.saturating_sub(1).max(1),
                    ))
                    .child(btn(
                        "prefs-limit-inc",
                        "+",
                        false,
                        self.dark,
                        cx,
                        |s, _w, _cx| s.limit = (s.limit + 1).min(16),
                    ))
                    .child(lbl(format!("单任务分片：{}", self.segments), p.fg))
                    .child(btn(
                        "prefs-seg-dec",
                        "-",
                        false,
                        self.dark,
                        cx,
                        |s, _w, _cx| s.segments = s.segments.saturating_sub(1).max(1),
                    ))
                    .child(btn(
                        "prefs-seg-inc",
                        "+",
                        false,
                        self.dark,
                        cx,
                        |s, _w, _cx| s.segments = (s.segments + 1).min(32),
                    )),
            )
            .child(lbl("全局限速（KB/s，0 为不限）", p.muted))
            .child(Input::new(&self.prefs.bps).small())
            .child(bps_row)
            .child(lbl("外观（即时生效并自动保存）", p.muted))
            .child(
                line()
                    .child(btn(
                        "prefs-theme-toggle",
                        if self.dark {
                            "深色主题：开"
                        } else {
                            "深色主题：关"
                        },
                        self.dark,
                        self.dark,
                        cx,
                        |s, w, cx| s.set_dark(!s.dark, w, cx),
                    ))
                    .child(btn(
                        "prefs-compact-toggle",
                        if self.compact {
                            "紧凑布局：开"
                        } else {
                            "紧凑布局：关"
                        },
                        self.compact,
                        self.dark,
                        cx,
                        |s, _w, _cx| {
                            s.compact = !s.compact;
                            s.save_setting_kv(
                                "gpui_compact",
                                if s.compact { "on" } else { "off" }.to_string(),
                            );
                        },
                    )),
            )
    }

    fn proxy_tab(&self, p: &Palette, cx: &mut Context<Self>) -> Div {
        let mut modes = line();
        for (id, name, mode) in PROXY_MODES {
            modes = modes.child(btn(
                id,
                name,
                self.prefs.proxy_mode == mode,
                self.dark,
                cx,
                move |s, _w, _cx| {
                    s.prefs.proxy_mode = mode;
                },
            ));
        }
        let is_custom = self.prefs.proxy_mode == "custom";
        let input_wrap = if is_custom {
            div()
                .w_full()
                .min_w_0()
                .child(Input::new(&self.proxy).small())
        } else {
            div()
                .w_full()
                .min_w_0()
                .rounded(px(6.0))
                .bg(rgb(if self.dark { 0x1e2636 } else { 0xeef2f7 }))
                .child(
                    div()
                        .w_full()
                        .min_w_0()
                        .opacity(0.75)
                        .child(Input::new(&self.proxy).small().disabled(true)),
                )
        };
        let mut card = panel(p)
            .child(lbl("代理模式", p.muted))
            .child(modes)
            .child(lbl(
                "代理地址（仅“自定义”模式生效；支持 http/https/socks5/socks5h，禁止含账号密码）",
                p.muted,
            ))
            .child(input_wrap);
        if !is_custom {
            card = card.child(lbl(
                "当前模式下无需填写代理地址，切换为“自定义”后生效",
                p.muted,
            ));
        }
        card
    }

    fn media_tab(&self, p: &Palette, cx: &mut Context<Self>) -> Div {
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
            qrow = qrow.child(btn(id, name, active, self.dark, cx, move |s, w, cx| {
                s.prefs
                    .quality
                    .update(cx, |i, cx| i.set_value(val.to_string(), w, cx));
            }));
        }
        panel(p)
            .child(lbl("yt-dlp 可执行文件路径", p.muted))
            .child(
                line()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(Input::new(&self.prefs.yt_dlp).small()),
                    )
                    .children(cfg!(target_os = "windows").then(|| {
                        btn(
                            "prefs-ytdlp-pick",
                            "浏览...",
                            false,
                            self.dark,
                            cx,
                            |s, _w, cx| {
                                let initial = s.prefs.yt_dlp.read(cx).value().to_string();
                                s.job(move |_engine, ui| async move {
                                    let picked = tokio::task::spawn_blocking(move || {
                                        desktop::pick_exe_blocking(
                                            "选择 yt-dlp 可执行文件",
                                            &initial,
                                        )
                                    })
                                    .await
                                    .ok()
                                    .flatten();
                                    if let Some(p) = picked {
                                        ui.post(move |s, w, cx| {
                                            s.prefs
                                                .yt_dlp
                                                .update(cx, |i, cx| i.set_value(p, w, cx));
                                        });
                                    }
                                });
                            },
                        )
                    })),
            )
            .child(lbl("ffmpeg 可执行文件路径", p.muted))
            .child(
                line()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(Input::new(&self.prefs.ffmpeg).small()),
                    )
                    .children(cfg!(target_os = "windows").then(|| {
                        btn(
                            "prefs-ffmpeg-pick",
                            "浏览...",
                            false,
                            self.dark,
                            cx,
                            |s, _w, cx| {
                                let initial = s.prefs.ffmpeg.read(cx).value().to_string();
                                s.job(move |_engine, ui| async move {
                                    let picked = tokio::task::spawn_blocking(move || {
                                        desktop::pick_exe_blocking(
                                            "选择 ffmpeg 可执行文件",
                                            &initial,
                                        )
                                    })
                                    .await
                                    .ok()
                                    .flatten();
                                    if let Some(p) = picked {
                                        ui.post(move |s, w, cx| {
                                            s.prefs
                                                .ffmpeg
                                                .update(cx, |i, cx| i.set_value(p, w, cx));
                                        });
                                    }
                                });
                            },
                        )
                    })),
            )
            .child(lbl("默认媒体画质", p.muted))
            .child(Input::new(&self.prefs.quality).small())
            .child(qrow)
            .child(
                line()
                    .child(btn(
                        "prefs-subs-toggle",
                        if self.prefs.subs {
                            "下载字幕：开"
                        } else {
                            "下载字幕：关"
                        },
                        self.prefs.subs,
                        self.dark,
                        cx,
                        |s, _w, _cx| s.prefs.subs = !s.prefs.subs,
                    ))
                    .child(btn(
                        "prefs-meta-toggle",
                        if self.prefs.meta {
                            "嵌入元数据：开"
                        } else {
                            "嵌入元数据：关"
                        },
                        self.prefs.meta,
                        self.dark,
                        cx,
                        |s, _w, _cx| s.prefs.meta = !s.prefs.meta,
                    )),
            )
    }

    fn advanced_tab(&self, p: &Palette, cx: &mut Context<Self>) -> Div {
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(
                panel(p)
                    .child(lbl("同名文件冲突策略与文件属性", p.muted))
                    .child(
                        line()
                            .child(btn(
                                "prefs-conflict-rename",
                                "自动重命名",
                                self.prefs.conflict == "rename",
                                self.dark,
                                cx,
                                |s, _w, _cx| s.prefs.conflict = "rename",
                            ))
                            .child(btn(
                                "prefs-conflict-skip",
                                "跳过已存在",
                                self.prefs.conflict == "skip",
                                self.dark,
                                cx,
                                |s, _w, _cx| s.prefs.conflict = "skip",
                            ))
                            .child(btn(
                                "prefs-mtime-toggle",
                                if self.prefs.preserve_mtime {
                                    "保留修改时间：开"
                                } else {
                                    "保留修改时间：关"
                                },
                                self.prefs.preserve_mtime,
                                self.dark,
                                cx,
                                |s, _w, _cx| s.prefs.preserve_mtime = !s.prefs.preserve_mtime,
                            )),
                    ),
            )
            .child(
                panel(p)
                    .child(
                        div()
                            .text_sm()
                            .font_semibold()
                            .text_color(rgb(p.fg))
                            .child("任务备份与导入导出"),
                    )
                    .child(lbl(
                        "导出仅包含链接、目录、文件名与类型，不含 Cookie、令牌或请求头；导入任务默认保存为暂停态。",
                        p.muted,
                    ))
                    .child(
                        line()
                            .child(btn(
                                "prefs-export-json",
                                "导出任务 (JSON)",
                                false,
                                self.dark,
                                cx,
                                |s, _w, _cx| {
                                    s.job(move |engine, ui| async move {
                                        let Some(path) =
                                            tokio::task::spawn_blocking(desktop::pick_json_save_blocking)
                                                .await
                                                .ok()
                                                .flatten()
                                        else {
                                            return;
                                        };
                                        let res = migrate::export_tasks_json(&engine, &path).await;
                                        ui.post(move |s, _w, _cx| match res {
                                            Ok(n) => s.set_status(&format!("已导出 {n} 条任务到 JSON")),
                                            Err(e) => s.set_status(&format!("导出失败：{e}")),
                                        });
                                    });
                                },
                            ))
                            .child(btn(
                                "prefs-import-json",
                                "导入任务 (JSON)",
                                false,
                                self.dark,
                                cx,
                                |s, _w, cx| {
                                    let raw_dir = s.dir.read(cx).value().trim().to_string();
                                    let fallback_dir = if !raw_dir.is_empty()
                                        && Path::new(&raw_dir).is_absolute()
                                    {
                                        raw_dir
                                    } else {
                                        default_dir()
                                    };
                                    s.job(move |engine, ui| async move {
                                        let Some(path) =
                                            tokio::task::spawn_blocking(desktop::pick_json_open_blocking)
                                                .await
                                                .ok()
                                                .flatten()
                                        else {
                                            return;
                                        };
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
                                            Err(e) => s.set_status(&format!("导入失败：{e}")),
                                        });
                                    });
                                },
                            )),
                    ),
            )
    }

    fn about_tab(&self, p: &Palette, cx: &mut Context<Self>) -> Div {
        let check_lbl = if self.prefs.checking {
            "检查中..."
        } else {
            "检查最新稳定版"
        };
        panel(p)
            .child(
                div()
                    .text_sm()
                    .text_color(rgb(p.fg))
                    .child("Anything Downloader"),
            )
            .child(lbl(
                format!("当前版本：v{}", env!("CARGO_PKG_VERSION")),
                p.muted,
            ))
            .child(lbl("开源仓库：CavinHuang/any-downloader", p.muted))
            .child(
                line()
                    .child(btn(
                        "prefs-check-release",
                        check_lbl,
                        true,
                        self.dark,
                        cx,
                        |s, _w, _cx| s.check_release(),
                    ))
                    .child(lbl(self.prefs.latest.clone(), p.fg)),
            )
            .child(lbl(
                "仅手动查询 GitHub 最新稳定版本号，不执行自动下载或安装。",
                p.muted,
            ))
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

fn lbl(text: impl Into<SharedString>, color: u32) -> Div {
    div().text_xs().text_color(rgb(color)).child(text.into())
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
