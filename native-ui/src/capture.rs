use super::*;
use dl_model::CreateTask;
use dl_net::page_sniff::PageSniffItem;
use dl_ytdlp::{FormatOption, InspectResult, PlaylistEntry};
use std::collections::HashMap;
use std::time::Duration;

const PAGE_SIZE: usize = 10;
const SNIFF_TIMEOUT: Duration = Duration::from_secs(30);
const INSPECT_TIMEOUT: Duration = Duration::from_secs(40);
const TASK_TIMEOUT: Duration = Duration::from_secs(20);

pub(super) struct State {
    url_input: Entity<InputState>,
    sniff_seq: u64,
    sniff_busy: bool,
    sniff_source: String,
    sniff_items: Vec<PageSniffItem>,
    sniff_page: usize,
    inspect_seq: u64,
    inspect_busy: bool,
    inspect_url: String,
    inspect_result: Option<InspectResult>,
    selected_format: Option<String>,
    inspect_page: usize,
    status_err: Option<String>,
}

impl State {
    pub(super) fn new(w: &mut Window, cx: &mut Context<MainView>) -> Self {
        let url_input = cx.new(|cx| {
            InputState::new(w, cx)
                .placeholder("输入网页地址、m3u8/mpd 直链或视频站点链接（http/https）")
        });
        Self {
            url_input,
            sniff_seq: 0,
            sniff_busy: false,
            sniff_source: String::new(),
            sniff_items: Vec::new(),
            sniff_page: 0,
            inspect_seq: 0,
            inspect_busy: false,
            inspect_url: String::new(),
            inspect_result: None,
            selected_format: None,
            inspect_page: 0,
            status_err: None,
        }
    }

    pub(super) fn url_input(&self) -> &Entity<InputState> {
        &self.url_input
    }
}

impl MainView {
    pub(super) fn live_sniff(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = Palette::of(self.dark);
        let c = &self.capture;
        let subtitle = match (c.sniff_busy, c.inspect_busy) {
            (true, _) => "正在嗅探网页可下载资源...".to_string(),
            (_, true) => "正在使用 yt-dlp 探测视频与格式信息...".to_string(),
            _ => "网页媒体嗅探、m3u8/mpd 直链与 yt-dlp 格式/播放列表解析".to_string(),
        };

        let mut input_box = panel(&p)
            .child(
                line().child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(field_input(&c.url_input, self.dark)),
                ),
            )
            .child(
                line()
                    .child(
                        btn(
                            "cap-btn-sniff",
                            if c.sniff_busy {
                                "嗅探中..."
                            } else {
                                "嗅探网页"
                            },
                            true,
                            self.dark,
                            cx,
                            |s, _w, cx| s.start_sniff(cx),
                        )
                        .icon(LucideIcon::Radar)
                        .loading(c.sniff_busy),
                    )
                    .child(
                        btn(
                            "cap-btn-inspect",
                            if c.inspect_busy {
                                "探测中..."
                            } else {
                                "yt-dlp 探测"
                            },
                            false,
                            self.dark,
                            cx,
                            |s, _w, cx| s.start_inspect(None, cx),
                        )
                        .icon(LucideIcon::Search)
                        .loading(c.inspect_busy),
                    )
                    .child(
                        btn(
                            "cap-btn-direct",
                            "直下 m3u8/mpd",
                            false,
                            self.dark,
                            cx,
                            |s, _w, cx| match s.capture_input_url(cx) {
                                Ok(url) => s.enqueue_capture(url, None, None, cx),
                                Err(msg) => {
                                    s.capture.status_err = Some(msg.clone());
                                    s.notice = msg;
                                }
                            },
                        )
                        .icon(LucideIcon::Download),
                    )
                    .child(
                        btn(
                            "cap-btn-clear",
                            "清空结果",
                            false,
                            self.dark,
                            cx,
                            |s, _w, _cx| s.clear_capture(),
                        )
                        .icon(LucideIcon::Trash),
                    ),
            );

