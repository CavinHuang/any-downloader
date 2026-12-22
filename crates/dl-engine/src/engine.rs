use std::collections::HashMap;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicI64, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use tokio::sync::{broadcast, Notify};
use tokio_util::sync::CancellationToken;

use crate::driver::DownloadOptions;
use dl_error::{DownloadError, ErrorKind, Res};
use dl_model::{new_task_id, now_ms, CreateContentTask, CreateTask, Task, TaskKind, TaskStatus};
use dl_persist::Db;

/// 默认最大同时下载任务数（默认 1 = 按顺序依次下载；0 = 不限并发）。
pub const DEFAULT_MAX_CONCURRENT: usize = 1;

/// 队列状态快照（GUI 队列控制栏用）。
#[derive(Debug, Clone, serde::Serialize)]
pub struct QueueStatus {
    pub paused: bool,
    pub max_concurrent: usize,
    pub active: usize,
    pub queued: usize,
}

/// 引擎事件（100ms 聚合节流见 http.rs 的 emit_progress）。
#[derive(Debug, Clone, serde::Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum EngineEvent {
    /// 只在成品首次落盘时发出。改名或调优先级也会刷新 Done 状态，不能重复执行完成动作。
    Completed {
        task_id: String,
    },
    /// 每次用户启动只通知一次，内部重试和协议切换不重复唤起进度窗。
    Started {
        task_id: String,
        label: String,
    },
    Progress {
        task_id: String,
        downloaded: u64,
        total: Option<u64>,
        bps: u64,
        /// 分段实时快照（HTTP 多线程；HLS/单连接为 None）
        segments: Option<Vec<dl_segment::Segment>>,
    },
    StateChanged {
        task_id: String,
        status: TaskStatus,
    },
}

/// 同进程运行控制：pause/cancel 都经 token 协作取消，reason 区分落库去向。
/// done 用于「旧实例收尾中 → 新调用等它退出后再开始」。
#[derive(Clone)]
struct RunControl {
    token: CancellationToken,
    cancel_requested: Arc<AtomicBool>,
    done: Arc<Notify>,
    active: Arc<AtomicBool>,
    ready: Arc<AtomicBool>,
    priority: Arc<AtomicI32>,
    queue_order: Arc<AtomicI64>,
    order: u64,
    external: Arc<AtomicBool>,
    limiter: dl_throttle::Limiter,
    /// true = 立即/插队开始，跳过 max_concurrent 与 queue_paused 门禁。
    bypass_limit: Arc<AtomicBool>,
}

/// 引擎句柄：任务生命周期 + 下载驱动 + 队列调度 + 事件流。
/// 状态迁移全部经 transition()（迁移表校验 + 落库 + 事件）。
#[derive(Clone)]
pub struct Engine {
    db: Db,
    events: broadcast::Sender<EngineEvent>,
    runs: Arc<Mutex<HashMap<String, RunControl>>>,
    limiter: dl_throttle::Limiter,
    // Some(0) 显式不限速。未设覆盖时沿用全局设置中的单任务默认值。
    task_rates: Arc<Mutex<HashMap<String, u64>>>,
    /// 全局限速实时覆盖（B/s，0 = 不覆盖；错峰时段外限速用，设置值之上的临时值）。
    global_override: Arc<AtomicU64>,
    sequence: Arc<AtomicU64>,
    /// 内存缓存的并发上限（避免准入循环高频轮询 SQLite）。
    max_concurrent: Arc<AtomicUsize>,
    /// 队列暂停标记：为 true 时排队任务暂不自动接棒或启动。
    queue_paused: Arc<AtomicBool>,
    /// 队列状态变更通知（任务创建 / 结束 / 并发数变更 / 优先级或顺序调整 / 队列恢复）。
    queue_notify: Arc<Notify>,
    /// 是否启用后台队列自动接棒调度（桌面端宿主和 start_queue 开启，隔离单测默认关闭）。
    auto_schedule: Arc<AtomicBool>,
    /// 串行化 pump_queue 抽水，避免并发结束同时超发任务。
    pump_lock: Arc<tokio::sync::Mutex<()>>,
    /// 数据根目录（db 所在目录）；journal 等工作文件放在其下。
    root: std::path::PathBuf,
    /// 按主机自学习的并发连接上限（参照 MDM HostLimits）。
    host_limits: Arc<crate::hosts::HostLimits>,
}

/// 任务级代理规范化：空 → None（跟随全局）；支持 `direct` 直连或 reqwest 支持的
/// http(s) / socks5(h) scheme，其余拒绝（InvalidParams）。
fn normalize_proxy(v: &Option<String>) -> Res<Option<String>> {
    let Some(p) = v.as_deref().map(str::trim).filter(|s| !s.is_empty()) else {
        return Ok(None);
    };
    if p.eq_ignore_ascii_case(dl_net::DIRECT_PROXY) {
        return Ok(Some(dl_net::DIRECT_PROXY.to_string()));
    }
    let lower = p.to_ascii_lowercase();
    if ["http://", "https://", "socks5://", "socks5h://"]
        .iter()
        .any(|s| lower.starts_with(s))
    {
        Ok(Some(p.to_string()))
    } else {
        Err(DownloadError::new(
            ErrorKind::InvalidParams,
            "proxy must start with http(s):// or socks5(h)://".to_string(),
        ))
    }
}

impl Engine {
    pub async fn open(db_path: &Path) -> Res<Engine> {
        let (events, _) = broadcast::channel(1024);
        let root = db_path
            .parent()
            .map(|p| p.to_path_buf())
            .unwrap_or_else(|| std::path::PathBuf::from("."));
        let db = Db::open(db_path)?;
        let initial_max = db
            .get_setting("max_concurrent")
            .await
            .ok()
            .flatten()
            .and_then(|v| v.trim().parse::<usize>().ok())
            .unwrap_or(DEFAULT_MAX_CONCURRENT);
        Ok(Engine {
            db,
            events,
            runs: Arc::new(Mutex::new(HashMap::new())),
            limiter: dl_throttle::Limiter::unlimited(),
            task_rates: Default::default(),
            global_override: Arc::new(AtomicU64::new(0)),
            sequence: Arc::new(AtomicU64::new(0)),
            max_concurrent: Arc::new(AtomicUsize::new(initial_max)),
            queue_paused: Arc::new(AtomicBool::new(false)),
            queue_notify: Arc::new(Notify::new()),
            auto_schedule: Arc::new(AtomicBool::new(false)),
            pump_lock: Arc::new(tokio::sync::Mutex::new(())),
            root,
            host_limits: Arc::new(crate::hosts::HostLimits::default()),
        })
    }

    /// Download an internal HTTP artifact into a private, empty staging directory.
    /// Share bandwidth and host feedback, but never publish a user task or completion event.
    pub async fn download_artifact(
        &self,
        url: &str,
        staging: &Path,
        mut progress: impl FnMut(u64, Option<u64>),
    ) -> Res<std::path::PathBuf> {
        let mut opts = self.download_options_from_settings().await?;
        opts.dir = staging.to_owned();
        // The caller verifies a signature covering the entire artifact.
        opts.spot_checks = 0;
        let mut isolated = Self::open(Path::new(":memory:")).await?;
        isolated.root = staging.to_owned();
        isolated.limiter = self.limiter.clone();
        isolated.global_override = self.global_override.clone();
        isolated.host_limits = self.host_limits.clone();
        for key in ["auto_speed_up", "max_auto_retry"] {
            if let Some(value) = self.get_setting(key).await? {
                isolated.set_setting(key, &value).await?;
            }
        }
        let task = isolated
            .create_task(CreateTask {
                filename: Some("update.bin".into()),
                kind: Some(TaskKind::Http),
                ..CreateTask::of(url)
            })
            .await?;
        let mut events = isolated.subscribe();
        let transfer = isolated.download(&task.id, opts);
        tokio::pin!(transfer);
        let done = loop {
            tokio::select! {
                result = &mut transfer => break result?,
                event = events.recv() => {
                    if let Ok(EngineEvent::Progress { downloaded, total, .. }) = event {
                        progress(downloaded, total);
                    }
                }
            }
        };
        if done.status != TaskStatus::Done {
            return Err(DownloadError::new(
                ErrorKind::Internal,
                "artifact download interrupted",
            ));
        }
        let path = staging.join("update.bin");
        let len = tokio::fs::metadata(&path)
            .await
            .map_err(|e| DownloadError::new(ErrorKind::FileAccessDenied, e.to_string()))?
            .len();
        progress(len, Some(len));
        Ok(path)
    }

    pub fn host_limits(&self) -> Arc<crate::hosts::HostLimits> {
        self.host_limits.clone()
    }

    pub fn has_global_rate_override(&self) -> bool {
        self.global_override.load(Ordering::Relaxed) > 0
    }

    pub(crate) fn journal_dir(&self) -> std::path::PathBuf {
        self.root.join("dl-journals")
    }

    /// 当前运行中任务数（并发上限用）。
    pub fn running_count(&self) -> usize {
        self.runs
            .lock()
            .unwrap()
            .values()
            .filter(|c| c.active.load(std::sync::atomic::Ordering::Relaxed))
            .count()
    }

    pub fn pending_count(&self) -> usize {
        self.runs.lock().unwrap().len()
    }

    pub(crate) fn task_limiter(
        &self,
        id: &str,
        global: Option<u64>,
        task: Option<u64>,
    ) -> dl_throttle::Limiter {
        // 错峰覆盖优先：非 0 时压过设置里的全局限速（共享 Limiter 实时生效）
        let o = self
            .global_override
            .load(std::sync::atomic::Ordering::Relaxed);
        let global = if o > 0 { Some(o) } else { global };
        self.limiter.set_global_rate(global);
        let runs = self.runs.lock().unwrap();
        let Some(run) = runs.get(id) else {
            return self.limiter.with_task(task);
        };
        run.limiter.set_task_rate(self.task_rate(id).or(task));
        run.limiter.clone()
    }

    pub fn task_rate(&self, id: &str) -> Option<u64> {
        self.task_rates.lock().unwrap().get(id).copied()
    }

    pub async fn set_task_rate(&self, id: &str, rate: Option<u64>) -> Res<()> {
        let default = self
            .get_setting("task_bps")
            .await?
            .and_then(|v| v.parse().ok());
        let runs = self.runs.lock().unwrap();
        let run = runs.get(id).ok_or_else(|| {
            DownloadError::new(ErrorKind::InvalidParams, "download is not running")
        })?;
        if run.external.load(std::sync::atomic::Ordering::Relaxed) {
            return Err(DownloadError::new(
                ErrorKind::InvalidParams,
                "external download cannot change rate while running",
            ));
        }
        let mut rates = self.task_rates.lock().unwrap();
        if let Some(value) = rate {
            rates.insert(id.into(), value);
        } else {
            rates.remove(id);
        }
        run.limiter.set_task_rate(rate.or(default));
        Ok(())
    }

