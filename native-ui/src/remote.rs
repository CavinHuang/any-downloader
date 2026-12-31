use super::*;
use std::sync::Mutex;

pub(super) struct State {
    server: Arc<Mutex<Option<dl_remote::RemoteServer>>>,
    running: bool,
    busy: bool,
    port: u16,
    token: String,
    urls: Vec<String>,
    qr_img: Option<Arc<Image>>,
    status: String,
}

impl State {
    pub(super) fn new(_: &mut Window, _: &mut Context<MainView>) -> Self {
        Self {
            server: Arc::new(Mutex::new(None)),
            running: false,
            busy: false,
            port: dl_remote::DEFAULT_PORT,
            token: String::new(),
            urls: Vec::new(),
            qr_img: None,
            status: String::new(),
        }
    }
}

impl Drop for State {
    fn drop(&mut self) {
        if let Ok(mut guard) = self.server.lock()
            && let Some(srv) = guard.take()
        {
            srv.stop();
        }
    }
}

pub(crate) fn gen_remote_token() -> String {
    let raw = uuid::Uuid::new_v4().simple().to_string();
    raw[..8].to_string()
}

pub(crate) fn build_qr_image(url: &str) -> Option<Arc<Image>> {
    let svg = dl_remote::qr_svg(url)?;
    Some(Arc::new(Image::from_bytes(
        ImageFormat::Svg,
        svg.into_bytes(),
    )))
}

impl MainView {
    pub(super) fn apply_persisted_remote(
        &mut self,
        enabled: bool,
        port: u16,
        token: Option<String>,
        cx: &mut Context<Self>,
    ) {
        self.remote.port = if port == 0 {
            dl_remote::DEFAULT_PORT
        } else {
            port
        };
        if let Some(tok) = token.map(|s| s.trim().to_string()).filter(|s| s.len() >= 6) {
            self.remote.token = tok;
        } else {
            self.remote.token = gen_remote_token();
        }
        if enabled && !self.remote.running && !self.remote.busy {
            self.start_remote(false, cx);
        }
    }

    pub(super) fn toggle_remote(&mut self, on: bool, cx: &mut Context<Self>) {
        if self.remote.busy {
            return;
        }
        if on {
            self.start_remote(true, cx);
        } else {
            self.stop_remote(true);
            cx.notify();
        }
    }

    fn start_remote(&mut self, persist: bool, _cx: &mut Context<Self>) {
        if self.remote.busy {
            return;
        }
        if self.remote.token.trim().len() < 6 {
            self.remote.token = gen_remote_token();
        }
        let port = self.remote.port;
        let token = self.remote.token.clone();
        let slot = Arc::clone(&self.remote.server);
        self.remote.busy = true;
        self.remote.status = format!("正在启动局域网远程服务（端口 {port}）...");
        let ok = self.job(move |engine, ui| async move {
            let start_res = dl_remote::RemoteServer::start(engine.clone(), port, token.clone())
                .await
                .map_err(|e| format!("启动失败（端口 {port} 可能被占用）：{e}"));
            let outcome = match start_res {
                Ok(srv) => {
                    let urls = srv.urls.clone();
                    let qr = urls.first().and_then(|u| build_qr_image(u));
                    if let Ok(mut guard) = slot.lock() {
                        if let Some(prev) = guard.replace(srv) {
                            prev.stop();
                        }
                    } else {
                        srv.stop();
                    }
                    if persist {
                        let _ = engine.set_setting("remote_enabled", "on").await;
                        let _ = engine.set_setting("remote_port", &port.to_string()).await;
                        let _ = engine.set_setting("remote_token", &token).await;
                    }
                    Ok((urls, qr, token))
                }
                Err(e) => Err(e),
            };
            ui.post(move |s, _w, cx| {
                s.remote.busy = false;
                match outcome {
                    Ok((urls, qr, tok)) => {
                        s.remote.running = true;
                        s.remote.token = tok;
                        s.remote.urls = urls;
                        s.remote.qr_img = qr;
                        s.remote.status =
                            format!("已监听局域网端口 {port}（手机扫码即可推送链接）");
                        s.notice = format!("局域网远程添加已开启（端口 {port}）");
                    }
                    Err(err) => {
                        s.remote.running = false;
                        s.remote.urls.clear();
                        s.remote.qr_img = None;
                        s.remote.status = err.clone();
                        s.notice = err;
                    }
                }
                cx.notify();
            });
        });
        if !ok {
            self.remote.busy = false;
            self.remote.status = "后台任务繁忙，请稍后再试".into();
        }
    }