        if let Some(err) = &c.status_err {
            input_box = input_box.child(Alert::warning("cap-err", SharedString::from(err.clone())));
        }

        let mut body = div().flex().flex_col().gap_3().child(input_box);
        if !c.sniff_items.is_empty() || c.sniff_busy {
            body = body.child(self.render_sniff_panel(&p, cx));
        }
        if let Some(res) = &c.inspect_result {
            body = body.child(self.render_inspect_panel(res, &p, cx));
        } else if c.inspect_busy {
            body = body.child(
                panel(&p).child(
                    div()
                        .text_sm()
                        .text_color(rgb(p.muted))
                        .child("正在等待 yt-dlp 返回结果..."),
                ),
            );
        }
        if c.sniff_items.is_empty()
            && c.inspect_result.is_none()
            && !c.sniff_busy
            && !c.inspect_busy
        {
            body = body.child(
                panel(&p)
                    .child(
                        div()
                            .text_sm()
                            .font_semibold()
                            .text_color(rgb(p.fg))
                            .child("使用说明"),
                    )
                    .child(
                        div().text_xs().text_color(rgb(p.muted)).child(
                            "1. 嗅探网页：解析页面中的音视频、m3u8/mpd 与文件链接，下载时自动携带 Referer。\n\
                             2. 直下 m3u8/mpd：直接将流媒体清单或直链加入下载队列。\n\
                             3. yt-dlp 探测：解析单视频清晰度格式或播放列表条目，按需选择下载。",
                        ),
                    ),
            );
        }

