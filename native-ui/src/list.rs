use super::*;

fn file_tag(name: &str) -> &'static str {
    let ext = name.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
    match ext.as_str() {
        "iso" | "img" | "dmg" => "镜像",
        "mp4" | "mkv" | "mov" | "avi" | "webm" | "m3u8" => "视频",
        "mp3" | "flac" | "wav" | "aac" | "ogg" => "音频",
        "zip" | "tar" | "gz" | "7z" | "rar" | "xz" | "zst" => "压缩",
        "exe" | "msi" | "pkg" | "deb" | "rpm" | "apk" => "安装",
        "pdf" | "doc" | "docx" | "epub" | "md" | "txt" | "csv" => "文档",
        "png" | "jpg" | "jpeg" | "webp" | "svg" | "gif" => "图片",
        _ => "文件",
    }
}

fn status_colors(status: usize, p: &Palette) -> (u32, (u32, u32)) {
    match status {
        1 => (p.active_bar, p.active_badge),
        4 => (p.done_bar, p.done_badge),
        _ => (p.idle_bar, p.idle_badge),
    }
}

fn action_meta(status: usize, real: bool) -> (&'static str, bool) {
    match status {
        1 => ("暂停", false),
        2 => ("开始", true),
        3 => ("恢复", true),
        4 if real => ("打开目录", false),
        4 => ("详情", false),
        5 => ("重试", true),
        6 => ("重下", false),
        _ => ("详情", false),
    }
}

fn sort_label(sort: usize) -> &'static str {
    match sort {
        1 => "排序：名称",
        2 => "排序：进度",
        _ => "排序：默认",
    }
}