    /// 设置全局限速实时覆盖（B/s；0 = 清除覆盖，回到设置值）。
    /// 对共享 Limiter 立即生效；托管子进程（yt-dlp）仅对新启动任务生效。
    pub fn set_global_rate_override(&self, bps: u64) {
        self.global_override
            .store(bps, std::sync::atomic::Ordering::Relaxed);
    }

    /// 立即开始下载单个任务（绕过并发上限与队列暂停限制，对应 UI「立即下载 / 立即开始」）。
    pub async fn start(&self, id: &str) -> Res<Task> {
        self.start_internal(id, true).await
    }

    /// 受队列并发上限与队列暂停开关约束的启动（供后台自动接棒与批量排队使用）。
    pub async fn start_queued(&self, id: &str) -> Res<Task> {
        self.start_internal(id, false).await
    }

    async fn start_internal(&self, id: &str, bypass_limit: bool) -> Res<Task> {
        if bypass_limit {
            let existing = self.runs.lock().unwrap().get(id).cloned();
            if let Some(c) = existing {
                if !c.token.is_cancelled() {
                    if c.active.load(Ordering::Relaxed) {
                        return self.require(id).await;
                    }
                    c.bypass_limit.store(true, Ordering::Relaxed);
                    c.ready.store(true, Ordering::Relaxed);
                    self.queue_notify.notify_waiters();
                    return self.require(id).await;
                }
            }
        }
        let mut opts = self.download_options_from_settings().await?;
        let control = self.enqueue_with_mode(id, bypass_limit).await?;
        let task = self.require(id).await?;
        // 任务级代理覆盖全局设置（CreateTask.proxy；None = 跟随全局）
        if task.proxy.is_some() {
            opts.proxy = task.proxy.clone();
        }
        self.emit(EngineEvent::Started {
            task_id: id.to_string(),
            label: task
                .filename
                .clone()
                .unwrap_or_else(|| task.url.split(['?', '#']).next().unwrap_or_default().into()),
        });
        let engine = self.clone();
        let id = id.to_string();
        tokio::spawn(async move {
            let _ = engine.drive_registered(&id, opts, control).await;
        });
        Ok(task)
    }

    /// 启动唯一后台队列接棒调度循环（幂等；桌面端启动或 start_queue 时激活）。
    pub fn spawn_queue_scheduler(&self) {
        if self.auto_schedule.swap(true, Ordering::AcqRel) {
            return;
        }
        let engine = self.clone();
        tokio::spawn(async move {
            loop {
                let _ = engine.pump_queue().await;
                tokio::select! {
                    _ = engine.queue_notify.notified() => {},
                    _ = tokio::time::sleep(std::time::Duration::from_secs(2)) => {},
                }
            }
        });
    }

    /// 按队列顺序（priority DESC, queue_order ASC）拉起排队任务，严格受 max_concurrent 与 queue_paused 约束。
    pub fn pump_queue(
        &self,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Res<usize>> + Send + '_>> {
        Box::pin(async move {
            let _guard = self.pump_lock.lock().await;
            if self.queue_paused.load(Ordering::Relaxed) {
                return Ok(0);
            }
            let max = self.max_concurrent.load(Ordering::Relaxed);
            let occupied = self
                .runs
                .lock()
                .unwrap()
                .values()
                .filter(|r| !r.token.is_cancelled())
                .count();
            let slots = if max == 0 {
                usize::MAX
            } else {
                max.saturating_sub(occupied)
            };
            if slots == 0 {
                return Ok(0);
            }
            let queued = self.list_tasks(Some(TaskStatus::Queued)).await?;
            let mut started = 0;
            for t in queued {
                if started >= slots {
                    break;
                }
                let already = self.runs.lock().unwrap().contains_key(&t.id);
                if already {
                    continue;
                }
                if self.start_queued(&t.id).await.is_ok() {
                    started += 1;
                }
            }
            Ok(started)
        })
    }

    /// 暂停全部运行中任务（协作 checkpoint），返回数量。退出前调用。
    pub fn request_pause_all(&self) -> usize {
        let runs = self.runs.lock().unwrap();
        let mut n = 0;
        for c in runs.values() {
            c.cancel_requested
                .store(false, std::sync::atomic::Ordering::Relaxed);
            c.token.cancel();
            n += 1;
        }
        n
    }

    /// 启动全部可恢复任务（paused/waiting_retry/queued），返回调度拉起的数量。
    /// 供定时错峰进入下载时段使用；将 paused/waiting_retry 放回队列后交由队列按并发上限接棒。
    pub async fn start_resumable_all(&self) -> usize {
        self.queue_paused.store(false, Ordering::Relaxed);
        if let Ok(list) = self.list_tasks(None).await {
            for t in list {
                if matches!(t.status, TaskStatus::Paused | TaskStatus::WaitingRetry) {
                    let _ = self.transition(&t.id, TaskStatus::Queued, None).await;
                }
            }
        }
        let started = self.pump_queue().await.unwrap_or(0);
        self.queue_notify.notify_waiters();
        started
    }

    /// 暂停队列并暂停全部活动与等待重试任务（排队任务保留在队列等待，不会顶替空位）。
    pub async fn pause_all(&self) -> usize {
        self.queue_paused.store(true, Ordering::Relaxed);
        let mut n = self.request_pause_all();
        let ids: Vec<String> = match self.list_tasks(None).await {
            Ok(list) => list
                .into_iter()
                .filter(|t| matches!(t.status, TaskStatus::WaitingRetry))
                .map(|t| t.id)
                .collect(),
            Err(_) => {
                self.queue_notify.notify_waiters();
                return n;
            }
        };
        for id in ids {
            if self.pause(&id).await.is_ok() {
                n += 1;
            }
        }
        self.queue_notify.notify_waiters();
        n
    }

    pub async fn open_default() -> Res<Engine> {
        let dir = crate::data_dir();
        Self::open(&dir.join("data.db")).await
    }

    pub fn subscribe(&self) -> broadcast::Receiver<EngineEvent> {
        self.events.subscribe()
    }

    pub(crate) fn emit(&self, ev: EngineEvent) {
        let _ = self.events.send(ev);
    }

    /// 请求协作暂停正在运行的任务（同进程内有效；跨进程控制在 M3 经 IPC 接入）。
    pub fn request_pause(&self, id: &str) -> bool {
        match self.runs.lock().unwrap().get(id) {
            Some(c) => {
                c.cancel_requested
                    .store(false, std::sync::atomic::Ordering::Relaxed);
                c.token.cancel();
                true
            }
            None => false,
        }
    }

    /// 请求协作取消正在运行的任务。
    pub fn request_cancel(&self, id: &str) -> bool {
        match self.runs.lock().unwrap().get(id) {
            Some(c) => {
                c.cancel_requested
                    .store(true, std::sync::atomic::Ordering::Relaxed);
                c.token.cancel();
                true
            }
            None => false,
        }
    }

    /// 驱动一个任务走完 下载 → 验证 → 收尾 全流程，返回最终任务。
    /// 入口状态：Queued（新任务）、Paused（续传）或 Downloading（崩溃残留）。
    pub async fn download(&self, id: &str, opts: DownloadOptions) -> Res<Task> {
        let control = self.enqueue_with_mode(id, false).await?;
        self.drive_registered(id, opts, control).await
    }

    async fn enqueue_with_mode(&self, id: &str, bypass_limit: bool) -> Res<RunControl> {
        use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};
        loop {
            let task = self.require(id).await?;
            if !matches!(
                task.status,
                TaskStatus::Queued
                    | TaskStatus::Paused
                    | TaskStatus::WaitingRetry
                    | TaskStatus::Downloading
            ) {
                return Err(DownloadError::new(
                    ErrorKind::InvalidTransition {
                        from: task.status.as_str().into(),
                        to: "queued".into(),
                    },
                    "此任务当前不能开始",
                ));
            }
            let control = {
                let mut runs = self.runs.lock().unwrap();
                match runs.get(id) {
                    Some(c) if c.token.is_cancelled() => None,
                    Some(_) => {
                        return Err(DownloadError::new(
                            ErrorKind::Internal,
                            "任务已在执行或排队",
                        ))
                    }
                    None => {
                        let c = RunControl {
                            limiter: self.limiter.with_task(None),
                            token: CancellationToken::new(),
                            cancel_requested: Arc::new(AtomicBool::new(false)),
                            done: Arc::new(Notify::new()),
                            active: Arc::new(AtomicBool::new(false)),
                            ready: Arc::new(AtomicBool::new(true)),
                            priority: Arc::new(AtomicI32::new(task.priority)),
                            queue_order: Arc::new(AtomicI64::new(if task.queue_order > 0 {
                                task.queue_order
                            } else {
                                task.created_at
                            })),
                            order: self.sequence.fetch_add(1, Ordering::Relaxed),
                            external: Arc::new(AtomicBool::new(task.kind == TaskKind::Ytdlp)),
                            bypass_limit: Arc::new(AtomicBool::new(bypass_limit)),
                        };
                        runs.insert(id.to_string(), c.clone());
                        Some(c)
                    }
                }
            };
            if let Some(c) = control {
                if task.status == TaskStatus::Paused {
                    if let Err(e) = self.transition(id, TaskStatus::Queued, None).await {
                        self.runs.lock().unwrap().remove(id);
                        self.queue_notify.notify_waiters();
                        return Err(e);
                    }
                }
                self.queue_notify.notify_waiters();
                return Ok(c);
            }
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
    }

    async fn drive_registered(
        &self,
        id: &str,
        opts: DownloadOptions,
        control: RunControl,
    ) -> Res<Task> {
        let result = self.drive_attempts(id, opts, &control).await;
        {
            let mut runs = self.runs.lock().unwrap();
            runs.remove(id);
            if !matches!(&result, Ok(task) if task.status == TaskStatus::Paused) {
                self.task_rates.lock().unwrap().remove(id);
            }
        }
        control.done.notify_waiters();
        self.queue_notify.notify_waiters();
        if self.auto_schedule.load(Ordering::Relaxed) && !self.queue_paused.load(Ordering::Relaxed)
        {
            let eng = self.clone();
            tokio::spawn(async move {
                let _ = eng.pump_queue().await;
            });
        }
        result
    }