        live_page("资源嗅探与探测", &subtitle, body, &p)
    }

    fn render_sniff_panel(&self, p: &Palette, cx: &mut Context<Self>) -> Div {
        let c = &self.capture;
        let (cur, pages, start, end) = page_bounds(c.sniff_items.len(), c.sniff_page);
        let mut box_div = panel(p).child(
            line()
                .justify_between()
                .child(
                    div()
                        .text_sm()
                        .font_semibold()
                        .text_color(rgb(p.fg))
                        .child(format!("网页嗅探结果（{} 条）", c.sniff_items.len())),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(rgb(p.muted))
                        .child(truncate_text(&display_url(&c.sniff_source), 56)),
                ),
        );
        if c.sniff_items.is_empty() {
            return box_div.child(
                div()
                    .text_xs()
                    .text_color(rgb(p.muted))
                    .child("正在拉取并解析网页内容..."),
            );
        }
        for (offset, item) in c.sniff_items[start..end].iter().enumerate() {
            let idx = start + offset;
            let title = if item.filename.trim().is_empty() {
                truncate_text(&display_url(&item.url), 64)
            } else {
                truncate_text(&item.filename, 64)
            };
            let stream_tag = if is_stream(&item.url, &item.kind)
                && !matches!(
                    item.kind.to_ascii_lowercase().as_str(),
                    "hls" | "m3u8" | "dash" | "mpd"
                ) {
                " · 流媒体"
            } else {
                ""
            };
            let mut meta_parts = vec![format!("{}{}", kind_label(&item.kind), stream_tag)];
            if let Some(mime) = item.mime.as_deref().filter(|m| !m.trim().is_empty()) {
                meta_parts.push(mime.to_string());
            }
            meta_parts.push(item.bytes.map_or_else(|| "大小未知".into(), format_bytes));
            meta_parts.push(format!("来源：{}", source_label(&item.source)));
            let meta = meta_parts.join(" · ");
            let item_url = item.url.clone();
            let referer = c.sniff_source.clone();
            box_div = box_div.child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .p_2()
                    .rounded_md()
                    .border_1()
                    .border_color(rgb(p.border))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_w_0()
                            .gap_1()
                            .child(
                                div()
                                    .text_size(px(13.5))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(rgb(p.fg))
                                    .truncate()
                                    .child(title),
                            )
                            .child(
                                div()
                                    .text_size(px(11.5))
                                    .text_color(rgb(p.muted))
                                    .truncate()
                                    .child(meta),
                            ),
                    )
                    .child(btn(
                        format!("cap-sniff-dl-{idx}"),
                        "加入下载",
                        true,
                        self.dark,
                        cx,
                        move |s, _w, cx| {
                            s.enqueue_capture(item_url.clone(), Some(referer.clone()), None, cx)
                        },
                    )),
            );
        }
        box_div.child(self.render_pager(true, cur, pages, c.sniff_items.len(), p, cx))
    }

    fn render_inspect_panel(
        &self,
        res: &InspectResult,
        p: &Palette,
        cx: &mut Context<Self>,
    ) -> Div {
        match res {
            InspectResult::Video {
                title,
                duration_sec,
                formats,
                ..
            } => self.render_video_panel(title, *duration_sec, formats, p, cx),
            InspectResult::Playlist {
                title,
                total_count,
                entries,
            } => self.render_playlist_panel(title, *total_count, entries, p, cx),
        }
    }

    fn render_video_panel(
        &self,
        title: &str,
        duration_sec: Option<f64>,
        formats: &[FormatOption],
        p: &Palette,
        cx: &mut Context<Self>,
    ) -> Div {
        let c = &self.capture;
        let (cur, pages, start, end) = page_bounds(formats.len(), c.inspect_page);
        let url_for_sel = c.inspect_url.clone();
        let selected_label = c.selected_format.as_deref().map_or_else(
            || "当前格式：默认最佳".into(),
            |id| format!("当前格式：{id}"),
        );

        let mut bar = line()
            .child(
                div()
                    .text_xs()
                    .text_color(rgb(p.done_bar))
                    .child(selected_label),
            )
            .child(btn(
                "cap-yt-dl-video",
                "下载视频",
                true,
                self.dark,
                cx,
                move |s, _w, cx| {
                    let fmt = s.capture.selected_format.clone();
                    s.enqueue_capture(url_for_sel.clone(), None, fmt, cx);
                },
            ));
        if c.selected_format.is_some() {
            bar = bar.child(btn(
                "cap-yt-fmt-clear",
                "恢复默认",
                false,
                self.dark,
                cx,
                |s, _w, _cx| {
                    s.capture.selected_format = None;
                },
            ));
        }

        let mut box_div = panel(p)
            .child(
                div()
                    .text_sm()
                    .font_semibold()
                    .text_color(rgb(p.fg))
                    .child(format!("视频探测：{}", truncate_text(title, 72))),
            )
            .child(div().text_xs().text_color(rgb(p.muted)).child(format!(
                "时长：{} · 可选格式：{} 项",
                format_duration(duration_sec),
                formats.len()
            )))
            .child(bar);

        for (offset, fmt) in formats[start..end].iter().enumerate() {
            let idx = start + offset;
            let selected = c.selected_format.as_deref() == Some(fmt.format_id.as_str());
            let mut details = vec![fmt.ext.clone()];
            if let Some(r) = &fmt.resolution {
                details.push(r.clone());
            }
            if let Some(fps) = fmt.fps {
                details.push(format!("{fps}fps"));
            }
            if let Some(sz) = fmt.filesize {
                details.push(format_bytes(sz));
            }
            details.push(format!("ID: {}", fmt.format_id));
            let fmt_sel = fmt.format_id.clone();
            let fmt_dl = fmt.format_id.clone();
            let video_url = c.inspect_url.clone();
            let label = if fmt.label.trim().is_empty() {
                fmt.format_id.clone()
            } else {
                fmt.label.clone()
            };
            box_div = box_div.child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .p_2()
                    .rounded_md()
                    .border_1()
                    .border_color(rgb(if selected { p.active_bar } else { p.border }))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_w_0()
                            .gap_1()
                            .child(
                                div()
                                    .text_size(px(13.5))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(rgb(p.fg))
                                    .truncate()
                                    .child(label),
                            )
                            .child(
                                div()
                                    .text_size(px(11.5))
                                    .text_color(rgb(p.muted))
                                    .truncate()
                                    .child(details.join(" · ")),
                            ),
                    )
                    .child(
                        line()
                            .child(btn(
                                format!("cap-fmt-sel-{idx}"),
                                if selected { "已选" } else { "选择" },
                                selected,
                                self.dark,
                                cx,
                                move |s, _w, _cx| s.capture.selected_format = Some(fmt_sel.clone()),
                            ))
                            .child(btn(
                                format!("cap-fmt-dl-{idx}"),
                                "下载",
                                false,
                                self.dark,
                                cx,
                                move |s, _w, cx| {
                                    s.enqueue_capture(
                                        video_url.clone(),
                                        None,
                                        Some(fmt_dl.clone()),
                                        cx,
                                    )
                                },
                            )),
                    ),
            );
        }
        box_div.child(self.render_pager(false, cur, pages, formats.len(), p, cx))
    }

    fn render_playlist_panel(
        &self,
        title: &str,
        total_count: usize,
        entries: &[PlaylistEntry],
        p: &Palette,
        cx: &mut Context<Self>,
    ) -> Div {
        let (cur, pages, start, end) = page_bounds(entries.len(), self.capture.inspect_page);
        let page_urls: Vec<String> = entries[start..end].iter().map(|e| e.url.clone()).collect();
        let mut box_div = panel(p)
            .child(
                line()
                    .justify_between()
                    .child(
                        div()
                            .text_sm()
                            .font_semibold()
                            .text_color(rgb(p.fg))
                            .child(format!("播放列表：{}", truncate_text(title, 64))),
                    )
                    .child(btn(
                        "cap-pl-dl-page",
                        format!("下载当前页（{}项）", page_urls.len()),
                        true,
                        self.dark,
                        cx,
                        move |s, _w, cx| s.enqueue_playlist_page(page_urls.clone(), cx),
                    )),
            )
            .child(div().text_xs().text_color(rgb(p.muted)).child(format!(
                "总计 {total_count} 项，已载入 {} 项",
                entries.len()
            )));

        for (offset, entry) in entries[start..end].iter().enumerate() {
            let idx = start + offset;
            let dl_url = entry.url.clone();
            let ins_url = entry.url.clone();
            box_div = box_div.child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .p_2()
                    .rounded_md()
                    .border_1()
                    .border_color(rgb(p.border))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_w_0()
                            .gap_1()
                            .child(
                                div()
                                    .text_size(px(13.5))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(rgb(p.fg))
                                    .truncate()
                                    .child(format!("#{}. {}", idx + 1, entry.title)),
                            )
                            .child(
                                div()
                                    .text_size(px(11.5))
                                    .text_color(rgb(p.muted))
                                    .truncate()
                                    .child(format!(
                                        "时长：{}",
                                        format_duration(entry.duration_sec)
                                    )),
                            ),
                    )
                    .child(
                        line()
                            .child(btn(
                                format!("cap-pl-ins-{idx}"),
                                "选格式",
                                false,
                                self.dark,
                                cx,
                                move |s, _w, cx| s.start_inspect(Some(ins_url.clone()), cx),
                            ))
                            .child(btn(
                                format!("cap-pl-dl-{idx}"),
                                "下载",
                                true,
                                self.dark,
                                cx,
                                move |s, _w, cx| s.enqueue_capture(dl_url.clone(), None, None, cx),
                            )),
                    ),
            );
        }
        box_div.child(self.render_pager(false, cur, pages, entries.len(), p, cx))
    }

    fn render_pager(
        &self,
        is_sniff: bool,
        cur: usize,
        pages: usize,
        total: usize,
        p: &Palette,
        cx: &mut Context<Self>,
    ) -> Div {
        let prefix = if is_sniff { "cap-sniff" } else { "cap-ins" };
        let mut row = line().justify_between().child(
            div()
                .text_xs()
                .text_color(rgb(p.muted))
                .child(format!("第 {}/{pages} 页 · 共 {total} 项", cur + 1)),
        );
        let mut nav = line();
        if cur > 0 {
            nav = nav.child(btn(
                format!("{prefix}-prev"),
                "上一页",
                false,
                self.dark,
                cx,
                move |s, _w, _cx| {
                    let target = if is_sniff {
                        &mut s.capture.sniff_page
                    } else {
                        &mut s.capture.inspect_page
                    };
                    *target = target.saturating_sub(1);
                },
            ));
        }
        if cur + 1 < pages {
            nav = nav.child(btn(
                format!("{prefix}-next"),
                "下一页",
                false,
                self.dark,
                cx,
                move |s, _w, _cx| {
                    let target = if is_sniff {
                        &mut s.capture.sniff_page
                    } else {
                        &mut s.capture.inspect_page
                    };
                    *target = (*target + 1).min(pages - 1);
                },
            ));
        }
        row = row.child(nav);
        row
    }

    fn capture_input_url(&self, cx: &Context<Self>) -> Result<String, String> {
        let raw = self.capture.url_input.read(cx).value().to_string();
        validate_http_url(&raw)
    }

    fn capture_dir(&self, cx: &Context<Self>) -> Option<String> {
        let dir = self.dir.read(cx).value().trim().to_string();
        if !dir.is_empty() && Path::new(&dir).is_absolute() {
            Some(dir)
        } else {
            Some(service::downloads().to_string_lossy().into_owned())
        }
    }

    fn clear_capture(&mut self) {
        self.capture.sniff_seq = self.capture.sniff_seq.wrapping_add(1);
        self.capture.inspect_seq = self.capture.inspect_seq.wrapping_add(1);
        self.capture.sniff_busy = false;
        self.capture.inspect_busy = false;
        self.capture.sniff_source.clear();
        self.capture.sniff_items.clear();
        self.capture.sniff_page = 0;
        self.capture.inspect_url.clear();
        self.capture.inspect_result = None;
        self.capture.selected_format = None;
        self.capture.inspect_page = 0;
        self.capture.status_err = None;
        self.notice = "已清空嗅探与探测结果".into();
    }

    pub(super) fn start_sniff(&mut self, cx: &mut Context<Self>) {
        let url = match self.capture_input_url(cx) {
            Ok(u) => u,
            Err(msg) => {
                self.capture.status_err = Some(msg.clone());
                self.notice = msg;
                return;
            }
        };
        self.capture.sniff_seq = self.capture.sniff_seq.wrapping_add(1);
        let seq = self.capture.sniff_seq;
        self.capture.sniff_busy = true;
        self.capture.status_err = None;
        self.notice = "正在嗅探网页资源...".into();

        let queued = self.job(move |engine, ui| async move {
            let outcome: Result<Vec<PageSniffItem>, String> =
                match tokio::time::timeout(SNIFF_TIMEOUT, async {
                    let proxy = engine
                        .effective_proxy()
                        .await
                        .map_err(|e| sanitize_err(&e.to_string()))?;
                    let client = dl_net::build_client(proxy.as_deref())
                        .map_err(|e| sanitize_err(&e.to_string()))?;
                    dl_net::page_sniff::sniff_page(&client, &url)
                        .await
                        .map_err(|e| sanitize_err(&e.to_string()))
                })
                .await
                {
                    Ok(res) => res,
                    Err(_) => Err("网页嗅探超时（30秒）".into()),
                };
            ui.post(move |s, _w, _cx| {
                if s.capture.sniff_seq != seq {
                    return;
                }
                s.capture.sniff_busy = false;
                match outcome {
                    Ok(items) => {
                        let count = items.len();
                        s.capture.sniff_source = url;
                        s.capture.sniff_items = items;
                        s.capture.sniff_page = 0;
                        s.capture.status_err = None;
                        s.notice = if count == 0 {
                            "嗅探完成，未发现可下载资源".into()
                        } else {
                            format!("嗅探完成，共发现 {count} 条资源")
                        };
                    }
                    Err(err) => {
                        s.capture.status_err = Some(format!("网页嗅探失败：{err}"));
                        s.notice = "网页嗅探失败".into();
                    }
                }
            });
        });
        if !queued {
            self.capture.sniff_busy = false;
            self.notice = "后台任务繁忙，请稍后再试".into();
        }
    }

    fn start_inspect(&mut self, override_url: Option<String>, cx: &mut Context<Self>) {
        let parsed = match override_url {
            Some(u) => validate_http_url(&u),
            None => self.capture_input_url(cx),
        };
        let url = match parsed {
            Ok(u) => u,
            Err(msg) => {
                self.capture.status_err = Some(msg.clone());
                self.notice = msg;
                return;
            }
        };
        self.capture.inspect_seq = self.capture.inspect_seq.wrapping_add(1);
        let seq = self.capture.inspect_seq;
        self.capture.inspect_busy = true;
        self.capture.status_err = None;
        self.notice = "正在通过 yt-dlp 探测视频信息...".into();

        let queued = self.job(move |engine, ui| async move {
            let outcome: Result<InspectResult, String> = match tokio::time::timeout(
                INSPECT_TIMEOUT,
                dl_engine::ytdlp_task::inspect_url(&engine, &url),
            )
            .await
            {
                Ok(Ok(res)) => Ok(res),
                Ok(Err(e)) => Err(sanitize_err(&e.to_string())),
                Err(_) => Err("yt-dlp 探测超时（40秒）".into()),
            };
            ui.post(move |s, _w, _cx| {
                if s.capture.inspect_seq != seq {
                    return;
                }
                s.capture.inspect_busy = false;
                match outcome {
                    Ok(res) => {
                        s.notice = match &res {
                            InspectResult::Video { formats, .. } => {
                                format!("探测成功，共 {} 个可选格式", formats.len())
                            }
                            InspectResult::Playlist { total_count, .. } => {
                                format!("探测成功，播放列表共 {total_count} 项")
                            }
                        };
                        s.capture.inspect_url = url;
                        s.capture.inspect_result = Some(res);
                        s.capture.selected_format = None;
                        s.capture.inspect_page = 0;
                        s.capture.status_err = None;
                    }
                    Err(err) => {
                        s.capture.status_err = Some(format!("yt-dlp 探测失败：{err}"));
                        s.notice = "yt-dlp 探测失败".into();
                    }
                }
            });
        });
        if !queued {
            self.capture.inspect_busy = false;
            self.notice = "后台任务繁忙，请稍后再试".into();
        }
    }

    fn enqueue_capture(
        &mut self,
        url: String,
        referer: Option<String>,
        format: Option<String>,
        cx: &mut Context<Self>,
    ) {
        let valid_url = match validate_http_url(&url) {
            Ok(u) => u,
            Err(msg) => {
                self.capture.status_err = Some(msg.clone());
                self.notice = msg;
                return;
            }
        };
        let mut task = CreateTask::of(valid_url);
        task.dir = self.capture_dir(cx);
        task.format = format;
        if let Some(ref_url) = referer.filter(|r| !r.trim().is_empty()) {
            let mut headers = HashMap::new();
            headers.insert("Referer".into(), ref_url);
            task.headers = Some(headers);
        }
        self.notice = "正在创建下载任务...".into();
        let queued = self.job(move |engine, ui| async move {
            let outcome: Result<(), String> =
                match tokio::time::timeout(TASK_TIMEOUT, engine.create_task(task)).await {
                    Ok(Ok(_)) => Ok(()),
                    Ok(Err(e)) => Err(sanitize_err(&e.to_string())),
                    Err(_) => Err("创建任务超时".into()),
                };
            ui.post(move |s, _w, _cx| match outcome {
                Ok(()) => {
                    s.capture.status_err = None;
                    s.notice = "已加入下载队列".into();
                    s.resync();
                    s.go(0);
                }
                Err(err) => {
                    s.capture.status_err = Some(format!("加入下载失败：{err}"));
                    s.notice = "加入下载失败".into();
                }
            });
        });
        if !queued {
            self.notice = "后台任务繁忙，请稍后再试".into();
        }
    }

    fn enqueue_playlist_page(&mut self, urls: Vec<String>, cx: &mut Context<Self>) {
        let valid: Vec<String> = urls
            .into_iter()
            .take(PAGE_SIZE)
            .filter_map(|u| validate_http_url(&u).ok())
            .collect();
        if valid.is_empty() {
            self.notice = "当前页没有可下载的有效链接".into();
            return;
        }
        let dir = self.capture_dir(cx);
        self.notice = format!("正在批量加入 {} 个任务...", valid.len());
        let queued = self.job(move |engine, ui| async move {
            let (mut ok, mut fail) = (0usize, 0usize);
            for url in valid {
                let mut task = CreateTask::of(url);
                task.dir.clone_from(&dir);
                match tokio::time::timeout(TASK_TIMEOUT, engine.create_task(task)).await {
                    Ok(Ok(_)) => ok += 1,
                    _ => fail += 1,
                }
            }
            ui.post(move |s, _w, _cx| {
                if ok > 0 {
                    s.capture.status_err = None;
                    s.notice = if fail == 0 {
                        format!("已加入 {ok} 个下载任务")
                    } else {
                        format!("已加入 {ok} 个任务，{fail} 个失败")
                    };
                    s.resync();
                    s.go(0);
                } else {
                    s.capture.status_err = Some("当前页任务全部创建失败".into());
                    s.notice = "批量加入下载失败".into();
                }
            });
        });
        if !queued {
            self.notice = "后台任务繁忙，请稍后再试".into();
        }
    }
}

