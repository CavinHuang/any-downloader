//! 浏览器和桌面端的下载请求先留在内存里，用户确认后才建任务。请求头和文档正文不发给 WebView。
use std::collections::{BTreeMap, VecDeque};
use std::sync::Mutex;

use dl_engine::Engine;
use dl_ipc::BrowserBatch;
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, Manager, State};

use tokio::sync::oneshot;

use crate::AppState;

const CATEGORIES: [&str; 6] = ["视频", "音乐", "压缩包", "文档", "软件", "图片"];
const FOLDERS: &str = "confirmation_folders";
type Folders = BTreeMap<String, String>;

async fn saved_folders(engine: &Engine) -> Result<Folders, String> {
    let value = engine
        .get_setting(FOLDERS)
        .await
        .map_err(|e| e.to_string())?;
    let mut folders: Folders = value
        .and_then(|v| serde_json::from_str(&v).ok())
        .unwrap_or_default();
    folders.retain(|cat, dir| {
        CATEGORIES.contains(&cat.as_str()) && std::path::Path::new(dir).is_absolute()
    });
    Ok(folders)
}

fn can_probe(item: &dl_model::CreateTask) -> bool {
    tauri::Url::parse(&item.url).is_ok_and(|url| {
        item.kind.unwrap_or_else(|| Engine::kind_for_url(&url)) == dl_model::TaskKind::Http
    })
}

pub const WINDOW: &str = "download-confirm";

// 桌面端提交者等待确认结果。取消返回 None，确认返回未成功的链接下标。
type Reply = oneshot::Sender<Option<Vec<usize>>>;

struct Request {
    id: u64,
    batch: BrowserBatch,
    reply: Option<Reply>,
}

#[derive(Default)]
pub struct Pending(Mutex<Queue>);

#[derive(Default)]
struct Queue {
    next_id: u64,
    requests: VecDeque<Request>,
}

#[derive(Serialize)]
pub struct Preview {
    queue: bool,
    id: u64,
    files: Vec<FileInfo>,
    dir: String,
    categorize: bool,
    browser: bool,
    can_probe: bool,
    can_defer: bool,
    category: Option<&'static str>,
    folders: Folders,
    remembered: Vec<String>,
}

#[derive(Serialize)]
struct FileInfo {
    url: String,
    filename: Option<String>,
}

impl Pending {
    fn is_empty(&self) -> bool {
        self.0.lock().unwrap().requests.is_empty()
    }

    fn push(&self, mut batch: BrowserBatch, reply: Option<Reply>) -> Result<(), String> {
        for item in &mut batch.downloads {
            if let Some(url) = dl_net::interstitial::unwrap_wrapped_link(&item.url) {
                item.url = url;
            }
        }
        let count = batch.downloads.len() + batch.documents.len();
        if count == 0 || batch.downloads.iter().any(|item| {
            !matches!(tauri::Url::parse(&item.url), Ok(url) if matches!(url.scheme(), "http" | "https"))
        }) {
            return Err("invalid browser download".into());
        }
        let mut q = self.0.lock().unwrap();
        if q.requests.len() >= 32 {
            return Err("too many pending browser downloads".into());
        }
        q.next_id += 1;
        let id = q.next_id;
        q.requests.push_back(Request { id, batch, reply });
        Ok(())
    }

    fn take(&self, id: u64, later: bool) -> Result<Request, String> {
        let mut q = self.0.lock().unwrap();
        if !matches!(q.requests.front(), Some(front) if front.id == id) {
            return Err("request already handled".into());
        }
        if later && !q.requests.front().unwrap().batch.documents.is_empty() {
            return Err("文档需立即保存".into());
        }
        Ok(q.requests.pop_front().unwrap())
    }

