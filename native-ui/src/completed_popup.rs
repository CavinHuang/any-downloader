use super::*;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct CompletedFile {
    pub(crate) id: String,
    pub(crate) filename: String,
    pub(crate) dir: String,
    pub(crate) size: Option<u64>,
}

impl CompletedFile {
    pub(crate) fn from_record(rec: &Record) -> Self {
        Self {
            id: rec.id.clone(),
            filename: rec.name.clone(),
            dir: rec.dir.clone(),
            size: rec
                .total
                .filter(|&v| v > 0)
                .or((rec.downloaded > 0).then_some(rec.downloaded)),
        }
    }
}

#[derive(Debug, Default, Clone)]
pub(crate) struct CompletedQueue {
    pub(crate) files: Vec<CompletedFile>,
    pub(crate) selected: Option<String>,
}

impl CompletedQueue {
    pub(crate) fn push(&mut self, file: CompletedFile, select: bool) {
        if let Some(existing) = self.files.iter_mut().find(|item| item.id == file.id) {
            *existing = file.clone();
            if select || self.selected.is_none() {
                self.selected = Some(file.id);
            }
            return;
        }
        let id = file.id.clone();
        self.files.push(file);
        if select || self.selected.is_none() {
            self.selected = Some(id);
        }
    }

    pub(crate) fn select(&mut self, id: &str) {
        if self.files.iter().any(|item| item.id == id) {
            self.selected = Some(id.to_string());
        }
    }

    /// Returns `true` when the queue becomes empty after dismissing.
    pub(crate) fn dismiss(&mut self, id: Option<&str>) -> bool {
        match id {
            Some(target) => {
                self.files.retain(|item| item.id != target);
                if self.selected.as_deref() == Some(target) {
                    self.selected = self.files.first().map(|item| item.id.clone());
                }
            }
            None => {
                self.files.clear();
                self.selected = None;
            }
        }
        self.files.is_empty()
    }

    pub(crate) fn current(&self) -> Option<&CompletedFile> {
        let sel = self.selected.as_deref()?;
        self.files
            .iter()
            .find(|item| item.id == sel)
            .or_else(|| self.files.first())
    }
}

pub(super) struct CompletedPopup {
    main_window: AnyWindowHandle,
    main_view: WeakEntity<MainView>,
    dark: bool,
    queue: CompletedQueue,
}

