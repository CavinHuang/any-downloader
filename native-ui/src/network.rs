use super::*;

struct SniffSample {
    name: &'static str,
    kind: &'static str,
    size: &'static str,
    url: &'static str,
    media: bool,
}

const SNIFF_SAMPLES: &[SniffSample] = &[
    SniffSample {
        name: "release-v2.4.0-x64.zip",
        kind: "安装包",
        size: "128 MB",
        url: "https://downloads.example.com/pkg/release-v2.4.0-x64.zip",
        media: false,
    },
    SniffSample {
        name: "keynote-1080p.mp4",
        kind: "视频流",
        size: "412 MB",
        url: "https://media.example.org/hls/keynote-1080p.mp4",
        media: true,
    },
    SniffSample {
        name: "podcast-ep18.flac",
        kind: "音频流",
        size: "86 MB",
        url: "https://cdn.example.net/audio/podcast-ep18.flac",
        media: true,
    },
    SniffSample {
        name: "toolchain-docs.tar.gz",
        kind: "压缩包",
        size: "54 MB",
        url: "https://mirror.example.org/archive/toolchain-docs.tar.gz",
        media: false,
    },
    SniffSample {
        name: "demo-4k-stream.m3u8",
        kind: "分段流",
        size: "690 MB",
        url: "https://stream.example.com/live/demo-4k-stream.m3u8",
        media: true,
    },
    SniffSample {
        name: "whitepaper-2026-zh.pdf",
        kind: "文档",
        size: "14 MB",
        url: "https://docs.example.net/files/whitepaper-2026-zh.pdf",
        media: false,
    },
];

struct ServiceSpec {
    group: usize,
    name: &'static str,
    host: &'static str,
    base_ms: usize,
}

const GROUPS: [&str; 3] = ["国内服务", "海外服务", "AI 服务"];

const SERVICES: &[ServiceSpec] = &[
    ServiceSpec {
        group: 0,
        name: "开源镜像站",
        host: "mirror.example.net",
        base_ms: 24,
    },
    ServiceSpec {
        group: 0,
        name: "国内代码托管",
        host: "git.example.net",
        base_ms: 36,
    },
    ServiceSpec {
        group: 0,
        name: "视频媒体节点",
        host: "video.example.net",
        base_ms: 42,
    },
    ServiceSpec {
        group: 0,
        name: "中文网盘接口",
        host: "cloud.example.net",
        base_ms: 51,
    },
    ServiceSpec {
        group: 1,
        name: "GitHub Releases",
        host: "releases.example.com",
        base_ms: 118,
    },
    ServiceSpec {
        group: 1,
        name: "Hugging Face Hub",
        host: "models.example.com",
        base_ms: 156,
    },
    ServiceSpec {
        group: 1,
        name: "YouTube 媒体流",
        host: "stream.example.com",
        base_ms: 142,
    },
    ServiceSpec {
        group: 1,
        name: "Cloudflare 边缘",
        host: "edge.example.com",
        base_ms: 94,
    },
    ServiceSpec {
        group: 2,
        name: "OpenAI API",
        host: "openai.example.org",
        base_ms: 168,
    },
    ServiceSpec {
        group: 2,
        name: "Anthropic Claude",
        host: "claude.example.org",
        base_ms: 184,
    },
    ServiceSpec {
        group: 2,
        name: "Google Gemini",
        host: "gemini.example.org",
        base_ms: 132,
    },
    ServiceSpec {
        group: 2,
        name: "DeepSeek API",
        host: "deepseek.example.org",
        base_ms: 64,
    },
];

fn color_tag(text: impl Into<SharedString>, color: Option<ColorName>) -> Tag {
    match color {
        Some(name) => Tag::color(name).small().child(text.into()),
        None => Tag::secondary().small().child(text.into()),
    }
}

fn kv_card(label: &'static str, value: String, cx: &App) -> Div {
    let fg = cx.theme().foreground;
    let muted = cx.theme().muted_foreground;
    div().flex_1().min_w_0().child(
        panel_box(cx)
            .child(Label::new(label).text_xs().text_color(muted))
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .text_sm()
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(fg)
                    .child(value),
            ),
    )
}

