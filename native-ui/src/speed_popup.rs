use super::*;
use crate::popups::build_speed_series;

const SPEED_SERVERS: [(&str, &str); 4] = [
    ("auto", "自动优选"),
    ("cloudflare", "Cloudflare"),
    ("google", "Google CDN"),
    ("cn", "国内镜像"),
];

pub(crate) fn fmt_mbps(bps: u64) -> String {
    format!("{:.1} Mbps", (bps as f64 * 8.0) / 1_000_000.0)
}

pub(crate) fn speed_server_label(id: &str) -> &'static str {
    match id {
        "cloudflare" => "Cloudflare",
        "google" => "Google CDN",
        "cn" => "国内镜像",
        "cachefly" => "CacheFly",
        _ => "自动优选",
    }
}

#[derive(Debug, Clone)]
pub(super) struct SpeedSnapshot {
    pub(super) server: &'static str,
    pub(super) busy: bool,
    pub(super) canceling: bool,
    pub(super) phase: String,
    pub(super) node: String,
    pub(super) current_bps: u64,
    pub(super) avg_bps: u64,
    pub(super) peak_bps: u64,
    pub(super) bytes: u64,
    pub(super) elapsed_ms: u64,
    pub(super) latency_ms: Option<u64>,
    pub(super) jitter_ms: Option<u64>,
    pub(super) canceled: bool,
    pub(super) err: Option<String>,
    pub(super) samples: Vec<u64>,
}

pub(super) struct SpeedTestPopup {
    main_window: AnyWindowHandle,
    main_view: WeakEntity<MainView>,
    dark: bool,
    snap: SpeedSnapshot,
}

impl SpeedTestPopup {
    pub(super) fn new(
        main_window: AnyWindowHandle,
        main_view: WeakEntity<MainView>,
        dark: bool,
        snap: SpeedSnapshot,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        sync_titlebar_theme(w, dark);
        w.set_window_title("下载带宽测速 · Anything Downloader");
        desktop::show_window_raw(w);

        let main_close = main_view.clone();
        w.on_window_should_close(cx, move |_w, cx| {
            let main_c = main_close.clone();
            cx.defer(move |cx| {
                let _ = main_c.update(cx, |main, cx| {
                    main.net_cancel_speed(cx);
                    main.popups.speed = None;
                    main.popups.speed_opening = false;
                });
            });
            true
        });

        let own_win = w.window_handle().window_id();
        cx.observe_keystrokes(move |this, ev, w, cx| {
            if w.window_handle().window_id() != own_win {
                return;
            }
            if ev.keystroke.key == "escape" {
                this.close_window(w, cx);
            }
        })
        .detach();

        Self {
            main_window,
            main_view,
            dark,
            snap,
        }
    }

    pub(super) fn set_dark(&mut self, dark: bool) {
        self.dark = dark;
    }

    pub(super) fn sync_snapshot(&mut self, snap: SpeedSnapshot, cx: &mut Context<Self>) {
        self.snap = snap;
        cx.notify();
    }

    fn close_window(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let _ = self.main_view.update(cx, |main, cx| {
            main.popups.speed = None;
            main.popups.speed_opening = false;
            main.net_cancel_speed(cx);
        });
        w.remove_window();
    }

    fn server_index(&self) -> usize {
        SPEED_SERVERS
            .iter()
            .position(|(id, _)| *id == self.snap.server)
            .unwrap_or(0)
    }

