#![cfg_attr(all(target_os = "windows", not(test)), windows_subsystem = "windows")]

mod bridge;
mod capture;
mod demo;
mod desktop;
mod live;
mod migrate;
mod net;
mod ops;
mod prefs;
use dl_engine::Engine;
use live::{UiTx, UiUpdate, line, live_page, panel};
#[cfg(test)]
mod engine_tests;
mod service;
use service::{Action, Record, Service};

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

#[derive(Clone)]
struct Config {
    demo: bool,
    count: usize,
    active: usize,
    seed: u64,
    dark: bool,
    bench_secs: u64,
    bench_out: Option<PathBuf>,
    started: std::time::Instant,
}

fn parse_args() -> Config {
    let mut cfg = Config {
        demo: false,
        count: 100,
        active: 8,
        seed: 42,
        dark: false,
        bench_secs: 0,
        bench_out: None,
        started: std::time::Instant::now(),
    };
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        let (key, inline) = match arg.split_once('=') {
            Some((k, v)) => (k, Some(v.to_string())),
            None => (arg.as_str(), None),
        };
        match key {
            "--demo" => cfg.demo = true,
            "--dark" => cfg.dark = true,
            "--bench-secs" => {
                cfg.demo = true;
                if let Some(v) = inline.or_else(|| args.next()).and_then(|s| s.parse().ok()) {
                    cfg.bench_secs = v;
                }
            }
            "--bench-out" => {
                if let Some(v) = inline.or_else(|| args.next()) {
                    cfg.bench_out = Some(PathBuf::from(v));
                }
            }
            "--count" => {
                cfg.demo = true;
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

mod flows;
mod list;
mod network;
mod tools;
include!("shell.rs");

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
    let app_cfg = cfg.clone();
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
                let win_cfg = app_cfg.clone();
                let open_task =
                    gpui_kit::open_window(WindowOptions::default(), cx, move |window, cx| {
                        opened_in_win.store(true, Ordering::SeqCst);
                        append_log(&log_in_win, "window_opened");
                        window.set_window_title("Anything Downloader · 预览");
                        let mode = if win_cfg.dark {
                            ThemeMode::Dark
                        } else {
                            ThemeMode::Light
                        };
                        Theme::change(mode, Some(window), cx);
                        sync_titlebar_theme(window, win_cfg.dark);
                        cx.new(|cx| MainView::new(win_cfg.clone(), window, cx))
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