fn validate_http_url(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("请先输入链接地址".into());
    }
    let parsed = url::Url::parse(trimmed)
        .map_err(|_| "链接格式无效，请输入完整 http/https 地址".to_string())?;
    if !matches!(parsed.scheme(), "http" | "https") || parsed.host_str().is_none() {
        return Err("仅支持有效的 http/https 链接".into());
    }
    Ok(trimmed.to_string())
}

fn display_url(raw: &str) -> String {
    match url::Url::parse(raw) {
        Ok(u) => {
            let host = u.host_str().unwrap_or("***");
            match u.port() {
                Some(port) => format!("{}://{host}:{port}{}", u.scheme(), u.path()),
                None => format!("{}://{host}{}", u.scheme(), u.path()),
            }
        }
        Err(_) => truncate_text(raw, 48),
    }
}

fn sanitize_err(raw: &str) -> String {
    let mut parts = Vec::new();
    for tok in raw.split_whitespace() {
        let lower = tok.to_ascii_lowercase();
        let trimmed =
            tok.trim_matches(|c: char| matches!(c, '\'' | '"' | '(' | ')' | '[' | ']' | ',' | ';'));
        if trimmed.contains("://") {
            parts.push(display_url(trimmed));
        } else if lower.contains("authorization")
            || lower.contains("cookie")
            || lower.contains("bearer")
            || lower.contains("password=")
            || lower.contains("token=")
            || lower.contains("secret=")
            || lower.contains("apikey=")
            || lower.contains("api_key=")
            || (tok.contains('@') && tok.split('@').next().is_some_and(|u| u.contains(':')))
        {
            parts.push("[已脱敏]".into());
        } else {
            parts.push(tok.to_string());
        }
    }
    let cleaned = parts.join(" ");
    if cleaned.is_empty() {
        "未知错误".into()
    } else {
        truncate_text(&cleaned, 160)
    }
}

