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

fn status_tag(status: usize) -> Tag {
    let label = STATUS.get(status).copied().unwrap_or("未知");
    match status {
        1 => Tag::color(ColorName::Blue).small().child(label),
        4 => Tag::color(ColorName::Green).small().child(label),
        5 => Tag::color(ColorName::Red).small().child(label),
        3 => Tag::color(ColorName::Amber).small().child(label),
        _ => Tag::secondary().small().child(label),
    }
}

fn bar_color_for(status: usize, p: &Palette) -> u32 {
    match status {
        1 => p.active_bar,
        4 => p.done_bar,
        5 => 0xef4444,
        _ => p.idle_bar,
    }
}

fn action_meta(status: usize, real: bool) -> (&'static str, bool, LucideIcon) {
    match status {
        1 => ("暂停", false, LucideIcon::Pause),
        2 => ("开始", true, LucideIcon::Play),
        3 => ("恢复", true, LucideIcon::Play),
        4 if real => ("打开目录", false, LucideIcon::FolderOpen),
        4 => ("详情", false, LucideIcon::Info),
        5 => ("重试", true, LucideIcon::RotateCcw),
        6 => ("重下", false, LucideIcon::RotateCcw),
        _ => ("详情", false, LucideIcon::Info),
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
        let some_checked =
            !self.matched.is_empty() && self.matched.iter().any(|i| self.selected.contains(i));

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
                            .text_size(px(18.))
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
                div().flex_1().min_w(px(160.)).child(
                    field_input(&self.quick_link, self.dark)
                        .prefix(Icon::new(LucideIcon::Link).small().text_color(rgb(p.muted))),
                ),
            )
            .child(btn_icon(
                "quick-go",
                LucideIcon::Download,
                "立即下载",
                true,
                cx,
                |s, w, cx| s.submit_quick_link(w, cx),
            ))
            .children((self.service.is_some() && wide).then(|| {
                btn_icon(
                    "quick-confirm",
                    LucideIcon::ExternalLink,
                    "确认弹窗",
                    false,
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
                div().flex_1().min_w(px(140.)).child(
                    field_input(&self.input, self.dark).prefix(
                        Icon::new(LucideIcon::Search)
                            .small()
                            .text_color(rgb(p.muted)),
                    ),
                ),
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
            .child(btn_icon(
                "list-sort",
                LucideIcon::ArrowUpDown,
                sort_label(self.sort),
                false,
                cx,
                |s, _, _| {
                    s.sort = (s.sort + 1) % 3;
                    s.confirm = None;
                    s.refresh();
                    s.notice = format!("已切换为{}", sort_label(s.sort));
                },
            ))
            .child(btn_icon(
                "list-density",
                LucideIcon::LayoutList,
                if self.compact {
                    "布局：紧凑"
                } else {
                    "布局：舒适"
                },
                false,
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
            .text_size(px(11.5))
            .font_weight(FontWeight::MEDIUM)
            .text_color(rgb(p.muted))
            .child(
                Checkbox::new("head-check")
                    .checked(all_checked)
                    .indeterminate(some_checked && !all_checked)
                    .on_change(cx.listener(|s, _, _, cx| {
                        s.confirm = None;
                        let all = !s.matched.is_empty()
                            && s.matched.iter().all(|i| s.selected.contains(i));
                        if all {
                            s.selected.clear();
                        } else {
                            s.selected.extend(s.matched.iter().copied());
                        }
                        cx.notify();
                    })),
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
                    .w(px(90.))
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
            toast("已提交下载任务", false, w, cx);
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

    fn detail_drawer(&self, idx: usize, p: &Palette, cx: &mut Context<Self>) -> AnyElement {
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
                    .text_size(px(14.))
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
                        btn_icon(
                            "dr-popup",
                            LucideIcon::ExternalLink,
                            "进度窗",
                            false,
                            cx,
                            move |s, _, cx| {
                                s.open_progress_popup_for_idx(idx, cx);
                            },
                        )
                        .small()
                    }))
                    .child(
                        Button::new("dr-close")
                            .ghost()
                            .small()
                            .icon(LucideIcon::X)
                            .tooltip("关闭详情 (Esc)")
                            .on_click(cx.listener(|s, _, _, cx| {
                                s.detail = None;
                                cx.notify();
                            })),
                    ),
            );
        let status_color = bar_color_for(item.status, p);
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
                            .text_size(px(15.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(p.fg))
                            .child(item.name.clone()),
                    )
                    .child(status_tag(item.status)),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .text_size(px(11.5))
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
                                    .font_family(MONO_FONT)
                                    .text_size(px(12.5))
                                    .font_semibold()
                                    .text_color(rgb(p.fg))
                                    .child(format!("{}%", item.percent)),
                            ),
                    )
                    .child(
                        Progress::new(("dr-prog", idx))
                            .small()
                            .value(item.percent.min(100) as f32)
                            .color(rgb(status_color)),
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
                        btn_icon(
                            "dr-pause",
                            LucideIcon::Pause,
                            "暂停",
                            false,
                            cx,
                            move |s, _, _| {
                                s.control(idx, 3);
                            },
                        )
                        .small()
                    }))
                    .children(matches!(item.status, 2 | 3).then(|| {
                        btn_icon(
                            "dr-resume",
                            LucideIcon::Play,
                            "继续",
                            true,
                            cx,
                            move |s, _, _| {
                                s.control(idx, 1);
                            },
                        )
                        .small()
                    }))
                    .children(matches!(item.status, 4..=6).then(|| {
                        btn_icon(
                            "dr-retry",
                            LucideIcon::RotateCcw,
                            if item.status == 4 {
                                "重新下载"
                            } else {
                                "重试"
                            },
                            item.status == 5,
                            cx,
                            move |s, _, _| {
                                s.control(idx, 1);
                            },
                        )
                        .small()
                    })),
            );
        if real {
            body = body
                .child(Separator::horizontal())
                .child(self.task_panel(idx, cx));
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
        let animated = if self.bench.is_none() {
            EffectTransition::new(std::time::Duration::from_millis(180))
                .ease(ease_out_cubic)
                .slide_x(px(16.0), px(0.0))
                .fade(0.0, 1.0)
                .apply(island, ("detail-island", idx))
                .into_any_element()
        } else {
            island.into_any_element()
        };
        div()
            .h_full()
            .py(px(12.))
            .pr(px(12.))
            .bg(rgb(p.bg))
            .flex()
            .flex_col()
            .flex_shrink_0()
            .child(animated)
            .into_any_element()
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

    fn empty_state(&self, _p: &Palette, cx: &mut Context<Self>) -> AnyElement {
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
        let mut actions = div().flex().items_center().justify_center().gap(px(8.));
        if has_tasks {
            actions = actions.child(btn_icon(
                "empty-reset",
                LucideIcon::RotateCcw,
                "重置筛选与搜索",
                true,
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
        actions = actions.child(btn_icon(
            "empty-new",
            LucideIcon::Plus,
            "新建下载",
            !has_tasks,
            cx,
            |s, _, _| {
                s.go(1);
            },
        ));

        Empty::new()
            .header(
                EmptyHeader::new()
                    .media(
                        EmptyMedia::new()
                            .with_variant(EmptyMediaVariant::Icon)
                            .child(Icon::new(if has_tasks {
                                LucideIcon::Search
                            } else {
                                LucideIcon::Inbox
                            })),
                    )
                    .title(EmptyTitle::new().child(title))
                    .description(EmptyDescription::new().child(desc)),
            )
            .content(EmptyContent::new().child(actions))
            .into_any_element()
    }

    fn task_row(&self, pos: usize, idx: usize, wide: bool, cx: &mut Context<Self>) -> AnyElement {
        let p = Palette::of(self.dark);
        let item = &self.tasks[idx];
        let checked = self.selected.contains(&idx);
        let pct = item.percent.min(100);
        let bar_c = bar_color_for(item.status, &p);
        let real = self.service.is_some();
        let rec_id = real
            .then(|| self.records.get(idx).map(|r| r.id.clone()))
            .flatten();
        let url_copy = item.url.clone();
        let status = item.status;
        let (act_label, act_primary, act_icon) = action_meta(item.status, real);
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
                .font_family(MONO_FONT)
                .text_size(px(11.5))
                .child(text)
        });

        let check = Checkbox::new(("chk", idx))
            .checked(checked)
            .on_change(cx.listener(move |s, _, w, cx| {
                if w.modifiers().shift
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
            }));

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
                    .child(Tag::secondary().xsmall().child(file_tag(&item.name)))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_size(px(13.5))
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
                    .text_size(px(11.5))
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
                div().w(px(66.)).child(
                    Progress::new(("row-prog", idx))
                        .small()
                        .value(pct as f32)
                        .color(rgb(bar_c)),
                ),
            )
            .child(
                div()
                    .w(px(34.))
                    .font_family(MONO_FONT)
                    .text_size(px(11.5))
                    .text_color(rgb(p.muted))
                    .child(format!("{pct}%")),
            );

        let badge = div()
            .w(px(54.))
            .flex_shrink_0()
            .flex()
            .justify_center()
            .child(status_tag(item.status));

        let act = div().w(px(90.)).flex_shrink_0().flex().justify_end().child(
            btn_icon(
                SharedString::from(format!("act-{idx}")),
                act_icon,
                act_label,
                act_primary,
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
            )
            .small(),
        );

        let weak = cx.entity().downgrade();
        div()
            .id(("task-row", idx))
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
            .context_menu(move |mut menu, _w, _cx| {
                if let Some(tid) = rec_id.clone() {
                    let wk = weak.clone();
                    menu = menu.item(
                        PopupMenuItem::new("打开所在目录")
                            .icon(LucideIcon::FolderOpen)
                            .on_click(move |_, _, cx| {
                                let _ = wk.update(cx, |s, cx| {
                                    s.ops_open_dir(&tid);
                                    cx.notify();
                                });
                            }),
                    );
                }
                {
                    let wk = weak.clone();
                    let u = url_copy.clone();
                    menu = menu.item(
                        PopupMenuItem::new("复制下载链接")
                            .icon(LucideIcon::Copy)
                            .on_click(move |_, w, cx| {
                                cx.write_to_clipboard(ClipboardItem::new_string(u.clone()));
                                let _ = wk.update(cx, |s, cx| {
                                    s.notice = "已复制下载链接".into();
                                    cx.notify();
                                });
                                toast("已复制下载链接", false, w, cx);
                            }),
                    );
                }
                if real {
                    let wk = weak.clone();
                    menu = menu.item(
                        PopupMenuItem::new("打开独立进度窗")
                            .icon(LucideIcon::ExternalLink)
                            .on_click(move |_, _, cx| {
                                let _ = wk.update(cx, |s, cx| {
                                    s.open_progress_popup_for_idx(idx, cx);
                                    cx.notify();
                                });
                            }),
                    );
                }
                if status == 1 {
                    let wk = weak.clone();
                    menu = menu.item(
                        PopupMenuItem::new("暂停下载")
                            .icon(LucideIcon::Pause)
                            .on_click(move |_, _, cx| {
                                let _ = wk.update(cx, |s, cx| {
                                    s.control(idx, 3);
                                    cx.notify();
                                });
                            }),
                    );
                } else if matches!(status, 2 | 3) {
                    let wk = weak.clone();
                    menu = menu.item(
                        PopupMenuItem::new("恢复下载")
                            .icon(LucideIcon::Play)
                            .on_click(move |_, _, cx| {
                                let _ = wk.update(cx, |s, cx| {
                                    s.control(idx, 1);
                                    cx.notify();
                                });
                            }),
                    );
                } else if matches!(status, 4..=6) {
                    let wk = weak.clone();
                    let lbl = if status == 4 {
                        "重新下载"
                    } else {
                        "重试下载"
                    };
                    menu = menu.item(
                        PopupMenuItem::new(lbl)
                            .icon(LucideIcon::RotateCcw)
                            .on_click(move |_, _, cx| {
                                let _ = wk.update(cx, |s, cx| {
                                    s.control(idx, 1);
                                    cx.notify();
                                });
                            }),
                    );
                }
                {
                    let wk = weak.clone();
                    menu = menu.item(
                        PopupMenuItem::new("查看详情")
                            .icon(LucideIcon::Info)
                            .on_click(move |_, w, cx| {
                                let _ = wk.update(cx, |s, cx| {
                                    s.detail = Some(idx);
                                    if w.viewport_size().width < px(1000.0) {
                                        s.go(2);
                                    }
                                    cx.notify();
                                });
                            }),
                    );
                }
                if matches!(status, 1..=3) {
                    let wk = weak.clone();
                    menu = menu.separator().item(
                        PopupMenuItem::new("取消任务")
                            .icon(LucideIcon::X)
                            .danger()
                            .on_click(move |_, _, cx| {
                                let _ = wk.update(cx, |s, cx| {
                                    s.confirm = Some(idx);
                                    cx.notify();
                                });
                            }),
                    );
                } else if let Some(tid) = rec_id.clone() {
                    let wk = weak.clone();
                    menu = menu.separator().item(
                        PopupMenuItem::new("移除记录")
                            .icon(LucideIcon::Trash)
                            .danger()
                            .on_click(move |_, _, cx| {
                                let _ = wk.update(cx, |s, cx| {
                                    s.detail = None;
                                    s.ops_confirm_remove(&tid);
                                    cx.notify();
                                });
                            }),
                    );
                }
                menu
            })
            .child(check)
            .child(info)
            .child(progress)
            .children(speed_col)
            .child(badge)
            .child(act)
            .into_any_element()
    }
}
