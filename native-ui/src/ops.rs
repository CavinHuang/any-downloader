use super::*;

pub(super) struct State {
    name_in: Entity<InputState>,
    url_in: Entity<InputState>,
    rate_in: Entity<InputState>,
    filled_name: Option<(String, String)>,
    filled_url: Option<(String, String)>,
    checksum: Option<(String, String)>,
    hashing: Option<String>,
    rate_cap: Option<(String, Option<u64>)>,
    confirm_delete: Option<String>,
}

impl State {
    pub(super) fn new(w: &mut Window, cx: &mut Context<MainView>) -> Self {
        Self {
            name_in: cx.new(|cx| InputState::new(w, cx).placeholder("输入新文件名（暂停后修改）")),
            url_in: cx.new(|cx| InputState::new(w, cx).placeholder("输入新 http/https 直链")),
            rate_in: cx
                .new(|cx| InputState::new(w, cx).placeholder("单任务限速 KB/s（0 恢复默认）")),
            filled_name: None,
            filled_url: None,
            checksum: None,
            hashing: None,
            rate_cap: None,
            confirm_delete: None,
        }
    }

    fn clear_task(&mut self, id: &str) {
        if self.filled_name.as_ref().is_some_and(|(t, _)| t == id) {
            self.filled_name = None;
        }
        if self.filled_url.as_ref().is_some_and(|(t, _)| t == id) {
            self.filled_url = None;
        }
        if self.checksum.as_ref().is_some_and(|(t, _)| t == id) {
            self.checksum = None;
        }
        if self.hashing.as_deref() == Some(id) {
            self.hashing = None;
        }
        if self.rate_cap.as_ref().is_some_and(|(t, _)| t == id) {
            self.rate_cap = None;
        }
        if self.confirm_delete.as_deref() == Some(id) {
            self.confirm_delete = None;
        }
    }

    pub(super) fn any_input_focused(&self, w: &Window, cx: &App) -> bool {
        self.name_in.read(cx).focus_handle(cx).is_focused(w)
            || self.url_in.read(cx).focus_handle(cx).is_focused(w)
            || self.rate_in.read(cx).focus_handle(cx).is_focused(w)
    }
}

