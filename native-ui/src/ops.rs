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
    }

    pub(super) fn any_input_focused(&self, w: &Window, cx: &App) -> bool {
        self.name_in.read(cx).focus_handle(cx).is_focused(w)
            || self.url_in.read(cx).focus_handle(cx).is_focused(w)
            || self.rate_in.read(cx).focus_handle(cx).is_focused(w)
    }
}

impl MainView {
    pub(super) fn task_panel(&self, idx: usize, cx: &mut Context<Self>) -> Div {
        let fg = cx.theme().foreground;
        let muted = cx.theme().muted_foreground;
        let primary = cx.theme().primary;
        let success = cx.theme().success;
        let Some(rec) = self.records.get(idx) else {
            return div().child(Label::new("任务不存在或已移除").text_xs().text_color(muted));
        };
        let id = rec.id.clone();
        let status = rec.status;
        let priority = rec.priority;
        let mut quick = line()
            .child(
                btn(format!("ops-open-{id}"), "打开所在目录", false, cx, {
                    let tid = id.clone();
                    move |s, _w, _cx| s.ops_open_dir(&tid)
                })
                .icon(LucideIcon::FolderOpen)
                .small(),
            )
            .child(
                btn(format!("ops-copy-{id}"), "复制链接", false, cx, {
                    let tid = id.clone();
                    move |s, _w, cx| s.ops_copy_url(&tid, cx)
                })
                .icon(LucideIcon::Copy)
                .small(),
            )
            .child(
                btn(format!("ops-load-{id}"), "载入当前", false, cx, {
                    let tid = id.clone();
                    move |s, w, cx| s.ops_load_current(&tid, w, cx)
                })
                .icon(LucideIcon::RefreshCw)
                .small(),
            );
        if status == 4 {
            quick = quick.child(
                btn(format!("ops-sha-{id}"), "计算 SHA256", false, cx, {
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
            .gap(px(12.0))
            .text_color(fg)
            .child(field_label("快捷与高级操作", cx))
            .child(quick);
        if self.ops.hashing.as_deref() == Some(id.as_str()) {
            root = root.child(
                Label::new("正在计算 SHA256 校验和...")
                    .text_xs()
                    .text_color(primary),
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
                            .text_color(success)
                            .child(format!("SHA256: {hash}")),
                    )
                    .child(
                        Clipboard::new(format!("ops-copy-sha-{id}"))
                            .value(hash_copy)
                            .label("复制校验和")
                            .small(),
                    ),
            );
        }
        root = root
            .child(
                line()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(field_input(&self.ops.name_in).small()),
                    )
                    .child(
                        btn(format!("ops-rename-{id}"), "重命名", false, cx, {
                            let tid = id.clone();
                            move |s, w, cx| s.ops_rename(&tid, w, cx)
                        })
                        .icon(LucideIcon::PenLine)
                        .small()
                        .w(px(96.)),
                    ),
            )
            .child(
                line()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(field_input(&self.ops.url_in).small()),
                    )
                    .child(
                        btn(format!("ops-url-{id}"), "更新链接", false, cx, {
                            let tid = id.clone();
                            move |s, w, cx| s.ops_update_url(&tid, w, cx)
                        })
                        .icon(LucideIcon::Link)
                        .small()
                        .w(px(96.)),
                    ),
            );
        if status == 1 {
            root = root.child(
                Label::new("提示：下载中任务需先暂停再重命名或更换链接")
                    .text_xs()
                    .text_color(muted),
            );
        }
        root.child(self.ops_queue_row(&id, status, priority, cx))
            .child(self.ops_rate_box(&id, status, cx))
            .child(self.ops_remove_box(&id, status, cx))
    }

    fn ops_queue_row(
        &self,
        id: &str,
        status: usize,
        current_prio: i32,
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
        let mut row = line().child(field_label("优先级", cx)).child(prio_tabs);
        if status == 2 {
            row = row.child(field_label("队列", cx));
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
                        cx,
                        move |s, _w, _cx| s.ops_reorder(&tid, dir, label),
                    )
                    .small(),
                );
            }
        }
        row
    }

    fn ops_rate_box(&self, id: &str, status: usize, cx: &mut Context<Self>) -> Div {
        let muted = cx.theme().muted_foreground;
        if status != 1 {
            return div().child(
                Label::new("单任务限速：仅下载中任务可实时调整（外部下载不支持）")
                    .text_xs()
                    .text_color(muted),
            );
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
            .child(Label::new(hint).text_xs().text_color(muted))
            .child(
                line()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(field_input(&self.ops.rate_in).small()),
                    )
                    .child(
                        btn(
                            format!("ops-rate-set-{id}"),
                            "应用限速",
                            true,
                            cx,
                            move |s, _w, cx| s.ops_apply_rate(&tid_set, false, cx),
                        )
                        .small(),
                    )
                    .child(
                        btn(
                            format!("ops-rate-clr-{id}"),
                            "解除限速",
                            false,
                            cx,
                            move |s, _w, cx| s.ops_apply_rate(&tid_clr, true, cx),
                        )
                        .small(),
                    ),
            )
    }

    fn ops_remove_box(&self, id: &str, status: usize, cx: &mut Context<Self>) -> Div {
        let muted = cx.theme().muted_foreground;
        if !is_safe_idle(status) {
            return div().child(
                Label::new("移除记录：请先暂停或取消任务，仅空闲态可安全移除")
                    .text_xs()
                    .text_color(muted),
            );
        }
        let tid = id.to_string();
        line()
            .child(
                btn_danger(
                    format!("ops-del-arm-{id}"),
                    "移除记录",
                    false,
                    cx,
                    move |s, w, cx| s.ops_open_remove_dialog(&tid, w, cx),
                )
                .icon(LucideIcon::Trash)
                .small(),
            )
            .child(
                Label::new("仅清理临时残留，不删除成品文件")
                    .text_xs()
                    .text_color(muted),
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
        let name = Some(rec.name.clone());
        if dir.is_empty() {
            self.notice = "当前任务未记录输出目录".into();
            return;
        }
        let ok = self.job(move |_engine, ui| async move {
            let msg = match tokio::task::spawn_blocking(move || {
                if !PathBuf::from(&dir).is_dir() {
                    return Err("目标路径不存在或不是有效目录".to_string());
                }
                if desktop::reveal_path_blocking(&dir, name.as_deref()) {
                    Ok(())
                } else {
                    Err("打开目录失败".to_string())
                }
            })
            .await
            {
                Ok(Ok(())) => "已在文件管理器中定位文件/目录".into(),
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
        let prio = rec.priority;
        let tid = id.to_string();
        let ok = self.job(move |engine, ui| async move {
            let res = if dir == "top" {
                engine
                    .reorder_queue(&tid, "top")
                    .await
                    .map_err(|e| e.to_string())
            } else {
                match engine.list_tasks(Some(dl_model::TaskStatus::Queued)).await {
                    Ok(queued) => {
                        let same_prio: Vec<String> = queued
                            .into_iter()
                            .filter(|t| t.priority == prio)
                            .map(|t| t.id)
                            .collect();
                        let target = compute_reordered_dir(&same_prio, &tid, dir);
                        apply_order_via_top(&engine, &target).await
                    }
                    Err(e) => Err(e.to_string()),
                }
            };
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

    pub(super) fn ops_reorder_drag(&mut self, src_id: String, dst_id: String) {
        if src_id == dst_id {
            return;
        }
        let Some(src) = self.records.iter().find(|r| r.id == src_id) else {
            return;
        };
        let Some(dst) = self.records.iter().find(|r| r.id == dst_id) else {
            return;
        };
        if src.status != 2 || dst.status != 2 {
            self.notice = "仅排队中任务可拖拽调整队列顺序".into();
            return;
        }
        if src.priority != dst.priority {
            self.notice = "仅支持同优先级排队任务内拖拽排序".into();
            return;
        }
        let prio = src.priority;
        let ok = self.job(move |engine, ui| async move {
            let res = match engine.list_tasks(Some(dl_model::TaskStatus::Queued)).await {
                Ok(queued) => {
                    let same_prio: Vec<String> = queued
                        .into_iter()
                        .filter(|t| t.priority == prio)
                        .map(|t| t.id)
                        .collect();
                    let target = compute_reordered_ids(&same_prio, &src_id, &dst_id);
                    apply_order_via_top(&engine, &target).await
                }
                Err(e) => Err(e.to_string()),
            };
            ui.post(move |s, _w, _cx| match res {
                Ok(()) => {
                    s.notice = "已通过拖拽调整队列顺序".into();
                    s.resync();
                }
                Err(e) => s.notice = format!("拖拽调整队列失败: {}", safe_err(e)),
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

    pub(super) fn ops_open_remove_dialog(
        &mut self,
        id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(rec) = self.records.iter().find(|r| r.id == id) else {
            self.notice = "任务已不存在".into();
            return;
        };
        if !is_safe_idle(rec.status) {
            self.notice = "仅暂停、完成、失败或已取消的任务可移除".into();
            return;
        }
        let desc = if rec.status == 4 {
            "将删除数据库记录并清理临时残留（.dlctrl / .dlpart / dl-tmp），不会删除已完成成品文件。"
        } else {
            "将删除数据库记录并清理断点临时文件（.dlpart / .dlctrl / dl-tmp），不会触碰已有成品文件。"
        };
        let tid = id.to_string();
        let weak = cx.entity().downgrade();
        window.open_alert_dialog(cx, move |alert, _, _| {
            let wk = weak.clone();
            let id_ok = tid.clone();
            alert
                .confirm()
                .centered()
                .title("确认移除记录")
                .description(desc)
                .ok_text("确认移除")
                .ok_variant(ButtonVariant::Danger)
                .cancel_text("返回")
                .on_ok(move |_, _, cx| {
                    let _ = wk.update(cx, |s, cx| {
                        s.ops_confirm_remove(&id_ok);
                        cx.notify();
                    });
                    true
                })
        });
    }

    pub(super) fn ops_confirm_remove(&mut self, id: &str) {
        let Some(rec) = self.records.iter().find(|r| r.id == id) else {
            self.ops.clear_task(id);
            self.notice = "任务已不存在".into();
            return;
        };
        if !is_safe_idle(rec.status) {
            self.notice = "任务正在运行或排队，请先暂停/取消后再移除".into();
            return;
        }
        let tid = id.to_string();
        let ok = self.job(move |engine, ui| async move {
            let res = engine.remove(&tid).await;
            ui.post(move |s, _w, cx| match res {
                Ok(true) => {
                    s.ops.clear_task(&tid);
                    s.notice = "已移除记录并清理临时残留（成品文件保留）".into();
                    s.dismiss_completed_task(Some(&tid), cx);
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

pub(crate) fn compute_reordered_ids(
    ordered_same_prio: &[String],
    src_id: &str,
    dst_id: &str,
) -> Vec<String> {
    let mut out = ordered_same_prio.to_vec();
    let Some(src_idx) = out.iter().position(|id| id == src_id) else {
        return out;
    };
    let Some(dst_idx) = out.iter().position(|id| id == dst_id) else {
        return out;
    };
    if src_idx == dst_idx {
        return out;
    }
    let moved = out.remove(src_idx);
    out.insert(dst_idx, moved);
    out
}

pub(crate) fn compute_reordered_dir(
    ordered_same_prio: &[String],
    id: &str,
    dir: &str,
) -> Vec<String> {
    let mut out = ordered_same_prio.to_vec();
    let Some(idx) = out.iter().position(|x| x == id) else {
        return out;
    };
    match dir {
        "top" if idx > 0 => {
            let moved = out.remove(idx);
            out.insert(0, moved);
        }
        "up" if idx > 0 => {
            out.swap(idx, idx - 1);
        }
        "down" if idx + 1 < out.len() => {
            out.swap(idx, idx + 1);
        }
        "bottom" if idx + 1 < out.len() => {
            let moved = out.remove(idx);
            out.push(moved);
        }
        _ => {}
    }
    out
}

/// Applies an exact same-priority queue order using `Engine::reorder_queue(id, "top")` in reverse.
/// Avoids relying on `dl-engine`'s `"up"` / `"down"` swap branch (which is inverted when
/// `queue_order` values already differ) while keeping `crates/dl-engine` unchanged.
pub(crate) async fn apply_order_via_top(
    engine: &Engine,
    target_order: &[String],
) -> Result<(), String> {
    for id in target_order.iter().rev() {
        engine
            .reorder_queue(id, "top")
            .await
            .map_err(|e| e.to_string())?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{
        compute_reordered_dir, compute_reordered_ids, format_rate, is_safe_idle, is_stale, safe_err,
    };

    #[test]
    fn compute_reordered_handles_drag_and_directions() {
        let ids: Vec<String> = ["a", "b", "c", "d"]
            .into_iter()
            .map(ToOwned::to_owned)
            .collect();
        assert_eq!(
            compute_reordered_ids(&ids, "c", "a"),
            vec!["c", "a", "b", "d"]
        );
        assert_eq!(
            compute_reordered_ids(&ids, "d", "b"),
            vec!["a", "d", "b", "c"]
        );
        assert_eq!(
            compute_reordered_ids(&ids, "a", "d"),
            vec!["b", "c", "d", "a"]
        );
        assert_eq!(compute_reordered_ids(&ids, "b", "b"), ids);
        assert_eq!(compute_reordered_ids(&ids, "x", "b"), ids);

        assert_eq!(
            compute_reordered_dir(&ids, "c", "top"),
            vec!["c", "a", "b", "d"]
        );
        assert_eq!(
            compute_reordered_dir(&ids, "c", "up"),
            vec!["a", "c", "b", "d"]
        );
        assert_eq!(
            compute_reordered_dir(&ids, "b", "down"),
            vec!["a", "c", "b", "d"]
        );
        assert_eq!(
            compute_reordered_dir(&ids, "a", "bottom"),
            vec!["b", "c", "d", "a"]
        );
    }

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
