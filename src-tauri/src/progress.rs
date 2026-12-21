//! 独立进度窗。任务开始时由 Rust 唤起，WebView 冷启动后可重新读取当前任务。
use crate::AppState;
use dl_model::{Task, TaskStatus};
use serde::{Deserialize, Serialize};
use std::sync::Mutex;
use tauri::{AppHandle, Emitter, Manager, State};

const WINDOW: &str = "download-progress";

#[derive(Clone, Copy, Default, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Action {
    #[default]
    Inherit,
    None,
    OpenFolder,
}

#[derive(Clone, Copy, Deserialize, Serialize)]
pub struct Completion {
    pub action: Action,
    pub notify: bool,
    pub auto_close: bool,
}

impl Default for Completion {
    fn default() -> Self {
        Self {
            action: Action::Inherit,
            notify: true,
            auto_close: false,
        }
    }
}

#[derive(Clone, Serialize)]
struct Target {
    id: String,
    label: String,
    #[serde(skip)]
    completion: Completion,
    #[serde(skip)]
    finished: bool,
    #[serde(skip)]
    idle: bool,
}

#[derive(Default, Clone, Serialize)]
pub struct Targets {
    selected: Option<String>,
    tasks: Vec<Target>,
}

impl Targets {
    fn track(&mut self, id: &str, label: &str, select: bool) {
        if select
            || self.selected.is_none()
            || self
                .tasks
                .iter()
                .any(|t| (t.finished || t.idle) && self.selected.as_ref() == Some(&t.id))
        {
            self.selected = Some(id.to_owned());
        }
        self.tasks.retain(|t| !t.finished || t.id == id);
        if let Some(t) = self.tasks.iter_mut().find(|t| t.id == id) {
            t.finished = false;
            if !select {
                t.idle = false;
            }
            t.label = label.to_owned();
        } else {
            self.tasks.push(Target {
                id: id.to_owned(),
                label: label.to_owned(),
                completion: Completion::default(),
                finished: false,
                idle: false,
            });
        }
    }

    fn finish(&mut self, id: &str, status: Option<TaskStatus>) -> Completion {
        let Some(index) = self.tasks.iter().position(|t| t.id == id) else {
            return Completion::default();
        };
        let opts = self.tasks[index].completion;
        let selected = self.selected.as_deref() == Some(id);
        if !selected || status != Some(TaskStatus::Canceled) {
            self.tasks.remove(index);
            if selected {
                self.selected = self.tasks.first().map(|t| t.id.clone());
            }
        } else {
            self.tasks[index].finished = true;
        }
        opts
    }
}

#[derive(Default)]
pub struct Progress(Mutex<Targets>);

pub fn set_idle(app: &AppHandle, id: &str, idle: bool) {
    let state = app.state::<Progress>();
    let mut targets = state.0.lock().unwrap();
    if let Some(target) = targets.tasks.iter_mut().find(|t| t.id == id) {
        target.idle = idle;
    }
}

pub fn show(app: &AppHandle, id: &str, label: &str, explicit: bool) {
    let Some(w) = app.get_webview_window(WINDOW) else {
        return;
    };
    let hidden = !w.is_visible().unwrap_or(false);
    app.state::<Progress>()
        .0
        .lock()
        .unwrap()
        .track(id, label, explicit || hidden);
    let _ = w.emit("progress-targets", ());
    if explicit || hidden {
        let _ = w.show();
        let _ = w.unminimize();
        let _ = w.set_focus();
    }
}

// 非当前任务完成时不抢焦点。关闭窗口或切换任务不会丢失已选择的完成动作。
pub fn finish(app: &AppHandle, id: &str, status: Option<TaskStatus>) -> Completion {
    let state = app.state::<Progress>();
    let (options, empty) = {
        let mut targets = state.0.lock().unwrap();
        let options = targets.finish(id, status);
        (options, targets.tasks.is_empty())
    };
    if let Some(w) = app.get_webview_window(WINDOW) {
        if empty {
            let _ = w.hide();
        }
        let _ = w.emit("progress-targets", ());
    }
    options
}

