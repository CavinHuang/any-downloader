use super::*;
use dl_net::diag::{SpeedProgress, SpeedTestResult};
use serde_json::Value;
use tokio::task::JoinSet;
use tokio_util::sync::CancellationToken;

const SERVICES: [(&str, &str, bool); 12] = [
    ("Google", "Google", false),
    ("YouTube", "YouTube", false),
    ("GitHub", "GitHub", false),
    ("Cloudflare", "Cloudflare", false),
    ("Antigravity", "Antigravity", false),
    ("Codex", "Codex", false),
    ("Claude", "Claude", false),
    ("Grok", "Grok", false),
    ("Tencent", "腾讯", true),
    ("Alibaba", "阿里", true),
    ("Bilibili", "B站", true),
    ("Kimi", "Kimi", true),
];

#[derive(Clone, Default)]
struct SvcState {
    busy: bool,
    seq: u64,
    ms: Option<u64>,
    status: Option<u16>,
    region: Option<String>,
    err: Option<String>,
}

#[derive(Clone)]
struct IpReport {
    exit: String,
    direct: String,
    lan: String,
    ipv6: String,
    dns: String,
    proxy: String,
    risk: String,
}

#[derive(Default)]
pub(super) struct State {
    ip_busy: bool,
    ip_seq: u64,
    ip_report: Option<IpReport>,
    ip_err: Option<String>,
    svcs: [SvcState; 12],
    all_busy: bool,
    all_seq: u64,
    speed_busy: bool,
    speed_canceling: bool,
    speed_seq: u64,
    speed_cancel: Option<CancellationToken>,
    speed_prog: Option<SpeedProgress>,
    speed_res: Option<SpeedTestResult>,
    speed_err: Option<String>,
}

impl State {
    pub(super) fn new(_: &mut Window, _: &mut Context<MainView>) -> Self {
        Self::default()
    }
}

impl Drop for State {
    fn drop(&mut self) {
        if let Some(tok) = self.speed_cancel.take() {
            tok.cancel();
        }
    }
}

fn strip_creds(raw: &str) -> Option<String> {
    let mut u = url::Url::parse(raw).ok()?;
    let _ = u.set_username("");
    let _ = u.set_password(None);
    Some(u.into())
}

fn tr_err(e: &str) -> String {
    match e {
        "Timeout" => "超时",
        "Connection failed" => "连接失败",
        "Invalid proxy" | "Invalid proxy settings" => "代理配置无效",
        "Unknown service" => "未知服务",
        _ => "检测失败",
    }
    .into()
}

fn fmt_ip(v: &Value) -> String {
    let Some(ip) = v["ip"].as_str().filter(|s| !s.is_empty()) else {
        return "未检测到".into();
    };
    let mut loc = Vec::new();
    for k in ["country", "region", "city"] {
        if let Some(s) = v[k].as_str().filter(|s| !s.is_empty() && !loc.contains(s)) {
            loc.push(s);
        }
    }
    let mut parts = vec![ip.to_string()];
    if !loc.is_empty() {
        parts.push(loc.join(" "));
    }
    for k in ["isp", "asn"] {
        if let Some(s) = v[k].as_str().filter(|s| !s.is_empty()) {
            parts.push(s.to_string());
        }
    }
    if let Some(ms) = v["latency_ms"].as_u64() {
        parts.push(format!("{ms} ms"));
    }
    parts.join(" · ")
}