impl CompletedPopup {
    pub(super) fn new(
        main_window: AnyWindowHandle,
        main_view: WeakEntity<MainView>,
        dark: bool,
        queue: CompletedQueue,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        sync_titlebar_theme(w, dark);
        w.set_window_title("下载完成 · Anything Downloader");
        desktop::show_window_raw(w);

        let main_close = main_view.clone();
        w.on_window_should_close(cx, move |_w, cx| {
            let main_c = main_close.clone();
            cx.defer(move |cx| {
                let _ = main_c.update(cx, |main, _| {
                    main.popups.completed = None;
                    main.popups.completed_opening = false;
                    main.popups.completed_queue.dismiss(None);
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
                this.dismiss_and_sync(None, w, cx);
            }
        })
        .detach();

        Self {
            main_window,
            main_view,
            dark,
            queue,
        }
    }

    pub(super) fn set_dark(&mut self, dark: bool) {
        self.dark = dark;
    }

    pub(super) fn sync_queue(&mut self, queue: CompletedQueue, cx: &mut Context<Self>) {
        self.queue = queue;
        cx.notify();
    }

    fn dismiss_and_sync(&mut self, id: Option<String>, w: &mut Window, cx: &mut Context<Self>) {
        let is_empty = self
            .main_view
            .update(cx, |main, _| {
                let empty = main.popups.completed_queue.dismiss(id.as_deref());
                if empty {
                    main.popups.completed = None;
                    main.popups.completed_opening = false;
                }
                (empty, main.popups.completed_queue.clone())
            })
            .ok();
        match is_empty {
            Some((false, next_q)) => {
                self.queue = next_q;
                cx.notify();
            }
            _ => {
                w.remove_window();
            }
        }
    }

    fn reveal_current(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(file) = self.queue.current().cloned() else {
            self.dismiss_and_sync(None, w, cx);
            return;
        };
        let dir = file.dir.clone();
        let name = file.filename.clone();
        let id = file.id.clone();
        if !dir.trim().is_empty() {
            let _ = self.main_view.update(cx, |main, _| {
                main.job(move |_eng, _ui| async move {
                    let _ = tokio::task::spawn_blocking(move || {
                        desktop::reveal_path_blocking(&dir, Some(&name))
                    })
                    .await;
                });
            });
        }
        self.dismiss_and_sync(Some(id), w, cx);
    }
}

impl Render for CompletedPopup {
    fn render(&mut self, _w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let _ = self.dark;
        let bg = cx.theme().muted;
        let fg = cx.theme().foreground;
        let muted = cx.theme().muted_foreground;
        let border = cx.theme().border;
        let header_bg = cx.theme().title_bar;
        let success = cx.theme().success;
        let view = cx.entity().clone();
        let batch = self.queue.files.len() > 1;
        let cur = self.queue.current().cloned();

        let title_bar = TitleBar::new().child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(img(brand_logo()).w(px(16.0)).h(px(16.0)).rounded(px(4.0)))
                .child(
                    Label::new("下载完成")
                        .text_size(px(12.5))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(fg),
                )
                .child(Tag::color(ColorName::Green).xsmall().child("独立浮窗")),
        );

        let mut header = div()
            .flex()
            .items_center()
            .justify_between()
            .gap_2()
            .px(px(16.0))
            .py(px(12.0))
            .bg(header_bg)
            .border_b_1()
            .border_color(border)
            .flex_shrink_0()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        Icon::new(LucideIcon::CircleCheck)
                            .size(px(20.0))
                            .text_color(success),
                    )
                    .child(
                        Label::new("下载已完成")
                            .text_size(px(16.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(fg),
                    ),
            );
        if batch {
            header = header.child(
                Tag::color(ColorName::Green)
                    .small()
                    .child(format!("共 {} 项", self.queue.files.len())),
            );
        }

        let mut body = div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .p(px(16.0))
            .gap(px(12.0))
            .overflow_y_scrollbar()
            .id("completed-popup-body");

        if batch {
            let mut pills = line();
            for item in &self.queue.files {
                let tid = item.id.clone();
                let active = cur.as_ref().is_some_and(|c| c.id == tid);
                let v = view.clone();
                let b = Button::new(ElementId::Name(format!("cp-done-item-{tid}").into()))
                    .label(item.filename.clone())
                    .small()
                    .on_click(move |_, _, cx| {
                        let id = tid.clone();
                        v.update(cx, |s, cx| {
                            s.queue.select(&id);
                            let _ = s.main_view.update(cx, |main, _| {
                                main.popups.completed_queue.select(&id);
                            });
                            cx.notify();
                        });
                    });
                pills = pills.child(if active { b.primary() } else { b });
            }
            body = body.child(pills);
        }

        if let Some(file) = &cur {
            let size_txt = file
                .size
                .map_or_else(|| "大小未知".to_string(), MainView::fmt_bytes);
            let dir_txt = if file.dir.trim().is_empty() {
                "默认下载目录".to_string()
            } else {
                file.dir.clone()
            };
            let full_path = if file.dir.trim().is_empty() {
                file.filename.clone()
            } else {
                Path::new(&file.dir)
                    .join(&file.filename)
                    .to_string_lossy()
                    .into_owned()
            };
            let info_card = panel(cx)
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_2()
                                .flex_1()
                                .min_w_0()
                                .child(
                                    Tag::secondary()
                                        .xsmall()
                                        .child(list::file_tag(&file.filename)),
                                )
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .truncate()
                                        .text_size(px(14.5))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(fg)
                                        .child(file.filename.clone()),
                                ),
                        )
                        .child(
                            Clipboard::new("cp-done-copy-path")
                                .value(full_path)
                                .label("复制路径")
                                .small(),
                        ),
                )
                .child(
                    DescriptionList::horizontal()
                        .bordered(false)
                        .columns(1)
                        .label_width(px(68.0))
                        .small()
                        .child(
                            DescriptionItem::new("文件大小").value(
                                div()
                                    .font_family(MONO_FONT)
                                    .text_size(px(12.5))
                                    .text_color(fg)
                                    .child(size_txt)
                                    .into_any_element(),
                            ),
                        )
                        .child(
                            DescriptionItem::new("保存目录").value(
                                div()
                                    .font_family(MONO_FONT)
                                    .text_size(px(12.0))
                                    .text_color(muted)
                                    .truncate()
                                    .child(dir_txt)
                                    .into_any_element(),
                            ),
                        ),
                );
            body = body.child(info_card);
        } else {
            body = body.child(
                panel(cx).child(
                    Label::new("当前无待展示的已完成文件。")
                        .text_sm()
                        .text_color(muted),
                ),
            );
        }

        let v_close = view.clone();
        let v_main = view.clone();
        let main_w = self.main_window;
        let left =
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(
                    Button::new("cp-done-close")
                        .label(if batch { "全部关闭" } else { "关闭" })
                        .on_click(move |_, w, cx| {
                            v_close.update(cx, |s, cx| s.dismiss_and_sync(None, w, cx));
                        }),
                )
                .child(Button::new("cp-done-main").label("打开主界面").on_click(
                    move |_, _, cx| {
                        let _ = main_w.update(cx, |_, w, _| {
                            desktop::show_window_raw(w);
                        });
                    },
                ));

