use super::*;
use dl_ipc::http_bridge::{BrowserSniffItem, DEFAULT_BRIDGE_PORT, HttpBridgeServer};
use dl_ipc::{BrowserBatch, ConfirmHandler};
use dl_model::{CreateContentTask, CreateTask};
use std::path::Component;
use std::sync::atomic::{AtomicU64, Ordering};
use url::Url;
use uuid::Uuid;

const MAX_BATCH_ITEMS: usize = 64;
const MAX_PENDING: usize = 32;
const MAX_DOC_BYTES: usize = 16 * 1024 * 1024;
const MAX_MIRRORS: usize = 8;

static NEXT_BATCH_ID: AtomicU64 = AtomicU64::new(1);

pub(crate) struct PendingBatch {
    pub(crate) id: u64,
    pub(crate) queue: bool,
    pub(crate) downloads: Vec<CreateTask>,
    pub(crate) documents: Vec<CreateContentTask>,
    pub(crate) previews: Vec<String>,
}

pub(super) struct State {
    server: Option<HttpBridgeServer>,
    token: Option<String>,
    pub(super) persisted_token: Option<String>,
    pub(super) auto_start: bool,
    starting: bool,
    epoch: u64,
    active_epoch: Arc<AtomicU64>,
    items: Vec<BrowserSniffItem>,
    pending: Vec<PendingBatch>,
    last_seen: Option<i64>,
}

impl State {
    pub(super) fn new(_w: &mut Window, _cx: &mut Context<MainView>) -> Self {
        Self {
            server: None,
            token: None,
            persisted_token: None,
            auto_start: false,
            starting: false,
            epoch: 0,
            active_epoch: Arc::new(AtomicU64::new(0)),
            items: Vec::new(),
            pending: Vec::new(),
            last_seen: None,
        }
    }
}

impl Drop for State {
    fn drop(&mut self) {
        self.active_epoch.store(u64::MAX, Ordering::Release);
        if let Some(srv) = self.server.take() {
            srv.stop();
        }
    }
}

fn parse_http_url(raw: &str) -> Result<Url, String> {
    let url = Url::parse(raw.trim()).map_err(|_| "无效的链接格式".to_string())?;
    if !matches!(url.scheme(), "http" | "https") || url.host_str().is_none() {
        return Err("仅支持 http/https 链接".to_string());
    }
    Ok(url)
}

pub(crate) fn validate_safe_filename(raw: &str) -> Result<String, String> {
    let name = raw.trim();
    let bad_char = |c: char| matches!(c, '/' | '\\' | ':' | '\0') || c.is_control();
    if name.is_empty()
        || name.len() > 255
        || matches!(name, "." | "..")
        || name.chars().any(bad_char)
    {
        return Err("文件名包含不安全字符".to_string());
    }
    Ok(name.to_string())
}

fn validate_doc_mime(mime: Option<&str>) -> Result<(), String> {
    let Some(raw) = mime.map(str::trim).filter(|s| !s.is_empty()) else {
        return Ok(());
    };
    let essence = raw
        .split(';')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    if matches!(
        essence.as_str(),
        "text/html" | "text/markdown" | "text/x-markdown" | "text/plain"
    ) {
        Ok(())
    } else {
        Err("不支持的文档类型".to_string())
    }
}

pub(crate) fn resolve_local_dir(raw: &str) -> Result<String, &'static str> {
    let trimmed = raw.trim();
    let path = if trimmed.is_empty() {
        service::downloads()
    } else {
        let p = PathBuf::from(trimmed);
        if p.is_absolute() {
            p
        } else {
            std::env::current_dir()
                .map(|cwd| cwd.join(p))
                .map_err(|_| "无法解析本地保存目录")?
        }
    };
    if !path.is_absolute() || path.components().any(|c| matches!(c, Component::ParentDir)) {
        return Err("保存目录必须是有效的本地绝对路径");
    }
    path.to_str()
        .map(ToOwned::to_owned)
        .ok_or("保存目录路径无效")
}

fn infer_filename(url: &Url) -> String {
    url.path_segments()
        .and_then(|segs| segs.rev().find(|s| !s.is_empty()))
        .filter(|s| s.len() <= 120)
        .unwrap_or("未命名文件")
        .to_string()
}

fn host_of(raw: &str) -> String {
    Url::parse(raw.trim())
        .ok()
        .and_then(|u| u.host_str().map(ToOwned::to_owned))
        .unwrap_or_else(|| "未知主机".to_string())
}

fn mask_token(tok: &str) -> String {
    if tok.is_ascii() && tok.len() >= 12 {
        format!("{}…{}", &tok[..8], &tok[tok.len() - 4..])
    } else {
        "已生成".to_string()
    }
}

