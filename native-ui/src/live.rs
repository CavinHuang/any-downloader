use super::*;

pub(super) type UiUpdate =
    Box<dyn FnOnce(&mut MainView, &mut Window, &mut Context<MainView>) + Send>;

#[derive(Clone)]
pub(super) struct UiTx(pub(super) async_channel::Sender<UiUpdate>);

impl UiTx {
    pub(super) fn post(
        &self,
        f: impl FnOnce(&mut MainView, &mut Window, &mut Context<MainView>) + Send + 'static,
    ) {
        let _ = self.0.try_send(Box::new(f));
    }
}

pub(super) fn live_page(title: &'static str, subtitle: &str, body: Div, p: &Palette) -> AnyElement {
    super::flows::page_frame(
        title,
        title,
        subtitle.to_string(),
        div(),
        "",
        p,
        vec![
            body.flex()
                .flex_col()
                .gap_3()
                .flex_shrink_0()
                .into_any_element(),
        ],
    )
    .into_any_element()
}

pub(super) fn panel(p: &Palette) -> Div {
    div()
        .flex()
        .flex_col()
        .gap(px(10.0))
        .p(px(14.0))
        .rounded(px(10.0))
        .border_1()
        .border_color(rgb(p.border))
        .bg(rgb(p.card))
        .text_color(rgb(p.fg))
}

pub(super) fn line() -> Div {
    div().flex().flex_row().items_center().gap_2().flex_wrap()
}

impl MainView {
    pub(super) fn drain_ui(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let mut applied = false;
        for _ in 0..64 {
            let Ok(update) = self.replies.try_recv() else {
                break;
            };
            update(self, w, cx);
            applied = true;
        }
        if applied {
            cx.notify();
        }
    }

    pub(super) fn job<F, Fut>(&mut self, f: F) -> bool
    where
        F: FnOnce(Engine, UiTx) -> Fut + Send + 'static,
        Fut: std::future::Future<Output = ()> + Send + 'static,
    {
        let Some(service) = self.service.as_ref() else {
            self.notice = "后台服务未就绪".into();
            return false;
        };
        let ui = self.ui.clone();
        let action = Action::Job(Box::new(move |engine| {
            drop(tokio::spawn(f(engine, ui)));
        }));
        if service.send(action).is_ok() {
            true
        } else {
            self.notice = "后台任务派发失败".into();
            false
        }
    }

    pub(super) fn resync(&self) {
        let Some(service) = self.service.as_ref() else {
            return;
        };
        let _ = service.send(Action::Resync);
    }

    pub(super) fn removed(&mut self, id: &str) {
        let pos = self
            .index
            .get(id)
            .copied()
            .filter(|&i| self.records.get(i).is_some_and(|r| r.id == id))
            .or_else(|| self.records.iter().position(|r| r.id == id));
        if let Some(pos) = pos {
            self.records.remove(pos);
            if pos < self.tasks.len() {
                self.tasks.remove(pos);
            }
            self.index.clear();
            for (idx, record) in self.records.iter().enumerate() {
                self.index.insert(record.id.clone(), idx);
            }
            self.selected.clear();
            self.confirm = None;
            self.detail = None;
            self.popups.targets.remove(id);
            self.refresh();
        } else {
            self.index.remove(id);
        }
        if let Some(service) = self.service.as_ref() {
            let _ = service.send(Action::Forget(id.to_string()));
        }
    }
}
