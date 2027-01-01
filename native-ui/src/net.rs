use super::*;
use dl_engine::site_adapt::MirrorLatency;
use dl_net::diag::{SpeedProgress, SpeedTestResult};
use serde_json::Value;
use std::collections::VecDeque;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::time::{Duration, Instant};
use tokio::task::JoinSet;
use tokio_util::sync::CancellationToken;

const MAX_SPEED_SAMPLES: usize = 40;
const SPEED_MAX_BYTES: u64 = 64 * 1024 * 1024;
const SPEED_WORKERS: usize = 4;

#[derive(Clone, Debug)]
struct SpeedTarget {
    label: &'static str,
    ping_url: String,
    ping_head: bool,
    download_url: String,
}

impl SpeedTarget {
    fn static_node(
        label: &'static str,
        ping_url: &'static str,
        ping_head: bool,
        download_url: &'static str,
    ) -> Self {
        Self {
            label,
            ping_url: ping_url.to_string(),
            ping_head,
            download_url: download_url.to_string(),
        }
    }
}

struct AliveWorkerGuard(Arc<AtomicUsize>);

impl Drop for AliveWorkerGuard {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::Release);
    }
}

fn speed_targets_for_server(server_id: &str) -> Vec<SpeedTarget> {
    let cf = || {
        SpeedTarget::static_node(
            "Cloudflare Global",
            "https://speed.cloudflare.com/__down?bytes=0",
            false,
            "https://speed.cloudflare.com/__down?bytes=26214400",
        )
    };
    let google = || {
        SpeedTarget::static_node(
            "Google CDN",
            "https://dl.google.com/chrome/install/GoogleChromeStandaloneEnterprise64.msi",
            true,
            "https://dl.google.com/chrome/install/GoogleChromeStandaloneEnterprise64.msi",
        )
    };
    let aliyun = || {
        SpeedTarget::static_node(
            "阿里云镜像",
            "https://mirrors.aliyun.com/ubuntu/ls-lR.gz",
            true,
            "https://mirrors.aliyun.com/ubuntu/ls-lR.gz",
        )
    };
    let tencent = || {
        SpeedTarget::static_node(
            "腾讯云镜像",
            "https://mirrors.cloud.tencent.com/ubuntu/ls-lR.gz",
            true,
            "https://mirrors.cloud.tencent.com/ubuntu/ls-lR.gz",
        )
    };
    let cachefly = || {
        SpeedTarget::static_node(
            "CacheFly CDN",
            "https://cachefly.cachefly.net/10mb.test",
            true,
            "https://cachefly.cachefly.net/10mb.test",
        )
    };
    match server_id {
        "cloudflare" => vec![cf()],
        "google" => vec![google()],
        "cn" => vec![aliyun(), tencent()],
        "cachefly" => vec![cachefly()],
        _ => vec![cf(), google(), aliyun(), tencent(), cachefly()],
    }
}

fn compute_rtt_stats(samples: &[u64]) -> (Option<u64>, Option<u64>) {
    if samples.is_empty() {
        return (None, None);
    }
    let avg = samples.iter().sum::<u64>() / samples.len() as u64;
    if samples.len() < 2 {
        return (Some(avg), None);
    }
    let diffs: u64 = samples.windows(2).map(|w| w[0].abs_diff(w[1])).sum();
    let jitter = diffs / (samples.len() - 1) as u64;
    (Some(avg), Some(jitter))
}

async fn probe_one_rtt(
    client: &reqwest::Client,
    target: &SpeedTarget,
    timeout: Duration,
    cancel: &CancellationToken,
) -> Option<u64> {
    if cancel.is_cancelled() {
        return None;
    }
    let t0 = Instant::now();
    let fut = async {
        let req = if target.ping_head {
            client.head(&target.ping_url)
        } else {
            client.get(&target.ping_url)
        };
        let resp = req.send().await?;
        let ok = resp.status().is_success();
        if ok && !target.ping_head {
            let _ = resp.bytes().await;
        }
        Ok::<bool, reqwest::Error>(ok)
    };
    let ok = tokio::select! {
        _ = cancel.cancelled() => return None,
        r = tokio::time::timeout(timeout, fut) => matches!(r, Ok(Ok(true))),
    };
    ok.then(|| t0.elapsed().as_millis() as u64)
}