    fn status_badge(&self) -> Tag {
        if self.snap.busy {
            if self.snap.canceling {
                Tag::color(ColorName::Amber).small().child("取消中")
            } else if self.snap.phase == "latency" || self.snap.phase == "ping" {
                Tag::color(ColorName::Blue).small().child("延迟测量")
            } else if self.snap.phase == "download" || self.snap.phase == "downloading" {
                Tag::color(ColorName::Blue).small().child("下载测速")
            } else {
                Tag::color(ColorName::Blue).small().child("连接节点")
            }
        } else if self.snap.err.is_some() {
            Tag::color(ColorName::Red).small().child("失败")
        } else if self.snap.canceled {
            Tag::color(ColorName::Amber).small().child("已取消")
        } else if self.snap.elapsed_ms > 0 || self.snap.bytes > 0 {
            Tag::color(ColorName::Green).small().child("已完成")
        } else {
            Tag::secondary().small().child("待测")
        }
    }
}

impl Render for SpeedTestPopup {
    fn render(&mut self, _w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let dark = self.dark;
        let bg = cx.theme().muted;
        let fg = cx.theme().foreground;
        let muted = cx.theme().muted_foreground;
        let border = cx.theme().border;
        let header_bg = cx.theme().title_bar;
        let primary = cx.theme().primary;
        let view = cx.entity().clone();
        let snap = &self.snap;

        let title_bar = TitleBar::new().child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(img(brand_logo()).w(px(16.0)).h(px(16.0)).rounded(px(4.0)))
                .child(
                    Label::new("下载带宽测速")
                        .text_size(px(12.5))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(fg),
                )
                .child(Tag::secondary().xsmall().child("独立窗口")),
        );

        let v_tab = view.clone();
        let server_tabs = TabBar::new("sp-server-tabs")
            .segmented()
            .selected_index(self.server_index())
            .on_click(move |ix: &usize, _, cx| {
                let Some(&(id, _)) = SPEED_SERVERS.get(*ix) else {
                    return;
                };
                v_tab.update(cx, |s, cx| {
                    if s.snap.busy {
                        return;
                    }
                    s.snap.server = id;
                    let _ = s.main_view.update(cx, |main, _| {
                        main.net.speed_server = id;
                    });
                    cx.notify();
                });
            })
            .children(
                SPEED_SERVERS
                    .iter()
                    .map(|(_, lbl)| Tab::new().label(*lbl).disabled(snap.busy)),
            );

        let header = div()
            .flex()
            .flex_col()
            .gap(px(10.0))
            .px(px(18.0))
            .py(px(12.0))
            .bg(header_bg)
            .border_b_1()
            .border_color(border)
            .flex_shrink_0()
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        Label::new("多线程下载带宽测速")
                            .text_size(px(16.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(fg),
                    )
                    .child(self.status_badge()),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(server_tabs)
                    .child(
                        Label::new("按需触发 · 遵循当前代理策略")
                            .text_xs()
                            .text_color(muted),
                    ),
            );

        let primary_bps = if snap.busy {
            snap.current_bps
        } else {
            snap.avg_bps
        };
        let speed_title = if snap.busy {
            "实时下载速率"
        } else if snap.elapsed_ms > 0 || snap.bytes > 0 {
            "平均下载速率"
        } else {
            "当前速率"
        };
        let node_txt = if snap.node.trim().is_empty() {
            speed_server_label(snap.server).to_string()
        } else {
            snap.node.clone()
        };
        let lat_txt = match (snap.latency_ms, snap.jitter_ms) {
            (Some(l), Some(j)) => format!("{l} ms / 抖动 {j} ms"),
            (Some(l), None) => format!("{l} ms"),
            _ => "—".to_string(),
        };
        let elapsed_txt = if snap.elapsed_ms > 0 {
            format!(
                "{}.{:01} s",
                snap.elapsed_ms / 1000,
                (snap.elapsed_ms % 1000) / 100
            )
        } else {
            "—".to_string()
        };