#[tauri::command]
pub fn progress_targets(progress: State<'_, Progress>) -> Targets {
    progress.0.lock().unwrap().clone()
}

#[tauri::command]
pub async fn show_progress(
    app: AppHandle,
    state: State<'_, AppState>,
    id: String,
) -> Result<(), String> {
    let task = state
        .engine
        .get_task(&id)
        .await
        .map_err(|e| e.to_string())?
        .ok_or("task not found")?;
    let label = task
        .filename
        .as_deref()
        .unwrap_or_else(|| task.url.split(['?', '#']).next().unwrap_or_default());
    show(&app, &id, label, true);
    set_idle(
        &app,
        &id,
        matches!(task.status, TaskStatus::Paused | TaskStatus::Failed),
    );
    Ok(())
}

#[derive(Serialize)]
pub struct Snapshot {
    task: Task,
    rate: Option<u64>,
    default_rate: u64,
    completion: Completion,
}

#[tauri::command]
pub async fn progress_snapshot(
    state: State<'_, AppState>,
    progress: State<'_, Progress>,
    id: String,
) -> Result<Option<Snapshot>, String> {
    let Some(mut task) = state
        .engine
        .get_task(&id)
        .await
        .map_err(|e| e.to_string())?
    else {
        return Ok(None);
    };
    task.headers_json = None;
    task.headers_ref = None;
    task.proxy = None;
    task.postprocess_json = None;
    task.mirrors_json = None;
    task.variants_json = None;
    let default_rate = state
        .engine
        .get_setting("task_bps")
        .await
        .map_err(|e| e.to_string())?
        .and_then(|s| s.parse().ok())
        .unwrap_or(0);
    let targets = progress.0.lock().unwrap();
    let Some(target) = targets.tasks.iter().find(|t| t.id == id) else {
        return Ok(None);
    };
    Ok(Some(Snapshot {
        task,
        rate: state.engine.task_rate(&id),
        default_rate,
        completion: target.completion,
    }))
}

#[tauri::command]
pub async fn set_progress_rate(
    state: State<'_, AppState>,
    id: String,
    rate: Option<u64>,
) -> Result<(), String> {
    state
        .engine
        .set_task_rate(&id, rate)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn set_progress_completion(
    progress: State<'_, Progress>,
    id: String,
    options: Completion,
) -> Result<(), String> {
    let mut targets = progress.0.lock().unwrap();
    let target = targets
        .tasks
        .iter_mut()
        .find(|t| t.id == id && !t.finished)
        .ok_or("task already finished")?;
    target.completion = options;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn new_download_replaces_paused_selection_without_losing_it() {
        let mut list = Targets::default();
        list.track("a", "A", false);
        list.tasks[0].idle = true;
        list.track("b", "B", false);
        assert_eq!(list.tasks.len(), 2);
        assert_eq!(list.selected.as_deref(), Some("b"));
    }

    #[test]
    fn batch_keeps_selected_task_and_auto_close_advances() {
        let mut list = Targets::default();
        list.track("a", "A", false);
        list.tasks[0].completion.auto_close = true;
        list.track("b", "B", false);
        list.track("a", "A", false);
        assert_eq!(list.tasks.len(), 2);
        assert_eq!(list.selected.as_deref(), Some("a"));
        assert!(list.finish("a", Some(TaskStatus::Done)).auto_close);
        assert_eq!(list.selected.as_deref(), Some("b"));
        // 默认完成后由独立完成窗口接管，进度窗不保留已完成任务。
        assert!(!list.finish("b", Some(TaskStatus::Done)).auto_close);
        assert!(list.selected.is_none());
        list.track("c", "C", false);
        assert_eq!(list.tasks.len(), 1);
        assert_eq!(list.selected.as_deref(), Some("c"));
        list.finish("c", None);
        assert!(list.selected.is_none());
    }
}