async fn measure_target_download(
    worker_client: &reqwest::Client,
    target: &SpeedTarget,
    latency_ms: Option<u64>,
    jitter_ms: Option<u64>,
    duration: Duration,
    cancel: &CancellationToken,
    on_progress: &Arc<dyn Fn(SpeedProgress) + Send + Sync>,
) -> SpeedTestResult {
    let bytes_counter = Arc::new(AtomicU64::new(0));
    let worker_cancel = cancel.child_token();
    let alive_workers = Arc::new(AtomicUsize::new(SPEED_WORKERS));
    let mut join = JoinSet::new();

    for _ in 0..SPEED_WORKERS {
        let cl = worker_client.clone();
        let url = target.download_url.clone();
        let counter = bytes_counter.clone();
        let tok = worker_cancel.clone();
        let alive = alive_workers.clone();
        join.spawn(async move {
            let _guard = AliveWorkerGuard(alive);
            loop {
                if tok.is_cancelled() || counter.load(Ordering::Relaxed) >= SPEED_MAX_BYTES {
                    break;
                }
                let resp = tokio::select! {
                    _ = tok.cancelled() => break,
                    r = dl_net::identity_headers(cl.get(&url)).send() => match r {
                        Ok(resp) if resp.status().is_success() => resp,
                        _ => break,
                    }
                };
                let mut resp = resp;
                loop {
                    let chunk = tokio::select! {
                        _ = tok.cancelled() => break,
                        c = resp.chunk() => match c {
                            Ok(Some(b)) => b,
                            _ => break,
                        }
                    };
                    let total = counter.fetch_add(chunk.len() as u64, Ordering::Relaxed)
                        + chunk.len() as u64;
                    if total >= SPEED_MAX_BYTES {
                        tok.cancel();
                        break;
                    }
                }
            }
        });
    }

    let start = Instant::now();
    let mut last_tick = start;
    let mut last_bytes = 0u64;
    let mut peak_bps = 0u64;
    let mut ticker = tokio::time::interval(Duration::from_millis(250));
    ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    let deadline = tokio::time::sleep(duration);
    tokio::pin!(deadline);

    loop {
        tokio::select! {
            _ = cancel.cancelled() => break,
            _ = &mut deadline => break,
            _ = ticker.tick() => {
                let now = Instant::now();
                let cur_bytes = bytes_counter.load(Ordering::Relaxed);
                let dt = now.duration_since(last_tick).as_secs_f64();
                let elapsed = now.duration_since(start);
                let current_bps = if dt > 0.05 {
                    ((cur_bytes.saturating_sub(last_bytes)) as f64 / dt) as u64
                } else {
                    0
                };
                let elapsed_secs = elapsed.as_secs_f64().max(0.05);
                let avg_bps = (cur_bytes as f64 / elapsed_secs) as u64;
                if current_bps > peak_bps {
                    peak_bps = current_bps;
                }
                last_tick = now;
                last_bytes = cur_bytes;

                if cur_bytes > 0 || alive_workers.load(Ordering::Acquire) > 0 {
                    on_progress(SpeedProgress {
                        phase: "download".into(),
                        elapsed_ms: elapsed.as_millis() as u64,
                        bytes: cur_bytes,
                        current_bps,
                        avg_bps,
                        peak_bps,
                        latency_ms,
                        jitter_ms,
                        server: target.label.into(),
                    });
                }

                if worker_cancel.is_cancelled() || alive_workers.load(Ordering::Acquire) == 0 {
                    break;
                }
            }
        }
    }

    worker_cancel.cancel();
    while join.join_next().await.is_some() {}

    let elapsed_ms = start.elapsed().as_millis().max(1) as u64;
    let total_bytes = bytes_counter.load(Ordering::Relaxed);
    let avg_bps = total_bytes.saturating_mul(1000) / elapsed_ms;
    peak_bps = peak_bps.max(avg_bps);
    SpeedTestResult {
        server: target.label.into(),
        latency_ms,
        jitter_ms,
        avg_bps,
        peak_bps,
        bytes: total_bytes,
        elapsed_ms,
        canceled: cancel.is_cancelled(),
    }
}