impl MainView {
    pub(super) fn task_panel(&self, idx: usize, cx: &mut Context<Self>) -> Div {
        let p = Palette::of(self.dark);
        let dark = self.dark;
        let Some(rec) = self.records.get(idx) else {
            return panel(&p).child(
                div()
                    .text_xs()
                    .text_color(rgb(p.muted))
                    .child("任务不存在或已移除"),
            );
        };
        let id = rec.id.clone();
        let status = rec.status;
        let priority = rec.priority;
        let mut quick = line()
            .child(
                btn(
                    format!("ops-open-{id}"),
                    "打开所在目录",
                    false,
                    dark,
                    cx,
                    {
                        let tid = id.clone();
                        move |s, _w, _cx| s.ops_open_dir(&tid)
                    },
                )
                .icon(LucideIcon::FolderOpen)
                .small(),
            )
            .child(
                btn(format!("ops-copy-{id}"), "复制链接", false, dark, cx, {
                    let tid = id.clone();
                    move |s, _w, cx| s.ops_copy_url(&tid, cx)
                })
                .icon(LucideIcon::Copy)
                .small(),
            )
            .child(
                btn(format!("ops-load-{id}"), "载入当前", false, dark, cx, {
                    let tid = id.clone();
                    move |s, w, cx| s.ops_load_current(&tid, w, cx)
                })
                .icon(LucideIcon::RefreshCw)
                .small(),
            );
        if status == 4 {
            quick = quick.child(
                btn(format!("ops-sha-{id}"), "计算 SHA256", false, dark, cx, {
                    let tid = id.clone();
                    move |s, _w, _cx| s.ops_checksum(&tid)
                })
                .icon(LucideIcon::CheckCheck)
                .small(),
            );
        }
        let mut root = div()
            .flex()
            .flex_col()
            .gap_2()
            .text_color(rgb(p.fg))
            .child(field_label("快捷与高级操作", &p))
            .child(quick);
        if self.ops.hashing.as_deref() == Some(id.as_str()) {
            root = root.child(
                div()
                    .text_xs()
                    .text_color(rgb(p.active_bar))
                    .child("正在计算 SHA256 校验和..."),
            );
        } else if let Some((_, hash)) = self.ops.checksum.as_ref().filter(|(t, _)| t == &id) {
            let hash_copy = hash.clone();
            root = root.child(
                line()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .font_family(MONO_FONT)
                            .text_size(px(11.5))
                            .text_color(rgb(p.done_bar))
                            .child(format!("SHA256: {hash}")),
                    )
                    .child(btn(
                        format!("ops-copy-sha-{id}"),
                        "复制校验和",
                        false,
                        dark,
                        cx,
                        move |s, _w, cx| {
                            cx.write_to_clipboard(ClipboardItem::new_string(hash_copy.clone()));
                            s.notice = "已复制 SHA256 校验和".into();
                        },
                    )),
            );
        }
        root = root
            .child(
                line()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(field_input_compact(&self.ops.name_in, dark)),
                    )
                    .child(
                        btn(format!("ops-rename-{id}"), "重命名", false, dark, cx, {
                            let tid = id.clone();
                            move |s, w, cx| s.ops_rename(&tid, w, cx)
                        })
                        .icon(LucideIcon::PenLine)
                        .small()
                        .h(px(30.))
                        .w(px(82.)),
                    ),
            )
            .child(
                line()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(field_input_compact(&self.ops.url_in, dark)),
                    )
                    .child(
                        btn(format!("ops-url-{id}"), "更新链接", false, dark, cx, {
                            let tid = id.clone();
                            move |s, w, cx| s.ops_update_url(&tid, w, cx)
                        })
                        .icon(LucideIcon::Link)
                        .small()
                        .h(px(30.))
                        .w(px(82.)),
                    ),
            );
        if status == 1 {
            root = root.child(
                div()
                    .text_xs()
                    .text_color(rgb(p.muted))
                    .child("提示：下载中任务需先暂停再重命名或更换链接"),
            );
        }
        root.child(self.ops_queue_row(&id, status, priority, &p, cx))
            .child(self.ops_rate_box(&id, status, &p, cx))
            .child(self.ops_remove_box(&id, status, &p, cx))
    }

    fn ops_queue_row(
        &self,
        id: &str,
        status: usize,
        current_prio: i32,
        p: &Palette,
        cx: &mut Context<Self>,
    ) -> Div {
        let sel_idx = match current_prio {
            -1 => 0,
            1 => 2,
            _ => 1,
        };
        let tid_prio = id.to_string();
        let prio_tabs = TabBar::new(ElementId::Name(format!("ops-prio-{id}").into()))
            .segmented()
            .small()
            .selected_index(sel_idx)
            .on_click(cx.listener(move |s, ix: &usize, _, cx| {
                let (prio, label) = match *ix {
                    0 => (-1, "低优先"),
                    2 => (1, "高优先"),
                    _ => (0, "普通"),
                };
                s.ops_set_priority(&tid_prio, prio, label);
                cx.notify();
            }))
            .child(Tab::new().label("低优先"))
            .child(Tab::new().label("普通"))
            .child(Tab::new().label("高优先"));
        let mut row = line().child(field_label("优先级", p)).child(prio_tabs);
        if status == 2 {
            row = row.child(field_label("队列", p));
            for (dir, label) in [
                ("top", "置顶"),
                ("up", "上移"),
                ("down", "下移"),
                ("bottom", "置底"),
            ] {
                let tid = id.to_string();
                row = row.child(
                    btn(
                        format!("ops-move-{id}-{dir}"),
                        label,
                        false,
                        self.dark,
                        cx,
                        move |s, _w, _cx| s.ops_reorder(&tid, dir, label),
                    )
                    .small(),
                );
            }
        }
        row
    }

    fn ops_rate_box(&self, id: &str, status: usize, p: &Palette, cx: &mut Context<Self>) -> Div {
        if status != 1 {
            return div()
                .text_xs()
                .text_color(rgb(p.muted))
                .child("单任务限速：仅下载中任务可实时调整（外部下载不支持）");
        }
        let hint = match self.ops.rate_cap.as_ref().filter(|(t, _)| t == id) {
            Some((_, cap)) => format_rate(*cap),
            None => "单任务限速：点“载入当前”查看当前值，或直接输入 KB/s".into(),
        };
        let tid_set = id.to_string();
        let tid_clr = id.to_string();
        div()
            .flex()
            .flex_col()
            .gap_1()
            .child(div().text_xs().text_color(rgb(p.muted)).child(hint))
            .child(
                line()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(field_input_compact(&self.ops.rate_in, self.dark)),
                    )
                    .child(btn(
                        format!("ops-rate-set-{id}"),
                        "应用限速",
                        true,
                        self.dark,
                        cx,
                        move |s, _w, cx| s.ops_apply_rate(&tid_set, false, cx),
                    ))
                    .child(btn(
                        format!("ops-rate-clr-{id}"),
                        "解除限速",
                        false,
                        self.dark,
                        cx,
                        move |s, _w, cx| s.ops_apply_rate(&tid_clr, true, cx),
                    )),
            )
    }

    fn ops_remove_box(&self, id: &str, status: usize, p: &Palette, cx: &mut Context<Self>) -> Div {
        if !is_safe_idle(status) {
            return div()
                .text_xs()
                .text_color(rgb(p.muted))
                .child("移除记录：请先暂停或取消任务，仅空闲态可安全移除");
        }
        if self.ops.confirm_delete.as_deref() == Some(id) {
            let effect = if status == 4 {
                "确认移除记录？将删除数据库记录并清理临时残留（.dlctrl / .dlpart / dl-tmp），不会删除已完成文件。"
            } else {
                "确认移除记录？将删除数据库记录并清理断点临时文件（.dlpart / .dlctrl / dl-tmp），不会触碰已有成品文件。"
            };
            let tid_ok = id.to_string();
            return div()
                .flex()
                .flex_col()
                .gap_2()
                .p_2()
                .rounded_md()
                .border_1()
                .border_color(rgb(p.border))
                .bg(rgb(p.header))
                .child(div().text_xs().text_color(rgb(p.fg)).child(effect))
                .child(
                    line()
                        .child(btn_danger(
                            format!("ops-del-ok-{id}"),
                            "确认移除",
                            true,
                            self.dark,
                            cx,
                            move |s, _w, _cx| s.ops_confirm_remove(&tid_ok),
                        ))
                        .child(btn(
                            format!("ops-del-no-{id}"),
                            "取消",
                            false,
                            self.dark,
                            cx,
                            |s, _w, _cx| s.ops.confirm_delete = None,
                        )),
                );
        }
        let tid = id.to_string();
        line()
            .child(
                btn_danger(
                    format!("ops-del-arm-{id}"),
                    "移除记录",
                    false,
                    self.dark,
                    cx,
                    move |s, _w, _cx| {
                        let idle = s
                            .records
                            .iter()
                            .find(|r| r.id == tid)
                            .is_some_and(|r| is_safe_idle(r.status));
                        if idle {
                            s.ops.confirm_delete = Some(tid.clone());
                        } else {
                            s.notice = "仅暂停、完成、失败或已取消的任务可移除".into();
                        }
                    },
                )
                .icon(LucideIcon::Trash)
                .small(),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(rgb(p.muted))
                    .child("仅清理临时残留，不删除成品文件"),
            )
    }

    fn guard_queued(&mut self, ok: bool) {
        if !ok {
            self.notice = "后台任务忙或引擎未就绪，请稍后重试".into();
        }
    }

    pub(super) fn ops_open_dir(&mut self, id: &str) {
        let Some(rec) = self.records.iter().find(|r| r.id == id) else {
            self.notice = "任务已不存在".into();
            return;
        };
        let dir = rec.dir.trim().to_string();
        if dir.is_empty() {
            self.notice = "当前任务未记录输出目录".into();
            return;
        }
        let ok = self.job(move |_engine, ui| async move {
            let msg = match tokio::task::spawn_blocking(move || {
                let path = PathBuf::from(&dir);
                if !path.is_dir() {
                    return Err("目标路径不存在或不是有效目录".to_string());
                }
                open::that(&path).map_err(|e| format!("打开目录失败: {}", safe_err(e)))
            })
            .await
            {
                Ok(Ok(())) => "已打开所在目录".into(),
                Ok(Err(e)) => e,
                Err(e) => format!("打开目录异常: {}", safe_err(e)),
            };
            ui.post(move |s, _w, _cx| s.notice = msg);
        });
        self.guard_queued(ok);
    }

    pub(super) fn ops_copy_url(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(rec) = self.records.iter().find(|r| r.id == id) else {
            self.notice = "任务已不存在".into();
            return;
        };
        if rec.url.trim().is_empty() {
            self.notice = "当前任务没有可复制的链接".into();
            return;
        }
        cx.write_to_clipboard(ClipboardItem::new_string(rec.url.clone()));
        self.notice = "已复制下载链接".into();
    }

    fn ops_load_current(&mut self, id: &str, w: &mut Window, cx: &mut Context<Self>) {
        let Some(rec) = self.records.iter().find(|r| r.id == id) else {
            self.notice = "任务已不存在".into();
            return;
        };
        let (name, url, status) = (rec.name.clone(), rec.url.clone(), rec.status);
        self.ops
            .name_in
            .update(cx, |i, cx| i.set_value(name.clone(), w, cx));
        self.ops
            .url_in
            .update(cx, |i, cx| i.set_value(url.clone(), w, cx));
        self.ops.rate_in.update(cx, |i, cx| i.set_value("", w, cx));
        self.ops.filled_name = Some((id.to_string(), name));
        self.ops.filled_url = Some((id.to_string(), url));
        self.ops.confirm_delete = None;
        self.notice = "已载入当前任务信息".into();
        if status == 1 {
            let tid = id.to_string();
            let ok = self.job(move |engine, ui| async move {
                let cap = engine.task_rate(&tid);
                ui.post(move |s, _w, _cx| s.ops.rate_cap = Some((tid, cap)));
            });
            self.guard_queued(ok);
        }
    }

    fn ops_checksum(&mut self, id: &str) {
        let Some(rec) = self.records.iter().find(|r| r.id == id) else {
            self.notice = "任务已不存在".into();
            return;
        };
        if rec.status != 4 {
            self.notice = "仅已完成任务可计算 SHA256".into();
            return;
        }
        if self.ops.hashing.as_deref() == Some(id) {
            return;
        }
        let tid = id.to_string();
        self.ops.hashing = Some(tid.clone());
        self.notice = "正在计算 SHA256...".into();
        let ok = self.job(move |engine, ui| async move {
            let res = engine.compute_task_checksum(&tid, "sha256").await;
            ui.post(move |s, _w, _cx| {
                if s.ops.hashing.as_deref() == Some(tid.as_str()) {
                    s.ops.hashing = None;
                }
                match res {
                    Ok(hash) => {
                        s.ops.checksum = Some((tid, hash));
                        s.notice = "SHA256 校验计算完成".into();
                    }
                    Err(e) => s.notice = format!("SHA256 计算失败: {}", safe_err(e)),
                }
            });
        });
        if !ok {
            self.ops.hashing = None;
            self.guard_queued(false);
        }
    }

    fn ops_rename(&mut self, id: &str, w: &mut Window, cx: &mut Context<Self>) {
        let Some(rec) = self.records.iter().find(|r| r.id == id) else {
            self.notice = "任务已不存在".into();
            return;
        };
        if rec.status == 1 {
            self.notice = "请先暂停任务后再重命名".into();
            return;
        }
        let name = self.ops.name_in.read(cx).value().trim().to_string();
        if is_stale(self.ops.filled_name.as_ref(), id, &name) {
            self.ops.name_in.update(cx, |i, cx| i.set_value("", w, cx));
            self.ops.filled_name = None;
            self.notice = "文件名属于其他任务，已清空，请重新输入或载入当前".into();
            return;
        }
        if name.is_empty() {
            self.notice = "请输入新的文件名".into();
            return;
        }
        let tid = id.to_string();
        let ok = self.job(move |engine, ui| async move {
            let res = engine.rename_task(&tid, &name).await;
            ui.post(move |s, w, cx| match res {
                Ok(_) => {
                    if s.ops.name_in.read(cx).value().trim() == name.as_str() {
                        s.ops.name_in.update(cx, |i, cx| i.set_value("", w, cx));
                    }
                    s.ops.filled_name = None;
                    s.notice = "任务文件名已更新".into();
                    s.resync();
                }
                Err(e) => s.notice = format!("重命名失败: {}", safe_err(e)),
            });
        });
        self.guard_queued(ok);
    }

    fn ops_update_url(&mut self, id: &str, w: &mut Window, cx: &mut Context<Self>) {
        let Some(rec) = self.records.iter().find(|r| r.id == id) else {
            self.notice = "任务已不存在".into();
            return;
        };
        if rec.status == 1 {
            self.notice = "请先暂停任务后再更新链接".into();
            return;
        }
        let url = self.ops.url_in.read(cx).value().trim().to_string();
        if is_stale(self.ops.filled_url.as_ref(), id, &url) {
            self.ops.url_in.update(cx, |i, cx| i.set_value("", w, cx));
            self.ops.filled_url = None;
            self.notice = "链接属于其他任务，已清空，请重新输入或载入当前".into();
            return;
        }
        if url.is_empty() {
            self.notice = "请输入新的下载链接".into();
            return;
        }
        let tid = id.to_string();
        let ok = self.job(move |engine, ui| async move {
            let res = engine.update_task_url(&tid, &url).await;
            ui.post(move |s, w, cx| match res {
                Ok(_) => {
                    if s.ops.url_in.read(cx).value().trim() == url.as_str() {
                        s.ops.url_in.update(cx, |i, cx| i.set_value("", w, cx));
                    }
                    s.ops.filled_url = None;
                    s.notice = "下载链接已更新".into();
                    s.resync();
                }
                Err(e) => s.notice = format!("更新链接失败: {}", safe_err(e)),
            });
        });
        self.guard_queued(ok);
    }

    fn ops_set_priority(&mut self, id: &str, prio: i32, label: &'static str) {
        if !self.records.iter().any(|r| r.id == id) {
            self.notice = "任务已不存在".into();
            return;
        }
        let tid = id.to_string();
        let ok = self.job(move |engine, ui| async move {
            let res = engine.set_priority(&tid, prio).await;
            ui.post(move |s, _w, _cx| match res {
                Ok(_) => {
                    s.notice = format!("优先级已调整为{label}");
                    s.resync();
                }
                Err(e) => s.notice = format!("调整优先级失败: {}", safe_err(e)),
            });
        });
        self.guard_queued(ok);
    }

    fn ops_reorder(&mut self, id: &str, dir: &'static str, label: &'static str) {
        let Some(rec) = self.records.iter().find(|r| r.id == id) else {
            self.notice = "任务已不存在".into();
            return;
        };
        if rec.status != 2 {
            self.notice = "仅排队中任务可调整队列顺序".into();
            return;
        }
        let tid = id.to_string();
        let ok = self.job(move |engine, ui| async move {
            let res = engine.reorder_queue(&tid, dir).await;
            ui.post(move |s, _w, _cx| match res {
                Ok(()) => {
                    s.notice = format!("任务队列已{label}");
                    s.resync();
                }
                Err(e) => s.notice = format!("调整队列失败: {}", safe_err(e)),
            });
        });
        self.guard_queued(ok);
    }

    fn ops_apply_rate(&mut self, id: &str, clear: bool, cx: &mut Context<Self>) {
        let Some(rec) = self.records.iter().find(|r| r.id == id) else {
            self.notice = "任务已不存在".into();
            return;
        };
        if rec.status != 1 {
            self.notice = "仅下载中任务可调整单任务限速".into();
            return;
        }
        let rate = if clear {
            None
        } else {
            let raw = self.ops.rate_in.read(cx).value().trim().to_string();
            if raw.is_empty() {
                None
            } else {
                let Ok(kb) = raw.parse::<u64>() else {
                    self.notice = "限速请输入非负整数（单位 KB/s）".into();
                    return;
                };
                if kb == 0 {
                    None
                } else {
                    let Some(bps) = kb.checked_mul(1024) else {
                        self.notice = "限速数值超出范围".into();
                        return;
                    };
                    Some(bps)
                }
            }
        };
        let tid = id.to_string();
        let ok = self.job(move |engine, ui| async move {
            let res = engine.set_task_rate(&tid, rate).await;
            let cur = engine.task_rate(&tid);
            ui.post(move |s, w, cx| match res {
                Ok(()) => {
                    s.ops.rate_cap = Some((tid, cur));
                    if clear {
                        s.ops.rate_in.update(cx, |i, cx| i.set_value("", w, cx));
                    }
                    s.notice = format_rate(cur);
                    s.resync();
                }
                Err(e) => s.notice = format!("限速设置失败: {}", safe_err(e)),
            });
        });
        self.guard_queued(ok);
    }

    pub(super) fn ops_confirm_remove(&mut self, id: &str) {
        if self.ops.confirm_delete.as_deref() != Some(id) {
            return;
        }
        let Some(rec) = self.records.iter().find(|r| r.id == id) else {
            self.ops.clear_task(id);
            self.notice = "任务已不存在".into();
            return;
        };
        if !is_safe_idle(rec.status) {
            self.ops.confirm_delete = None;
            self.notice = "任务正在运行或排队，请先暂停/取消后再移除".into();
            return;
        }
        self.ops.confirm_delete = None;
        let tid = id.to_string();
        let ok = self.job(move |engine, ui| async move {
            let res = engine.remove(&tid).await;
            ui.post(move |s, _w, _cx| match res {
                Ok(true) => {
                    s.ops.clear_task(&tid);
                    s.notice = "已移除记录并清理临时残留（成品文件保留）".into();
                    s.removed(&tid);
                    s.go(0);
                }
                Ok(false) => {
                    s.ops.clear_task(&tid);
                    s.notice = "任务记录已不存在".into();
                    s.resync();
                }
                Err(e) => {
                    s.notice = format!("移除失败: {}", safe_err(e));
                    s.resync();
                }
            });
        });
        self.guard_queued(ok);
    }
}

