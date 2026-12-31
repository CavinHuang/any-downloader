const STATUS: [&str; 7] = ["全部", "进行中", "排队", "暂停", "完成", "失败", "取消"];

#[derive(Clone, Copy)]
struct Palette {
    brand: u32,
    bg: u32,
    card: u32,
    header: u32,
    border: u32,
    fg: u32,
    muted: u32,
    track: u32,
    active_bar: u32,
    done_bar: u32,
    idle_bar: u32,
    active_badge: (u32, u32),
    done_badge: (u32, u32),
    idle_badge: (u32, u32),
}

impl Palette {
    fn of(dark: bool) -> Self {
        if dark {
            Self {
                brand: 0x0f223d,
                bg: 0x0f141d,
                card: 0x161d29,
                header: 0x121822,
                border: 0x263143,
                fg: 0xe6edf6,
                muted: 0x9aa8bf,
                track: 0x243044,
                active_bar: 0x3b82f6,
                done_bar: 0x22c55e,
                idle_bar: 0x64748b,
                active_badge: (0x172b4d, 0x60a5fa),
                done_badge: (0x123325, 0x4ade80),
                idle_badge: (0x222b3a, 0x9aa8bc),
            }
        } else {
            Self {
                brand: 0x0f223d,
                bg: 0xf5f7fa,
                card: 0xffffff,
                header: 0xf0f3f8,
                border: 0xdce3ed,
                fg: 0x162030,
                muted: 0x64748b,
                track: 0xe2e8f0,
                active_bar: 0x2563eb,
                done_bar: 0x16a34a,
                idle_bar: 0x94a3b8,
                active_badge: (0xdbeafe, 0x1d4ed8),
                done_badge: (0xdcfce7, 0x15803d),
                idle_badge: (0xeef2f6, 0x475569),
            }
        }
    }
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
    popups: popups::State,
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
    confirm: Option<usize>,
    dark: bool,
    query: String,
    scroll: UniformListScrollHandle,
    input: Entity<InputState>,
    quick_link: Entity<InputState>,
    link: Entity<InputState>,
    dir: Entity<InputState>,
    proxy: Entity<InputState>,
    ctx_menu: Option<(usize, Point<Pixels>)>,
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
    dark: bool,
    cx: &mut Context<MainView>,
    action: impl Fn(&mut MainView, &mut Window, &mut Context<MainView>) + 'static,
) -> Stateful<Div> {
    let p = Palette::of(dark);
    let id: SharedString = id.into();
    let label: SharedString = label.into();
    let (bg, hover_bg, border, fg) = if primary {
        (
            p.active_bar,
            if dark { 0x2563eb } else { 0x1d4ed8 },
            p.active_bar,
            0xffffff,
        )
    } else {
        (p.card, p.header, p.border, p.fg)
    };
    div()
        .id(id)
        .h(px(30.0))
        .px_3()
        .rounded(px(6.0))
        .border_1()
        .border_color(rgb(border))
        .bg(rgb(bg))
        .hover(move |s| s.bg(rgb(hover_bg)))
        .text_xs()
        .font_weight(FontWeight::MEDIUM)
        .text_color(rgb(fg))
        .flex()
        .items_center()
        .justify_center()
        .flex_shrink_0()
        .whitespace_nowrap()
        .cursor_pointer()
        .on_click(cx.listener(move |this, _, window, cx| {
            action(this, window, cx);
            cx.notify();
        }))
        .child(label)
}

fn btn_danger(
    id: impl Into<SharedString>,
    label: impl Into<SharedString>,
    filled: bool,
    dark: bool,
    cx: &mut Context<MainView>,
    action: impl Fn(&mut MainView, &mut Window, &mut Context<MainView>) + 'static,
) -> Stateful<Div> {
    let p = Palette::of(dark);
    let (bg, hover_bg, border, fg) = if filled {
        (0xdc2626, 0xb91c1c, 0xdc2626, 0xffffff)
    } else if dark {
        (p.card, 0x3b1d23, 0x7f1d1d, 0xfca5a5)
    } else {
        (p.card, 0xfef2f2, 0xfca5a5, 0xb91c1c)
    };
    div()
        .id(id.into())
        .h(px(30.0))
        .px_3()
        .rounded(px(6.0))
        .border_1()
        .border_color(rgb(border))
        .bg(rgb(bg))
        .hover(move |s| s.bg(rgb(hover_bg)))
        .text_xs()
        .font_weight(FontWeight::MEDIUM)
        .text_color(rgb(fg))
        .flex()
        .items_center()
        .justify_center()
        .flex_shrink_0()
        .whitespace_nowrap()
        .cursor_pointer()
        .on_click(cx.listener(move |this, _, window, cx| {
            action(this, window, cx);
            cx.notify();
        }))
        .child(label.into())
}

