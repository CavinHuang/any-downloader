use super::*;

fn card(p: &Palette) -> Div {
    div()
        .flex()
        .flex_col()
        .gap_2()
        .p_3()
        .rounded_md()
        .bg(rgb(p.card))
        .border_1()
        .border_color(rgb(p.border))
        .flex_shrink_0()
}

fn badge(text: impl Into<SharedString>, colors: (u32, u32)) -> Div {
    div()
        .px_2()
        .py_1()
        .rounded_sm()
        .bg(rgb(colors.0))
        .text_color(rgb(colors.1))
        .text_xs()
        .font_weight(FontWeight::MEDIUM)
        .child(text.into())
}

fn card_head(title: &'static str, desc: &'static str, p: &Palette) -> Div {
    div()
        .flex()
        .flex_col()
        .gap_1()
        .child(
            div()
                .text_sm()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(rgb(p.fg))
                .child(title),
        )
        .child(div().text_xs().text_color(rgb(p.muted)).child(desc))
}

fn kv_row(label: &'static str, value: String, p: &Palette) -> Div {
    div()
        .flex()
        .flex_row()
        .flex_wrap()
        .items_center()
        .justify_between()
        .gap_2()
        .py_1()
        .border_t_1()
        .border_color(rgb(p.border))
        .child(div().text_xs().text_color(rgb(p.muted)).child(label))
        .child(
            div()
                .text_xs()
                .font_weight(FontWeight::MEDIUM)
                .text_color(rgb(p.fg))
                .child(value),
        )
}

fn flag_row(
    (id, title, desc): (&'static str, &'static str, &'static str),
    idx: usize,
    on: bool,
    dark: bool,
    p: &Palette,
    cx: &mut Context<MainView>,
) -> Div {
    div()
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .gap_3()
        .py_1()
        .border_t_1()
        .border_color(rgb(p.border))
        .child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .child(div().text_sm().text_color(rgb(p.fg)).child(title))
                .child(div().text_xs().text_color(rgb(p.muted)).child(desc)),
        )
        .child(btn(
            id,
            if on { "已开启" } else { "已关闭" },
            on,
            dark,
            cx,
            move |s, _, _| {
                s.flags[idx] = !s.flags[idx];
                let st = if s.flags[idx] {
                    "已开启"
                } else {
                    "已关闭"
                };
                s.notice = format!("「{title}」{st}（内存预览即时生效）");
            },
        ))
}

fn notice_bar(
    id: &'static str,
    text: &str,
    dark: bool,
    p: &Palette,
    cx: &mut Context<MainView>,
) -> Div {
    div()
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .gap_2()
        .px_3()
        .py_2()
        .rounded_md()
        .bg(rgb(p.active_badge.0))
        .border_1()
        .border_color(rgb(p.border))
        .flex_shrink_0()
        .child(
            div()
                .flex_1()
                .min_w_0()
                .text_xs()
                .text_color(rgb(p.active_badge.1))
                .child(text.to_string()),
        )
        .child(btn(id, "关闭", false, dark, cx, |s, _, _| {
            s.notice.clear()
        }))
}