fn format_size(bytes: u64) -> String {
    const KIB: u64 = 1024;
    const MIB: u64 = KIB * 1024;
    const GIB: u64 = MIB * 1024;
    if bytes >= GIB {
        format!("{}.{} GB", bytes / GIB, (bytes % GIB) * 10 / GIB)
    } else if bytes >= MIB {
        format!("{}.{} MB", bytes / MIB, (bytes % MIB) * 10 / MIB)
    } else if bytes >= KIB {
        format!("{}.{} KB", bytes / KIB, (bytes % KIB) * 10 / KIB)
    } else {
        format!("{bytes} B")
    }
}

pub(crate) fn validate_batch(mut batch: BrowserBatch) -> Result<PendingBatch, String> {
    batch.dir = None;
    let total = batch.downloads.len().saturating_add(batch.documents.len());
    if total == 0 {
        return Err("空任务批次".to_string());
    }
    if total > MAX_BATCH_ITEMS {
        return Err("单批任务数量超限".to_string());
    }

    let mut previews = Vec::with_capacity(total);
    for task in &mut batch.downloads {
        let url = parse_http_url(&task.url)?;
        if task.postprocess.as_ref().is_some_and(|v| !v.is_empty()) {
            return Err("拒绝包含后处理指令的载荷".to_string());
        }
        if task.proxy.as_deref().is_some_and(|p| !p.trim().is_empty()) {
            return Err("拒绝包含自定义代理的载荷".to_string());
        }
        task.postprocess = None;
        task.proxy = None;
        task.dir = None;
        task.url = url.as_str().to_string();

        if let Some(mirrors) = &mut task.mirrors {
            if mirrors.len() > MAX_MIRRORS {
                return Err("镜像链接数量超限".to_string());
            }
            for m in mirrors.iter_mut() {
                *m = parse_http_url(m)?.as_str().to_string();
            }
        }
        let name = match task
            .filename
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            Some(raw) => {
                let clean = validate_safe_filename(raw)?;
                task.filename = Some(clean.clone());
                clean
            }
            None => {
                task.filename = None;
                infer_filename(&url)
            }
        };
        let host = url.host_str().unwrap_or("-");
        previews.push(format!("[下载] {name} · {host}"));
    }

    for doc in &mut batch.documents {
        doc.filename = validate_safe_filename(&doc.filename)?;
        validate_doc_mime(doc.mime.as_deref())?;
        if doc.content.len() > MAX_DOC_BYTES {
            return Err("文档体积超出上限".to_string());
        }
        doc.dir = None;
        let host = match doc
            .source_url
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            Some(src) => {
                let u = parse_http_url(src)?;
                let h = u.host_str().unwrap_or("-").to_string();
                doc.source_url = Some(u.as_str().to_string());
                h
            }
            None => {
                doc.source_url = None;
                "扩展文档".to_string()
            }
        };
        previews.push(format!("[文档] {} · {host}", doc.filename));
    }

    Ok(PendingBatch {
        id: NEXT_BATCH_ID.fetch_add(1, Ordering::Relaxed),
        queue: batch.queue,
        downloads: batch.downloads,
        documents: batch.documents,
        previews,
    })
}