    async fn drive_attempts(&self, id: &str, opts: DownloadOptions, c: &RunControl) -> Res<Task> {
        let retries = self
            .get_setting("max_auto_retry")
            .await?
            .and_then(|v| v.parse::<u32>().ok())
            .unwrap_or(3);
        let mut attempt = 0;
        loop {
            loop {
                if c.token.is_cancelled() {
                    return self.finish_waiting(id, c).await;
                }
                let max = self.max_concurrent.load(Ordering::Relaxed);
                let q_paused = self.queue_paused.load(Ordering::Relaxed);
                let admitted = if c.bypass_limit.load(Ordering::Relaxed) {
                    c.active.store(true, Ordering::Relaxed);
                    true
                } else if q_paused {
                    false
                } else {
                    let runs = self.runs.lock().unwrap();
                    let active = runs
                        .values()
                        .filter(|r| r.active.load(Ordering::Relaxed))
                        .count();
                    // 优先级高者优先；同优先级按 queue_order 升序（越小越先），再按入队序
                    let first = runs
                        .iter()
                        .filter(|(_, r)| {
                            !r.active.load(Ordering::Relaxed)
                                && r.ready.load(Ordering::Relaxed)
                                && !r.token.is_cancelled()
                                && !r.bypass_limit.load(Ordering::Relaxed)
                        })
                        .max_by_key(|(_, r)| {
                            (
                                r.priority.load(Ordering::Relaxed),
                                std::cmp::Reverse(r.queue_order.load(Ordering::Relaxed)),
                                std::cmp::Reverse(r.order),
                            )
                        })
                        .map(|(id, _)| id.as_str());
                    let exclusive = opts.global_bps.filter(|v| *v > 0).is_some()
                        && ((c.external.load(Ordering::Relaxed) && active > 0)
                            || runs.values().any(|r| {
                                r.external.load(Ordering::Relaxed)
                                    && r.active.load(Ordering::Relaxed)
                            }));
                    if first == Some(id) && (max == 0 || active < max) && !exclusive {
                        c.active.store(true, Ordering::Relaxed);
                        true
                    } else {
                        false
                    }
                };
                if admitted {
                    break;
                }
                tokio::select! {
                    _ = c.token.cancelled() => {},
                    _ = self.queue_notify.notified() => {},
                    _ = tokio::time::sleep(std::time::Duration::from_millis(200)) => {},
                }
            }
            let result = crate::driver::run(
                self,
                id,
                opts.clone(),
                c.token.clone(),
                c.cancel_requested.clone(),
            )
            .await;
            c.active.store(false, Ordering::Relaxed);
            self.queue_notify.notify_waiters();
            if let Err(e) = &result {
                if !matches!(e.kind, ErrorKind::LiveUnsupported) {
                    let status = match &e.kind {
                        ErrorKind::Http { status, .. } => Some(*status),
                        _ => None,
                    };
                    let will_retry =
                        e.kind.is_retryable() && attempt < retries && !c.token.is_cancelled();
                    tracing::warn!(task = %id, code = e.kind.code(), http_status = ?status,
                        retries_used = attempt, retries_allowed = retries, will_retry,
                        "download attempt failed");
                }
            }
            match result {
                // 直播 HLS/DASH（无 #EXT-X-ENDLIST / type="dynamic"）HTTP 驱动不支持 → 自动转 yt-dlp
                // 托管录制（yt-dlp 原生支持直播/回放）。一次性重路由，不计重试。
                Err(ref e) if matches!(e.kind, ErrorKind::LiveUnsupported) => {
                    let cur = self.require(id).await?;
                    if !matches!(cur.kind, dl_model::TaskKind::Hls | dl_model::TaskKind::Dash) {
                        return result;
                    }
                    self.set_kind(id, dl_model::TaskKind::Ytdlp).await?;
                    c.external.store(true, Ordering::Relaxed); // 托管子进程独占限速槽（全局并发判定用）
                    c.ready.store(true, Ordering::Relaxed);
                    continue;
                }
                Err(e) if e.kind.is_retryable() && attempt < retries && !c.token.is_cancelled() => {
                    attempt += 1;
                    c.ready.store(false, Ordering::Relaxed);
                    self.transition(id, TaskStatus::WaitingRetry, Some(e.kind))
                        .await?;
                    tokio::select! {
                        _=c.token.cancelled()=>return self.finish_waiting(id,c).await,
                        _=tokio::time::sleep(std::time::Duration::from_secs(1u64 << attempt.min(4)))=>{}
                    }
                    c.ready.store(true, Ordering::Relaxed);
                }
                other => return other,
            }
        }
    }

    async fn finish_waiting(&self, id: &str, c: &RunControl) -> Res<Task> {
        let task = self.require(id).await?;
        if matches!(
            task.status,
            TaskStatus::Queued | TaskStatus::WaitingRetry | TaskStatus::Paused
        ) {
            let status = if c
                .cancel_requested
                .load(std::sync::atomic::Ordering::Relaxed)
            {
                TaskStatus::Canceled
            } else {
                TaskStatus::Paused
            };
            if task.status != status {
                return self.transition(id, status, None).await;
            }
        }
        Ok(task)
    }

    /// 按优先级处理队列中的任务（DESIGN §5.2：任务级并发）。
    pub async fn run_queued(
        &self,
        opts: DownloadOptions,
        concurrency: usize,
    ) -> Res<Vec<Res<Task>>> {
        let tasks = self.list_tasks(Some(TaskStatus::Queued)).await?;
        let sem = Arc::new(tokio::sync::Semaphore::new(concurrency.max(1)));
        let mut handles = Vec::new();
        for t in tasks {
            let permit = sem.clone().acquire_owned().await.unwrap();
            let engine = self.clone();
            let opts = opts.clone();
            handles.push(tokio::spawn(async move {
                let r = engine.download(&t.id, opts).await;
                drop(permit);
                (t.id, r)
            }));
        }
        let mut out = Vec::new();
        for h in handles {
            let (id, r) = match h.await {
                Ok(pair) => pair,
                Err(e) => {
                    return Err(DownloadError::new(
                        ErrorKind::Internal,
                        format!("a queued download task panicked: {e}"),
                    ));
                }
            };
            tracing::info!(
                task = %id,
                status = r.as_ref().map(|t| t.status.as_str()).unwrap_or("error"),
                "queued task finished"
            );
            out.push(r);
        }
        Ok(out)
    }

    pub async fn create_task(&self, c: CreateTask) -> Res<Task> {
        self.create_with_status(c, TaskStatus::Queued).await
    }

    // 直接以暂停态入库，避免自动接棒调度器在“稍后下载”落库和暂停之间启动传输。
    pub async fn create_paused_task(&self, c: CreateTask) -> Res<Task> {
        self.create_with_status(c, TaskStatus::Paused).await
    }