fn is_safe_idle(status: usize) -> bool {
    matches!(status, 3..=6)
}

fn is_stale(filled: Option<&(String, String)>, id: &str, val: &str) -> bool {
    filled.is_some_and(|(tid, prev)| tid != id && prev.trim() == val)
}

fn format_rate(cap: Option<u64>) -> String {
    match cap {
        Some(bps) if bps > 0 => format!("当前单任务限速：{} KB/s", bps.div_ceil(1024)),
        _ => "当前单任务限速：默认/不限".into(),
    }
}

fn safe_err(err: impl std::fmt::Display) -> String {
    let raw = err.to_string();
    let mut out = String::with_capacity(raw.len());
    for (i, tok) in raw.split_whitespace().enumerate() {
        if i > 0 {
            out.push(' ');
        }
        let lower = tok.to_ascii_lowercase();
        if tok.contains("://")
            || lower.contains("token=")
            || lower.contains("secret=")
            || lower.contains("password=")
            || lower.contains("auth=")
            || lower.contains("sig=")
        {
            out.push_str("[已脱敏]");
        } else {
            out.push_str(tok);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::{format_rate, is_safe_idle, is_stale, safe_err};

    #[test]
    fn safe_idle_and_stale_checks() {
        assert!(!is_safe_idle(1));
        assert!(!is_safe_idle(2));
        for s in 3..=6 {
            assert!(is_safe_idle(s));
        }
        assert!(!is_safe_idle(7));

        let filled = ("t1".to_string(), "demo.zip".to_string());
        assert!(is_stale(Some(&filled), "t2", "demo.zip"));
        assert!(!is_stale(Some(&filled), "t1", "demo.zip"));
        assert!(!is_stale(Some(&filled), "t2", "other.zip"));
    }

    #[test]
    fn format_rate_and_safe_err_redaction() {
        assert_eq!(format_rate(None), "当前单任务限速：默认/不限");
        assert_eq!(format_rate(Some(0)), "当前单任务限速：默认/不限");
        assert_eq!(format_rate(Some(1025)), "当前单任务限速：2 KB/s");

        let msg = safe_err("io failed https://secret.test/x?sig=1 token=abc password=xyz");
        assert!(!msg.contains("secret.test"));
        assert!(!msg.contains("token=abc"));
        assert!(!msg.contains("password=xyz"));
        assert!(msg.contains("[已脱敏]"));
    }
}