impl MainView {
    pub(super) fn live_extension(&self, cx: &mut Context<Self>) -> AnyElement {
        let fg = cx.theme().foreground;
        let secondary = cx.theme().secondary_foreground;
        let muted = cx.theme().muted_foreground;
        let running = self.bridge.server.is_some();
        let status = if running {
            "运行中"
        } else if self.bridge.starting {
            "启动中…"
        } else {
            "已停止"
        };
        let token_desc = self
            .bridge
            .token
            .as_deref()
            .map_or_else(|| "未生成（启动后创建随机 UUID）".to_string(), mask_token);
        let raw_dir = self.dir.read(cx).value().to_string();
        let dir_label = if raw_dir.trim().is_empty() {
            "默认下载目录"
        } else {
            raw_dir.trim()
        };

        let mut actions = line();
        if running || self.bridge.starting {
            actions = actions.child(
                btn("ext-stop", "停止桥接", false, cx, |s, _, _| {
                    s.stop_bridge();
                })
                .icon(LucideIcon::CircleStop),
            );
        } else {
            actions = actions.child(
                btn("ext-start", "启动桥接", true, cx, |s, _, _| {
                    s.start_bridge();
                })
                .icon(LucideIcon::Plug)
                .loading(self.bridge.starting),
            );
        }
        if let Some(tok) = self.bridge.token.clone() {
            actions = actions
                .child(
                    btn("ext-copy", "复制令牌", true, cx, move |s, w, cx| {
                        cx.write_to_clipboard(ClipboardItem::new_string(tok.clone()));
                        s.notice = "已复制扩展令牌".into();
                        toast("已复制扩展配对令牌", false, w, cx);
                    })
                    .icon(LucideIcon::Copy),
                )
                .child(
                    btn("ext-reset-tok", "重置令牌", false, cx, |s, _, _| {
                        s.reset_bridge_token()
                    })
                    .icon(LucideIcon::RotateCcw),
                );
        }
        if running {
            actions = actions.child(
                btn("ext-refresh", "刷新嗅探", false, cx, |s, _, _| {
                    s.refresh_bridge();
                })
                .icon(LucideIcon::RefreshCw),
            );
            if !self.bridge.items.is_empty() {
                actions = actions.child(
                    btn("ext-clear", "清空嗅探", false, cx, |s, _, _| {
                        s.clear_bridge_items();
                    })
                    .icon(LucideIcon::Trash),
                );
            }
        }
        actions = actions.child(
            Switch::new("ext-auto-switch")
                .label("启动时自动开启")
                .checked(self.bridge.auto_start)
                .on_change(cx.listener(|s, _, _, cx| {
                    s.toggle_bridge_auto();
                    cx.notify();
                })),
        );

        let status_tag = if running {
            Tag::color(ColorName::Green).small().child(status)
        } else if self.bridge.starting {
            Tag::color(ColorName::Amber).small().child(status)
        } else {
            Tag::secondary().small().child(status)
        };
        let mut ctrl = panel(cx)
            .child(
                line()
                    .justify_between()
                    .child(
                        Label::new("本地扩展 HTTP 桥接")
                            .text_size(px(14.0))
                            .font_semibold()
                            .text_color(fg),
                    )
                    .child(status_tag),
            )
            .child(
                line()
                    .gap(px(6.0))
                    .text_size(px(12.0))
                    .text_color(muted)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(2.0))
                            .child("仅监听")
                            .child(
                                div()
                                    .font_family(MONO_FONT)
                                    .text_size(px(12.0))
                                    .text_color(secondary)
                                    .child(format!("127.0.0.1:{DEFAULT_BRIDGE_PORT}")),
                            ),
                    )
                    .child("·")
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(2.0))
                            .child("令牌：")
                            .child(
                                div()
                                    .font_family(MONO_FONT)
                                    .text_size(px(12.0))
                                    .text_color(secondary)
                                    .child(token_desc),
                            ),
                    ),
            )
            .child(
                Label::new(format!(
                    "保存目录：{dir_label}（强制本地路径，禁用代理与后处理）"
                ))
                .text_size(px(12.0))
                .text_color(muted),
            );
        if self.bridge.last_seen.is_some() {
            ctrl = ctrl.child(Alert::info("ext-seen", "已检测到扩展通信"));
        }
        ctrl = ctrl.child(actions);

        let body = div()
            .flex()
            .flex_col()
            .gap(px(16.0))
            .child(ctrl)
            .child(self.render_pending_card(cx))
            .child(self.render_sniff_card(running, cx))
            .child(self.render_install_card(cx));
        live_page("浏览器扩展", "本地可选桥接 · 人工确认后写入", body, cx)
    }

    fn render_install_card(&self, cx: &mut Context<Self>) -> GroupBox {
        let fg = cx.theme().foreground;
        let muted = cx.theme().muted_foreground;
        panel(cx)
            .child(
                Label::new("扩展包与安装指南")
                    .text_size(px(14.0))
                    .font_semibold()
                    .text_color(fg),
            )
            .child(
                Label::new("定位离线扩展包或查看安装与配对教程")
                    .text_xs()
                    .text_color(muted),
            )
            .child(
                line()
                    .gap_3()
                    .child(
                        btn(
                            "ext-open-dir",
                            "定位扩展包 / 目录",
                            false,
                            cx,
                            |s, _w, _cx| {
                                s.job(move |_engine, ui| async move {
                                    let found = tokio::task::spawn_blocking(move || {
                                        let exe_dir = std::env::current_exe()
                                            .ok()
                                            .and_then(|p| p.parent().map(Path::to_path_buf));
                                        let cwd = std::env::current_dir().ok();
                                        let target = find_extension_bundle_in(
                                            exe_dir.as_deref(),
                                            cwd.as_deref(),
                                        )?;
                                        let ok = if target.1 {
                                            let dir = target.0.parent()?.to_str()?;
                                            let name = target.0.file_name()?.to_str();
                                            desktop::reveal_path_blocking(dir, name)
                                        } else {
                                            open::that(&target.0).is_ok()
                                        };
                                        Some((target.1, ok))
                                    })
                                    .await
                                    .ok()
                                    .flatten();
                                    ui.post(move |s, _w, _cx| {
                                        s.notice = match found {
                                            Some((true, true)) => "已定位离线扩展包".into(),
                                            Some((false, true)) => "已打开扩展目录".into(),
                                            Some((_, false)) => "无法打开扩展包或目录".into(),
                                            None => "当前运行目录未找到扩展包，请查看项目内 extension/ 目录".into(),
                                        };
                                    });
                                });
                            },
                        )
                        .icon(LucideIcon::FolderOpen),
                    )
                    .child(
                        btn(
                            "ext-open-doc",
                            "打开本地教程",
                            false,
                            cx,
                            |s, _w, _cx| {
                                s.job(move |_engine, ui| async move {
                                    let found = tokio::task::spawn_blocking(move || {
                                        let exe_dir = std::env::current_exe()
                                            .ok()
                                            .and_then(|p| p.parent().map(Path::to_path_buf));
                                        let cwd = std::env::current_dir().ok();
                                        let doc = find_extension_doc_in(
                                            exe_dir.as_deref(),
                                            cwd.as_deref(),
                                        )?;
                                        Some(open::that(&doc).is_ok())
                                    })
                                    .await
                                    .ok()
                                    .flatten();
                                    ui.post(move |s, _w, _cx| {
                                        s.notice = match found {
                                            Some(true) => "已打开扩展安装教程".into(),
                                            Some(false) => "无法打开本地教程文件".into(),
                                            None => "未找到本地教程，请点击右侧“在线安装文档”".into(),
                                        };
                                    });
                                });
                            },
                        )
                        .icon(LucideIcon::BookOpen),
                    )
                    .child(
                        Link::new("ext-doc-link")
                            .href("https://github.com/CavinHuang/any-downloader/blob/main/docs/EXTENSION-INSTALL.md")
                            .text_xs()
                            .child("在线安装文档"),
                    ),
            )
    }

    fn render_pending_card(&self, cx: &mut Context<Self>) -> GroupBox {
        let fg = cx.theme().foreground;
        let muted = cx.theme().muted_foreground;
        let border = cx.theme().border;
        let mut card = panel(cx).child(
            Label::new(format!("待确认写入（{}）", self.bridge.pending.len()))
                .text_size(px(14.0))
                .font_semibold()
                .text_color(fg),
        );
        if self.bridge.pending.is_empty() {
            return card.child(
                Label::new("暂无待确认批次；扩展推送任务前须在此核对文件名与来源主机。")
                    .text_xs()
                    .text_color(muted),
            );
        }
        if !self.bridge.pending.is_empty() {
            card = card.child(line().child(btn(
                "ext-open-confirm",
                "打开确认弹窗",
                true,
                cx,
                |s, _, cx| {
                    s.open_confirm_popup(cx);
                },
            )));
        }
        for batch in &self.bridge.pending {
            let bid = batch.id;
            let tag = if batch.queue { " · 队列" } else { "" };
            let mut item_box = div()
                .flex()
                .flex_col()
                .gap_1()
                .p_2()
                .rounded_md()
                .border_1()
                .border_color(border)
                .child(
                    Label::new(format!(
                        "批次 #{bid} · 下载 {} / 文档 {}{tag}",
                        batch.downloads.len(),
                        batch.documents.len()
                    ))
                    .text_xs()
                    .font_semibold()
                    .text_color(fg),
                );
            for line_txt in batch.previews.iter().take(5) {
                item_box = item_box.child(Label::new(line_txt.clone()).text_xs().text_color(muted));
            }
            if batch.previews.len() > 5 {
                item_box = item_box.child(
                    Label::new(format!("…其余 {} 项", batch.previews.len() - 5))
                        .text_xs()
                        .text_color(muted),
                );
            }
            item_box = item_box.child(
                line()
                    .child(btn(
                        format!("ext-ok-{bid}"),
                        "确认写入",
                        true,
                        cx,
                        move |s, _, cx| {
                            s.confirm_batch(bid, cx);
                        },
                    ))
                    .child(btn(
                        format!("ext-no-{bid}"),
                        "拒绝",
                        false,
                        cx,
                        move |s, _, _| {
                            s.reject_batch(bid);
                        },
                    )),
            );
            card = card.child(item_box);
        }
        card
    }

    fn render_sniff_card(&self, running: bool, cx: &mut Context<Self>) -> GroupBox {
        let fg = cx.theme().foreground;
        let muted = cx.theme().muted_foreground;
        let border = cx.theme().border;
        let mut card = panel(cx).child(
            Label::new(format!("嗅探列表（{}）", self.bridge.items.len()))
                .text_sm()
                .font_semibold()
                .text_color(fg),
        );
        if self.bridge.items.is_empty() {
            let empty = if running {
                "暂无嗅探记录，可点击「刷新嗅探」同步最新条目。"
            } else {
                "启动桥接并配置令牌后，可在此接收并添加扩展嗅探链接。"
            };
            return card.child(Label::new(empty).text_xs().text_color(muted));
        }
        for (idx, item) in self.bridge.items.iter().enumerate() {
            let title = item
                .filename
                .as_deref()
                .or(item.page_title.as_deref())
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or("未命名资源");
            let host = host_of(&item.url);
            let mut meta = format!("{} · {host}", item.kind);
            if let Some(bytes) = item.bytes {
                meta.push_str(&format!(" · {}", format_size(bytes)));
            }
            if !item.headers.is_empty() {
                meta.push_str(&format!(" · 保留 {} 个请求头", item.headers.len()));
            }
            let captured = item.clone();
            let row = div()
                .flex()
                .flex_col()
                .gap_1()
                .p_2()
                .rounded_md()
                .border_1()
                .border_color(border)
                .child(
                    Label::new(title.to_string())
                        .text_xs()
                        .font_semibold()
                        .text_color(fg),
                )
                .child(Label::new(meta).text_xs().text_color(muted))
                .child(line().child(btn(
                    format!("ext-add-{idx}"),
                    "添加下载",
                    true,
                    cx,
                    move |s, _, cx| s.add_sniff_item(captured.clone(), cx),
                )));
            card = card.child(row);
        }
        card
    }

    pub(super) fn apply_persisted_bridge(&mut self, auto_start: bool, token: Option<String>) {
        self.bridge.auto_start = auto_start;
        self.bridge.persisted_token = token.filter(|t| t.trim().len() >= 16);
        if auto_start && self.bridge.server.is_none() && !self.bridge.starting {
            self.start_bridge();
        }
    }

    pub(super) fn toggle_bridge_auto(&mut self) {
        self.bridge.auto_start = !self.bridge.auto_start;
        let on = self.bridge.auto_start;
        self.save_setting_kv(
            "gpui_bridge_auto",
            if on { "on" } else { "off" }.to_string(),
        );
        self.notice = if on {
            "已开启：下次启动将自动开启扩展桥接（已自动保存）"
        } else {
            "已关闭启动时自动开启扩展桥接（已自动保存）"
        }
        .into();
    }

    pub(super) fn reset_bridge_token(&mut self) {
        let fresh = Uuid::new_v4().to_string();
        self.bridge.persisted_token = Some(fresh.clone());
        self.save_setting_kv("gpui_bridge_token", fresh);
        let was_running = self.bridge.server.is_some();
        if was_running {
            self.stop_bridge();
            self.start_bridge();
            self.notice = "已重置并保存新配对令牌，桥接已重启".into();
        } else {
            self.notice = "已生成并保存新配对令牌".into();
        }
    }

    pub(super) fn quick_confirm_url(&mut self, raw_url: &str, cx: &mut Context<Self>) -> bool {
        let batch = BrowserBatch {
            downloads: vec![CreateTask::of(raw_url.trim())],
            ..Default::default()
        };
        let pending = match validate_batch(batch) {
            Ok(p) => p,
            Err(msg) => {
                self.notice = msg;
                return false;
            }
        };
        if self.bridge.pending.len() >= MAX_PENDING {
            self.bridge.pending.remove(0);
        }
        self.bridge.pending.push(pending);
        self.open_confirm_popup(cx);
        true
    }

    fn start_bridge(&mut self) {
        if self.bridge.server.is_some() || self.bridge.starting {
            return;
        }
        self.bridge.epoch = self.bridge.epoch.wrapping_add(1);
        let epoch = self.bridge.epoch;
        self.bridge.active_epoch.store(epoch, Ordering::Release);
        self.bridge.starting = true;
        self.bridge.token = None;
        self.bridge.items.clear();
        self.bridge.pending.clear();
        self.bridge.last_seen = None;

        let token = match self.bridge.persisted_token.clone() {
            Some(existing) if existing.trim().len() >= 16 => existing,
            _ => {
                let fresh = Uuid::new_v4().to_string();
                self.bridge.persisted_token = Some(fresh.clone());
                self.save_setting_kv("gpui_bridge_token", fresh.clone());
                fresh
            }
        };
        let active_epoch = self.bridge.active_epoch.clone();
        let queued = self.job(move |engine, ui| async move {
            let ui_confirm = ui.clone();
            let confirm: ConfirmHandler = Arc::new(move |batch: BrowserBatch| {
                if active_epoch.load(Ordering::Acquire) != epoch {
                    return Err("扩展桥接已停止".to_string());
                }
                let pending = validate_batch(batch)?;
                ui_confirm.post(move |s, _, cx| {
                    if s.bridge.epoch != epoch {
                        return;
                    }
                    if s.bridge.pending.len() >= MAX_PENDING {
                        s.bridge.pending.remove(0);
                    }
                    s.bridge.pending.push(pending);
                    s.notice = "收到新的扩展写入请求，请确认".into();
                    s.open_confirm_popup(cx);
                });
                Ok(())
            });
            let res = HttpBridgeServer::start_with_confirmation(
                engine,
                DEFAULT_BRIDGE_PORT,
                Some(token.clone()),
                Some(confirm),
            )
            .await;
            ui.post(move |s, _, _| {
                if s.bridge.epoch != epoch {
                    if let Ok(srv) = res {
                        srv.stop();
                    }
                    return;
                }
                s.bridge.starting = false;
                match res {
                    Ok(srv) => {
                        s.bridge.server = Some(srv);
                        s.bridge.token = Some(token);
                        s.notice = format!("扩展桥接已启动（127.0.0.1:{DEFAULT_BRIDGE_PORT}）");
                    }
                    Err(err) => {
                        s.bridge.epoch = s.bridge.epoch.wrapping_add(1);
                        s.bridge
                            .active_epoch
                            .store(s.bridge.epoch, Ordering::Release);
                        s.notice = if err.kind() == std::io::ErrorKind::AddrInUse {
                            format!("端口 {DEFAULT_BRIDGE_PORT} 已被占用")
                        } else {
                            format!("扩展桥接启动失败（端口 {DEFAULT_BRIDGE_PORT}）")
                        };
                    }
                }
            });
        });
        if !queued {
            self.bridge.starting = false;
            self.bridge.epoch = self.bridge.epoch.wrapping_add(1);
            self.bridge
                .active_epoch
                .store(self.bridge.epoch, Ordering::Release);
            self.notice = "后台任务繁忙，无法启动桥接".into();
        }
    }

    fn stop_bridge(&mut self) {
        self.bridge.epoch = self.bridge.epoch.wrapping_add(1);
        self.bridge
            .active_epoch
            .store(self.bridge.epoch, Ordering::Release);
        self.bridge.starting = false;
        if let Some(srv) = self.bridge.server.take() {
            srv.stop();
        }
        self.bridge.token = None;
        self.bridge.items.clear();
        self.bridge.pending.clear();
        self.bridge.last_seen = None;
        self.notice = "扩展桥接已停止".into();
    }

    fn refresh_bridge(&mut self) {
        if let Some(srv) = &self.bridge.server {
            self.bridge.items = srv.state.items();
            self.bridge.last_seen = srv.state.last_seen_at();
            self.notice = format!("已刷新嗅探列表（{} 条）", self.bridge.items.len());
        } else {
            self.notice = "扩展桥接未启动".into();
        }
    }

    fn clear_bridge_items(&mut self) {
        if let Some(srv) = &self.bridge.server {
            srv.state.clear();
        }
        self.bridge.items.clear();
        self.notice = "已清空嗅探列表".into();
    }

    fn add_sniff_item(&mut self, item: BrowserSniffItem, cx: &mut Context<Self>) {
        let url = match parse_http_url(&item.url) {
            Ok(u) => u,
            Err(msg) => {
                self.notice = msg;
                return;
            }
        };
        let raw_dir = self.dir.read(cx).value().to_string();
        let dir = match resolve_local_dir(&raw_dir) {
            Ok(d) => d,
            Err(msg) => {
                self.notice = msg.into();
                return;
            }
        };
        let mut req = CreateTask::of(url.as_str());
        req.dir = Some(dir);
        req.filename = item
            .filename
            .as_deref()
            .and_then(|n| validate_safe_filename(n).ok());
        if !item.headers.is_empty() {
            req.headers = Some(item.headers);
        }
        let epoch = self.bridge.epoch;
        if !self.job(move |engine, ui| async move {
            let ok = engine.create_task(req).await.is_ok();
            ui.post(move |s, _, _| {
                if ok {
                    s.resync();
                }
                if s.bridge.epoch == epoch {
                    s.notice = if ok {
                        "已添加嗅探下载任务"
                    } else {
                        "添加嗅探链接失败"
                    }
                    .into();
                }
            });
        }) {
            self.notice = "后台任务繁忙，请稍后重试".into();
        }
    }

    pub(super) fn next_confirm_snapshot(
        &self,
        cx: &Context<Self>,
    ) -> Option<popups::ConfirmSnapshot> {
        let front = self.bridge.pending.first()?;
        let single = front.downloads.len() + front.documents.len() == 1;
        let can_probe = single
            && front.documents.is_empty()
            && front.downloads.first().is_some_and(|t| {
                Url::parse(&t.url).is_ok_and(|u| {
                    t.kind.unwrap_or_else(|| Engine::kind_for_url(&u)) == dl_model::TaskKind::Http
                })
            });
        let can_defer = front.documents.is_empty();
        let (source_url, initial_name) = if single {
            if let Some(t) = front.downloads.first() {
                (t.url.clone(), t.filename.clone().unwrap_or_default())
            } else if let Some(d) = front.documents.first() {
                (d.source_url.clone().unwrap_or_default(), d.filename.clone())
            } else {
                (String::new(), String::new())
            }
        } else {
            (String::new(), String::new())
        };
        let raw_dir = self.dir.read(cx).value().to_string();
        let initial_dir = resolve_local_dir(&raw_dir)
            .unwrap_or_else(|_| service::downloads().to_string_lossy().into_owned());
        Some(popups::ConfirmSnapshot {
            id: front.id,
            queue_len: self.bridge.pending.len(),
            single,
            can_probe,
            can_defer,
            previews: front.previews.clone(),
            source_url,
            initial_name,
            initial_dir,
        })
    }

    pub(super) fn probe_pending_batch(&mut self, id: u64) -> bool {
        let Some(batch) = self.bridge.pending.iter().find(|b| b.id == id) else {
            return false;
        };
        let Some(item) = (batch.downloads.len() == 1 && batch.documents.is_empty())
            .then(|| batch.downloads.first())
            .flatten()
        else {
            return false;
        };
        let url = item.url.clone();
        let headers = item
            .headers
            .clone()
            .unwrap_or_default()
            .into_iter()
            .map(|(k, v)| (k.to_ascii_lowercase(), v))
            .collect();
        self.job(move |engine, ui| async move {
            let res = async {
                let proxy = engine.effective_proxy().await.map_err(|e| e.to_string())?;
                let client =
                    dl_net::client::build_client(proxy.as_deref()).map_err(|e| e.to_string())?;
                let info = dl_net::probe::probe(&client, &url, &headers)
                    .await
                    .map_err(|e| e.to_string())?;
                Ok::<popups::ProbeInfo, String>(popups::ProbeInfo {
                    filename: info.filename,
                    total_bytes: info.total_bytes,
                    mime: info.mime,
                    segmented: info.segmented,
                })
            }
            .await;
            ui.post(move |s, _, cx| {
                s.deliver_confirm_probe(id, res, cx);
            });
        })
    }

    pub(super) fn submit_pending_batch(
        &mut self,
        id: u64,
        dir: String,
        single_filename: Option<String>,
        later: bool,
        _cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let Some(pos) = self.bridge.pending.iter().position(|b| b.id == id) else {
            return Err("该下载批次已处理".to_string());
        };
        let mut batch = self.bridge.pending.remove(pos);
        if later && !batch.documents.is_empty() {
            self.bridge
                .pending
                .insert(pos.min(self.bridge.pending.len()), batch);
            return Err("文档条目需立即保存".to_string());
        }
        let single = batch.downloads.len() + batch.documents.len() == 1;
        for task in &mut batch.downloads {
            task.dir = Some(dir.clone());
            task.postprocess = None;
            task.proxy = None;
            if single && let Some(name) = &single_filename {
                task.filename = Some(name.clone());
            }
        }
        for doc in &mut batch.documents {
            doc.dir = Some(dir.clone());
            if single && let Some(name) = &single_filename {
                doc.filename = name.clone();
            }
        }
        let slot = Arc::new(Mutex::new(Some(batch)));
        let slot_bg = slot.clone();
        let epoch = self.bridge.epoch;
        let queued = self.job(move |engine, ui| async move {
            let Some(batch) = slot_bg.lock().unwrap_or_else(|e| e.into_inner()).take() else {
                return;
            };
            let (mut ok, mut fail) = (0usize, 0usize);
            for task in batch.downloads {
                let res = if later {
                    engine.create_paused_task(task).await
                } else {
                    match engine.create_task(task).await {
                        Ok(created) if !single || batch.queue => Ok(created),
                        Ok(created) => engine.start(&created.id).await,
                        Err(e) => Err(e),
                    }
                };
                if res.is_ok() {
                    ok += 1;
                } else {
                    fail += 1;
                }
            }
            if !single && !batch.queue && !later && ok > 0 {
                let _ = engine.start_queue().await;
            }
            for doc in batch.documents {
                if engine.create_content_task(doc).await.is_ok() {
                    ok += 1;
                } else {
                    fail += 1;
                }
            }
            ui.post(move |s, _, _| {
                if ok > 0 {
                    s.resync();
                }
                if s.bridge.epoch == epoch {
                    s.notice = if fail == 0 {
                        if later {
                            format!("已保存 {ok} 项暂停任务")
                        } else {
                            format!("已确认并写入 {ok} 项任务")
                        }
                    } else {
                        format!("已写入 {ok} 项，失败 {fail} 项")
                    };
                }
            });
        });
        if !queued {
            if let Some(restored) = slot.lock().unwrap_or_else(|e| e.into_inner()).take() {
                self.bridge
                    .pending
                    .insert(pos.min(self.bridge.pending.len()), restored);
            }
            return Err("后台任务繁忙，请稍后再确认".to_string());
        }
        Ok(())
    }

    fn confirm_batch(&mut self, id: u64, cx: &mut Context<Self>) {
        let raw_dir = self.dir.read(cx).value().to_string();
        let dir = match resolve_local_dir(&raw_dir) {
            Ok(d) => d,
            Err(msg) => {
                self.notice = msg.into();
                return;
            }
        };
        if let Err(err) = self.submit_pending_batch(id, dir, None, false, cx) {
            self.notice = err;
        }
    }

    pub(super) fn reject_batch(&mut self, id: u64) {
        if let Some(pos) = self.bridge.pending.iter().position(|b| b.id == id) {
            self.bridge.pending.remove(pos);
            self.notice = "已拒绝扩展写入请求".into();
        }
    }
}

