const STATUS: [&str; 7] = ["全部", "进行中", "排队", "暂停", "完成", "失败", "取消"];

fn init_app_theme(cx: &mut App, initial_dark: bool) {
    let reg = ThemeRegistry::global_mut(cx);
    reg.load_themes_from_str(include_str!("theme.json"))
        .expect("embedded theme.json must be valid");
    let light_cfg = reg
        .themes()
        .get("Anything Light")
        .cloned()
        .map(|base| {
            let mut cfg = (*base).clone();
            cfg.font_family = Some(UI_FONT.into());
            cfg.mono_font_family = Some(MONO_FONT.into());
            std::rc::Rc::new(cfg)
        })
        .expect("missing Anything Light theme");
    let dark_cfg = reg
        .themes()
        .get("Anything Dark")
        .cloned()
        .map(|base| {
            let mut cfg = (*base).clone();
            cfg.font_family = Some(UI_FONT.into());
            cfg.mono_font_family = Some(MONO_FONT.into());
            std::rc::Rc::new(cfg)
        })
        .expect("missing Anything Dark theme");
    Theme::update(cx, |theme| {
        theme.light_theme = light_cfg;
        theme.dark_theme = dark_cfg;
    });
    Theme::change(
        if initial_dark {
            ThemeMode::Dark
        } else {
            ThemeMode::Light
        },
        None,
        cx,
    );
    sync_notification_settings(cx);
}

fn sync_notification_settings(cx: &mut App) {
    Theme::update(cx, |theme| {
        theme.notification.placement = Anchor::BottomRight;
        theme.notification.margins.bottom = px(42.0);
        theme.notification.margins.right = px(14.0);
    });
}

fn apply_app_theme(dark: bool, window: Option<&mut Window>, cx: &mut App) {
    let mode = if dark {
        ThemeMode::Dark
    } else {
        ThemeMode::Light
    };
    if let Some(w) = window.as_deref() {
        sync_titlebar_theme(w, dark);
    }
    Theme::change(mode, window, cx);
    sync_notification_settings(cx);
}

fn field_input(state: &Entity<InputState>) -> Input {
    Input::new(state).cleanable(true)
}

fn path_input(state: &Entity<InputState>) -> Input {
    Input::new(state)
}

fn panel_box(cx: &App) -> GroupBox {
    let mut surface = div()
        .border_1()
        .border_color(cx.theme().border)
        .p(px(16.0))
        .gap(px(14.0))
        .rounded(cx.theme().radius_lg);
    let st = surface.style().clone();
    GroupBox::new().fill().content_style(st)
}

fn field_label(text: impl Into<SharedString>, cx: &App) -> Label {
    Label::new(text)
        .text_size(px(12.5))
        .font_weight(FontWeight::MEDIUM)
        .text_color(cx.theme().secondary_foreground)
}

fn helper_text(text: impl Into<SharedString>, cx: &App) -> Label {
    Label::new(text)
        .text_size(px(11.5))
        .text_color(cx.theme().muted_foreground)
}

#[derive(Clone)]
struct Item {
    name: String,
    url: String,
    percent: u8,
    status: usize,
}

struct BenchState {
    started: std::time::Instant,
    first_frame_ms: Option<f64>,
    bench_start: Option<std::time::Instant>,
    last_frame: Option<std::time::Instant>,
    last_tick: Option<std::time::Instant>,
    frames_ms: Vec<f64>,
    ticks: u64,
    scroll_idx: usize,
    active_count: usize,
    duration_secs: u64,
    out: Option<PathBuf>,
    done: bool,
}

struct MainView {
    ui: UiTx,
    replies: async_channel::Receiver<UiUpdate>,
    net: net::State,
    capture: capture::State,
    prefs: prefs::State,
    desktop: desktop::State,
    ops: ops::State,
    bridge: bridge::State,
    remote: remote::State,
    popups: popups::State,
    log_dir: PathBuf,
    bench: Option<BenchState>,
    tasks: Vec<Item>,
    matched: Vec<usize>,
    counts: [usize; 7],
    selected: std::collections::BTreeSet<usize>,
    page: usize,
    filter: usize,
    sort: usize,
    compact: bool,
    detail: Option<usize>,
    dark: bool,
    query: String,
    content_search_seq: u64,
    content_search_busy: bool,
    content_hits: std::collections::HashSet<String>,
    scroll: UniformListScrollHandle,
    input: Entity<InputState>,
    quick_link: Entity<InputState>,
    link: Entity<InputState>,
    dir: Entity<InputState>,
    proxy: Entity<InputState>,
    sidebar_collapsed: bool,
    last_clicked_pos: Option<usize>,
    _enter_subs: Vec<Subscription>,
    tab: usize,
    flags: [bool; 16],
    limit: usize,
    segments: usize,
    probe: usize,
    service_rounds: [usize; 12],
    speed_round: usize,
    bridge_round: usize,
    notice: String,
    service: Option<Service>,
    records: Vec<Record>,
    index: std::collections::HashMap<String, usize>,
    _input_sub: Subscription,
}

fn btn(
    id: impl Into<SharedString>,
    label: impl Into<SharedString>,
    primary: bool,
    cx: &mut Context<MainView>,
    action: impl Fn(&mut MainView, &mut Window, &mut Context<MainView>) + 'static,
) -> Button {
    let b = Button::new(ElementId::Name(id.into()))
        .label(label)
        .on_click(cx.listener(move |this, _, window, cx| {
            action(this, window, cx);
            cx.notify();
        }));
    if primary { b.primary() } else { b }
}