    fn preview(&self, default_dir: String, auto: bool, saved: Folders) -> Option<Preview> {
        let q = self.0.lock().unwrap();
        let Request { id, batch, reply } = q.requests.front()?;
        let files: Vec<_> = batch
            .downloads
            .iter()
            .map(|item| FileInfo {
                url: item.url.clone(),
                filename: item.filename.as_deref().map(dl_filename::sanitize),
            })
            .chain(batch.documents.iter().map(|doc| FileInfo {
                url: doc.source_url.clone().unwrap_or_default(),
                filename: Some(dl_filename::sanitize(&doc.filename)),
            }))
            .collect();
        let explicit = batch.dir.clone().filter(|s| !s.trim().is_empty());
        let single = files.len() == 1;
        let categorize = auto && explicit.is_none() && !single;
        let mut folders = Folders::new();
        let mut category = None;
        if single {
            folders.insert(String::new(), default_dir.clone());
            for cat in CATEGORIES {
                let path = std::path::Path::new(&default_dir).join(cat);
                folders.insert(
                    cat.into(),
                    saved
                        .get(cat)
                        .cloned()
                        .unwrap_or_else(|| path.display().to_string()),
                );
            }
            if explicit.is_none() {
                category = if batch.documents.is_empty() {
                    files[0]
                        .filename
                        .as_deref()
                        .and_then(Engine::category_for_name)
                        .or_else(|| Engine::category_for(&files[0].url))
                } else {
                    Some("文档")
                }
                .filter(|cat| auto || saved.contains_key(*cat));
            }
        }
        let dir = explicit
            .or_else(|| category.and_then(|cat| folders.get(cat).cloned()))
            .unwrap_or(default_dir);
        Some(Preview {
            id: *id,
            browser: reply.is_none(),
            queue: batch.queue,
            categorize,
            can_probe: single && batch.downloads.first().is_some_and(can_probe),
            can_defer: batch.documents.is_empty(),
            category,
            folders,
            remembered: saved.into_keys().collect(),
            files,
            dir,
        })
    }
}

fn enqueue(app: &AppHandle, batch: BrowserBatch, reply: Option<Reply>) -> Result<(), String> {
    let window = app
        .get_webview_window(WINDOW)
        .ok_or("missing confirmation window")?;
    app.state::<Pending>().push(batch, reply)?;
    // 直接唤起独立窗口，不恢复托盘中的主窗口，也不依赖其 JS 定时器。
    let _ = window.show();
    let _ = window.unminimize();
    let _ = window.set_focus();
    let _ = window.emit("download-pending", ());
    Ok(())
}

pub fn handler(app: AppHandle) -> dl_ipc::ConfirmHandler {
    std::sync::Arc::new(move |batch| enqueue(&app, batch, None))
}

#[tauri::command]
pub async fn request_download(
    app: AppHandle,
    urls: Vec<String>,
    queue: Option<bool>,
) -> Result<Option<Vec<usize>>, String> {
    let batch = BrowserBatch {
        queue: queue.unwrap_or(false),
        downloads: urls.into_iter().map(dl_model::CreateTask::of).collect(),
        ..Default::default()
    };
    let (tx, rx) = oneshot::channel();
    enqueue(&app, batch, Some(tx))?;
    rx.await
        .map_err(|_| "confirmation window unavailable".into())
}

#[tauri::command]
pub async fn pending_browser_download(
    window: tauri::WebviewWindow,
    pending: State<'_, Pending>,
    state: State<'_, AppState>,
) -> Result<Option<Preview>, String> {
    if window.label() != WINDOW {
        return Err("unexpected window".into());
    }
    if pending.is_empty() {
        // 主线程执行隐藏前再查队列，避免把刚抵达的下一批请求隐藏。
        let target = window.clone();
        window
            .run_on_main_thread(move || {
                if target.state::<Pending>().is_empty() {
                    let _ = target.hide();
                }
            })
            .map_err(|e| e.to_string())?;
        return Ok(None);
    }
    let dir = state
        .engine
        .get_setting("default_dir")
        .await
        .map_err(|e| e.to_string())?
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(crate::commands::default_download_dir_impl);
    let auto = state
        .engine
        .get_setting("auto_categorize")
        .await
        .map_err(|e| e.to_string())?;
    let saved = saved_folders(&state.engine).await?;
    Ok(pending.preview(dir, auto.as_deref() == Some("on"), saved))
}