        let chart_el = if snap.samples.is_empty() {
            div()
                .w_full()
                .h(px(110.0))
                .rounded(px(6.0))
                .bg(bg)
                .border_1()
                .border_color(border)
                .flex()
                .items_center()
                .justify_center()
                .child(
                    Label::new(if snap.busy {
                        "正在连接节点并采集速率样本..."
                    } else {
                        "点击右下角“开始测速”绘制实时带宽曲线"
                    })
                    .text_xs()
                    .text_color(muted),
                )
                .into_any_element()
        } else {
            let data = build_speed_series(&snap.samples);
            let fill_grad = linear_gradient(
                180.,
                linear_color_stop(primary.opacity(if dark { 0.34 } else { 0.22 }), 0.),
                linear_color_stop(primary.opacity(0.02), 1.),
            );
            let chart = AreaChart::new(data)
                .id("sp-speed-area-chart")
                .x(|d: &(SharedString, f64)| d.0.clone())
                .y(|d: &(SharedString, f64)| d.1)
                .name("测速带宽")
                .stroke(primary)
                .fill(fill_grad)
                .natural()
                .x_axis(false)
                .grid(true)
                .grid_dashed(false)
                .y_tick_count(3)
                .y_padding(8.0, 4.0)
                .appear(false)
                .tooltip_value(|_, _, v| {
                    SharedString::from(format!("{}/s", MainView::fmt_bytes(v.max(0.0) as u64)))
                });
            div()
                .w_full()
                .h(px(110.0))
                .rounded(px(6.0))
                .bg(bg)
                .border_1()
                .border_color(border)
                .overflow_hidden()
                .child(chart)
                .into_any_element()
        };

        let hero_card = panel(cx)
            .child(
                div()
                    .flex()
                    .items_end()
                    .justify_between()
                    .gap_3()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(Label::new(speed_title).text_xs().text_color(muted))
                            .child(
                                div()
                                    .flex()
                                    .items_baseline()
                                    .gap_3()
                                    .child(
                                        div()
                                            .font_family(MONO_FONT)
                                            .text_size(px(28.0))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(fg)
                                            .child(format!(
                                                "{}/s",
                                                MainView::fmt_bytes(primary_bps)
                                            )),
                                    )
                                    .child(
                                        div()
                                            .font_family(MONO_FONT)
                                            .text_size(px(13.0))
                                            .text_color(primary)
                                            .child(fmt_mbps(primary_bps)),
                                    ),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .items_end()
                            .gap_1()
                            .child(Label::new(node_txt.clone()).text_xs().text_color(fg))
                            .child(
                                div()
                                    .font_family(MONO_FONT)
                                    .text_xs()
                                    .text_color(muted)
                                    .child(format!("耗时 {elapsed_txt}")),
                            ),
                    ),
            )
            .child(chart_el);

        let mono_val = |v: String| {
            div()
                .font_family(MONO_FONT)
                .text_size(px(12.5))
                .font_weight(FontWeight::MEDIUM)
                .text_color(fg)
                .truncate()
                .child(v)
                .into_any_element()
        };
        let metrics_card = panel(cx).child(
            DescriptionList::horizontal()
                .bordered(false)
                .columns(2)
                .label_width(px(72.0))
                .small()
                .child(DescriptionItem::new("测速节点").value(mono_val(node_txt)))
                .child(DescriptionItem::new("延迟 / 抖动").value(mono_val(lat_txt)))
                .child(
                    DescriptionItem::new("平均速率")
                        .value(mono_val(format!("{}/s", MainView::fmt_bytes(snap.avg_bps)))),
                )
                .child(DescriptionItem::new("峰值速率").value(mono_val(format!(
                    "{}/s",
                    MainView::fmt_bytes(snap.peak_bps)
                ))))
                .child(
                    DescriptionItem::new("已测流量")
                        .value(mono_val(MainView::fmt_bytes(snap.bytes))),
                )
                .child(DescriptionItem::new("耗时").value(mono_val(elapsed_txt))),
        );

        let mut body = div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .px(px(18.0))
            .pt(px(16.0))
            .pb(px(24.0))
            .gap(px(14.0))
            .overflow_y_scrollbar()
            .id("speed-popup-body")
            .child(hero_card)
            .child(metrics_card);