async fn run_speed_test_targets(
    proxy: Option<&str>,
    targets: Vec<SpeedTarget>,
    duration: Duration,
    cancel: CancellationToken,
    on_progress: impl Fn(SpeedProgress) + Send + Sync + 'static,
) -> Result<SpeedTestResult, String> {
    if targets.is_empty() {
        return Err("未配置可用测速节点".into());
    }
    let progress: Arc<dyn Fn(SpeedProgress) + Send + Sync> = Arc::new(on_progress);
    let initial_label = targets[0].label;
    progress(SpeedProgress {
        phase: "ping".into(),
        elapsed_ms: 0,
        bytes: 0,
        current_bps: 0,
        avg_bps: 0,
        peak_bps: 0,
        latency_ms: None,
        jitter_ms: None,
        server: initial_label.into(),
    });

    let ping_client =
        dl_net::build_client(proxy).map_err(|_| "代理配置无效，请检查代理设置".to_string())?;
    let worker_client = dl_net::build_pooled_worker_client(proxy, SPEED_WORKERS)
        .map_err(|_| "代理配置无效，请检查代理设置".to_string())?;

    let mut ordered: Vec<(usize, Option<u64>, Option<u64>)> = Vec::with_capacity(targets.len());
    if targets.len() > 1 {
        let mut probes = JoinSet::new();
        for (idx, tgt) in targets.iter().cloned().enumerate() {
            let cl = ping_client.clone();
            let tok = cancel.clone();
            probes.spawn(async move {
                let rtt = probe_one_rtt(&cl, &tgt, Duration::from_secs(3), &tok).await;
                (idx, rtt)
            });
        }
        let mut hits: Vec<(usize, u64)> = Vec::new();
        while let Some(joined) = probes.join_next().await {
            if let Ok((idx, Some(rtt))) = joined {
                hits.push((idx, rtt));
            }
        }
        if cancel.is_cancelled() {
            return Ok(SpeedTestResult {
                server: initial_label.into(),
                latency_ms: None,
                jitter_ms: None,
                avg_bps: 0,
                peak_bps: 0,
                bytes: 0,
                elapsed_ms: 0,
                canceled: true,
            });
        }
        hits.sort_by_key(|&(idx, rtt)| (rtt, idx));
        if !hits.is_empty() {
            let (top_idx, top_rtt) = hits[0];
            let mut samples = vec![top_rtt];
            for _ in 0..2 {
                if let Some(rtt) = probe_one_rtt(
                    &ping_client,
                    &targets[top_idx],
                    Duration::from_millis(2500),
                    &cancel,
                )
                .await
                {
                    samples.push(rtt);
                }
            }
            let (lat, jit) = compute_rtt_stats(&samples);
            ordered.push((top_idx, lat, jit));
            for (idx, rtt) in hits.into_iter().skip(1) {
                ordered.push((idx, Some(rtt), None));
            }
        } else {
            for idx in 0..targets.len() {
                ordered.push((idx, None, None));
            }
        }
    } else {
        let mut samples = Vec::with_capacity(3);
        for _ in 0..3 {
            if let Some(rtt) = probe_one_rtt(
                &ping_client,
                &targets[0],
                Duration::from_millis(2500),
                &cancel,
            )
            .await
            {
                samples.push(rtt);
            }
        }
        let (lat, jit) = compute_rtt_stats(&samples);
        ordered.push((0, lat, jit));
    }

    for (idx, lat, jit) in ordered {
        if cancel.is_cancelled() {
            return Ok(SpeedTestResult {
                server: targets[idx].label.into(),
                latency_ms: lat,
                jitter_ms: jit,
                avg_bps: 0,
                peak_bps: 0,
                bytes: 0,
                elapsed_ms: 0,
                canceled: true,
            });
        }
        let tgt = &targets[idx];
        progress(SpeedProgress {
            phase: "download".into(),
            elapsed_ms: 0,
            bytes: 0,
            current_bps: 0,
            avg_bps: 0,
            peak_bps: 0,
            latency_ms: lat,
            jitter_ms: jit,
            server: tgt.label.into(),
        });
        let result =
            measure_target_download(&worker_client, tgt, lat, jit, duration, &cancel, &progress)
                .await;
        if result.canceled || result.bytes > 0 {
            progress(SpeedProgress {
                phase: "done".into(),
                elapsed_ms: result.elapsed_ms,
                bytes: result.bytes,
                current_bps: result.avg_bps,
                avg_bps: result.avg_bps,
                peak_bps: result.peak_bps,
                latency_ms: result.latency_ms,
                jitter_ms: result.jitter_ms,
                server: result.server.clone(),
            });
            return Ok(result);
        }
    }

    if targets.len() == 1 {
        Err(format!(
            "{} 节点不可达（可能被代理规则拦截），建议切换“自动优选”或“国内镜像”",
            targets[0].label
        ))
    } else {
        Err("所有测速节点均不可达，请检查网络连接或代理配置".to_string())
    }
}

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
    pub(super) speed_server: &'static str,
    pub(super) speed_busy: bool,
    pub(super) speed_canceling: bool,
    speed_seq: u64,
    speed_cancel: Option<CancellationToken>,
    pub(super) speed_prog: Option<SpeedProgress>,
    pub(super) speed_res: Option<SpeedTestResult>,
    pub(super) speed_err: Option<String>,
    pub(super) speed_samples: VecDeque<u64>,
    mirror_busy: bool,
    mirror_seq: u64,
    mirrors: Vec<MirrorLatency>,
    mirror_checked: bool,
}

