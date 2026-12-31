use super::*;

struct ParsedLinks {
    valid: Vec<(String, String)>,
    dups: Vec<String>,
    invalid: Vec<String>,
}

fn status_label(status: usize) -> &'static str {
    STATUS.get(status).copied().unwrap_or("未知")
}

fn extract_name(rest: &str, host: &str) -> String {
    let path = rest.split(['?', '#']).next().unwrap_or("");
    let seg = path
        .find('/')
        .and_then(|pos| path[pos + 1..].rsplit('/').find(|s| !s.is_empty()));
    match seg {
        Some(name) => name.to_string(),
        None => format!("{host}-download.bin"),
    }
}

fn parse_links(raw: &str, tasks: &[Item]) -> ParsedLinks {
    let mut out = ParsedLinks {
        valid: Vec::new(),
        dups: Vec::new(),
        invalid: Vec::new(),
    };
    let mut seen = std::collections::BTreeSet::new();
    for part in raw.split(|c: char| c.is_whitespace() || matches!(c, '，' | '；')) {
        let token = part.trim_matches(|c| matches!(c, '"' | '\''));
        if token.is_empty() {
            continue;
        }
        let Some(rest) = token
            .strip_prefix("https://")
            .or_else(|| token.strip_prefix("http://"))
        else {
            out.invalid.push(token.to_string());
            continue;
        };
        let host_port = rest.split(['/', '?', '#']).next().unwrap_or("");
        let host = host_port.split(':').next().unwrap_or("");
        let host_ok = !host.is_empty()
            && !host.starts_with('.')
            && !host.ends_with('.')
            && (host.contains('.') || host.eq_ignore_ascii_case("localhost"))
            && host
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-'));
        if !host_ok {
            out.invalid.push(token.to_string());
            continue;
        }
        let url = token.to_string();
        if tasks.iter().any(|t| t.url == url) || !seen.insert(url.clone()) {
            out.dups.push(url);
        } else {
            out.valid.push((extract_name(rest, host), url));
        }
    }
    out
}

fn card(p: &Palette) -> Div {
    div()
        .flex()
        .flex_col()
        .gap(px(10.0))
        .p(px(14.0))
        .rounded(px(10.0))
        .bg(rgb(p.card))
        .border_1()
        .border_color(rgb(p.border))
        .flex_shrink_0()
}

fn status_badge(_p: &Palette, status: usize) -> Tag {
    let label = status_label(status);
    match status {
        1 => Tag::color(ColorName::Blue).small().child(label),
        4 => Tag::color(ColorName::Green).small().child(label),
        5 => Tag::color(ColorName::Red).small().child(label),
        3 => Tag::color(ColorName::Amber).small().child(label),
        _ => Tag::secondary().small().child(label),
    }
}

fn progress_bar(
    id: impl Into<ElementId>,
    p: &Palette,
    percent: u8,
    status: usize,
    height: f32,
) -> Progress {
    let fill = match status {
        1 => p.active_bar,
        4 => p.done_bar,
        5 => 0xef4444,
        _ => p.idle_bar,
    };
    Progress::new(id)
        .value(percent.min(100) as f32)
        .color(rgb(fill))
        .h(px(height))
}

fn kv_row(label: &'static str, value: impl Into<SharedString>, p: &Palette) -> Div {
    div()
        .flex()
        .items_start()
        .gap_2()
        .text_xs()
        .child(
            div()
                .w(px(72.0))
                .flex_shrink_0()
                .text_color(rgb(p.muted))
                .child(label),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .text_color(rgb(p.fg))
                .child(value.into()),
        )
}