fn source_label(src: &str) -> &str {
    match src.to_ascii_lowercase().as_str() {
        "video" => "视频标签",
        "audio" => "音频标签",
        "source" => "媒体源",
        "link" => "页面链接",
        "direct" => "直链",
        "meta" | "og" => "页面元数据",
        "script" => "脚本提取",
        other if !other.is_empty() => src,
        _ => "网页",
    }
}

fn kind_label(kind: &str) -> &str {
    match kind.to_ascii_lowercase().as_str() {
        "video" => "视频",
        "hls" | "m3u8" => "HLS 流",
        "dash" | "mpd" => "DASH 流",
        "audio" => "音频",
        "archive" => "压缩包",
        "binary" => "安装包",
        "doc" | "file" => "文档",
        "image" => "图片",
        "other" => "文件",
        other if !other.is_empty() => kind,
        _ => "文件",
    }
}

fn is_stream(url: &str, kind: &str) -> bool {
    let u = url.to_ascii_lowercase();
    let k = kind.to_ascii_lowercase();
    k.contains("m3u8")
        || k.contains("hls")
        || k.contains("mpd")
        || k.contains("dash")
        || u.contains(".m3u8")
        || u.contains(".mpd")
}

fn page_bounds(len: usize, page: usize) -> (usize, usize, usize, usize) {
    let pages = len.div_ceil(PAGE_SIZE).max(1);
    let cur = page.min(pages - 1);
    let start = cur * PAGE_SIZE;
    let end = (start + PAGE_SIZE).min(len);
    (cur, pages, start, end)
}