// 只有用户明确点击查询时才发送 Range 请求。WebView 不能指定 URL 或读取请求头。
#[tauri::command]
pub async fn probe_pending_download(
    window: tauri::WebviewWindow,
    pending: State<'_, Pending>,
    state: State<'_, AppState>,
    id: u64,
) -> Result<serde_json::Value, String> {
    if window.label() != WINDOW {
        return Err("unexpected window".into());
    }
    probe_current(&state.engine, &pending, id).await
}

async fn probe_current(
    engine: &Engine,
    pending: &Pending,
    id: u64,
) -> Result<serde_json::Value, String> {
    let item = {
        let q = pending.0.lock().unwrap();
        let batch = &q
            .requests
            .front()
            .filter(|r| r.id == id)
            .ok_or("request already handled")?
            .batch;
        match batch.downloads.as_slice() {
            [item] if batch.documents.is_empty() && can_probe(item) => item.clone(),
            _ => return Err("not a direct download".into()),
        }
    };
    let proxy = match item.proxy.filter(|v| !v.trim().is_empty()) {
        Some(p) => Some(p),
        None => engine.effective_proxy().await.map_err(|e| e.to_string())?,
    };
    let headers = item
        .headers
        .unwrap_or_default()
        .into_iter()
        .map(|(k, v)| (k.to_ascii_lowercase(), v))
        .collect();
    let client = dl_net::build_client(proxy.as_deref()).map_err(|e| e.to_string())?;
    let r = dl_net::probe::probe(&client, &item.url, &headers)
        .await
        .map_err(|e| e.to_string())?;
    Ok(
        serde_json::json!({"filename":r.filename.as_deref().map(dl_filename::sanitize),"total_bytes":r.total_bytes,"mime":r.mime,"segmented":r.segmented}),
    )
}

#[derive(Default, Deserialize)]
pub struct Options {
    #[serde(default)]
    later: bool,
    category: Option<String>,
    remember: Option<bool>,
}

impl Options {
    async fn save_folder(&self, engine: &Engine, dir: Option<&str>) -> Result<(), String> {
        let (Some(cat), Some(remember), Some(dir)) = (self.category.as_deref(), self.remember, dir)
        else {
            return Ok(());
        };
        if !CATEGORIES.contains(&cat) {
            return Err("invalid category".into());
        }
        let mut saved = saved_folders(engine).await?;
        if remember {
            saved.insert(cat.into(), dir.into());
        } else {
            saved.remove(cat);
        }
        engine
            .set_setting(
                FOLDERS,
                &serde_json::to_string(&saved).map_err(|e| e.to_string())?,
            )
            .await
            .map_err(|e| e.to_string())
    }
}

#[derive(Clone, Serialize, Default)]
pub struct Summary {
    #[serde(skip)]
    skipped: Vec<usize>,
    later: bool,
    ok: usize,
    duplicate: usize,
    failed: usize,
    error: Option<String>,
}

impl Summary {
    fn record(&mut self, result: dl_error::Res<dl_model::Task>) {
        if result.is_err() {
            self.skipped.push(self.ok + self.duplicate + self.failed);
        }
        match result {
            Ok(_) => self.ok += 1,
            Err(e) if matches!(e.kind, dl_error::ErrorKind::TaskExists { .. }) => {
                self.duplicate += 1
            }
            Err(e) => {
                self.failed += 1;
                self.error.get_or_insert_with(|| e.to_string());
            }
        }
    }
}

#[tauri::command]
pub async fn resolve_browser_download(
    window: tauri::WebviewWindow,
    state: State<'_, AppState>,
    id: u64,
    accept: bool,
    dir: Option<String>,
    filename: Option<String>,
    options: Option<Options>,
) -> Result<Summary, String> {
    if window.label() != WINDOW {
        return Err("unexpected window".into());
    }
    if accept
        && dir
            .as_deref()
            .is_some_and(|d| !std::path::Path::new(d).is_absolute())
    {
        return Err("请选择完整的保存目录".into());
    }
    let options = options.unwrap_or_default();
    let request = window
        .state::<Pending>()
        .take(id, accept && options.later)?;
    let result = resolve(&state.engine, request, accept, dir, filename, options).await;
    if accept {
        let _ = window.emit("downloads-submitted", &result);
    }
    Ok(result)
}