    fn stop_remote(&mut self, persist: bool) {
        if let Ok(mut guard) = self.remote.server.lock()
            && let Some(srv) = guard.take()
        {
            srv.stop();
        }
        self.remote.running = false;
        self.remote.urls.clear();
        self.remote.qr_img = None;
        self.remote.status = "远程添加服务已停止".into();
        self.notice = "局域网远程添加已停止".into();
        if persist {
            self.save_setting_kv("remote_enabled", "off".into());
        }
    }

    fn reset_remote_token(&mut self, cx: &mut Context<Self>) {
        if self.remote.busy {
            return;
        }
        let next = gen_remote_token();
        self.remote.token = next.clone();
        self.save_setting_kv("remote_token", next);
        if self.remote.running {
            self.stop_remote(false);
            self.start_remote(true, cx);
        } else {
            self.remote.status = "已重置配对令牌（下次开启时生效）".into();
            cx.notify();
        }
    }

    pub(super) fn remote_panel(&self, cx: &mut Context<Self>) -> GroupBox {
        let fg = cx.theme().foreground;
        let muted = cx.theme().muted_foreground;
        let border = cx.theme().border;
        let r = &self.remote;
        let primary_url = r.urls.first().cloned();
        let mut card = panel(cx)
            .child(
                line()
                    .justify_between()
                    .child(
                        line()
                            .child(
                                Label::new("局域网远程添加（手机扫码推链接）")
                                    .text_sm()
                                    .font_semibold()
                                    .text_color(fg),
                            )
                            .child(if r.running {
                                Tag::color(ColorName::Green).small().child("运行中")
                            } else {
                                Tag::secondary().small().child("已停止")
                            }),
                    )
                    .child(
                        line()
                            .child(
                                Switch::new("remote-enable-switch")
                                    .small()
                                    .label("启用服务")
                                    .checked(r.running)
                                    .disabled(r.busy)
                                    .on_change(cx.listener(|s, checked: &bool, _, cx| {
                                        s.toggle_remote(*checked, cx);
                                    })),
                            )
                            .child(
                                btn(
                                    "remote-reset-token",
                                    "重置令牌",
                                    false,
                                    cx,
                                    |s, _w, cx| {
                                        s.reset_remote_token(cx);
                                    },
                                )
                                .icon(LucideIcon::RotateCcw)
                                .small()
                                .disabled(r.busy),
                            ),
                    ),
            )
            .child(
                Label::new(if r.running {
                    "已开启：仅携带正确配对令牌的局域网请求可添加下载，其余返回 404。".to_string()
                } else {
                    format!(
                        "默认关闭；开启后监听局域网端口 {}，无正确配对令牌的一切请求均返回 404。",
                        r.port
                    )
                })
                .text_xs()
                .text_color(muted),
            );

        if r.running
            && let Some(url) = primary_url
        {
            let mut info = div().flex().flex_col().flex_1().min_w_0().gap_2().child(
                DescriptionList::horizontal()
                    .bordered(false)
                    .columns(1)
                    .label_width(px(72.0))
                    .small()
                    .item("监听端口", r.port.to_string(), 1)
                    .item("配对令牌", r.token.clone(), 1),
            );
            info = info.child(
                div()
                    .p_2()
                    .rounded_md()
                    .border_1()
                    .border_color(border)
                    .font_family(MONO_FONT)
                    .text_xs()
                    .text_color(fg)
                    .truncate()
                    .child(url.clone()),
            );
            info = info.child(
                line().child(
                    Clipboard::new("remote-copy-url")
                        .value(url)
                        .label("复制地址")
                        .small(),
                ),
            );
            let mut row = div().flex().flex_row().items_center().gap_3().child(info);
            if let Some(qr) = &r.qr_img {
                row = row.child(
                    div()
                        .w(px(116.0))
                        .h(px(116.0))
                        .flex_shrink_0()
                        .p_1()
                        .rounded_md()
                        .border_1()
                        .border_color(border)
                        .bg(cx.theme().background)
                        .child(img(Arc::clone(qr)).size_full()),
                );
            }
            card = card.child(row);
        }

        if !r.status.is_empty() && !(r.running && !r.busy) {
            card = card.child(Label::new(r.status.clone()).text_xs().text_color(muted));
        }
        card
    }
}