    async fn create_with_status(&self, mut c: CreateTask, status: TaskStatus) -> Res<Task> {
        // 迅雷 / 快车 / QQ 旋风链接透明解包（参照 Ghost-Downloader-3 WrappedLinkPack）
        if let Some(unwrapped) = dl_net::interstitial::unwrap_wrapped_link(&c.url) {
            c.url = unwrapped;
        }
        // 常用站点透明适配（HF 镜像/Token、GitHub 加速镜像、ModelScope/GitLab/Gitee/arXiv 直链）
        crate::site_adapt::adapt_create_task(self, &mut c).await;
        // scheme 白名单是安全不变量（DESIGN §9）：重定向跟随层同样只允许 http/https。
        let parsed = url::Url::parse(&c.url)
            .map_err(|e| DownloadError::new(ErrorKind::InvalidUrl, format!("invalid url: {e}")))?;
        if !matches!(parsed.scheme(), "http" | "https") {
            return Err(DownloadError::new(
                ErrorKind::InvalidUrl,
                format!("unsupported scheme {:?}, only http/https", parsed.scheme()),
            ));
        }
        // 仅白名单头允许透传（DESIGN §9）；序列化后 ≤16KB
        // 去重：同一 URL 已存在未完结任务 → 拒绝重复创建（GUI 提示已有任务）
        let dup = self.db.find_active_by_url(&c.url).await?;
        if let Some(existing) = dup {
            return Err(DownloadError::new(
                ErrorKind::TaskExists {
                    id: existing.id,
                    status: existing.status.as_str().into(),
                },
                "an active task for this URL already exists".to_string(),
            ));
        }
        // 自动分类目录：未指定目录 + 设置开启 → 默认目录/分类子目录
        if c.dir
            .as_deref()
            .map(|d| d.trim().is_empty())
            .unwrap_or(true)
        {
            let auto = self
                .get_setting("auto_categorize")
                .await
                .ok()
                .flatten()
                .map(|v| v == "on")
                .unwrap_or(false);
            if auto {
                let base = self
                    .get_setting("default_dir")
                    .await
                    .ok()
                    .flatten()
                    .filter(|s| !s.is_empty())
                    .unwrap_or_else(|| {
                        dirs::download_dir()
                            .map(|d| d.display().to_string())
                            .unwrap_or_else(|| crate::data_dir().display().to_string())
                    });
                c.dir = Some(match Self::category_for(&c.url) {
                    Some(cat) => {
                        format!("{base}{sep}{cat}", sep = std::path::MAIN_SEPARATOR)
                    }
                    None => base,
                });
            }
        }

        // 多镜像归一化：http/https 校验、去重、剔除主 URL、上限 8
        let mirrors_json = match &c.mirrors {
            Some(list) if !list.is_empty() => {
                let mut out: Vec<String> = Vec::new();
                for m in list {
                    let m = m.trim();
                    if !matches!(
                        url::Url::parse(m)
                            .map(|u| u.scheme().to_string())
                            .as_deref(),
                        Ok("http") | Ok("https")
                    ) {
                        return Err(DownloadError::new(
                            ErrorKind::InvalidUrl,
                            format!("invalid mirror url: {m}"),
                        ));
                    }
                    if m != c.url && !out.iter().any(|x| x == m) && out.len() < 8 {
                        out.push(m.to_string());
                    }
                }
                if out.is_empty() {
                    None
                } else {
                    serde_json::to_string(&out).ok()
                }
            }
            _ => None,
        };
        let headers_json = match &c.headers {
            Some(h) if !h.is_empty() => {
                let filtered: std::collections::HashMap<_, _> = h
                    .iter()
                    .filter(|(k, _)| {
                        dl_model::HEADER_ALLOWLIST.contains(&k.to_ascii_lowercase().as_str())
                    })
                    .collect();
                if filtered.is_empty() {
                    None
                } else {
                    let json = serde_json::to_string(&filtered).map_err(|e| {
                        DownloadError::new(
                            ErrorKind::InvalidParams,
                            format!("serialize headers: {e}"),
                        )
                    })?;
                    if json.len() > 16 * 1024 {
                        return Err(DownloadError::new(
                            ErrorKind::InvalidParams,
                            "headers too large (max 16KiB)",
                        ));
                    }
                    Some(json)
                }
            }
            _ => None,
        };
        let kind = c.kind.unwrap_or_else(|| Self::kind_for_url(&parsed));
        let format = c
            .format
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|s| s.to_string());
        if let Some(ref f) = format {
            if !crate::ytdlp_task::is_valid_format_selector(f) {
                return Err(DownloadError::new(
                    ErrorKind::InvalidParams,
                    "invalid format selector".to_string(),
                ));
            }
        }
        let now = now_ms();
        let task = Task {
            file_size: None,
            id: new_task_id(),
            url: c.url,
            final_url: None,
            filename: c.filename,
            dir: c.dir.take(),
            total_bytes: None,
            etag: None,
            last_modified: None,
            mime: None,
            kind,
            status,
            priority: c.priority.unwrap_or(0),
            queue_order: now,
            headers_ref: None,
            headers_json,
            downloaded_bytes: 0,
            variants_json: None,
            checksum: c
                .checksum
                .as_deref()
                .and_then(crate::checksum::parse_checksum)
                .map(|(algo, hex)| format!("{algo}:{hex}")),
            mirrors_json,
            postprocess_json: Self::normalize_postprocess(&c.postprocess),
            proxy: normalize_proxy(&c.proxy)?,
            format,
            error: None,
            created_at: now,
            updated_at: now,
        };
        self.db.insert_task(task.clone()).await?;
        self.emit(EngineEvent::StateChanged {
            task_id: task.id.clone(),
            status,
        });
        self.queue_notify.notify_waiters();
        Ok(task)
    }

    /// 收藏室全文搜索：文章任务正文（content_index 表），返回 (task_id, filename)。
    pub async fn search_content(&self, query: &str) -> Res<Vec<dl_persist::ContentHit>> {
        let q = query.trim();
        if q.is_empty() {
            return Ok(Vec::new());
        }
        self.db.search_content(q).await
    }

    /// 内容任务上限（与 dl-ipc 请求帧上限一致；防御直连 IPC 的超大载荷）。
    pub const MAX_CONTENT_BYTES: usize = 32 * 1024 * 1024;

    /// 内容任务（站点适配层文章导出，docs/MEDIA-ADAPTERS.md §11）：
    /// 扩展生成的 HTML/Markdown 直接落盘为已完成任务——无下载阶段，
    /// 状态直达 Done（状态机不变量由 insert 直写保证，不经 transition）。
    pub async fn create_content_task(&self, c: CreateContentTask) -> Res<Task> {
        if c.content.len() > Self::MAX_CONTENT_BYTES {
            return Err(DownloadError::new(
                ErrorKind::InvalidParams,
                format!("content too large (max {} bytes)", Self::MAX_CONTENT_BYTES),
            ));
        }
        if c.filename.trim().is_empty() {
            return Err(DownloadError::new(
                ErrorKind::InvalidParams,
                "filename is required".to_string(),
            ));
        }
        if let Some(src) = c.source_url.as_deref() {
            if !src.starts_with("http://") && !src.starts_with("https://") {
                return Err(DownloadError::new(
                    ErrorKind::InvalidParams,
                    "source_url must be http(s)".to_string(),
                ));
            }
        }
        if let Some(d) = c.dir.as_deref() {
            // 目录穿越防护：合集目录由扩展拼接，段级 ".." 一律拒绝
            if d.split(['/', '\\']).any(|seg| seg == "..") {
                return Err(DownloadError::new(
                    ErrorKind::InvalidParams,
                    "dir must not contain '..' segments".to_string(),
                ));
            }
        }
        // 目录解析：显式 dir（文章合集模式）> default_dir 设置 > 系统下载目录；
        // 无显式 dir 时保留 auto_categorize → 「文档」语义
        let base = match c.dir.as_deref() {
            Some(d) if !d.trim().is_empty() => d.to_string(),
            _ => {
                let base = self
                    .get_setting("default_dir")
                    .await?
                    .filter(|s| !s.is_empty())
                    .unwrap_or_else(|| {
                        dirs::download_dir()
                            .map(|d| d.display().to_string())
                            .unwrap_or_else(|| crate::data_dir().display().to_string())
                    });
                let auto = self
                    .get_setting("auto_categorize")
                    .await
                    .ok()
                    .flatten()
                    .map(|v| v == "on")
                    .unwrap_or(false);
                if auto {
                    format!("{base}{sep}文档", sep = std::path::MAIN_SEPARATOR)
                } else {
                    base
                }
            }
        };
        let dir_path = std::path::PathBuf::from(&base);
        tokio::fs::create_dir_all(&dir_path).await.map_err(|e| {
            DownloadError::new(
                ErrorKind::FileAccessDenied,
                format!("create dir {}: {e}", dir_path.display()),
            )
        })?;

        let clean = dl_filename::sanitize(&c.filename);
        let target =
            dl_filename::resolve_conflict(&dir_path, &clean, dl_filename::ConflictPolicy::Rename)?
                .ok_or_else(|| {
                    DownloadError::new(
                        ErrorKind::NameConflict {
                            path: dir_path.join(&clean).display().to_string(),
                        },
                        "target already exists".to_string(),
                    )
                })?;
        let bytes = c.content.as_bytes();
        tokio::fs::write(&target, bytes).await.map_err(|e| {
            DownloadError::new(
                ErrorKind::FileAccessDenied,
                format!("write {}: {e}", target.display()),
            )
        })?;

        let now = now_ms();
        let task = Task {
            file_size: None,
            id: new_task_id(),
            // 有原文链接记原文（UI 展示/跳转真实来源页）；否则落盘路径占位。
            // 内容任务不参与续传/去重，url 仅展示语义。
            url: c
                .source_url
                .unwrap_or_else(|| format!("content://{}", target.display())),
            final_url: None,
            filename: Some(
                target
                    .file_name()
                    .and_then(|s| s.to_str())
                    .unwrap_or(&clean)
                    .to_string(),
            ),
            dir: Some(base),
            total_bytes: Some(bytes.len() as u64),
            etag: None,
            last_modified: None,
            mime: c.mime,
            kind: TaskKind::Content,
            status: TaskStatus::Done,
            priority: 0,
            queue_order: now,
            headers_ref: None,
            headers_json: None,
            downloaded_bytes: bytes.len() as u64,
            variants_json: None,
            checksum: None,
            mirrors_json: None,
            postprocess_json: None,
            error: None,
            created_at: now,
            updated_at: now,
            proxy: None,
            format: None,
        };
        self.db.insert_task(task.clone()).await?;
        // 正文全文索引（收藏室全文搜索；删除任务时随 tasks 行同删）
        let title = task.filename.as_deref().unwrap_or("");
        // 索引尽力而为：失败不影响已落盘的文章任务（搜索是辅助能力）
        if let Err(e) = self.db.index_content(&task.id, title, &c.content).await {
            tracing::warn!(task = %task.id, error = %e, "content index failed (search unavailable for this task)");
        }
        // 内容任务没有中间状态，直接广播终态。
        self.emit_transition(&task.id, TaskStatus::Done);
        Ok(task)
    }

    /// 根据 `proxy_mode` 与 `proxy` 计算实际全局代理：
    /// - `"direct"` -> `Some("direct")`（显式绕过系统代理与环境变量）
    /// - `"system"` -> `None`（跟随系统代理 / 环境变量）
    /// - `"custom"` -> `proxy`
    /// - 未设置 `proxy_mode` 时向后兼容：有 `proxy` 则用之，否则跟随系统。
    pub async fn effective_proxy(&self) -> Res<Option<String>> {
        let mode = self
            .get_setting("proxy_mode")
            .await?
            .map(|s| s.trim().to_ascii_lowercase())
            .filter(|s| !s.is_empty());
        let proxy = self
            .get_setting("proxy")
            .await?
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        Ok(match mode.as_deref() {
            Some("direct") => Some(dl_net::DIRECT_PROXY.to_string()),
            Some("system") => None,
            Some("custom") => proxy,
            _ => proxy,
        })
    }

    /// 从设置构建下载选项（GUI 设置页 / IPC task.start 共用）。
    pub async fn download_options_from_settings(&self) -> Res<crate::driver::DownloadOptions> {
        let dir = self
            .get_setting("default_dir")
            .await?
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| {
                dirs::download_dir()
                    .map(|d| d.display().to_string())
                    .unwrap_or_else(|| crate::data_dir().display().to_string())
            });
        let segments = self
            .get_setting("segments")
            .await?
            .and_then(|v| v.parse::<usize>().ok())
            .unwrap_or(8)
            .clamp(1, crate::driver::MAX_SEGMENTS);
        let task_bps = self
            .get_setting("task_bps")
            .await?
            .and_then(|v| v.parse::<u64>().ok());
        let global_bps = self
            .get_setting("global_bps")
            .await?
            .and_then(|v| v.parse::<u64>().ok());
        let proxy = self.effective_proxy().await?;
        let conflict = self
            .get_setting("conflict")
            .await?
            .and_then(|v| dl_filename::ConflictPolicy::parse(&v))
            .unwrap_or_default();
        let preserve_mtime = self
            .get_setting("preserve_mtime")
            .await?
            .map(|v| v != "off")
            .unwrap_or(true);
        Ok(crate::driver::DownloadOptions {
            dir: std::path::PathBuf::from(dir),
            segments,
            task_bps,
            global_bps,
            proxy,
            conflict,
            spot_checks: 2,
            preserve_mtime,
        })
    }

    /// 设置 KV（GUI/CLI 共享；值为 JSON 字符串）。
    pub async fn set_setting(&self, key: &str, value: &str) -> Res<()> {
        self.db.set_setting(key, value).await?;
        if key == "max_concurrent" {
            let v = value
                .trim()
                .parse::<usize>()
                .unwrap_or(DEFAULT_MAX_CONCURRENT);
            self.max_concurrent.store(v, Ordering::Relaxed);
            self.queue_notify.notify_waiters();
            if self.auto_schedule.load(Ordering::Relaxed)
                && !self.queue_paused.load(Ordering::Relaxed)
            {
                let _ = self.pump_queue().await;
            }
        }
        Ok(())
    }

    pub async fn get_setting(&self, key: &str) -> Res<Option<String>> {
        self.db.get_setting(key).await
    }

    /// 队列状态快照。
    pub async fn queue_status(&self) -> Res<QueueStatus> {
        let tasks = self.list_tasks(None).await?;
        let queued = tasks
            .iter()
            .filter(|t| matches!(t.status, TaskStatus::Queued | TaskStatus::WaitingRetry))
            .count();
        Ok(QueueStatus {
            paused: self.queue_paused.load(Ordering::Relaxed),
            max_concurrent: self.max_concurrent.load(Ordering::Relaxed),
            active: self.running_count(),
            queued,
        })
    }

    /// 开始/恢复队列下载：解除队列暂停、激活自动接棒并按并发上限抽水拉起排队任务。
    pub async fn start_queue(&self) -> Res<usize> {
        self.queue_paused.store(false, Ordering::Relaxed);
        self.auto_schedule.store(true, Ordering::Relaxed);
        let queued_total = self.list_tasks(Some(TaskStatus::Queued)).await?.len();
        let _ = self.pump_queue().await?;
        self.queue_notify.notify_waiters();
        Ok(queued_total)
    }

    /// 暂停队列准入：阻止新的排队任务启动（已在传输的任务自然完成或由用户单独暂停）。
    pub async fn pause_queue(&self) -> Res<usize> {
        self.queue_paused.store(true, Ordering::Relaxed);
        self.queue_notify.notify_waiters();
        let queued = self.list_tasks(Some(TaskStatus::Queued)).await?;
        Ok(queued.len())
    }

    /// 调整排队任务在同优先级组内的队列顺序（direction: "top" | "up" | "down"）。
    pub async fn reorder_queue(&self, id: &str, direction: &str) -> Res<()> {
        let mut queued = self.list_tasks(Some(TaskStatus::Queued)).await?;
        let Some(idx) = queued.iter().position(|t| t.id == id) else {
            return Err(DownloadError::new(
                ErrorKind::NotFound,
                "only queued tasks can be reordered",
            ));
        };
        let target_prio = queued[idx].priority;
        match direction {
            "top" => {
                let min_order = queued
                    .iter()
                    .filter(|t| t.priority == target_prio)
                    .map(|t| t.queue_order)
                    .min()
                    .unwrap_or(1);
                let next = min_order.saturating_sub(1).max(1);
                if next == min_order {
                    // 所有同优先级项顺序重编号，留出头部空间
                    let mut seq = 10i64;
                    for t in queued.iter().filter(|t| t.priority == target_prio) {
                        let o = if t.id == id { 1 } else { seq };
                        if t.id != id {
                            seq += 10;
                        }
                        self.db.set_queue_order(&t.id, o).await?;
                        if let Some(c) = self.runs.lock().unwrap().get(&t.id) {
                            c.queue_order.store(o, Ordering::Relaxed);
                        }
                    }
                } else {
                    self.db.set_queue_order(id, next).await?;
                    if let Some(c) = self.runs.lock().unwrap().get(id) {
                        c.queue_order.store(next, Ordering::Relaxed);
                    }
                }
            }
            "up" if idx > 0 && queued[idx - 1].priority == target_prio => {
                let a = &queued[idx - 1];
                let b = &queued[idx];
                let (oa, ob) = if a.queue_order == b.queue_order {
                    (a.queue_order.saturating_sub(1), b.queue_order)
                } else {
                    (b.queue_order, a.queue_order)
                };
                self.db.set_queue_order(&a.id, ob).await?;
                self.db.set_queue_order(&b.id, oa).await?;
                let runs = self.runs.lock().unwrap();
                if let Some(c) = runs.get(&a.id) {
                    c.queue_order.store(ob, Ordering::Relaxed);
                }
                if let Some(c) = runs.get(&b.id) {
                    c.queue_order.store(oa, Ordering::Relaxed);
                }
            }
            "down" if idx + 1 < queued.len() && queued[idx + 1].priority == target_prio => {
                let a = &queued[idx];
                let b = &queued[idx + 1];
                let (oa, ob) = if a.queue_order == b.queue_order {
                    (a.queue_order, b.queue_order.saturating_add(1))
                } else {
                    (b.queue_order, a.queue_order)
                };
                self.db.set_queue_order(&a.id, ob).await?;
                self.db.set_queue_order(&b.id, oa).await?;
                let runs = self.runs.lock().unwrap();
                if let Some(c) = runs.get(&a.id) {
                    c.queue_order.store(ob, Ordering::Relaxed);
                }
                if let Some(c) = runs.get(&b.id) {
                    c.queue_order.store(oa, Ordering::Relaxed);
                }
            }
            "up" | "down" => {}
            other => {
                return Err(DownloadError::new(
                    ErrorKind::InvalidParams,
                    format!("unknown reorder direction: {other}"),
                ));
            }
        }
        queued.clear();
        self.queue_notify.notify_waiters();
        self.emit(EngineEvent::StateChanged {
            task_id: id.to_string(),
            status: TaskStatus::Queued,
        });
        Ok(())
    }

    /// 进程重启恢复：将崩溃残留的活跃状态任务温和置回 Paused（journal 完整保留可续传）。
    /// 返回 `(总恢复数, 可自动续传的任务 ID 列表)`。
    pub async fn recover_stale_active_task_ids(&self) -> (usize, Vec<String>) {
        let Ok(list) = self.list_tasks(None).await else {
            return (0, Vec::new());
        };
        let mut recovered = 0;
        let mut resumable = Vec::new();
        for t in list {
            if t.status.is_active() && !self.runs.lock().unwrap().contains_key(&t.id) {
                let target = if matches!(t.status, TaskStatus::Probing | TaskStatus::Downloading) {
                    TaskStatus::Paused
                } else {
                    TaskStatus::Failed
                };
                let err = if target == TaskStatus::Failed {
                    Some(ErrorKind::Internal)
                } else {
                    None
                };
                if self.transition(&t.id, target, err).await.is_ok() {
                    recovered += 1;
                    if target == TaskStatus::Paused {
                        resumable.push(t.id);
                    }
                }
            }
        }
        (recovered, resumable)
    }

    /// 进程重启恢复：将崩溃残留的活跃状态任务温和置回 Paused（journal 完整保留可续传）。
    pub async fn recover_stale_active_tasks(&self) -> usize {
        self.recover_stale_active_task_ids().await.0
    }

    pub async fn get_task(&self, id: &str) -> Res<Option<Task>> {
        self.db.get_task(id).await
    }

    pub async fn has_active_url(&self, url: &str) -> bool {
        self.db
            .find_active_by_url(url)
            .await
            .ok()
            .flatten()
            .is_some()
    }

    pub async fn snapshot(&self, cursor: Option<u64>) -> Res<dl_persist::TaskSnapshot> {
        self.db.snapshot(cursor).await
    }

    pub(crate) async fn record_output(
        &self,
        id: &str,
        dir: &Path,
        name: &str,
        size: Option<u64>,
    ) -> Res<()> {
        self.db
            .set_output(id, &dir.display().to_string(), name, size)
            .await
    }

    pub async fn list_tasks(&self, status: Option<TaskStatus>) -> Res<Vec<Task>> {
        self.db.list_tasks(status).await
    }

    /// 增量轮询：返回 updated_at > since_ms 的任务。
    pub async fn list_updated_since(&self, since_ms: i64) -> Res<Vec<Task>> {
        self.db.list_updated_since(since_ms).await
    }

    /// 暂停：运行中 → 协作取消（driver checkpoint 后自行落 Paused）；
    /// 非运行 → 直接状态迁移。
    pub async fn pause(&self, id: &str) -> Res<Task> {
        if self.request_pause(id) {
            return self.require(id).await;
        }
        self.transition(id, TaskStatus::Paused, None).await
    }

    /// 迁入等待队列（停用任何正在运行中的下载并保留已下载进度，置为 `Queued` 等待调度）。
    /// - 活动任务让位且队列另有等待任务或并发槽仍满时，放入队尾由队列接棒；
    /// - 若本身就是唯一活动任务且无其他排队任务，则同步暂停队列准入，避免立刻原地弹回下载。
    pub async fn move_to_queue(&self, id: &str) -> Res<Task> {
        let task = self.require(id).await?;
        if task.status == TaskStatus::Done {
            return Err(DownloadError::new(
                ErrorKind::InvalidTransition {
                    from: task.status.as_str().into(),
                    to: "queued".into(),
                },
                "cannot move a completed task to queue",
            ));
        }

        let was_active = task.status.is_active() || self.runs.lock().unwrap().contains_key(id);

        // 若任务仍在 runs（运行中或排队等待准入），先温和取消使之退出 runs 并落盘断点
        let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(10);
        loop {
            let control = self.runs.lock().unwrap().get(id).cloned();
            let Some(c) = control else {
                break;
            };
            c.cancel_requested.store(false, Ordering::Relaxed);
            c.token.cancel();
            if tokio::time::Instant::now() >= deadline {
                return Err(DownloadError::new(
                    ErrorKind::Internal,
                    "timed out waiting for active task to pause before queueing",
                ));
            }
            let _ = tokio::time::timeout(std::time::Duration::from_millis(200), c.done.notified())
                .await;
        }

        let cur = self.require(id).await?;
        if cur.status == TaskStatus::Done {
            return Ok(cur);
        }

        let order = dl_model::now_ms();
        self.db.set_queue_order(id, order).await?;

        let updated = if cur.status != TaskStatus::Queued {
            if cur.status.is_active() {
                let _ = self.transition(id, TaskStatus::Paused, None).await?;
            }
            self.transition(id, TaskStatus::Queued, None).await?
        } else {
            self.emit(EngineEvent::StateChanged {
                task_id: id.to_string(),
                status: TaskStatus::Queued,
            });
            self.require(id).await?
        };

        if was_active {
            let max = self.max_concurrent.load(Ordering::Relaxed);
            let other_active = self
                .runs
                .lock()
                .unwrap()
                .values()
                .filter(|r| !r.token.is_cancelled())
                .count();
            let other_queued = self
                .list_tasks(Some(TaskStatus::Queued))
                .await?
                .into_iter()
                .filter(|t| t.id != id)
                .count();
            if other_queued == 0 && (max == 0 || other_active < max) {
                self.queue_paused.store(true, Ordering::Relaxed);
            }
        }

        self.queue_notify.notify_waiters();
        Ok(updated)
    }

    pub async fn resume(&self, id: &str) -> Res<Task> {
        self.start(id).await
    }

    /// 取消：运行中 → 协作取消；非运行 → 直接迁移。
    pub async fn cancel(&self, id: &str) -> Res<Task> {
        if self.request_cancel(id) {
            return self.require(id).await;
        }
        self.transition(id, TaskStatus::Canceled, None).await
    }

    /// 失败/取消后重新入队，并清除错误。
    pub async fn retry(&self, id: &str) -> Res<Task> {
        self.transition(id, TaskStatus::Queued, None).await
    }

    pub async fn set_priority(&self, id: &str, priority: i32) -> Res<Task> {
        self.db.set_priority(id, priority).await?;
        if let Some(c) = self.runs.lock().unwrap().get(id) {
            c.priority.store(priority, Ordering::Relaxed);
        }
        self.queue_notify.notify_waiters();
        self.emit(EngineEvent::StateChanged {
            task_id: id.to_string(),
            status: self.require(id).await?.status,
        });
        self.require(id).await
    }

    /// 重命名任务的显示/输出文件名。仅非活跃态允许（下载中改名会造成
    /// .dlpart 与成品名错位）。
    pub async fn rename_task(&self, id: &str, filename: &str) -> Res<Task> {
        let task = self.require(id).await?;
        if task.status.is_active() {
            return Err(DownloadError::new(
                ErrorKind::InvalidTransition {
                    from: task.status.as_str().into(),
                    to: "renamed".into(),
                },
                "pause the task before renaming it",
            ));
        }
        if filename.trim().is_empty() {
            return Err(DownloadError::new(
                ErrorKind::FileNameInvalid,
                "filename is empty",
            ));
        }
        let clean = dl_filename::sanitize(filename);
        self.db.rename_task(id, &clean).await?;
        self.emit(EngineEvent::StateChanged {
            task_id: id.to_string(),
            status: task.status,
        });
        self.require(id).await
    }

    /// 活动下载期间回填真实视频标题（由 yt-dlp 提取到标题后异步更新列表显示名称）。
    pub(crate) async fn update_filename_hint(&self, id: &str, filename: &str) -> Res<()> {
        let clean = dl_filename::sanitize(filename.trim());
        if clean.is_empty() {
            return Ok(());
        }
        let Some(cur) = self.db.get_task(id).await? else {
            return Ok(());
        };
        if cur.filename.as_deref() == Some(clean.as_str()) {
            return Ok(());
        }
        self.db.rename_task(id, &clean).await?;
        self.emit(EngineEvent::StateChanged {
            task_id: id.to_string(),
            status: cur.status,
        });
        Ok(())
    }

    /// 热更换下载链接（链接失效 403/404/410 时更换新直链并保留已下载断点文件继续续传）。
    pub async fn update_task_url(&self, id: &str, new_url: &str) -> Res<Task> {
        let task = self.require(id).await?;
        if task.status.is_active() {
            return Err(DownloadError::new(
                ErrorKind::InvalidTransition {
                    from: task.status.as_str().into(),
                    to: "relinked".into(),
                },
                "pause the task before updating its URL",
            ));
        }
        let clean_url = dl_net::interstitial::unwrap_wrapped_link(new_url)
            .unwrap_or_else(|| new_url.trim().to_string());
        let parsed = url::Url::parse(&clean_url)
            .map_err(|e| DownloadError::new(ErrorKind::InvalidUrl, format!("invalid url: {e}")))?;
        if !matches!(parsed.scheme(), "http" | "https") {
            return Err(DownloadError::new(
                ErrorKind::InvalidUrl,
                format!("unsupported scheme {:?}, only http/https", parsed.scheme()),
            ));
        }
        self.db.update_url(id, &clean_url).await?;
        if matches!(task.status, TaskStatus::Failed | TaskStatus::Canceled) {
            return self.transition(id, TaskStatus::Queued, None).await;
        }
        self.emit(EngineEvent::StateChanged {
            task_id: id.to_string(),
            status: task.status,
        });
        self.require(id).await
    }

    /// 计算已完成任务的本地文件校验和（在阻塞线程池执行，不卡异步调度器）。
    pub async fn compute_task_checksum(&self, id: &str, algo: &str) -> Res<String> {
        let task = self.require(id).await?;
        if task.status != TaskStatus::Done {
            return Err(DownloadError::new(
                ErrorKind::InvalidTransition {
                    from: task.status.as_str().into(),
                    to: "verified".into(),
                },
                "task must be completed before computing checksum",
            ));
        }
        let dir = task.dir.ok_or_else(|| {
            DownloadError::new(ErrorKind::NotFound, "task output directory is missing")
        })?;
        let filename = task
            .filename
            .ok_or_else(|| DownloadError::new(ErrorKind::NotFound, "task filename is missing"))?;
        let path = std::path::PathBuf::from(dir).join(filename);
        let algo = algo.to_string();
        tokio::task::spawn_blocking(move || crate::checksum::compute_file_hash(&path, &algo))
            .await
            .map_err(|e| DownloadError::new(ErrorKind::Internal, format!("checksum join: {e}")))?
    }

    pub async fn remove(&self, id: &str) -> Res<bool> {
        let task = self.require(id).await?;
        if task.status.is_active() {
            return Err(DownloadError::new(
                ErrorKind::InvalidTransition {
                    from: task.status.as_str().into(),
                    to: "removed".into(),
                },
                "cancel the task before removing it",
            ));
        }
        let deleted = self.db.delete_task(id).await?;
        if deleted {
            self.task_rates.lock().unwrap().remove(id);
            // 尽力清理产物残留：journal / HLS 临时目录 / .dlpart（绝不触碰成品）
            let _ = std::fs::remove_file(self.journal_dir().join(format!("{id}.dlctrl")));
            let _ = std::fs::remove_dir_all(self.root.join("dl-tmp").join(id));
            if let (Some(dir), Some(name)) = (&task.dir, &task.filename) {
                let _ =
                    std::fs::remove_file(std::path::Path::new(dir).join(format!("{name}.dlpart")));
            }
        }
        Ok(deleted)
    }

    pub(crate) async fn transition(
        &self,
        id: &str,
        to: TaskStatus,
        error: Option<ErrorKind>,
    ) -> Res<Task> {
        let task = self.require(id).await?;
        if !dl_model::can_transition(task.status, to) {
            return Err(DownloadError::new(
                ErrorKind::InvalidTransition {
                    from: task.status.as_str().into(),
                    to: to.as_str().into(),
                },
                format!(
                    "cannot transition {} -> {}",
                    task.status.as_str(),
                    to.as_str()
                ),
            ));
        }
        self.db.update_status(id, to, error).await?;
        if to == TaskStatus::Canceled {
            self.task_rates.lock().unwrap().remove(id);
        }
        self.emit_transition(id, to);
        self.require(id).await
    }

    fn emit_transition(&self, id: &str, status: TaskStatus) {
        self.emit(EngineEvent::StateChanged {
            task_id: id.into(),
            status,
        });
        if status == TaskStatus::Done {
            self.emit(EngineEvent::Completed { task_id: id.into() });
        }
    }

    pub(crate) async fn record_downloaded(&self, id: &str, bytes: u64) -> Res<()> {
        self.db.update_downloaded(id, bytes).await
    }

    pub(crate) async fn record_variants(&self, id: &str, variants_json: &str) -> Res<()> {
        self.db.update_variants(id, variants_json).await
    }

    /// 任务类型重路由：直播 HLS（无 ENDLIST）→ yt-dlp 托管录制。
    /// 幂等保护在调用侧（仅 Hls 任务转一次）。
    pub(crate) async fn set_kind(&self, id: &str, kind: dl_model::TaskKind) -> Res<()> {
        tracing::info!(task = %id, kind = kind.as_str(), "task kind rerouted");
        self.db.update_kind(id, kind).await
    }

    /// 确认窗口和建任务共用协议识别，避免把视频页面或播放列表的长度当成文件大小。
    pub fn kind_for_url(url: &url::Url) -> TaskKind {
        if url.host_str().is_some_and(crate::ytdlp_task::is_ytdlp_host) {
            return TaskKind::Ytdlp;
        }
        let path = url.path().to_ascii_lowercase();
        if path.ends_with(".m3u8") || path.ends_with(".m3u") {
            TaskKind::Hls
        } else if path.ends_with(".mpd") {
            TaskKind::Dash
        } else {
            TaskKind::Http
        }
    }

    /// 自动分类目录：按 URL 扩展名归类（设置 auto_categorize=on 时生效）。
    pub fn category_for(url: &str) -> Option<&'static str> {
        Self::category_for_name(url::Url::parse(url).ok()?.path())
    }

    pub fn category_for_name(name: &str) -> Option<&'static str> {
        let path = name.to_ascii_lowercase();
        let ext = path.rsplit('.').next()?;
        Some(match ext {
            "mp4" | "mkv" | "webm" | "avi" | "mov" | "wmv" | "flv" | "m4v" | "ts" | "m3u8"
            | "mpd" => "视频",
            "mp3" | "flac" | "m4a" | "aac" | "ogg" | "wav" | "ape" => "音乐",
            "zip" | "rar" | "7z" | "tar" | "gz" => "压缩包",
            "pdf" | "epub" | "doc" | "docx" | "xls" | "xlsx" | "ppt" | "pptx" => "文档",
            "exe" | "msi" | "apk" | "dmg" => "软件",
            "jpg" | "jpeg" | "png" | "gif" | "webp" => "图片",
            _ => return None,
        })
    }

    /// 后处理归一化：只接受 isaac64-xor 且 seed 非空；空列表 → None。
    fn normalize_postprocess(steps: &Option<Vec<dl_model::PostProcess>>) -> Option<String> {
        let list = steps.as_deref().unwrap_or_default();
        let mut out: Vec<dl_model::PostProcess> = Vec::new();
        for st in list {
            if st.seed.trim().is_empty() {
                continue;
            }
            out.push(dl_model::PostProcess {
                algo: match st.algo {
                    a @ dl_model::PostProcessAlgo::Isaac64Xor => a,
                },
                seed: st.seed.trim().to_string(),
            });
        }
        (!out.is_empty()).then(|| dl_model::PostProcess::as_json(&out))
    }

    pub(crate) async fn record_probe(
        &self,
        id: &str,
        total_bytes: Option<u64>,
        etag: Option<String>,
        last_modified: Option<String>,
        mime: Option<String>,
        final_url: Option<String>,
    ) -> Res<()> {
        self.db
            .update_probe(id, total_bytes, etag, last_modified, mime, final_url)
            .await
    }

    pub(crate) async fn require(&self, id: &str) -> Res<Task> {
        self.get_task(id)
            .await?
            .ok_or_else(|| DownloadError::new(ErrorKind::NotFound, format!("task {id} not found")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct TestEnv {
        _dir: tempfile::TempDir,
        engine: Engine,
    }

    async fn test_engine() -> TestEnv {
        let dir = tempfile::tempdir().unwrap();
        let engine = Engine::open(&dir.path().join("test.db")).await.unwrap();
        TestEnv { _dir: dir, engine }
    }

    #[tokio::test]
    async fn create_validates_url_and_scheme() {
        let env = test_engine().await;

        let err = env
            .engine
            .create_task(CreateTask::of("not a url"))
            .await
            .unwrap_err();
        assert_eq!(err.kind, ErrorKind::InvalidUrl);

        let err = env
            .engine
            .create_task(CreateTask::of("ftp://example.com/a.zip"))
            .await
            .unwrap_err();
        assert_eq!(err.kind, ErrorKind::InvalidUrl);

        let t = env
            .engine
            .create_task(CreateTask::of("https://example.com/a.zip"))
            .await
            .unwrap();
        assert_eq!(t.status, TaskStatus::Queued);
        assert_eq!(t.kind, TaskKind::Http);
    }

    #[tokio::test]
    async fn create_content_task_writes_file_and_marks_done() {
        let env = test_engine().await;
        let mut events = env.engine.subscribe();
        // 必须显式指定目录：缺省目录解析会落到系统下载目录（真实用户目录）
        let dir = env._dir.path().join("out");
        env.engine
            .set_setting("default_dir", dir.display().to_string().as_str())
            .await
            .unwrap();
        let t = env
            .engine
            .create_content_task(CreateContentTask {
                filename: "测试文章.html".into(),
                mime: Some("text/html;charset=utf-8".into()),
                content: "<!DOCTYPE html><html><body>正文</body></html>".into(),
                dir: None,
                source_url: Some("https://blog.csdn.net/u/a/1".into()),
            })
            .await
            .unwrap();
        // 内容任务直达 Done，无下载阶段
        assert_eq!(t.status, TaskStatus::Done);
        assert_eq!(t.kind, TaskKind::Content);
        assert_eq!(t.filename.as_deref(), Some("测试文章.html"));
        assert_eq!(t.total_bytes, Some(t.downloaded_bytes));
        assert_eq!(t.mime.as_deref(), Some("text/html;charset=utf-8"));
        // 原文链接记录进 url（UI 展示真实来源页）
        assert_eq!(t.url, "https://blog.csdn.net/u/a/1");
        // 文件确实落盘且内容一致
        let path = std::path::Path::new(t.dir.as_ref().unwrap()).join(t.filename.as_ref().unwrap());
        let written = tokio::fs::read_to_string(&path).await.unwrap();
        assert!(written.contains("正文"));
        // 列表可见（GUI 任务面板来源）
        let list = env.engine.list_tasks(Some(TaskStatus::Done)).await.unwrap();
        assert!(list.iter().any(|x| x.id == t.id));
        // 已完成任务的元数据刷新不应再次触发完成弹窗和自动动作。
        env.engine.set_priority(&t.id, 1).await.unwrap();
        env.engine.rename_task(&t.id, "renamed.html").await.unwrap();
        let mut completions = Vec::new();
        while let Ok(event) = events.try_recv() {
            if let EngineEvent::Completed { task_id } = event {
                completions.push(task_id);
            }
        }
        assert_eq!(completions, vec![t.id]);
    }

    #[tokio::test]
    async fn create_content_task_collection_dir_and_source_url() {
        // 文章合集模式：显式 dir = <default_dir>/<标题>/，文档与图片同目录
        let env = test_engine().await;
        let base = env._dir.path().join("dl");
        let coll = base.join("我的文章");
        let t = env
            .engine
            .create_content_task(CreateContentTask {
                filename: "我的文章.html".into(),
                mime: None,
                content: "<p>x</p>".into(),
                dir: Some(coll.display().to_string()),
                source_url: None,
            })
            .await
            .unwrap();
        assert_eq!(t.dir.as_deref(), Some(coll.display().to_string().as_str()));
        // 无原文链接：url 记 content://<落盘路径> 占位
        assert!(t.url.starts_with("content://"));
        let path = std::path::Path::new(t.dir.as_ref().unwrap()).join("我的文章.html");
        assert!(path.exists());

        // 防护：dir 含 ".." 段、source_url 非 http(s) → 拒绝
        let err = env
            .engine
            .create_content_task(CreateContentTask {
                filename: "x.html".into(),
                mime: None,
                content: "x".into(),
                dir: Some(base.join("..\\evil").display().to_string()),
                source_url: None,
            })
            .await
            .unwrap_err();
        assert_eq!(err.kind, ErrorKind::InvalidParams);
        let err = env
            .engine
            .create_content_task(CreateContentTask {
                filename: "x.html".into(),
                mime: None,
                content: "x".into(),
                dir: None,
                source_url: Some("javascript:alert(1)".into()),
            })
            .await
            .unwrap_err();
        assert_eq!(err.kind, ErrorKind::InvalidParams);
    }

    #[tokio::test]
    async fn create_content_task_renames_on_conflict_and_sanitizes() {
        let env = test_engine().await;
        let dir = env._dir.path().join("out");
        env.engine
            .set_setting("default_dir", dir.display().to_string().as_str())
            .await
            .unwrap();
        let mk = |name: &str| CreateContentTask {
            filename: name.into(),
            mime: None,
            content: "x".into(),
            dir: None,
            source_url: None,
        };
        let a = env.engine.create_content_task(mk("a.md")).await.unwrap();
        let b = env.engine.create_content_task(mk("a.md")).await.unwrap();
        assert_eq!(b.filename.as_deref(), Some("a (1).md"), "冲突自动重命名");
        assert_ne!(a.id, b.id);
        // 文件名清洗：路径成分与非法字符
        let c = env
            .engine
            .create_content_task(mk("..\\evil<name>.md"))
            .await
            .unwrap();
        assert!(!c.filename.as_ref().unwrap().contains("..\\"));
        assert!(!c.filename.as_ref().unwrap().contains('<'));
    }

    #[tokio::test]
    async fn create_content_task_rejects_oversize_and_blank_name() {
        let env = test_engine().await;
        let err = env
            .engine
            .create_content_task(CreateContentTask {
                filename: "big.html".into(),
                mime: None,
                content: "x".repeat(Engine::MAX_CONTENT_BYTES + 1),
                dir: None,
                source_url: None,
            })
            .await
            .unwrap_err();
        assert_eq!(err.kind, ErrorKind::InvalidParams);

        let err = env
            .engine
            .create_content_task(CreateContentTask {
                filename: "   ".into(),
                mime: None,
                content: "x".into(),
                dir: None,
                source_url: None,
            })
            .await
            .unwrap_err();
        assert_eq!(err.kind, ErrorKind::InvalidParams);
    }

    #[tokio::test]
    async fn per_task_proxy_normalize_and_persist() {
        let env = test_engine().await;
        // 合法 scheme：入库保存
        let t = env
            .engine
            .create_task(CreateTask {
                url: "https://example.com/a.zip".into(),
                proxy: Some("socks5h://127.0.0.1:1080".into()),
                ..CreateTask::of("https://example.com/a.zip")
            })
            .await
            .unwrap();
        assert_eq!(t.proxy.as_deref(), Some("socks5h://127.0.0.1:1080"));
        // 重读确认落库
        let got = env.engine.get_task(&t.id).await.unwrap().unwrap();
        assert_eq!(got.proxy.as_deref(), Some("socks5h://127.0.0.1:1080"));
        // 空串 → None（跟随全局）
        let t2 = env
            .engine
            .create_task(CreateTask {
                url: "https://example.com/b.zip".into(),
                proxy: Some("  ".into()),
                ..CreateTask::of("https://example.com/b.zip")
            })
            .await
            .unwrap();
        assert_eq!(t2.proxy, None);
        // 非法 scheme → InvalidParams
        let err = env
            .engine
            .create_task(CreateTask {
                url: "https://example.com/c.zip".into(),
                proxy: Some("ftp://127.0.0.1:21".into()),
                ..CreateTask::of("https://example.com/c.zip")
            })
            .await
            .unwrap_err();
        assert!(matches!(err.kind, dl_error::ErrorKind::InvalidParams));
    }

    #[tokio::test]
    async fn m3u8_url_autodetects_hls_kind() {
        let env = test_engine().await;
        let t = env
            .engine
            .create_task(CreateTask::of("https://example.com/video/index.m3u8"))
            .await
            .unwrap();
        assert_eq!(t.kind, TaskKind::Hls);
    }

    #[tokio::test]
    async fn content_task_indexes_full_text_for_search() {
        let env = test_engine().await;
        let out = tempfile::tempdir().unwrap();
        let t = env
            .engine
            .create_content_task(CreateContentTask {
                filename: "doc.md".into(),
                mime: None,
                content: "正文里藏着关键词青苹果，用于全文检索。".into(),
                source_url: Some("https://example.com/a".into()),
                dir: Some(out.path().display().to_string()),
            })
            .await
            .unwrap();
        let hits = env.engine.search_content("青苹果").await.unwrap();
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].0, t.id);
        assert_eq!(hits[0].1.as_deref(), Some("doc.md"));
        assert!(env
            .engine
            .search_content("不存在的词")
            .await
            .unwrap()
            .is_empty());
        // 删除任务 → 索引随删
        env.engine.remove(&t.id).await.unwrap();
        assert!(env
            .engine
            .search_content("青苹果")
            .await
            .unwrap()
            .is_empty());
    }

    #[tokio::test]
    async fn set_kind_reroutes_hls_to_ytdlp() {
        let env = test_engine().await;
        let t = env
            .engine
            .create_task(CreateTask::of("https://example.com/live/index.m3u8"))
            .await
            .unwrap();
        assert_eq!(t.kind, TaskKind::Hls);
        env.engine.set_kind(&t.id, TaskKind::Ytdlp).await.unwrap();
        let got = env.engine.get_task(&t.id).await.unwrap().unwrap();
        assert_eq!(got.kind, TaskKind::Ytdlp);
    }

    #[tokio::test]
    async fn youtube_url_autodetects_ytdlp_kind() {
        let env = test_engine().await;
        for url in [
            "https://www.youtube.com/watch?v=dQw4w9WgXcQ",
            "https://youtu.be/dQw4w9WgXcQ",
            "https://m.youtube.com/shorts/abcdefghijk",
        ] {
            let t = env.engine.create_task(CreateTask::of(url)).await.unwrap();
            assert_eq!(t.kind, TaskKind::Ytdlp, "{url}");
        }
        // 非 YouTube 不受影响
        let t = env
            .engine
            .create_task(CreateTask::of("https://vimeo.com/12345"))
            .await
            .unwrap();
        assert_eq!(t.kind, TaskKind::Http);
    }

    #[tokio::test]
    async fn thunder_wrapped_link_unwraps_into_http_task() {
        let env = test_engine().await;
        // thunder://QUFodHRwczovL2V4YW1wbGUuY29tL2ZpbGUuemlwWlo= -> https://example.com/file.zip
        let t = env
            .engine
            .create_task(CreateTask::of(
                "thunder://QUFodHRwczovL2V4YW1wbGUuY29tL2ZpbGUuemlwWlo=",
            ))
            .await
            .unwrap();
        assert_eq!(t.url, "https://example.com/file.zip");
        assert_eq!(t.kind, TaskKind::Http);
    }

    #[tokio::test]
    async fn update_task_url_relinks_and_clears_error() {
        let env = test_engine().await;
        let t = env
            .engine
            .create_task(CreateTask::of("https://old.example.com/a.zip"))
            .await
            .unwrap();
        env.engine
            .transition(&t.id, TaskStatus::Probing, None)
            .await
            .unwrap();
        env.engine
            .transition(&t.id, TaskStatus::Failed, Some(ErrorKind::UrlExpired))
            .await
            .unwrap();

        let updated = env
            .engine
            .update_task_url(
                &t.id,
                "thunder://QUFodHRwczovL25ldy5leGFtcGxlLmNvbS9hLnppcFpa",
            )
            .await
            .unwrap();
        assert_eq!(updated.url, "https://new.example.com/a.zip");
        assert_eq!(updated.status, TaskStatus::Queued);
        assert!(updated.error.is_none());

        // 活跃态不允许更换链接
        env.engine
            .transition(&t.id, TaskStatus::Probing, None)
            .await
            .unwrap();
        env.engine
            .transition(&t.id, TaskStatus::Downloading, None)
            .await
            .unwrap();
        let err = env
            .engine
            .update_task_url(&t.id, "https://another.example.com/a.zip")
            .await
            .unwrap_err();
        assert!(matches!(err.kind, ErrorKind::InvalidTransition { .. }));
    }

    #[tokio::test]
    async fn other_platform_urls_autodetect_ytdlp_kind() {
        let env = test_engine().await;
        for url in [
            "https://x.com/testuser/status/1700000000000000001",
            "https://mobile.twitter.com/i/web/status/1700000000000000001",
            "https://www.bilibili.com/video/BV1xx411c7mD",
            "https://b23.tv/abc123",
            "https://www.tiktok.com/@someuser/video/7301234567890123456",
            "https://www.douyin.com/video/7301234567890123456",
            "https://v.douyin.com/abcXYZ/",
        ] {
            let t = env.engine.create_task(CreateTask::of(url)).await.unwrap();
            assert_eq!(t.kind, TaskKind::Ytdlp, "{url}");
        }
        // 清单外域名仍是普通 HTTP（快手同类站点未纳入，需要时再扩）
        let t = env
            .engine
            .create_task(CreateTask::of(
                "https://www.kuaishou.com/short-video/3xabc123",
            ))
            .await
            .unwrap();
        assert_eq!(t.kind, TaskKind::Http);
    }

    #[tokio::test]
    async fn lifecycle_and_transition_guards() {
        let env = test_engine().await;
        let t = env
            .engine
            .create_task(CreateTask::of("https://example.com/a.zip"))
            .await
            .unwrap();

        // Queued → Paused 已允许（迁移表新增：排队中可暂停）
        let paused = env.engine.pause(&t.id).await.unwrap();
        assert_eq!(paused.status, TaskStatus::Paused);

        let canceled = env.engine.cancel(&t.id).await.unwrap();
        assert_eq!(canceled.status, TaskStatus::Canceled);

        // 终态守卫：Canceled 不可再暂停
        let err = env.engine.pause(&t.id).await.unwrap_err();
        assert!(matches!(err.kind, ErrorKind::InvalidTransition { .. }));

        let retried = env.engine.retry(&t.id).await.unwrap();
        assert_eq!(retried.status, TaskStatus::Queued);
        assert!(retried.error.is_none());

        assert!(env.engine.remove(&t.id).await.unwrap());
        assert!(env.engine.get_task(&t.id).await.unwrap().is_none());

        let err = env.engine.remove(&t.id).await.unwrap_err();
        assert_eq!(err.kind, ErrorKind::NotFound);
    }

    #[tokio::test]
    async fn rename_sanitizes_and_guards_active_states() {
        let env = test_engine().await;
        let t = env
            .engine
            .create_task(CreateTask::of("https://example.com/a.zip"))
            .await
            .unwrap();

        let renamed = env
            .engine
            .rename_task(&t.id, "my<new>:file.zip")
            .await
            .unwrap();
        assert_eq!(renamed.filename.as_deref(), Some("my-new--file.zip"));

        let err = env.engine.rename_task(&t.id, "   ").await.unwrap_err();
        assert_eq!(err.kind, ErrorKind::FileNameInvalid);

        env.engine.cancel(&t.id).await.unwrap();
        let renamed2 = env.engine.rename_task(&t.id, "final.zip").await.unwrap();
        assert_eq!(renamed2.filename.as_deref(), Some("final.zip"));
    }

    #[tokio::test]
    async fn remove_cleans_artifacts() {
        let env = test_engine().await;
        let out = tempfile::tempdir().unwrap();
        let t = env
            .engine
            .create_task(CreateTask {
                url: "https://example.com/a.zip".into(),
                kind: None,
                dir: Some(out.path().display().to_string()),
                filename: Some("a.zip".into()),
                priority: None,
                headers: None,
                checksum: None,
                mirrors: None,
                postprocess: None,
                proxy: None,
                format: None,
            })
            .await
            .unwrap();

        // 模拟产物残留：journal + .dlpart + hls tmp 目录
        let journal = env.engine.journal_dir().join(format!("{}.dlctrl", t.id));
        std::fs::create_dir_all(env.engine.journal_dir()).unwrap();
        std::fs::write(&journal, b"x").unwrap();
        let part = out.path().join("a.zip.dlpart");
        std::fs::write(&part, b"partial").unwrap();
        let hls_tmp = env.engine.root.join("dl-tmp").join(&t.id);
        std::fs::create_dir_all(&hls_tmp).unwrap();
        std::fs::write(hls_tmp.join("0"), b"seg").unwrap();

        env.engine.cancel(&t.id).await.unwrap();
        assert!(env.engine.remove(&t.id).await.unwrap());

        assert!(!journal.exists(), "journal 必须清理");
        assert!(!part.exists(), ".dlpart 必须清理");
        assert!(!hls_tmp.exists(), "hls 临时目录必须清理");
    }

    #[tokio::test]
    async fn duplicate_active_url_rejected() {
        let env = test_engine().await;
        let t = env
            .engine
            .create_task(CreateTask::of("https://example.com/dup.zip"))
            .await
            .unwrap();
        let err = env
            .engine
            .create_task(CreateTask::of("https://example.com/dup.zip"))
            .await
            .unwrap_err();
        assert_eq!(err.kind.code(), "task_exists");
        // 完结后可重新创建
        env.engine.cancel(&t.id).await.unwrap();
        env.engine
            .create_task(CreateTask::of("https://example.com/dup.zip"))
            .await
            .unwrap();
    }

    #[tokio::test]
    async fn updated_since_returns_changed_rows() {
        let env = test_engine().await;
        let t = env
            .engine
            .create_task(CreateTask::of("https://example.com/a.zip"))
            .await
            .unwrap();
        std::thread::sleep(std::time::Duration::from_millis(3)); // 保证毫秒时钟前进
        let after = now_ms();
        let rows = env.engine.list_updated_since(after).await.unwrap();
        assert!(rows.is_empty(), "创建后的增量查询（since 更晚）应为空");
        std::thread::sleep(std::time::Duration::from_millis(2)); // 保证 cancel 的 updated_at 严格晚于 after
        env.engine.cancel(&t.id).await.unwrap();
        let rows = env.engine.list_updated_since(after).await.unwrap();
        assert_eq!(rows.len(), 1, "取消（updated_at 变更）应出现在增量里");
    }

    #[tokio::test]
    async fn auto_categorize_sets_subdir() {
        let env = test_engine().await;
        env.engine
            .set_setting("auto_categorize", "on")
            .await
            .unwrap();
        env.engine
            .set_setting("default_dir", "D:/DL")
            .await
            .unwrap();

        let t = env
            .engine
            .create_task(CreateTask::of("https://example.com/movie.mp4"))
            .await
            .unwrap();
        assert!(
            t.dir
                .as_deref()
                .unwrap()
                .replace(std::path::MAIN_SEPARATOR, "/")
                .ends_with("DL/视频"),
            "dir = {:?}",
            t.dir
        );

        // 未分类类型：落在默认目录
        let t2 = env
            .engine
            .create_task(CreateTask::of("https://example.com/file.xyz"))
            .await
            .unwrap();
        assert_eq!(t2.dir.as_deref(), Some("D:/DL"));

        // 显式目录优先于分类
        let t3 = env
            .engine
            .create_task(CreateTask {
                dir: Some("E:/Custom".into()),
                ..CreateTask::of("https://example.com/other/movie.mp4")
            })
            .await
            .unwrap();
        assert_eq!(t3.dir.as_deref(), Some("E:/Custom"));
    }

    #[tokio::test]
    async fn settings_roundtrip() {
        let env = test_engine().await;
        assert_eq!(env.engine.get_setting("segments").await.unwrap(), None);
        env.engine.set_setting("segments", "12").await.unwrap();
        assert_eq!(
            env.engine.get_setting("segments").await.unwrap(),
            Some("12".to_string())
        );
        env.engine.set_setting("segments", "4").await.unwrap();
        assert_eq!(
            env.engine.get_setting("segments").await.unwrap(),
            Some("4".to_string())
        );
    }

    #[tokio::test]
    async fn effective_proxy_respects_mode_and_preserves_custom_url() {
        let env = test_engine().await;
        // 默认未设置：跟随系统（None）
        assert_eq!(env.engine.effective_proxy().await.unwrap(), None);

        // 向后兼容：仅配置 proxy 而无 proxy_mode
        env.engine
            .set_setting("proxy", "socks5h://127.0.0.1:1080")
            .await
            .unwrap();
        assert_eq!(
            env.engine.effective_proxy().await.unwrap(),
            Some("socks5h://127.0.0.1:1080".into())
        );

        // 切到系统代理时忽略已保存的自定义地址（不删除它）
        env.engine
            .set_setting("proxy_mode", "system")
            .await
            .unwrap();
        assert_eq!(env.engine.effective_proxy().await.unwrap(), None);
        assert_eq!(
            env.engine.get_setting("proxy").await.unwrap().as_deref(),
            Some("socks5h://127.0.0.1:1080")
        );

        // 切回手动代理时恢复使用
        env.engine
            .set_setting("proxy_mode", "custom")
            .await
            .unwrap();
        assert_eq!(
            env.engine.effective_proxy().await.unwrap(),
            Some("socks5h://127.0.0.1:1080".into())
        );

        // 切到直连时返回 "direct"
        env.engine
            .set_setting("proxy_mode", "direct")
            .await
            .unwrap();
        assert_eq!(
            env.engine.effective_proxy().await.unwrap(),
            Some(dl_net::DIRECT_PROXY.to_string())
        );
    }

    #[tokio::test]
    async fn move_to_queue_transitions_paused_failed_and_canceled_without_starting() {
        let env = test_engine().await;
        let t = env
            .engine
            .create_task(CreateTask::of("https://example.com/archive.zip"))
            .await
            .unwrap();

        // Paused -> Queued
        env.engine
            .transition(&t.id, TaskStatus::Paused, None)
            .await
            .unwrap();
        let queued = env.engine.move_to_queue(&t.id).await.unwrap();
        assert_eq!(queued.status, TaskStatus::Queued);
        assert_eq!(env.engine.pending_count(), 0);

        // Probing -> WaitingRetry -> Queued (clears error)
        env.engine
            .transition(&t.id, TaskStatus::Probing, None)
            .await
            .unwrap();
        env.engine
            .transition(
                &t.id,
                TaskStatus::WaitingRetry,
                Some(ErrorKind::NetworkConnectionReset),
            )
            .await
            .unwrap();
        let queued2 = env.engine.move_to_queue(&t.id).await.unwrap();
        assert_eq!(queued2.status, TaskStatus::Queued);
        assert!(queued2.error.is_none());

        // Canceled -> Queued
        env.engine
            .transition(&t.id, TaskStatus::Canceled, None)
            .await
            .unwrap();
        let queued3 = env.engine.move_to_queue(&t.id).await.unwrap();
        assert_eq!(queued3.status, TaskStatus::Queued);

        // Done -> InvalidTransition
        env.engine
            .transition(&t.id, TaskStatus::Probing, None)
            .await
            .unwrap();
        env.engine
            .transition(&t.id, TaskStatus::Downloading, None)
            .await
            .unwrap();
        env.engine
            .transition(&t.id, TaskStatus::Verifying, None)
            .await
            .unwrap();
        env.engine
            .transition(&t.id, TaskStatus::Done, None)
            .await
            .unwrap();
        let err = env.engine.move_to_queue(&t.id).await.unwrap_err();
        assert!(matches!(err.kind, ErrorKind::InvalidTransition { .. }));
    }
}
