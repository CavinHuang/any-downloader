use super::*;

fn card_head(title: &'static str, desc: &'static str, cx: &App) -> Div {
    div()
        .flex()
        .flex_col()
        .gap_1()
        .child(
            Label::new(title)
                .text_sm()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(cx.theme().foreground),
        )
        .child(
            Label::new(desc)
                .text_xs()
                .text_color(cx.theme().muted_foreground),
        )
}

fn demo_desc(rows: &[(&str, String)]) -> DescriptionList {
    let mut dl = DescriptionList::horizontal()
        .bordered(false)
        .columns(1)
        .label_width(px(96.0))
        .small();
    for (k, v) in rows {
        dl = dl.item(k.to_string(), v.clone(), 1);
    }
    dl
}

fn flag_row(
    (id, title, desc): (&'static str, &'static str, &'static str),
    idx: usize,
    on: bool,
    cx: &mut Context<MainView>,
) -> Div {
    let fg = cx.theme().foreground;
    let muted = cx.theme().muted_foreground;
    let border = cx.theme().border;
    div()
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .gap_3()
        .py_1()
        .border_t_1()
        .border_color(border)
        .child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .child(Label::new(title).text_sm().text_color(fg))
                .child(Label::new(desc).text_xs().text_color(muted)),
        )
        .child(Switch::new(id).small().checked(on).on_change(cx.listener(
            move |s, checked: &bool, _, cx| {
                s.flags[idx] = *checked;
                let st = if *checked { "已开启" } else { "已关闭" };
                s.notice = format!("「{title}」{st}（内存预览即时生效）");
                cx.notify();
            },
        )))
}