fn fmt_risk(v: &Value) -> String {
    let valid: Vec<&Value> = v["sources"]
        .as_array()
        .map(|a| a.iter().filter(|x| x.is_object()).collect())
        .unwrap_or_default();
    let total = valid.len();
    if total < 2 {
        return format!("有效来源不足（{total}/4，至少需 2 个来源才显示标记与评分）");
    }
    let defs = [
        ("proxy", "代理"),
        ("vpn", "VPN"),
        ("tor", "Tor"),
        ("dc", "机房"),
        ("abuse", "滥用"),
    ];
    let flags: Vec<String> = defs
        .into_iter()
        .filter_map(|(k, lbl)| {
            let n = valid
                .iter()
                .filter(|x| x[k].as_bool() == Some(true))
                .count();
            (n > 0).then(|| format!("{lbl}({n}/{total})"))
        })
        .collect();
    let scores: Vec<u64> = valid.iter().filter_map(|x| x["risk"].as_u64()).collect();
    let score_txt = if scores.is_empty() {
        "评分 暂无".into()
    } else {
        let avg = scores.iter().sum::<u64>() / u64::try_from(scores.len()).unwrap_or(1);
        let lvl = if avg <= 25 {
            "低"
        } else if avg <= 60 {
            "中"
        } else {
            "高"
        };
        format!("评分 {avg}/100（{lvl}）")
    };
    let flag_txt = if flags.is_empty() {
        "未命中风险标记".into()
    } else {
        flags.join(" / ")
    };
    let mut out = vec![format!("来源 {total}/4"), score_txt, flag_txt];
    if let Some(net) = valid
        .iter()
        .find_map(|x| x["network"].as_str().filter(|s| !s.is_empty()))
    {
        out.push(format!("类型 {net}"));
    }
    if let Some(reg) = valid
        .iter()
        .find_map(|x| x["registered"].as_str().filter(|s| !s.is_empty()))
    {
        out.push(format!("注册地 {reg}"));
    }
    out.join(" · ")
}

fn parse_report(v: &Value, mode: &str) -> IpReport {
    let dns = match v["dns"]["ip"].as_str() {
        Some(ip) => {
            let mut p = vec![ip.to_string()];
            for k in ["country", "isp"] {
                if let Some(s) = v["dns"][k].as_str().filter(|s| !s.is_empty()) {
                    p.push(s.to_string());
                }
            }
            p.join(" · ")
        }
        None => "未检测到".into(),
    };
    let mode_lbl = match mode {
        "direct" => "直连模式",
        "custom" => "自定义代理",
        _ => "系统代理",
    };
    let proxy = match v["proxy"]["address"].as_str() {
        Some(addr) => {
            let proto = v["proxy"]["protocol"].as_str().unwrap_or("proxy");
            let lat = v["proxy"]["ms"]
                .as_u64()
                .map_or_else(|| "不可达".into(), |ms| format!("{ms} ms"));
            format!("{mode_lbl} · {proto}://{addr} · {lat}")
        }
        None => format!("{mode_lbl} · 未启用代理"),
    };
    IpReport {
        exit: fmt_ip(&v["active"]),
        direct: fmt_ip(&v["direct"]),
        lan: v["lan"].as_str().unwrap_or("未检测到").into(),
        ipv6: v["ipv6"].as_str().unwrap_or("不支持 / 未检测到").into(),
        dns,
        proxy,
        risk: fmt_risk(v),
    }
}

fn apply_svc(slot: &mut SvcState, seq: u64, res: Result<Value, String>) {
    if slot.seq != seq {
        return;
    }
    slot.busy = false;
    match res {
        Ok(v) => {
            slot.ms = v["ms"].as_u64();
            slot.status = v["status"].as_u64().and_then(|n| u16::try_from(n).ok());
            slot.region = v["region"].as_str().map(ToString::to_string);
            slot.err = None;
        }
        Err(e) => {
            slot.ms = None;
            slot.status = None;
            slot.region = None;
            slot.err = Some(e);
        }
    }
}

fn svc_label(name: &str, s: &SvcState) -> String {
    if s.busy {
        return format!("{name} · 检测中");
    }
    if let Some(ms) = s.ms {
        let mut t = format!("{name} · {ms}ms");
        if let Some(reg) = &s.region {
            t.push_str(&format!(" · {reg}"));
        }
        if let Some(code) = s.status.filter(|&c| c >= 400) {
            t.push_str(&format!(" ({code})"));
        }
        return t;
    }
    match &s.err {
        Some(e) => format!("{name} · {e}"),
        None => format!("{name} · 待测"),
    }
}

fn fmt_bytes(b: u64) -> String {
    const MB: u64 = 1_048_576;
    const KB: u64 = 1024;
    if b >= MB {
        format!("{}.{:02} MB", b / MB, (b % MB) * 100 / MB)
    } else if b >= KB {
        format!("{}.{:01} KB", b / KB, (b % KB) * 10 / KB)
    } else {
        format!("{b} B")
    }
}