        if let Some(err) = &snap.err {
            body = body.child(Alert::error(
                "sp-speed-err",
                SharedString::from(err.clone()),
            ));
        } else if snap.canceled && !snap.busy {
            body = body.child(Alert::info("sp-speed-canceled", "本次测速已取消。"));
        }

        let main_w = self.main_window;
        let left = Button::new("sp-open-main")
            .label("打开主界面")
            .on_click(move |_, _, cx| {
                let _ = main_w.update(cx, |_, w, _| {
                    desktop::show_window_raw(w);
                });
            });

        let v_act = view.clone();
        let v_close = view;
        let main_v = self.main_view.clone();
        let action_btn = if snap.busy {
            Button::new("sp-cancel")
                .danger()
                .icon(LucideIcon::CircleStop)
                .label(if snap.canceling {
                    "取消中..."
                } else {
                    "取消测速"
                })
                .loading(snap.canceling)
                .on_click(move |_, _, cx| {
                    if let Ok(snap) = main_v.update(cx, |main, cx| {
                        main.net_cancel_speed(cx);
                        main.speed_snapshot()
                    }) {
                        v_act.update(cx, |s, cx| s.sync_snapshot(snap, cx));
                    }
                })
        } else {
            let server = snap.server;
            let lbl = if snap.elapsed_ms > 0 || snap.bytes > 0 {
                "重新测速"
            } else {
                "开始测速"
            };
            Button::new("sp-start")
                .primary()
                .icon(LucideIcon::Gauge)
                .label(lbl)
                .on_click(move |_, _, cx| {
                    if let Ok(snap) = main_v.update(cx, |main, cx| {
                        main.net_start_speed(server, cx);
                        main.speed_snapshot()
                    }) {
                        v_act.update(cx, |s, cx| s.sync_snapshot(snap, cx));
                    }
                })
        };

        let footer = div()
            .flex()
            .items_center()
            .justify_between()
            .gap_2()
            .px_4()
            .py_3()
            .bg(header_bg)
            .border_t_1()
            .border_color(border)
            .flex_shrink_0()
            .child(left)
            .child(
                div().flex().items_center().gap_2().child(action_btn).child(
                    Button::new("sp-close")
                        .label("关闭")
                        .on_click(move |_, w, cx| {
                            v_close.update(cx, |s, cx| s.close_window(w, cx));
                        }),
                ),
            );

        div()
            .size_full()
            .font_family(UI_FONT)
            .bg(bg)
            .text_color(fg)
            .flex()
            .flex_col()
            .child(title_bar)
            .child(header)
            .child(body)
            .child(footer)
    }
}

impl MainView {
    pub(super) fn speed_snapshot(&self) -> SpeedSnapshot {
        let n = &self.net;
        let (phase, node, current_bps, avg_bps, peak_bps, bytes, elapsed_ms, lat, jit, canceled) =
            if n.speed_busy {
                if let Some(pr) = &n.speed_prog {
                    (
                        pr.phase.clone(),
                        pr.server.clone(),
                        pr.current_bps,
                        pr.avg_bps,
                        pr.peak_bps,
                        pr.bytes,
                        pr.elapsed_ms,
                        pr.latency_ms,
                        pr.jitter_ms,
                        false,
                    )
                } else {
                    (
                        "connecting".into(),
                        speed_server_label(n.speed_server).into(),
                        0,
                        0,
                        0,
                        0,
                        0,
                        None,
                        None,
                        false,
                    )
                }
            } else if let Some(r) = &n.speed_res {
                (
                    String::new(),
                    r.server.clone(),
                    0,
                    r.avg_bps,
                    r.peak_bps,
                    r.bytes,
                    r.elapsed_ms,
                    r.latency_ms,
                    r.jitter_ms,
                    r.canceled,
                )
            } else {
                (
                    String::new(),
                    speed_server_label(n.speed_server).into(),
                    0,
                    0,
                    0,
                    0,
                    0,
                    None,
                    None,
                    false,
                )
            };
        SpeedSnapshot {
            server: n.speed_server,
            busy: n.speed_busy,
            canceling: n.speed_canceling,
            phase,
            node,
            current_bps,
            avg_bps,
            peak_bps,
            bytes,
            elapsed_ms,
            latency_ms: lat,
            jitter_ms: jit,
            canceled,
            err: n.speed_err.clone(),
            samples: n.speed_samples.iter().copied().collect(),
        }
    }

