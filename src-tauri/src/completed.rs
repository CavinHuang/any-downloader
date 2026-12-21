//! 完成窗口只接收成品信息。后台下载和批量下载共用一个窗口。
use crate::{commands, progress, AppState};
use dl_model::{Task, TaskKind, TaskStatus};
use serde::Serialize;
use std::sync::Mutex;
use tauri::{AppHandle, Emitter, Manager, State};
use tauri_plugin_notification::NotificationExt;

pub const WINDOW: &str = "download-complete";

#[derive(Clone, Serialize)]
pub struct File {
    id: String,
    filename: String,
    dir: String,
    size: Option<u64>,
}

impl File {
    fn from_task(task: &Task) -> Self {
        Self {
            id: task.id.clone(),
            filename: task.filename.clone().unwrap_or_else(|| task.id.clone()),
            dir: task
                .dir
                .clone()
                .unwrap_or_else(commands::default_download_dir_impl),
            // HLS 的 total_bytes 在合并前可能是分片数。
            size: task.file_size.or_else(|| {
                (task.kind != TaskKind::Hls)
                    .then_some(task.total_bytes)
                    .flatten()
            }),
        }
    }
}

#[derive(Default)]
pub struct Completed(Mutex<Vec<File>>);

impl Completed {
    fn push(&self, file: File) {
        let mut files = self.0.lock().unwrap();
        if !files.iter().any(|item| item.id == file.id) {
            files.push(file);
        }
    }

    fn dismiss(&self, id: Option<&str>) -> Option<bool> {
        let mut files = self.0.lock().unwrap();
        let count = files.len();
        match id {
            Some(id) => files.retain(|item| item.id != id),
            None => files.clear(),
        }
        (files.len() != count).then(|| files.is_empty())
    }
}

fn show(app: &AppHandle, file: File) {
    let handle = app.clone();
    // 与系统关闭按钮串行，避免清空旧列表后隐藏刚到的下一项。
    let _ = app.run_on_main_thread(move || {
        let Some(window) = handle.get_webview_window(WINDOW) else {
            return;
        };
        handle.state::<Completed>().push(file);
        let _ = window.emit("completed-files-changed", ());
        if !window.is_visible().unwrap_or(false) {
            let _ = window.show();
            let _ = window.unminimize();
            let _ = window.set_focus();
        }
    });
}

pub fn dismiss(app: &AppHandle, id: Option<&str>) {
    let handle = app.clone();
    let id = id.map(String::from);
    let _ = app.run_on_main_thread(move || {
        let Some(window) = handle.get_webview_window(WINDOW) else {
            return;
        };
        let Some(empty) = handle.state::<Completed>().dismiss(id.as_deref()) else {
            return;
        };
        if empty {
            let _ = window.hide();
        }
        let _ = window.emit("completed-files-changed", ());
    });
}

#[tauri::command]
pub fn completed_files(completed: State<'_, Completed>) -> Vec<File> {
    completed.0.lock().unwrap().clone()
}

#[tauri::command]
pub fn dismiss_completed(app: AppHandle, id: Option<String>) {
    dismiss(&app, id.as_deref());
}

pub async fn on_done(app: &AppHandle, id: &str) {
    let options = progress::finish(app, id, Some(TaskStatus::Done));
    let state = app.state::<AppState>();
    let engine = &state.engine;
    let Ok(Some(task)) = engine.get_task(id).await else {
        return;
    };
    let file = File::from_task(&task);
    if !options.auto_close {
        show(app, file.clone());
    }
    if options.notify {
        let _ = app
            .notification()
            .builder()
            .title("下载完成")
            .body(&file.filename)
            .show();
    }

    let action = match options.action {
        progress::Action::None => return,
        progress::Action::OpenFolder => "open_folder".into(),
        progress::Action::Inherit => engine
            .get_setting("after_done")
            .await
            .ok()
            .flatten()
            .unwrap_or_else(|| "none".into()),
    };
    if action != "none" {
        let path = std::path::Path::new(&file.dir).join(&file.filename);
        let run_cmd = engine
            .get_setting("run_command")
            .await
            .ok()
            .flatten()
            .unwrap_or_default();
        commands::run_after_done(
            engine,
            &action,
            &run_cmd,
            &path.to_string_lossy(),
            &file.dir,
            id,
        )
        .await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn batched_completions_remain_available_until_dismissed() {
        let state = Completed::default();
        for id in ["one", "two", "one"] {
            state.push(File {
                id: id.into(),
                filename: id.into(),
                dir: "downloads".into(),
                size: Some(123),
            });
        }
        assert_eq!(state.0.lock().unwrap().len(), 2);
        assert_eq!(state.dismiss(Some("unrelated")), None);
        assert_eq!(state.dismiss(Some("one")), Some(false));
        assert_eq!(state.0.lock().unwrap()[0].id, "two");
        assert_eq!(state.dismiss(None), Some(true));
        assert!(state.0.lock().unwrap().is_empty());
    }
}