fn fmt_speed(bps: u64) -> String {
    format!("{}/s", fmt_bytes(bps))
}

fn fmt_secs(ms: u64) -> String {
    format!("{}.{:01} s", ms / 1000, (ms % 1000) / 100)
}

fn fmt_ms(v: Option<u64>) -> String {
    v.map_or_else(|| "--".into(), |ms| format!("{ms} ms"))
}

fn fmt_phase(p: &str) -> &str {
    match p {
        "latency" | "ping" => "延迟测量",
        "download" | "downloading" => "下载测速",
        "connecting" => "连接节点",
        other => other,
    }
}

fn kv_row(k: &str, v: &str, p: &Palette) -> Div {
    line()
        .child(
            div()
                .text_size(px(12.0))
                .text_color(rgb(p.muted))
                .child(format!("{k}：")),
        )
        .child(
            div()
                .font_family(MONO_FONT)
                .text_size(px(12.0))
                .text_color(rgb(p.fg))
                .child(v.to_string()),
        )
}

impl MainView {
    pub(super) fn live_network(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = Palette::of(self.dark);
        let mut ip_card = panel(&p).child(
            line()
                .justify_between()
                .child(
                    div()
                        .text_size(px(14.0))
                        .font_semibold()
                        .text_color(rgb(p.fg))
                        .child("网络环境与风险"),
                )
                .child(
                    btn(
                        "net-ip-run",
                        if self.net.ip_busy {
                            "检测中..."
                        } else {
                            "检测网络环境"
                        },
                        true,
                        self.dark,
                        cx,
                        |s, _, _| s.net_detect_ip(),
                    )
                    .icon(LucideIcon::Globe)
                    .loading(self.net.ip_busy),
                ),
        );
        if let Some(err) = &self.net.ip_err {
            ip_card = ip_card.child(Alert::error("net-ip-err", SharedString::from(err.clone())));
        }
        if let Some(r) = &self.net.ip_report {
            for (k, v) in [
                ("出口 IP", r.exit.as_str()),
                ("直连 IP", r.direct.as_str()),
                ("局域网 IP", r.lan.as_str()),
                ("IPv6 地址", r.ipv6.as_str()),
                ("DNS 出口", r.dns.as_str()),
                ("当前代理", r.proxy.as_str()),
                ("风险评估", r.risk.as_str()),
            ] {
                ip_card = ip_card.child(kv_row(k, v, &p));
            }
        } else {
            let hint = if self.net.ip_busy {
                "正在检测出口 IP、DNS 与风险情报..."
            } else {
                "尚未检测，点击按钮手动获取网络信息"
            };
            ip_card = ip_card.child(div().text_xs().text_color(rgb(p.muted)).child(hint));
        }

        let svc_btns: Vec<_> = SERVICES
            .iter()
            .enumerate()
            .map(|(i, (_, name, _))| {
                btn(
                    format!("net-svc-{i}"),
                    svc_label(name, &self.net.svcs[i]),
                    false,
                    self.dark,
                    cx,
                    move |s, _, _| s.net_test_one(i),
                )
            })
            .collect();
        let svc_card = panel(&p)
            .child(
                line()
                    .justify_between()
                    .child(
                        div()
                            .text_size(px(14.0))
                            .font_semibold()
                            .text_color(rgb(p.fg))
                            .child("服务连通性（点击单项可重测）"),
                    )
                    .child(
                        btn(
                            "net-svc-all",
                            if self.net.all_busy {
                                "检测中..."
                            } else {
                                "全部检测"
                            },
                            true,
                            self.dark,
                            cx,
                            |s, _, _| s.net_test_all(),
                        )
                        .icon(LucideIcon::Wifi)
                        .loading(self.net.all_busy),
                    ),
            )
            .child(line().children(svc_btns))
            .child(
                div()
                    .text_xs()
                    .text_color(rgb(p.muted))
                    .child("海外服务遵循代理策略，国内服务（腾讯/阿里/B站/Kimi）固定直连"),
            );

        let speed_btn = if self.net.speed_busy {
            btn(
                "net-speed-cancel",
                if self.net.speed_canceling {
                    "取消中..."
                } else {
                    "取消测速"
                },
                true,
                self.dark,
                cx,
                |s, _, _| s.net_cancel_speed(),
            )
            .icon(LucideIcon::X)
            .loading(self.net.speed_canceling)
        } else {
            btn(
                "net-speed-start",
                "开始测速",
                true,
                self.dark,
                cx,
                |s, _, _| s.net_start_speed(),
            )
            .icon(LucideIcon::Gauge)
        };
        let mut speed_card = panel(&p).child(
            line()
                .justify_between()
                .child(
                    div()
                        .text_size(px(14.0))
                        .font_semibold()
                        .text_color(rgb(p.fg))
                        .child("下载带宽测速"),
                )
                .child(speed_btn),
        );
        if self.net.speed_busy {
            if let Some(pr) = &self.net.speed_prog {
                speed_card = speed_card
                    .child(kv_row(
                        "进度",
                        &format!(
                            "{} · 节点 {} · 耗时 {}",
                            fmt_phase(&pr.phase),
                            pr.server,
                            fmt_secs(pr.elapsed_ms)
                        ),
                        &p,
                    ))
                    .child(kv_row(
                        "速率",
                        &format!(
                            "实时 {} · 平均 {} · 峰值 {}",
                            fmt_speed(pr.current_bps),
                            fmt_speed(pr.avg_bps),
                            fmt_speed(pr.peak_bps)
                        ),
                        &p,
                    ))
                    .child(kv_row(
                        "质量",
                        &format!(
                            "流量 {} · 延迟 {} · 抖动 {}",
                            fmt_bytes(pr.bytes),
                            fmt_ms(pr.latency_ms),
                            fmt_ms(pr.jitter_ms)
                        ),
                        &p,
                    ));
            } else {
                speed_card = speed_card.child(
                    div()
                        .text_xs()
                        .text_color(rgb(p.muted))
                        .child("正在连接测速节点..."),
                );
            }
        } else {
            if let Some(err) = &self.net.speed_err {
                speed_card = speed_card.child(
                    div()
                        .text_xs()
                        .text_color(rgb(p.active_bar))
                        .child(err.clone()),
                );
            }
            if let Some(r) = &self.net.speed_res {
                let st = if r.canceled { "已取消" } else { "已完成" };
                speed_card = speed_card
                    .child(kv_row(
                        "结果",
                        &format!("{st} · 节点 {} · 耗时 {}", r.server, fmt_secs(r.elapsed_ms)),
                        &p,
                    ))
                    .child(kv_row(
                        "速率",
                        &format!(
                            "平均 {} · 峰值 {} · 流量 {}",
                            fmt_speed(r.avg_bps),
                            fmt_speed(r.peak_bps),
                            fmt_bytes(r.bytes)
                        ),
                        &p,
                    ))
                    .child(kv_row(
                        "质量",
                        &format!(
                            "延迟 {} · 抖动 {}",
                            fmt_ms(r.latency_ms),
                            fmt_ms(r.jitter_ms)
                        ),
                        &p,
                    ));
            } else if self.net.speed_err.is_none() {
                speed_card = speed_card.child(
                    div()
                        .text_xs()
                        .text_color(rgb(p.muted))
                        .child("点击“开始测速”执行多线程下载测速，可随时取消"),
                );
            }
        }

        let body = div()
            .flex()
            .flex_col()
            .gap_3()
            .child(ip_card)
            .child(svc_card)
            .child(speed_card);
        live_page(
            "网络诊断",
            "按需手动检测出口环境、节点延迟与下载带宽，不自动发起网络请求",
            body,
            &p,
        )
    }