fn step_row(
    (prefix, title, desc): (&'static str, &'static str, &'static str),
    (val, min, max): (usize, usize, usize),
    presets: &'static [usize],
    is_limit: bool,
    cx: &mut Context<MainView>,
) -> Div {
    let fg = cx.theme().foreground;
    let muted = cx.theme().muted_foreground;
    let border = cx.theme().border;
    let head_bg = cx.theme().list_head;
    let mut ctrls = div()
        .flex()
        .flex_row()
        .flex_wrap()
        .items_center()
        .gap_2()
        .child(
            btn(format!("{prefix}-dec"), "-", false, cx, move |s, _, _| {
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
            })
            .small(),
        )
        .child(
            div()
                .px_3()
                .py_1()
                .rounded_sm()
                .bg(head_bg)
                .border_1()
                .border_color(border)
                .font_family(MONO_FONT)
                .text_sm()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(fg)
                .child(val.to_string()),
        )
        .child(
            btn(format!("{prefix}-inc"), "+", false, cx, move |s, _, _| {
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
            })
            .small(),
        );
    for &pv in presets {
        ctrls = ctrls.child(
            btn(
                format!("{prefix}-p-{pv}"),
                format!("{pv}"),
                val == pv,
                cx,
                move |s, _, _| {
                    if is_limit {
                        s.limit = pv;
                    } else {
                        s.segments = pv;
                    }
                    s.notice = format!("{title}已设为 {pv}（内存预览）");
                },
            )
            .small(),
        );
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
        .border_color(border)
        .child(
            div()
                .flex()
                .flex_col()
                .min_w_0()
                .child(Label::new(title).text_sm().text_color(fg))
                .child(Label::new(desc).text_xs().text_color(muted)),
        )
        .child(ctrls)
}

impl MainView {
    pub(super) fn settings(&self, cx: &mut Context<Self>) -> AnyElement {
        let fg = cx.theme().foreground;
        let muted = cx.theme().muted_foreground;
        let border = cx.theme().border;
        let header_bg = cx.theme().list_head;
        let canvas_bg = cx.theme().muted;
        let tab = if self.tab < 5 { self.tab } else { 0 };
        let cur_dir = self.dir.read(cx).value().to_string();
        let cur_proxy = self.proxy.read(cx).value().to_string();
        let tabs = TabBar::new("demo-set-tabs")
            .segmented()
            .selected_index(tab)
            .on_click(cx.listener(|s, ix: &usize, _, cx| {
                s.tab = *ix;
                s.notice.clear();
                cx.notify();
            }))
            .child(Tab::new().label("常规"))
            .child(Tab::new().label("站点代理"))
            .child(Tab::new().label("媒体"))
            .child(Tab::new().label("高级"))
            .child(Tab::new().label("关于"));

        let header = div()
            .flex()
            .flex_col()
            .gap_2()
            .px_4()
            .py_3()
            .bg(header_bg)
            .border_b_1()
            .border_color(border)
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
                                Label::new("设置")
                                    .text_lg()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(fg),
                            )
                            .child(
                                Tag::color(ColorName::Blue)
                                    .small()
                                    .child("内存预览 · 即时生效"),
                            ),
                    )
                    .child(btn(
                        "set-go-ext",
                        "浏览器扩展",
                        false,
                        cx,
                        |s, _, _| s.go(6),
                    )),
            )
            .child(tabs);

        let mut body = div()
            .id("settings-scroll")
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .overflow_y_scrollbar()
            .gap_3()
            .p_4();
        if !self.notice.is_empty() {
            body = body.child(Alert::info("set-notice", self.notice.clone()));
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
                        panel_box(cx)
                            .child(card_head(
                                "代理服务器",
                                "仅在内存预览中记录代理地址，不发起真实网络请求",
                                cx,
                            ))
                            .child(demo_desc(&[("当前生效", proxy_disp)]))
                            .child(
                                line()
                                    .child(div().flex_1().min_w_0().child(field_input(&self.proxy)))
                                    .child(btn(
                                        "set-proxy-apply",
                                        "应用",
                                        true,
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
                                        cx,
                                        |s, w, cx| {
                                            s.proxy.update(cx, |i, cx| {
                                                i.set_value("http://127.0.0.1:7890", w, cx)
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
                                        cx,
                                        |s, w, cx| {
                                            s.proxy.update(cx, |i, cx| i.set_value("", w, cx));
                                            s.notice = "已清空代理配置（内存预览）".into();
                                        },
                                    )),
                            ),
                    )
                    .child(
                        panel_box(cx)
                            .child(card_head(
                                "站点与重试策略",
                                "控制系统代理跟随与异常恢复行为",
                                cx,
                            ))
                            .child(flag_row(
                                (
                                    "set-f3",
                                    "跟随系统代理",
                                    "仅记录预览偏好，不读取或修改系统设置",
                                ),
                                3,
                                self.flags[3],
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
                                cx,
                            ))
                            .child(
                                line()
                                    .justify_between()
                                    .pt_2()
                                    .border_t_1()
                                    .border_color(border)
                                    .child(
                                        Label::new(format!("网络诊断已演示 {} 轮", self.probe))
                                            .text_xs()
                                            .text_color(muted),
                                    )
                                    .child(btn(
                                        "set-go-diag",
                                        "打开网络诊断",
                                        false,
                                        cx,
                                        |s, _, _| s.go(4),
                                    )),
                            ),
                    );
            }
            2 => {
                body = body.child(
                    panel_box(cx)
                        .child(card_head(
                            "媒体探测与资源嗅探",
                            "管理音视频流解析及浏览器接管联动（内存预览）",
                            cx,
                        ))
                        .child(flag_row(
                            ("set-f4", "媒体探测", "识别 HLS/DASH 清晰度与分片元数据"),
                            4,
                            self.flags[4],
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
                            cx,
                        ))
                        .child(
                            line()
                                .pt_2()
                                .border_t_1()
                                .border_color(border)
                                .child(btn(
                                    "set-go-sniff",
                                    "打开资源嗅探",
                                    true,
                                    cx,
                                    |s, _, _| s.go(3),
                                ))
                                .child(btn(
                                    "set-go-ext-2",
                                    "配置浏览器扩展",
                                    false,
                                    cx,
                                    |s, _, _| s.go(6),
                                )),
                        ),
                );
            }
            3 => {
                body = body
                    .child(
                        panel_box(cx)
                            .child(card_head(
                                "系统与高级行为",
                                "所有系统级选项仅用于桌面预览，不写入系统配置",
                                cx,
                            ))
                            .child(flag_row(
                                (
                                    "set-f6",
                                    "开机自启动",
                                    "仅内存状态预览，不修改 Windows 启动项",
                                ),
                                6,
                                self.flags[6],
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
                                cx,
                            )),
                    )
                    .child(
                        panel_box(cx)
                            .child(card_head(
                                "会话配置管理",
                                "当前变更仅保存在内存会话，退出后不会持久化",
                                cx,
                            ))
                            .child(
                                line()
                                    .child(btn(
                                        "set-sync-list",
                                        "刷新任务索引",
                                        false,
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
                                        cx,
                                        |s, w, cx| {
                                            s.limit = 3;
                                            s.segments = 8;
                                            s.compact = false;
                                            s.flags = [
                                                true, true, true, false, true, true, false, true,
                                                true, true, false, false, false, false, false,
                                                false,
                                            ];
                                            s.dir.update(cx, |i, cx| {
                                                i.set_value("D:\\Downloads\\Anything", w, cx)
                                            });
                                            s.proxy.update(cx, |i, cx| i.set_value("", w, cx));
                                            s.set_dark(false, w, cx);
                                            s.notice =
                                                "已恢复全部默认预览配置（内存即时生效）".into();
                                        },
                                    )),
                            ),
                    );
            }
            4 => {
                let on_cnt = self.flags.iter().filter(|&&v| v).count();
                body = body
                    .child(
                        panel_box(cx)
                            .child(card_head(
                                "Anything Downloader 桌面预览版",
                                "基于 GPUI Kit 1.2.0 与 Rust 2024 构建的中文下载工作台",
                                cx,
                            ))
                            .child(demo_desc(&[
                                ("版本号", format!("{} · GPUI 预览", env!("CARGO_PKG_VERSION"))),
                                ("运行模式", "纯内存交互预览（不联网、不执行系统操作）".into()),
                                (
                                    "当前会话",
                                    format!(
                                        "任务 {} 条 · 开关 {} 项 · 并发 {} · 分段 {}",
                                        self.tasks.len(),
                                        on_cnt,
                                        self.limit,
                                        self.segments
                                    ),
                                ),
                                (
                                    "主题与密度",
                                    format!(
                                        "{} · {}",
                                        if self.dark { "深色主题" } else { "浅色主题" },
                                        if self.compact { "紧凑密度" } else { "标准密度" }
                                    ),
                                ),
                            ])),
                    )
                    .child(
                        panel_box(cx)
                            .child(card_head("更新说明", "桌面预览版主要变更", cx))
                            .child(Label::new("• 全面切换至 gpui-kit 官方主题、壳层与组件体系。").text_xs().text_color(fg))
                            .child(Label::new("• 支持深浅主题与紧凑密度即时切换。").text_xs().text_color(fg))
                            .child(
                                line()
                                    .pt_2()
                                    .child(btn("set-check-upd", "检查更新（模拟）", true, cx, |s, _, _| {
                                        s.notice = format!(
                                            "当前为 {} · GPUI 预览（离线模拟，未发起真实网络请求）",
                                            env!("CARGO_PKG_VERSION")
                                        );
                                    }))
                                    .child(btn("set-about-ext", "浏览器扩展指南", false, cx, |s, _, _| s.go(6))),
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
                        panel_box(cx)
                            .child(card_head(
                                "下载目录与传输参数",
                                "仅在内存预览中生效，不会创建或修改磁盘目录",
                                cx,
                            ))
                            .child(demo_desc(&[("当前目录", dir_disp)]))
                            .child(
                                line()
                                    .child(div().flex_1().min_w_0().child(path_input(&self.dir)))
                                    .child(btn("set-dir-apply", "应用", true, cx, |s, w, cx| {
                                        let v = s.dir.read(cx).value().to_string();
                                        if v.trim().is_empty() {
                                            s.dir.update(cx, |i, cx| {
                                                i.set_value("D:\\Downloads\\Anything", w, cx)
                                            });
                                            s.notice =
                                                "目录为空，已回填默认路径（内存预览）".into();
                                        } else {
                                            s.notice =
                                                format!("下载目录已设为 {}（内存预览）", v.trim());
                                        }
                                    }))
                                    .child(btn("set-dir-def", "默认", false, cx, |s, w, cx| {
                                        s.dir.update(cx, |i, cx| {
                                            i.set_value("D:\\Downloads\\Anything", w, cx)
                                        });
                                        s.notice = "已恢复默认下载目录（内存预览）".into();
                                    }))
                                    .child(btn(
                                        "set-dir-clear",
                                        "清空",
                                        false,
                                        cx,
                                        |s, w, cx| {
                                            s.dir.update(cx, |i, cx| i.set_value("", w, cx));
                                            s.notice = "已清空目录输入框（内存预览）".into();
                                        },
                                    )),
                            )
                            .child(step_row(
                                ("set-lim", "并发上限", "同时下载任务数 (1-16)"),
                                (self.limit, 1, 16),
                                &[3, 5, 8],
                                true,
                                cx,
                            ))
                            .child(step_row(
                                ("set-seg", "分段数", "单任务连接分段 (1-32)"),
                                (self.segments, 1, 32),
                                &[4, 8, 16],
                                false,
                                cx,
                            )),
                    )
                    .child(
                        panel_box(cx)
                            .child(card_head(
                                "界面外观与列表密度",
                                "切换主题与任务行高，即时刷新工作台",
                                cx,
                            ))
                            .child(
                                line()
                                    .gap_4()
                                    .child(
                                        Switch::new("demo-th-switch")
                                            .label("深色主题")
                                            .checked(self.dark)
                                            .on_change(cx.listener(|s, checked: &bool, w, cx| {
                                                s.set_dark(*checked, w, cx);
                                                s.notice = if *checked {
                                                    "已切换为深色主题（内存预览）"
                                                } else {
                                                    "已切换为浅色主题（内存预览）"
                                                }
                                                .into();
                                                cx.notify();
                                            })),
                                    )
                                    .child(
                                        Switch::new("demo-dn-switch")
                                            .label("紧凑密度")
                                            .checked(self.compact)
                                            .on_change(cx.listener(|s, checked: &bool, _, cx| {
                                                s.compact = *checked;
                                                s.notice = if *checked {
                                                    "列表密度已切换为紧凑（内存预览）"
                                                } else {
                                                    "列表密度已切换为标准（内存预览）"
                                                }
                                                .into();
                                                cx.notify();
                                            })),
                                    ),
                            ),
                    )
                    .child(
                        panel_box(cx)
                            .child(card_head("常规行为开关", "内存即时生效，仅作交互预览", cx))
                            .child(flag_row(
                                ("set-f0", "剪贴板监听", "识别复制的下载链接并提示新建"),
                                0,
                                self.flags[0],
                                cx,
                            ))
                            .child(flag_row(
                                ("set-f1", "完成通知", "任务完成时显示工作台提示"),
                                1,
                                self.flags[1],
                                cx,
                            ))
                            .child(flag_row(
                                ("set-f2", "自动分类", "按文档、媒体与压缩包归类保存路径"),
                                2,
                                self.flags[2],
                                cx,
                            ))
                            .child(flag_row(
                                ("set-f11", "默认队列添加", "新建任务先进入排队列表等待调度"),
                                11,
                                self.flags[11],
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
            .bg(canvas_bg)
            .text_color(fg)
            .child(header)
            .child(body)
            .into_any_element()
    }

    pub(super) fn extension(&self, cx: &mut Context<Self>) -> AnyElement {
        let fg = cx.theme().foreground;
        let muted = cx.theme().muted_foreground;
        let border = cx.theme().border;
        let header_bg = cx.theme().list_head;
        let canvas_bg = cx.theme().muted;
        let st_tag = if self.flags[8] {
            Tag::color(ColorName::Green).small().child("接管已开启")
        } else {
            Tag::secondary().small().child("接管已暂停")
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
            .bg(header_bg)
            .border_b_1()
            .border_color(border)
            .flex_shrink_0()
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_2()
                    .child(
                        Label::new("浏览器扩展")
                            .text_lg()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(fg),
                    )
                    .child(st_tag),
            )
            .child(btn("ext-go-set", "返回设置", false, cx, |s, _, _| {
                s.go(5)
            }));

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
            "在扩展弹窗确认本地桥端口 14371，并保持本页「浏览器下载接管」开启。",
        ];
        let mut step_card = panel_box(cx).child(card_head(
            "扩展安装步骤（Chrome / Edge）",
            "适用于 Windows 桌面端离线加载预览",
            cx,
        ));
        for (idx, text) in steps.into_iter().enumerate() {
            step_card = step_card.child(
                line()
                    .py_1()
                    .border_t_1()
                    .border_color(border)
                    .child(
                        Tag::color(ColorName::Blue)
                            .xsmall()
                            .child(format!("{}", idx + 1)),
                    )
                    .child(Label::new(text).text_xs().text_color(fg)),
            );
        }

        let body = div()
            .id("ext-scroll")
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .overflow_y_scrollbar()
            .gap_3()
            .p_4()
            .child(
                panel_box(cx)
                    .child(card_head("下载接管与联动", "控制浏览器扩展与工作台的联动状态（内存预览即时生效）", cx))
                    .child(flag_row(("ext-f8", "浏览器下载接管", "接管网页下载链接并转发至 Anything Downloader"), 8, self.flags[8], cx))
                    .child(flag_row(("ext-f9", "网页媒体嗅探", "同步提取页面音视频流至资源嗅探页"), 9, self.flags[9], cx))
                    .child(flag_row(("ext-f0", "剪贴板兜底捕获", "扩展未覆盖时由剪贴板辅助识别链接"), 0, self.flags[0], cx))
                    .child(
                        line()
                            .pt_2()
                            .border_t_1()
                            .border_color(border)
                            .child(btn("ext-enable-all", "启用推荐联动", true, cx, |s, _, _| {
                                s.flags[8] = true;
                                s.flags[9] = true;
                                s.flags[0] = true;
                                s.notice = "已开启接管、嗅探与剪贴板联动（内存预览）".into();
                            }))
                            .child(btn("ext-sim-push", "模拟扩展推送", false, cx, |s, w, cx| {
                                s.go(1);
                                s.link.update(cx, |i, cx| {
                                    i.set_value("https://cdn.example.com/releases/anything-ext-sample.zip", w, cx)
                                });
                                s.notice = "已模拟扩展推送示例链接到新建页（内存预览）".into();
                            }))
                            .child(btn("ext-go-sniff", "前往资源嗅探", false, cx, |s, _, _| s.go(3))),
                    ),
            )
            .child(
                panel_box(cx)
                    .child(card_head("Windows 本地 HTTP 桥说明", "无需修改系统注册表，仅在本地回环地址与扩展通信", cx))
                    .child(demo_desc(&[
                        ("本地桥地址（示例）", "http://127.0.0.1:14371/rpc".into()),
                        ("安全边界", "仅监听 127.0.0.1 并校验本地令牌，不暴露外网".into()),
                        ("当前状态", bridge_state),
                    ]))
                    .child(Label::new("提示：当前为纯内存预览，不会真正监听本机端口或修改 Windows 防火墙规则。").text_xs().text_color(muted))
                    .child(
                        line()
                            .pt_2()
                            .child(btn("ext-bridge-test", "模拟桥接校验", false, cx, |s, _, _| {
                                if s.flags[8] {
                                    s.bridge_round = s.bridge_round.saturating_add(1);
                                    s.notice = format!("本地 HTTP 桥模拟握手通过（第 {} 次，未监听真实端口）", s.bridge_round);
                                } else {
                                    s.notice = "接管已暂停，请先开启「浏览器下载接管」后再校验".into();
                                }
                            }))
                            .child(btn("ext-go-diag", "打开网络诊断", false, cx, |s, _, _| s.go(4))),
                    ),
            )
            .child(step_card);

        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .bg(canvas_bg)
            .text_color(fg)
            .child(header)
            .child(body)
            .into_any_element()
    }
}