pub(super) fn page_frame(
    scroll_id: &'static str,
    title: &'static str,
    subtitle: impl Into<SharedString>,
    actions: Div,
    _notice: &str,
    p: &Palette,
    items: Vec<AnyElement>,
) -> AnyElement {
    let body = div()
        .flex()
        .flex_col()
        .flex_1()
        .min_w_0()
        .min_h_0()
        .p_4()
        .pb_6()
        .gap_3();
    div()
        .flex()
        .flex_col()
        .flex_1()
        .min_w_0()
        .min_h_0()
        .bg(rgb(p.bg))
        .text_color(rgb(p.fg))
        .child(
            div()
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
                        .flex_1()
                        .min_w_0()
                        .gap(px(2.0))
                        .child(
                            div()
                                .text_size(px(18.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(title),
                        )
                        .child(
                            div()
                                .text_size(px(12.0))
                                .text_color(rgb(p.muted))
                                .child(subtitle.into()),
                        ),
                )
                .child(actions),
        )
        .child(body.children(items).overflow_y_scrollbar().id(scroll_id))
        .into_any_element()
}

fn empty_task_card(
    msg: &'static str,
    fallback: Option<usize>,
    p: &Palette,
    dark: bool,
    cx: &mut Context<MainView>,
) -> AnyElement {
    let mut row = div().flex().flex_wrap().items_center().gap_2();
    if let Some(fi) = fallback {
        row = row.child(btn(
            "flow-pick-first",
            "选择首个任务",
            true,
            dark,
            cx,
            move |s, _, _| {
                s.detail = Some(fi);
                s.confirm = None;
            },
        ));
    }
    row = row
        .child(btn(
            "flow-empty-list",
            "返回列表",
            fallback.is_none(),
            dark,
            cx,
            |s, _, _| s.go(0),
        ))
        .child(btn(
            "flow-empty-new",
            "新建下载",
            false,
            dark,
            cx,
            |s, _, _| s.go(1),
        ));
    card(p)
        .child(div().text_sm().text_color(rgb(p.muted)).child(msg))
        .child(row)
        .into_any_element()
}

fn task_actions(
    (prefix, step, with_finish, real): (&'static str, u8, bool, bool),
    idx: usize,
    status: usize,
    confirming: bool,
    p: &Palette,
    dark: bool,
    cx: &mut Context<MainView>,
) -> Div {
    let mut row = div().flex().flex_wrap().items_center().gap_2();
    if real {
        match status {
            1 => {
                row = row.child(btn(
                    format!("{prefix}-pause-{idx}"),
                    "暂停",
                    false,
                    dark,
                    cx,
                    move |s, _, cx| {
                        s.confirm = None;
                        s.control(idx, 3);
                        cx.notify();
                    },
                ));
            }
            2 => {
                row = row
                    .child(btn(
                        format!("{prefix}-start-{idx}"),
                        "开始下载",
                        true,
                        dark,
                        cx,
                        move |s, _, cx| {
                            s.confirm = None;
                            s.control(idx, 1);
                            cx.notify();
                        },
                    ))
                    .child(btn(
                        format!("{prefix}-pause-{idx}"),
                        "暂停",
                        false,
                        dark,
                        cx,
                        move |s, _, cx| {
                            s.confirm = None;
                            s.control(idx, 3);
                            cx.notify();
                        },
                    ));
            }
            3 => {
                row = row.child(btn(
                    format!("{prefix}-resume-{idx}"),
                    "继续下载",
                    true,
                    dark,
                    cx,
                    move |s, _, cx| {
                        s.confirm = None;
                        s.control(idx, 1);
                        cx.notify();
                    },
                ));
            }
            4 => {
                if with_finish {
                    row = row.child(btn(
                        format!("{prefix}-done-{idx}"),
                        "查看完成页",
                        true,
                        dark,
                        cx,
                        |s, _, _| s.go(9),
                    ));
                }
                row = row.child(btn(
                    format!("{prefix}-retry-{idx}"),
                    "重新下载",
                    false,
                    dark,
                    cx,
                    move |s, _, cx| {
                        s.confirm = None;
                        s.control(idx, 1);
                        cx.notify();
                    },
                ));
            }
            5 => {
                row = row.child(btn(
                    format!("{prefix}-retry-{idx}"),
                    "重试下载",
                    true,
                    dark,
                    cx,
                    move |s, _, cx| {
                        s.confirm = None;
                        s.control(idx, 1);
                        cx.notify();
                    },
                ));
            }
            _ => {
                row = row.child(btn(
                    format!("{prefix}-restart-{idx}"),
                    "重新开始",
                    true,
                    dark,
                    cx,
                    move |s, _, cx| {
                        s.confirm = None;
                        s.control(idx, 1);
                        cx.notify();
                    },
                ));
            }
        }
    } else {
        match status {
            1 => {
                row = row.child(btn(
                    format!("{prefix}-step-{idx}"),
                    format!("模拟推进 +{step}%"),
                    true,
                    dark,
                    cx,
                    move |s, _, _| {
                        if let Some(t) = s.tasks.get_mut(idx) {
                            t.percent = t.percent.saturating_add(step).min(100);
                            let done = t.percent >= 100;
                            if done {
                                t.status = 4;
                            }
                            let pct = t.percent;
                            s.confirm = None;
                            s.refresh();
                            if done {
                                s.go(9);
                                s.notice = "任务已模拟推进至完成".into();
                            } else {
                                s.notice = format!("下载进度已推进至 {pct}%");
                            }
                        }
                    },
                ));
                if with_finish {
                    row = row.child(btn(
                        format!("{prefix}-done-{idx}"),
                        "一键完成",
                        false,
                        dark,
                        cx,
                        move |s, _, _| {
                            if let Some(t) = s.tasks.get_mut(idx) {
                                t.percent = 100;
                                t.status = 4;
                                s.confirm = None;
                                s.refresh();
                                s.go(9);
                                s.notice = "任务已模拟完成".into();
                            }
                        },
                    ));
                }
                row = row.child(btn(
                    format!("{prefix}-pause-{idx}"),
                    "暂停",
                    false,
                    dark,
                    cx,
                    move |s, _, _| {
                        if let Some(t) = s.tasks.get_mut(idx) {
                            t.status = 3;
                            s.confirm = None;
                            s.refresh();
                            s.notice = "任务已暂停".into();
                        }
                    },
                ));
            }
            2 => {
                row = row
                    .child(btn(
                        format!("{prefix}-start-{idx}"),
                        "立即开始",
                        true,
                        dark,
                        cx,
                        move |s, _, _| {
                            if let Some(t) = s.tasks.get_mut(idx) {
                                t.status = 1;
                                s.confirm = None;
                                s.refresh();
                                s.notice = "已开始下载".into();
                            }
                        },
                    ))
                    .child(btn(
                        format!("{prefix}-qpause-{idx}"),
                        "暂停",
                        false,
                        dark,
                        cx,
                        move |s, _, _| {
                            if let Some(t) = s.tasks.get_mut(idx) {
                                t.status = 3;
                                s.confirm = None;
                                s.refresh();
                                s.notice = "任务已暂停".into();
                            }
                        },
                    ));
            }
            3 => {
                row = row.child(btn(
                    format!("{prefix}-resume-{idx}"),
                    "恢复下载",
                    true,
                    dark,
                    cx,
                    move |s, _, _| {
                        if let Some(t) = s.tasks.get_mut(idx) {
                            t.status = 1;
                            s.confirm = None;
                            s.refresh();
                            s.notice = "已恢复下载".into();
                        }
                    },
                ));
            }
            4 => {
                row = row
                    .child(btn(
                        format!("{prefix}-tocomp-{idx}"),
                        "查看完成页",
                        true,
                        dark,
                        cx,
                        |s, _, _| s.go(9),
                    ))
                    .child(btn(
                        format!("{prefix}-redl-{idx}"),
                        "重新下载",
                        false,
                        dark,
                        cx,
                        move |s, _, _| {
                            if let Some(t) = s.tasks.get_mut(idx) {
                                t.percent = 0;
                                t.status = 1;
                                s.confirm = None;
                                s.refresh();
                                s.notice = "已重置并重新开始".into();
                            }
                        },
                    ));
            }
            _ => {
                row = row.child(btn(
                    format!("{prefix}-retry-{idx}"),
                    "重试下载",
                    true,
                    dark,
                    cx,
                    move |s, _, _| {
                        if let Some(t) = s.tasks.get_mut(idx) {
                            t.percent = 0;
                            t.status = 1;
                            s.confirm = None;
                            s.refresh();
                            s.notice = "已重新开始下载".into();
                        }
                    },
                ));
            }
        }
    }
    if status != 4 && status != 6 && !confirming {
        row = row.child(btn(
            format!("{prefix}-askc-{idx}"),
            "取消任务",
            false,
            dark,
            cx,
            move |s, _, _| {
                s.confirm = Some(idx);
                s.notice.clear();
            },
        ));
    }
    let mut wrap = div().flex().flex_col().gap_2().child(row);
    if confirming && status != 4 && status != 6 {
        wrap = wrap.child(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap_2()
                .p_2()
                .rounded_md()
                .bg(rgb(p.header))
                .border_1()
                .border_color(rgb(p.border))
                .child(
                    div()
                        .text_xs()
                        .text_color(rgb(p.fg))
                        .child("二次确认：取消后保留记录并标记为已取消，确定继续？"),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(btn(
                            format!("{prefix}-cfok-{idx}"),
                            "确认取消",
                            true,
                            dark,
                            cx,
                            move |s, _, cx| {
                                if s.service.is_some() {
                                    s.confirm = None;
                                    s.control(idx, 6);
                                    cx.notify();
                                } else if let Some(t) = s.tasks.get_mut(idx) {
                                    t.status = 6;
                                    s.confirm = None;
                                    s.refresh();
                                    s.notice = "任务已取消".into();
                                }
                            },
                        ))
                        .child(btn(
                            format!("{prefix}-cfno-{idx}"),
                            "保留任务",
                            false,
                            dark,
                            cx,
                            |s, _, _| {
                                s.confirm = None;
                            },
                        )),
                ),
        );
    }
    wrap
}

impl MainView {
    pub(super) fn create(&self, cx: &mut Context<Self>) -> AnyElement {
        let dark = self.dark;
        let real = self.service.is_some();
        let later_label = if real {
            "保存为暂停（稍后）"
        } else {
            "加入排队"
        };
        let p = Palette::of(dark);
        let raw = self.link.read(cx).value().to_string();
        let parsed = parse_links(&raw, &self.tasks);
        let stat = if raw.trim().is_empty() {
            "支持空格/换行/中文逗号分隔多链接".to_string()
        } else {
            format!(
                "有效 {} · 重复 {} · 无效 {}",
                parsed.valid.len(),
                parsed.dups.len(),
                parsed.invalid.len()
            )
        };
        let mut adv = card(&p).child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap_2()
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .child(div().text_sm().font_medium().child("高级选项"))
                        .child(div().text_xs().text_color(rgb(p.muted)).child(format!(
                            "{} 线程分段 · {}",
                            self.segments,
                            if self.flags[11] {
                                later_label
                            } else {
                                "立即开始"
                            }
                        ))),
                )
                .child(btn(
                    "cr-adv-tgl",
                    if self.flags[10] { "收起" } else { "展开" },
                    false,
                    dark,
                    cx,
                    |s, _, _| {
                        s.flags[10] = !s.flags[10];
                    },
                )),
        );
        if self.flags[10] {
            if !real {
                adv = adv.child(
                    div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .pt_2()
                        .border_t_1()
                        .border_color(rgb(p.border))
                        .child(
                            div()
                                .text_xs()
                                .text_color(rgb(p.muted))
                                .child("分段并发数 (1-32)"),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_2()
                                .child(btn("cr-seg-dec", "-", false, dark, cx, |s, _, _| {
                                    s.segments = s.segments.saturating_sub(1).max(1);
                                }))
                                .child(
                                    div()
                                        .px_2()
                                        .text_xs()
                                        .font_medium()
                                        .child(format!("{} 分段", self.segments)),
                                )
                                .child(btn("cr-seg-inc", "+", false, dark, cx, |s, _, _| {
                                    s.segments = (s.segments + 1).min(32);
                                }))
                                .child(btn("cr-seg-def", "默认8", false, dark, cx, |s, _, _| {
                                    s.segments = 8;
                                })),
                        ),
                );
            }
            let mut mode_row = div()
                .flex()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap_2();
            if real {
                mode_row = mode_row.pt_2().border_t_1().border_color(rgb(p.border));
            }
            adv = adv.child(
                mode_row
                    .child(
                        div()
                            .text_xs()
                            .text_color(rgb(p.muted))
                            .child("添加后启动模式"),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(btn(
                                "cr-mode-now",
                                "立即开始",
                                !self.flags[11],
                                dark,
                                cx,
                                |s, _, _| {
                                    s.flags[11] = false;
                                },
                            ))
                            .child(btn(
                                "cr-mode-que",
                                later_label,
                                self.flags[11],
                                dark,
                                cx,
                                |s, _, _| {
                                    s.flags[11] = true;
                                },
                            )),
                    ),
            );
        }
        let mut link_actions = div().flex().flex_wrap().items_center().gap_2();
        if !real {
            link_actions = link_actions.child(btn("cr-sample", "填入示例链接", false, dark, cx, |s, w, cx| {
                s.link.update(cx, |i, cx| i.set_value("https://cdn.example.com/releases/anything-dl-1.2.0.zip https://cdn.example.com/docs/manual-zh.pdf", w, cx));
                s.notice = "已填入 2 条示例链接（草稿已保留）".into();
            }));
        }
        link_actions = link_actions.child(btn(
            "cr-clear",
            "清空草稿",
            false,
            dark,
            cx,
            |s, w, cx| {
                s.link.update(cx, |i, cx| i.set_value("", w, cx));
                s.notice = "已清空链接草稿".into();
            },
        ));
        let mut dir_card = card(&p)
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(div().text_sm().font_medium().child("保存目录"))
                    .child(div().text_xs().text_color(rgb(p.muted)).child(if real {
                        "本地保存目录"
                    } else {
                        "内存预览路径"
                    })),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .w_full()
                    .min_w_0()
                    .child(div().flex_1().min_w_0().child(field_input(&self.dir, dark)))
                    .children((real && cfg!(target_os = "windows")).then(|| {
                        btn("cr-dir-pick", "浏览...", false, dark, cx, |s, _w, cx| {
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
                        })
                    })),
            );
        if real {
            dir_card = dir_card.child(div().text_xs().text_color(rgb(p.muted)).child(format!(
                "留空默认保存到：{}",
                service::downloads().display()
            )));
        }
        let items = vec![
            card(&p)
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .child(div().text_sm().font_medium().child("下载链接"))
                        .child(div().text_xs().text_color(rgb(p.muted)).child(stat)),
                )
                .child(
                    div()
                        .w_full()
                        .min_w_0()
                        .child(field_input(&self.link, dark)),
                )
                .child(link_actions)
                .into_any_element(),
            dir_card.into_any_element(),
            adv.into_any_element(),
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap_2()
                .flex_shrink_0()
                .child(btn(
                    "cr-next",
                    "校验并进入确认",
                    true,
                    dark,
                    cx,
                    |s, _, cx| {
                        let text = s.link.read(cx).value().to_string();
                        let res = parse_links(&text, &s.tasks);
                        if res.valid.is_empty() {
                            s.notice = if text.trim().is_empty() {
                                "请先输入至少一条 http:// 或 https:// 链接".into()
                            } else if !res.dups.is_empty() && res.invalid.is_empty() {
                                format!(
                                    "检测到 {} 条重复链接，已自动去重，无新增项",
                                    res.dups.len()
                                )
                            } else {
                                format!(
                                    "未找到有效 http(s) 链接（无效 {} 条，重复 {} 条）",
                                    res.invalid.len(),
                                    res.dups.len()
                                )
                            };
                        } else {
                            s.go(7);
                        }
                    },
                ))
                .child(btn(
                    "cr-back",
                    "返回列表",
                    false,
                    dark,
                    cx,
                    |s, _, _| s.go(0),
                ))
                .into_any_element(),
        ];
        page_frame(
            "flow-create-scroll",
            "新建下载",
            "自动校验 http(s) 协议与去重，草稿切换页面不丢失",
            div().flex().gap_2().child(btn(
                "cr-top-back",
                "返回列表",
                false,
                dark,
                cx,
                |s, _, _| s.go(0),
            )),
            &self.notice,
            &p,
            items,
        )
    }

    pub(super) fn details(&self, cx: &mut Context<Self>) -> AnyElement {
        let dark = self.dark;
        let p = Palette::of(dark);
        let fallback = self
            .tasks
            .iter()
            .position(|t| matches!(t.status, 1..=3))
            .or_else(|| (!self.tasks.is_empty()).then_some(0));
        let Some(idx) = self.detail.filter(|&i| i < self.tasks.len()) else {
            return page_frame(
                "flow-details-scroll",
                "任务详情",
                "查看单个下载任务完整信息与控制操作",
                div().flex().gap_2().child(btn(
                    "dt-top-back",
                    "返回列表",
                    false,
                    dark,
                    cx,
                    |s, _, _| s.go(0),
                )),
                &self.notice,
                &p,
                vec![empty_task_card(
                    "未选中有效任务，请从下载列表选择或新建任务。",
                    fallback,
                    &p,
                    dark,
                    cx,
                )],
            );
        };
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
        let top = div()
            .flex()
            .items_center()
            .gap_2()
            .children(real.then(|| {
                btn(
                    "dt-popup-prog",
                    "独立进度窗",
                    false,
                    dark,
                    cx,
                    move |s, _, cx| {
                        s.open_progress_popup_for_idx(idx, cx);
                    },
                )
            }))
            .child(btn(
                "dt-to-prog",
                if item.status == 4 {
                    "查看完成"
                } else {
                    "查看进度"
                },
                false,
                dark,
                cx,
                move |s, _, _| {
                    s.go(if s.tasks.get(idx).is_some_and(|t| t.status == 4) {
                        9
                    } else {
                        8
                    });
                },
            ))
            .child(btn(
                "dt-back",
                "返回列表",
                false,
                dark,
                cx,
                |s, _, _| s.go(0),
            ));
        let items = vec![
            card(&p)
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_base()
                                .font_semibold()
                                .child(item.name.clone()),
                        )
                        .child(status_badge(&p, item.status)),
                )
                .child(kv_row("来源链接", item.url.clone(), &p))
                .child(kv_row("保存目录", save_dir, &p))
                .child(kv_row(
                    "分段配置",
                    format!("{} 分段 · 任务 #{}", self.segments, idx + 1),
                    &p,
                ))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .pt_1()
                        .text_xs()
                        .child(div().text_color(rgb(p.muted)).child("当前进度"))
                        .child(div().font_semibold().child(format!("{}%", item.percent))),
                )
                .child(progress_bar(
                    ("flow-det-prog", idx),
                    &p,
                    item.percent,
                    item.status,
                    8.0,
                ))
                .children(
                    real.then(|| self.stats(idx))
                        .filter(|s| !s.is_empty())
                        .map(|s| kv_row("实时状态", s, &p)),
                )
                .into_any_element(),
            card(&p)
                .child(div().text_sm().font_medium().child("任务操作"))
                .child(task_actions(
                    ("dt", 25, false, real),
                    idx,
                    item.status,
                    self.confirm == Some(idx),
                    &p,
                    dark,
                    cx,
                ))
                .children(real.then(|| self.task_panel(idx, cx)))
                .into_any_element(),
        ];
        page_frame(
            "flow-details-scroll",
            "任务详情",
            if real {
                "展示文件名、来源、保存目录与实时状态控制"
            } else {
                "展示文件名、来源、进度与状态控制（内存预览）"
            },
            top,
            &self.notice,
            &p,
            items,
        )
    }

    pub(super) fn confirmation(&self, cx: &mut Context<Self>) -> AnyElement {
        let dark = self.dark;
        let real = self.service.is_some();
        let later_label = if real {
            "保存为暂停（稍后）"
        } else {
            "加入排队"
        };
        let p = Palette::of(dark);
        let raw = self.link.read(cx).value().to_string();
        let dir = self.dir.read(cx).value().to_string();
        let save_dir = if dir.trim().is_empty() {
            if real {
                service::downloads().display().to_string()
            } else {
                "默认下载目录".to_string()
            }
        } else {
            dir.trim().to_string()
        };
        let parsed = parse_links(&raw, &self.tasks);
        let init_status = if self.flags[11] {
            if real { 3 } else { 2 }
        } else if real {
            2
        } else {
            1
        };
        let mut items = vec![
            card(&p)
                .child(div().text_sm().font_medium().child("确认摘要"))
                .child(kv_row("保存目录", save_dir, &p))
                .child(kv_row(
                    "下载策略",
                    format!(
                        "{} 线程分段 · {}",
                        self.segments,
                        if self.flags[11] {
                            later_label
                        } else {
                            "立即开始"
                        }
                    ),
                    &p,
                ))
                .child(kv_row(
                    "校验统计",
                    format!(
                        "可添加 {} 项 · 重复跳过 {} 项 · 无效忽略 {} 项",
                        parsed.valid.len(),
                        parsed.dups.len(),
                        parsed.invalid.len()
                    ),
                    &p,
                ))
                .into_any_element(),
        ];
        if parsed.valid.is_empty() {
            items.push(
                card(&p)
                    .child(
                        div()
                            .text_sm()
                            .text_color(rgb(p.muted))
                            .child("当前草稿中没有可添加的有效新链接，请返回新建页编辑。"),
                    )
                    .child(
                        div()
                            .flex()
                            .gap_2()
                            .child(btn(
                                "cf-go-new",
                                "返回新建页",
                                true,
                                dark,
                                cx,
                                |s, _, _| s.go(1),
                            ))
                            .child(btn(
                                "cf-go-list",
                                "返回列表",
                                false,
                                dark,
                                cx,
                                |s, _, _| s.go(0),
                            )),
                    )
                    .into_any_element(),
            );
        } else {
            let mut list_card = card(&p).child(
                div()
                    .text_sm()
                    .font_medium()
                    .child(format!("待添加任务（{} 项）", parsed.valid.len())),
            );
            for (i, (name, url)) in parsed.valid.iter().enumerate() {
                list_card = list_card.child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .py_1()
                        .border_t_1()
                        .border_color(rgb(p.border))
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .flex_1()
                                .min_w_0()
                                .child(div().text_xs().font_medium().child(format!(
                                    "{}. {}",
                                    i + 1,
                                    name
                                )))
                                .child(div().text_xs().text_color(rgb(p.muted)).child(url.clone())),
                        )
                        .child(status_badge(&p, init_status)),
                );
            }
            items.push(list_card.into_any_element());
            if !parsed.dups.is_empty() || !parsed.invalid.is_empty() {
                let mut skip = card(&p).child(div().text_sm().font_medium().child("已自动过滤"));
                for u in &parsed.dups {
                    skip = skip.child(
                        div()
                            .text_xs()
                            .text_color(rgb(p.muted))
                            .child(format!("[重复] {u}")),
                    );
                }
                for u in &parsed.invalid {
                    skip = skip.child(
                        div()
                            .text_xs()
                            .text_color(rgb(p.muted))
                            .child(format!("[无效] {u}")),
                    );
                }
                items.push(skip.into_any_element());
            }
            items.push(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_2()
                    .flex_shrink_0()
                    .child(btn(
                        "cf-submit",
                        format!("确认添加 ({} 项)", parsed.valid.len()),
                        true,
                        dark,
                        cx,
                        |s, w, cx| {
                            let text = s.link.read(cx).value().to_string();
                            let res = parse_links(&text, &s.tasks);
                            if res.valid.is_empty() {
                                s.notice = "当前草稿中没有可添加的有效链接".into();
                                return;
                            }
                            if s.service.is_some() {
                                let urls = res.valid.into_iter().map(|(_, u)| u).collect();
                                let raw_dir = s.dir.read(cx).value().to_string();
                                let dir = if raw_dir.trim().is_empty() {
                                    service::downloads().display().to_string()
                                } else {
                                    raw_dir.trim().to_string()
                                };
                                s.submit(Action::Add {
                                    urls,
                                    dir,
                                    paused: s.flags[11],
                                });
                                cx.notify();
                                return;
                            }
                            let first = s.tasks.len();
                            let st = if s.flags[11] { 2 } else { 1 };
                            let n = res.valid.len();
                            for (name, url) in res.valid {
                                s.tasks.push(Item {
                                    name,
                                    url,
                                    percent: 0,
                                    status: st,
                                });
                            }
                            let inv = res.invalid.len();
                            let rem = res.invalid.join("\n");
                            s.detail = Some(first);
                            s.link.update(cx, |i, cx| i.set_value(rem, w, cx));
                            s.refresh();
                            s.go(8);
                            s.notice = if inv == 0 {
                                format!("已确认添加 {n} 个任务并清空链接草稿")
                            } else {
                                format!("已确认添加 {n} 个任务，草稿保留 {inv} 条无效链接")
                            };
                        },
                    ))
                    .child(btn(
                        "cf-edit",
                        "返回修改草稿",
                        false,
                        dark,
                        cx,
                        |s, _, _| s.go(1),
                    ))
                    .child(btn(
                        "cf-drop",
                        "清空草稿",
                        false,
                        dark,
                        cx,
                        |s, w, cx| {
                            s.link.update(cx, |i, cx| i.set_value("", w, cx));
                            s.go(1);
                            s.notice = "已清空链接草稿".into();
                        },
                    ))
                    .into_any_element(),
            );
        }
        page_frame(
            "flow-confirm-scroll",
            "下载确认",
            if real {
                "二次确认待添加链接与保存目录，确认后提交真实下载任务"
            } else {
                "二次确认待添加链接与参数，确认后写入内存任务列表"
            },
            div().flex().gap_2().child(btn(
                "cf-top-edit",
                "返回草稿",
                false,
                dark,
                cx,
                |s, _, _| s.go(1),
            )),
            &self.notice,
            &p,
            items,
        )
    }

    pub(super) fn progress(&self, cx: &mut Context<Self>) -> AnyElement {
        let real = self.service.is_some();
        let dark = self.dark;
        let p = Palette::of(dark);
        let fallback = self
            .tasks
            .iter()
            .position(|t| matches!(t.status, 1..=3))
            .or_else(|| (!self.tasks.is_empty()).then_some(0));
        let Some(idx) = self.detail.filter(|&i| i < self.tasks.len()) else {
            return page_frame(
                "flow-progress-scroll",
                "下载进度",
                if real {
                    "查看实时下载进度并管理暂停、恢复、重试与取消"
                } else {
                    "模拟推进当前任务进度并管理暂停、恢复、重试与取消"
                },
                div().flex().gap_2().child(btn(
                    "pg-top-back",
                    "返回列表",
                    false,
                    dark,
                    cx,
                    |s, _, _| s.go(0),
                )),
                &self.notice,
                &p,
                vec![empty_task_card(
                    "当前未选中任务，请先选择任务或新建下载。",
                    fallback,
                    &p,
                    dark,
                    cx,
                )],
            );
        };
        let item = &self.tasks[idx];
        let top = div()
            .flex()
            .items_center()
            .gap_2()
            .child(btn(
                "pg-to-dt",
                "任务详情",
                false,
                dark,
                cx,
                |s, _, _| s.go(2),
            ))
            .child(btn(
                "pg-back",
                "返回列表",
                false,
                dark,
                cx,
                |s, _, _| s.go(0),
            ));
        let items = vec![
            card(&p)
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_base()
                                .font_semibold()
                                .child(item.name.clone()),
                        )
                        .child(status_badge(&p, item.status)),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(rgb(p.muted))
                        .child(item.url.clone()),
                )
                .child(
                    div()
                        .flex()
                        .items_end()
                        .justify_between()
                        .pt_1()
                        .child(
                            div()
                                .text_2xl()
                                .font_bold()
                                .child(format!("{}%", item.percent)),
                        )
                        .child(div().text_xs().text_color(rgb(p.muted)).child(if real {
                            let spd = self.speed(idx);
                            if spd.is_empty() {
                                status_label(item.status).to_string()
                            } else {
                                format!("{} · {}", status_label(item.status), spd)
                            }
                        } else {
                            format!("{} · {} 线程分段", status_label(item.status), self.segments)
                        })),
                )
                .child(progress_bar(
                    ("flow-run-prog", idx),
                    &p,
                    item.percent,
                    item.status,
                    12.0,
                ))
                .child(div().text_xs().text_color(rgb(p.muted)).child(if real {
                    self.stats(idx)
                } else {
                    "预览说明：点击下方按钮模拟分步推进至完成，不发起真实网络请求。".to_string()
                }))
                .children(
                    real.then(|| self.records.get(idx))
                        .flatten()
                        .filter(|r| !r.dir.trim().is_empty())
                        .map(|r| kv_row("保存目录", r.dir.clone(), &p)),
                )
                .into_any_element(),
            card(&p)
                .child(div().text_sm().font_medium().child("进度控制"))
                .child(task_actions(
                    ("pg", 20, true, real),
                    idx,
                    item.status,
                    self.confirm == Some(idx),
                    &p,
                    dark,
                    cx,
                ))
                .into_any_element(),
        ];
        page_frame(
            "flow-progress-scroll",
            "下载进度",
            if real {
                "实时下载进度与任务状态控制"
            } else {
                "实时模拟进度推进与任务状态流转"
            },
            top,
            &self.notice,
            &p,
            items,
        )
    }

    pub(super) fn completed(&self, cx: &mut Context<Self>) -> AnyElement {
        let real = self.service.is_some();
        let dark = self.dark;
        let p = Palette::of(dark);
        let done: Vec<usize> = self
            .tasks
            .iter()
            .enumerate()
            .filter_map(|(i, t)| (t.status == 4).then_some(i))
            .collect();
        let dir = self.dir.read(cx).value().to_string();
        let save_dir = if dir.trim().is_empty() {
            "默认下载目录".to_string()
        } else {
            dir
        };
        let mut items = Vec::new();
        if let Some(i) = self
            .detail
            .filter(|&i| i < self.tasks.len() && self.tasks[i].status == 4)
        {
            let item = &self.tasks[i];
            items.push(
                card(&p)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .text_base()
                                    .font_semibold()
                                    .child(item.name.clone()),
                            )
                            .child(status_badge(&p, 4)),
                    )
                    .child(kv_row("来源链接", item.url.clone(), &p))
                    .child(kv_row(
                        "记录目录",
                        if real {
                            self.records
                                .get(i)
                                .filter(|r| !r.dir.trim().is_empty())
                                .map(|r| r.dir.clone())
                                .unwrap_or(save_dir)
                        } else {
                            save_dir
                        },
                        &p,
                    ))
                    .children(
                        real.then(|| self.stats(i))
                            .filter(|s| !s.is_empty())
                            .map(|s| kv_row("完成信息", s, &p)),
                    )
                    .child(progress_bar(("flow-done-prog", i), &p, 100, 4, 8.0))
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .gap_2()
                            .pt_1()
                            .child(btn(
                                "cp-cur-list",
                                "返回列表",
                                true,
                                dark,
                                cx,
                                |s, _, _| s.go(0),
                            ))
                            .child(btn(
                                "cp-cur-dt",
                                "查看详情",
                                false,
                                dark,
                                cx,
                                |s, _, _| s.go(2),
                            ))
                            .child(btn(
                                "cp-cur-re",
                                "重新下载",
                                false,
                                dark,
                                cx,
                                move |s, _, cx| {
                                    if s.service.is_some() {
                                        s.detail = Some(i);
                                        s.go(8);
                                        s.control(i, 1);
                                        cx.notify();
                                    } else if let Some(t) = s.tasks.get_mut(i) {
                                        t.percent = 0;
                                        t.status = 1;
                                        s.detail = Some(i);
                                        s.refresh();
                                        s.go(8);
                                        s.notice = "已重新开始下载".into();
                                    }
                                },
                            )),
                    )
                    .into_any_element(),
            );
        }
        if done.is_empty() {
            items.push(
                card(&p)
                    .child(div().text_sm().text_color(rgb(p.muted)).child(if real {
                        "暂无已完成任务，新建下载后将在此显示完成记录。"
                    } else {
                        "暂无已完成任务，可在进度页模拟推进任务至完成。"
                    }))
                    .child(
                        div()
                            .flex()
                            .gap_2()
                            .child(btn(
                                "cp-emp-list",
                                "返回列表",
                                true,
                                dark,
                                cx,
                                |s, _, _| s.go(0),
                            ))
                            .child(btn(
                                "cp-emp-new",
                                "新建下载",
                                false,
                                dark,
                                cx,
                                |s, _, _| s.go(1),
                            )),
                    )
                    .into_any_element(),
            );
        } else {
            let mut list = card(&p).child(
                div()
                    .text_sm()
                    .font_medium()
                    .child(format!("已完成记录（{} 项）", done.len())),
            );
            for i in done {
                let t = &self.tasks[i];
                list = list.child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .py_1()
                        .border_t_1()
                        .border_color(rgb(p.border))
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .flex_1()
                                .min_w_0()
                                .child(div().text_xs().font_medium().child(t.name.clone()))
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(rgb(p.muted))
                                        .child(t.url.clone()),
                                )
                                .children(
                                    real.then(|| {
                                        let stats = self.stats(i);
                                        let dir =
                                            self.records.get(i).map(|r| r.dir.trim()).unwrap_or("");
                                        let sub = match (dir.is_empty(), stats.is_empty()) {
                                            (false, false) => format!("{dir} · {stats}"),
                                            (false, true) => dir.to_string(),
                                            (true, false) => stats,
                                            (true, true) => String::new(),
                                        };
                                        (!sub.is_empty()).then(|| {
                                            div().text_xs().text_color(rgb(p.muted)).child(sub)
                                        })
                                    })
                                    .flatten(),
                                ),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_shrink_0()
                                .items_center()
                                .gap_1()
                                .child(btn(
                                    format!("cp-dt-{i}"),
                                    "详情",
                                    false,
                                    dark,
                                    cx,
                                    move |s, _, _| {
                                        s.detail = Some(i);
                                        s.go(2);
                                    },
                                ))
                                .child(btn(
                                    format!("cp-re-{i}"),
                                    "重下",
                                    false,
                                    dark,
                                    cx,
                                    move |s, _, cx| {
                                        if s.service.is_some() {
                                            s.detail = Some(i);
                                            s.go(8);
                                            s.control(i, 1);
                                            cx.notify();
                                        } else if let Some(item) = s.tasks.get_mut(i) {
                                            item.percent = 0;
                                            item.status = 1;
                                            s.detail = Some(i);
                                            s.refresh();
                                            s.go(8);
                                            s.notice = "已重新开始下载".into();
                                        }
                                    },
                                )),
                        ),
                );
            }
            items.push(list.into_any_element());
        }
        let top = div()
            .flex()
            .gap_2()
            .child(btn(
                "cp-top-new",
                "新建下载",
                false,
                dark,
                cx,
                |s, _, _| s.go(1),
            ))
            .child(btn(
                "cp-top-list",
                "返回列表",
                true,
                dark,
                cx,
                |s, _, _| s.go(0),
            ));
        page_frame(
            "flow-completed-scroll",
            "下载完成",
            "展示已完成下载记录，可查看详情、重新下载或返回列表",
            top,
            &self.notice,
            &p,
            items,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::{Item, parse_links};

    #[test]
    fn parse_links_valid() {
        let raw =
            "https://example.com/a,b;c.zip，http://localhost:8080/x?k=1,2;3；https://example.org";
        let res = parse_links(raw, &[]);
        assert_eq!(
            res.valid,
            [
                (
                    "a,b;c.zip".to_string(),
                    "https://example.com/a,b;c.zip".to_string(),
                ),
                (
                    "x".to_string(),
                    "http://localhost:8080/x?k=1,2;3".to_string(),
                ),
                (
                    "example.org-download.bin".to_string(),
                    "https://example.org".to_string(),
                ),
            ]
        );
        assert!(res.dups.is_empty());
        assert!(res.invalid.is_empty());
    }

    #[test]
    fn parse_links_duplicates() {
        let tasks = [Item {
            name: "old.bin".to_string(),
            url: "https://example.com/old.bin".to_string(),
            percent: 0,
            status: 1,
        }];
        let raw =
            "https://example.com/old.bin\nhttps://example.com/new.bin https://example.com/new.bin";
        let res = parse_links(raw, &tasks);
        assert_eq!(
            res.valid,
            [(
                "new.bin".to_string(),
                "https://example.com/new.bin".to_string(),
            )]
        );
        assert_eq!(
            res.dups,
            ["https://example.com/old.bin", "https://example.com/new.bin"]
        );
        assert!(res.invalid.is_empty());
    }

    #[test]
    fn parse_links_invalid_scheme() {
        let raw =
            "ftp://example.com/a.zip file:///tmp/b.bin javascript:alert(1) example.com/no-scheme";
        let res = parse_links(raw, &[]);
        assert!(res.valid.is_empty());
        assert!(res.dups.is_empty());
        assert_eq!(
            res.invalid,
            [
                "ftp://example.com/a.zip",
                "file:///tmp/b.bin",
                "javascript:alert(1)",
                "example.com/no-scheme",
            ]
        );
    }
}