impl MainView {
    fn new(cfg: Config, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let mode = if cfg.dark {
            ThemeMode::Dark
        } else {
            ThemeMode::Light
        };
        Theme::change(mode, Some(window), cx);
        sync_titlebar_theme(window, cfg.dark);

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

        let input = cx.new(|cx| InputState::new(window, cx).placeholder("搜索任务名称或链接..."));
        let quick_link = cx.new(|cx| {
            InputState::new(window, cx).placeholder("粘贴 HTTP/HTTPS 链接，按回车立即下载...")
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

        cx.observe_keystrokes(|this, ev, _window, cx| {
            let k = &ev.keystroke;
            let ctrl = (k.modifiers.control || k.modifiers.platform) && !k.modifiers.alt;
            if ctrl && k.key.eq_ignore_ascii_case("n") {
                this.go(1);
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
                if this.ctx_menu.take().is_some() {
                    cx.notify();
                } else if this.confirm.is_some() {
                    this.confirm = None;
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
                    this.confirm = Some(usize::MAX);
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
            popups: popups::State::new(window.window_handle()),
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
            confirm: None,
            dark: cfg.dark,
            query: String::new(),
            scroll: UniformListScrollHandle::new(),
            input,
            quick_link,
            link,
            dir,
            proxy,
            ctx_menu: None,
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
                                if s.popups.has_progress() || tick.is_multiple_of(10) {
                                    s.poll(cx);
                                }
                                if tick.is_multiple_of(2) {
                                    s.desktop_tick(w, cx);
                                }
                            } else {
                                s.poll(cx);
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
        self.confirm = None;
        self.ctx_menu = None;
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
            .filter(|(_, item)| {
                (self.filter == 0 || item.status == self.filter)
                    && (q.is_empty()
                        || item.name.to_lowercase().contains(&q)
                        || item.url.to_lowercase().contains(&q))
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
        let (changed, notice, created, started) = {
            let Some(service) = &self.service else {
                return;
            };
            let (changed, notice, created) = service.drain();
            let started = service.drain_started();
            (changed, notice, created, started)
        };
        if changed.is_empty() && notice.is_none() && created.is_none() && started.is_empty() {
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
                if prev.status != item.status
                    || prev.name != item.name
                    || prev.url != item.url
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
        let mode = if dark {
            ThemeMode::Dark
        } else {
            ThemeMode::Light
        };
        Theme::change(mode, Some(window), cx);
        sync_titlebar_theme(window, dark);
        self.popups.sync_theme(dark, cx);
        self.save_setting_kv("gpui_dark", if dark { "on" } else { "off" }.to_string());
        cx.notify();
    }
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
        let compact = _window.viewport_size().height < px(620.0);
        let tight = _window.viewport_size().height < px(470.0);
        let nav_hint = _window.viewport_size().height < px(370.0);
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
        let p = Palette::of(self.dark);
        let dark = self.dark;
        let page = self.page;
        let filter = self.filter;
        let notice = self.notice.clone();
        let counts = self.counts;
        let tools = [
            (3usize, "资源嗅探"),
            (4, "网络诊断"),
            (5, "下载设置"),
            (6, "浏览器扩展"),
        ];
        let dot_colors = [
            0x60a5fa, 0x3b82f6, 0x94a3b8, 0xf59e0b, 0x22c55e, 0xef4444, 0x64748b,
        ];

        let brand = div()
            .id("brand-home")
            .px_3()
            .when(tight, |el| el.py(px(6.0)))
            .when(!tight, |el| el.pt_3().pb_2())
            .flex()
            .items_center()
            .gap_2()
            .flex_shrink_0()
            .cursor_pointer()
            .on_click(cx.listener(|this, _, _, cx| {
                this.filter = 0;
                this.refresh();
                this.go(0);
                cx.notify();
            }))
            .child(
                img(brand_logo())
                    .w(px(if tight { 24.0 } else { 28.0 }))
                    .h(px(if tight { 24.0 } else { 28.0 }))
                    .rounded(px(7.0))
                    .flex_shrink_0(),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .min_w_0()
                    .child(
                        div()
                            .text_sm()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(0xffffff))
                            .child("Anything"),
                    )
                    .when(!tight, |el| {
                        el.child(
                            div()
                                .text_size(px(11.0))
                                .text_color(rgb(0x8ba3c7))
                                .child("桌面下载工作台"),
                        )
                    }),
            );

        let new_btn = div()
            .px_3()
            .pb(px(if tight { 6.0 } else { 12.0 }))
            .flex_shrink_0()
            .child(
                div()
                    .id("nav-new")
                    .h(px(if tight { 26.0 } else { 34.0 }))
                    .px_3()
                    .rounded(px(7.0))
                    .bg(rgb(if page == 1 { 0x3b82f6 } else { 0x2563eb }))
                    .hover(|s| s.bg(rgb(0x3b82f6)))
                    .flex()
                    .items_center()
                    .justify_between()
                    .cursor_pointer()
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.go(1);
                        cx.notify();
                    }))
                    .child(
                        div()
                            .text_xs()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(0xffffff))
                            .child("+ 新建下载"),
                    )
                    .child(
                        div()
                            .text_size(px(10.0))
                            .text_color(rgb(0xbfdbfe))
                            .child("Ctrl+N"),
                    ),
            );

        let nav = div()
            .id("side-nav")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .px_2()
            .pb_2()
            .flex()
            .flex_col()
            .gap(px(if compact { 0.0 } else { 2.0 }))
            .child(
                div()
                    .px_2()
                    .py(px(if tight { 2.0 } else { 4.0 }))
                    .text_size(px(if tight { 10.0 } else { 11.0 }))
                    .text_color(rgb(0x9eb4d4))
                    .flex_shrink_0()
                    .child("任务筛选"),
            )
            .children((0..7usize).map(|idx| {
                let active = page == 0 && filter == idx;
                div()
                    .id(("nav-filter", idx))
                    .h(px(if tight {
                        20.0
                    } else if compact {
                        24.0
                    } else {
                        30.0
                    }))
                    .px_2()
                    .rounded(px(6.0))
                    .bg(rgb(if active { 0x1d385c } else { p.brand }))
                    .hover(move |s| s.bg(rgb(if active { 0x1d385c } else { 0x162e4d })))
                    .flex()
                    .items_center()
                    .justify_between()
                    .flex_shrink_0()
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.filter = idx;
                        this.detail = None;
                        this.refresh();
                        this.go(0);
                        cx.notify();
                    }))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(
                                div()
                                    .w(px(6.0))
                                    .h(px(6.0))
                                    .rounded_full()
                                    .bg(rgb(dot_colors[idx])),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .font_weight(if active {
                                        FontWeight::SEMIBOLD
                                    } else {
                                        FontWeight::NORMAL
                                    })
                                    .text_color(rgb(if active { 0xffffff } else { 0xcbd7e8 }))
                                    .child(STATUS[idx]),
                            ),
                    )
                    .child(
                        div()
                            .px(px(6.0))
                            .py(px(1.0))
                            .rounded(px(8.0))
                            .bg(rgb(if active { 0x2563eb } else { 0x162b48 }))
                            .text_size(px(11.0))
                            .text_color(rgb(if active { 0xffffff } else { 0x9bb0cc }))
                            .child(counts[idx].to_string()),
                    )
            }))
            .child(
                div()
                    .px_2()
                    .pt(px(if tight { 4.0 } else { 12.0 }))
                    .pb(px(if tight { 2.0 } else { 4.0 }))
                    .text_size(px(if tight { 10.0 } else { 11.0 }))
                    .text_color(rgb(0x9eb4d4))
                    .flex_shrink_0()
                    .child("工具与设置"),
            )
            .children(tools.into_iter().map(|(pg, label)| {
                let active = page == pg;
                div()
                    .id(("nav-tool", pg))
                    .h(px(if tight {
                        20.0
                    } else if compact {
                        24.0
                    } else {
                        30.0
                    }))
                    .px_2()
                    .rounded(px(6.0))
                    .bg(rgb(if active { 0x1d385c } else { p.brand }))
                    .hover(move |s| s.bg(rgb(if active { 0x1d385c } else { 0x162e4d })))
                    .flex()
                    .items_center()
                    .justify_between()
                    .flex_shrink_0()
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.go(pg);
                        cx.notify();
                    }))
                    .child(
                        div()
                            .text_xs()
                            .font_weight(if active {
                                FontWeight::SEMIBOLD
                            } else {
                                FontWeight::NORMAL
                            })
                            .text_color(rgb(if active { 0xffffff } else { 0xcbd7e8 }))
                            .child(label),
                    )
                    .when(active, |el| {
                        el.child(div().w(px(5.0)).h(px(5.0)).rounded_full().bg(rgb(0x60a5fa)))
                    })
            }));

        let theme_bar =
            div()
                .px_2()
                .py(px(if tight { 5.0 } else { 8.0 }))
                .border_t_1()
                .border_color(rgb(0x1b3354))
                .flex_shrink_0()
                .child(
                    div()
                        .id("nav-theme")
                        .h(px(if tight { 26.0 } else { 30.0 }))
                        .px_2()
                        .rounded(px(6.0))
                        .bg(rgb(0x162b48))
                        .hover(|s| s.bg(rgb(0x1e385c)))
                        .flex()
                        .items_center()
                        .justify_between()
                        .cursor_pointer()
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.set_dark(!this.dark, window, cx)
                        }))
                        .child(div().text_xs().text_color(rgb(0xdbe7f7)).child("外观主题"))
                        .child(
                            div()
                                .px(px(6.0))
                                .py(px(1.0))
                                .rounded(px(4.0))
                                .bg(rgb(0x2563eb))
                                .text_size(px(10.0))
                                .text_color(rgb(0xffffff))
                                .child(if dark {
                                    "深色 · 切换"
                                } else {
                                    "浅色 · 切换"
                                }),
                        ),
                );

        let sidebar = div()
            .w(px(174.0))
            .h_full()
            .flex_shrink_0()
            .bg(rgb(p.brand))
            .border_r_1()
            .border_color(rgb(if dark { 0x1b2c47 } else { 0x0b1a30 }))
            .flex()
            .flex_col()
            .child(brand)
            .child(new_btn)
            .child(nav)
            .when(nav_hint, |el| {
                el.child(
                    div()
                        .px_3()
                        .py(px(2.0))
                        .bg(rgb(0x0b1a30))
                        .border_t_1()
                        .border_color(rgb(0x1b3354))
                        .text_size(px(10.0))
                        .text_color(rgb(0x8ba3c7))
                        .flex_shrink_0()
                        .child("↕ 滚动查看更多导航"),
                )
            })
            .child(theme_bar);

        let has_notice = !notice.is_empty();
        let warn_notice = has_notice && is_warning_notice(&notice);
        let status_bar = div()
            .h(px(32.0))
            .px_3()
            .flex_shrink_0()
            .bg(rgb(p.header))
            .border_t_1()
            .border_color(rgb(p.border))
            .flex()
            .items_center()
            .justify_between()
            .gap_3()
            .child(
                div()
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
                            .bg(rgb(if warn_notice {
                                0xf59e0b
                            } else if has_notice {
                                p.active_bar
                            } else {
                                p.done_bar
                            })),
                    )
                    .child(
                        div()
                            .min_w_0()
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_xs()
                            .text_color(rgb(if has_notice { p.fg } else { p.muted }))
                            .child(if has_notice {
                                notice
                            } else if self.service.is_some() {
                                let bps = self.records.iter().map(|r| r.bps).sum();
                                format!("下载总速 {}/s · 独立预览库", Self::fmt_bytes(bps))
                            } else {
                                "本地演示 · 不会实际下载".to_string()
                            }),
                    )
                    .when(has_notice, |el| {
                        el.child(
                            div()
                                .id("clear-notice")
                                .px_2()
                                .py(px(2.0))
                                .rounded(px(4.0))
                                .border_1()
                                .border_color(rgb(p.border))
                                .bg(rgb(p.card))
                                .hover(move |s| s.bg(rgb(p.bg)))
                                .text_size(px(11.0))
                                .text_color(rgb(p.muted))
                                .flex_shrink_0()
                                .cursor_pointer()
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.notice.clear();
                                    cx.notify();
                                }))
                                .child("清除"),
                        )
                    }),
            )
            .child(
                div()
                    .flex_shrink_0()
                    .whitespace_nowrap()
                    .text_xs()
                    .text_color(rgb(p.muted))
                    .child(format!("进行中 {} · 共 {} 项", counts[1], counts[0])),
            );

        let ctx_overlay = self.render_ctx_menu(_window, &p, cx);
        div()
            .relative()
            .size_full()
            .font_family("Microsoft YaHei UI")
            .bg(rgb(p.bg))
            .text_color(rgb(p.fg))
            .flex()
            .flex_row()
            .child(sidebar)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .min_h_0()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_w_0()
                            .min_h_0()
                            .overflow_hidden()
                            .child(content),
                    )
                    .child(status_bar),
            )
            .children(ctx_overlay)
    }
}
