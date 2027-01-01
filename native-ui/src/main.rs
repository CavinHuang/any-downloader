#![cfg_attr(all(target_os = "windows", not(test)), windows_subsystem = "windows")]

mod bridge;
mod capture;
mod completed_popup;
mod demo;
mod desktop;
mod live;
mod migrate;
mod net;
mod ops;
mod popups;
mod prefs;
mod remote;
mod speed_popup;
mod updater;
use dl_engine::Engine;
use live::{UiTx, UiUpdate, line, live_page, panel};
#[cfg(test)]
mod engine_tests;
mod service;
use service::{Action, Record, Service};

use gpui_kit::assets::IconName as LucideIcon;
use gpui_kit::base::animation::{EffectTransition, ease_out_cubic};
use gpui_kit::component::{
    ActiveTheme, ColorName, Disableable, Icon, Sizable, Theme, ThemeMode, ThemeRegistry, TitleBar,
    WindowExt,
    alert::Alert,
    button::{Button, ButtonVariant, ButtonVariants},
    chart::AreaChart,
    checkbox::Checkbox,
    clipboard::Clipboard,
    collapsible::Collapsible,
    description_list::{DescriptionItem, DescriptionList},
    empty::{
        Empty, EmptyContent, EmptyDescription, EmptyHeader, EmptyMedia, EmptyMediaVariant,
        EmptyTitle,
    },
    form::{field, v_form},
    group_box::{GroupBox, GroupBoxVariants},
    input::{Input, InputEvent, InputState, NumberInput},
    kbd::Kbd,
    label::Label,
    link::Link,
    menu::{ContextMenuExt, PopupMenuItem},
    notification::Notification,
    pagination::Pagination,
    progress::Progress,
    scroll::{ScrollableElement, Scrollbar},
    separator::Separator,
    sidebar::{
        Sidebar, SidebarCollapsible, SidebarFooter, SidebarGroup, SidebarMenu, SidebarMenuItem,
        SidebarToggleButton,
    },
    status_bar::StatusBar,
    switch::Switch,
    tab::{Tab, TabBar},
    tag::Tag,
};
use gpui_kit::{base::StyledExt, prelude::*, *};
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
const UI_FONT: &str = "Microsoft YaHei UI";
#[cfg(not(target_os = "windows"))]
const UI_FONT: &str = ".SystemUIFont";

#[cfg(target_os = "windows")]
const MONO_FONT: &str = "Consolas";
#[cfg(target_os = "macos")]
const MONO_FONT: &str = "Menlo";
#[cfg(not(any(target_os = "windows", target_os = "macos")))]
const MONO_FONT: &str = "DejaVu Sans Mono";

fn brand_logo() -> Arc<gpui_kit::Image> {
    static LOGO: std::sync::OnceLock<Arc<gpui_kit::Image>> = std::sync::OnceLock::new();
    Arc::clone(LOGO.get_or_init(|| {
        Arc::new(gpui_kit::Image::from_bytes(
            gpui_kit::ImageFormat::Png,
            include_bytes!("../../src-tauri/icons/128x128.png").to_vec(),
        ))
    }))
}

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
    log_dir: PathBuf,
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
        log_dir: std::env::temp_dir(),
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
    let base = service::root().join("logs");
    let dir = base.join(format!("run-{:016x}", hasher.finish()));
    let dir = if fs::create_dir_all(&dir).is_ok() {
        dir
    } else {
        let fallback =
            std::env::temp_dir().join(format!("anything-downloader-logs-{:016x}", hasher.finish()));
        let _ = fs::create_dir_all(&fallback);
        fallback
    };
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