pub(crate) fn find_extension_bundle_in(
    exe_dir: Option<&Path>,
    cwd: Option<&Path>,
) -> Option<(PathBuf, bool)> {
    if let Some(dir) = exe_dir {
        let zip = dir.join("anything-downloader-extension.zip");
        if zip.is_file() {
            return Some((zip, true));
        }
        let local = dir.join("extension");
        if local.is_dir() {
            return Some((local, false));
        }
        if let Some(parent) = dir.parent() {
            for rel in ["Resources", "share/anything-downloader"] {
                let bundled_zip = parent.join(rel).join("anything-downloader-extension.zip");
                if bundled_zip.is_file() {
                    return Some((bundled_zip, true));
                }
            }
        }
    }
    for root in [exe_dir, cwd].into_iter().flatten() {
        let mut cur = Some(root);
        for _ in 0..=4 {
            let Some(dir) = cur else { break };
            let ext = dir.join("extension");
            if ext.join("manifest.json").is_file() {
                return Some((ext, false));
            }
            cur = dir.parent();
        }
    }
    None
}

pub(crate) fn find_extension_doc_in(exe_dir: Option<&Path>, cwd: Option<&Path>) -> Option<PathBuf> {
    for root in [exe_dir, cwd].into_iter().flatten() {
        let mut cur = Some(root);
        for _ in 0..=4 {
            let Some(dir) = cur else { break };
            let doc = dir.join("docs").join("EXTENSION-INSTALL.md");
            if doc.is_file() {
                return Some(doc);
            }
            cur = dir.parent();
        }
    }
    if let Some(dir) = exe_dir {
        let readme = dir.join("README.md");
        if readme.is_file() {
            return Some(readme);
        }
        if let Some(parent) = dir.parent() {
            for rel in ["Resources", "share/anything-downloader"] {
                let bundled = parent.join(rel).join("README.md");
                if bundled.is_file() {
                    return Some(bundled);
                }
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::{find_extension_bundle_in, find_extension_doc_in};
    use std::fs;

    #[test]
    fn find_extension_helpers_locate_bundle_and_doc() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let bin = root.join("nested").join("bin");
        fs::create_dir_all(&bin).unwrap();
        assert!(find_extension_bundle_in(Some(&bin), Some(root)).is_none());
        assert!(find_extension_doc_in(Some(&bin), Some(root)).is_none());

        // Fallback to ancestor extension/manifest.json & docs/EXTENSION-INSTALL.md
        let ext = root.join("extension");
        let docs = root.join("docs");
        fs::create_dir_all(&ext).unwrap();
        fs::create_dir_all(&docs).unwrap();
        fs::write(ext.join("manifest.json"), "{}").unwrap();
        let doc_file = docs.join("EXTENSION-INSTALL.md");
        fs::write(&doc_file, "# install").unwrap();
        assert_eq!(
            find_extension_bundle_in(Some(&bin), Some(&bin)),
            Some((ext.clone(), false))
        );
        assert_eq!(
            find_extension_doc_in(Some(&bin), Some(&bin)),
            Some(doc_file.clone())
        );

        // Local exe_dir/extension takes priority over ancestor
        let local_ext = bin.join("extension");
        fs::create_dir_all(&local_ext).unwrap();
        assert_eq!(
            find_extension_bundle_in(Some(&bin), Some(root)),
            Some((local_ext, false))
        );

        // Zip beside executable has highest priority
        let zip = bin.join("anything-downloader-extension.zip");
        fs::write(&zip, b"PK").unwrap();
        assert_eq!(
            find_extension_bundle_in(Some(&bin), Some(root)),
            Some((zip, true))
        );

        // README.md beside executable serves as fallback doc when EXTENSION-INSTALL.md absent
        let iso = tempfile::tempdir().unwrap();
        let readme = iso.path().join("README.md");
        fs::write(&readme, "readme").unwrap();
        assert_eq!(
            find_extension_doc_in(Some(iso.path()), Some(iso.path())),
            Some(readme)
        );

        // macOS .app Contents/Resources & Linux AppDir usr/share/anything-downloader layouts
        let mac = tempfile::tempdir().unwrap();
        let mac_bin = mac.path().join("Contents/MacOS");
        let mac_res = mac.path().join("Contents/Resources");
        fs::create_dir_all(&mac_bin).unwrap();
        fs::create_dir_all(&mac_res).unwrap();
        let mac_zip = mac_res.join("anything-downloader-extension.zip");
        let mac_doc = mac_res.join("README.md");
        fs::write(&mac_zip, b"PK").unwrap();
        fs::write(&mac_doc, "mac").unwrap();
        assert_eq!(
            find_extension_bundle_in(Some(&mac_bin), None),
            Some((mac_zip, true))
        );
        assert_eq!(find_extension_doc_in(Some(&mac_bin), None), Some(mac_doc));

        let linux = tempfile::tempdir().unwrap();
        let lx_bin = linux.path().join("usr/bin");
        let lx_share = linux.path().join("usr/share/anything-downloader");
        fs::create_dir_all(&lx_bin).unwrap();
        fs::create_dir_all(&lx_share).unwrap();
        let lx_zip = lx_share.join("anything-downloader-extension.zip");
        let lx_doc = lx_share.join("README.md");
        fs::write(&lx_zip, b"PK").unwrap();
        fs::write(&lx_doc, "linux").unwrap();
        assert_eq!(
            find_extension_bundle_in(Some(&lx_bin), None),
            Some((lx_zip, true))
        );
        assert_eq!(find_extension_doc_in(Some(&lx_bin), None), Some(lx_doc));
    }
}
