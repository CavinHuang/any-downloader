use std::collections::{HashMap, HashSet};
use std::fs::{OpenOptions, TryLockError};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use dl_engine::{Engine, EngineEvent};
use dl_model::{CreateTask, Task, TaskStatus};
use tokio::sync::broadcast::error::RecvError;
use tokio::sync::mpsc::{self, error::TrySendError};
use url::Url;

const STATUS_RUNNING: usize = 1;
const STATUS_QUEUED: usize = 2;
const STATUS_PAUSED: usize = 3;
const STATUS_DONE: usize = 4;
const STATUS_FAILED: usize = 5;
const STATUS_CANCELED: usize = 6;

const COMMAND_CHANNEL_CAPACITY: usize = 128;
const SHUTDOWN_PAUSE_TIMEOUT: Duration = Duration::from_secs(3);
const RUNTIME_SHUTDOWN_TIMEOUT: Duration = Duration::from_secs(1);
const DROP_JOIN_TIMEOUT: Duration = Duration::from_secs(5);

pub enum Action {
    Job(Box<dyn FnOnce(Engine) + Send>),
    Resync,
    Forget(String),
    Add {
        urls: Vec<String>,
        dir: String,
        paused: bool,
    },
    Control {
        id: String,
        next: usize,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SegSnap {
    pub start: u64,
    pub end: u64,
    pub written: u64,
}

#[derive(Debug, Clone)]
pub struct Record {
    pub id: String,
    pub name: String,
    pub url: String,
    pub dir: String,
    pub percent: u8,
    pub status: usize,
    pub phase: String,
    pub downloaded: u64,
    pub total: Option<u64>,
    pub bps: u64,
    pub priority: i32,
    pub queue_order: i64,
    pub error: String,
    pub segments: Vec<SegSnap>,
}

fn is_isolated_root() -> bool {
    for key in ["ANYTHING_GPUI_ROOT", "ANYTHING_DL_DATA_DIR"] {
        if let Some(raw) = std::env::var_os(key)
            && PathBuf::from(raw).is_absolute()
        {
            return true;
        }
    }
    false
}

pub fn root() -> PathBuf {
    for key in ["ANYTHING_GPUI_ROOT", "ANYTHING_DL_DATA_DIR"] {
        if let Some(raw) = std::env::var_os(key) {
            let candidate = PathBuf::from(raw);
            if candidate.is_absolute() {
                return candidate;
            }
        }
    }
    dl_engine::data_dir()
}

pub fn downloads() -> PathBuf {
    if is_isolated_root() {
        root().join("Downloads")
    } else {
        dirs::download_dir().unwrap_or_else(|| root().join("Downloads"))
    }
}

pub(crate) fn db_path(root: &Path) -> PathBuf {
    root.join("data.db")
}

fn copy_sqlite_with_sidecars(src: &Path, dst: &Path) {
    if std::fs::copy(src, dst).is_ok() {
        for suffix in ["-wal", "-shm"] {
            let mut src_s = src.as_os_str().to_os_string();
            src_s.push(suffix);
            let src_side = PathBuf::from(src_s);
            if src_side.is_file() {
                let mut dst_s = dst.as_os_str().to_os_string();
                dst_s.push(suffix);
                let _ = std::fs::copy(&src_side, PathBuf::from(dst_s));
            }
        }
    }
}

pub(crate) fn prepare_db_in(root: &Path, legacy_preview_db: Option<&Path>) -> PathBuf {
    let target = db_path(root);
    if target.is_file() {
        return target;
    }
    let same_root_legacy = root.join("tasks.sqlite");
    if same_root_legacy.is_file() {
        copy_sqlite_with_sidecars(&same_root_legacy, &target);
        return target;
    }
    if let Some(cand) = legacy_preview_db
        && cand.is_file()
    {
        copy_sqlite_with_sidecars(cand, &target);
    }
    target
}

pub(crate) fn prepare_db(root: &Path) -> PathBuf {
    let legacy = if is_isolated_root() {
        None
    } else {
        dirs::data_local_dir().map(|d| d.join("Anything-GPUI-Preview").join("tasks.sqlite"))
    };
    prepare_db_in(root, legacy.as_deref())
}

struct SharedState {
    pending: HashMap<String, Record>,
    pending_order: Vec<String>,
    known: HashMap<String, Record>,
    started: Vec<(String, String)>,
    completed: Vec<String>,
    notice: Option<String>,
    last_created_id: Option<String>,
}

impl SharedState {
    fn new() -> Self {
        Self {
            pending: HashMap::new(),
            pending_order: Vec::new(),
            known: HashMap::new(),
            started: Vec::new(),
            completed: Vec::new(),
            notice: None,
            last_created_id: None,
        }
    }

    fn push_started(&mut self, task_id: String, label: String) {
        if let Some(slot) = self.started.iter_mut().find(|(id, _)| id == &task_id) {
            slot.1 = label;
        } else {
            self.started.push((task_id, label));
        }
    }

    fn push_completed(&mut self, task_id: String) {
        if !self.completed.iter().any(|id| id == &task_id) {
            self.completed.push(task_id);
        }
    }

    fn upsert_pending(&mut self, record: Record) {
        if !self.pending.contains_key(&record.id) {
            self.pending_order.push(record.id.clone());
        }
        self.pending.insert(record.id.clone(), record);
    }

    fn upsert_authoritative(&mut self, mut record: Record) {
        if let Some(prev) = self.known.get(&record.id) {
            if record.status == STATUS_RUNNING && record.segments.is_empty() {
                record.segments = prev.segments.clone();
            } else if record.status == STATUS_DONE && !prev.segments.is_empty() {
                record.segments = prev
                    .segments
                    .iter()
                    .map(|s| SegSnap {
                        start: s.start,
                        end: s.end,
                        written: s.end.saturating_sub(s.start),
                    })
                    .collect();
            } else if matches!(record.status, STATUS_QUEUED | STATUS_CANCELED) {
                record.segments.clear();
            }
        }
        self.known.insert(record.id.clone(), record.clone());
        self.upsert_pending(record);
    }

    fn apply_progress(
        &mut self,
        task_id: &str,
        downloaded: u64,
        total: Option<u64>,
        bps: u64,
        segments: Option<Vec<SegSnap>>,
    ) {
        if self
            .pending
            .get(task_id)
            .is_some_and(|rec| is_terminal_status(rec.status))
        {
            return;
        }
        let updated = {
            let Some(rec) = self.known.get_mut(task_id) else {
                return;
            };
            if rec.status != STATUS_RUNNING {
                return;
            }
            rec.downloaded = downloaded;
            if let Some(t) = total
                && (t > 0 || rec.total.is_none())
            {
                rec.total = Some(t);
            }
            rec.bps = bps;
            if let Some(segs) = segments {
                rec.segments = segs;
            }
            rec.percent = calc_percent(rec.downloaded, rec.total, false);
            rec.clone()
        };
        self.upsert_pending(updated);
    }

    fn set_notice(&mut self, msg: String) {
        self.notice = Some(msg);
    }

    fn set_last_created(&mut self, id: String) {
        self.last_created_id = Some(id);
    }
}

struct DoneGuard(Arc<(Mutex<bool>, Condvar)>);

impl Drop for DoneGuard {
    fn drop(&mut self) {
        let (lock, cvar) = &*self.0;
        let mut done = lock_unpoisoned(lock);
        *done = true;
        cvar.notify_all();
    }
}

pub struct Service {
    cmd_tx: Option<mpsc::Sender<Action>>,
    shared: Arc<Mutex<SharedState>>,
    done: Arc<(Mutex<bool>, Condvar)>,
    join_handle: Mutex<Option<JoinHandle<()>>>,
}

impl Service {
    pub fn start(root: PathBuf) -> Self {
        let shared = Arc::new(Mutex::new(SharedState::new()));
        let done = Arc::new((Mutex::new(false), Condvar::new()));
        let (cmd_tx, cmd_rx) = mpsc::channel(COMMAND_CHANNEL_CAPACITY);

        let worker_shared = Arc::clone(&shared);
        let worker_done = Arc::clone(&done);

        match thread::Builder::new()
            .name("dl-service".to_string())
            .spawn(move || {
                let _guard = DoneGuard(worker_done);
                run_worker(root, cmd_rx, worker_shared);
            }) {
            Ok(handle) => Self {
                cmd_tx: Some(cmd_tx),
                shared,
                done,
                join_handle: Mutex::new(Some(handle)),
            },
            Err(err) => {
                push_notice(
                    &shared,
                    format!("初始化失败：无法创建后台服务线程（{}）", io_err_zh(&err)),
                );
                {
                    let (lock, cvar) = &*done;
                    let mut finished = lock_unpoisoned(lock);
                    *finished = true;
                    cvar.notify_all();
                }
                Self {
                    cmd_tx: None,
                    shared,
                    done,
                    join_handle: Mutex::new(None),
                }
            }
        }
    }

    pub fn send(&self, a: Action) -> Result<(), String> {
        let Some(tx) = &self.cmd_tx else {
            return Err("下载服务未就绪或已停止".to_string());
        };
        match tx.try_send(a) {
            Ok(()) => Ok(()),
            Err(TrySendError::Full(_)) => Err("后台命令队列繁忙，请稍后重试".to_string()),
            Err(TrySendError::Closed(_)) => Err("下载服务未就绪或已停止".to_string()),
        }
    }

    pub fn drain(&self) -> (Vec<Record>, Option<String>, Option<String>) {
        let mut state = lock_unpoisoned(&self.shared);
        let order = std::mem::take(&mut state.pending_order);
        let mut records = Vec::with_capacity(order.len());
        for id in order {
            if let Some(rec) = state.pending.remove(&id) {
                records.push(rec);
            }
        }
        for (_, rec) in state.pending.drain() {
            records.push(rec);
        }
        let notice = state.notice.take();
        let last_created = state.last_created_id.take();
        (records, notice, last_created)
    }

    pub fn drain_started(&self) -> Vec<(String, String)> {
        let mut state = lock_unpoisoned(&self.shared);
        std::mem::take(&mut state.started)
    }

    pub fn drain_completed(&self) -> Vec<String> {
        let mut state = lock_unpoisoned(&self.shared);
        std::mem::take(&mut state.completed)
    }
}

impl Drop for Service {
    fn drop(&mut self) {
        self.cmd_tx.take();

        let (lock, cvar) = &*self.done;
        let mut finished = lock_unpoisoned(lock);
        let deadline = Instant::now() + DROP_JOIN_TIMEOUT;
        while !*finished {
            let Some(remaining) = deadline.checked_duration_since(Instant::now()) else {
                break;
            };
            if remaining.is_zero() {
                break;
            }
            let (guard, wait_res) = match cvar.wait_timeout(finished, remaining) {
                Ok(res) => res,
                Err(poisoned) => poisoned.into_inner(),
            };
            finished = guard;
            if wait_res.timed_out() {
                break;
            }
        }
        let is_done = *finished;
        drop(finished);

        if is_done {
            let handle = lock_unpoisoned(&self.join_handle).take();
            if let Some(handle) = handle {
                let _ = handle.join();
            }
        }
    }
}

fn run_worker(root: PathBuf, mut cmd_rx: mpsc::Receiver<Action>, shared: Arc<Mutex<SharedState>>) {
    if let Err(err) = std::fs::create_dir_all(&root) {
        push_notice(
            &shared,
            format!("初始化失败：无法创建数据目录（{}）", io_err_zh(&err)),
        );
        return;
    }

    let lock_path = root.join(".lock");
    let lock_file = match OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(&lock_path)
    {
        Ok(file) => file,
        Err(err) => {
            push_notice(
                &shared,
                format!("初始化失败：无法打开实例锁文件（{}）", io_err_zh(&err)),
            );
            return;
        }
    };

    match lock_file.try_lock() {
        Ok(()) => {}
        Err(TryLockError::WouldBlock) => {
            push_notice(
                &shared,
                "已有另一个下载服务实例正在使用该数据目录，请勿重复启动".to_string(),
            );
            return;
        }
        Err(TryLockError::Error(err)) => {
            push_notice(
                &shared,
                format!("初始化失败：无法锁定数据目录（{}）", io_err_zh(&err)),
            );
            return;
        }
    }

    let rt = match tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
    {
        Ok(rt) => rt,
        Err(err) => {
            push_notice(
                &shared,
                format!("初始化失败：无法启动异步运行时（{}）", io_err_zh(&err)),
            );
            return;
        }
    };

    let db_path = prepare_db(&root);
    rt.block_on(async move {
        let engine = match Engine::open(&db_path).await {
            Ok(engine) => engine,
            Err(err) => {
                push_notice(
                    &shared,
                    format!("初始化失败：无法打开任务数据库（{}）", sanitize_error(&err)),
                );
                return;
            }
        };

        let _recovered = engine.recover_stale_active_tasks().await;

        let mut events = engine.subscribe();
        let mut task_statuses: HashMap<String, TaskStatus> = HashMap::new();

        match engine.list_tasks(None).await {
            Ok(tasks) => {
                apply_task_list(&tasks, &shared, &mut task_statuses);
            }
            Err(err) => {
                push_notice(
                    &shared,
                    format!("初始化警告：加载历史任务失败（{}）", sanitize_error(&err)),
                );
            }
        }

        engine.spawn_queue_scheduler();

        let mut events_closed = false;
        loop {
            tokio::select! {
                biased;
                cmd = cmd_rx.recv() => {
                    let Some(action) = cmd else {
                        break;
                    };
                    handle_action(&engine, action, &shared, &mut task_statuses).await;
                }
                ev = events.recv(), if !events_closed => {
                    match ev {
                        Ok(event) => {
                            handle_event(&engine, event, &shared, &mut task_statuses).await;
                        }
                        Err(RecvError::Lagged(_)) => {
                            resync_all(&engine, &shared, &mut task_statuses).await;
                        }
                        Err(RecvError::Closed) => {
                            events_closed = true;
                        }
                    }
                }
            }
        }

        let _ = tokio::time::timeout(SHUTDOWN_PAUSE_TIMEOUT, async {
            let _ = engine.pause_all().await;
            while engine.running_count() + engine.pending_count() > 0 {
                tokio::time::sleep(std::time::Duration::from_millis(20)).await;
            }
        })
        .await;
        drop(engine);
    });

    rt.shutdown_timeout(RUNTIME_SHUTDOWN_TIMEOUT);
    drop(lock_file);
}

async fn handle_event(
    engine: &Engine,
    event: EngineEvent,
    shared: &Arc<Mutex<SharedState>>,
    task_statuses: &mut HashMap<String, TaskStatus>,
) {
    match event {
        EngineEvent::Progress {
            task_id,
            downloaded,
            total,
            bps,
            segments,
        } => {
            let is_progress_valid = task_statuses
                .get(&task_id)
                .is_some_and(is_progress_eligible);
            if !is_progress_valid {
                return;
            }
            let segs = segments.map(|v| {
                v.into_iter()
                    .map(|s| SegSnap {
                        start: s.start,
                        end: s.end,
                        written: s.written,
                    })
                    .collect()
            });
            let mut state = lock_unpoisoned(shared);
            state.apply_progress(&task_id, downloaded, total, bps, segs);
        }
        EngineEvent::StateChanged { task_id, status } => {
            refresh_task_with_fallback(engine, &task_id, Some(status), shared, task_statuses).await;
        }
        EngineEvent::Completed { task_id } => {
            refresh_task_with_fallback(
                engine,
                &task_id,
                Some(TaskStatus::Done),
                shared,
                task_statuses,
            )
            .await;
            let mut state = lock_unpoisoned(shared);
            state.push_completed(task_id);
        }
        EngineEvent::Started { task_id, label } => {
            {
                let mut state = lock_unpoisoned(shared);
                state.push_started(task_id.clone(), label);
            }
            refresh_task_with_fallback(engine, &task_id, None, shared, task_statuses).await;
        }
    }
}

async fn refresh_task_with_fallback(
    engine: &Engine,
    task_id: &str,
    fallback_status: Option<TaskStatus>,
    shared: &Arc<Mutex<SharedState>>,
    task_statuses: &mut HashMap<String, TaskStatus>,
) {
    match engine.get_task(task_id).await {
        Ok(Some(task)) => {
            upsert_task(&task, shared, task_statuses);
        }
        Ok(None) => {}
        Err(_) => {
            if let Some(status) = fallback_status {
                let (mapped_status, mapped_phase) = map_status(&status);
                let is_terminal = is_terminal_status(mapped_status);
                let prev_is_terminal = task_statuses
                    .get(task_id)
                    .is_some_and(|s| is_terminal_status(map_status(s).0));
                if prev_is_terminal && !is_terminal {
                    return;
                }
                task_statuses.insert(task_id.to_string(), status);
                let mut state = lock_unpoisoned(shared);
                let updated = state.known.get(task_id).cloned().map(|mut rec| {
                    rec.status = mapped_status;
                    rec.phase = mapped_phase.to_string();
                    if mapped_status != STATUS_RUNNING {
                        rec.bps = 0;
                    }
                    if mapped_status == STATUS_DONE {
                        rec.percent = 100;
                        rec.downloaded = rec.downloaded.max(rec.total.unwrap_or(0));
                    }
                    rec
                });
                if let Some(rec) = updated {
                    state.upsert_authoritative(rec);
                }
            }
        }
    }
}

async fn resync_all(
    engine: &Engine,
    shared: &Arc<Mutex<SharedState>>,
    task_statuses: &mut HashMap<String, TaskStatus>,
) {
    match engine.list_tasks(None).await {
        Ok(tasks) => {
            apply_task_list(&tasks, shared, task_statuses);
        }
        Err(err) => {
            push_notice(
                shared,
                format!("同步任务列表失败：{}", sanitize_error(&err)),
            );
        }
    }
}

async fn handle_action(
    engine: &Engine,
    action: Action,
    shared: &Arc<Mutex<SharedState>>,
    task_statuses: &mut HashMap<String, TaskStatus>,
) {
    match action {
        Action::Job(run) => run(engine.clone()),
        Action::Resync => resync_all(engine, shared, task_statuses).await,
        Action::Forget(id) => {
            task_statuses.remove(&id);
            let mut state = lock_unpoisoned(shared);
            state.pending.remove(&id);
            state.known.remove(&id);
            state.pending_order.retain(|v| v != &id);
        }
        Action::Add { urls, dir, paused } => {
            handle_add(engine, urls, dir, paused, shared, task_statuses).await;
        }
        Action::Control { id, next } => {
            handle_control(engine, id, next, shared, task_statuses).await;
        }
    }
}

async fn handle_add(
    engine: &Engine,
    urls: Vec<String>,
    dir: String,
    paused: bool,
    shared: &Arc<Mutex<SharedState>>,
    task_statuses: &mut HashMap<String, TaskStatus>,
) {
    let dir_str = match validate_and_prepare_dir(&dir).await {
        Ok(d) => d,
        Err(msg) => {
            push_notice(shared, msg);
            return;
        }
    };

    let mut seen_in_batch: HashSet<String> = HashSet::new();
    let mut non_empty_count: usize = 0;
    let mut created_count: usize = 0;
    let mut invalid_count: usize = 0;
    let mut dup_count: usize = 0;
    let mut failed_count: usize = 0;
    let mut last_err: Option<String> = None;
    let mut last_created: Option<String> = None;

    for raw in urls {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            continue;
        }
        non_empty_count += 1;

        if !is_valid_http_url(trimmed) {
            invalid_count += 1;
            continue;
        }

        if !seen_in_batch.insert(trimmed.to_string()) || engine.has_active_url(trimmed).await {
            dup_count += 1;
            continue;
        }

        let mut req = CreateTask::of(trimmed.to_string());
        req.dir = Some(dir_str.clone());

        let result = if paused {
            engine.create_paused_task(req).await
        } else {
            engine.create_task(req).await
        };

        match result {
            Ok(task) => {
                last_created = Some(task.id.clone());
                created_count += 1;
                upsert_task(&task, shared, task_statuses);
            }
            Err(err) => {
                failed_count += 1;
                last_err = Some(sanitize_error(&err));
            }
        }
    }

    if let Some(id) = last_created {
        lock_unpoisoned(shared).set_last_created(id);
    }

    if non_empty_count == 0 {
        push_notice(shared, "请输入至少一个 HTTP(S) 下载链接".to_string());
        return;
    }

    let mut parts: Vec<String> = Vec::new();
    if created_count > 0 {
        if paused {
            parts.push(format!("已添加 {created_count} 个暂停任务"));
        } else {
            parts.push(format!("已添加 {created_count} 个下载任务"));
        }
    }
    if dup_count > 0 {
        parts.push(format!("跳过 {dup_count} 个重复链接"));
    }
    if invalid_count > 0 {
        parts.push(format!(
            "忽略 {invalid_count} 个无效链接（仅支持 HTTP/HTTPS）"
        ));
    }
    if failed_count > 0 {
        if let Some(err) = last_err {
            parts.push(format!("{failed_count} 个任务创建失败：{err}"));
        } else {
            parts.push(format!("{failed_count} 个任务创建失败"));
        }
    }

    if !parts.is_empty() {
        push_notice(shared, parts.join("，"));
    }
}

async fn handle_control(
    engine: &Engine,
    id: String,
    next: usize,
    shared: &Arc<Mutex<SharedState>>,
    task_statuses: &mut HashMap<String, TaskStatus>,
) {
    let task = match engine.get_task(&id).await {
        Ok(Some(task)) => task,
        Ok(None) => {
            push_notice(shared, "任务不存在或已被移除".to_string());
            return;
        }
        Err(err) => {
            push_notice(
                shared,
                format!("读取任务状态失败：{}", sanitize_error(&err)),
            );
            return;
        }
    };

    match next {
        STATUS_RUNNING => match task.status {
            TaskStatus::Paused | TaskStatus::Queued => match engine.start(&id).await {
                Ok(updated) => upsert_task(&updated, shared, task_statuses),
                Err(err) => {
                    refresh_task_with_fallback(engine, &id, None, shared, task_statuses).await;
                    push_notice(shared, format!("启动任务失败：{}", sanitize_error(&err)));
                }
            },
            TaskStatus::Failed | TaskStatus::Canceled => match engine.retry(&id).await {
                Ok(updated) => upsert_task(&updated, shared, task_statuses),
                Err(err) => {
                    refresh_task_with_fallback(engine, &id, None, shared, task_statuses).await;
                    push_notice(shared, format!("重试任务失败：{}", sanitize_error(&err)));
                }
            },
            TaskStatus::Done => {
                upsert_task(&task, shared, task_statuses);
                push_notice(shared, "任务已完成".to_string());
            }
            TaskStatus::Probing
            | TaskStatus::Downloading
            | TaskStatus::WaitingRetry
            | TaskStatus::Merging
            | TaskStatus::Verifying
            | TaskStatus::Decrypting => {
                upsert_task(&task, shared, task_statuses);
                push_notice(shared, "任务已在运行中".to_string());
            }
        },
        STATUS_PAUSED => match task.status {
            TaskStatus::Queued
            | TaskStatus::Probing
            | TaskStatus::Downloading
            | TaskStatus::WaitingRetry
            | TaskStatus::Merging
            | TaskStatus::Verifying
            | TaskStatus::Decrypting => match engine.pause(&id).await {
                Ok(updated) => upsert_task(&updated, shared, task_statuses),
                Err(err) => {
                    refresh_task_with_fallback(engine, &id, None, shared, task_statuses).await;
                    push_notice(shared, format!("暂停任务失败：{}", sanitize_error(&err)));
                }
            },
            TaskStatus::Paused => {
                upsert_task(&task, shared, task_statuses);
                push_notice(shared, "任务已处于暂停状态".to_string());
            }
            TaskStatus::Done | TaskStatus::Failed | TaskStatus::Canceled => {
                upsert_task(&task, shared, task_statuses);
                push_notice(shared, "任务已结束，无法暂停".to_string());
            }
        },
        STATUS_CANCELED => match task.status {
            TaskStatus::Queued
            | TaskStatus::Probing
            | TaskStatus::Downloading
            | TaskStatus::Paused
            | TaskStatus::WaitingRetry
            | TaskStatus::Merging
            | TaskStatus::Verifying
            | TaskStatus::Decrypting => match engine.cancel(&id).await {
                Ok(updated) => upsert_task(&updated, shared, task_statuses),
                Err(err) => {
                    refresh_task_with_fallback(engine, &id, None, shared, task_statuses).await;
                    push_notice(shared, format!("取消任务失败：{}", sanitize_error(&err)));
                }
            },
            TaskStatus::Canceled => {
                upsert_task(&task, shared, task_statuses);
                push_notice(shared, "任务已取消".to_string());
            }
            TaskStatus::Done | TaskStatus::Failed => {
                upsert_task(&task, shared, task_statuses);
                push_notice(shared, "任务已结束，无法取消".to_string());
            }
        },
        _ => {
            push_notice(shared, format!("不支持的任务操作：{next}"));
        }
    }
}

async fn validate_and_prepare_dir(raw_dir: &str) -> Result<String, String> {
    let trimmed = raw_dir.trim();
    if trimmed.is_empty() {
        return Err("保存目录不能为空".to_string());
    }
    let path = PathBuf::from(trimmed);
    if !path.is_absolute() {
        return Err("保存目录必须为绝对路径".to_string());
    }
    tokio::fs::create_dir_all(&path)
        .await
        .map_err(|err| format!("无法创建保存目录：{}", io_err_zh(&err)))?;
    let meta = tokio::fs::metadata(&path)
        .await
        .map_err(|err| format!("无法访问保存目录：{}", io_err_zh(&err)))?;
    if !meta.is_dir() {
        return Err("保存目录路径不是有效文件夹".to_string());
    }
    Ok(path.to_string_lossy().into_owned())
}

fn is_valid_http_url(raw: &str) -> bool {
    match Url::parse(raw) {
        Ok(parsed) => {
            matches!(parsed.scheme(), "http" | "https")
                && parsed.host_str().is_some_and(|h| !h.is_empty())
        }
        Err(_) => false,
    }
}

fn apply_task_list(
    tasks: &[Task],
    shared: &Arc<Mutex<SharedState>>,
    task_statuses: &mut HashMap<String, TaskStatus>,
) {
    let mut state = lock_unpoisoned(shared);
    for task in tasks {
        let prev = state.known.get(&task.id);
        let prev_status = task_statuses.get(&task.id);
        let record = task_to_record(task, prev, prev_status);
        task_statuses.insert(task.id.clone(), task.status);
        state.upsert_authoritative(record);
    }
}

fn upsert_task(
    task: &Task,
    shared: &Arc<Mutex<SharedState>>,
    task_statuses: &mut HashMap<String, TaskStatus>,
) {
    let mut state = lock_unpoisoned(shared);
    let prev = state.known.get(&task.id);
    let prev_status = task_statuses.get(&task.id);
    let record = task_to_record(task, prev, prev_status);
    task_statuses.insert(task.id.clone(), task.status);
    state.upsert_authoritative(record);
}

fn task_to_record(task: &Task, prev: Option<&Record>, prev_status: Option<&TaskStatus>) -> Record {
    let (status, phase) = map_status(&task.status);
    let total = task
        .total_bytes
        .filter(|&v| v > 0)
        .or_else(|| task.file_size.filter(|&v| v > 0))
        .or(task.total_bytes)
        .or(task.file_size);
    let is_done = matches!(task.status, TaskStatus::Done);
    let preserve_progress = matches!(
        task.status,
        TaskStatus::Downloading
            | TaskStatus::Merging
            | TaskStatus::Verifying
            | TaskStatus::Decrypting
    ) && matches!(
        prev_status,
        Some(
            TaskStatus::Downloading
                | TaskStatus::Merging
                | TaskStatus::Verifying
                | TaskStatus::Decrypting
        )
    );
    let downloaded = if is_done {
        task.downloaded_bytes.max(total.unwrap_or(0))
    } else if preserve_progress {
        prev.map(|r| task.downloaded_bytes.max(r.downloaded))
            .unwrap_or(task.downloaded_bytes)
    } else {
        task.downloaded_bytes
    };
    let percent = calc_percent(downloaded, total, is_done);
    let bps = if matches!(task.status, TaskStatus::Downloading)
        && matches!(prev_status, Some(TaskStatus::Downloading))
    {
        prev.map(|r| r.bps).unwrap_or(0)
    } else {
        0
    };
    let error = task
        .error
        .as_ref()
        .map(|e| sanitize_text(&format!("{e:?}")))
        .unwrap_or_default();

    Record {
        id: task.id.clone(),
        name: derive_name(task),
        url: task.url.clone(),
        dir: task.dir.clone().unwrap_or_default(),
        percent,
        status,
        phase: phase.to_string(),
        downloaded,
        total,
        bps,
        priority: task.priority,
        queue_order: task.queue_order,
        error,
        segments: Vec::new(),
    }
}

fn map_status(status: &TaskStatus) -> (usize, &'static str) {
    match status {
        TaskStatus::Queued => (STATUS_QUEUED, "排队中"),
        TaskStatus::Probing => (STATUS_RUNNING, "探测中"),
        TaskStatus::Downloading => (STATUS_RUNNING, "下载中"),
        TaskStatus::Paused => (STATUS_PAUSED, "已暂停"),
        TaskStatus::WaitingRetry => (STATUS_RUNNING, "等待重试"),
        TaskStatus::Merging => (STATUS_RUNNING, "合并中"),
        TaskStatus::Verifying => (STATUS_RUNNING, "校验中"),
        TaskStatus::Decrypting => (STATUS_RUNNING, "解密中"),
        TaskStatus::Done => (STATUS_DONE, "已完成"),
        TaskStatus::Failed => (STATUS_FAILED, "失败"),
        TaskStatus::Canceled => (STATUS_CANCELED, "已取消"),
    }
}

fn is_terminal_status(status: usize) -> bool {
    matches!(status, STATUS_DONE | STATUS_FAILED | STATUS_CANCELED)
}

fn is_progress_eligible(status: &TaskStatus) -> bool {
    matches!(
        status,
        TaskStatus::Probing
            | TaskStatus::Downloading
            | TaskStatus::Merging
            | TaskStatus::Verifying
            | TaskStatus::Decrypting
    )
}

fn calc_percent(downloaded: u64, total: Option<u64>, is_done: bool) -> u8 {
    if is_done {
        return 100;
    }
    match total {
        Some(t) if t > 0 => {
            let pct = (u128::from(downloaded).saturating_mul(100)) / u128::from(t);
            pct.min(100) as u8
        }
        _ => 0,
    }
}

fn derive_name(task: &Task) -> String {
    if let Some(name) = task
        .filename
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        return name.to_string();
    }
    for candidate in [task.final_url.as_deref(), Some(task.url.as_str())]
        .into_iter()
        .flatten()
    {
        if let Ok(parsed) = Url::parse(candidate) {
            if let Some(seg) = parsed
                .path_segments()
                .and_then(|segs| segs.rev().find(|s| !s.is_empty()))
            {
                return seg.to_string();
            }
            if let Some(host) = parsed.host_str().filter(|h| !h.is_empty()) {
                return host.to_string();
            }
        }
    }
    task.id.clone()
}

