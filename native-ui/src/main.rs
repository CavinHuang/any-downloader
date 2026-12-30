#![cfg_attr(all(target_os = "windows", not(test)), windows_subsystem = "windows")]

mod demo;

use gpui_kit::component::input::{Input, InputState};
use gpui_kit::{
    base::StyledExt,
    component::{Theme, ThemeMode},
    prelude::*,
    *,
};
use std::collections::hash_map::RandomState;
use std::fs::{self, OpenOptions};
use std::hash::{BuildHasher, Hash, Hasher};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

const MAX_COUNT: usize = 10_000;

#[cfg(target_os = "windows")]
fn sync_titlebar_theme(window: &Window, dark: bool) {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use windows_sys::Win32::Foundation::HWND;
    use windows_sys::Win32::Graphics::Dwm::{DWMWA_USE_IMMERSIVE_DARK_MODE, DwmSetWindowAttribute};

    let Ok(handle) = HasWindowHandle::window_handle(window) else {
        return;
    };
    let RawWindowHandle::Win32(win32) = handle.as_raw() else {
        return;
    };
    let hwnd = win32.hwnd.get() as HWND;
    let use_dark: i32 = i32::from(dark);
    // SAFETY: `hwnd` is a live Win32 window handle from `window`, and `use_dark` is a valid
    // `BOOL`-sized `i32` whose pointer and byte length remain valid for the DWM call.
    let _ = unsafe {
        DwmSetWindowAttribute(
            hwnd,
            DWMWA_USE_IMMERSIVE_DARK_MODE as u32,
            (&use_dark as *const i32).cast::<std::ffi::c_void>(),
            std::mem::size_of::<i32>() as u32,
        )
    };
}

#[cfg(not(target_os = "windows"))]
fn sync_titlebar_theme(_window: &Window, _dark: bool) {}

#[derive(Clone, Copy)]
struct Config {
    count: usize,
    active: usize,
    seed: u64,
    dark: bool,
}

fn parse_args() -> Config {
    let mut cfg = Config {
        count: 100,
        active: 8,
        seed: 42,
        dark: false,
    };
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        let (key, inline) = match arg.split_once('=') {
            Some((k, v)) => (k, Some(v.to_string())),
            None => (arg.as_str(), None),
        };
        match key {
            "--dark" => cfg.dark = true,
            "--count" => {
                if let Some(v) = inline.or_else(|| args.next()).and_then(|s| s.parse().ok()) {
                    cfg.count = v;
                }
            }
            "--active" => {
                if let Some(v) = inline.or_else(|| args.next()).and_then(|s| s.parse().ok()) {
                    cfg.active = v;
                }
            }
            "--seed" => {
                if let Some(v) = inline.or_else(|| args.next()).and_then(|s| s.parse().ok()) {
                    cfg.seed = v;
                }
            }
            _ => {}
        }
    }
    cfg.count = cfg.count.min(MAX_COUNT);
    cfg.active = cfg.active.min(cfg.count);
    cfg
}

fn make_log_path() -> PathBuf {
    let mut hasher = RandomState::new().build_hasher();
    std::process::id().hash(&mut hasher);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    nanos.hash(&mut hasher);
    let dir =
        std::env::temp_dir().join(format!("anything-downloader-d01-{:016x}", hasher.finish()));
    let _ = fs::create_dir_all(&dir);
    dir.join("app.log")
}

fn append_log(path: &Path, message: &str) {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    if let Ok(mut file) = OpenOptions::new().create(true).append(true).open(path) {
        let _ = writeln!(file, "[{secs}] {message}");
    }
}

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
                brand: 0x0B1B3B,
                bg: 0x0F172A,
                card: 0x1E293B,
                header: 0x162032,
                border: 0x334155,
                fg: 0xF1F5F9,
                muted: 0xCBD5E1,
                track: 0x334155,
                active_bar: 0x3B82F6,
                done_bar: 0x22C55E,
                idle_bar: 0x64748B,
                active_badge: (0x1E3A8A, 0x93C5FD),
                done_badge: (0x14532D, 0x86EFAC),
                idle_badge: (0x334155, 0xCBD5E1),
            }
        } else {
            Self {
                brand: 0x102A5C,
                bg: 0xF4F7FB,
                card: 0xFFFFFF,
                header: 0xF8FAFC,
                border: 0xE2E8F0,
                fg: 0x0F172A,
                muted: 0x64748B,
                track: 0xE2E8F0,
                active_bar: 0x2563EB,
                done_bar: 0x16A34A,
                idle_bar: 0x94A3B8,
                active_badge: (0xDBEAFE, 0x1D4ED8),
                done_badge: (0xDCFCE7, 0x15803D),
                idle_badge: (0xF1F5F9, 0x475569),
            }
        }
    }
}