fn step_row(
    (prefix, title, desc): (&'static str, &'static str, &'static str),
    (val, min, max): (usize, usize, usize),
    presets: &'static [usize],
    (is_limit, dark): (bool, bool),
    p: &Palette,
    cx: &mut Context<MainView>,
) -> Div {
    let mut ctrls = div()
        .flex()
        .flex_row()
        .flex_wrap()
        .items_center()
        .gap_2()
        .child(btn(
            format!("{prefix}-dec"),
            "-",
            false,
            dark,
            cx,
            move |s, _, _| {
                let next = if is_limit {
                    s.limit.saturating_sub(1).max(min)
                } else {
                    s.segments.saturating_sub(1).max(min)
                };
                if is_limit {
                    s.limit = next;
                } else {
                    s.segments = next;
                }
                s.notice = format!("{title}已调整为 {next}（内存预览）");
            },
        ))
        .child(
            div()
                .px_3()
                .py_1()
                .rounded_sm()
                .bg(rgb(p.header))
                .border_1()
                .border_color(rgb(p.border))
                .text_sm()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(rgb(p.fg))
                .child(val.to_string()),
        )
        .child(btn(
            format!("{prefix}-inc"),
            "+",
            false,
            dark,
            cx,
            move |s, _, _| {
                let next = if is_limit {
                    (s.limit + 1).min(max)
                } else {
                    (s.segments + 1).min(max)
                };
                if is_limit {
                    s.limit = next;
                } else {
                    s.segments = next;
                }
                s.notice = format!("{title}已调整为 {next}（内存预览）");
            },
        ));
    for &pv in presets {
        ctrls = ctrls.child(btn(
            format!("{prefix}-p-{pv}"),
            format!("{pv}"),
            val == pv,
            dark,
            cx,
            move |s, _, _| {
                if is_limit {
                    s.limit = pv;
                } else {
                    s.segments = pv;
                }
                s.notice = format!("{title}已设为 {pv}（内存预览）");
            },
        ));
    }
    div()
        .flex()
        .flex_row()
        .flex_wrap()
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
                .min_w_0()
                .child(div().text_sm().text_color(rgb(p.fg)).child(title))
                .child(div().text_xs().text_color(rgb(p.muted)).child(desc)),
        )
        .child(ctrls)
}