impl MainView {
    pub(super) fn list(&self, wide: bool, cx: &mut Context<Self>) -> AnyElement {
        let p = Palette::of(self.dark);
        let filter_name = STATUS.get(self.filter).copied().unwrap_or("全部");
        let title = if self.filter == 0 {
            "下载列表".to_string()
        } else {
            format!("下载列表 · {filter_name}")
        };
        let summary = format!(
            "显示 {} / 共 {} 项 · 已选 {} 项",
            self.matched.len(),
            self.tasks.len(),
            self.selected.len()
        );
        let all_checked =
            !self.matched.is_empty() && self.matched.iter().all(|i| self.selected.contains(i));

        let header = div()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(8.))
            .flex_shrink_0()
            .child(
                div()
                    .flex()
                    .items_baseline()
                    .gap(px(10.))
                    .min_w_0()
                    .child(
                        div()
                            .text_size(px(16.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(p.fg))
                            .child(title),
                    )
                    .child(
                        div()
                            .text_size(px(12.))
                            .text_color(rgb(p.muted))
                            .child(summary),
                    ),
            );

        let quick_bar = div()
            .flex()
            .items_center()
            .gap(px(6.))
            .flex_shrink_0()
            .child(
                div()
                    .flex_1()
                    .min_w(px(160.))
                    .child(Input::new(&self.quick_link).small()),
            )
            .child(btn(
                "quick-go",
                "立即下载",
                true,
                self.dark,
                cx,
                |s, w, cx| s.submit_quick_link(w, cx),
            ))
            .children((self.service.is_some() && wide).then(|| {
                btn(
                    "quick-confirm",
                    "确认弹窗",
                    false,
                    self.dark,
                    cx,
                    |s, w, cx| {
                        let raw = s.quick_link.read(cx).value().trim().to_string();
                        if raw.is_empty() {
                            s.notice = "请先粘贴 HTTP/HTTPS 链接".into();
                            return;
                        }
                        if s.quick_confirm_url(&raw, cx) {
                            s.quick_link.update(cx, |i, cx| i.set_value("", w, cx));
                        }
                    },
                )
            }));

        let toolbar = div()
            .flex()
            .items_center()
            .gap(px(6.))
            .flex_shrink_0()
            .child(
                div()
                    .flex_1()
                    .min_w(px(140.))
                    .child(Input::new(&self.input).small()),
            )
            .child(btn(
                "list-clear",
                "清空",
                false,
                self.dark,
                cx,
                |s, window, cx| {
                    let had_query = !s.query.is_empty() || !s.input.read(cx).value().is_empty();
                    s.input.update(cx, |i, cx| i.set_value("", window, cx));
                    s.query.clear();
                    if !had_query && s.filter != 0 {
                        s.filter = 0;
                        s.notice = "已重置状态筛选".into();
                    } else {
                        s.notice = "已清空搜索条件".into();
                    }
                    s.confirm = None;
                    s.refresh();
                },
            ))
            .child(btn(
                "list-sort",
                sort_label(self.sort),
                false,
                self.dark,
                cx,
                |s, _, _| {
                    s.sort = (s.sort + 1) % 3;
                    s.confirm = None;
                    s.refresh();
                    s.notice = format!("已切换为{}", sort_label(s.sort));
                },
            ))
            .child(btn(
                "list-density",
                if self.compact {
                    "布局：紧凑"
                } else {
                    "布局：舒适"
                },
                false,
                self.dark,
                cx,
                |s, _, _| {
                    s.compact = !s.compact;
                    s.notice = if s.compact {
                        "紧凑行高"
                    } else {
                        "舒适行高"
                    }
                    .into();
                },
            ));

        let batch = div()
            .flex()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap(px(6.))
            .flex_shrink_0()
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(6.))
                    .child(btn(
                        "batch-all",
                        "全选",
                        false,
                        self.dark,
                        cx,
                        |s, _, _| {
                            s.confirm = None;
                            if s.matched.is_empty() {
                                s.notice = "当前列表无可选项".into();
                                return;
                            }
                            s.selected.extend(s.matched.iter().copied());
                            s.notice = format!("已全选 {} 项", s.selected.len());
                        },
                    ))
                    .child(btn(
                        "batch-none",
                        "取消选择",
                        false,
                        self.dark,
                        cx,
                        |s, _, _| {
                            s.confirm = None;
                            if s.selected.is_empty() {
                                s.notice = "当前未选择任务".into();
                            } else {
                                s.selected.clear();
                                s.notice = "已清空选择".into();
                            }
                        },
                    ))
                    .child(btn(
                        "batch-pause",
                        "暂停",
                        false,
                        self.dark,
                        cx,
                        |s, _, _| {
                            s.batch_apply(3, &[1, 2], "暂停");
                        },
                    ))
                    .child(btn(
                        "batch-resume",
                        "恢复",
                        false,
                        self.dark,
                        cx,
                        |s, _, _| {
                            s.batch_apply(1, &[2, 3], "恢复");
                        },
                    ))
                    .child(btn(
                        "batch-retry",
                        "重试",
                        false,
                        self.dark,
                        cx,
                        |s, _, _| {
                            s.batch_apply(1, &[5, 6], "重试");
                        },
                    ))
                    .child(btn(
                        "batch-cancel",
                        "取消",
                        false,
                        self.dark,
                        cx,
                        |s, _, _| {
                            if s.selected.is_empty() {
                                s.notice = "请先勾选要取消的任务".into();
                                return;
                            }
                            let n = s
                                .selected
                                .iter()
                                .filter(|&&i| {
                                    s.tasks
                                        .get(i)
                                        .is_some_and(|t| t.status != 4 && t.status != 6)
                                })
                                .count();
                            if n == 0 {
                                s.confirm = None;
                                s.notice = "所选任务均已完成或已取消".into();
                            } else {
                                s.confirm = Some(usize::MAX);
                                s.notice.clear();
                            }
                        },
                    )),
            )
            .child(
                div()
                    .text_size(px(11.))
                    .text_color(rgb(p.muted))
                    .truncate()
                    .child(self.notice.clone()),
            );

        let drawer_open =
            wide && self.page == 0 && self.detail.is_some_and(|i| i < self.tasks.len());
        let show_speed = wide && !drawer_open;
        let table_head = div()
            .flex()
            .items_center()
            .gap(px(8.))
            .h(px(28.))
            .px(px(10.))
            .pr(px(16.))
            .flex_shrink_0()
            .bg(rgb(p.header))
            .border_b_1()
            .border_color(rgb(p.border))
            .text_size(px(11.))
            .text_color(rgb(p.muted))
            .child(
                div()
                    .id("head-check")
                    .w(px(16.))
                    .h(px(16.))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(3.))
                    .border_1()
                    .cursor_pointer()
                    .border_color(rgb(if all_checked { p.active_bar } else { p.border }))
                    .bg(rgb(if all_checked { p.active_bar } else { p.card }))
                    .text_color(rgb(0xffffff))
                    .text_size(px(10.))
                    .on_click(cx.listener(|s, _, _, cx| {
                        s.confirm = None;
                        let all = !s.matched.is_empty()
                            && s.matched.iter().all(|i| s.selected.contains(i));
                        if all {
                            s.selected.clear();
                        } else {
                            s.selected.extend(s.matched.iter().copied());
                        }
                        cx.notify();
                    }))
                    .child(if all_checked { "✓" } else { "" }),
            )
            .child(div().flex_1().min_w_0().child("任务名称"))
            .child(div().w(px(104.)).flex_shrink_0().child("进度"))
            .children(show_speed.then(|| {
                div().w(px(90.)).flex_shrink_0().flex().justify_end().child(
                    if self.service.is_some() {
                        "速度"
                    } else {
                        "速度 · 示例"
                    },
                )
            }))
            .child(
                div()
                    .w(px(54.))
                    .flex_shrink_0()
                    .flex()
                    .justify_center()
                    .child("状态"),
            )
            .child(
                div()
                    .w(px(60.))
                    .flex_shrink_0()
                    .flex()
                    .justify_end()
                    .child("操作"),
            );

        let body = if self.matched.is_empty() {
            self.empty_state(&p, cx).into_any_element()
        } else {
            div()
                .relative()
                .flex_1()
                .min_h_0()
                .w_full()
                .child(
                    gpui_kit::uniform_list(
                        "tasks",
                        self.matched.len(),
                        cx.processor(move |this, range: std::ops::Range<usize>, _, cx| {
                            range
                                .filter_map(|pos| {
                                    let idx = *this.matched.get(pos)?;
                                    Some(this.task_row(pos, idx, show_speed, cx))
                                })
                                .collect::<Vec<_>>()
                        }),
                    )
                    .track_scroll(&self.scroll)
                    .size_full(),
                )
                .child(gpui_kit::component::scroll::Scrollbar::vertical(
                    &self.scroll,
                ))
                .into_any_element()
        };

        let list_card = div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .w_full()
            .rounded(px(8.))
            .border_1()
            .border_color(rgb(p.border))
            .bg(rgb(p.card))
            .overflow_hidden()
            .child(table_head)
            .child(body);

        let mut root = div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .bg(rgb(p.bg))
            .p(px(12.))
            .gap(px(8.))
            .child(header)
            .child(if self.selected.is_empty() {
                div()
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .child(quick_bar)
                    .child(toolbar)
                    .into_any_element()
            } else {
                batch.into_any_element()
            });

        if let Some(bar) = self.confirm_bar(&p, cx) {
            root = root.child(bar);
        }

        let main_area = root.child(list_card);
        let drawer = (wide && self.page == 0)
            .then(|| self.detail.filter(|&i| i < self.tasks.len()))
            .flatten()
            .map(|idx| self.detail_drawer(idx, &p, cx));
        if let Some(drawer) = drawer {
            div()
                .flex()
                .flex_row()
                .flex_1()
                .min_w_0()
                .min_h_0()
                .bg(rgb(p.bg))
                .child(main_area)
                .child(drawer)
                .into_any_element()
        } else {
            main_area.into_any_element()
        }
    }

    pub(super) fn submit_quick_link(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let raw = self.quick_link.read(cx).value().trim().to_string();
        if raw.is_empty() {
            self.notice = "请先输入或粘贴 HTTP/HTTPS 下载链接".into();
            return;
        }
        let Ok(parsed) = url::Url::parse(&raw) else {
            self.notice = "链接格式无效，仅支持 http/https".into();
            return;
        };
        if !matches!(parsed.scheme(), "http" | "https") || parsed.host_str().is_none() {
            self.notice = "仅支持 http/https 下载链接".into();
            return;
        }
        if self.service.is_some() {
            let raw_dir = self.dir.read(cx).value().trim().to_string();
            let dir = if raw_dir.is_empty() {
                service::downloads().to_string_lossy().into_owned()
            } else {
                raw_dir
            };
            self.submit(Action::Add {
                urls: vec![parsed.as_str().to_string()],
                dir,
                paused: false,
            });
            self.quick_link.update(cx, |i, cx| i.set_value("", w, cx));
            return;
        }
        let name = parsed
            .path_segments()
            .and_then(|s| s.rev().find(|seg| !seg.is_empty()))
            .unwrap_or("quick-download.bin")
            .to_string();
        let idx = self.tasks.len();
        self.tasks.push(Item {
            name: name.clone(),
            url: parsed.as_str().to_string(),
            percent: 0,
            status: 1,
        });
        self.detail = Some(idx);
        self.quick_link.update(cx, |i, cx| i.set_value("", w, cx));
        self.refresh();
        self.notice = format!("演示模式：已快速添加 {name}");
    }

    fn detail_drawer(&self, idx: usize, p: &Palette, cx: &mut Context<Self>) -> Div {
        let dark = self.dark;
        let real = self.service.is_some();
        let item = &self.tasks[idx];
        let dir = if real {
            self.records
                .get(idx)
                .map(|r| r.dir.clone())
                .unwrap_or_default()
        } else {
            self.dir.read(cx).value().to_string()
        };
        let save_dir = if dir.trim().is_empty() {
            "默认下载目录".to_string()
        } else {
            dir
        };
        let header = div()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(6.))
            .px(px(12.))
            .py(px(10.))
            .bg(rgb(p.header))
            .border_b_1()
            .border_color(rgb(p.border))
            .flex_shrink_0()
            .child(
                div()
                    .text_sm()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(rgb(p.fg))
                    .child("任务详情"),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .children(real.then(|| {
                        btn(
                            "dr-popup",
                            "独立进度窗",
                            false,
                            dark,
                            cx,
                            move |s, _, cx| {
                                s.open_progress_popup_for_idx(idx, cx);
                            },
                        )
                    }))
                    .child(btn("dr-close", "关闭", false, dark, cx, |s, _, _| {
                        s.detail = None;
                    })),
            );
        let status_color = match item.status {
            1 => p.active_bar,
            4 => p.done_bar,
            _ => p.idle_bar,
        };
        let (_, badge_c) = status_colors(item.status, p);
        let mut body = div()
            .flex()
            .flex_col()
            .gap(px(10.))
            .p(px(12.))
            .pb(px(20.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(6.))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_sm()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(p.fg))
                            .child(item.name.clone()),
                    )
                    .child(
                        div()
                            .px(px(6.))
                            .py(px(2.))
                            .rounded(px(4.))
                            .bg(rgb(badge_c.0))
                            .text_color(rgb(badge_c.1))
                            .text_size(px(11.))
                            .child(STATUS.get(item.status).copied().unwrap_or("未知")),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .text_xs()
                    .text_color(rgb(p.muted))
                    .child(format!("来源：{}", item.url))
                    .child(format!("目录：{save_dir}")),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .text_xs()
                            .child(div().text_color(rgb(p.muted)).child("当前进度"))
                            .child(
                                div()
                                    .font_semibold()
                                    .text_color(rgb(p.fg))
                                    .child(format!("{}%", item.percent)),
                            ),
                    )
                    .child(
                        div()
                            .w_full()
                            .h(px(6.))
                            .rounded(px(3.))
                            .bg(rgb(p.track))
                            .overflow_hidden()
                            .child(
                                div()
                                    .h_full()
                                    .rounded(px(3.))
                                    .bg(rgb(status_color))
                                    .w(relative(item.percent.min(100) as f32 / 100.0)),
                            ),
                    )
                    .children(
                        real.then(|| self.stats(idx))
                            .filter(|s| !s.is_empty())
                            .map(|s| div().text_xs().text_color(rgb(p.muted)).child(s)),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(px(6.))
                    .children((item.status == 1).then(|| {
                        btn("dr-pause", "暂停", false, dark, cx, move |s, _, _| {
                            s.control(idx, 3);
                        })
                    }))
                    .children(matches!(item.status, 2 | 3).then(|| {
                        btn("dr-resume", "继续", true, dark, cx, move |s, _, _| {
                            s.control(idx, 1);
                        })
                    }))
                    .children(matches!(item.status, 4..=6).then(|| {
                        btn(
                            "dr-retry",
                            if item.status == 4 {
                                "重新下载"
                            } else {
                                "重试"
                            },
                            item.status == 5,
                            dark,
                            cx,
                            move |s, _, _| {
                                s.control(idx, 1);
                            },
                        )
                    })),
            );
        if real {
            body = body.child(
                div()
                    .pt(px(8.))
                    .border_t_1()
                    .border_color(rgb(p.border))
                    .child(self.task_panel(idx, cx)),
            );
        }
        let island = div()
            .w(px(344.))
            .flex_1()
            .min_h_0()
            .rounded(px(12.))
            .border_1()
            .border_color(rgb(p.border))
            .bg(rgb(p.card))
            .shadow_lg()
            .overflow_hidden()
            .flex()
            .flex_col()
            .child(header)
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scrollbar()
                    .id("drawer-scroll")
                    .child(body),
            );
        div()
            .h_full()
            .py(px(12.))
            .pr(px(12.))
            .bg(rgb(p.bg))
            .flex()
            .flex_col()
            .flex_shrink_0()
            .child(island)
    }

    pub(super) fn render_ctx_menu(
        &self,
        window: &Window,
        p: &Palette,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let (idx, pos) = self.ctx_menu?;
        let item = self.tasks.get(idx)?;
        let real = self.service.is_some();
        let rec_id = real
            .then(|| self.records.get(idx).map(|r| r.id.clone()))
            .flatten();
        let url = item.url.clone();
        let status = item.status;
        let vp = window.viewport_size();
        let left = f32::from(pos.x)
            .min((f32::from(vp.width) - 184.0).max(8.0))
            .max(8.0);
        let top = f32::from(pos.y)
            .min((f32::from(vp.height) - 250.0).max(8.0))
            .max(8.0);
        let dark = self.dark;

        type MenuAction = Box<dyn Fn(&mut MainView, &mut Window, &mut Context<MainView>)>;
        let menu_item = |id: &'static str,
                         label: &'static str,
                         danger: bool,
                         cx: &mut Context<Self>,
                         f: MenuAction| {
            let fg = if danger {
                if dark { 0xfca5a5 } else { 0xb91c1c }
            } else {
                p.fg
            };
            let hover_bg = if danger {
                if dark { 0x3b1d23 } else { 0xfef2f2 }
            } else {
                p.header
            };
            div()
                .id(id)
                .h(px(28.))
                .px(px(10.))
                .rounded(px(4.))
                .flex()
                .items_center()
                .text_xs()
                .text_color(rgb(fg))
                .hover(move |s| s.bg(rgb(hover_bg)))
                .cursor_pointer()
                .on_click(cx.listener(move |s, _, w, cx| {
                    s.ctx_menu = None;
                    f(s, w, cx);
                    cx.notify();
                }))
                .child(label)
        };

        let mut items: Vec<AnyElement> = Vec::new();
        if let Some(tid) = rec_id.clone() {
            items.push(
                menu_item(
                    "ctx-open-dir",
                    "打开所在目录",
                    false,
                    cx,
                    Box::new(move |s, _, _| s.ops_open_dir(&tid)),
                )
                .into_any_element(),
            );
        }
        items.push(
            menu_item(
                "ctx-copy-url",
                "复制下载链接",
                false,
                cx,
                Box::new(move |s, _, cx| {
                    cx.write_to_clipboard(ClipboardItem::new_string(url.clone()));
                    s.notice = "已复制下载链接".into();
                }),
            )
            .into_any_element(),
        );
        if real {
            items.push(
                menu_item(
                    "ctx-progress",
                    "打开独立进度窗",
                    false,
                    cx,
                    Box::new(move |s, _, cx| s.open_progress_popup_for_idx(idx, cx)),
                )
                .into_any_element(),
            );
        }
        if status == 1 {
            items.push(
                menu_item(
                    "ctx-pause",
                    "暂停下载",
                    false,
                    cx,
                    Box::new(move |s, _, _| s.control(idx, 3)),
                )
                .into_any_element(),
            );
        } else if matches!(status, 2 | 3) {
            items.push(
                menu_item(
                    "ctx-resume",
                    "恢复下载",
                    false,
                    cx,
                    Box::new(move |s, _, _| s.control(idx, 1)),
                )
                .into_any_element(),
            );
        } else if matches!(status, 4..=6) {
            items.push(
                menu_item(
                    "ctx-retry",
                    if status == 4 {
                        "重新下载"
                    } else {
                        "重试下载"
                    },
                    false,
                    cx,
                    Box::new(move |s, _, _| s.control(idx, 1)),
                )
                .into_any_element(),
            );
        }
        items.push(
            menu_item(
                "ctx-detail",
                "查看详情",
                false,
                cx,
                Box::new(move |s, w, _| {
                    s.detail = Some(idx);
                    if w.viewport_size().width < px(1000.0) {
                        s.go(2);
                    }
                }),
            )
            .into_any_element(),
        );
        if matches!(status, 1..=3) {
            items.push(
                div()
                    .pt(px(3.))
                    .mt(px(3.))
                    .border_t_1()
                    .border_color(rgb(p.border))
                    .child(menu_item(
                        "ctx-cancel",
                        "取消任务",
                        true,
                        cx,
                        Box::new(move |s, _, _| {
                            s.confirm = Some(idx);
                        }),
                    ))
                    .into_any_element(),
            );
        } else if let Some(tid) = rec_id {
            items.push(
                div()
                    .pt(px(3.))
                    .mt(px(3.))
                    .border_t_1()
                    .border_color(rgb(p.border))
                    .child(menu_item(
                        "ctx-remove",
                        "移除记录",
                        true,
                        cx,
                        Box::new(move |s, _, _| {
                            s.detail = None;
                            s.ops_confirm_remove(&tid);
                        }),
                    ))
                    .into_any_element(),
            );
        }

        Some(
            div()
                .id("ctx-backdrop")
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|s, _, _, cx| {
                        s.ctx_menu = None;
                        cx.notify();
                    }),
                )
                .on_mouse_down(
                    MouseButton::Right,
                    cx.listener(|s, _, _, cx| {
                        s.ctx_menu = None;
                        cx.notify();
                    }),
                )
                .child(
                    div()
                        .absolute()
                        .left(px(left))
                        .top(px(top))
                        .w(px(172.))
                        .p(px(4.))
                        .rounded(px(8.))
                        .border_1()
                        .border_color(rgb(p.border))
                        .bg(rgb(p.card))
                        .shadow_lg()
                        .flex()
                        .flex_col()
                        .gap(px(2.))
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .children(items),
                )
                .into_any_element(),
        )
    }

    fn batch_apply(&mut self, next: usize, allow: &[usize], verb: &str) {
        self.confirm = None;
        if self.selected.is_empty() {
            self.notice = format!("请先勾选要{verb}的任务");
            return;
        }
        if self.service.is_some() {
            let ids: Vec<usize> = self
                .selected
                .iter()
                .copied()
                .filter(|&i| self.tasks.get(i).is_some_and(|t| allow.contains(&t.status)))
                .collect();
            if ids.is_empty() {
                self.notice = format!("所选任务无可{verb}项");
                return;
            }
            let total = ids.len();
            let mut sent = 0usize;
            let mut err = None;
            if let Some(svc) = self.service.as_ref() {
                for i in ids {
                    let Some(r) = self.records.get(i) else {
                        continue;
                    };
                    let action = if next == 1 && r.status == 4 {
                        Action::Add {
                            urls: vec![r.url.clone()],
                            dir: r.dir.clone(),
                            paused: false,
                        }
                    } else {
                        Action::Control {
                            id: r.id.clone(),
                            next,
                        }
                    };
                    match svc.send(action) {
                        Ok(()) => sent += 1,
                        Err(e) => {
                            err = Some(e);
                            break;
                        }
                    }
                }
            }
            let unsent = total - sent;
            self.notice = if unsent == 0 {
                format!("已提交{verb} {sent} 项任务")
            } else if let Some(e) = err {
                format!("已提交{verb} {sent} 项，未提交 {unsent} 项：{e}")
            } else {
                format!("已提交{verb} {sent} 项，未提交 {unsent} 项")
            };
            return;
        }
        let mut n = 0usize;
        for &i in &self.selected {
            if let Some(t) = self.tasks.get_mut(i)
                && allow.contains(&t.status)
            {
                if t.status == 6 || t.percent >= 100 {
                    t.percent = 0;
                }
                t.status = next;
                n += 1;
            }
        }
        self.refresh();
        self.notice = if n == 0 {
            format!("所选任务无可{verb}项")
        } else {
            format!("已{verb} {n} 项任务")
        };
    }

    fn confirm_bar(&self, p: &Palette, cx: &mut Context<Self>) -> Option<Div> {
        let target = self.confirm?;
        let (msg, batch) = if target == usize::MAX {
            let n = self
                .selected
                .iter()
                .filter(|&&i| {
                    self.tasks
                        .get(i)
                        .is_some_and(|t| t.status != 4 && t.status != 6)
                })
                .count();
            if n == 0 {
                return None;
            }
            let tip = if self.service.is_some() {
                "将停止下载并保留记录"
            } else {
                "仅变更状态为已取消，不删除记录"
            };
            (format!("确认取消已选 {n} 项任务？{tip}"), true)
        } else {
            let name = self.tasks.get(target)?.name.as_str();
            (format!("确认取消任务「{name}」？"), false)
        };

        Some(
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap(px(8.))
                .px(px(10.))
                .py(px(6.))
                .flex_shrink_0()
                .rounded(px(6.))
                .border_1()
                .border_color(rgb(p.active_bar))
                .bg(rgb(p.header))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_size(px(12.))
                        .text_color(rgb(p.fg))
                        .child(msg),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .flex_shrink_0()
                        .child(btn_danger(
                            "confirm-ok",
                            "确认取消",
                            true,
                            self.dark,
                            cx,
                            move |s, _, _| {
                                if s.service.is_some() {
                                    s.confirm = None;
                                    if batch {
                                        let ids: Vec<usize> = s
                                            .selected
                                            .iter()
                                            .copied()
                                            .filter(|&i| {
                                                s.tasks
                                                    .get(i)
                                                    .is_some_and(|t| t.status != 4 && t.status != 6)
                                            })
                                            .collect();
                                        let total = ids.len();
                                        if total == 0 {
                                            s.notice = "所选任务均已完成或已取消".into();
                                        } else {
                                            let mut sent = 0usize;
                                            let mut err = None;
                                            if let Some(svc) = s.service.as_ref() {
                                                for i in ids {
                                                    let Some(r) = s.records.get(i) else {
                                                        continue;
                                                    };
                                                    match svc.send(Action::Control {
                                                        id: r.id.clone(),
                                                        next: 6,
                                                    }) {
                                                        Ok(()) => sent += 1,
                                                        Err(e) => {
                                                            err = Some(e);
                                                            break;
                                                        }
                                                    }
                                                }
                                            }
                                            let unsent = total - sent;
                                            s.notice = if unsent == 0 {
                                                format!("已提交取消 {sent} 项任务")
                                            } else if let Some(e) = err {
                                                format!(
                                                    "已提交取消 {sent} 项，未提交 {unsent} 项：{e}"
                                                )
                                            } else {
                                                format!("已提交取消 {sent} 项，未提交 {unsent} 项")
                                            };
                                        }
                                    } else if s
                                        .tasks
                                        .get(target)
                                        .is_some_and(|t| t.status != 4 && t.status != 6)
                                    {
                                        s.control(target, 6);
                                    } else {
                                        s.notice = "任务已完成或已取消".into();
                                    }
                                    return;
                                }
                                let mut n = 0usize;
                                if batch {
                                    for &i in &s.selected {
                                        if let Some(t) = s.tasks.get_mut(i)
                                            && t.status != 4
                                            && t.status != 6
                                        {
                                            t.status = 6;
                                            n += 1;
                                        }
                                    }
                                } else if let Some(t) = s.tasks.get_mut(target)
                                    && t.status != 4
                                    && t.status != 6
                                {
                                    t.status = 6;
                                    n = 1;
                                }
                                s.confirm = None;
                                s.refresh();
                                s.notice = format!("已取消 {n} 项任务");
                            },
                        ))
                        .child(btn(
                            "confirm-no",
                            "放弃",
                            false,
                            self.dark,
                            cx,
                            |s, _, _| {
                                s.confirm = None;
                                s.notice = "已放弃取消操作".into();
                            },
                        )),
                ),
        )
    }

    fn empty_state(&self, p: &Palette, cx: &mut Context<Self>) -> Div {
        let has_tasks = !self.tasks.is_empty();
        let title = if has_tasks {
            "没有匹配的任务"
        } else {
            "暂无下载任务"
        };
        let desc = if has_tasks {
            "当前筛选状态或搜索关键词下暂无结果，可重置条件或新建任务"
        } else if self.service.is_some() {
            "当前下载列表为空，点击下方按钮创建下载任务"
        } else {
            "当前内存预览列表为空，点击下方按钮创建下载任务"
        };
        let mut actions = div().flex().items_center().gap(px(8.)).pt(px(4.));
        if has_tasks {
            actions = actions.child(btn(
                "empty-reset",
                "重置筛选与搜索",
                true,
                self.dark,
                cx,
                |s, window, cx| {
                    s.filter = 0;
                    s.query.clear();
                    s.input.update(cx, |i, cx| i.set_value("", window, cx));
                    s.confirm = None;
                    s.refresh();
                    s.notice = "已重置筛选条件".into();
                },
            ));
        }
        actions = actions.child(btn(
            "empty-new",
            "新建下载",
            !has_tasks,
            self.dark,
            cx,
            |s, _, _| {
                s.go(1);
            },
        ));

        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .w_full()
            .items_center()
            .justify_center()
            .gap(px(6.))
            .p(px(24.))
            .child(
                div()
                    .text_size(px(14.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(rgb(p.fg))
                    .child(title),
            )
            .child(
                div()
                    .text_size(px(12.))
                    .text_color(rgb(p.muted))
                    .child(desc),
            )
            .child(actions)
    }

    fn task_row(&self, pos: usize, idx: usize, wide: bool, cx: &mut Context<Self>) -> AnyElement {
        let p = Palette::of(self.dark);
        let item = &self.tasks[idx];
        let checked = self.selected.contains(&idx);
        let pct = item.percent.min(100);
        let (bar_c, badge_c) = status_colors(item.status, &p);
        let real = self.service.is_some();
        let (act_label, act_primary) = action_meta(item.status, real);
        let status_text = STATUS.get(item.status).copied().unwrap_or("未知");
        let row_h = if self.compact { 42. } else { 56. };
        let speed_col = wide.then(|| {
            let text = if item.status == 4 {
                String::new()
            } else if real {
                self.speed(idx)
            } else if item.status == 1 {
                format!(
                    "{:.1} MB/s",
                    1.8 + (((idx % 27) * 13 + 5) % 27) as f32 * 0.7
                )
            } else {
                String::new()
            };
            div()
                .w(px(90.))
                .flex_shrink_0()
                .flex()
                .justify_end()
                .text_xs()
                .child(text)
        });

        let check = div()
            .id(("chk", idx))
            .w(px(16.))
            .h(px(16.))
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(3.))
            .border_1()
            .cursor_pointer()
            .border_color(rgb(if checked { p.active_bar } else { p.border }))
            .bg(rgb(if checked { p.active_bar } else { p.card }))
            .text_color(rgb(0xffffff))
            .text_size(px(10.))
            .on_click(cx.listener(move |s, ev: &ClickEvent, _, cx| {
                if ev.modifiers().shift
                    && let Some(anchor) = s.last_clicked_pos
                {
                    let (a, b) = (anchor.min(pos), anchor.max(pos));
                    let add = !s.selected.contains(&idx);
                    for p in a..=b {
                        if let Some(&ti) = s.matched.get(p) {
                            if add {
                                s.selected.insert(ti);
                            } else {
                                s.selected.remove(&ti);
                            }
                        }
                    }
                } else if !s.selected.remove(&idx) {
                    s.selected.insert(idx);
                }
                s.last_clicked_pos = Some(pos);
                s.confirm = None;
                cx.notify();
            }))
            .child(if checked { "✓" } else { "" });

        let mut info = div()
            .id(("open", idx))
            .flex()
            .flex_col()
            .justify_center()
            .flex_1()
            .min_w_0()
            .overflow_hidden()
            .gap(px(2.))
            .cursor_pointer()
            .on_click(cx.listener(move |s, _, w, cx| {
                s.detail = Some(idx);
                if w.viewport_size().width < px(1000.0) {
                    s.go(2);
                }
                cx.notify();
            }))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .min_w_0()
                    .child(
                        div()
                            .px(px(5.))
                            .py(px(1.))
                            .flex_shrink_0()
                            .rounded(px(3.))
                            .bg(rgb(p.header))
                            .border_1()
                            .border_color(rgb(p.border))
                            .text_size(px(10.))
                            .text_color(rgb(p.muted))
                            .child(file_tag(&item.name)),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_size(px(13.))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(rgb(p.fg))
                            .child(item.name.clone()),
                    ),
            );

        if !self.compact {
            let raw: &str = &item.url;
            let after_scheme = raw.split_once("://").map_or(raw, |(_, rest)| rest);
            let authority = after_scheme.split(['/', '?', '#']).next().unwrap_or("");
            let host_port = authority.rsplit_once('@').map_or(authority, |(_, h)| h);
            let host = if let Some(rest) = host_port.strip_prefix('[') {
                rest.split_once(']').map_or(host_port, |(h, _)| h)
            } else {
                host_port.split_once(':').map_or(host_port, |(h, _)| h)
            };
            let host_str = if host.is_empty() {
                raw.split(['?', '#']).next().unwrap_or(raw)
            } else {
                host
            };
            let display_sub = if let Some(rec) = self.records.get(idx) {
                if rec.status == 4 {
                    format!(
                        "{host_str} · {}",
                        Self::fmt_bytes(rec.total.unwrap_or(rec.downloaded))
                    )
                } else if let Some(total) = rec.total.filter(|&t| t > 0) {
                    format!(
                        "{host_str} · {} / {}",
                        Self::fmt_bytes(rec.downloaded),
                        Self::fmt_bytes(total)
                    )
                } else {
                    host_str.to_string()
                }
            } else {
                host_str.to_string()
            };
            info = info.child(
                div()
                    .w_full()
                    .truncate()
                    .text_size(px(11.))
                    .text_color(rgb(p.muted))
                    .child(display_sub),
            );
        }

        let progress = div()
            .flex()
            .items_center()
            .gap(px(6.))
            .w(px(104.))
            .flex_shrink_0()
            .child(
                div()
                    .w(px(66.))
                    .h(px(6.))
                    .rounded(px(3.))
                    .bg(rgb(p.track))
                    .overflow_hidden()
                    .child(
                        div()
                            .h_full()
                            .rounded(px(3.))
                            .w(px(66.0 * (pct as f32 / 100.0)))
                            .bg(rgb(bar_c)),
                    ),
            )
            .child(
                div()
                    .w(px(32.))
                    .text_size(px(11.))
                    .text_color(rgb(p.muted))
                    .child(format!("{pct}%")),
            );

        let badge = div()
            .w(px(54.))
            .flex_shrink_0()
            .flex()
            .justify_center()
            .child(
                div()
                    .px(px(6.))
                    .py(px(2.))
                    .rounded(px(4.))
                    .bg(rgb(badge_c.0))
                    .text_color(rgb(badge_c.1))
                    .text_size(px(11.))
                    .child(status_text),
            );

        let act = div()
            .w(px(74.))
            .flex_shrink_0()
            .flex()
            .justify_end()
            .child(btn(
                SharedString::from(format!("act-{idx}")),
                act_label,
                act_primary,
                self.dark,
                cx,
                move |s, w, _| {
                    s.confirm = None;
                    let st = match s.tasks.get(idx) {
                        Some(t) => t.status,
                        None => return,
                    };
                    if st == 4 && s.service.is_some() {
                        if let Some(tid) = s.records.get(idx).map(|r| r.id.clone()) {
                            s.ops_open_dir(&tid);
                        }
                        return;
                    }
                    if st == 4 || st == 0 || st > 6 {
                        s.detail = Some(idx);
                        if w.viewport_size().width < px(1000.0) {
                            s.go(2);
                        }
                        return;
                    }
                    if s.service.is_some() {
                        let next = if st == 1 { 3 } else { 1 };
                        s.control(idx, next);
                        return;
                    }
                    let msg = if let Some(t) = s.tasks.get_mut(idx) {
                        match t.status {
                            1 => {
                                t.status = 3;
                                format!("已暂停 {}", t.name)
                            }
                            2 => {
                                t.status = 1;
                                format!("已开始 {}", t.name)
                            }
                            3 => {
                                t.status = 1;
                                format!("已恢复 {}", t.name)
                            }
                            5 => {
                                t.status = 1;
                                if t.percent >= 100 {
                                    t.percent = 0;
                                }
                                format!("已重试 {}", t.name)
                            }
                            6 => {
                                t.status = 1;
                                t.percent = 0;
                                format!("已重新下载 {}", t.name)
                            }
                            _ => String::new(),
                        }
                    } else {
                        String::new()
                    };
                    s.refresh();
                    s.notice = msg;
                },
            ));

        div()
            .flex()
            .items_center()
            .gap(px(8.))
            .h(px(row_h))
            .w_full()
            .px(px(10.))
            .pr(px(16.))
            .flex_shrink_0()
            .overflow_hidden()
            .border_b_1()
            .border_color(rgb(p.border))
            .bg(rgb(if checked { p.header } else { p.card }))
            .hover(|s| s.bg(rgb(p.header)))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |s, ev: &MouseDownEvent, _, cx| {
                    s.ctx_menu = Some((idx, ev.position));
                    cx.notify();
                }),
            )
            .child(check)
            .child(info)
            .child(progress)
            .children(speed_col)
            .child(badge)
            .child(act)
            .into_any_element()
    }
}