struct MainView {
    tasks: Vec<demo::DemoTask>,
    active_count: usize,
    matched: Vec<usize>,
    scroll: UniformListScrollHandle,
    input: Entity<InputState>,
    query: String,
    dark: bool,
    _input_sub: Subscription,
}

impl MainView {
    fn new(cfg: Config, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let input = cx.new(|cx| InputState::new(window, cx).placeholder("筛选文件名..."));
        let _input_sub = cx.observe(&input, |this, input, cx| {
            let next = input.read(cx).value().to_string();
            if this.query != next {
                this.query = next;
                this.update_matched();
                cx.notify();
            }
        });
        let tasks = demo::fixtures(cfg.count, cfg.active, cfg.seed);
        let active_count = tasks.iter().filter(|t| t.active).count();
        let matched = (0..tasks.len()).collect();
        Self {
            tasks,
            active_count,
            matched,
            scroll: UniformListScrollHandle::new(),
            input,
            query: String::new(),
            dark: cfg.dark,
            _input_sub,
        }
    }

    fn update_matched(&mut self) {
        let needle = self.query.trim().to_lowercase();
        self.matched.clear();
        if needle.is_empty() {
            self.matched.extend(0..self.tasks.len());
        } else {
            self.matched.extend(
                self.tasks
                    .iter()
                    .enumerate()
                    .filter(|(_, t)| t.name.to_lowercase().contains(&needle))
                    .map(|(i, _)| i),
            );
        }
        if !self.matched.is_empty() {
            self.scroll.scroll_to_item(0, ScrollStrategy::Top);
        }
    }
}

fn render_row(task: &demo::DemoTask, p: &Palette) -> Div {
    let pct = task.percent.min(100);
    let (label, bar_color, (badge_bg, badge_fg)) = if pct >= 100 {
        ("已完成", p.done_bar, p.done_badge)
    } else if task.active {
        ("下载中", p.active_bar, p.active_badge)
    } else {
        ("已暂停", p.idle_bar, p.idle_badge)
    };
    let fill_w = px(152.0 * (f32::from(pct) / 100.0));
    div()
        .w_full()
        .px_4()
        .py_3()
        .border_t_1()
        .border_color(rgb(p.border))
        .flex()
        .items_center()
        .gap_4()
        .child(
            div()
                .flex_1()
                .min_w_0()
                .text_sm()
                .font_medium()
                .overflow_hidden()
                .whitespace_nowrap()
                .child(task.name.clone()),
        )
        .child(
            div()
                .w(px(210.0))
                .flex()
                .items_center()
                .gap_3()
                .child(
                    div()
                        .w(px(152.0))
                        .h(px(8.0))
                        .rounded_full()
                        .bg(rgb(p.track))
                        .overflow_hidden()
                        .child(div().h_full().w(fill_w).rounded_full().bg(rgb(bar_color))),
                )
                .child(
                    div()
                        .w(px(42.0))
                        .text_xs()
                        .text_color(rgb(p.muted))
                        .text_right()
                        .child(format!("{pct}%")),
                ),
        )
        .child(
            div().w(px(76.0)).flex().justify_center().child(
                div()
                    .px_2()
                    .py(px(2.0))
                    .rounded_full()
                    .bg(rgb(badge_bg))
                    .text_xs()
                    .font_medium()
                    .text_color(rgb(badge_fg))
                    .child(label),
            ),
        )
}