impl State {
    pub(super) fn new(_: &mut Window, _: &mut Context<MainView>) -> Self {
        let mut s = Self::default();
        s.speed_server = "auto";
        s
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

fn sort_mirror_latencies(mut items: Vec<MirrorLatency>) -> Vec<MirrorLatency> {
    items.sort_by_key(|m| (m.latency_ms.is_none(), m.latency_ms.unwrap_or(u64::MAX)));
    items
}

fn net_desc_list(rows: &[(&str, String)]) -> DescriptionList {
    let mut dl = DescriptionList::horizontal()
        .bordered(false)
        .columns(1)
        .label_width(px(88.0))
        .small();
    for (k, v) in rows {
        dl = dl.child(
            DescriptionItem::new(k.to_string()).value(
                div()
                    .font_family(MONO_FONT)
                    .text_size(px(12.0))
                    .child(v.clone())
                    .into_any_element(),
            ),
        );
    }
    dl
}

impl MainView {
    pub(super) fn live_network(&self, cx: &mut Context<Self>) -> AnyElement {
        let fg = cx.theme().foreground;
        let muted = cx.theme().muted_foreground;
        let primary = cx.theme().primary;
        let mut ip_card = panel(cx).child(
            line()
                .justify_between()
                .child(
                    Label::new("网络环境与风险")
                        .text_size(px(14.0))
                        .font_semibold()
                        .text_color(fg),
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
            ip_card = ip_card.child(net_desc_list(&[
                ("出口 IP", r.exit.clone()),
                ("直连 IP", r.direct.clone()),
                ("局域网 IP", r.lan.clone()),
                ("IPv6 地址", r.ipv6.clone()),
                ("DNS 出口", r.dns.clone()),
                ("当前代理", r.proxy.clone()),
                ("风险评估", r.risk.clone()),
            ]));
        } else {
            let hint = if self.net.ip_busy {
                "正在检测出口 IP、DNS 与风险情报..."
            } else {
                "尚未检测，点击按钮手动获取网络信息"
            };
            ip_card = ip_card.child(Label::new(hint).text_xs().text_color(muted));
        }

        let svc_btns: Vec<_> = SERVICES
            .iter()
            .enumerate()
            .map(|(i, (_, name, _))| {
                btn(
                    format!("net-svc-{i}"),
                    svc_label(name, &self.net.svcs[i]),
                    false,
                    cx,
                    move |s, _, _| s.net_test_one(i),
                )
            })
            .collect();
        let svc_card = panel(cx)
            .child(
                line()
                    .justify_between()
                    .child(
                        Label::new("服务连通性（点击单项可重测）")
                            .text_size(px(14.0))
                            .font_semibold()
                            .text_color(fg),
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
                            cx,
                            |s, _, _| s.net_test_all(),
                        )
                        .icon(LucideIcon::Wifi)
                        .loading(self.net.all_busy),
                    ),
            )
            .child(line().children(svc_btns))
            .child(
                Label::new("海外服务遵循代理策略，国内服务（腾讯/阿里/B站/Kimi）固定直连")
                    .text_xs()
                    .text_color(muted),
            );

        let speed_actions = if self.net.speed_busy {
            line()
                .child(
                    btn(
                        "net-speed-cancel",
                        if self.net.speed_canceling {
                            "取消中..."
                        } else {
                            "取消测速"
                        },
                        false,
                        cx,
                        |s, _, cx| s.net_cancel_speed(cx),
                    )
                    .danger()
                    .icon(LucideIcon::CircleStop)
                    .loading(self.net.speed_canceling),
                )
                .child(
                    btn(
                        "net-speed-open",
                        "查看测速窗口",
                        true,
                        cx,
                        |s, _, cx| s.open_speed_test_popup(cx),
                    )
                    .icon(LucideIcon::ExternalLink),
                )
        } else {
            line().child(
                btn(
                    "net-speed-open",
                    "打开测速窗口",
                    true,
                    cx,
                    |s, _, cx| s.open_speed_test_popup(cx),
                )
                .icon(LucideIcon::Gauge),
            )
        };
        let mut speed_card = panel(cx).child(
            line()
                .justify_between()
                .child(
                    Label::new("下载带宽测速")
                        .text_size(px(14.0))
                        .font_semibold()
                        .text_color(fg),
                )
                .child(speed_actions),
        );
        if self.net.speed_busy {
            if let Some(pr) = &self.net.speed_prog {
                speed_card = speed_card.child(net_desc_list(&[
                    (
                        "进度",
                        format!(
                            "{} · 节点 {} · 耗时 {}",
                            fmt_phase(&pr.phase),
                            pr.server,
                            fmt_secs(pr.elapsed_ms)
                        ),
                    ),
                    (
                        "速率",
                        format!(
                            "实时 {} · 平均 {} · 峰值 {}",
                            fmt_speed(pr.current_bps),
                            fmt_speed(pr.avg_bps),
                            fmt_speed(pr.peak_bps)
                        ),
                    ),
                    (
                        "质量",
                        format!(
                            "流量 {} · 延迟 {} · 抖动 {}",
                            fmt_bytes(pr.bytes),
                            fmt_ms(pr.latency_ms),
                            fmt_ms(pr.jitter_ms)
                        ),
                    ),
                ]));
            } else {
                speed_card = speed_card.child(
                    Label::new("正在连接测速节点...")
                        .text_xs()
                        .text_color(muted),
                );
            }
        } else {
            if let Some(err) = &self.net.speed_err {
                speed_card =
                    speed_card.child(Label::new(err.clone()).text_xs().text_color(primary));
            }
            if let Some(r) = &self.net.speed_res {
                let st = if r.canceled { "已取消" } else { "已完成" };
                speed_card = speed_card.child(net_desc_list(&[
                    (
                        "结果",
                        format!("{st} · 节点 {} · 耗时 {}", r.server, fmt_secs(r.elapsed_ms)),
                    ),
                    (
                        "速率",
                        format!(
                            "平均 {} · 峰值 {} · 流量 {}",
                            fmt_speed(r.avg_bps),
                            fmt_speed(r.peak_bps),
                            fmt_bytes(r.bytes)
                        ),
                    ),
                    (
                        "质量",
                        format!(
                            "延迟 {} · 抖动 {}",
                            fmt_ms(r.latency_ms),
                            fmt_ms(r.jitter_ms)
                        ),
                    ),
                ]));
            } else if self.net.speed_err.is_none() {
                speed_card = speed_card.child(
                    Label::new("在独立测速窗口中选择节点、查看实时带宽曲线并按需开始或取消")
                        .text_xs()
                        .text_color(muted),
                );
            }
        }

        let mut mirror_card = panel(cx).child(
            line()
                .justify_between()
                .child(
                    Label::new("站点加速镜像测速（GitHub / Hugging Face）")
                        .text_size(px(14.0))
                        .font_semibold()
                        .text_color(fg),
                )
                .child(
                    btn(
                        "net-mirror-probe",
                        if self.net.mirror_busy {
                            "检测中..."
                        } else {
                            "检测镜像延迟"
                        },
                        true,
                        cx,
                        |s, _, _| s.net_probe_mirrors(),
                    )
                    .icon(LucideIcon::Zap)
                    .loading(self.net.mirror_busy),
                ),
        );
        if self.net.mirrors.is_empty() {
            let hint = if self.net.mirror_busy {
                "正在并发测量各镜像节点延迟..."
            } else if self.net.mirror_checked {
                "未返回镜像测速结果，请稍后重试"
            } else {
                "按需点击“检测镜像延迟”并发测试 GitHub 与 Hugging Face 镜像节点"
            };
            mirror_card = mirror_card.child(Label::new(hint).text_xs().text_color(muted));
        } else {
            let border = cx.theme().border;
            for (i, m) in self.net.mirrors.iter().enumerate() {
                let (label, color) = match m.latency_ms {
                    Some(ms) if ms < 300 => (format!("{ms} ms"), ColorName::Green),
                    Some(ms) if ms < 800 => (format!("{ms} ms"), ColorName::Amber),
                    Some(ms) => (format!("{ms} ms"), ColorName::Red),
                    None => ("不可达".to_string(), ColorName::Red),
                };
                let mut row = div().flex().items_center().justify_between().gap_2().py_1();
                if i > 0 {
                    row = row.border_t_1().border_color(border);
                }
                mirror_card = mirror_card.child(
                    row.child(
                        line()
                            .child(Tag::secondary().xsmall().child(m.group.clone()))
                            .child(
                                div()
                                    .font_family(MONO_FONT)
                                    .text_xs()
                                    .text_color(fg)
                                    .truncate()
                                    .child(m.site.clone()),
                            ),
                    )
                    .child(Tag::color(color).small().child(label)),
                );
            }
        }

        let body = div()
            .flex()
            .flex_col()
            .gap(px(16.0))
            .child(ip_card)
            .child(svc_card)
            .child(speed_card)
            .child(mirror_card);
        live_page(
            "网络诊断",
            "按需手动检测出口环境、节点延迟与下载带宽，不自动发起网络请求",
            body,
            cx,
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

    pub(super) fn net_start_speed(&mut self, server: &'static str, cx: &mut Context<Self>) {
        if self.net.speed_busy {
            self.notice = "测速正在进行中".into();
            return;
        }
        self.net.speed_seq += 1;
        let seq = self.net.speed_seq;
        let tok = CancellationToken::new();
        self.net.speed_server = server;
        self.net.speed_busy = true;
        self.net.speed_canceling = false;
        self.net.speed_cancel = Some(tok.clone());
        self.net.speed_prog = None;
        self.net.speed_res = None;
        self.net.speed_err = None;
        self.net.speed_samples.clear();
        self.sync_speed_popup(cx);
        let queued = self.job(move |engine, ui| async move {
            let Ok(proxy) = engine.effective_proxy().await else {
                ui.post(move |s, _, cx| {
                    if s.net.speed_seq == seq {
                        s.net.speed_busy = false;
                        s.net.speed_canceling = false;
                        s.net.speed_cancel = None;
                        s.net.speed_err = Some("读取代理配置失败".into());
                        s.sync_speed_popup(cx);
                    }
                });
                return;
            };
            let ui_cb = ui.clone();
            let targets = speed_targets_for_server(server);
            let res = run_speed_test_targets(
                proxy.as_deref(),
                targets,
                Duration::from_secs(8),
                tok,
                move |pr| {
                    ui_cb.post(move |s, _, cx| {
                        if s.net.speed_seq == seq && s.net.speed_busy {
                            if (pr.phase == "download" || pr.phase == "downloading")
                                && (pr.elapsed_ms > 0 || pr.bytes > 0)
                            {
                                if s.net.speed_samples.len() >= MAX_SPEED_SAMPLES {
                                    s.net.speed_samples.pop_front();
                                }
                                s.net.speed_samples.push_back(pr.current_bps);
                            }
                            s.net.speed_prog = Some(pr);
                            s.sync_speed_popup(cx);
                        }
                    });
                },
            )
            .await;
            ui.post(move |s, _, cx| {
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
                s.sync_speed_popup(cx);
            });
        });
        if !queued {
            self.net.speed_busy = false;
            self.net.speed_cancel = None;
            self.net.speed_err = Some("后台下载服务未就绪（请关闭已打开的旧窗口后重试）".into());
            self.notice = "后台任务繁忙，请稍后重试".into();
            self.sync_speed_popup(cx);
        }
    }

    pub(super) fn net_cancel_speed(&mut self, cx: &mut Context<Self>) {
        if let Some(tok) = self.net.speed_cancel.take() {
            tok.cancel();
            self.net.speed_canceling = true;
            self.notice = "正在取消测速...".into();
            self.sync_speed_popup(cx);
        }
    }

    fn net_probe_mirrors(&mut self) {
        if self.net.mirror_busy {
            return;
        }
        self.net.mirror_seq += 1;
        let seq = self.net.mirror_seq;
        self.net.mirror_busy = true;
        let queued = self.job(move |engine, ui| async move {
            let res = dl_engine::site_adapt::probe_site_mirrors(&engine).await;
            let sorted = sort_mirror_latencies(res);
            ui.post(move |s, _, _| {
                if s.net.mirror_seq != seq {
                    return;
                }
                s.net.mirror_busy = false;
                s.net.mirror_checked = true;
                s.net.mirrors = sorted;
                s.notice = "镜像延迟检测完成".into();
            });
        });
        if !queued {
            self.net.mirror_busy = false;
            self.notice = "后台任务繁忙，请稍后重试".into();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{
        MirrorLatency, SpeedTarget, compute_rtt_stats, fmt_risk, run_speed_test_targets,
        sort_mirror_latencies, speed_targets_for_server, strip_creds,
    };
    use serde_json::json;
    use std::sync::{Arc, Mutex};
    use std::time::Duration;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;
    use tokio_util::sync::CancellationToken;

    #[test]
    fn speed_targets_and_latency_stats_cover_all_modes() {
        assert_eq!(speed_targets_for_server("auto").len(), 5);
        assert_eq!(speed_targets_for_server("cloudflare").len(), 1);
        assert_eq!(speed_targets_for_server("google").len(), 1);
        assert_eq!(speed_targets_for_server("cn").len(), 2);
        assert_eq!(speed_targets_for_server("cachefly").len(), 1);
        assert_eq!(compute_rtt_stats(&[]), (None, None));
        assert_eq!(compute_rtt_stats(&[42]), (Some(42), None));
        assert_eq!(compute_rtt_stats(&[20, 40, 30]), (Some(30), Some(15)));
    }

    #[tokio::test]
    async fn speed_test_falls_back_from_dead_node_and_streams_real_bytes() {
        let dead = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let dead_addr = dead.local_addr().unwrap();
        drop(dead);

        let live = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let live_addr = live.local_addr().unwrap();
        let payload = Arc::new(vec![b'x'; 256 * 1024]);
        let server_task = tokio::spawn({
            let payload = payload.clone();
            async move {
                loop {
                    let Ok((mut sock, _)) = live.accept().await else {
                        break;
                    };
                    let body = payload.clone();
                    tokio::spawn(async move {
                        let mut req = [0u8; 1024];
                        let n = sock.read(&mut req).await.unwrap_or(0);
                        let is_head = req[..n].starts_with(b"HEAD ");
                        let head = format!(
                            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                            body.len()
                        );
                        let _ = sock.write_all(head.as_bytes()).await;
                        if !is_head {
                            let _ = sock.write_all(&body).await;
                        }
                        let _ = sock.shutdown().await;
                    });
                }
            }
        });

        let dead_url = format!("http://{dead_addr}/dead.bin");
        let live_url = format!("http://{live_addr}/live.bin");
        let targets = vec![
            SpeedTarget {
                label: "Dead Node",
                ping_url: dead_url.clone(),
                ping_head: true,
                download_url: dead_url,
            },
            SpeedTarget {
                label: "Live Local",
                ping_url: live_url.clone(),
                ping_head: true,
                download_url: live_url,
            },
        ];

        let phases = Arc::new(Mutex::new(Vec::<String>::new()));
        let phases_cb = phases.clone();
        let tok = CancellationToken::new();
        let res = run_speed_test_targets(
            Some(dl_net::DIRECT_PROXY),
            targets,
            Duration::from_millis(800),
            tok,
            move |pr| {
                phases_cb.lock().unwrap().push(pr.phase);
            },
        )
        .await
        .unwrap();

        server_task.abort();
        assert_eq!(res.server, "Live Local");
        assert!(!res.canceled);
        assert!(res.bytes > 0);
        assert!(res.avg_bps > 0);
        assert!(res.peak_bps > 0);
        assert!(res.latency_ms.is_some());
        assert!(phases.lock().unwrap().iter().any(|p| p == "download"));
    }

    #[test]
    fn sort_mirror_latencies_orders_fastest_first() {
        let items = vec![
            MirrorLatency {
                site: "down".into(),
                group: "GitHub".into(),
                latency_ms: None,
            },
            MirrorLatency {
                site: "slow".into(),
                group: "GitHub".into(),
                latency_ms: Some(900),
            },
            MirrorLatency {
                site: "fast".into(),
                group: "HF".into(),
                latency_ms: Some(120),
            },
        ];
        let sorted = sort_mirror_latencies(items);
        let names: Vec<&str> = sorted.iter().map(|m| m.site.as_str()).collect();
        assert_eq!(names, vec!["fast", "slow", "down"]);
    }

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