fn push_notice(shared: &Arc<Mutex<SharedState>>, msg: String) {
    lock_unpoisoned(shared).set_notice(msg);
}

fn lock_unpoisoned<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    match mutex.lock() {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
    }
}

fn io_err_zh(err: &io::Error) -> String {
    match err.kind() {
        io::ErrorKind::PermissionDenied => "权限不足".to_string(),
        io::ErrorKind::NotFound => "路径不存在".to_string(),
        io::ErrorKind::AlreadyExists => "路径冲突".to_string(),
        io::ErrorKind::InvalidInput => "路径参数无效".to_string(),
        io::ErrorKind::TimedOut => "操作超时".to_string(),
        _ => sanitize_text(&err.to_string()),
    }
}

fn sanitize_error(err: &impl std::fmt::Display) -> String {
    sanitize_text(&err.to_string())
}

fn sanitize_text(input: &str) -> String {
    let lower = input.to_ascii_lowercase();
    if !lower.contains("http://") && !lower.contains("https://") {
        return input.to_string();
    }
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    while !rest.is_empty() {
        let rest_lower = rest.to_ascii_lowercase();
        let start = match (rest_lower.find("http://"), rest_lower.find("https://")) {
            (Some(a), Some(b)) => a.min(b),
            (Some(a), None) | (None, Some(a)) => a,
            (None, None) => {
                out.push_str(rest);
                break;
            }
        };
        let Some(prefix) = rest.get(..start) else {
            out.push_str(rest);
            break;
        };
        out.push_str(prefix);
        let Some(after) = rest.get(start..) else {
            break;
        };
        let end = after
            .char_indices()
            .find(|&(_, ch)| {
                ch.is_whitespace() || matches!(ch, '"' | '\'' | ')' | ']' | '}' | '>' | ',' | ';')
            })
            .map(|(idx, _)| idx)
            .unwrap_or(after.len());
        let token = after.get(..end).unwrap_or(after);
        out.push_str(&redact_url(token));
        rest = after.get(end..).unwrap_or("");
    }
    out
}

fn redact_url(token: &str) -> String {
    match Url::parse(token) {
        Ok(parsed) if matches!(parsed.scheme(), "http" | "https") => {
            let Some(host) = parsed.host_str().filter(|h| !h.is_empty()) else {
                return "[链接已隐藏]".to_string();
            };
            let mut clean = format!("{}://{}", parsed.scheme(), host);
            if let Some(port) = parsed.port() {
                clean.push(':');
                clean.push_str(&port.to_string());
            }
            let path = parsed.path();
            if !path.is_empty() && path != "/" {
                clean.push_str(path);
            }
            clean
        }
        _ => "[链接已隐藏]".to_string(),
    }
}