impl Render for MainView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = Palette::of(self.dark);
        let total = self.tasks.len();
        let active_count = self.active_count;
        let matched_len = self.matched.len();
        let rows = if matched_len == 0 {
            div()
                .flex_1()
                .min_h_0()
                .px_4()
                .py_6()
                .text_sm()
                .text_color(rgb(p.muted))
                .child("未找到匹配的下载任务")
                .into_any_element()
        } else {
            div()
                .relative()
                .flex_1()
                .min_h_0()
                .w_full()
                .child(
                    gpui_kit::uniform_list(
                        "tasks",
                        matched_len,
                        cx.processor(|this, range: std::ops::Range<usize>, _, _| {
                            let p = Palette::of(this.dark);
                            range
                                .filter_map(|ix| {
                                    this.matched
                                        .get(ix)
                                        .and_then(|&task_ix| this.tasks.get(task_ix))
                                })
                                .map(|task| render_row(task, &p))
                                .collect::<Vec<_>>()
                        }),
                    )
                    .track_scroll(&self.scroll)
                    .size_full(),
                )
                .child(gpui_kit::component::scroll::Scrollbar::vertical(
                    &self.scroll,
                ))
                .into_any_element()
        };
        div()
            .size_full()
            .flex()
            .flex_col()
            .font_family("Microsoft YaHei UI")
            .bg(rgb(p.bg))
            .text_color(rgb(p.fg))
            .child(
                div()
                    .w_full()
                    .h(px(56.0))
                    .px_5()
                    .bg(rgb(p.brand))
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_3()
                            .child(
                                div()
                                    .text_lg()
                                    .font_bold()
                                    .text_color(rgb(0xFFFFFF))
                                    .child("Anything Downloader"),
                            )
                            .child(
                                div()
                                    .px_2()
                                    .py(px(2.0))
                                    .rounded_full()
                                    .bg(rgb(0x1D4ED8))
                                    .text_xs()
                                    .font_semibold()
                                    .text_color(rgb(0xE0ECFF))
                                    .child("预览"),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_4()
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(rgb(0xCBD5E1))
                                    .child(format!("总计 {total} 项 · 进行中 {active_count} 项")),
                            )
                            .child(
                                div()
                                    .id("theme-toggle")
                                    .px_3()
                                    .py(px(6.0))
                                    .rounded_md()
                                    .bg(rgb(0x1E3A8A))
                                    .hover(|s| s.bg(rgb(0x2563EB)))
                                    .cursor_pointer()
                                    .text_xs()
                                    .font_medium()
                                    .text_color(rgb(0xFFFFFF))
                                    .on_click(cx.listener(|this, _ev, window, cx| {
                                        this.dark = !this.dark;
                                        let mode = if this.dark {
                                            ThemeMode::Dark
                                        } else {
                                            ThemeMode::Light
                                        };
                                        Theme::change(mode, Some(window), cx);
                                        sync_titlebar_theme(window, this.dark);
                                        cx.notify();
                                    }))
                                    .child(if self.dark {
                                        "切换浅色"
                                    } else {
                                        "切换深色"
                                    }),
                            ),
                    ),
            )
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .p_5()
                    .flex()
                    .flex_col()
                    .gap_4()
                    .overflow_hidden()
                    .child(
                        div()
                            .w_full()
                            .p_3()
                            .rounded_lg()
                            .bg(rgb(p.card))
                            .border_1()
                            .border_color(rgb(p.border))
                            .flex()
                            .items_center()
                            .gap_4()
                            .child(div().flex_1().min_w_0().child(Input::new(&self.input)))
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(rgb(p.muted))
                                    .child(format!("匹配 {matched_len} 项 / 共 {total} 项")),
                            ),
                    )
                    .child(
                        div()
                            .w_full()
                            .rounded_lg()
                            .bg(rgb(p.card))
                            .border_1()
                            .border_color(rgb(p.border))
                            .flex_1()
                            .min_h_0()
                            .overflow_hidden()
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .w_full()
                                    .px_4()
                                    .py_2()
                                    .bg(rgb(p.header))
                                    .flex()
                                    .items_center()
                                    .gap_4()
                                    .text_xs()
                                    .font_semibold()
                                    .text_color(rgb(p.muted))
                                    .child(div().flex_1().child("文件名"))
                                    .child(div().w(px(210.0)).child("进度"))
                                    .child(div().w(px(76.0)).flex().justify_center().child("状态")),
                            )
                            .child(rows),
                    ),
            )
    }
}