fn btn_icon(
    id: impl Into<SharedString>,
    icon: LucideIcon,
    label: impl Into<SharedString>,
    primary: bool,
    cx: &mut Context<MainView>,
    action: impl Fn(&mut MainView, &mut Window, &mut Context<MainView>) + 'static,
) -> Button {
    btn(id, label, primary, cx, action).icon(icon)
}

fn btn_danger(
    id: impl Into<SharedString>,
    label: impl Into<SharedString>,
    filled: bool,
    cx: &mut Context<MainView>,
    action: impl Fn(&mut MainView, &mut Window, &mut Context<MainView>) + 'static,
) -> Button {
    let b = Button::new(ElementId::Name(id.into()))
        .label(label)
        .danger()
        .on_click(cx.listener(move |this, _, window, cx| {
            action(this, window, cx);
            cx.notify();
        }));
    if filled { b } else { b.outline() }
}

fn toast(msg: impl Into<SharedString>, warn: bool, window: &mut Window, cx: &mut App) {
    let note = if warn {
        Notification::warning(msg)
    } else {
        Notification::success(msg)
    }
    .placement(Anchor::BottomRight);
    window.push_notification(note, cx);
}

impl MainView {
    fn new(cfg: Config, window: &mut Window, cx: &mut Context<Self>) -> Self {
        apply_app_theme(cfg.dark, Some(window), cx);

        let hosts = [
            "cdn.anything.local/releases",
            "mirrors.anything.local/pkg",
            "files.anything.local/media",
            "dl.anything.local/archive",
        ];
        let mix = [4usize, 2, 3, 5, 6, 4, 2, 3, 4];
        let mut idle = 0usize;
        let service = if cfg.demo {
            None
        } else {
            Some(Service::start(service::root()))
        };
        let tasks = if cfg.demo {
            demo::fixtures(cfg.count, cfg.active, cfg.seed)
                .into_iter()
                .enumerate()
                .map(|(i, t)| {
                    let (status, percent) = if t.active {
                        (1, t.percent.min(99))
                    } else {
                        let st = mix[idle % mix.len()];
                        idle += 1;
                        let pct = match st {
                            4 => 100,
                            2 => 0,
                            3 => {
                                if t.percent == 0 || t.percent >= 100 {
                                    35 + ((i * 17) % 50) as u8
                                } else {
                                    t.percent
                                }
                            }
                            5 => {
                                if t.percent == 0 || t.percent >= 100 {
                                    18 + ((i * 23) % 60) as u8
                                } else {
                                    t.percent
                                }
                            }
                            _ => {
                                if t.percent == 0 || t.percent >= 100 {
                                    10 + ((i * 13) % 45) as u8
                                } else {
                                    t.percent
                                }
                            }
                        };
                        (st, pct)
                    };
                    let url = format!("https://{}/{}", hosts[i % hosts.len()], t.name);
                    Item {
                        name: t.name,
                        url,
                        percent,
                        status,
                    }
                })
                .collect()
        } else {
            Vec::new()
        };

        let input =
            cx.new(|cx| InputState::new(window, cx).placeholder("搜索任务名称、链接或文章正文..."));
        let quick_link = cx.new(|cx| {
            InputState::new(window, cx).placeholder("粘贴 HTTP/HTTPS 链接，按回车立即下载")
        });
        let link = cx.new(|cx| {
            InputState::new(window, cx).placeholder(if cfg.demo {
                "输入演示下载链接"
            } else {
                "输入 HTTP/HTTPS 下载链接"
            })
        });
        let dir = cx.new(|cx| {
            let mut s = InputState::new(window, cx).placeholder("保存目录");
            let default_dir = if cfg.demo {
                "D:\\Downloads\\Anything".to_string()
            } else {
                service::downloads().to_string_lossy().to_string()
            };
            s.set_value(default_dir, window, cx);
            s
        });
        let proxy = cx.new(|cx| {
            let mut s = InputState::new(window, cx)
                .placeholder("如 http://127.0.0.1:7890 或 socks5h://127.0.0.1:1080");
            if cfg.demo {
                s.set_value("http://127.0.0.1:7890", window, cx);
            }
            s
        });

        let _input_sub = cx.observe(&input, |this, input, cx| {
            let next = input.read(cx).value().to_string();
            if this.query != next {
                this.query = next;
                this.trigger_content_search(cx);
                this.refresh();
                cx.notify();
            }
        });

        let capture_state = capture::State::new(window, cx);
        let capture_in = capture_state.url_input().clone();
        let quick_sub = cx.subscribe_in(&quick_link, window, |this, _, ev: &InputEvent, w, cx| {
            if matches!(ev, InputEvent::PressEnter { .. }) {
                this.submit_quick_link(w, cx);
                cx.notify();
            }
        });
        let cap_sub = cx.subscribe_in(&capture_in, window, |this, _, ev: &InputEvent, _, cx| {
            if matches!(ev, InputEvent::PressEnter { .. }) {
                this.start_sniff(cx);
                cx.notify();
            }
        });
        let _enter_subs = vec![quick_sub, cap_sub];

        let own_win = window.window_handle().window_id();
        cx.observe_keystrokes(move |this, ev, _window, cx| {
            if _window.window_handle().window_id() != own_win {
                return;
            }
            let k = &ev.keystroke;
            let ctrl = (k.modifiers.control || k.modifiers.platform) && !k.modifiers.alt;
            if ctrl && k.key.eq_ignore_ascii_case("n") {
                this.go(1);
                cx.notify();
            } else if ctrl && k.key.eq_ignore_ascii_case("b") {
                this.sidebar_collapsed = !this.sidebar_collapsed;
                cx.notify();
            } else if ctrl && k.key.eq_ignore_ascii_case("k") {
                if this.page != 0 {
                    this.go(0);
                }
                this.input.read(cx).focus_handle(cx).focus(_window, cx);
                cx.notify();
            } else if ctrl && k.key.eq_ignore_ascii_case("l") {
                if this.page != 0 {
                    this.go(0);
                }
                this.quick_link.read(cx).focus_handle(cx).focus(_window, cx);
                cx.notify();
            } else if k.key == "escape" {
                if _window.has_active_dialog(cx) {
                    _window.close_dialog(cx);
                } else if this.page != 0 {
                    this.go(0);
                } else if this.detail.is_some() {
                    this.detail = None;
                } else if !this.notice.is_empty() {
                    this.notice.clear();
                } else if !this.selected.is_empty() {
                    this.selected.clear();
                }
                cx.notify();
            } else if this.page == 0
                && !ctrl
                && !k.modifiers.alt
                && !this.any_input_focused(_window, cx)
            {
                if k.key == "space" {
                    let target = this.detail.or_else(|| this.selected.iter().next().copied());
                    if let Some(idx) = target
                        && let Some(t) = this.tasks.get(idx)
                    {
                        if t.status == 1 {
                            this.control(idx, 3);
                        } else if matches!(t.status, 2 | 3 | 5 | 6) {
                            this.control(idx, 1);
                        }
                        cx.notify();
                    }
                } else if (k.key == "delete" || k.key == "backspace") && !this.selected.is_empty() {
                    this.open_cancel_dialog(usize::MAX, _window, cx);
                    cx.notify();
                }
            }
        })
        .detach();

        let (tx, replies) = async_channel::bounded(512);
        let bench = (cfg.bench_secs > 0).then(|| BenchState {
            started: cfg.started,
            first_frame_ms: None,
            bench_start: None,
            last_frame: None,
            last_tick: None,
            frames_ms: Vec::with_capacity(4096),
            ticks: 0,
            scroll_idx: 0,
            active_count: cfg.active,
            duration_secs: cfg.bench_secs,
            out: cfg.bench_out.clone(),
            done: false,
        });
        let mut view = Self {
            ui: UiTx(tx),
            replies,
            net: net::State::new(window, cx),
            capture: capture_state,
            prefs: prefs::State::new(window, cx),
            desktop: desktop::State::new(window, cx),
            ops: ops::State::new(window, cx),
            bridge: bridge::State::new(window, cx),
            remote: remote::State::new(window, cx),
            popups: popups::State::new(window.window_handle()),
            log_dir: cfg.log_dir.clone(),
            bench,
            tasks,
            matched: Vec::new(),
            counts: [0; 7],
            selected: std::collections::BTreeSet::new(),
            page: 0,
            filter: 0,
            sort: 0,
            compact: false,
            detail: None,
            dark: cfg.dark,
            query: String::new(),
            content_search_seq: 0,
            content_search_busy: false,
            content_hits: std::collections::HashSet::new(),
            scroll: UniformListScrollHandle::new(),
            input,
            quick_link,
            link,
            dir,
            proxy,
            sidebar_collapsed: false,
            last_clicked_pos: None,
            _enter_subs,
            tab: 0,
            flags: [
                true, true, true, false, true, true, false, true, true, true, false, false, false,
                false, false, false,
            ],
            limit: 4,
            segments: 8,
            probe: 0,
            service_rounds: [0; 12],
            speed_round: 0,
            bridge_round: 0,
            notice: String::new(),
            service,
            records: Vec::new(),
            index: std::collections::HashMap::new(),
            _input_sub,
        };
        view.refresh();
        if view.service.is_some() {
            view.load_settings();
            view.desktop_init(window, cx);
            view.poll(cx);
            cx.spawn_in(window, async move |this, cx| {
                let mut tick: u8 = 0;
                loop {
                    cx.background_executor()
                        .timer(std::time::Duration::from_millis(100))
                        .await;
                    tick = tick.wrapping_add(1);
                    if this
                        .update_in(cx, |s, w, cx| {
                            if desktop::is_window_hidden(w) {
                                if !s.replies.is_empty() {
                                    s.drain_ui(w, cx);
                                }
                                if s.popups.has_progress()
                                    || s.popups.power_countdown.is_some()
                                    || tick.is_multiple_of(10)
                                {
                                    s.poll(cx);
                                    s.sync_task_feedback(w, cx);
                                    s.tick_power_countdown(cx);
                                }
                                if tick.is_multiple_of(2) {
                                    s.desktop_tick(w, cx);
                                }
                            } else {
                                s.poll(cx);
                                s.sync_task_feedback(w, cx);
                                s.tick_power_countdown(cx);
                                s.drain_ui(w, cx);
                                s.desktop_tick(w, cx);
                            }
                        })
                        .is_err()
                    {
                        break;
                    }
                }
            })
            .detach();
        }
        view
    }