fn format_bytes(bytes: u64) -> String {
    const UNITS: [&str; 4] = ["B", "KB", "MB", "GB"];
    let mut val = bytes;
    let mut rem = 0u64;
    let mut unit = 0usize;
    while val >= 1024 && unit + 1 < UNITS.len() {
        rem = (val % 1024) * 10 / 1024;
        val /= 1024;
        unit += 1;
    }
    if unit == 0 {
        format!("{val} B")
    } else {
        format!("{val}.{rem} {}", UNITS[unit])
    }
}

fn format_duration(sec: Option<f64>) -> String {
    let Some(s) = sec.filter(|v| v.is_finite() && *v >= 0.0) else {
        return "未知".into();
    };
    let total = s.clamp(0.0, 359_999.0).round() as u64;
    let (h, m, rem) = (total / 3600, (total % 3600) / 60, total % 60);
    if h > 0 {
        format!("{h:02}:{m:02}:{rem:02}")
    } else {
        format!("{m:02}:{rem:02}")
    }
}

fn truncate_text(text: &str, max_chars: usize) -> String {
    let mut chars = text.chars();
    let head: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        format!("{head}...")
    } else {
        head
    }
}

#[cfg(test)]
mod tests {
    use super::{display_url, is_stream, page_bounds, sanitize_err, validate_http_url};