        let mut right = div().flex().items_center().gap_2();
        if batch && let Some(file) = &cur {
            let v_skip = view.clone();
            let id_skip = file.id.clone();
            right = right.child(Button::new("cp-done-skip").label("忽略此项").on_click(
                move |_, w, cx| {
                    let id = id_skip.clone();
                    v_skip.update(cx, |s, cx| s.dismiss_and_sync(Some(id), w, cx));
                },
            ));
        }
        let v_reveal = v_main;
        right = right.child(
            Button::new("cp-done-reveal")
                .primary()
                .icon(LucideIcon::FolderOpen)
                .label("定位文件")
                .disabled(cur.is_none())
                .on_click(move |_, w, cx| {
                    v_reveal.update(cx, |s, cx| s.reveal_current(w, cx));
                }),
        );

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
            .child(right);

        let content = EffectTransition::new(std::time::Duration::from_millis(140))
            .ease(ease_out_cubic)
            .fade(0.92, 1.0)
            .slide_y(px(4.0), px(0.0))
            .apply(body, ("cp-done-body", self.queue.files.len()));

        div()
            .size_full()
            .font_family(UI_FONT)
            .bg(bg)
            .text_color(fg)
            .flex()
            .flex_col()
            .child(title_bar)
            .child(header)
            .child(content)
            .child(footer)
    }
}

impl MainView {
    pub(super) fn open_or_sync_completed_popup(&mut self, cx: &mut Context<Self>, raise: bool) {
        if self.service.is_none() || self.popups.completed_queue.files.is_empty() {
            return;
        }
        let Some(main_window) = self.popups.main_window else {
            return;
        };
        if let Some(h) = &self.popups.completed {
            let queue = self.popups.completed_queue.clone();
            let view = h.view.clone();
            let alive = h
                .window
                .update(cx, |_, w, cx| {
                    if raise {
                        desktop::show_window_raw(w);
                    }
                    view.update(cx, |v, cx| v.sync_queue(queue, cx));
                })
                .is_ok();
            if alive {
                return;
            }
            self.popups.completed = None;
        }
        if self.popups.completed_opening {
            return;
        }
        self.popups.completed_opening = true;
        let main_view = cx.entity().downgrade();
        let dark = self.dark;
        let queue = self.popups.completed_queue.clone();
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::centered(None, size(px(540.0), px(292.0)), cx)),
            window_min_size: Some(size(px(460.0), px(260.0))),
            focus: raise,
            show: true,
            ..TitleBar::window_options()
        };
        let open_task = gpui_kit::open_window(options, cx, move |w, cx| {
            cx.new(|cx| {
                CompletedPopup::new(main_window, main_view.clone(), dark, queue.clone(), w, cx)
            })
        });
        let main_done = cx.entity().downgrade();
        cx.spawn(async move |_, cx| {
            let res = open_task.await;
            cx.update(|cx| {
                let _ = main_done.update(cx, |main, cx| {
                    main.popups.completed_opening = false;
                    match res {
                        Ok((window, view)) => {
                            main.popups.completed = Some(popups::PopupHandle { window, view });
                            main.open_or_sync_completed_popup(cx, false);
                        }
                        _ => {
                            main.notice = "独立完成浮窗打开失败".into();
                        }
                    }
                });
            });
        })
        .detach();
    }

    pub(super) fn open_completed_popup_for_idx(&mut self, idx: usize, cx: &mut Context<Self>) {
        let Some(rec) = self.records.get(idx) else {
            return;
        };
        self.popups
            .completed_queue
            .push(CompletedFile::from_record(rec), true);
        self.open_or_sync_completed_popup(cx, true);
    }

    pub(super) fn dismiss_completed_task(&mut self, id: Option<&str>, cx: &mut Context<Self>) {
        let empty = self.popups.completed_queue.dismiss(id);
        if let Some(h) = self.popups.completed.take() {
            if empty {
                self.popups.completed_opening = false;
                let _ = h.window.update(cx, |_, w, _| w.remove_window());
            } else {
                let queue = self.popups.completed_queue.clone();
                let view = h.view.clone();
                let alive = h
                    .window
                    .update(cx, |_, _, cx| {
                        view.update(cx, |v, cx| v.sync_queue(queue, cx));
                    })
                    .is_ok();
                if alive {
                    self.popups.completed = Some(h);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{CompletedFile, CompletedQueue};

    fn mk_file(id: &str, name: &str) -> CompletedFile {
        CompletedFile {
            id: id.into(),
            filename: name.into(),
            dir: "/tmp/dl".into(),
            size: Some(1024),
        }
    }

    #[test]
    fn completed_queue_dedups_preserves_selection_and_dismisses() {
        let mut q = CompletedQueue::default();
        q.push(mk_file("a", "alpha.zip"), false);
        q.push(mk_file("b", "beta.zip"), false);
        q.push(mk_file("a", "alpha-new.zip"), false);
        assert_eq!(q.files.len(), 2);
        assert_eq!(q.selected.as_deref(), Some("a"));
        assert_eq!(q.current().unwrap().filename, "alpha-new.zip");

        q.select("b");
        assert_eq!(q.selected.as_deref(), Some("b"));
        assert!(!q.dismiss(Some("a")));
        assert_eq!(q.selected.as_deref(), Some("b"));
        assert!(q.dismiss(Some("b")));
        assert!(q.files.is_empty());
        assert!(q.selected.is_none());
    }
}