    fn go(&mut self, page: usize) {
        self.page = page;
        self.notice.clear();
    }

    fn save_setting_kv(&mut self, key: &'static str, val: String) {
        if self.service.is_none() || !self.prefs.loaded {
            return;
        }
        let _ = self.job(move |engine, _ui| async move {
            let _ = engine.set_setting(key, &val).await;
        });
    }

    fn any_input_focused(&self, window: &Window, cx: &App) -> bool {
        self.input.read(cx).focus_handle(cx).is_focused(window)
            || self.quick_link.read(cx).focus_handle(cx).is_focused(window)
            || self.link.read(cx).focus_handle(cx).is_focused(window)
            || self.dir.read(cx).focus_handle(cx).is_focused(window)
            || self.proxy.read(cx).focus_handle(cx).is_focused(window)
            || self
                .capture
                .url_input()
                .read(cx)
                .focus_handle(cx)
                .is_focused(window)
            || self.ops.any_input_focused(window, cx)
            || self.prefs.any_input_focused(window, cx)
    }

    fn clear_content_search(&mut self) {
        self.content_search_seq = self.content_search_seq.wrapping_add(1);
        self.content_search_busy = false;
        self.content_hits.clear();
    }

    fn trigger_content_search(&mut self, cx: &mut Context<Self>) {
        self.content_search_seq = self.content_search_seq.wrapping_add(1);
        self.content_hits.clear();
        let q = self.query.trim().to_string();
        if self.service.is_none() || q.is_empty() {
            self.content_search_busy = false;
            return;
        }
        self.content_search_busy = true;
        let seq = self.content_search_seq;
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(120))
                .await;
            let _ = this.update(cx, |s, _| {
                if s.content_search_seq != seq {
                    return;
                }
                let q_run = q.clone();
                let queued = s.job(move |engine, ui| async move {
                    let hits = engine.search_content(&q_run).await.unwrap_or_default();
                    let set: std::collections::HashSet<String> =
                        hits.into_iter().map(|(id, _)| id).collect();
                    ui.post(move |s, _, _| {
                        if s.content_search_seq != seq {
                            return;
                        }
                        s.content_hits = set;
                        s.content_search_busy = false;
                        s.refresh_list(false);
                    });
                });
                if !queued {
                    s.content_search_busy = false;
                }
            });
        })
        .detach();
    }

    fn reorder_demo_queue(&mut self, src_idx: usize, dst_idx: usize) {
        if src_idx == dst_idx || src_idx >= self.tasks.len() || dst_idx >= self.tasks.len() {
            return;
        }
        if self.tasks[src_idx].status != 2 || self.tasks[dst_idx].status != 2 {
            return;
        }
        let item = self.tasks.remove(src_idx);
        self.tasks.insert(dst_idx, item);
        self.detail = None;
        self.refresh_list(false);
        self.notice = "演示模式：已调整排队顺序".into();
    }

    fn refresh(&mut self) {
        self.refresh_list(true);
    }

    fn refresh_list(&mut self, reset_scroll: bool) {
        self.counts = [0; 7];
        self.counts[0] = self.tasks.len();
        for item in &self.tasks {
            if (1..7).contains(&item.status) {
                self.counts[item.status] += 1;
            }
        }
        let q = self.query.trim().to_lowercase();
        self.matched = self
            .tasks
            .iter()
            .enumerate()
            .filter(|(idx, item)| {
                let rec_id = self.records.get(*idx).map(|r| r.id.as_str());
                (self.filter == 0 || item.status == self.filter)
                    && task_matches_query(&item.name, &item.url, rec_id, &q, &self.content_hits)
            })
            .map(|(i, _)| i)
            .collect();
        match self.sort {
            1 => self
                .matched
                .sort_by_cached_key(|&i| (self.tasks[i].name.to_lowercase(), i)),
            2 => self.matched.sort_by(|&a, &b| {
                self.tasks[b]
                    .percent
                    .cmp(&self.tasks[a].percent)
                    .then_with(|| a.cmp(&b))
            }),
            0 if self.service.is_some() => {
                let slots: Vec<usize> = self
                    .matched
                    .iter()
                    .enumerate()
                    .filter_map(|(pos, &idx)| (self.tasks[idx].status == 2).then_some(pos))
                    .collect();
                if slots.len() > 1 {
                    let mut q_indices: Vec<usize> =
                        slots.iter().map(|&pos| self.matched[pos]).collect();
                    q_indices.sort_by_key(|&idx| {
                        let rec = self.records.get(idx);
                        (
                            std::cmp::Reverse(rec.map_or(0, |r| r.priority)),
                            rec.map_or(i64::MAX, |r| r.queue_order),
                            idx,
                        )
                    });
                    for (pos, idx) in slots.into_iter().zip(q_indices) {
                        self.matched[pos] = idx;
                    }
                }
            }
            _ => {}
        }
        if !self.selected.is_empty() {
            let visible: std::collections::HashSet<usize> = self.matched.iter().copied().collect();
            self.selected.retain(|i| visible.contains(i));
        }
        if reset_scroll {
            self.scroll.scroll_to_item(0, ScrollStrategy::Top);
        }
    }

    fn submit(&mut self, action: Action) {
        let ok_msg = match &action {
            Action::Job(_) | Action::Resync | Action::Forget(_) => String::new(),
            Action::Add { urls, paused, .. } => {
                if *paused {
                    format!("已提交 {} 个暂停任务", urls.len())
                } else {
                    format!("已提交 {} 个下载任务", urls.len())
                }
            }
            Action::Control { next: 1, .. } => "已请求开始/重试任务".to_string(),
            Action::Control { next: 3, .. } => "已请求暂停任务".to_string(),
            Action::Control { next: 6, .. } => "已请求取消任务".to_string(),
            Action::Control { .. } => "已提交任务操作".to_string(),
        };
        let Some(service) = &self.service else {
            self.notice = "当前为本地演示模式".to_string();
            return;
        };
        match service.send(action) {
            Ok(()) => self.notice = ok_msg,
            Err(err) => self.notice = err,
        }
    }

    fn control(&mut self, idx: usize, next: usize) {
        if self.service.is_some() {
            let Some(rec) = self.records.get(idx) else {
                return;
            };
            let action = if next == 1 && rec.status == 4 {
                let dir = if rec.dir.is_empty() {
                    service::downloads().to_string_lossy().into_owned()
                } else {
                    rec.dir.clone()
                };
                Action::Add {
                    urls: vec![rec.url.clone()],
                    dir,
                    paused: false,
                }
            } else {
                Action::Control {
                    id: rec.id.clone(),
                    next,
                }
            };
            self.submit(action);
            return;
        }
        let Some(item) = self.tasks.get_mut(idx) else {
            return;
        };
        let name = item.name.clone();
        match next {
            1 => {
                if item.status == 4 {
                    item.percent = 0;
                }
                item.status = 1;
                self.notice = format!("演示模式：已开始 {name}");
            }
            3 => {
                item.status = 3;
                self.notice = format!("演示模式：已暂停 {name}");
            }
            6 => {
                item.status = 6;
                self.notice = format!("演示模式：已取消 {name}");
            }
            _ => {
                item.status = next;
            }
        }
        self.refresh_list(false);
    }

    fn poll(&mut self, cx: &mut Context<Self>) {
        let (changed, notice, created, started, completed) = {
            let Some(service) = &self.service else {
                return;
            };
            let (changed, notice, created) = service.drain();
            let started = service.drain_started();
            let completed = service.drain_completed();
            (changed, notice, created, started, completed)
        };
        if changed.is_empty()
            && notice.is_none()
            && created.is_none()
            && started.is_empty()
            && completed.is_empty()
        {
            return;
        }
        let mut need_refresh = false;
        let had_changes = !changed.is_empty();
        for rec in changed {
            let item = Item {
                name: rec.name.clone(),
                url: rec.url.clone(),
                percent: rec.percent,
                status: rec.status,
            };
            if let Some(&idx) = self.index.get(&rec.id) {
                let prev = &self.tasks[idx];
                let prev_rec = &self.records[idx];
                if prev.status != item.status
                    || prev.name != item.name
                    || prev.url != item.url
                    || prev_rec.queue_order != rec.queue_order
                    || prev_rec.priority != rec.priority
                    || (self.sort == 2 && prev.percent != item.percent)
                {
                    need_refresh = true;
                }
                self.tasks[idx] = item;
                self.records[idx] = rec;
            } else {
                let idx = self.tasks.len();
                self.index.insert(rec.id.clone(), idx);
                self.tasks.push(item);
                self.records.push(rec);
                need_refresh = true;
            }
        }
        if need_refresh {
            self.refresh_list(false);
        }
        if let Some(id) = created
            && let Some(&idx) = self.index.get(&id)
        {
            self.detail = Some(idx);
            self.go(8);
            if let Some(pos) = self.matched.iter().position(|&i| i == idx) {
                self.scroll.scroll_to_item(pos, ScrollStrategy::Top);
            }
        }
        if !started.is_empty() {
            for (task_id, label) in started {
                self.popups
                    .targets
                    .track(&task_id, &label, !self.popups.has_progress());
            }
            if self.popups.auto_progress {
                self.open_or_sync_progress_popup(cx, true);
            }
        } else if had_changes && self.popups.has_progress() {
            self.sync_progress_popup(cx);
        }
        for done_id in completed {
            self.handle_completed_task(&done_id, cx);
        }
        if let Some(msg) = notice {
            self.notice = msg;
        }
        cx.notify();
    }

    fn fmt_bytes(bytes: u64) -> String {
        const KB: f64 = 1024.0;
        const MB: f64 = KB * 1024.0;
        const GB: f64 = MB * 1024.0;
        let b = bytes as f64;
        if b >= GB {
            format!("{:.2} GB", b / GB)
        } else if b >= MB {
            format!("{:.1} MB", b / MB)
        } else if b >= KB {
            format!("{:.1} KB", b / KB)
        } else {
            format!("{bytes} B")
        }
    }

    fn speed(&self, idx: usize) -> String {
        if let Some(rec) = self.records.get(idx) {
            if rec.bps > 0 {
                return format!("{}/s", Self::fmt_bytes(rec.bps));
            }
            if rec.status == 1 {
                return "0 B/s".to_string();
            }
            return "—".to_string();
        }
        let Some(item) = self.tasks.get(idx) else {
            return "—".to_string();
        };
        if item.status == 1 {
            format!(
                "{:.1} MB/s",
                1.2 + ((idx * 17 + item.percent as usize) % 88) as f64 / 10.0
            )
        } else {
            "—".to_string()
        }
    }

    fn stats(&self, idx: usize) -> String {
        if let Some(rec) = self.records.get(idx) {
            let mut parts = Vec::new();
            if !rec.phase.is_empty() {
                parts.push(rec.phase.clone());
            }
            let bytes = match rec.total {
                Some(total) => format!(
                    "{} / {}",
                    Self::fmt_bytes(rec.downloaded),
                    Self::fmt_bytes(total)
                ),
                None => Self::fmt_bytes(rec.downloaded),
            };
            parts.push(bytes);
            if rec.status == 1 || rec.bps > 0 {
                parts.push(format!("{}/s", Self::fmt_bytes(rec.bps)));
            }
            if !rec.error.is_empty() {
                parts.push(format!("错误：{}", rec.error));
            }
            return parts.join(" · ");
        }
        let Some(item) = self.tasks.get(idx) else {
            return String::new();
        };
        let phase = match item.status {
            1 => "下载中",
            2 => "排队中",
            3 => "已暂停",
            4 => "已完成",
            5 => "下载失败",
            6 => "已取消",
            _ => "未知",
        };
        if item.status == 1 {
            format!("{phase} · {}% · {}", item.percent, self.speed(idx))
        } else {
            format!("{phase} · {}%", item.percent)
        }
    }

    fn set_dark(&mut self, dark: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.dark = dark;
        apply_app_theme(dark, Some(window), cx);
        self.popups.sync_theme(dark, cx);
        self.save_setting_kv("gpui_dark", if dark { "on" } else { "off" }.to_string());
        cx.notify();
    }
}