fn bar_row(
    id: &'static str,
    label: &'static str,
    val: String,
    ratio: f32,
    bar_color: Hsla,
    cx: &App,
) -> Div {
    let fg = cx.theme().foreground;
    let muted = cx.theme().muted_foreground;
    let pct = (ratio.clamp(0.0, 1.0) * 100.0).round();
    div()
        .flex_1()
        .min_w_0()
        .flex()
        .flex_col()
        .gap_1()
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap_2()
                .child(Label::new(label).text_xs().text_color(muted))
                .child(
                    Label::new(val)
                        .text_xs()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(fg),
                ),
        )
        .child(Progress::new(id).value(pct).color(bar_color))
}

fn sample_service(
    probe: usize,
    idx: usize,
    proxy_on: bool,
    base_ms: usize,
) -> (usize, &'static str, u8) {
    let wave = (probe.wrapping_mul(19) + idx.wrapping_mul(11)) % 47;
    let foreign = idx >= 4 && idx != 11;
    if foreign && !proxy_on && (probe + idx).is_multiple_of(4) {
        return (0, "受限样例", 2);
    }
    let ms = if foreign && !proxy_on {
        base_ms + 90 + wave * 2
    } else {
        base_ms + wave
    };
    if ms >= 240 {
        (ms, "较慢", 1)
    } else {
        (ms, "正常", 0)
    }
}

fn sample_speed(probe: usize, proxy_on: bool) -> (usize, usize, usize, usize) {
    let step = probe % 5;
    let down = if proxy_on {
        620 + step * 54
    } else {
        780 + step * 46
    };
    let up = if proxy_on {
        185 + step * 23
    } else {
        240 + step * 28
    };
    let jitter = 24 + ((probe * 7) % 19);
    let loss = if probe.is_multiple_of(3) { 2 } else { 0 };
    (down, up, jitter, loss)
}