fn handle_cli_maintenance() -> Option<i32> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.is_empty() {
        return None;
    }
    if args.iter().any(|a| a == "--version") {
        println!("anything-downloader {}", env!("CARGO_PKG_VERSION"));
        return Some(0);
    }
    let find_flag = |name: &str| -> Option<PathBuf> {
        let mut iter = args.iter();
        while let Some(arg) = iter.next() {
            if arg == name {
                return iter.next().map(PathBuf::from);
            }
            if let Some(rest) = arg.strip_prefix(name).and_then(|s| s.strip_prefix('=')) {
                return Some(PathBuf::from(rest));
            }
        }
        None
    };
    let migrate_src = find_flag("--migrate-from");
    let rollback_src = find_flag("--rollback-from");
    if migrate_src.is_none() && rollback_src.is_none() {
        return None;
    }
    let root = service::root();
    if let Err(err) = fs::create_dir_all(&root) {
        eprintln!("无法创建数据目录：{err}");
        return Some(1);
    }
    let lock_path = root.join(".lock");
    let lock_file = match OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(&lock_path)
    {
        Ok(f) => f,
        Err(err) => {
            eprintln!("无法打开实例锁文件：{err}");
            return Some(1);
        }
    };
    match lock_file.try_lock() {
        Ok(()) => {}
        Err(std::fs::TryLockError::WouldBlock) => {
            eprintln!(
                "另一个实例正在占用 {}，请先退出后再执行迁移或回退",
                root.display()
            );
            return Some(2);
        }
        Err(std::fs::TryLockError::Error(err)) => {
            eprintln!("无法锁定数据目录：{err}");
            return Some(1);
        }
    }
    let rt = match tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    {
        Ok(rt) => rt,
        Err(err) => {
            eprintln!("无法初始化运行时：{err}");
            return Some(1);
        }
    };
    let code = if let Some(src) = migrate_src {
        match rt.block_on(migrate::migrate_sqlite_with_backup(&src, &root)) {
            Ok(report) => {
                println!(
                    "migrated_tasks={} backup={}",
                    report.migrated_tasks,
                    report
                        .backup_path
                        .as_deref()
                        .map_or("none".to_string(), |p| p.display().to_string())
                );
                0
            }
            Err(err) => {
                eprintln!("迁移失败：{err}");
                1
            }
        }
    } else if let Some(backup) = rollback_src {
        match migrate::rollback_migration(&backup, &root) {
            Ok(()) => {
                match rt.block_on(async {
                    let eng = Engine::open(&service::db_path(&root))
                        .await
                        .map_err(|e| e.to_string())?;
                    let n = eng.list_tasks(None).await.map_err(|e| e.to_string())?.len();
                    Ok::<usize, String>(n)
                }) {
                    Ok(n) => {
                        println!("rollback_ok tasks={n}");
                        0
                    }
                    Err(err) => {
                        eprintln!("回退后校验失败：{err}");
                        1
                    }
                }
            }
            Err(err) => {
                eprintln!("回退失败：{err}");
                1
            }
        }
    } else {
        0
    };
    drop(rt);
    drop(lock_file);
    Some(code)
}

fn main() {
    if let Some(code) = handle_cli_maintenance() {
        std::process::exit(code);
    }
    let mut cfg = parse_args();
    let log_path = make_log_path();
    if let Some(parent) = log_path.parent() {
        cfg.log_dir = parent.to_path_buf();
    }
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
            .with_assets(gpui_kit::assets::AllAssets)
            .run(move |cx| {
                gpui_kit::init(cx);
                gpui_kit::component::set_locale("zh-CN");
                init_app_theme(cx, app_cfg.dark);
                let main_win_id: Arc<Mutex<Option<WindowId>>> = Arc::new(Mutex::new(None));
                let main_win_id_close = Arc::clone(&main_win_id);
                cx.on_window_closed(move |cx, closed_id| {
                    let is_main = main_win_id_close
                        .lock()
                        .ok()
                        .and_then(|slot| *slot)
                        .is_some_and(|id| id == closed_id);
                    if is_main {
                        for win in cx.windows() {
                            if win.window_id() != closed_id {
                                let _ = win.update(cx, |_, w, _| w.remove_window());
                            }
                        }
                        cx.quit();
                    } else if cx.windows().is_empty() {
                        cx.quit();
                    }
                })
                .detach();
                let opened_in_win = Arc::clone(&opened_in_app);
                let main_win_id_open = Arc::clone(&main_win_id);
                let log_in_win = log_in_app.clone();
                let win_cfg = app_cfg.clone();
                let main_opts = WindowOptions {
                    window_min_size: Some(size(px(860.0), px(540.0))),
                    ..TitleBar::window_options()
                };
                let open_task = gpui_kit::open_window(main_opts, cx, move |window, cx| {
                    opened_in_win.store(true, Ordering::SeqCst);
                    if let Ok(mut slot) = main_win_id_open.lock() {
                        *slot = Some(window.window_handle().window_id());
                    }
                    append_log(&log_in_win, "window_opened");
                    window.set_window_title("Anything Downloader");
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

#[cfg(test)]
mod tests {
    use gpui_kit::component::ThemeSet;

    #[test]
    fn theme_json_parses_light_and_dark_defaults() {
        let set: ThemeSet =
            serde_json::from_str(include_str!("theme.json")).expect("theme.json must parse");
        assert!(set.themes.iter().any(|t| t.name == "Anything Light"));
        assert!(set.themes.iter().any(|t| t.name == "Anything Dark"));
    }
}