    fn net_detect_ip(&mut self) {
        if self.net.ip_busy {
            self.notice = "网络环境检测中，请稍候".into();
            return;
        }
        self.net.ip_seq += 1;
        let seq = self.net.ip_seq;
        self.net.ip_busy = true;
        self.net.ip_err = None;
        let queued = self.job(move |engine, ui| async move {
            let raw_mode = engine
                .get_setting("proxy_mode")
                .await
                .ok()
                .flatten()
                .map(|s| s.trim().to_ascii_lowercase())
                .filter(|s| !s.is_empty());
            let raw_proxy = engine
                .get_setting("proxy")
                .await
                .ok()
                .flatten()
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty());
            let mode = match raw_mode.as_deref() {
                Some("direct") => "direct",
                Some("system") => "system",
                Some("custom") => "custom",
                _ => {
                    if raw_proxy.is_some() {
                        "custom"
                    } else {
                        "system"
                    }
                }
            };
            let res = match engine.effective_proxy().await {
                Ok(eff) => {
                    let display = match mode {
                        "direct" => None,
                        "system" => dl_net::detect_system_proxy(),
                        "custom" => raw_proxy,
                        _ => None,
                    }
                    .as_deref()
                    .and_then(strip_creds);
                    dl_net::diagnostics::report(eff.as_deref(), display.as_deref())
                        .await
                        .map(|v| parse_report(&v, mode))
                        .map_err(|e| tr_err(&e))
                }
                Err(_) => Err("读取代理配置失败".into()),
            };
            ui.post(move |s, _, _| {
                if s.net.ip_seq != seq {
                    return;
                }
                s.net.ip_busy = false;
                match res {
                    Ok(r) => {
                        s.net.ip_report = Some(r);
                        s.net.ip_err = None;
                    }
                    Err(e) => s.net.ip_err = Some(e),
                }
            });
        });
        if !queued {
            self.net.ip_busy = false;
            self.notice = "后台任务繁忙，请稍后重试".into();
        }
    }

    fn net_test_one(&mut self, idx: usize) {
        let Some(&(id, name, _)) = SERVICES.get(idx) else {
            return;
        };
        if self.net.svcs[idx].busy {
            self.notice = format!("{name} 正在检测中");
            return;
        }
        self.net.svcs[idx].seq += 1;
        let seq = self.net.svcs[idx].seq;
        self.net.svcs[idx].busy = true;
        self.net.svcs[idx].err = None;
        let queued = self.job(move |engine, ui| async move {
            let res = match engine.effective_proxy().await {
                Ok(p) => dl_net::diagnostics::service(id, p.as_deref())
                    .await
                    .map_err(|e| tr_err(&e)),
                Err(_) => Err("读取代理配置失败".into()),
            };
            ui.post(move |s, _, _| apply_svc(&mut s.net.svcs[idx], seq, res));
        });
        if !queued {
            self.net.svcs[idx].busy = false;
            self.notice = "后台任务繁忙，请稍后重试".into();
        }
    }

    fn net_test_all(&mut self) {
        if self.net.all_busy {
            self.notice = "全部节点检测中，请稍候".into();
            return;
        }
        self.net.all_seq += 1;
        let aseq = self.net.all_seq;
        self.net.all_busy = true;
        let mut seqs = [0u64; 12];
        let mut prev = [false; 12];
        for (i, slot) in self.net.svcs.iter_mut().enumerate() {
            prev[i] = slot.busy;
            slot.seq += 1;
            seqs[i] = slot.seq;
            slot.busy = true;
            slot.err = None;
        }
        let queued = self.job(move |engine, ui| async move {
            let Ok(proxy) = engine.effective_proxy().await else {
                ui.post(move |s, _, _| {
                    for (i, &seq) in seqs.iter().enumerate() {
                        apply_svc(&mut s.net.svcs[i], seq, Err("读取代理配置失败".into()));
                    }
                    if s.net.all_seq == aseq {
                        s.net.all_busy = false;
                    }
                });
                return;
            };
            let mut set = JoinSet::new();
            for (i, &(id, _, _)) in SERVICES.iter().enumerate() {
                let p = proxy.clone();
                let seq = seqs[i];
                set.spawn(async move {
                    (
                        i,
                        seq,
                        dl_net::diagnostics::service(id, p.as_deref())
                            .await
                            .map_err(|e| tr_err(&e)),
                    )
                });
            }
            while let Some(joined) = set.join_next().await {
                if let Ok((i, seq, res)) = joined {
                    ui.post(move |s, _, _| apply_svc(&mut s.net.svcs[i], seq, res));
                }
            }
            ui.post(move |s, _, _| {
                for (i, &seq) in seqs.iter().enumerate() {
                    if s.net.svcs[i].seq == seq && s.net.svcs[i].busy {
                        s.net.svcs[i].busy = false;
                    }
                }
                if s.net.all_seq == aseq {
                    s.net.all_busy = false;
                }
            });
        });
        if !queued {
            self.net.all_busy = false;
            for (i, slot) in self.net.svcs.iter_mut().enumerate() {
                if slot.seq == seqs[i] {
                    slot.busy = prev[i];
                }
            }
            self.notice = "后台任务繁忙，请稍后重试".into();
        }
    }

    fn net_start_speed(&mut self) {
        if self.net.speed_busy {
            self.notice = "测速正在进行中".into();
            return;
        }
        self.net.speed_seq += 1;
        let seq = self.net.speed_seq;
        let tok = CancellationToken::new();
        self.net.speed_busy = true;
        self.net.speed_canceling = false;
        self.net.speed_cancel = Some(tok.clone());
        self.net.speed_prog = None;
        self.net.speed_err = None;
        let queued = self.job(move |engine, ui| async move {
            let Ok(proxy) = engine.effective_proxy().await else {
                ui.post(move |s, _, _| {
                    if s.net.speed_seq == seq {
                        s.net.speed_busy = false;
                        s.net.speed_canceling = false;
                        s.net.speed_cancel = None;
                        s.net.speed_err = Some("读取代理配置失败".into());
                    }
                });
                return;
            };
            let ui_cb = ui.clone();
            let res = dl_net::diag::run_speed_test(proxy.as_deref(), "auto", tok, move |pr| {
                ui_cb.post(move |s, _, _| {
                    if s.net.speed_seq == seq && s.net.speed_busy {
                        s.net.speed_prog = Some(pr);
                    }
                });
            })
            .await
            .map_err(|_| "测速失败，请检查网络或代理设置".to_string());
            ui.post(move |s, _, _| {
                if s.net.speed_seq != seq {
                    return;
                }
                let canceling = s.net.speed_canceling;
                s.net.speed_busy = false;
                s.net.speed_canceling = false;
                s.net.speed_cancel = None;
                s.net.speed_prog = None;
                match res {
                    Ok(r) => {
                        s.net.speed_res = Some(r);
                        s.net.speed_err = None;
                    }
                    Err(e) => {
                        s.net.speed_err = Some(if canceling {
                            "测速已取消".into()
                        } else {
                            e
                        })
                    }
                }
            });
        });
        if !queued {
            self.net.speed_busy = false;
            self.net.speed_cancel = None;
            self.notice = "后台任务繁忙，请稍后重试".into();
        }
    }

    fn net_cancel_speed(&mut self) {
        if let Some(tok) = self.net.speed_cancel.take() {
            tok.cancel();
            self.net.speed_canceling = true;
            self.notice = "正在取消测速...".into();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{fmt_risk, strip_creds};
    use serde_json::json;

    #[test]
    fn strip_creds_removes_user_and_password() {
        assert_eq!(
            strip_creds("http://alice:secret@127.0.0.1:7890").as_deref(),
            Some("http://127.0.0.1:7890/")
        );
        assert!(strip_creds("not a url").is_none());
    }

    #[test]
    fn fmt_risk_requires_two_sources_and_summarizes_flags() {
        let single = json!({ "sources": [{ "vpn": true, "risk": 80 }] });
        assert!(fmt_risk(&single).contains("有效来源不足（1/4"));

        let multi = json!({
            "sources": [
                { "vpn": true, "dc": true, "risk": 40, "network": "hosting" },
                { "vpn": false, "dc": true, "risk": 60, "registered": "US" }
            ]
        });
        let out = fmt_risk(&multi);
        assert!(out.contains("来源 2/4"));
        assert!(out.contains("评分 50/100（中）"));
        assert!(out.contains("VPN(1/2)"));
        assert!(out.contains("机房(2/2)"));
        assert!(out.contains("类型 hosting"));
        assert!(out.contains("注册地 US"));
    }
}