    pub(super) fn sync_speed_popup(&mut self, cx: &mut Context<Self>) {
        let Some(h) = &self.popups.speed else {
            return;
        };
        let win = h.window;
        if !cx.windows().contains(&win) {
            self.popups.speed = None;
            return;
        }
        let snap = self.speed_snapshot();
        let view = h.view.clone();
        if win
            .update(cx, |_, _, cx| {
                view.update(cx, |v, cx| v.sync_snapshot(snap.clone(), cx));
            })
            .is_err()
        {
            cx.defer(move |cx| {
                let _ = win.update(cx, |_, _, cx| {
                    view.update(cx, |v, cx| v.sync_snapshot(snap, cx));
                });
            });
        }
    }

    pub(super) fn open_speed_test_popup(&mut self, cx: &mut Context<Self>) {
        if self.service.is_none() {
            return;
        }
        let Some(main_window) = self.popups.main_window else {
            return;
        };
        if let Some(h) = &self.popups.speed {
            let snap = self.speed_snapshot();
            let view = h.view.clone();
            let alive = h
                .window
                .update(cx, |_, w, cx| {
                    desktop::show_window_raw(w);
                    view.update(cx, |v, cx| v.sync_snapshot(snap, cx));
                })
                .is_ok();
            if alive {
                return;
            }
            self.popups.speed = None;
        }
        if self.popups.speed_opening {
            return;
        }
        self.popups.speed_opening = true;
        let main_view = cx.entity().downgrade();
        let dark = self.dark;
        let snap = self.speed_snapshot();
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::centered(None, size(px(620.0), px(560.0)), cx)),
            window_min_size: Some(size(px(500.0), px(440.0))),
            focus: true,
            show: true,
            ..TitleBar::window_options()
        };
        let open_task = gpui_kit::open_window(options, cx, move |w, cx| {
            cx.new(|cx| {
                SpeedTestPopup::new(main_window, main_view.clone(), dark, snap.clone(), w, cx)
            })
        });
        let main_done = cx.entity().downgrade();
        cx.spawn(async move |_, cx| {
            let res = open_task.await;
            cx.update(|cx| {
                let _ = main_done.update(cx, |main, cx| {
                    main.popups.speed_opening = false;
                    match res {
                        Ok((window, view)) => {
                            main.popups.speed = Some(popups::PopupHandle { window, view });
                            main.sync_speed_popup(cx);
                        }
                        _ => {
                            main.notice = "独立测速窗口打开失败".into();
                        }
                    }
                });
            });
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::{fmt_mbps, speed_server_label};

    #[test]
    fn fmt_mbps_and_server_labels_are_accurate() {
        assert_eq!(fmt_mbps(0), "0.0 Mbps");
        assert_eq!(fmt_mbps(125_000), "1.0 Mbps");
        assert_eq!(fmt_mbps(12_500_000), "100.0 Mbps");
        assert_eq!(speed_server_label("auto"), "自动优选");
        assert_eq!(speed_server_label("cloudflare"), "Cloudflare");
        assert_eq!(speed_server_label("google"), "Google CDN");
        assert_eq!(speed_server_label("cn"), "国内镜像");
        assert_eq!(speed_server_label("cachefly"), "CacheFly");
        assert_eq!(speed_server_label("other"), "自动优选");
    }
}