async fn resolve(
    engine: &Engine,
    request: Request,
    accept: bool,
    dir: Option<String>,
    filename: Option<String>,
    options: Options,
) -> Summary {
    let Request { batch, reply, .. } = request;
    let mut result = if accept {
        let mut result = submit_batch(engine, batch, dir.clone(), filename, options.later).await;
        if result.ok > 0 {
            if let Err(e) = options.save_folder(engine, dir.as_deref()).await {
                result.error = Some(format!("未能记住目录：{e}"));
            }
        }
        result
    } else {
        Summary::default()
    };
    if let Some(reply) = reply {
        let _ = reply.send(accept.then(|| std::mem::take(&mut result.skipped)));
    }
    result
}

async fn submit_batch(
    engine: &Engine,
    batch: BrowserBatch,
    dir: Option<String>,
    filename: Option<String>,
    later: bool,
) -> Summary {
    let mut summary = Summary {
        later,
        ..Default::default()
    };
    let single = batch.downloads.len() + batch.documents.len() == 1;
    let name = filename
        .filter(|s| !s.trim().is_empty())
        .map(|s| dl_filename::sanitize(&s));
    for mut item in batch.downloads {
        item.dir = dir.clone();
        if single {
            item.filename = name.clone();
        } else {
            item.filename = item.filename.as_deref().map(dl_filename::sanitize);
        }
        let result = if later {
            engine.create_paused_task(item).await
        } else {
            match engine.create_task(item).await {
                Ok(task) if !single || batch.queue => Ok(task),
                Ok(task) => engine.start(&task.id).await,
                Err(e) => Err(e),
            }
        };
        summary.record(result);
    }
    if !single && !batch.queue && !later && summary.ok > 0 {
        let _ = engine.start_queue().await;
    }
    for mut doc in batch.documents {
        doc.dir = dir.clone();
        if single {
            if let Some(name) = &name {
                doc.filename = name.clone();
            }
        }
        summary.record(engine.create_content_task(doc).await);
    }
    summary
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn downloads_to_approved_location_only_after_confirmation() {
        use dl_testserver::{Options, Server, Source};
        use std::time::Duration;

        let data = vec![42; 65536];
        let server = Server::start(Source::mem(data.clone()), Options::default()).unwrap();
        let tmp = tempfile::tempdir().unwrap();
        let engine = Engine::open(&tmp.path().join("test.db")).await.unwrap();
        let dir = tmp.path().join("chosen");
        let pending = Pending::default();
        let submit = || {
            let (tx, rx) = oneshot::channel();
            pending
                .push(
                    dl_ipc::BrowserBatch {
                        downloads: vec![dl_model::CreateTask::of(server.url())],
                        ..Default::default()
                    },
                    Some(tx),
                )
                .unwrap();
            let preview = pending
                .preview(String::new(), false, Folders::new())
                .unwrap();
            assert!(!preview.browser);
            (pending.take(preview.id, false).unwrap(), rx)
        };
        let (first, canceled) = submit();
        resolve(&engine, first, false, None, None, Default::default()).await;
        assert_eq!(canceled.await.unwrap(), None);
        let (second, approved) = submit();
        assert!(engine.list_tasks(None).await.unwrap().is_empty());
        assert!(!dir.exists());
        let result = resolve(
            &engine,
            second,
            true,
            Some(dir.display().to_string()),
            Some("approved.bin".into()),
            Default::default(),
        )
        .await;
        assert_eq!(result.ok, 1, "{:?}", result.error);
        assert_eq!(approved.await.unwrap(), Some(vec![]));
        let output = dir.join("approved.bin");
        tokio::time::timeout(Duration::from_secs(10), async {
            while !output.exists() {
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        })
        .await
        .unwrap();
        assert_eq!(std::fs::read(output).unwrap(), data);
    }

    #[tokio::test]
    async fn probe_then_defer_remembers_location_and_resume_downloads() {
        let data = vec![13; 32768];
        let server = dl_testserver::Server::start(
            dl_testserver::Source::mem(data.clone()),
            Default::default(),
        )
        .unwrap();
        let tmp = tempfile::tempdir().unwrap();
        let engine = Engine::open(&tmp.path().join("test.db")).await.unwrap();
        let dir = tmp.path().join("archives");
        let path = dir.display().to_string();
        let pending = Pending::default();
        let submit = || {
            let mut item = dl_model::CreateTask::of(server.url());
            item.filename = Some("archive.zip".into());
            pending
                .push(
                    BrowserBatch {
                        downloads: vec![item],
                        ..Default::default()
                    },
                    None,
                )
                .unwrap();
        };
        submit();
        let info = probe_current(&engine, &pending, 1).await.unwrap();
        assert_eq!(info["total_bytes"], data.len());
        assert_eq!(info["segmented"], true);
        assert!(engine.list_tasks(None).await.unwrap().is_empty());
        let opts = Options {
            later: true,
            category: Some("压缩包".into()),
            remember: Some(true),
        };
        let result = resolve(
            &engine,
            pending.take(1, true).unwrap(),
            true,
            Some(path.clone()),
            Some("later.zip".into()),
            opts,
        )
        .await;
        assert_eq!(result.ok, 1, "{:?}", result.error);
        assert!(probe_current(&engine, &pending, 1).await.is_err());
        let task = engine.list_tasks(None).await.unwrap().pop().unwrap();
        assert_eq!(task.status, dl_model::TaskStatus::Paused);
        assert_eq!(task.downloaded_bytes, 0);
        assert!(!dir.exists());
        submit();
        let next = pending
            .preview("base".into(), false, saved_folders(&engine).await.unwrap())
            .unwrap();
        assert_eq!(next.dir, path);
        assert_eq!(next.category, Some("压缩包"));
        assert!(next.can_probe && next.can_defer);
        engine.resume(&task.id).await.unwrap();
        let output = dir.join("later.zip");
        tokio::time::timeout(std::time::Duration::from_secs(10), async {
            while !output.exists() {
                tokio::time::sleep(std::time::Duration::from_millis(20)).await;
            }
        })
        .await
        .unwrap();
        assert_eq!(std::fs::read(output).unwrap(), data);
    }

    #[test]
    fn document_cannot_be_deferred_or_probed() {
        let pending = Pending::default();
        pending
            .push(
                serde_json::from_value(serde_json::json!({
                    "documents": [{"filename":"article.md","content":"sensitive text"}]
                }))
                .unwrap(),
                None,
            )
            .unwrap();
        let preview = pending
            .preview(String::new(), true, Folders::new())
            .unwrap();
        assert!(!preview.can_probe && !preview.can_defer);
        assert!(!serde_json::to_string(&preview)
            .unwrap()
            .contains("sensitive text"));
        assert!(pending.take(preview.id, true).is_err());
        assert!(pending.take(preview.id, false).is_ok());
        assert!(!can_probe(&dl_model::CreateTask::of(
            "https://example.org/index.m3u8"
        )));
    }

    #[test]
    fn preview_is_private_and_resolves_only_once_in_order() {
        let pending = Pending::default();
        let batch = || {
            serde_json::from_value(serde_json::json!({
                "downloads": [{
                    "url": "https://example.org/archive.zip",
                    "headers": {"Cookie":"private"},
                    "filename":"sub/archive.zip"
                }]
            }))
            .unwrap()
        };
        pending.push(batch(), None).unwrap();
        pending.push(batch(), None).unwrap();
        let first = pending
            .preview("downloads".into(), true, Folders::new())
            .unwrap();
        assert!(first.dir.ends_with("压缩包"));
        assert_eq!(first.files[0].filename.as_deref(), Some("archive.zip"));
        assert!(!serde_json::to_string(&first).unwrap().contains("private"));
        assert!(pending.take(first.id + 1, false).is_err());
        drop(pending.take(first.id, false).unwrap());
        assert!(pending.take(first.id, false).is_err());
        let next = pending
            .preview("downloads".into(), false, Folders::new())
            .unwrap();
        assert_eq!(next.dir, "downloads");
        assert_ne!(first.id, next.id);
        let item = pending
            .take(next.id, false)
            .unwrap()
            .batch
            .downloads
            .pop()
            .unwrap();
        assert_eq!(item.headers.unwrap()["Cookie"], "private");
        assert!(pending
            .preview(String::new(), false, Folders::new())
            .is_none());
    }
}