#[cfg(windows)]
fn report_startup_error(reason: &str, log_path: &Path) {
    let description = format!(
        "Anything Downloader 启动失败：{reason}\n\n日志文件位置：\n{}",
        log_path.display()
    );
    let _ = rfd::MessageDialog::new()
        .set_level(rfd::MessageLevel::Error)
        .set_title("Anything Downloader 启动失败")
        .set_description(description.as_str())
        .set_buttons(rfd::MessageButtons::Ok)
        .show();
}

#[cfg(not(windows))]
fn report_startup_error(reason: &str, log_path: &Path) {
    eprintln!(
        "Anything Downloader 启动失败：{reason}\n日志文件位置：{}",
        log_path.display()
    );
}

fn main() {
    let cfg = parse_args();
    let log_path = make_log_path();
    append_log(
        &log_path,
        &format!(
            "startup count={} active={} seed={} dark={}",
            cfg.count, cfg.active, cfg.seed, cfg.dark
        ),
    );
    let panicked = Arc::new(AtomicBool::new(false));
    let panic_flag = Arc::clone(&panicked);
    let panic_log = log_path.clone();
    std::panic::set_hook(Box::new(move |info| {
        panic_flag.store(true, Ordering::SeqCst);
        append_log(&panic_log, &format!("panic: {info}"));
    }));
    let opened = Arc::new(AtomicBool::new(false));
    let opened_in_app = Arc::clone(&opened);
    let open_error: Arc<Mutex<Option<String>>> = Arc::new(Mutex::new(None));
    let open_error_in_app = Arc::clone(&open_error);
    let log_in_app = log_path.clone();
    let run_result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(move || {
        gpui_kit::application()
            .with_assets(gpui_kit::assets::Assets)
            .run(move |cx| {
                gpui_kit::init(cx);
                cx.on_window_closed(|cx, _| {
                    if cx.windows().is_empty() {
                        cx.quit();
                    }
                })
                .detach();
                let opened_in_win = Arc::clone(&opened_in_app);
                let log_in_win = log_in_app.clone();
                let open_task =
                    gpui_kit::open_window(WindowOptions::default(), cx, move |window, cx| {
                        opened_in_win.store(true, Ordering::SeqCst);
                        append_log(&log_in_win, "window_opened");
                        window.set_window_title("Anything Downloader · 预览");
                        let mode = if cfg.dark {
                            ThemeMode::Dark
                        } else {
                            ThemeMode::Light
                        };
                        Theme::change(mode, Some(window), cx);
                        sync_titlebar_theme(window, cfg.dark);
                        cx.new(|cx| MainView::new(cfg, window, cx))
                    });
                let opened_in_task = Arc::clone(&opened_in_app);
                let open_error_in_task = Arc::clone(&open_error_in_app);
                let log_in_task = log_in_app.clone();
                cx.spawn(async move |cx| {
                    if let Err(err) = open_task.await {
                        opened_in_task.store(false, Ordering::SeqCst);
                        let msg = format!("{err:#}");
                        append_log(&log_in_task, &format!("open_window_failed: {msg}"));
                        if let Ok(mut slot) = open_error_in_task.lock() {
                            *slot = Some(msg);
                        }
                        cx.update(|cx| cx.quit());
                    }
                })
                .detach();
            });
    }));
    let open_err = open_error.lock().ok().and_then(|mut slot| slot.take());
    if run_result.is_err() || panicked.load(Ordering::SeqCst) {
        append_log(&log_path, "render_startup_failed: runtime panic");
        report_startup_error("程序运行发生异常（panic），请查看日志定位原因。", &log_path);
        std::process::exit(1);
    } else if let Some(err) = open_err {
        append_log(&log_path, &format!("render_startup_failed: {err}"));
        report_startup_error(&format!("窗口创建失败：{err}"), &log_path);
        std::process::exit(1);
    } else if !opened.load(Ordering::SeqCst) {
        append_log(
            &log_path,
            "render_startup_failed: window was not initialized",
        );
        report_startup_error(
            "主窗口未能完成初始化，请检查图形驱动或运行环境。",
            &log_path,
        );
        std::process::exit(1);
    } else {
        append_log(&log_path, "shutdown ok");
    }
}