pub(crate) fn task_matches_query(
    name: &str,
    url: &str,
    id: Option<&str>,
    query_lower: &str,
    content_hits: &std::collections::HashSet<String>,
) -> bool {
    if query_lower.is_empty() {
        return true;
    }
    name.to_lowercase().contains(query_lower)
        || url.to_lowercase().contains(query_lower)
        || id.is_some_and(|tid| content_hits.contains(tid))
}

fn is_warning_notice(msg: &str) -> bool {
    const KEYS: [&str; 12] = [
        "已有另一个",
        "失败",
        "错误",
        "未就绪",
        "无效",
        "禁止",
        "不能为空",
        "拒绝",
        "必须",
        "请勿",
        "请先",
        "无法",
    ];
    KEYS.iter().any(|k| msg.contains(k))
}

impl Render for MainView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if let Some(mut b) = self.bench.take() {
            if !b.done {
                let now = std::time::Instant::now();
                if b.first_frame_ms.is_none() {
                    b.first_frame_ms = Some(b.started.elapsed().as_secs_f64() * 1000.0);
                    b.bench_start = Some(now);
                    b.last_frame = Some(now);
                    b.last_tick = Some(now);
                } else {
                    if let Some(prev) = b.last_frame.replace(now)
                        && let Some(start) = b.bench_start
                        && now.duration_since(start).as_secs_f64() > 2.0
                    {
                        b.frames_ms
                            .push(now.duration_since(prev).as_secs_f64() * 1000.0);
                    }
                    if !self.matched.is_empty() {
                        b.scroll_idx = (b.scroll_idx + 17) % self.matched.len();
                        self.scroll
                            .scroll_to_item(b.scroll_idx, ScrollStrategy::Top);
                    }
                    if b.last_tick
                        .is_none_or(|t| now.duration_since(t).as_millis() >= 100)
                    {
                        b.last_tick = Some(now);
                        b.ticks += 1;
                        let mut updated = 0usize;
                        for task in &mut self.tasks {
                            if task.status == 1 {
                                task.percent = (task.percent + 1) % 100;
                                updated += 1;
                                if updated >= b.active_count {
                                    break;
                                }
                            }
                        }
                    }
                    let elapsed = b
                        .bench_start
                        .map_or(0.0, |s| now.duration_since(s).as_secs_f64());
                    if elapsed >= 2.0 + b.duration_secs as f64 {
                        let mut lost_terminals = 0usize;
                        if b.active_count > 0
                            && let Some(t) = self.tasks.iter_mut().find(|t| t.status == 1)
                        {
                            t.status = 4;
                            t.percent = 100;
                            if t.status != 4 || t.percent != 100 {
                                lost_terminals = 1;
                            }
                        }
                        b.frames_ms.sort_by(f64::total_cmp);
                        let q = |p: f64| -> f64 {
                            if b.frames_ms.is_empty() {
                                return 0.0;
                            }
                            let idx = ((b.frames_ms.len() as f64 * p) as usize)
                                .min(b.frames_ms.len() - 1);
                            (b.frames_ms[idx] * 100.0).round() / 100.0
                        };
                        let rec = serde_json::json!({
                            "startup_ms": (b.first_frame_ms.unwrap_or(0.0) * 100.0).round() / 100.0,
                            "count": self.tasks.len(),
                            "active": b.active_count,
                            "ticks": b.ticks,
                            "frames": b.frames_ms.len(),
                            "frame_ms": [q(0.50), q(0.95), q(0.99)],
                            "lost_terminals": lost_terminals,
                        })
                        .to_string();
                        if let Some(path) = &b.out {
                            if let Ok(mut f) =
                                OpenOptions::new().create(true).append(true).open(path)
                            {
                                let _ = writeln!(f, "{rec}");
                            }
                        } else {
                            println!("{rec}");
                        }
                        b.done = true;
                        cx.quit();
                    }
                }
                if !b.done {
                    _window.request_animation_frame();
                }
            }
            self.bench = Some(b);
        }
        let wide = _window.viewport_size().width >= px(1000.0);
        let content = match self.page {
            3 if self.service.is_some() => self.live_sniff(cx),
            4 if self.service.is_some() => self.live_network(cx),
            5 if self.service.is_some() => self.live_settings(cx),
            6 if self.service.is_some() => self.live_extension(cx),
            0 => self.list(wide, cx),
            1 => self.create(cx),
            2 => self.details(cx),
            3 => self.sniff(cx),
            4 => self.network(cx),
            5 => self.settings(cx),
            6 => self.extension(cx),
            7 => self.confirmation(cx),
            8 => self.progress(cx),
            9 => self.completed(cx),
            _ => self.list(wide, cx),
        };
        let dark = self.dark;
        let page = self.page;
        let filter = self.filter;
        let notice = self.notice.clone();
        let counts = self.counts;
        let collapsed = self.sidebar_collapsed;
        let view = cx.entity().downgrade();
        let fg = cx.theme().foreground;
        let muted_fg = cx.theme().muted_foreground;
        let canvas_bg = cx.theme().muted;
        let primary = cx.theme().primary;
        let success = cx.theme().success;
        let warning = cx.theme().warning;
        let sidebar_fg = cx.theme().sidebar_foreground;
        let sidebar_accent = cx.theme().sidebar_accent;
        let sidebar_primary = cx.theme().sidebar_primary;
        let sidebar_primary_fg = cx.theme().sidebar_primary_foreground;
        let filter_icons = [
            LucideIcon::Inbox,
            LucideIcon::Download,
            LucideIcon::Clock,
            LucideIcon::CirclePause,
            LucideIcon::CircleCheck,
            LucideIcon::CircleAlert,
            LucideIcon::Ban,
        ];
        let tools = [
            (3usize, "资源嗅探", LucideIcon::Radar),
            (4, "网络诊断", LucideIcon::Activity),
            (5, "下载设置", LucideIcon::Settings),
            (6, "浏览器扩展", LucideIcon::Puzzle),
        ];

        let title_bar = TitleBar::new()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        SidebarToggleButton::new()
                            .collapsed(collapsed)
                            .accessibility_label("折叠/展开侧边栏")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.sidebar_collapsed = !this.sidebar_collapsed;
                                cx.notify();
                            })),
                    )
                    .child(
                        img(brand_logo())
                            .w(px(18.0))
                            .h(px(18.0))
                            .rounded(px(4.0))
                            .flex_shrink_0(),
                    )
                    .child(
                        div()
                            .text_size(px(12.5))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(fg)
                            .whitespace_nowrap()
                            .child("Anything Downloader"),
                    )
                    .child(Tag::secondary().xsmall().child(if self.service.is_some() {
                        format!("v{}", env!("CARGO_PKG_VERSION"))
                    } else {
                        "演示模式".to_string()
                    })),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .pr_1()
                    .child(Kbd::label("Ctrl+N"))
                    .child(
                        Button::new("title-theme")
                            .ghost()
                            .small()
                            .icon(if dark {
                                LucideIcon::Sun
                            } else {
                                LucideIcon::Moon
                            })
                            .tooltip(if dark {
                                "切换浅色主题"
                            } else {
                                "切换深色主题"
                            })
                            .on_click(cx.listener(|this, _, w, cx| {
                                this.set_dark(!this.dark, w, cx);
                            })),
                    ),
            );

        let side_header = if collapsed {
            div().w_full().flex().justify_center().child(
                Button::new("nav-new")
                    .primary()
                    .small()
                    .icon(LucideIcon::Plus)
                    .tooltip("新建下载 (Ctrl+N)")
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.go(1);
                        cx.notify();
                    })),
            )
        } else {
            div().w_full().child(
                Button::new("nav-new")
                    .primary()
                    .w_full()
                    .icon(LucideIcon::Plus)
                    .label("新建下载")
                    .tooltip("新建下载 (Ctrl+N)")
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.go(1);
                        cx.notify();
                    })),
            )
        };

        let filter_menu = SidebarMenu::new().children((0..7usize).map(|idx| {
            let active = page == 0 && filter == idx;
            let count = counts[idx];
            let weak = view.clone();
            SidebarMenuItem::new(STATUS[idx])
                .id(("nav-filter", idx))
                .icon(Icon::new(filter_icons[idx]).small())
                .active(active)
                .suffix(move |_, _| {
                    div()
                        .px(px(6.0))
                        .py(px(1.0))
                        .rounded(px(8.0))
                        .bg(if active {
                            sidebar_primary
                        } else {
                            sidebar_accent
                        })
                        .font_family(MONO_FONT)
                        .text_size(px(11.0))
                        .text_color(if active {
                            sidebar_primary_fg
                        } else {
                            sidebar_fg
                        })
                        .child(count.to_string())
                })
                .on_click(move |_, _, cx| {
                    let _ = weak.update(cx, |this, cx| {
                        this.filter = idx;
                        this.detail = None;
                        this.refresh();
                        this.go(0);
                        cx.notify();
                    });
                })
        }));

        let tool_menu = SidebarMenu::new().children(tools.into_iter().map(|(pg, label, ic)| {
            let active = page == pg;
            let weak = view.clone();
            SidebarMenuItem::new(label)
                .id(("nav-tool", pg))
                .icon(Icon::new(ic).small())
                .active(active)
                .on_click(move |_, _, cx| {
                    let _ = weak.update(cx, |this, cx| {
                        this.go(pg);
                        cx.notify();
                    });
                })
        }));

        let side_footer = if collapsed {
            SidebarFooter::new().child(
                div().w_full().flex().justify_center().child(
                    Button::new("nav-theme-icon")
                        .ghost()
                        .small()
                        .icon(if dark {
                            LucideIcon::Sun
                        } else {
                            LucideIcon::Moon
                        })
                        .tooltip(if dark { "切换浅色" } else { "切换深色" })
                        .on_click(cx.listener(|this, _, w, cx| {
                            this.set_dark(!this.dark, w, cx);
                        })),
                ),
            )
        } else {
            SidebarFooter::new().child(
                div()
                    .w_full()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .text_size(px(12.0))
                            .text_color(sidebar_fg)
                            .child(
                                Icon::new(if dark {
                                    LucideIcon::Moon
                                } else {
                                    LucideIcon::Sun
                                })
                                .small(),
                            )
                            .child("深色主题"),
                    )
                    .child(
                        Switch::new("nav-theme-switch")
                            .small()
                            .checked(dark)
                            .on_change(cx.listener(|this, checked: &bool, w, cx| {
                                this.set_dark(*checked, w, cx);
                            })),
                    ),
            )
        };

        let sidebar = Sidebar::new("app-sidebar")
            .w(px(208.0))
            .collapsible(SidebarCollapsible::Icon)
            .collapsed(collapsed)
            .header(side_header)
            .child(SidebarGroup::new("任务筛选").child(filter_menu))
            .child(SidebarGroup::new("工具与设置").child(tool_menu))
            .footer(side_footer);

        let power_banner = self.popups.power_countdown;
        let has_notice = !notice.is_empty();
        let warn_notice = has_notice && is_warning_notice(&notice);
        let warn_banner_text = warn_notice.then(|| notice.clone());
        let status_left = div()
            .flex_1()
            .min_w_0()
            .flex()
            .items_center()
            .gap_2()
            .child(
                div()
                    .w(px(6.0))
                    .h(px(6.0))
                    .rounded_full()
                    .flex_shrink_0()
                    .bg(if warn_notice {
                        warning
                    } else if has_notice {
                        primary
                    } else {
                        success
                    }),
            )
            .child(
                div()
                    .min_w_0()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_xs()
                    .text_color(if has_notice { fg } else { muted_fg })
                    .child(if warn_notice {
                        "存在告警提示（见顶部横幅）".to_string()
                    } else if has_notice {
                        notice
                    } else if self.service.is_some() {
                        let bps = self.records.iter().map(|r| r.bps).sum();
                        format!("下载总速 {}/s", Self::fmt_bytes(bps))
                    } else {
                        "本地演示 · 不会实际下载".to_string()
                    }),
            )
            .when(has_notice, |el| {
                el.child(
                    Button::new("clear-notice")
                        .ghost()
                        .xsmall()
                        .icon(LucideIcon::X)
                        .tooltip("清除提示")
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.notice.clear();
                            cx.notify();
                        })),
                )
            });
        let status_bar = StatusBar::new().h(px(30.0)).px_3().left(status_left).right(
            div()
                .flex()
                .items_center()
                .gap_2()
                .whitespace_nowrap()
                .font_family(MONO_FONT)
                .text_xs()
                .text_color(muted_fg)
                .child(format!("进行中 {} · 共 {} 项", counts[1], counts[0]))
                .child(Separator::vertical().h(px(12.0)))
                .child(format!("v{}", env!("CARGO_PKG_VERSION"))),
        );

        let page_box = div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .overflow_hidden()
            .child(content);
        let animated_page = if self.bench.is_none() {
            EffectTransition::new(std::time::Duration::from_millis(140))
                .ease(ease_out_cubic)
                .fade(0.88, 1.0)
                .slide_y(px(4.0), px(0.0))
                .apply(page_box, ("page-enter", self.page))
                .into_any_element()
        } else {
            page_box.into_any_element()
        };

        div()
            .relative()
            .size_full()
            .bg(canvas_bg)
            .text_color(fg)
            .flex()
            .flex_col()
            .child(title_bar)
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_1()
                    .min_w_0()
                    .min_h_0()
                    .child(sidebar)
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_w_0()
                            .min_h_0()
                            .when_some(power_banner, |el, pc| {
                                el.child(
                                    div()
                                        .px_3()
                                        .pt_2()
                                        .flex()
                                        .items_center()
                                        .gap_2()
                                        .flex_shrink_0()
                                        .child(div().flex_1().min_w_0().child(Alert::warning(
                                            "main-power-alert",
                                            format!(
                                                "全部下载已完成，将在 {} 秒后{}",
                                                pc.remaining_secs,
                                                pc.action.label()
                                            ),
                                        )))
                                        .child(btn(
                                            "main-power-abort",
                                            "立即取消",
                                            false,
                                            cx,
                                            |s, _, cx| s.cancel_power_countdown(cx),
                                        )),
                                )
                            })
                            .when_some(warn_banner_text, |el, msg| {
                                el.child(
                                    div()
                                        .px_3()
                                        .pt_2()
                                        .flex_shrink_0()
                                        .child(Alert::warning("main-warn-alert", msg)),
                                )
                            })
                            .child(animated_page)
                            .child(status_bar),
                    ),
            )
    }
}