impl MainView {
    pub(super) fn sniff(&self, cx: &mut Context<Self>) -> AnyElement {
        let bg = cx.theme().muted;
        let fg = cx.theme().foreground;
        let muted = cx.theme().muted_foreground;
        let border = cx.theme().border;
        let header_bg = cx.theme().title_bar;
        let active = self.flags[9];
        let media_on = self.flags[4];
        let toggle_btn = btn(
            "sniff-toggle",
            if active {
                "暂停嗅探"
            } else {
                "开启嗅探"
            },
            true,
            cx,
            |s, _, _| {
                s.flags[9] = !s.flags[9];
                s.notice = if s.flags[9] {
                    "已开启资源嗅探（离线内存样例，不执行真实抓包）".into()
                } else {
                    "已暂停资源嗅探，已有样例仍可填入新建".into()
                };
            },
        );
        let media_btn = btn(
            "sniff-media",
            if media_on {
                "媒体探测: 开"
            } else {
                "媒体探测: 关"
            },
            false,
            cx,
            |s, _, _| {
                s.flags[4] = !s.flags[4];
                s.notice = if s.flags[4] {
                    "已开启媒体流探测，显示全部 6 条样例资源".into()
                } else {
                    "已关闭媒体流探测，仅显示非音视频样例资源".into()
                };
            },
        );
        let visible: Vec<(usize, &SniffSample)> = SNIFF_SAMPLES
            .iter()
            .enumerate()
            .filter(|(_, item)| media_on || !item.media)
            .collect();
        let mut list = panel_box(cx);
        for (row_idx, (idx, item)) in visible.iter().enumerate() {
            let name = item.name;
            let url = item.url;
            let use_btn = btn(
                SharedString::from(format!("sniff-use-{idx}")),
                "放入新建",
                true,
                cx,
                move |s, window, cx| {
                    s.link.update(cx, |i, cx| i.set_value(url, window, cx));
                    s.go(1);
                    s.notice = format!("已从资源嗅探填入：{name}");
                },
            );
            let queue_btn = btn(
                SharedString::from(format!("sniff-queue-{idx}")),
                "加入排队",
                false,
                cx,
                move |s, _, _| {
                    s.tasks.push(Item {
                        name: name.into(),
                        url: url.into(),
                        percent: 0,
                        status: 2,
                    });
                    s.refresh();
                    s.notice = format!("已将样例资源加入排队：{name}");
                },
            );
            let mut row = div()
                .flex_shrink_0()
                .flex()
                .items_center()
                .justify_between()
                .gap_3()
                .py_2();
            if row_idx > 0 {
                row = row.border_t_1().border_color(border);
            }
            let info = div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap_1()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .min_w_0()
                        .child(
                            div()
                                .min_w_0()
                                .truncate()
                                .text_sm()
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(fg)
                                .child(name),
                        )
                        .child(color_tag(item.kind, item.media.then_some(ColorName::Blue)))
                        .child(Label::new(item.size).text_xs().text_color(muted)),
                )
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .text_xs()
                        .text_color(muted)
                        .child(url),
                );
            list = list.child(
                row.child(info).child(
                    div()
                        .flex_shrink_0()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(queue_btn)
                        .child(use_btn),
                ),
            );
        }
        let status_text = if active {
            format!(
                "当前展示 {} / {} 条离线样例资源（仅使用 RFC 文档保留域名，不联网）",
                visible.len(),
                SNIFF_SAMPLES.len()
            )
        } else {
            format!(
                "嗅探已暂停 · 保留 {} 条已捕获样例，点击「开启嗅探」恢复模拟捕获",
                visible.len()
            )
        };
        let mut root = div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .bg(bg)
            .text_color(fg)
            .child(
                div()
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .px_4()
                    .py_3()
                    .border_b_1()
                    .border_color(border)
                    .bg(header_bg)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(
                                Label::new("资源嗅探")
                                    .text_lg()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(fg),
                            )
                            .child(color_tag(
                                if active {
                                    "运行中 · 样例"
                                } else {
                                    "已暂停"
                                },
                                active.then_some(ColorName::Green),
                            )),
                    )
                    .child(
                        div()
                            .flex_shrink_0()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(media_btn)
                            .child(toggle_btn),
                    ),
            );
        if !self.notice.is_empty() {
            root = root.child(div().flex_shrink_0().mx_4().mt_2().child(Alert::info(
                "sniff-notice",
                SharedString::from(self.notice.clone()),
            )));
        }
        root.child(
            div()
                .id("sniff-scroll")
                .flex_1()
                .min_h_0()
                .overflow_y_scrollbar()
                .p_4()
                .flex()
                .flex_col()
                .gap_3()
                .child(panel_box(cx).child(Label::new(status_text).text_xs().text_color(muted)))
                .child(list),
        )
        .into_any_element()
    }

    pub(super) fn network(&self, cx: &mut Context<Self>) -> AnyElement {
        let bg = cx.theme().muted;
        let fg = cx.theme().foreground;
        let muted = cx.theme().muted_foreground;
        let border = cx.theme().border;
        let header_bg = cx.theme().title_bar;
        let primary = cx.theme().primary;
        let success = cx.theme().success;
        let probe = self.probe;
        let proxy_on = self.flags[3];
        let proxy_val = self.proxy.read(cx).value().to_string();
        let cfg_btn = btn("net-cfg", "代理设置", false, cx, |s, _, _| s.go(5));
        let mut header_actions = div()
            .flex_shrink_0()
            .flex()
            .items_center()
            .gap_2()
            .child(cfg_btn);
        if probe == 0 {
            header_actions = header_actions.child(btn(
                "net-start",
                "开始样例诊断",
                true,
                cx,
                |s, _, _| {
                    s.probe = 1;
                    s.service_rounds = [0; 12];
                    s.speed_round = 0;
                    s.notice = "已生成第 1 轮离线样例诊断报告（未执行真实联网）".into();
                },
            ));
        } else {
            header_actions = header_actions
                .child(btn("net-clear", "清空报告", false, cx, |s, _, _| {
                    s.probe = 0;
                    s.service_rounds = [0; 12];
                    s.speed_round = 0;
                    s.notice = "已清空诊断样例报告".into();
                }))
                .child(btn("net-rerun", "重新诊断", true, cx, |s, _, _| {
                    let next = s.probe.saturating_add(1);
                    s.probe = next;
                    s.service_rounds = [0; 12];
                    s.speed_round = 0;
                    s.notice = format!("已刷新第 {next} 轮离线样例诊断报告（未联网）");
                }));
        }
        let mut root = div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .bg(bg)
            .text_color(fg)
            .child(
                div()
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .px_4()
                    .py_3()
                    .border_b_1()
                    .border_color(border)
                    .bg(header_bg)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(
                                Label::new("网络诊断")
                                    .text_lg()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(fg),
                            )
                            .child(color_tag(
                                if probe == 0 {
                                    "待启动 · 离线演示".into()
                                } else {
                                    format!("样例报告 #{probe}")
                                },
                                (probe > 0).then_some(ColorName::Blue),
                            )),
                    )
                    .child(header_actions),
            );
        if !self.notice.is_empty() {
            root = root.child(div().flex_shrink_0().mx_4().mt_2().child(Alert::info(
                "net-notice",
                SharedString::from(self.notice.clone()),
            )));
        }
        let mut body = div()
            .id("net-scroll")
            .flex_1()
            .min_h_0()
            .overflow_y_scrollbar()
            .p_4()
            .flex()
            .flex_col()
            .gap_3();
        if probe == 0 {
            let start_btn = btn(
                "net-empty-start",
                "立即生成样例报告",
                true,
                cx,
                |s, _, _| {
                    s.probe = 1;
                    s.service_rounds = [0; 12];
                    s.speed_round = 0;
                    s.notice = "已生成第 1 轮离线样例诊断报告（未执行真实联网）".into();
                },
            );
            body = body.child(
                panel_box(cx)
                    .child(
                        Label::new("尚未运行网络诊断")
                            .text_base()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(fg),
                    )
                    .child(
                        div().text_sm().text_color(muted).child(
                            "点击按钮展示明确标记的离线样例报告：包含 6 项 IP/DNS/代理信息、风险评分、12 项国内外与 AI 服务连通性分组（支持单独重测）以及测速示例。全程仅使用 RFC 文档保留地址，不发起真实网络请求。",
                        ),
                    )
                    .child(div().flex().items_center().gap_2().child(start_btn)),
            );
            return root.child(body).into_any_element();
        }
        let results: Vec<(usize, &'static str, u8)> = SERVICES
            .iter()
            .enumerate()
            .map(|(i, s)| {
                sample_service(
                    probe.saturating_add(self.service_rounds[i]),
                    i,
                    proxy_on,
                    s.base_ms,
                )
            })
            .collect();
        let ok_n = results.iter().filter(|r| r.2 == 0).count();
        let slow_n = results.iter().filter(|r| r.2 == 1).count();
        let fail_n = results.iter().filter(|r| r.2 == 2).count();
        let score = 100usize.saturating_sub(slow_n * 4 + fail_n * 12).max(40);
        let (risk_lbl, risk_tag, risk_bar) = if fail_n == 0 && slow_n <= 2 {
            ("低风险 · 样例", Some(ColorName::Green), success)
        } else if fail_n <= 1 {
            ("中风险 · 样例", Some(ColorName::Blue), primary)
        } else {
            ("需关注 · 样例", Some(ColorName::Amber), cx.theme().warning)
        };
        let ip_last = [24, 48, 72][probe % 3];
        let proxy_desc = if !proxy_on {
            "直连（未启用系统代理）".to_string()
        } else if proxy_val.trim().is_empty() {
            "系统代理 · 192.0.2.80:8080".to_string()
        } else {
            format!("系统代理 · {}", proxy_val.trim())
        };
        let score_card = panel_box(cx)
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(
                                Label::new(format!("健康评分 {score} / 100"))
                                    .text_base()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(fg),
                            )
                            .child(color_tag(risk_lbl, risk_tag)),
                    )
                    .child(
                        div()
                            .flex_shrink_0()
                            .w(px(140.0))
                            .child(
                                Progress::new("net-score-prog")
                                    .value(score as f32)
                                    .color(risk_bar),
                            ),
                    ),
            )
            .child(
                Label::new(format!(
                    "离线样例报告（未联网）· 正常 {ok_n} 项 · 较慢 {slow_n} 项 · 受限 {fail_n} 项 · 全部采用文档保留地址"
                ))
                .text_xs()
                .text_color(muted),
            );
        let info_row1 = div()
            .flex_shrink_0()
            .flex()
            .gap_2()
            .child(kv_card(
                "出口 IPv4 (RFC 5737)",
                format!("198.51.100.{ip_last}"),
                cx,
            ))
            .child(kv_card(
                "出口 IPv6 (RFC 3849)",
                format!("2001:db8::{ip_last}"),
                cx,
            ))
            .child(kv_card(
                "归属 ASN (RFC 5398)",
                "AS64500 · 示例网络".into(),
                cx,
            ));
        let info_row2 = div()
            .flex_shrink_0()
            .flex()
            .gap_2()
            .child(kv_card("首选 DNS (样例)", "203.0.113.53 · DoH".into(), cx))
            .child(kv_card("代理通道", proxy_desc, cx))
            .child(kv_card("协议与 MTU", "IPv4/IPv6 · MTU 1500".into(), cx));
        let (down, up, jitter, loss) =
            sample_speed(probe.saturating_add(self.speed_round), proxy_on);
        let speed_btn = btn("net-speed", "重测速率", false, cx, |s, _, _| {
            s.speed_round = s.speed_round.saturating_add(1);
            let next = s.probe.saturating_add(s.speed_round);
            let (d, u, j, _) = sample_speed(next, s.flags[3]);
            s.notice = format!(
                "测速样例已更新（轮次 #{next}）：下行 {}.{} MB/s · 上行 {}.{} MB/s · 抖动 {}.{} ms",
                d / 10,
                d % 10,
                u / 10,
                u % 10,
                j / 10,
                j % 10
            );
        });
        let speed_card = panel_box(cx)
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        Label::new("测速示例 · speed.example.net (203.0.113.80)")
                            .text_sm()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(fg),
                    )
                    .child(speed_btn),
            )
            .child(
                div()
                    .flex()
                    .gap_3()
                    .child(bar_row(
                        "net-speed-down",
                        "下行速率",
                        format!("{}.{} MB/s", down / 10, down % 10),
                        down as f32 / 1000.0,
                        primary,
                        cx,
                    ))
                    .child(bar_row(
                        "net-speed-up",
                        "上行速率",
                        format!("{}.{} MB/s", up / 10, up % 10),
                        up as f32 / 500.0,
                        success,
                        cx,
                    ))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(Label::new("抖动 / 丢包").text_xs().text_color(muted))
                            .child(
                                Label::new(format!(
                                    "{}.{} ms / {}.{}%",
                                    jitter / 10,
                                    jitter % 10,
                                    loss / 10,
                                    loss % 10
                                ))
                                .text_xs()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(fg),
                            ),
                    ),
            );
        body = body
            .child(score_card)
            .child(info_row1)
            .child(info_row2)
            .child(speed_card);
        for (gid, gname) in GROUPS.iter().enumerate() {
            let mut group_card = panel_box(cx).child(
                div()
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        Label::new(format!("{gname} (4)"))
                            .text_sm()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(fg),
                    )
                    .child(Label::new("点击单测切换样例").text_xs().text_color(muted)),
            );
            for (idx, spec) in SERVICES.iter().enumerate().filter(|(_, s)| s.group == gid) {
                let (ms, lbl, tier) = results[idx];
                let tag_color = match tier {
                    0 => Some(ColorName::Green),
                    1 => Some(ColorName::Blue),
                    _ => None,
                };
                let sname = spec.name;
                let base = spec.base_ms;
                let retest = btn(
                    SharedString::from(format!("net-retest-{idx}")),
                    "重测",
                    false,
                    cx,
                    move |s, _, _| {
                        s.service_rounds[idx] = s.service_rounds[idx].saturating_add(1);
                        let next = s.probe.saturating_add(s.service_rounds[idx]);
                        let (m, l, _) = sample_service(next, idx, s.flags[3], base);
                        let desc = if m == 0 {
                            l.to_string()
                        } else {
                            format!("{l} {m} ms")
                        };
                        s.notice =
                            format!("已单独重测「{sname}」样例：{desc}（轮次 #{next}，未联网）");
                    },
                );
                group_card = group_card.child(
                    div()
                        .flex_shrink_0()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .py_2()
                        .border_t_1()
                        .border_color(border)
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .items_center()
                                .gap_2()
                                .child(
                                    Label::new(spec.name)
                                        .text_sm()
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(fg),
                                )
                                .child(
                                    div()
                                        .min_w_0()
                                        .truncate()
                                        .text_xs()
                                        .text_color(muted)
                                        .child(spec.host),
                                ),
                        )
                        .child(
                            div()
                                .flex_shrink_0()
                                .flex()
                                .items_center()
                                .gap_2()
                                .child(color_tag(lbl, tag_color))
                                .child(
                                    Label::new(if ms == 0 {
                                        "--".into()
                                    } else {
                                        format!("{ms} ms")
                                    })
                                    .w(px(58.0))
                                    .text_xs()
                                    .text_color(muted),
                                )
                                .child(retest),
                        ),
                );
            }
            body = body.child(group_card);
        }
        root.child(body).into_any_element()
    }
}