    #[test]
    fn validate_http_url_checks_scheme_and_host() {
        assert_eq!(
            validate_http_url("  https://example.com/v.mp4  ").unwrap(),
            "https://example.com/v.mp4"
        );
        assert!(validate_http_url("").is_err());
        assert!(validate_http_url("ftp://example.com/a").is_err());
        assert!(validate_http_url("not-a-url").is_err());
    }

    #[test]
    fn display_url_strips_query_and_creds() {
        assert_eq!(
            display_url("https://user:pass@cdn.example.com:8443/a/b.mp4?token=secret#x"),
            "https://cdn.example.com:8443/a/b.mp4"
        );
    }

    #[test]
    fn sanitize_err_redacts_secrets_and_urls() {
        let out = sanitize_err("failed https://u:p@host.test/p?sig=1 token=abc Authorization");
        assert!(!out.contains("sig=1"));
        assert!(!out.contains("token=abc"));
        assert!(out.contains("https://host.test/p"));
        assert!(out.contains("[已脱敏]"));
    }

    #[test]
    fn stream_detection_and_pagination_bounds() {
        assert!(is_stream("https://a.test/live.m3u8?k=1", "other"));
        assert!(is_stream("https://a.test/video", "dash"));
        assert!(!is_stream("https://a.test/file.mp4", "video"));
        assert_eq!(page_bounds(0, 5), (0, 1, 0, 0));
        assert_eq!(page_bounds(25, 1), (1, 3, 10, 20));
        assert_eq!(page_bounds(25, 9), (2, 3, 20, 25));
    }
}