impl MainView {
    pub(super) fn settings(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = Palette::of(self.dark);
        let tab = if self.tab < 5 { self.tab } else { 0 };
        let cur_dir = self.dir.read(cx).value().to_string();
        let cur_proxy = self.proxy.read(cx).value().to_string();
        let tabs = ["常规", "站点代理", "媒体", "高级", "关于"];

        let mut tab_bar = div().flex().flex_row().flex_wrap().gap_2();
        for (i, label) in tabs.into_iter().enumerate() {
            tab_bar = tab_bar.child(btn(
                format!("set-tab-{i}"),
                label,
                tab == i,
                self.dark,
                cx,
                move |s, _, _| {
                    s.tab = i;
                    s.notice.clear();
                },
            ));
        }

        let header = div()
            .flex()
            .flex_col()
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
                    .flex_row()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap_2()
                            .child(
                                div()
                                    .text_lg()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(rgb(p.fg))
                                    .child("设置"),
                            )
                            .child(badge(
                                if self.service.is_some() {
                                    "真实下载 · 代理/限速仅预览"
                                } else {
                                    "内存预览 · 即时生效"
                                },
                                p.active_badge,
                            )),
                    )
                    .child(btn(
                        "set-go-ext",
                        "浏览器扩展",
                        false,
                        self.dark,
                        cx,
                        |s, _, _| s.go(6),
                    )),
            )
            .child(tab_bar);

        let mut body = div()
            .id("settings-scroll")
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .gap_3()
            .p_3();
        if !self.notice.is_empty() {
            body = body.child(notice_bar(
                "set-notice-close",
                &self.notice,
                self.dark,
                &p,
                cx,
            ));
        }

        match tab {
            1 => {
                let proxy_disp = if cur_proxy.trim().is_empty() {
                    "直连（未配置代理）".to_string()
                } else {
                    cur_proxy
                };
                body = body
                    .child(
                        card(&p)
                            .child(card_head(
                                "代理服务器",
                                "仅在内存预览中记录代理地址，不发起真实网络请求",
                                &p,
                            ))
                            .child(kv_row("当前生效", proxy_disp, &p))
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .flex_wrap()
                                    .items_center()
                                    .gap_2()
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .child(field_input(&self.proxy, self.dark)),
                                    )
                                    .child(btn(
                                        "set-proxy-apply",
                                        "应用",
                                        true,
                                        self.dark,
                                        cx,
                                        |s, _, cx| {
                                            let v = s.proxy.read(cx).value().to_string();
                                            s.notice = if v.trim().is_empty() {
                                                "已切换为直连模式（内存预览）".into()
                                            } else {
                                                format!("代理已更新为 {}（内存预览）", v.trim())
                                            };
                                        },
                                    ))
                                    .child(btn(
                                        "set-proxy-sample",
                                        "示例",
                                        false,
                                        self.dark,
                                        cx,
                                        |s, window, cx| {
                                            s.proxy.update(cx, |i, cx| {
                                                i.set_value("http://127.0.0.1:7890", window, cx)
                                            });
                                            s.notice =
                                                "已填入示例代理 http://127.0.0.1:7890（内存预览）"
                                                    .into();
                                        },
                                    ))
                                    .child(btn(
                                        "set-proxy-clear",
                                        "清空",
                                        false,
                                        self.dark,
                                        cx,
                                        |s, window, cx| {
                                            s.proxy.update(cx, |i, cx| i.set_value("", window, cx));
                                            s.notice = "已清空代理配置（内存预览）".into();
                                        },
                                    )),
                            ),
                    )
                    .child(
                        card(&p)
                            .child(card_head(
                                "站点与重试策略",
                                "控制系统代理跟随与异常恢复行为",
                                &p,
                            ))
                            .child(flag_row(
                                (
                                    "set-f3",
                                    "跟随系统代理",
                                    "仅记录预览偏好，不读取或修改系统设置",
                                ),
                                3,
                                self.flags[3],
                                self.dark,
                                &p,
                                cx,
                            ))
                            .child(flag_row(
                                (
                                    "set-f5",
                                    "失败自动重试",
                                    "任务中断时自动重新排队（预览状态）",
                                ),
                                5,
                                self.flags[5],
                                self.dark,
                                &p,
                                cx,
                            ))
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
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
                                            .child(format!("网络诊断已演示 {} 轮", self.probe)),
                                    )
                                    .child(btn(
                                        "set-go-diag",
                                        "打开网络诊断",
                                        false,
                                        self.dark,
                                        cx,
                                        |s, _, _| s.go(4),
                                    )),
                            ),
                    );
            }
            2 => {
                body = body.child(
                    card(&p)
                        .child(card_head(
                            "媒体探测与资源嗅探",
                            "管理音视频流解析及浏览器接管联动（内存预览）",
                            &p,
                        ))
                        .child(flag_row(
                            ("set-f4", "媒体探测", "识别 HLS/DASH 清晰度与分片元数据"),
                            4,
                            self.flags[4],
                            self.dark,
                            &p,
                            cx,
                        ))
                        .child(flag_row(
                            (
                                "set-f9",
                                "启用资源嗅探",
                                "允许嗅探页提取页面音视频与附件资源",
                            ),
                            9,
                            self.flags[9],
                            self.dark,
                            &p,
                            cx,
                        ))
                        .child(flag_row(
                            (
                                "set-f8",
                                "浏览器扩展接管",
                                "允许扩展将网页下载直接转交客户端",
                            ),
                            8,
                            self.flags[8],
                            self.dark,
                            &p,
                            cx,
                        ))
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .flex_wrap()
                                .gap_2()
                                .pt_2()
                                .border_t_1()
                                .border_color(rgb(p.border))
                                .child(btn(
                                    "set-go-sniff",
                                    "打开资源嗅探",
                                    true,
                                    self.dark,
                                    cx,
                                    |s, _, _| s.go(3),
                                ))
                                .child(btn(
                                    "set-go-ext-2",
                                    "配置浏览器扩展",
                                    false,
                                    self.dark,
                                    cx,
                                    |s, _, _| s.go(6),
                                )),
                        ),
                );
            }
            3 => {
                body = body
                    .child(
                        card(&p)
                            .child(card_head(
                                "系统与高级行为",
                                "所有系统级选项仅用于桌面预览，不写入系统配置",
                                &p,
                            ))
                            .child(flag_row(
                                (
                                    "set-f6",
                                    "开机自启动",
                                    "仅内存状态预览，不修改 Windows 启动项",
                                ),
                                6,
                                self.flags[6],
                                self.dark,
                                &p,
                                cx,
                            ))
                            .child(flag_row(
                                (
                                    "set-f7",
                                    "自动检查更新",
                                    "仅记录更新偏好，不执行真实联网请求",
                                ),
                                7,
                                self.flags[7],
                                self.dark,
                                &p,
                                cx,
                            ))
                            .child(flag_row(
                                (
                                    "set-f10",
                                    "新建默认展开高级区",
                                    "打开新建下载页时自动展开分段与代理选项",
                                ),
                                10,
                                self.flags[10],
                                self.dark,
                                &p,
                                cx,
                            )),
                    )
                    .child(
                        card(&p)
                            .child(card_head(
                                "会话配置管理",
                                "当前变更仅保存在内存会话，退出后不会持久化",
                                &p,
                            ))
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .flex_wrap()
                                    .gap_2()
                                    .child(btn(
                                        "set-sync-list",
                                        "刷新任务索引",
                                        false,
                                        self.dark,
                                        cx,
                                        |s, _, _| {
                                            s.refresh();
                                            s.notice =
                                                "已按当前视图配置刷新任务索引（内存预览）".into();
                                        },
                                    ))
                                    .child(btn(
                                        "set-reset-all",
                                        "恢复默认配置",
                                        false,
                                        self.dark,
                                        cx,
                                        |s, window, cx| {
                                            s.limit = 3;
                                            s.segments = 8;
                                            s.compact = false;
                                            s.flags = [
                                                true, true, true, false, true, true, false, true,
                                                true, true, false, false, false, false, false,
                                                false,
                                            ];
                                            let def = if s.service.is_some() {
                                                crate::service::downloads().display().to_string()
                                            } else {
                                                "C:\\Downloads\\Anything".to_string()
                                            };
                                            s.dir.update(cx, |i, cx| i.set_value(def, window, cx));
                                            s.proxy.update(cx, |i, cx| i.set_value("", window, cx));
                                            s.set_dark(false, window, cx);
                                            s.notice = if s.service.is_some() {
                                                "已恢复默认配置（目录用于真实下载；代理与限速仅预览）"
                                            } else {
                                                "已恢复全部默认预览配置（内存即时生效）"
                                            }
                                            .into();
                                        },
                                    )),
                            ),
                    );
            }
            4 => {
                let on_cnt = self.flags.iter().filter(|&&v| v).count();
                body = body
                    .child(
                        card(&p)
                            .child(card_head("Anything Downloader 桌面预览版", "基于 GPUI Kit 1.2.0 与 Rust 2024 构建的中文下载工作台", &p))
                            .child(kv_row("版本号", format!("{} · GPUI 预览", env!("CARGO_PKG_VERSION")), &p))
                            .child(kv_row(
                                "运行模式",
                                if self.service.is_some() {
                                    "真实下载模式（HTTP/HTTPS 磁盘持久化；代理与限速仅预览）"
                                } else {
                                    "纯内存交互预览（不联网、不执行系统操作）"
                                }
                                .into(),
                                &p,
                            ))
                            .child(kv_row("当前会话", format!("任务 {} 条 · 开关 {} 项 · 并发 {} · 分段 {}", self.tasks.len(), on_cnt, self.limit, self.segments), &p))
                            .child(kv_row("主题与密度", format!("{} · {}", if self.dark { "深色主题" } else { "浅色主题" }, if self.compact { "紧凑密度" } else { "标准密度" }), &p)),
                    )
                    .child(
                        card(&p)
                            .child(card_head("更新说明", "桌面预览版主要变更", &p))
                            .child(div().text_xs().text_color(rgb(p.fg)).child("• 统一深海军蓝侧栏与扁平内容区，支持深浅主题与紧凑密度即时切换。"))
                            .child(div().text_xs().text_color(rgb(p.fg)).child("• 完善设置五分栏，支持并发上限、分段数、目录、代理与开关实时生效。"))
                            .child(div().text_xs().text_color(rgb(p.fg)).child("• 新增浏览器扩展接管说明、Windows 本地 HTTP 桥校验与安装指引。"))
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .flex_wrap()
                                    .gap_2()
                                    .pt_2()
                                    .child(btn("set-check-upd", "检查更新（模拟）", true, self.dark, cx, |s, _, _| {
                                        s.notice = if s.service.is_some() {
                                            format!("当前为 {} · GPUI 预览（未接入自动更新，未发起更新检查）", env!("CARGO_PKG_VERSION"))
                                        } else {
                                            format!("当前为 {} · GPUI 预览（离线模拟，未发起真实网络请求，未执行更新）", env!("CARGO_PKG_VERSION"))
                                        };
                                    }))
                                    .child(btn("set-about-ext", "浏览器扩展指南", false, self.dark, cx, |s, _, _| s.go(6))),
                            ),
                    );
            }
            _ => {
                let dir_disp = if cur_dir.trim().is_empty() {
                    "未设置（将使用默认目录）".to_string()
                } else {
                    cur_dir
                };
                body = body
                    .child(
                        card(&p)
                            .child(card_head(
                                "下载目录与传输参数",
                                if self.service.is_some() {
                                    "下载目录用于真实下载任务；并发上限与分段数当前仅预览"
                                } else {
                                    "仅在内存预览中生效，不会创建或修改磁盘目录"
                                },
                                &p,
                            ))
                            .child(kv_row("当前目录", dir_disp, &p))
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .flex_wrap()
                                    .items_center()
                                    .gap_2()
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .child(field_input(&self.dir, self.dark)),
                                    )
                                    .child(btn(
                                        "set-dir-apply",
                                        "应用",
                                        true,
                                        self.dark,
                                        cx,
                                        |s, window, cx| {
                                            let v = s.dir.read(cx).value().to_string();
                                            if v.trim().is_empty() {
                                                let def = if s.service.is_some() {
                                                    crate::service::downloads()
                                                        .display()
                                                        .to_string()
                                                } else {
                                                    "C:\\Downloads\\Anything".to_string()
                                                };
                                                s.dir.update(cx, |i, cx| {
                                                    i.set_value(def, window, cx)
                                                });
                                                s.notice = if s.service.is_some() {
                                                    "目录为空，已回填默认下载目录"
                                                } else {
                                                    "目录为空，已回填默认路径（内存预览）"
                                                }
                                                .into();
                                            } else {
                                                s.notice = if s.service.is_some() {
                                                    format!("下载目录已设为 {}", v.trim())
                                                } else {
                                                    format!(
                                                        "下载目录已设为 {}（内存预览）",
                                                        v.trim()
                                                    )
                                                };
                                            }
                                        },
                                    ))
                                    .child(btn(
                                        "set-dir-def",
                                        "默认",
                                        false,
                                        self.dark,
                                        cx,
                                        |s, window, cx| {
                                            let def = if s.service.is_some() {
                                                crate::service::downloads().display().to_string()
                                            } else {
                                                "C:\\Downloads\\Anything".to_string()
                                            };
                                            s.dir.update(cx, |i, cx| i.set_value(def, window, cx));
                                            s.notice = if s.service.is_some() {
                                                "已恢复默认下载目录"
                                            } else {
                                                "已恢复默认下载目录（内存预览）"
                                            }
                                            .into();
                                        },
                                    ))
                                    .child(btn(
                                        "set-dir-clear",
                                        "清空",
                                        false,
                                        self.dark,
                                        cx,
                                        |s, window, cx| {
                                            s.dir.update(cx, |i, cx| i.set_value("", window, cx));
                                            s.notice = if s.service.is_some() {
                                                "已清空目录输入框（新建任务将使用默认下载目录）"
                                            } else {
                                                "已清空目录输入框（内存预览）"
                                            }
                                            .into();
                                        },
                                    )),
                            )
                            .child(step_row(
                                ("set-lim", "并发上限", "同时下载任务数 (1-16)"),
                                (self.limit, 1, 16),
                                &[3, 5, 8],
                                (true, self.dark),
                                &p,
                                cx,
                            ))
                            .child(step_row(
                                ("set-seg", "分段数", "单任务连接分段 (1-32)"),
                                (self.segments, 1, 32),
                                &[4, 8, 16],
                                (false, self.dark),
                                &p,
                                cx,
                            )),
                    )
                    .child(
                        card(&p)
                            .child(card_head(
                                "界面外观与列表密度",
                                "切换主题与任务行高，即时刷新工作台",
                                &p,
                            ))
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .flex_wrap()
                                    .items_center()
                                    .justify_between()
                                    .gap_2()
                                    .py_1()
                                    .border_t_1()
                                    .border_color(rgb(p.border))
                                    .child(div().text_sm().text_color(rgb(p.fg)).child("颜色主题"))
                                    .child(
                                        div()
                                            .flex()
                                            .flex_row()
                                            .gap_2()
                                            .child(btn(
                                                "set-th-light",
                                                "浅色主题",
                                                !self.dark,
                                                self.dark,
                                                cx,
                                                |s, window, cx| {
                                                    s.set_dark(false, window, cx);
                                                    s.notice =
                                                        "已切换为浅色主题（内存预览）".into();
                                                },
                                            ))
                                            .child(btn(
                                                "set-th-dark",
                                                "深色主题",
                                                self.dark,
                                                self.dark,
                                                cx,
                                                |s, window, cx| {
                                                    s.set_dark(true, window, cx);
                                                    s.notice =
                                                        "已切换为深色主题（内存预览）".into();
                                                },
                                            )),
                                    ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .flex_wrap()
                                    .items_center()
                                    .justify_between()
                                    .gap_2()
                                    .py_1()
                                    .border_t_1()
                                    .border_color(rgb(p.border))
                                    .child(div().text_sm().text_color(rgb(p.fg)).child("列表密度"))
                                    .child(
                                        div()
                                            .flex()
                                            .flex_row()
                                            .gap_2()
                                            .child(btn(
                                                "set-dn-std",
                                                "标准密度",
                                                !self.compact,
                                                self.dark,
                                                cx,
                                                |s, _, _| {
                                                    s.compact = false;
                                                    s.notice =
                                                        "列表密度已切换为标准（内存预览）".into();
                                                },
                                            ))
                                            .child(btn(
                                                "set-dn-cmp",
                                                "紧凑密度",
                                                self.compact,
                                                self.dark,
                                                cx,
                                                |s, _, _| {
                                                    s.compact = true;
                                                    s.notice =
                                                        "列表密度已切换为紧凑（内存预览）".into();
                                                },
                                            )),
                                    ),
                            ),
                    )
                    .child(
                        card(&p)
                            .child(card_head("常规行为开关", "内存即时生效，仅作交互预览", &p))
                            .child(flag_row(
                                ("set-f0", "剪贴板监听", "识别复制的下载链接并提示新建"),
                                0,
                                self.flags[0],
                                self.dark,
                                &p,
                                cx,
                            ))
                            .child(flag_row(
                                ("set-f1", "完成通知", "任务完成时显示工作台提示"),
                                1,
                                self.flags[1],
                                self.dark,
                                &p,
                                cx,
                            ))
                            .child(flag_row(
                                ("set-f2", "自动分类", "按文档、媒体与压缩包归类保存路径"),
                                2,
                                self.flags[2],
                                self.dark,
                                &p,
                                cx,
                            ))
                            .child(flag_row(
                                ("set-f11", "默认队列添加", "新建任务先进入排队列表等待调度"),
                                11,
                                self.flags[11],
                                self.dark,
                                &p,
                                cx,
                            )),
                    );
            }
        }

        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .bg(rgb(p.bg))
            .text_color(rgb(p.fg))
            .child(header)
            .child(body)
            .into_any_element()
    }

    pub(super) fn extension(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = Palette::of(self.dark);
        let (st_text, st_colors) = if self.flags[8] {
            ("接管已开启", p.done_badge)
        } else {
            ("接管已暂停", p.idle_badge)
        };

        let header = div()
            .flex()
            .flex_row()
            .flex_wrap()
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
                    .flex_row()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .text_lg()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(p.fg))
                            .child("浏览器扩展"),
                    )
                    .child(badge(st_text, st_colors)),
            )
            .child(btn(
                "ext-go-set",
                "返回设置",
                false,
                self.dark,
                cx,
                |s, _, _| s.go(5),
            ));

        let mut body = div()
            .id("ext-scroll")
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .gap_3()
            .p_3();

        let bridge_state = if self.flags[8] {
            format!(
                "预览就绪（已模拟握手 {} 次，未绑定真实端口）",
                self.bridge_round
            )
        } else {
            "已暂停（开启浏览器接管后可用）".into()
        };

        let steps = [
            "在 Edge 或 Chrome 打开扩展管理页（edge://extensions 或 chrome://extensions）。",
            "在页面右上角开启「开发人员模式」。",
            "点击「加载解压缩的扩展」，选择安装包内的 extension 目录。",
            "在扩展弹窗确认本地桥端口 17890，并保持本页「浏览器下载接管」开启。",
        ];
        let mut step_card = card(&p).child(card_head(
            "扩展安装步骤（Chrome / Edge）",
            "适用于 Windows 桌面端离线加载预览",
            &p,
        ));
        for (idx, text) in steps.into_iter().enumerate() {
            step_card = step_card.child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_2()
                    .py_1()
                    .border_t_1()
                    .border_color(rgb(p.border))
                    .child(badge(format!("{}", idx + 1), p.active_badge))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_xs()
                            .text_color(rgb(p.fg))
                            .child(text),
                    ),
            );
        }

        body = body
            .child(
                card(&p)
                    .child(card_head("下载接管与联动", "控制浏览器扩展与工作台的联动状态（内存预览即时生效）", &p))
                    .child(flag_row(("ext-f8", "浏览器下载接管", "接管网页下载链接并转发至 Anything Downloader"), 8, self.flags[8], self.dark, &p, cx))
                    .child(flag_row(("ext-f9", "网页媒体嗅探", "同步提取页面音视频流至资源嗅探页"), 9, self.flags[9], self.dark, &p, cx))
                    .child(flag_row(("ext-f0", "剪贴板兜底捕获", "扩展未覆盖时由剪贴板辅助识别链接"), 0, self.flags[0], self.dark, &p, cx))
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .flex_wrap()
                            .gap_2()
                            .pt_2()
                            .border_t_1()
                            .border_color(rgb(p.border))
                            .child(btn("ext-enable-all", "启用推荐联动", true, self.dark, cx, |s, _, _| {
                                s.flags[8] = true;
                                s.flags[9] = true;
                                s.flags[0] = true;
                                s.notice = "已开启接管、嗅探与剪贴板联动（内存预览）".into();
                            }))
                            .child(btn("ext-sim-push", "模拟扩展推送", false, self.dark, cx, |s, window, cx| {
                                if s.service.is_some() {
                                    s.notice = "真实下载模式已禁用模拟扩展推送示例链接（请使用 --demo 预览）".into();
                                    return;
                                }
                                s.go(1);
                                s.link.update(cx, |i, cx| i.set_value("https://cdn.example.com/releases/anything-ext-sample.zip", window, cx));
                                s.notice = "已模拟扩展推送示例链接到新建页（内存预览）".into();
                            }))
                            .child(btn("ext-go-sniff", "前往资源嗅探", false, self.dark, cx, |s, _, _| s.go(3))),
                    ),
            )
            .child(
                card(&p)
                    .child(card_head("Windows 本地 HTTP 桥说明", "无需修改系统注册表，仅在本地回环地址与扩展通信", &p))
                    .child(kv_row("本地桥地址（示例）", "http://127.0.0.1:17890/api/v1/capture".into(), &p))
                    .child(kv_row("安全边界", "仅监听 127.0.0.1 并校验本地令牌，不暴露外网".into(), &p))
                    .child(kv_row("当前状态", bridge_state, &p))
                    .child(div().text_xs().text_color(rgb(p.muted)).child("提示：当前为纯内存预览，不会真正监听本机端口或修改 Windows 防火墙规则。"))
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .flex_wrap()
                            .gap_2()
                            .pt_2()
                            .child(btn("ext-bridge-test", "模拟桥接校验", false, self.dark, cx, |s, _, _| {
                                if s.flags[8] {
                                    s.bridge_round = s.bridge_round.saturating_add(1);
                                    s.notice = format!("本地 HTTP 桥模拟握手通过（第 {} 次，未监听真实端口）", s.bridge_round);
                                } else {
                                    s.notice = "接管已暂停，请先开启「浏览器下载接管」后再校验".into();
                                }
                            }))
                            .child(btn("ext-go-diag", "打开网络诊断", false, self.dark, cx, |s, _, _| s.go(4))),
                    ),
            )
            .child(step_card);

        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .bg(rgb(p.bg))
            .text_color(rgb(p.fg))
            .child(header)
            .child(body)
            .into_any_element()
    }
}
