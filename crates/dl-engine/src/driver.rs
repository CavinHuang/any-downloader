//! HTTP 直链下载驱动（DESIGN §5.3/§5.5/§5.6）。
//!
//! 核心机制（参照 MisterDownloadManager / Ghost-Downloader-3）：
//! - 同一任务的 worker 共享 HTTP/1.1 TCP 连接池（避免 HTTP/2 单连接多路复用瓶颈）；
//! - 零断连动态分段窃取（SegmentPlanner + AtomicU64 stop_at）：空闲 worker 从最大
//!   活跃段切走后半段，victim 仅原子收紧 stop_at，不中断连接即可无缝让出区间；
//! - 单写者线程 + 有界异步背压 + 强制完整性校验。

use std::collections::{HashMap, VecDeque};
use std::io::ErrorKind as IoErrorKind;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use tokio::sync::{mpsc, Notify};
use tokio_util::sync::CancellationToken;

use crate::engine::{Engine, EngineEvent};
use dl_error::{DownloadError, ErrorKind, Res};
use dl_filename::{pick_name, resolve_conflict, ConflictPolicy};
use dl_io::{Mode, Msg, SpawnParams};
use dl_journal::{self, Journal};
use dl_model::{Task, TaskStatus};
use dl_net::probe::{self, ProbeResult};
use dl_net::{
    build_client, build_pooled_worker_client, classify_status, identity_headers, map_reqwest_err,
    retry_after_secs,
};
use dl_segment::{self, Segment};
use dl_throttle::Limiter;

pub const MAX_SEGMENTS: usize = 32;
/// Planner 运行期内动态拆分分段上限（留足安全余量，严守 dl_journal::MAX_SEGMENTS = 168）。
const MAX_PLANNER_SEGMENTS: usize = 128;
/// 每段连续无进展失败上限；收到有效字节即重置为 0。
const MAX_ATTEMPTS: u32 = 8;
const STALL_TIMEOUT: Duration = Duration::from_secs(15);
const TAIL_STALL: Duration = Duration::from_secs(8);
pub(crate) const PROBE_TIMEOUT: Duration = Duration::from_secs(12);

// Time only the response headers. A healthy file transfer can last hours.
pub(crate) async fn open_response(
    req: reqwest::RequestBuilder,
) -> Result<reqwest::Response, ErrorKind> {
    tokio::time::timeout(PROBE_TIMEOUT, req.send())
        .await
        .map_err(|_| ErrorKind::NetworkConnectTimeout)?
        .map_err(|e| map_reqwest_err(&e))
}

const BACKOFF_MAX: Duration = Duration::from_secs(20);
/// 空闲窃取半段最小阈值（256 KiB，精细切分尾部剩余区间）。
const STEAL_MIN_HALF: u64 = 256 * 1024;
/// 尾部慢连接停滞抢占阈值：单个活跃段超过此时长无新增落盘字节时，由空闲连接接管剩余区间。
const STRAGGLER_STALL: Duration = Duration::from_secs(4);
/// 每连接写入聚合块上限（256 KiB，参照 MDM Writer BATCH，大幅减少异步通道与落盘调用开销）。
const WRITE_BATCH: usize = 256 * 1024;
/// 聚合块最大滞留刷新时间，保证低速连接也能及时更新进度与落盘。
const BATCH_FLUSH_EVERY: Duration = Duration::from_millis(250);
/// MDM 慢连接淘汰（shed_slow）参数。
const BEST_AFTER: Duration = Duration::from_millis(100);
const LINK_WINDOW: Duration = Duration::from_secs(1);
const SHED_GRACE: Duration = Duration::from_secs(2);
const SHED_RATIO: u64 = 4;
const SHED_LEFT: Duration = Duration::from_secs(2);
const PREEMPT_MIN: Duration = Duration::from_millis(200);
/// 无强 ETag/Last-Modified 时断点续传的重叠校验字节数（4 KiB，参照 MDM verify_overlap）。
const RESUME_OVERLAP_BYTES: u64 = 4096;

#[derive(Debug, Clone)]
pub struct DownloadOptions {
    pub dir: PathBuf,
    pub segments: usize,
    pub task_bps: Option<u64>,
    pub global_bps: Option<u64>,
    pub proxy: Option<String>,
    pub conflict: ConflictPolicy,
    pub spot_checks: usize,
    pub preserve_mtime: bool,
}

impl Default for DownloadOptions {
    fn default() -> Self {
        DownloadOptions {
            dir: PathBuf::from("."),
            segments: 8,
            task_bps: None,
            global_bps: None,
            proxy: None,
            conflict: ConflictPolicy::Rename,
            spot_checks: 2,
            preserve_mtime: true,
        }
    }
}

pub(crate) fn drive_from(e: DownloadError) -> DriveErr {
    DriveErr::Fatal(e.kind, e.message)
}

#[derive(Debug)]
pub(crate) enum DriveErr {
    Fatal(ErrorKind, String),
    Paused,
    /// 服务器内容在下载中途变化（If-Range 失配）：清掉 journal/半成品整体重下。
    Restart,
}

/// 任务运行上下文（owned，worker 线程可持有）。
#[derive(Clone)]
pub(crate) struct Ctx {
    pub engine: Engine,
    pub opts: DownloadOptions,
    pub client: reqwest::Client,
    pub(crate) http1: reqwest::Client,
    pub(crate) force_http1: Arc<AtomicBool>,
    pub limiter: Limiter,
    pub cancel: CancellationToken,
    pub task_id: String,
    pub url: String,
    /// 任务透传头（已过白名单，键小写）。
    pub task_headers: HashMap<String, String>,
    /// 完成后哈希校验（已规范化）。
    pub checksum: Option<(String, String)>,
    /// 下载后处理（视频号解密等；完成时按序执行）。
    pub postprocess: Vec<dl_model::PostProcess>,
}

impl Ctx {
    pub(crate) fn preferred(&self) -> &reqwest::Client {
        if self.force_http1.load(Ordering::Relaxed) {
            &self.http1
        } else {
            &self.client
        }
    }

    pub(crate) fn fallback(&self, url: &str, kind: &ErrorKind) -> bool {
        if matches!(
            kind,
            ErrorKind::Http {
                status: 421 | 505,
                ..
            }
        ) || (url.starts_with("https://")
            && matches!(
                kind,
                ErrorKind::NetworkConnectionReset | ErrorKind::NetworkConnectTimeout
            ))
        {
            self.force_http1.store(true, Ordering::Relaxed);
            true
        } else {
            false
        }
    }
}

/// 把任务透传头附加到请求（键小写、仅白名单，DESIGN §9）。
pub(crate) fn with_task_headers(
    req: reqwest::RequestBuilder,
    headers: &HashMap<String, String>,
) -> reqwest::RequestBuilder {
    let mut req = req;
    for (k, v) in headers {
        if dl_model::HEADER_ALLOWLIST.contains(&k.as_str()) {
            req = req.header(k, v);
        }
    }
    req
}

fn parse_task_headers(task: &dl_model::Task) -> HashMap<String, String> {
    task.headers_json
        .as_deref()
        .and_then(|s| serde_json::from_str::<HashMap<String, String>>(s).ok())
        .map(|m| {
            m.into_iter()
                .map(|(k, v)| (k.to_ascii_lowercase(), v))
                .collect()
        })
        .unwrap_or_default()
}

struct ValidatorState {
    etag: Option<String>,
    last_modified: Option<String>,
}

impl ValidatorState {
    fn if_range(&self) -> Option<String> {
        self.etag.clone().or_else(|| self.last_modified.clone())
    }
}

#[derive(Default)]
struct LinkMeter {
    since: Option<(Instant, u64)>,
    best: u64,
}

struct Shared {
    refused: AtomicBool,
    no_range_fallback: AtomicBool,
    fatal: Mutex<Option<ErrorKind>>,
    task_downloaded: AtomicU64,
    aggregate_bps: AtomicU64,
    active_workers: AtomicUsize,
    live_workers: AtomicUsize,
    workers_done: Notify,
    mirror_cursor: AtomicU64,
    bad_mirrors: Mutex<std::collections::HashSet<usize>>,
    mirror_speeds: Mutex<Vec<u64>>,
    mirror_failures: Mutex<Vec<u32>>,
    validators: Mutex<ValidatorState>,
    best_speed: AtomicU64,
    link_meter: Mutex<LinkMeter>,
    received_bytes: AtomicU64,
}

impl Shared {
    fn new(etag: Option<String>, last_modified: Option<String>) -> Self {
        Shared {
            refused: AtomicBool::new(false),
            no_range_fallback: AtomicBool::new(false),
            fatal: Mutex::new(None),
            task_downloaded: AtomicU64::new(0),
            aggregate_bps: AtomicU64::new(0),
            active_workers: AtomicUsize::new(0),
            live_workers: AtomicUsize::new(0),
            workers_done: Notify::new(),
            mirror_cursor: AtomicU64::new(0),
            bad_mirrors: Mutex::new(std::collections::HashSet::new()),
            mirror_speeds: Mutex::new(Vec::new()),
            mirror_failures: Mutex::new(Vec::new()),
            validators: Mutex::new(ValidatorState {
                etag,
                last_modified,
            }),
            best_speed: AtomicU64::new(0),
            link_meter: Mutex::new(LinkMeter::default()),
            received_bytes: AtomicU64::new(0),
        }
    }

    fn has_fatal(&self) -> bool {
        self.fatal.lock().unwrap().is_some()
    }

    fn record_fatal(&self, kind: ErrorKind) {
        let mut f = self.fatal.lock().unwrap();
        if f.is_none() {
            *f = Some(kind);
        }
    }

    fn take_fatal(&self) -> Option<ErrorKind> {
        self.fatal.lock().unwrap().take()
    }
}

struct ActiveSeg {
    // A replacement must make durable progress before it can be replaced again.
    handed_off: bool,
    start: u64,
    stop_at: Arc<AtomicU64>,
    cursor: Arc<AtomicU64>,
    flushed_cursor: Arc<AtomicU64>,
    receiving: Arc<AtomicBool>,
    preempted: Arc<AtomicBool>,
    assigned_at: Instant,
    last_progress_ms: Arc<AtomicU64>,
}

struct PlannerInner {
    pending: VecDeque<Segment>,
    active: HashMap<u64, ActiveSeg>,
    next_id: u64,
    total_segments: usize,
}

/// 零断连动态分段规划器（MDM / Ghost-Downloader-3 模式 + 尾部停滞抢占）。
struct SegmentPlanner {
    inner: Mutex<PlannerInner>,
    notify: Notify,
    started_at: Instant,
}

enum WorkItem {
    Assigned {
        id: u64,
        seg: Segment,
        stop_at: Arc<AtomicU64>,
        cursor: Arc<AtomicU64>,
        flushed_cursor: Arc<AtomicU64>,
        receiving: Arc<AtomicBool>,
        preempted: Arc<AtomicBool>,
        last_progress_ms: Arc<AtomicU64>,
        split: Option<(u64, u64)>,
    },
    Wait,
    Done,
}

impl SegmentPlanner {
    fn new(ranges: Vec<Segment>, total_segments: usize) -> Self {
        SegmentPlanner {
            inner: Mutex::new(PlannerInner {
                pending: VecDeque::from(ranges),
                active: HashMap::new(),
                next_id: 1,
                total_segments,
            }),
            notify: Notify::new(),
            started_at: Instant::now(),
        }
    }

    fn now_ms(&self) -> u64 {
        self.started_at.elapsed().as_millis() as u64
    }

    fn receiving_count(&self) -> usize {
        self.inner
            .lock()
            .unwrap()
            .active
            .values()
            .filter(|a| a.receiving.load(Ordering::Acquire))
            .count()
    }

    fn active_count(&self) -> usize {
        self.inner.lock().unwrap().active.len()
    }

    fn has_splittable(&self, min_half: u64) -> bool {
        let g = self.inner.lock().unwrap();
        if g.total_segments >= MAX_PLANNER_SEGMENTS {
            return false;
        }
        g.active.values().any(|a| {
            let end = a.stop_at.load(Ordering::Acquire);
            let pos = a.cursor.load(Ordering::Acquire);
            end.saturating_sub(pos) >= 2 * min_half
        })
    }

    fn next_work(&self, after: Option<u64>, min_half: u64, preempt_after: Duration) -> WorkItem {
        let now_ms = self.now_ms();
        let mut g = self.inner.lock().unwrap();
        // 1. 优先取与刚完成分段紧邻的待处理分段，其次 FIFO
        let pending_idx = after
            .and_then(|a| g.pending.iter().position(|s| s.start == a))
            .or_else(|| (!g.pending.is_empty()).then_some(0));
        if let Some(idx) = pending_idx {
            let seg = g.pending.remove(idx).unwrap();
            let id = g.next_id;
            g.next_id += 1;
            let stop_at = Arc::new(AtomicU64::new(seg.end));
            let cursor = Arc::new(AtomicU64::new(seg.start));
            let flushed_cursor = Arc::new(AtomicU64::new(seg.start));
            let receiving = Arc::new(AtomicBool::new(false));
            let preempted = Arc::new(AtomicBool::new(false));
            let last_progress_ms = Arc::new(AtomicU64::new(now_ms));
            g.active.insert(
                id,
                ActiveSeg {
                    handed_off: false,
                    start: seg.start,
                    stop_at: stop_at.clone(),
                    cursor: cursor.clone(),
                    flushed_cursor: flushed_cursor.clone(),
                    receiving: receiving.clone(),
                    preempted: preempted.clone(),
                    assigned_at: Instant::now(),
                    last_progress_ms: last_progress_ms.clone(),
                },
            );
            return WorkItem::Assigned {
                id,
                seg,
                stop_at,
                cursor,
                flushed_cursor,
                receiving,
                preempted,
                last_progress_ms,
                split: None,
            };
        }

        // 2. MDM 抢占规则：下一段的连接建连过久仍未收到首字节，由空闲连接接管
        if let Some(a) = after {
            let victim_id = g
                .active
                .iter()
                .find(|(_, s)| {
                    s.start == a
                        && !s.handed_off
                        && s.cursor.load(Ordering::Acquire) == s.start
                        && !s.receiving.load(Ordering::Acquire)
                        && s.assigned_at.elapsed() >= preempt_after
                        && s.stop_at.load(Ordering::Acquire) > a
                })
                .map(|(id, _)| *id);
            if let Some(vid) = victim_id {
                if let Some(old) = g.active.remove(&vid) {
                    let old_end = old.stop_at.load(Ordering::Acquire);
                    old.preempted.store(true, Ordering::Release);
                    old.stop_at.store(a, Ordering::Release);
                    let id = g.next_id;
                    g.next_id += 1;
                    let seg = Segment {
                        start: a,
                        end: old_end,
                        written: 0,
                    };
                    let stop_at = Arc::new(AtomicU64::new(old_end));
                    let cursor = Arc::new(AtomicU64::new(a));
                    let flushed_cursor = Arc::new(AtomicU64::new(a));
                    let receiving = Arc::new(AtomicBool::new(false));
                    let preempted = Arc::new(AtomicBool::new(false));
                    let last_progress_ms = Arc::new(AtomicU64::new(now_ms));
                    g.active.insert(
                        id,
                        ActiveSeg {
                            handed_off: true,
                            start: a,
                            stop_at: stop_at.clone(),
                            cursor: cursor.clone(),
                            flushed_cursor: flushed_cursor.clone(),
                            receiving: receiving.clone(),
                            preempted: preempted.clone(),
                            assigned_at: Instant::now(),
                            last_progress_ms: last_progress_ms.clone(),
                        },
                    );
                    return WorkItem::Assigned {
                        id,
                        seg,
                        stop_at,
                        cursor,
                        flushed_cursor,
                        receiving,
                        preempted,
                        last_progress_ms,
                        split: None,
                    };
                }
            }
        }

        // 3. 动态二分窃取最大剩余活跃段
        if g.total_segments < MAX_PLANNER_SEGMENTS {
            let best = g
                .active
                .iter()
                .filter_map(|(aid, a)| {
                    let end = a.stop_at.load(Ordering::Acquire);
                    let pos = a.cursor.load(Ordering::Acquire);
                    let rem = end.saturating_sub(pos);
                    (rem >= 2 * min_half).then_some((*aid, pos, end, rem))
                })
                .max_by_key(|(_, _, _, rem)| *rem);

            if let Some((victim_id, pos, old_end, rem)) = best {
                let raw_mid = pos + rem / 2;
                let aligned = (raw_mid / 4096) * 4096;
                let mid = if aligned > pos && aligned < old_end {
                    aligned
                } else {
                    raw_mid
                };
                if mid > pos && mid < old_end {
                    if let Some(victim) = g.active.get(&victim_id) {
                        victim.stop_at.store(mid, Ordering::Release);
                    }
                    g.total_segments += 1;
                    let id = g.next_id;
                    g.next_id += 1;
                    let new_seg = Segment {
                        start: mid,
                        end: old_end,
                        written: 0,
                    };
                    let stop_at = Arc::new(AtomicU64::new(old_end));
                    let cursor = Arc::new(AtomicU64::new(mid));
                    let flushed_cursor = Arc::new(AtomicU64::new(mid));
                    let receiving = Arc::new(AtomicBool::new(false));
                    let preempted = Arc::new(AtomicBool::new(false));
                    let last_progress_ms = Arc::new(AtomicU64::new(now_ms));
                    g.active.insert(
                        id,
                        ActiveSeg {
                            handed_off: false,
                            start: mid,
                            stop_at: stop_at.clone(),
                            cursor: cursor.clone(),
                            flushed_cursor: flushed_cursor.clone(),
                            receiving: receiving.clone(),
                            preempted: preempted.clone(),
                            assigned_at: Instant::now(),
                            last_progress_ms: last_progress_ms.clone(),
                        },
                    );
                    return WorkItem::Assigned {
                        id,
                        seg: new_seg,
                        stop_at,
                        cursor,
                        flushed_cursor,
                        receiving,
                        preempted,
                        last_progress_ms,
                        split: Some((old_end, mid)),
                    };
                }
            }
        }

        // 4. 尾部停滞连接抢占：剩余段 < 2 * min_half 或仅剩少数尾段卡死超过 4s 无新增落盘时，
        //    从已安全落盘的 flushed_cursor 处由空闲连接接管剩余区间
        let stall_ms = STRAGGLER_STALL.as_millis() as u64;
        let straggler = g
            .active
            .iter()
            .filter_map(|(aid, a)| {
                let end = a.stop_at.load(Ordering::Acquire);
                let fpos = a.flushed_cursor.load(Ordering::Acquire);
                let lp = a.last_progress_ms.load(Ordering::Acquire);
                let stalled = a.assigned_at.elapsed() >= STRAGGLER_STALL
                    && now_ms.saturating_sub(lp) >= stall_ms;
                let need_split = fpos > a.start;
                if stalled
                    && (!a.handed_off || need_split)
                    && fpos < end
                    && (!need_split || g.total_segments < MAX_PLANNER_SEGMENTS)
                {
                    Some((*aid, a.start, fpos, end))
                } else {
                    None
                }
            })
            .max_by_key(|(_, _, fpos, end)| end.saturating_sub(*fpos));

        if let Some((victim_id, victim_start, fpos, old_end)) = straggler {
            if let Some(old) = g.active.remove(&victim_id) {
                let split = if fpos > victim_start {
                    g.total_segments += 1;
                    Some((old_end, fpos))
                } else {
                    None
                };
                old.preempted.store(true, Ordering::Release);
                old.stop_at.store(fpos, Ordering::Release);
                let id = g.next_id;
                g.next_id += 1;
                let seg = Segment {
                    start: fpos,
                    end: old_end,
                    written: 0,
                };
                let stop_at = Arc::new(AtomicU64::new(old_end));
                let cursor = Arc::new(AtomicU64::new(fpos));
                let flushed_cursor = Arc::new(AtomicU64::new(fpos));
                let receiving = Arc::new(AtomicBool::new(false));
                let preempted = Arc::new(AtomicBool::new(false));
                let last_progress_ms = Arc::new(AtomicU64::new(now_ms));
                g.active.insert(
                    id,
                    ActiveSeg {
                        handed_off: true,
                        start: fpos,
                        stop_at: stop_at.clone(),
                        cursor: cursor.clone(),
                        flushed_cursor: flushed_cursor.clone(),
                        receiving: receiving.clone(),
                        preempted: preempted.clone(),
                        assigned_at: Instant::now(),
                        last_progress_ms: last_progress_ms.clone(),
                    },
                );
                return WorkItem::Assigned {
                    id,
                    seg,
                    stop_at,
                    cursor,
                    flushed_cursor,
                    receiving,
                    preempted,
                    last_progress_ms,
                    split,
                };
            }
        }

        if g.active.is_empty() && g.pending.is_empty() {
            WorkItem::Done
        } else {
            WorkItem::Wait
        }
    }

    fn finish_active(&self, id: u64) {
        if self.inner.lock().unwrap().active.remove(&id).is_some() {
            self.notify.notify_waiters();
        }
    }

    fn requeue_and_finish(&self, id: u64, remaining: Segment) {
        let mut g = self.inner.lock().unwrap();
        g.active.remove(&id);
        if remaining.end > remaining.start {
            g.pending.push_back(remaining);
        }
        drop(g);
        self.notify.notify_waiters();
    }

    fn notify_all(&self) {
        self.notify.notify_waiters();
    }
}

struct ActiveGuard<'a> {
    planner: &'a SegmentPlanner,
    id: u64,
    armed: bool,
}

impl<'a> ActiveGuard<'a> {
    fn new(planner: &'a SegmentPlanner, id: u64) -> Self {
        Self {
            planner,
            id,
            armed: true,
        }
    }

    fn disarm(&mut self) {
        self.armed = false;
    }
}

impl Drop for ActiveGuard<'_> {
    fn drop(&mut self) {
        if self.armed {
            self.planner.finish_active(self.id);
        }
    }
}

enum StreamOutcome {
    Done(u64),
    Preempted,
    Aborted,
    Retired,
}

pub(crate) async fn run(
    engine: &Engine,
    task_id: &str,
    opts: DownloadOptions,
    cancel: CancellationToken,
    cancel_requested: Arc<std::sync::atomic::AtomicBool>,
) -> Res<Task> {
    let task = engine.require(task_id).await?;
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
                to: "downloading".into(),
            },
            "task must be queued, paused, or crash-interrupted to start a download",
        ));
    }
    let client = build_client(opts.proxy.as_deref())?;
    let http1 = build_pooled_worker_client(opts.proxy.as_deref(), MAX_SEGMENTS)?;
    let limiter = engine.task_limiter(task_id, opts.global_bps, opts.task_bps);
    let ctx = Arc::new(Ctx {
        engine: engine.clone(),
        opts,
        client,
        http1,
        force_http1: Arc::new(AtomicBool::new(false)),
        limiter,
        cancel,
        task_id: task_id.to_string(),
        url: task.url.clone(),
        task_headers: parse_task_headers(&task),
        checksum: task
            .checksum
            .as_deref()
            .and_then(crate::checksum::parse_checksum),
        postprocess: dl_model::PostProcess::parse_list(task.postprocess_json.as_deref()),
    });

    let mirrors_raw: Vec<String> = task
        .mirrors_json
        .as_deref()
        .and_then(|j| serde_json::from_str(j).ok())
        .unwrap_or_default();

    let mut restarts: u32 = 0;
    let result = loop {
        let step = if task.kind == dl_model::TaskKind::Ytdlp {
            crate::ytdlp_task::run_ytdlp(ctx.clone(), &task)
                .await
                .map(|_| ())
        } else {
            phase(ctx.clone(), &mirrors_raw).await
        };
        match step {
            Ok(()) => break Ok(()),
            Err(e @ DriveErr::Fatal(..)) => break Err(e),
            Err(DriveErr::Paused) => break Err(DriveErr::Paused),
            Err(DriveErr::Restart) => {
                restarts += 1;
                if restarts > 2 {
                    break Err(DriveErr::Fatal(
                        ErrorKind::Internal,
                        "server content keeps changing during download".into(),
                    ));
                }
            }
        }
    };

    match result {
        Ok(()) => engine.require(task_id).await,
        Err(DriveErr::Paused) => {
            let cur = engine.require(task_id).await?;
            let is_cancel = cancel_requested.load(Ordering::Relaxed);
            if matches!(cur.status, TaskStatus::Probing | TaskStatus::Downloading) {
                if is_cancel {
                    engine.transition(task_id, TaskStatus::Canceled, None).await
                } else {
                    engine.transition(task_id, TaskStatus::Paused, None).await
                }
            } else if cur.status == TaskStatus::Paused && is_cancel {
                engine.transition(task_id, TaskStatus::Canceled, None).await
            } else {
                Ok(cur)
            }
        }
        Err(DriveErr::Fatal(kind, msg)) => {
            let cur = engine.require(task_id).await?;
            if !matches!(cur.status, TaskStatus::Failed | TaskStatus::Done) {
                engine
                    .transition(task_id, TaskStatus::Failed, Some(kind.clone()))
                    .await?;
            }
            Err(DownloadError::new(kind, msg))
        }
        Err(DriveErr::Restart) => unreachable!("restart loop handles Restart"),
    }
}

async fn phase(ctx: Arc<Ctx>, mirrors_raw: &[String]) -> Result<(), DriveErr> {
    let task = ctx.engine.require(&ctx.task_id).await.map_err(drive_from)?;
    match task.status {
        TaskStatus::Queued | TaskStatus::WaitingRetry | TaskStatus::Paused => {
            ctx.engine
                .transition(&ctx.task_id, TaskStatus::Probing, None)
                .await
                .map_err(drive_from)?;
        }
        TaskStatus::Downloading => {}
        s => {
            return Err(DriveErr::Fatal(
                ErrorKind::InvalidTransition {
                    from: s.as_str().into(),
                    to: "downloading".into(),
                },
                format!("cannot download from state {}", s.as_str()),
            ))
        }
    }

    if task.kind == dl_model::TaskKind::Hls {
        return crate::hls::phase(ctx).await;
    }
    if task.kind == dl_model::TaskKind::Dash {
        return crate::dash::phase(ctx).await;
    }

    // Start each backup once. Keep completed probes for failover and striping.
    let mut mirror_set = tokio::task::JoinSet::new();
    for (i, m) in mirrors_raw.iter().take(8).enumerate() {
        if m == &task.url || mirrors_raw[..i].contains(m) {
            continue;
        }
        let client = ctx.client.clone();
        let url = m.clone();
        let headers = ctx.task_headers.clone();
        mirror_set.spawn(async move {
            tokio::time::timeout(
                Duration::from_secs(8),
                probe::probe(&client, &url, &headers),
            )
            .await
            .ok()?
            .ok()
        });
    }

    let primary_probe = tokio::select! {
        _ = tokio::time::sleep(PROBE_TIMEOUT) => {
            tracing::warn!(task = %ctx.task_id, "download probe timed out");
            Err(DownloadError::new(ErrorKind::NetworkConnectTimeout, "download probe timed out"))
        },
        _ = ctx.cancel.cancelled() => return Err(DriveErr::Paused),
        result = async {
            let preferred = ctx.preferred();
            let result = probe::probe(preferred, &task.url, &ctx.task_headers).await;
            if let Err(err) = &result {
                if std::ptr::eq(preferred, &ctx.client) && ctx.fallback(&task.url, &err.kind) {
                    return probe::probe(&ctx.http1, &task.url, &ctx.task_headers).await;
                }
            }
            result
        } => result,
    };

    let (probe, used_fallback_mirror) = match primary_probe {
        Ok(p) => (p, false),
        Err(primary_err) => {
            if mirrors_raw.is_empty() {
                return Err(drive_from(primary_err));
            }
            let mut picked: Option<ProbeResult> = None;
            loop {
                let next = tokio::select! {
                    _ = ctx.cancel.cancelled() => return Err(DriveErr::Paused),
                    res = mirror_set.join_next() => res,
                };
                let Some(res) = next else {
                    break;
                };
                if let Ok(Some(mp)) = res {
                    tracing::warn!(
                        task = %ctx.task_id,
                        fallback = %mp.final_url,
                        error = %primary_err,
                        "primary probe failed; failing over to mirror"
                    );
                    picked = Some(mp);
                    break;
                }
            }
            match picked {
                Some(p) => (p, true),
                None => return Err(drive_from(primary_err)),
            }
        }
    };

    if probe
        .mime
        .as_deref()
        .is_some_and(|m| m.eq_ignore_ascii_case("application/dash+xml"))
    {
        ctx.engine
            .set_kind(&ctx.task_id, dl_model::TaskKind::Dash)
            .await
            .map_err(drive_from)?;
        return crate::dash::phase(ctx).await;
    }

    // 合并中转页穿透带出的 Referer / Cookie（任务显式头优先）
    let mut run_headers = ctx.task_headers.clone();
    for (k, v) in &probe.extra_headers {
        run_headers.entry(k.clone()).or_insert_with(|| v.clone());
    }
    let ctx = if run_headers.len() != ctx.task_headers.len() {
        let mut next = (*ctx).clone();
        next.task_headers = run_headers;
        Arc::new(next)
    } else {
        ctx
    };

    // Limit extra startup latency once a usable source is available.
    let mut mirrors = Vec::new();
    let grace = Duration::from_millis(probe.ttfb_ms.clamp(350, 1000));
    let deadline = tokio::time::sleep(grace);
    tokio::pin!(deadline);
    while probe.segmented && !mirror_set.is_empty() {
        let next = tokio::select! {
            _ = ctx.cancel.cancelled() => return Err(DriveErr::Paused),
            _ = &mut deadline => break,
            res = mirror_set.join_next() => res,
        };
        if let Some(Ok(Some(mp))) = next {
            if mp.segmented
                && mp.total_bytes == probe.total_bytes
                && mp.final_url != probe.final_url
                && !mirrors.contains(&mp.final_url)
            {
                mirrors.push(mp.final_url);
            }
        }
    }
    drop(mirror_set);
    if !mirrors.is_empty() || used_fallback_mirror {
        tracing::info!(
            count = mirrors.len() + 1,
            failover = used_fallback_mirror,
            "mirrors enabled"
        );
    }
    // 主源使用探测解析后的 final_url（避免每个分段重新走重定向链/中转页）
    mirrors.insert(0, probe.final_url.clone());

    if ctx.cancel.is_cancelled() {
        return Err(DriveErr::Paused);
    }
    ctx.engine
        .record_probe(
            &ctx.task_id,
            probe.total_bytes,
            probe.etag.clone(),
            probe.last_modified.clone(),
            probe.mime.clone(),
            Some(probe.final_url.clone()),
        )
        .await
        .map_err(drive_from)?;

    let paths = target_paths(&ctx, &task, &probe)?;
    ctx.engine
        .record_output(&ctx.task_id, &paths.dir, &paths.name, None)
        .await
        .map_err(drive_from)?;
    let total = probe.total_bytes;

    let cur = ctx.engine.require(&ctx.task_id).await.map_err(drive_from)?;
    if matches!(cur.status, TaskStatus::Probing | TaskStatus::Paused) {
        ctx.engine
            .transition(&ctx.task_id, TaskStatus::Downloading, None)
            .await
            .map_err(drive_from)?;
    }

    let segmented = probe.segmented && probe.total_bytes.is_some();
    let mut prep = if segmented {
        prepare_segmented(&ctx, &probe, &paths)?
    } else {
        Journal::remove(&paths.journal);
        let _ = std::fs::remove_file(&paths.part);
        PreparedSegments {
            mode: Mode::Sequential,
            segments: vec![Segment {
                start: 0,
                end: u64::MAX,
                written: 0,
            }],
            journal: None,
            resumed: false,
            needs_overlap: false,
        }
    };
    if segmented && prep.resumed && prep.needs_overlap {
        let matches = tokio::select! {
            _ = ctx.cancel.cancelled() => return Err(DriveErr::Paused),
            _ = tokio::time::sleep(PROBE_TIMEOUT) => {
                return Err(DriveErr::Fatal(ErrorKind::NetworkConnectTimeout, "resume check timed out".into()));
            }
            result = verify_resume_overlap(&ctx, &paths.part, &probe.final_url, &prep.segments) => result,
        };
        if !matches {
            tracing::warn!(
                task = %ctx.task_id,
                "resume overlap bytes mismatch; restarting fresh"
            );
            cleanup_partial(&paths);
            prep = prepare_segmented(&ctx, &probe, &paths)?;
        }
    }

    // 磁盘空间预检：续传时 `.dlpart` 已占空间不重复索取全量，仅校验首次新建/未分配任务所需空间
    if !prep.resumed {
        if let Some(need) = total {
            check_disk_space(&paths.dir, need).await?;
        }
    }

    let shared = Arc::new(Shared::new(probe.etag.clone(), probe.last_modified.clone()));
    let outcome = if segmented {
        download_segmented(
            ctx.clone(),
            shared.clone(),
            prep.mode,
            prep.segments,
            prep.journal,
            &paths,
            mirrors.clone(),
            &probe,
        )
        .await?
    } else {
        download_sequential(ctx.clone(), shared, &paths, &probe.final_url, total).await?
    };

    match outcome {
        PhaseOutcome::Completed(final_segs) => {
            finish_completed(
                &ctx,
                &paths,
                &final_segs,
                &probe.final_url,
                total,
                segmented,
                probe.server_checksum.as_ref(),
            )
            .await
        }
        PhaseOutcome::Fatal(kind, msg) => Err(DriveErr::Fatal(kind, msg)),
        PhaseOutcome::Paused => Err(DriveErr::Paused),
        PhaseOutcome::FallbackSequential => {
            cleanup_partial(&paths);
            let outcome = download_sequential(
                ctx.clone(),
                Arc::new(Shared::new(probe.etag.clone(), probe.last_modified.clone())),
                &paths,
                &probe.final_url,
                total,
            )
            .await?;
            match outcome {
                PhaseOutcome::Completed(final_segs) => {
                    finish_completed(
                        &ctx,
                        &paths,
                        &final_segs,
                        &probe.final_url,
                        total,
                        false,
                        probe.server_checksum.as_ref(),
                    )
                    .await
                }
                PhaseOutcome::Paused => Err(DriveErr::Paused),
                PhaseOutcome::Fatal(kind, msg) => Err(DriveErr::Fatal(kind, msg)),
                _ => Err(DriveErr::Fatal(
                    ErrorKind::Internal,
                    "unexpected phase outcome in fallback".into(),
                )),
            }
        }
    }
}

async fn finish_completed(
    ctx: &Ctx,
    paths: &TargetPaths,
    final_segs: &[Segment],
    final_url: &str,
    total: Option<u64>,
    segmented: bool,
    server_checksum: Option<&(String, String)>,
) -> Result<(), DriveErr> {
    ctx.engine
        .transition(&ctx.task_id, TaskStatus::Verifying, None)
        .await
        .map_err(drive_from)?;
    verify(ctx, paths, final_segs, final_url, total, segmented).await?;
    if !ctx.postprocess.is_empty() {
        ctx.engine
            .transition(&ctx.task_id, TaskStatus::Decrypting, None)
            .await
            .map_err(drive_from)?;
        crate::postprocess::apply_all(&paths.part, &ctx.postprocess)
            .map_err(|e| DriveErr::Fatal(e.kind, e.message))?;
        ctx.engine
            .transition(&ctx.task_id, TaskStatus::Verifying, None)
            .await
            .map_err(drive_from)?;
    }
    let effective_checksum = ctx.checksum.clone().or_else(|| server_checksum.cloned());
    if let Some((algo, expect)) = effective_checksum {
        let part_path = paths.part.clone();
        let algo_c = algo.clone();
        let ok = tokio::task::spawn_blocking(move || {
            crate::checksum::verify_file(&part_path, &algo_c, &expect)
        })
        .await
        .map_err(|e| DriveErr::Fatal(ErrorKind::Internal, format!("checksum task: {e}")))?
        .map_err(|e| DriveErr::Fatal(e.kind, e.message))?;
        if !ok {
            return Err(DriveErr::Fatal(
                ErrorKind::ChecksumMismatch,
                format!("checksum {algo} mismatch"),
            ));
        }
    }
    finalize(ctx, paths).await?;
    ctx.engine
        .transition(&ctx.task_id, TaskStatus::Done, None)
        .await
        .map_err(drive_from)?;
    Ok(())
}

pub(crate) struct TargetPaths {
    pub(crate) dir: PathBuf,
    pub(crate) name: String,
    pub(crate) part: PathBuf,
    pub(crate) journal: PathBuf,
}

fn target_paths(
    ctx: &Ctx,
    task: &dl_model::Task,
    probe: &ProbeResult,
) -> Result<TargetPaths, DriveErr> {
    let dir = PathBuf::from(
        task.dir
            .clone()
            .unwrap_or_else(|| ctx.opts.dir.display().to_string()),
    );
    std::fs::create_dir_all(&dir).map_err(|e| {
        DriveErr::Fatal(
            ErrorKind::FileAccessDenied,
            format!("create download dir {}: {e}", dir.display()),
        )
    })?;
    let url_path = url::Url::parse(&probe.final_url)
        .or_else(|_| url::Url::parse(&task.url))
        .map(|u| u.path().to_string())
        .unwrap_or_default();
    let name = pick_name(
        task.filename.as_deref(),
        probe.filename.as_deref(),
        &url_path,
        probe.mime.as_deref(),
    );
    let journal_dir = ctx.engine.journal_dir();
    std::fs::create_dir_all(&journal_dir).map_err(|e| {
        DriveErr::Fatal(
            ErrorKind::FileAccessDenied,
            format!("create journal dir: {e}"),
        )
    })?;
    let part = dir.join(format!("{name}.dlpart"));
    Ok(TargetPaths {
        journal: journal_dir.join(format!("{}.dlctrl", ctx.task_id)),
        name,
        part,
        dir,
    })
}

struct PreparedSegments {
    mode: Mode,
    segments: Vec<Segment>,
    journal: Option<Journal>,
    resumed: bool,
    needs_overlap: bool,
}

fn prepare_segmented(
    ctx: &Ctx,
    probe: &ProbeResult,
    paths: &TargetPaths,
) -> Result<PreparedSegments, DriveErr> {
    let total = probe.total_bytes.unwrap_or(0);
    let vh = dl_journal::validator_hash(probe.etag.as_deref(), probe.last_modified.as_deref());
    let has_validator = probe.etag.is_some() || probe.last_modified.is_some();
    let (j, recovered) = Journal::open(&paths.journal)
        .map_err(|e| DriveErr::Fatal(classify_io(&e), format!("open journal: {e}")))?;

    let (usable, validator_changed) = match &recovered {
        Some(d) => {
            let base_ok = (has_validator || total > 0)
                && d.total_len == total
                && paths.part.exists()
                && journal_entries_sane(&d.entries, total);
            let vchanged = d.validator_hash != vh;
            (base_ok, vchanged)
        }
        None => (false, false),
    };

    match usable.then(|| recovered.clone().unwrap()) {
        Some(d) => Ok(PreparedSegments {
            mode: Mode::Segmented {
                total,
                validator_hash: vh,
            },
            segments: d
                .entries
                .into_iter()
                .map(|e| Segment {
                    start: e.start,
                    end: e.end,
                    written: e.written,
                })
                .collect(),
            journal: Some(j),
            resumed: true,
            needs_overlap: !has_validator || validator_changed,
        }),
        None => {
            Journal::remove(&paths.journal);
            let _ = std::fs::remove_file(&paths.part);
            let (j, _) = Journal::open(&paths.journal)
                .map_err(|e| DriveErr::Fatal(classify_io(&e), format!("open journal: {e}")))?;
            let planned = dl_segment::plan(total, ctx.opts.segments.min(MAX_SEGMENTS));
            Ok(PreparedSegments {
                mode: Mode::Segmented {
                    total,
                    validator_hash: vh,
                },
                segments: planned,
                journal: Some(j),
                resumed: false,
                needs_overlap: false,
            })
        }
    }
}

fn journal_entries_sane(entries: &[dl_journal::Entry], total: u64) -> bool {
    let mut segs: Vec<Segment> = entries
        .iter()
        .map(|e| Segment {
            start: e.start,
            end: e.end,
            written: e.written,
        })
        .collect();
    segs.sort_by_key(|s| s.start);
    let mut cursor = 0u64;
    for s in &segs {
        if s.start != cursor || s.end > total || s.written > s.len() {
            return false;
        }
        cursor = s.end;
    }
    cursor == total
}

enum PhaseOutcome {
    Completed(Vec<Segment>),
    Fatal(ErrorKind, String),
    Paused,
    FallbackSequential,
}

struct WorkerCountGuard(Arc<Shared>);

impl Drop for WorkerCountGuard {
    fn drop(&mut self) {
        if self.0.live_workers.fetch_sub(1, Ordering::AcqRel) == 1 {
            self.0.workers_done.notify_waiters();
        }
    }
}

async fn wait_all_workers_done(shared: &Shared) {
    loop {
        let done = shared.workers_done.notified();
        if shared.live_workers.load(Ordering::Acquire) == 0 {
            return;
        }
        done.await;
    }
}

// Require at least one third of the proportional throughput gain.
fn worthwhile_gain(before: usize, old_rate: f64, live: usize, rate: f64) -> bool {
    live > before && rate > old_rate * (1.0 + (live - before) as f64 / (3.0 * before as f64))
}

fn expansion(live: usize, left: u64, rate: f64, settle: Duration) -> usize {
    // Avoid extra handshakes when the current connections can finish sooner.
    if left as f64 <= rate * (settle.as_secs_f64() + 0.5) {
        return 0;
    }
    let capacity = (left / STEAL_MIN_HALF).min(MAX_SEGMENTS as u64) as usize;
    capacity.saturating_sub(live).min(live.div_ceil(2))
}

#[allow(clippy::too_many_arguments)]
async fn download_segmented(
    ctx: Arc<Ctx>,
    shared: Arc<Shared>,
    mode: Mode,
    initial_segs: Vec<Segment>,
    journal: Option<Journal>,
    paths: &TargetPaths,
    mirrors: Vec<String>,
    primary: &ProbeResult,
) -> Result<PhaseOutcome, DriveErr> {
    let total_seg_count = initial_segs.len();
    let (writer, all_rx) = dl_io::spawn(SpawnParams {
        path: paths.part.clone(),
        mode,
        segments: initial_segs.clone(),
        journal,
    })
    .await
    .map_err(|e| DriveErr::Fatal(classify_io(&e), format!("open part file: {e}")))?;

    {
        let ectx = ctx.clone();
        let eshared = shared.clone();
        let progress = writer.progress();
        let etotal = primary.total_bytes;
        let resumed = initial_segs.iter().map(|s| s.written).sum();
        tokio::spawn(emit_progress(ectx, eshared, progress, etotal, resumed));
    }

    let ranges: Vec<Segment> = initial_segs
        .iter()
        .filter(|s| !s.done())
        .map(|s| Segment {
            start: s.cursor(),
            end: s.end,
            written: 0,
        })
        .collect();
    let remaining: u64 = ranges.iter().map(Segment::remaining).sum();
    let planner = Arc::new(SegmentPlanner::new(ranges, total_seg_count));
    let host = url::Url::parse(&primary.final_url)
        .ok()
        .and_then(|u| u.host_str().map(str::to_ascii_lowercase))
        .unwrap_or_default();
    let learned_cap = ctx.engine.host_limits().cap(&host);
    let mut worker_count = ctx.opts.segments.clamp(1, MAX_SEGMENTS);
    if let Some(cap) = learned_cap {
        worker_count = worker_count.min(cap.max(1));
    }
    // Respect explicit single-stream mode and avoid learning from mixed mirrors.
    let adaptive = worker_count > 1
        && worker_count < MAX_SEGMENTS
        && remaining >= 8 * 1024 * 1024
        && learned_cap.is_none()
        && !ctx.limiter.is_limited()
        && ctx
            .engine
            .get_setting("auto_speed_up")
            .await
            .ok()
            .flatten()
            .as_deref()
            != Some("off");
    if adaptive && mirrors.len() == 1 {
        worker_count = ctx
            .engine
            .host_limits()
            .warm_start(&host, worker_count)
            .min(MAX_SEGMENTS)
            .min((remaining / STEAL_MIN_HALF) as usize);
    }
    shared.active_workers.store(worker_count, Ordering::Relaxed);
    shared.live_workers.store(worker_count, Ordering::Release);

    // Reuse the probe connection for a bounded number of H2 streams. Keep
    // independent TCP lanes for servers that cap bandwidth per connection.
    let h2_lanes = if primary.http2 && mirrors.len() == 1 {
        worker_count.div_ceil(2).min(4)
    } else {
        0
    };
    tracing::debug!(worker_count, h2_lanes, "range transport schedule");
    let preempt_after = PREEMPT_MIN.max(Duration::from_millis(primary.ttfb_ms.saturating_mul(2)));
    let primary_total = primary.total_bytes;

    for lane in 0..worker_count {
        tokio::spawn(worker_main(
            ctx.clone(),
            lane < h2_lanes,
            shared.clone(),
            planner.clone(),
            writer.tx(),
            mirrors.clone(),
            preempt_after,
            primary_total,
        ));
    }

    let sup_cancel = ctx.cancel.child_token();
    if adaptive && worker_count < MAX_SEGMENTS {
        let s_ctx = ctx.clone();
        let s_shared = shared.clone();
        let s_planner = planner.clone();
        let s_wtx = writer.tx();
        let s_mirrors = mirrors.clone();
        let s_host = host.clone();
        let s_cancel = sup_cancel.clone();
        tokio::spawn(async move {
            let mut last_bytes = 0;
            let mut last_sample = Instant::now();
            let mut baseline = None;
            let mut misses = 0;
            let mut settling = true;
            let settle = preempt_after.min(Duration::from_millis(750));
            let sample = if settle <= Duration::from_millis(250) {
                Duration::from_millis(150)
            } else {
                Duration::from_millis(300)
            };
            loop {
                let delay = if settling { settle } else { sample };
                tokio::select! {
                    biased;
                    _ = s_cancel.cancelled() => break,
                    _ = tokio::time::sleep(delay) => {}
                }
                if s_shared.has_fatal()
                    || s_shared.no_range_fallback.load(Ordering::Relaxed)
                    || s_shared.refused.load(Ordering::Relaxed)
                    || s_ctx.limiter.is_limited()
                    || s_ctx.engine.host_limits().cap(&s_host).is_some()
                {
                    break;
                }
                let bytes = s_shared.received_bytes.load(Ordering::Relaxed);
                let elapsed = last_sample.elapsed().as_secs_f64();
                let delta = bytes.saturating_sub(last_bytes);
                let live = s_shared.live_workers.load(Ordering::Acquire);
                if live == 0 {
                    break;
                }
                // Only fast, fully active lanes can use a half-length sample.
                // Accumulate slower / uneven transfers over the full window.
                let receiving = s_planner.receiving_count();
                if !settling
                    && elapsed < 0.3
                    && (receiving < live || delta < live as u64 * 128 * 1024)
                {
                    continue;
                }
                let rate = delta as f64 / elapsed;
                last_sample = Instant::now();
                last_bytes = bytes;
                // Do not mistake connection setup or a stalled server for spare capacity.
                if settling || rate == 0.0 || receiving * 4 < live * 3 {
                    settling = false;
                    continue;
                }
                if let Some((before, prev_rate)) = baseline {
                    if !worthwhile_gain(before, prev_rate, live, rate) {
                        misses += 1;
                        if misses >= 2 {
                            break;
                        }
                        continue;
                    }
                    if s_mirrors.len() == 1 {
                        s_ctx.engine.host_limits().remember_gain(&s_host, live);
                    }
                }
                let left = remaining.saturating_sub(bytes);
                let add = expansion(live, left, rate, settle);
                if add == 0 || !s_planner.has_splittable(STEAL_MIN_HALF) {
                    break;
                }
                baseline = Some((live, rate));
                misses = 0;
                settling = true;
                s_shared.live_workers.fetch_add(add, Ordering::AcqRel);
                s_shared.active_workers.fetch_add(add, Ordering::Relaxed);
                for _ in 0..add {
                    tokio::spawn(worker_main(
                        s_ctx.clone(),
                        false,
                        s_shared.clone(),
                        s_planner.clone(),
                        s_wtx.clone(),
                        s_mirrors.clone(),
                        preempt_after,
                        primary_total,
                    ));
                }
                tracing::debug!(added = add, "auto speed-up spawned extra workers");
            }
        });
    }

    let mut all_rx = all_rx;
    let all_result = tokio::select! {
        biased;
        r = &mut all_rx => Some(r),
        _ = wait_all_workers_done(&shared) => None,
    };
    sup_cancel.cancel();

    if let Some(kind) = shared.take_fatal() {
        if let Ok(segs) = writer.finish().await {
            let saved = segs.iter().map(|seg| seg.written).sum();
            let _ = ctx.engine.record_downloaded(&ctx.task_id, saved).await;
        }
        return Ok(PhaseOutcome::Fatal(kind, "worker failure".into()));
    }
    if ctx.cancel.is_cancelled() {
        let _ = writer.send(Msg::Flush).await;
        let _ = writer.finish().await;
        return Ok(PhaseOutcome::Paused);
    }
    if shared.no_range_fallback.load(Ordering::Relaxed) {
        let _ = writer.finish().await;
        return Ok(PhaseOutcome::FallbackSequential);
    }
    // Finish is ordered behind every queued write. A busy disk may need much
    // longer than 500 ms; only the final writer snapshot proves full coverage.
    if let Some(Ok(Err(e))) = all_result {
        return Err(DriveErr::Fatal(
            classify_io(&e),
            format!("write failure: {e}"),
        ));
    }
    let result = writer.finish().await;
    if all_result.is_none() {
        if let Ok(Err(e)) = all_rx.await {
            return Err(DriveErr::Fatal(
                classify_io(&e),
                format!("write failure: {e}"),
            ));
        }
    }
    let segs =
        result.map_err(|e| DriveErr::Fatal(classify_io(&e), format!("finalize write: {e}")))?;
    if let Some(total) = primary_total {
        if !dl_segment::full_coverage(&segs, total) {
            let missing: u64 = segs.iter().map(Segment::remaining).sum();
            tracing::warn!(task = %ctx.task_id, missing, "incomplete range transfer; checkpoint saved for retry");
            return Err(DriveErr::Fatal(
                ErrorKind::NetworkConnectionReset,
                format!("range transfer ended with {missing} bytes missing"),
            ));
        }
    }
    Ok(PhaseOutcome::Completed(segs))
}

async fn emit_progress(
    ctx: Arc<Ctx>,
    shared: Arc<Shared>,
    mut progress: tokio::sync::watch::Receiver<dl_io::WriterProgress>,
    total: Option<u64>,
    mut last: u64,
) {
    let mut last_t = Instant::now();
    let mut bps = 0f64;
    let mut last_persisted = Instant::now();
    loop {
        if progress.changed().await.is_err() {
            break;
        }
        let snap = progress.borrow_and_update().clone();
        let now = snap.downloaded;
        let dt = last_t.elapsed().as_secs_f64();
        if dt >= 0.1 {
            let inst = (now.saturating_sub(last)) as f64 / dt;
            bps = if bps == 0.0 {
                inst
            } else {
                bps * 0.7 + inst * 0.3
            };
            last = now;
            last_t = Instant::now();
            shared.task_downloaded.store(now, Ordering::Relaxed);
            shared.aggregate_bps.store(bps as u64, Ordering::Relaxed);
            let segments = if snap.segs.is_empty() {
                None
            } else {
                Some(snap.segs.clone())
            };
            ctx.engine.emit(EngineEvent::Progress {
                task_id: ctx.task_id.clone(),
                downloaded: now,
                total,
                bps: bps as u64,
                segments,
            });
            if last_persisted.elapsed() >= Duration::from_secs(2) {
                let _ = ctx.engine.record_downloaded(&ctx.task_id, now).await;
                last_persisted = Instant::now();
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
async fn worker_main(
    ctx: Arc<Ctx>,
    prefer_h2: bool,
    shared: Arc<Shared>,
    planner: Arc<SegmentPlanner>,
    wtx: mpsc::Sender<Msg>,
    mirrors: Vec<String>,
    preempt_after: Duration,
    primary_total: Option<u64>,
) {
    let _live_guard = WorkerCountGuard(shared.clone());
    let mut after: Option<u64> = None;
    loop {
        if ctx.cancel.is_cancelled()
            || shared.no_range_fallback.load(Ordering::Relaxed)
            || shared.has_fatal()
        {
            break;
        }
        match planner.next_work(after.take(), STEAL_MIN_HALF, preempt_after) {
            WorkItem::Done => break,
            WorkItem::Wait => {
                tokio::select! {
                    _ = ctx.cancel.cancelled() => break,
                    _ = planner.notify.notified() => {},
                    _ = tokio::time::sleep(Duration::from_millis(150)) => {},
                }
            }
            WorkItem::Assigned {
                id,
                seg,
                stop_at,
                cursor,
                flushed_cursor,
                receiving,
                preempted,
                last_progress_ms,
                split,
            } => {
                let mut guard = ActiveGuard::new(&planner, id);
                if let Some((old_end, split_at)) = split {
                    if wtx.send(Msg::SplitAt { old_end, split_at }).await.is_err() {
                        shared.record_fatal(ErrorKind::Internal);
                        planner.notify_all();
                        break;
                    }
                    tracing::debug!(old_end, split_at, "dynamic segment steal");
                }

                let midx = pick_mirror(&shared, &mirrors);
                match stream_range(
                    &ctx,
                    prefer_h2,
                    &shared,
                    &planner,
                    &mut guard,
                    &wtx,
                    seg,
                    stop_at,
                    cursor,
                    flushed_cursor,
                    receiving,
                    preempted,
                    last_progress_ms,
                    &mirrors,
                    midx,
                    primary_total,
                )
                .await
                {
                    Ok(StreamOutcome::Done(end)) => {
                        after = Some(end);
                        drop(guard);
                    }
                    Ok(StreamOutcome::Preempted) => {
                        drop(guard);
                    }
                    Ok(StreamOutcome::Retired) => {
                        drop(guard);
                        break;
                    }
                    Ok(StreamOutcome::Aborted) => {
                        drop(guard);
                    }
                    Err(kind) => {
                        drop(guard);
                        shared.record_fatal(kind);
                        planner.notify_all();
                        break;
                    }
                }
            }
        }
    }
    shared.active_workers.fetch_sub(1, Ordering::Relaxed);
}

struct Pace {
    started: Instant,
    received: u64,
}

impl Pace {
    fn new() -> Self {
        Self {
            started: Instant::now(),
            received: 0,
        }
    }

    fn elapsed(&self) -> Duration {
        self.started.elapsed()
    }

    fn speed(&self) -> u64 {
        rate_bps(self.received, self.elapsed())
    }
}

fn rate_bps(bytes: u64, d: Duration) -> u64 {
    let secs = d.as_secs_f64();
    if secs > 0.0 {
        (bytes as f64 / secs) as u64
    } else {
        u64::MAX
    }
}

fn note_best(shared: &Shared, pace: &Pace) {
    let elapsed = pace.elapsed();
    if pace.received >= 256 * 1024 && elapsed >= BEST_AFTER {
        shared
            .best_speed
            .fetch_max(rate_bps(pace.received, elapsed), Ordering::Relaxed);
    }
    note_link(shared);
}

fn note_link(shared: &Shared) {
    let now = Instant::now();
    let total = shared.received_bytes.load(Ordering::Relaxed);
    let mut m = shared.link_meter.lock().unwrap();
    let Some((since, then)) = m.since else {
        m.since = Some((now, total));
        return;
    };
    let took = now.saturating_duration_since(since);
    if took < LINK_WINDOW {
        return;
    }
    m.best = m.best.max(rate_bps(total.saturating_sub(then), took));
    m.since = Some((now, total));
}

fn shed_bar(one: u64, link: u64, receiving: usize) -> u64 {
    if link == 0 {
        return one;
    }
    one.min(link.max(one) / receiving.max(1) as u64)
}

fn too_slow(speed: u64, on_net: Duration, best: u64, left: u64) -> bool {
    if on_net < SHED_GRACE || best == 0 {
        return false;
    }
    speed.saturating_mul(SHED_RATIO) < best
        && (left as f64 / speed.max(1) as f64) > SHED_LEFT.as_secs_f64()
}

async fn flush_batch(
    batch_buf: &mut Vec<u8>,
    batch_start: &mut u64,
    batch_opened: &mut Instant,
    wtx: &mpsc::Sender<Msg>,
) -> Result<(), ErrorKind> {
    if batch_buf.is_empty() {
        return Ok(());
    }
    let next_start = *batch_start + batch_buf.len() as u64;
    let data = std::mem::replace(batch_buf, Vec::with_capacity(WRITE_BATCH));
    if wtx
        .send(Msg::Chunk {
            offset: *batch_start,
            data,
        })
        .await
        .is_err()
    {
        return Err(ErrorKind::Internal);
    }
    *batch_start = next_start;
    *batch_opened = Instant::now();
    Ok(())
}

fn record_mirror_speed(shared: &Shared, midx: usize, bps: u64) {
    if bps == 0 {
        return;
    }
    let mut speeds = shared.mirror_speeds.lock().unwrap();
    if speeds.len() <= midx {
        speeds.resize(midx + 1, 0);
    }
    let cur = speeds[midx];
    speeds[midx] = if cur == 0 {
        bps
    } else {
        (cur * 6 + bps * 4) / 10
    };
}

fn record_mirror_failure(shared: &Shared, midx: usize) {
    let mut fails = shared.mirror_failures.lock().unwrap();
    if fails.len() <= midx {
        fails.resize(midx + 1, 0);
    }
    fails[midx] = fails[midx].saturating_add(1);
}

fn pick_mirror(shared: &Shared, mirrors: &[String]) -> usize {
    pick_mirror_excluding(shared, mirrors, None)
}

fn pick_mirror_excluding(shared: &Shared, mirrors: &[String], exclude: Option<usize>) -> usize {
    if mirrors.len() <= 1 {
        return 0;
    }
    let bad = shared.bad_mirrors.lock().unwrap();
    let mut speeds = shared.mirror_speeds.lock().unwrap();
    if speeds.len() < mirrors.len() {
        speeds.resize(mirrors.len(), 0);
    }
    let mut fails = shared.mirror_failures.lock().unwrap();
    if fails.len() < mirrors.len() {
        fails.resize(mirrors.len(), 0);
    }

    // 1. 优先轮询未探测速度且未标记坏源的镜像，让所有镜像都得到真实测速
    let base = (shared.mirror_cursor.fetch_add(1, Ordering::Relaxed) as usize) % mirrors.len();
    for off in 0..mirrors.len() {
        let idx = (base + off) % mirrors.len();
        if Some(idx) == exclude || bad.contains(&idx) {
            continue;
        }
        if speeds[idx] == 0 {
            return idx;
        }
    }

    // 2. 均有样本时，按「EWMA 速度 / (1 + 失败次数)」选最快健康镜像
    let best = (0..mirrors.len())
        .filter(|i| Some(*i) != exclude && !bad.contains(i))
        .max_by_key(|&i| speeds[i] / (1 + fails[i] as u64));
    best.unwrap_or_else(|| exclude.unwrap_or(0))
}

#[allow(clippy::too_many_arguments)]
async fn stream_range(
    ctx: &Ctx,
    prefer_h2: bool,
    shared: &Shared,
    planner: &SegmentPlanner,
    guard: &mut ActiveGuard<'_>,
    wtx: &mpsc::Sender<Msg>,
    seg: Segment,
    stop_at: Arc<AtomicU64>,
    active_cursor: Arc<AtomicU64>,
    flushed_cursor: Arc<AtomicU64>,
    receiving: Arc<AtomicBool>,
    preempted: Arc<AtomicBool>,
    last_progress_ms: Arc<AtomicU64>,
    mirrors: &[String],
    mut midx: usize,
    primary_total: Option<u64>,
) -> Result<StreamOutcome, ErrorKind> {
    let mut cursor = seg.start;
    let mut attempts: u32 = 0;
    let mut batch_buf: Vec<u8> = Vec::with_capacity(WRITE_BATCH);
    let mut batch_start = cursor;
    let mut batch_opened = Instant::now();
    let others_receiving = || {
        let self_recv = receiving.load(Ordering::Acquire);
        let total_recv = planner.receiving_count();
        if self_recv {
            total_recv.saturating_sub(1)
        } else {
            total_recv
        }
    };

    'requests: loop {
        if preempted.load(Ordering::Acquire) {
            return Ok(StreamOutcome::Preempted);
        }
        let effective_end = stop_at.load(Ordering::Acquire);
        if cursor >= effective_end {
            flush_batch(&mut batch_buf, &mut batch_start, &mut batch_opened, wtx).await?;
            flushed_cursor.store(cursor, Ordering::Release);
            return Ok(StreamOutcome::Done(effective_end));
        }
        if ctx.cancel.is_cancelled() || shared.no_range_fallback.load(Ordering::Relaxed) {
            flush_batch(&mut batch_buf, &mut batch_start, &mut batch_opened, wtx).await?;
            flushed_cursor.store(cursor, Ordering::Release);
            return Ok(StreamOutcome::Aborted);
        }

        let mirror_url = mirrors
            .get(midx)
            .cloned()
            .unwrap_or_else(|| ctx.url.clone());
        let host = url::Url::parse(&mirror_url)
            .ok()
            .and_then(|u| u.host_str().map(str::to_ascii_lowercase))
            .unwrap_or_default();

        if attempts >= MAX_ATTEMPTS {
            flush_batch(&mut batch_buf, &mut batch_start, &mut batch_opened, wtx).await?;
            if others_receiving() > 0 {
                let remaining_end = stop_at.load(Ordering::Acquire);
                guard.disarm();
                planner.requeue_and_finish(
                    guard.id,
                    Segment {
                        start: cursor,
                        end: remaining_end,
                        written: 0,
                    },
                );
                return Ok(StreamOutcome::Retired);
            }
            return Err(ErrorKind::NetworkConnectionReset);
        }

        let use_h2 = prefer_h2 && !ctx.force_http1.load(Ordering::Relaxed);
        let client = if use_h2 { &ctx.client } else { &ctx.http1 };
        let sent_if_range = shared.validators.lock().unwrap().if_range();
        let mut req = with_task_headers(
            identity_headers(client.get(&mirror_url))
                .header("Range", format!("bytes={}-{}", cursor, effective_end - 1)),
            &ctx.task_headers,
        );
        if let Some(ref v) = sent_if_range {
            req = req.header("If-Range", v);
        }
        let response = tokio::select! {
            _ = ctx.cancel.cancelled() => {
                flush_batch(&mut batch_buf, &mut batch_start, &mut batch_opened, wtx).await?;
                return Ok(StreamOutcome::Aborted);
            }
            result = open_response(req) => result,
        };
        if preempted.load(Ordering::Acquire) {
            return Ok(StreamOutcome::Preempted);
        }
        let resp = match response {
            Ok(r) => r,
            Err(e) => {
                if use_h2 && ctx.fallback(&mirror_url, &e) {
                    continue 'requests;
                }
                let other_recv = others_receiving();
                if !receiving.load(Ordering::Acquire)
                    && other_recv > 0
                    && mirrors.len() == 1
                    && matches!(
                        e,
                        ErrorKind::NetworkConnectionReset | ErrorKind::NetworkConnectTimeout
                    )
                {
                    shared.refused.store(true, Ordering::Relaxed);
                    if let Some(cap) = ctx.engine.host_limits().refused(&host, other_recv) {
                        if planner.active_count() > cap {
                            flush_batch(&mut batch_buf, &mut batch_start, &mut batch_opened, wtx)
                                .await?;
                            flushed_cursor.store(cursor, Ordering::Release);
                            let remaining_end = stop_at.load(Ordering::Acquire);
                            guard.disarm();
                            planner.requeue_and_finish(
                                guard.id,
                                Segment {
                                    start: cursor,
                                    end: remaining_end,
                                    written: 0,
                                },
                            );
                            return Ok(StreamOutcome::Retired);
                        }
                    }
                }
                attempts += 1;
                if mirrors.len() > 1 {
                    record_mirror_failure(shared, midx);
                    midx = pick_mirror_excluding(shared, mirrors, Some(midx));
                }
                if matches!(e, ErrorKind::NetworkConnectTimeout) && attempts >= 2 {
                    return Err(e);
                }
                tracing::debug!(
                    error = e.code(),
                    attempt = attempts,
                    "segment request failed, retrying"
                );
                if !sleep_or_cancel(&ctx.cancel, backoff(attempts)).await {
                    flush_batch(&mut batch_buf, &mut batch_start, &mut batch_opened, wtx).await?;
                    return Ok(StreamOutcome::Aborted);
                }
                continue 'requests;
            }
        };
        let status = resp.status().as_u16();
        match status {
            421 | 505 if use_h2 => {
                ctx.force_http1.store(true, Ordering::Relaxed);
                continue 'requests;
            }
            206 => {
                if !valid_partial_response(&resp, cursor, primary_total) {
                    attempts += 1;
                    drop(resp);
                    if mirrors.len() > 1 {
                        record_mirror_failure(shared, midx);
                        midx = pick_mirror_excluding(shared, mirrors, Some(midx));
                    }
                    tracing::debug!(expected = cursor, "invalid content-range, retrying");
                    if !sleep_or_cancel(&ctx.cancel, backoff(attempts)).await {
                        flush_batch(&mut batch_buf, &mut batch_start, &mut batch_opened, wtx)
                            .await?;
                        return Ok(StreamOutcome::Aborted);
                    }
                    continue 'requests;
                }
            }
            200 => {
                // 节点级 ETag 差异（CDN 各节点 ETag 不同但 Last-Modified 与总长一致）：
                // 放弃 ETag 改用 Last-Modified 重试，不误降级为单连接（参照 MDM per_node_etag）
                let resp_len = resp
                    .headers()
                    .get(reqwest::header::CONTENT_LENGTH)
                    .and_then(|v| v.to_str().ok())
                    .and_then(|v| v.parse::<u64>().ok());
                let resp_lm = resp
                    .headers()
                    .get(reqwest::header::LAST_MODIFIED)
                    .and_then(|v| v.to_str().ok())
                    .map(|s| s.to_string());
                let sent_strong_etag = sent_if_range.as_deref().is_some_and(|v| v.starts_with('"'));
                let per_node_ok = {
                    let mut vs = shared.validators.lock().unwrap();
                    if sent_strong_etag
                        && primary_total.is_some()
                        && resp_len == primary_total
                        && vs.last_modified.is_some()
                        && resp_lm == vs.last_modified
                    {
                        vs.etag = None;
                        true
                    } else {
                        false
                    }
                };
                if per_node_ok {
                    drop(resp);
                    tracing::debug!("per-node ETag mismatch on CDN; falling back to Last-Modified");
                    continue 'requests;
                }

                flush_batch(&mut batch_buf, &mut batch_start, &mut batch_opened, wtx).await?;
                if mirrors.len() > 1 {
                    shared.bad_mirrors.lock().unwrap().insert(midx);
                    let remaining_end = stop_at.load(Ordering::Acquire);
                    let all_bad = shared.bad_mirrors.lock().unwrap().len() >= mirrors.len();
                    if all_bad {
                        shared.no_range_fallback.store(true, Ordering::Relaxed);
                        planner.notify_all();
                        return Ok(StreamOutcome::Aborted);
                    }
                    if remaining_end > cursor {
                        guard.disarm();
                        planner.requeue_and_finish(
                            guard.id,
                            Segment {
                                start: cursor,
                                end: remaining_end,
                                written: 0,
                            },
                        );
                    }
                    return Ok(StreamOutcome::Aborted);
                }
                shared.no_range_fallback.store(true, Ordering::Relaxed);
                planner.notify_all();
                return Ok(StreamOutcome::Aborted);
            }
            416 => {
                flush_batch(&mut batch_buf, &mut batch_start, &mut batch_opened, wtx).await?;
                if cursor >= stop_at.load(Ordering::Acquire) {
                    return Ok(StreamOutcome::Done(stop_at.load(Ordering::Acquire)));
                }
                return Err(ErrorKind::RangeUnsupported);
            }
            s => {
                let other_recv = others_receiving();
                if matches!(s, 403 | 429 | 503) {
                    shared.refused.store(true, Ordering::Relaxed);
                }
                if matches!(s, 403 | 429 | 503)
                    && !receiving.load(Ordering::Acquire)
                    && other_recv > 0
                    && mirrors.len() == 1
                {
                    if let Some(cap) = ctx.engine.host_limits().refused(&host, other_recv) {
                        if planner.active_count() > cap {
                            flush_batch(&mut batch_buf, &mut batch_start, &mut batch_opened, wtx)
                                .await?;
                            let remaining_end = stop_at.load(Ordering::Acquire);
                            guard.disarm();
                            planner.requeue_and_finish(
                                guard.id,
                                Segment {
                                    start: cursor,
                                    end: remaining_end,
                                    written: 0,
                                },
                            );
                            return Ok(StreamOutcome::Retired);
                        }
                    }
                }
                match classify_status(s) {
                    Some(kind) if kind.is_retryable() => {
                        let ra = retry_after_secs(resp.headers().get(reqwest::header::RETRY_AFTER));
                        attempts += 1;
                        drop(resp);
                        let wait =
                            Duration::from_secs(ra.unwrap_or(0)).saturating_add(backoff(attempts));
                        if !sleep_or_cancel(&ctx.cancel, wait).await {
                            flush_batch(&mut batch_buf, &mut batch_start, &mut batch_opened, wtx)
                                .await?;
                            return Ok(StreamOutcome::Aborted);
                        }
                        continue 'requests;
                    }
                    Some(kind) => {
                        flush_batch(&mut batch_buf, &mut batch_start, &mut batch_opened, wtx)
                            .await?;
                        if other_recv > 0 {
                            let remaining_end = stop_at.load(Ordering::Acquire);
                            guard.disarm();
                            planner.requeue_and_finish(
                                guard.id,
                                Segment {
                                    start: cursor,
                                    end: remaining_end,
                                    written: 0,
                                },
                            );
                            return Ok(StreamOutcome::Retired);
                        }
                        return Err(kind);
                    }
                    None => {
                        attempts += 1;
                        drop(resp);
                        if !sleep_or_cancel(&ctx.cancel, backoff(attempts)).await {
                            flush_batch(&mut batch_buf, &mut batch_start, &mut batch_opened, wtx)
                                .await?;
                            return Ok(StreamOutcome::Aborted);
                        }
                        continue 'requests;
                    }
                }
            }
        }

        let mut resp = resp;
        if let Some(ce) = resp
            .headers()
            .get(reqwest::header::CONTENT_ENCODING)
            .and_then(|v| v.to_str().ok())
        {
            if !ce.eq_ignore_ascii_case("identity") {
                flush_batch(&mut batch_buf, &mut batch_start, &mut batch_opened, wtx).await?;
                return Err(ErrorKind::UnsupportedEncoding);
            }
        }

        let mut pace = Pace::new();
        let mut last_byte_at = Instant::now();
        loop {
            if preempted.load(Ordering::Acquire) {
                return Ok(StreamOutcome::Preempted);
            }
            let effective_end = stop_at.load(Ordering::Acquire);
            if cursor >= effective_end {
                flush_batch(&mut batch_buf, &mut batch_start, &mut batch_opened, wtx).await?;
                flushed_cursor.store(cursor, Ordering::Release);
                return Ok(StreamOutcome::Done(effective_end));
            }
            let idle = if effective_end.saturating_sub(cursor) <= 1024 * 1024 {
                TAIL_STALL
            } else {
                STALL_TIMEOUT
            };
            let wait_cap = if !batch_buf.is_empty() {
                BATCH_FLUSH_EVERY
            } else {
                idle
            };
            let chunk = tokio::select! {
                _ = ctx.cancel.cancelled() => {
                    flush_batch(&mut batch_buf, &mut batch_start, &mut batch_opened, wtx).await?;
                    flushed_cursor.store(cursor, Ordering::Release);
                    return Ok(StreamOutcome::Aborted);
                }
                r = tokio::time::timeout(wait_cap, resp.chunk()) => match r {
                    Err(_) => {
                        if !batch_buf.is_empty() {
                            if !preempted.load(Ordering::Acquire) {
                                flush_batch(&mut batch_buf, &mut batch_start, &mut batch_opened, wtx)
                                    .await?;
                                flushed_cursor.store(cursor, Ordering::Release);
                            }
                            if last_byte_at.elapsed() < idle {
                                continue;
                            }
                        }
                        if preempted.load(Ordering::Acquire) {
                            return Ok(StreamOutcome::Preempted);
                        }
                        if attempts > 0 {
                            return Err(ErrorKind::NetworkConnectTimeout);
                        }
                        None
                    }
                    Ok(Err(_)) => None,
                    Ok(Ok(None)) => {
                        let end_now = stop_at.load(Ordering::Acquire);
                        if cursor >= end_now {
                            flush_batch(&mut batch_buf, &mut batch_start, &mut batch_opened, wtx).await?;
                            flushed_cursor.store(cursor, Ordering::Release);
                            return Ok(StreamOutcome::Done(end_now));
                        }
                        None
                    }
                    Ok(Ok(Some(b))) => Some(b),
                }
            };
            if preempted.load(Ordering::Acquire) {
                return Ok(StreamOutcome::Preempted);
            }
            let Some(bytes) = chunk else {
                if use_h2 {
                    ctx.force_http1.store(true, Ordering::Relaxed);
                }
                flush_batch(&mut batch_buf, &mut batch_start, &mut batch_opened, wtx).await?;
                flushed_cursor.store(cursor, Ordering::Release);
                receiving.store(false, Ordering::Release);
                attempts += 1;
                if mirrors.len() > 1 {
                    record_mirror_failure(shared, midx);
                    midx = pick_mirror_excluding(shared, mirrors, Some(midx));
                }
                continue 'requests;
            };
            if !bytes.is_empty() {
                attempts = 0;
                last_byte_at = Instant::now();
                last_progress_ms.store(planner.now_ms(), Ordering::Release);
                if !receiving.swap(true, Ordering::AcqRel) && mirrors.len() == 1 {
                    ctx.engine
                        .host_limits()
                        .working(&host, planner.receiving_count());
                }
                shared
                    .received_bytes
                    .fetch_add(bytes.len() as u64, Ordering::Relaxed);
                pace.received += bytes.len() as u64;
                note_best(shared, &pace);
                if mirrors.len() > 1 && pace.elapsed() >= BEST_AFTER {
                    record_mirror_speed(shared, midx, pace.speed());
                }
            }
            let effective_end = stop_at.load(Ordering::Acquire);
            if cursor >= effective_end {
                flush_batch(&mut batch_buf, &mut batch_start, &mut batch_opened, wtx).await?;
                flushed_cursor.store(cursor, Ordering::Release);
                return Ok(StreamOutcome::Done(effective_end));
            }
            let usable = bytes.len().min((effective_end - cursor) as usize);
            let mut rest: &[u8] = &bytes[..usable];
            while !rest.is_empty() {
                if preempted.load(Ordering::Acquire) {
                    return Ok(StreamOutcome::Preempted);
                }
                if ctx.cancel.is_cancelled() {
                    flush_batch(&mut batch_buf, &mut batch_start, &mut batch_opened, wtx).await?;
                    flushed_cursor.store(cursor, Ordering::Release);
                    return Ok(StreamOutcome::Aborted);
                }
                let effective_end = stop_at.load(Ordering::Acquire);
                if cursor >= effective_end {
                    flush_batch(&mut batch_buf, &mut batch_start, &mut batch_opened, wtx).await?;
                    flushed_cursor.store(cursor, Ordering::Release);
                    return Ok(StreamOutcome::Done(effective_end));
                }
                let n = rest
                    .len()
                    .min(Limiter::ACQUIRE_CAP as usize)
                    .min((effective_end - cursor) as usize);
                if n == 0 {
                    flush_batch(&mut batch_buf, &mut batch_start, &mut batch_opened, wtx).await?;
                    flushed_cursor.store(cursor, Ordering::Release);
                    return Ok(StreamOutcome::Done(effective_end));
                }
                tokio::select! {
                    _ = ctx.cancel.cancelled() => {
                        flush_batch(&mut batch_buf, &mut batch_start, &mut batch_opened, wtx).await?;
                        flushed_cursor.store(cursor, Ordering::Release);
                        return Ok(StreamOutcome::Aborted);
                    }
                    _ = ctx.limiter.acquire(n as u64) => {}
                }
                let mut slice = &rest[..n];
                while !slice.is_empty() {
                    if batch_buf.is_empty() {
                        batch_start = cursor;
                        batch_opened = Instant::now();
                    }
                    let take = slice.len().min(WRITE_BATCH - batch_buf.len());
                    batch_buf.extend_from_slice(&slice[..take]);
                    cursor += take as u64;
                    active_cursor.store(cursor, Ordering::Release);
                    slice = &slice[take..];
                    if batch_buf.len() >= WRITE_BATCH || batch_opened.elapsed() >= BATCH_FLUSH_EVERY
                    {
                        if preempted.load(Ordering::Acquire) {
                            return Ok(StreamOutcome::Preempted);
                        }
                        flush_batch(&mut batch_buf, &mut batch_start, &mut batch_opened, wtx)
                            .await?;
                        flushed_cursor.store(cursor, Ordering::Release);
                    }
                }
                rest = &rest[n..];
            }
            let end_now = stop_at.load(Ordering::Acquire);
            if cursor >= end_now {
                flush_batch(&mut batch_buf, &mut batch_start, &mut batch_opened, wtx).await?;
                flushed_cursor.store(cursor, Ordering::Release);
                return Ok(StreamOutcome::Done(end_now));
            }

            // MDM 慢连接淘汰：连接稳定运行 >= 2s 且远低于公平带宽份额、且剩余耗时 > 2s 时主动重连/切最快镜像
            if pace.elapsed() >= SHED_GRACE {
                let best_one = shared.best_speed.load(Ordering::Relaxed);
                let link_best = shared.link_meter.lock().unwrap().best;
                let recv_cnt = planner.receiving_count();
                let bar = shed_bar(best_one, link_best, recv_cnt);
                let left = end_now.saturating_sub(cursor);
                if too_slow(pace.speed(), pace.elapsed(), bar, left) && !ctx.limiter.is_limited() {
                    tracing::debug!(
                        speed = pace.speed(),
                        bar,
                        left,
                        "shedding slow connection to reconnect"
                    );
                    flush_batch(&mut batch_buf, &mut batch_start, &mut batch_opened, wtx).await?;
                    flushed_cursor.store(cursor, Ordering::Release);
                    drop(resp);
                    if mirrors.len() > 1 {
                        midx = pick_mirror_excluding(shared, mirrors, Some(midx));
                    }
                    continue 'requests;
                }
            }
        }
    }
}

async fn download_sequential(
    ctx: Arc<Ctx>,
    shared: Arc<Shared>,
    paths: &TargetPaths,
    target_url: &str,
    total: Option<u64>,
) -> Result<PhaseOutcome, DriveErr> {
    let mut restarts: u32 = 0;
    loop {
        let (writer, all_rx) = dl_io::spawn(SpawnParams {
            path: paths.part.clone(),
            mode: Mode::Sequential,
            segments: vec![Segment {
                start: 0,
                end: u64::MAX,
                written: 0,
            }],
            journal: None,
        })
        .await
        .map_err(|e| DriveErr::Fatal(classify_io(&e), format!("open part file: {e}")))?;

        {
            let ectx = ctx.clone();
            let eshared = shared.clone();
            let progress = writer.progress();
            tokio::spawn(emit_progress(ectx, eshared, progress, total, 0));
        }

        let result = stream_whole(&ctx, target_url, total, writer.tx()).await;
        match result {
            Err(kind) => {
                let _ = writer.finish().await;
                return Ok(PhaseOutcome::Fatal(
                    kind,
                    "sequential download failed".into(),
                ));
            }
            Ok(StreamOutcome::Aborted | StreamOutcome::Preempted | StreamOutcome::Retired) => {
                let _ = writer.finish().await;
                restarts += 1;
                if restarts > 2 {
                    return Ok(PhaseOutcome::Fatal(
                        ErrorKind::Internal,
                        "server stopped honoring ranges during sequential download".into(),
                    ));
                }
                let _ = std::fs::remove_file(&paths.part);
                continue;
            }
            Ok(StreamOutcome::Done(_)) => {
                if ctx.cancel.is_cancelled() {
                    let _ = writer.finish().await;
                    return Ok(PhaseOutcome::Paused);
                }
                return match all_rx.await {
                    Ok(Ok(_)) => {
                        let segs = writer.finish().await.map_err(|e| {
                            DriveErr::Fatal(classify_io(&e), format!("finalize write: {e}"))
                        })?;
                        Ok(PhaseOutcome::Completed(segs))
                    }
                    Ok(Err(e)) => Err(DriveErr::Fatal(
                        classify_io(&e),
                        format!("write failure: {e}"),
                    )),
                    Err(_) => Err(DriveErr::Fatal(
                        ErrorKind::Internal,
                        "sequential download ended without completion".into(),
                    )),
                };
            }
        }
    }
}

async fn stream_whole(
    ctx: &Ctx,
    target_url: &str,
    total: Option<u64>,
    wtx: mpsc::Sender<Msg>,
) -> Result<StreamOutcome, ErrorKind> {
    let mut attempts: u32 = 0;
    let mut cursor = 0u64;
    let mut batch_buf: Vec<u8> = Vec::with_capacity(WRITE_BATCH);
    let mut batch_start = 0u64;
    let mut batch_opened = Instant::now();
    'requests: loop {
        if ctx.cancel.is_cancelled() {
            flush_batch(&mut batch_buf, &mut batch_start, &mut batch_opened, &wtx).await?;
            return Ok(StreamOutcome::Done(cursor));
        }
        if attempts >= MAX_ATTEMPTS {
            flush_batch(&mut batch_buf, &mut batch_start, &mut batch_opened, &wtx).await?;
            return Err(ErrorKind::NetworkConnectionReset);
        }
        let client = ctx.preferred();
        let mut req =
            with_task_headers(identity_headers(client.get(target_url)), &ctx.task_headers);
        if cursor > 0 {
            req = req.header("Range", format!("bytes={cursor}-"));
        }
        let response = tokio::select! {
            _ = ctx.cancel.cancelled() => {
                flush_batch(&mut batch_buf, &mut batch_start, &mut batch_opened, &wtx).await?;
                return Ok(StreamOutcome::Done(cursor));
            }
            result = open_response(req) => result,
        };
        let resp = match response {
            Ok(r) => r,
            Err(e) => {
                ctx.fallback(target_url, &e);
                attempts += 1;
                if matches!(e, ErrorKind::NetworkConnectTimeout) && attempts >= 2 {
                    return Err(e);
                }
                if !sleep_or_cancel(&ctx.cancel, backoff(attempts)).await {
                    flush_batch(&mut batch_buf, &mut batch_start, &mut batch_opened, &wtx).await?;
                    return Ok(StreamOutcome::Done(cursor));
                }
                continue 'requests;
            }
        };
        match resp.status().as_u16() {
            421 | 505 if std::ptr::eq(client, &ctx.client) => {
                ctx.force_http1.store(true, Ordering::Relaxed);
                continue 'requests;
            }
            200 => {
                if cursor > 0 {
                    flush_batch(&mut batch_buf, &mut batch_start, &mut batch_opened, &wtx).await?;
                    return Ok(StreamOutcome::Aborted);
                }
            }
            206 => {
                if !valid_partial_response(&resp, cursor, total) {
                    // Never append an unrelated slice after a sequential connection reset.
                    return Ok(StreamOutcome::Aborted);
                }
            }
            s => match classify_status(s) {
                Some(kind) if kind.is_retryable() => {
                    attempts += 1;
                    if !sleep_or_cancel(&ctx.cancel, backoff(attempts)).await {
                        flush_batch(&mut batch_buf, &mut batch_start, &mut batch_opened, &wtx)
                            .await?;
                        return Ok(StreamOutcome::Done(cursor));
                    }
                    continue 'requests;
                }
                Some(kind) => {
                    flush_batch(&mut batch_buf, &mut batch_start, &mut batch_opened, &wtx).await?;
                    return Err(kind);
                }
                None => {
                    attempts += 1;
                    if !sleep_or_cancel(&ctx.cancel, backoff(attempts)).await {
                        flush_batch(&mut batch_buf, &mut batch_start, &mut batch_opened, &wtx)
                            .await?;
                        return Ok(StreamOutcome::Done(cursor));
                    }
                    continue 'requests;
                }
            },
        }
        let mut resp = resp;
        if let Some(ce) = resp
            .headers()
            .get(reqwest::header::CONTENT_ENCODING)
            .and_then(|v| v.to_str().ok())
        {
            if !ce.eq_ignore_ascii_case("identity") {
                flush_batch(&mut batch_buf, &mut batch_start, &mut batch_opened, &wtx).await?;
                return Err(ErrorKind::UnsupportedEncoding);
            }
        }
        loop {
            let idle = if total.is_some_and(|len| len.saturating_sub(cursor) <= 1024 * 1024) {
                TAIL_STALL
            } else {
                STALL_TIMEOUT
            };
            let chunk = tokio::select! {
                _ = ctx.cancel.cancelled() => {
                    flush_batch(&mut batch_buf, &mut batch_start, &mut batch_opened, &wtx).await?;
                    return Ok(StreamOutcome::Done(cursor));
                }
                r = tokio::time::timeout(idle, resp.chunk()) => match r {
                    Err(_) if attempts > 0 => return Err(ErrorKind::NetworkConnectTimeout),
                    Err(_) => None,
                    Ok(Err(_)) => None,
                    Ok(Ok(None)) => {
                        flush_batch(&mut batch_buf, &mut batch_start, &mut batch_opened, &wtx).await?;
                        if total.is_some_and(|t| cursor < t) {
                            attempts += 1;
                            if !sleep_or_cancel(&ctx.cancel, backoff(attempts)).await {
                                return Ok(StreamOutcome::Done(cursor));
                            }
                            continue 'requests;
                        }
                        if wtx.send(Msg::Eof).await.is_err() {
                            return Err(ErrorKind::Internal);
                        }
                        return Ok(StreamOutcome::Done(cursor));
                    }
                    Ok(Ok(Some(b))) => Some(b),
                }
            };
            let Some(bytes) = chunk else {
                flush_batch(&mut batch_buf, &mut batch_start, &mut batch_opened, &wtx).await?;
                attempts += 1;
                continue 'requests;
            };
            if !bytes.is_empty() {
                attempts = 0;
            }
            let mut rest: &[u8] = &bytes;
            while !rest.is_empty() {
                if ctx.cancel.is_cancelled() {
                    flush_batch(&mut batch_buf, &mut batch_start, &mut batch_opened, &wtx).await?;
                    return Ok(StreamOutcome::Done(cursor));
                }
                let n = rest.len().min(Limiter::ACQUIRE_CAP as usize);
                tokio::select! {
                    _ = ctx.cancel.cancelled() => {
                        flush_batch(&mut batch_buf, &mut batch_start, &mut batch_opened, &wtx).await?;
                        return Ok(StreamOutcome::Done(cursor));
                    }
                    _ = ctx.limiter.acquire(n as u64) => {}
                }
                let mut slice = &rest[..n];
                while !slice.is_empty() {
                    if batch_buf.is_empty() {
                        batch_start = cursor;
                        batch_opened = Instant::now();
                    }
                    let take = slice.len().min(WRITE_BATCH - batch_buf.len());
                    batch_buf.extend_from_slice(&slice[..take]);
                    cursor += take as u64;
                    slice = &slice[take..];
                    if batch_buf.len() >= WRITE_BATCH || batch_opened.elapsed() >= BATCH_FLUSH_EVERY
                    {
                        flush_batch(&mut batch_buf, &mut batch_start, &mut batch_opened, &wtx)
                            .await?;
                    }
                }
                rest = &rest[n..];
            }
        }
    }
}

/// 无强校验器或热换链重连时，断点续传前比对盘首与盘尾最多 4KiB，防止静默文件变更（MDM verify_overlap）。
async fn compare_remote_range(
    ctx: &Ctx,
    part: &Path,
    final_url: &str,
    start: u64,
    len: u64,
) -> bool {
    if len == 0 {
        return true;
    }
    let Ok(resp) = with_task_headers(
        identity_headers(ctx.preferred().get(final_url))
            .header("Range", format!("bytes={start}-{}", start + len - 1)),
        &ctx.task_headers,
    )
    .send()
    .await
    else {
        return true;
    };
    if resp.status().as_u16() != 206 {
        return true;
    }
    let Ok(remote) = resp.bytes().await else {
        return true;
    };
    if remote.len() != len as usize {
        return false;
    }
    let mut local = vec![0u8; len as usize];
    let Ok(mut f) = std::fs::File::open(part) else {
        return false;
    };
    use std::io::{Read, Seek, SeekFrom};
    if f.seek(SeekFrom::Start(start)).is_err() || f.read_exact(&mut local).is_err() {
        return false;
    }
    local == remote.as_ref()
}

async fn verify_resume_overlap(ctx: &Ctx, part: &Path, final_url: &str, segs: &[Segment]) -> bool {
    let Some(seg) = segs.iter().find(|s| s.written > 0) else {
        return true;
    };
    let mut windows: Vec<(u64, u64)> = Vec::with_capacity(2);
    if segs[0].written > 0 {
        windows.push((0, segs[0].written.min(RESUME_OVERLAP_BYTES)));
    }
    let tail_len = seg.written.min(RESUME_OVERLAP_BYTES);
    let tail_start = seg.cursor() - tail_len;
    if !windows.contains(&(tail_start, tail_len)) {
        windows.push((tail_start, tail_len));
    }
    if let &[(a, alen), (b, blen)] = windows.as_slice() {
        let cap = url::Url::parse(final_url)
            .ok()
            .and_then(|url| ctx.engine.host_limits().cap(url.host_str()?));
        if ctx.opts.segments > 1 && cap != Some(1) {
            let (head, tail) = tokio::join!(
                compare_remote_range(ctx, part, final_url, a, alen),
                compare_remote_range(ctx, part, final_url, b, blen)
            );
            return head && tail;
        }
    }
    for (start, len) in windows {
        if !compare_remote_range(ctx, part, final_url, start, len).await {
            return false;
        }
    }
    true
}

fn looks_like_disguised_html(part: &Path, url: &str, final_url: &str, filename: &str) -> bool {
    let lower_name = filename.to_ascii_lowercase();
    if lower_name.ends_with(".html")
        || lower_name.ends_with(".htm")
        || dl_net::interstitial::url_expects_html(url)
        || dl_net::interstitial::url_expects_html(final_url)
    {
        return false;
    }
    let Ok(mut f) = std::fs::File::open(part) else {
        return false;
    };
    use std::io::Read;
    let mut buf = [0u8; 512];
    let n = f.read(&mut buf).unwrap_or(0);
    if n == 0 {
        return false;
    }
    let head = String::from_utf8_lossy(&buf[..n]);
    let trimmed = head.trim_start_matches(|c: char| c.is_whitespace() || c == '\u{feff}');
    let lower = trimmed.to_ascii_lowercase();
    lower.starts_with("<!doctype html")
        || lower.starts_with("<html")
        || lower.starts_with("<head")
        || lower.starts_with("<script")
        || lower.starts_with("<body")
}

/// 完成前强制校验集（DESIGN §5.3）：长度、伪装 HTML 检测、覆盖完整性、头尾与随机抽检。
async fn verify(
    ctx: &Ctx,
    paths: &TargetPaths,
    final_segs: &[Segment],
    final_url: &str,
    total: Option<u64>,
    segmented: bool,
) -> Result<(), DriveErr> {
    let meta = std::fs::metadata(&paths.part)
        .map_err(|e| DriveErr::Fatal(classify_io(&e), format!("verify: stat part file: {e}")))?;
    if let Some(t) = total {
        if meta.len() != t {
            return Err(DriveErr::Fatal(
                ErrorKind::Internal,
                format!("length mismatch: file {} bytes, expected {t}", meta.len()),
            ));
        }
    }
    if looks_like_disguised_html(&paths.part, &ctx.url, final_url, &paths.name) {
        return Err(DriveErr::Fatal(
            ErrorKind::InterstitialPage {
                url: final_url.to_string(),
                title: None,
            },
            "downloaded content is an HTML error or interstitial page".into(),
        ));
    }
    if segmented {
        let t = total.unwrap_or(0);
        if !dl_segment::full_coverage(final_segs, t) {
            return Err(DriveErr::Fatal(
                ErrorKind::Internal,
                "coverage check failed: segments do not exactly cover the file".into(),
            ));
        }
        if ctx.opts.spot_checks > 0 && t > 0 {
            let len = 4096u64.min(t);
            let mut offsets: Vec<u64> = vec![0];
            if t > len {
                offsets.push(t - len);
            }
            for i in 0..ctx.opts.spot_checks.saturating_sub(2) {
                let seed = xxhash_rust::xxh64::xxh64(
                    &std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .unwrap_or_default()
                        .as_nanos()
                        .to_le_bytes(),
                    i as u64,
                );
                let off = seed % (t - len + 1);
                if !offsets.contains(&off) {
                    offsets.push(off);
                }
            }
            let cap = url::Url::parse(final_url)
                .ok()
                .and_then(|url| ctx.engine.host_limits().cap(url.host_str()?));
            let parallel = ctx.opts.segments > 1 && cap != Some(1);
            for pair in offsets.chunks(if parallel { 2 } else { 1 }) {
                let check = |off| spot_check(ctx, &paths.part, final_url, off, len);
                let (first, second) = match pair {
                    &[a, b] => tokio::join!(check(a), check(b)),
                    _ => (check(pair[0]).await, Ok(())),
                };
                for (&off, result) in pair.iter().zip([first, second]) {
                    match result {
                        Ok(()) => {}
                        Err(e) if e.kind == ErrorKind::Internal => {
                            tracing::warn!(
                                task = %ctx.task_id,
                                offset = off,
                                error = %e,
                                "spot check byte mismatch; restarting download"
                            );
                            let _ = ctx
                                .engine
                                .transition(
                                    &ctx.task_id,
                                    TaskStatus::WaitingRetry,
                                    Some(ErrorKind::Internal),
                                )
                                .await;
                            cleanup_partial(paths);
                            return Err(DriveErr::Restart);
                        }
                        Err(e) => {
                            tracing::warn!(offset = off, error = %e, "spot check network error ignored");
                        }
                    }
                }
            }
        }
    }
    Ok(())
}

async fn spot_check(ctx: &Ctx, part: &Path, final_url: &str, off: u64, len: u64) -> Res<()> {
    let resp = with_task_headers(
        identity_headers(ctx.preferred().get(final_url))
            .header("Range", format!("bytes={off}-{}", off + len - 1)),
        &ctx.task_headers,
    )
    .timeout(TAIL_STALL)
    .send()
    .await
    .map_err(|e| DownloadError::new(map_reqwest_err(&e), e.to_string()))?;
    if resp.status().as_u16() != 206 {
        return Ok(());
    }
    let remote = resp
        .bytes()
        .await
        .map_err(|e| DownloadError::new(map_reqwest_err(&e), e.to_string()))?;
    let mut local = vec![0u8; remote.len()];
    let mut f = std::fs::File::open(part).map_err(io_dl)?;
    use std::io::{Read, Seek, SeekFrom};
    f.seek(SeekFrom::Start(off)).map_err(io_dl)?;
    f.read_exact(&mut local).map_err(io_dl)?;
    if local != remote.as_ref() {
        return Err(DownloadError::new(
            ErrorKind::Internal,
            "on-disk bytes differ from server bytes",
        ));
    }
    Ok(())
}

pub(crate) async fn finalize(ctx: &Ctx, paths: &TargetPaths) -> Result<(), DriveErr> {
    let target = resolve_conflict(&paths.dir, &paths.name, ctx.opts.conflict)
        .map_err(|e| DriveErr::Fatal(e.kind, e.message))?;
    let Some(target) = target else {
        let _ = std::fs::remove_file(&paths.part);
        Journal::remove(&paths.journal);
        return Ok(());
    };
    if target.exists() {
        let mut removed = false;
        for _ in 0..3 {
            if std::fs::remove_file(&target).is_ok() {
                removed = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(150));
        }
        if !removed {
            return Err(DriveErr::Fatal(
                ErrorKind::FileAccessDenied,
                format!("cannot replace existing file {}", target.display()),
            ));
        }
    }
    let mut renamed = false;
    let mut last_err = None;
    for _ in 0..3 {
        match std::fs::rename(&paths.part, &target) {
            Ok(()) => {
                renamed = true;
                break;
            }
            Err(e) => {
                last_err = Some(e);
                std::thread::sleep(Duration::from_millis(150));
            }
        }
    }
    if !renamed {
        let e = last_err.unwrap();
        return Err(DriveErr::Fatal(
            classify_io(&e),
            format!(
                "rename {} -> {}: {e}",
                paths.part.display(),
                target.display()
            ),
        ));
    }
    if ctx.opts.preserve_mtime {
        if let Some(lm) = ctx
            .engine
            .get_task(&ctx.task_id)
            .await
            .ok()
            .flatten()
            .and_then(|t| t.last_modified)
        {
            if let Some(ts) = parse_http_date(&lm) {
                if let Err(e) =
                    filetime::set_file_mtime(&target, filetime::FileTime::from_unix_time(ts, 0))
                {
                    tracing::debug!(error = %e, "set file mtime failed");
                }
            }
        }
    }
    let size = std::fs::metadata(&target).ok().map(|m| m.len());
    let name = target.file_name().unwrap().to_string_lossy();
    ctx.engine
        .record_output(&ctx.task_id, &paths.dir, &name, size)
        .await
        .map_err(drive_from)?;
    Journal::remove(&paths.journal);
    Ok(())
}

fn cleanup_partial(paths: &TargetPaths) {
    Journal::remove(&paths.journal);
    let _ = std::fs::remove_file(&paths.part);
}

fn io_dl(e: std::io::Error) -> DownloadError {
    let kind = classify_io(&e);
    DownloadError::new(kind, e.to_string())
}

fn classify_io(e: &std::io::Error) -> ErrorKind {
    match e.kind() {
        IoErrorKind::StorageFull | IoErrorKind::FileTooLarge => ErrorKind::DiskFull,
        IoErrorKind::PermissionDenied => ErrorKind::FileAccessDenied,
        IoErrorKind::NotFound => ErrorKind::FileAccessDenied,
        IoErrorKind::InvalidFilename | IoErrorKind::InvalidInput => ErrorKind::FileNameInvalid,
        IoErrorKind::InvalidData => ErrorKind::Internal,
        _ => ErrorKind::Internal,
    }
}

fn valid_partial_response(resp: &reqwest::Response, cursor: u64, expected: Option<u64>) -> bool {
    resp.headers()
        .get(reqwest::header::CONTENT_RANGE)
        .and_then(|v| v.to_str().ok())
        .and_then(parse_content_range)
        .is_some_and(|(start, end, total)| {
            start == cursor
                && expected.zip(total).is_none_or(|(a, b)| a == b)
                && resp.content_length().is_none_or(|len| len == end - start)
        })
}

// Return an exclusive end, like Segment::end.
fn parse_content_range(v: &str) -> Option<(u64, u64, Option<u64>)> {
    let (unit, spec) = v.trim().split_once(' ')?;
    if !unit.eq_ignore_ascii_case("bytes") {
        return None;
    }
    let (range_part, total_part) = spec.split_once('/')?;
    let (start_part, end_part) = range_part.split_once('-')?;
    let start = start_part.trim().parse::<u64>().ok()?;
    let end = end_part.trim().parse::<u64>().ok()?.checked_add(1)?;
    let total = if total_part.trim() == "*" {
        None
    } else {
        Some(total_part.trim().parse::<u64>().ok()?)
    };
    (start < end && total.is_none_or(|len| end <= len)).then_some((start, end, total))
}

fn backoff(attempts: u32) -> Duration {
    let exp = attempts.saturating_sub(1).min(5);
    Duration::from_secs(1u64 << exp).min(BACKOFF_MAX)
}

pub(crate) async fn check_disk_space(dir: &Path, need_bytes: u64) -> Result<(), DriveErr> {
    const MARGIN: u64 = 64 * 1024 * 1024;
    let check_dir = dir.to_path_buf();
    if let Ok(Ok(Ok(avail))) = tokio::time::timeout(
        Duration::from_secs(5),
        tokio::task::spawn_blocking(move || fs4::available_space(&check_dir)),
    )
    .await
    {
        if avail < need_bytes.saturating_add(MARGIN) {
            return Err(DriveErr::Fatal(
                ErrorKind::DiskFull,
                format!(
                    "磁盘空间不足：需要 ≥ {}（含余量），可用 {}",
                    humansize(need_bytes.saturating_add(MARGIN)),
                    humansize(avail)
                ),
            ));
        }
    }
    Ok(())
}

pub(crate) fn move_file_or_copy(src: &Path, dst: &Path) -> std::io::Result<()> {
    match std::fs::rename(src, dst) {
        Ok(()) => Ok(()),
        Err(rename_err) => {
            // 跨磁盘/跨挂载点（如 dl-tmp 与下载目录不在同一分区）回退为缓冲拷贝 + 落盘
            let is_exdev = rename_err.kind() == IoErrorKind::CrossesDevices
                || matches!(rename_err.raw_os_error(), Some(17) | Some(18));
            if !is_exdev {
                return Err(rename_err);
            }
            let tmp_dst = dst.with_extension("dlmove");
            {
                let mut reader =
                    std::io::BufReader::with_capacity(256 * 1024, std::fs::File::open(src)?);
                let mut writer =
                    std::io::BufWriter::with_capacity(256 * 1024, std::fs::File::create(&tmp_dst)?);
                std::io::copy(&mut reader, &mut writer)?;
                use std::io::Write;
                writer.flush()?;
                writer.get_ref().sync_data()?;
            }
            std::fs::rename(&tmp_dst, dst)?;
            let _ = std::fs::remove_file(src);
            Ok(())
        }
    }
}

pub(crate) async fn sleep_or_cancel(cancel: &CancellationToken, d: Duration) -> bool {
    if d <= Duration::ZERO {
        return !cancel.is_cancelled();
    }
    tokio::select! {
        _ = cancel.cancelled() => false,
        _ = tokio::time::sleep(d) => true,
    }
}

fn humansize(n: u64) -> String {
    const U: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let mut v = n as f64;
    let mut i = 0;
    while v >= 1024.0 && i < U.len() - 1 {
        v /= 1024.0;
        i += 1;
    }
    format!("{v:.1}{}", U[i])
}

/// 解析 HTTP 日期头（IMF-fixdate / RFC 850 / ANSI C asctime）为 Unix 秒级时间戳。
pub(crate) fn parse_http_date(s: &str) -> Option<i64> {
    let s = s.trim();
    if s.is_empty() {
        return None;
    }
    let parse_month = |m: &str| -> Option<u32> {
        match m {
            "Jan" => Some(1),
            "Feb" => Some(2),
            "Mar" => Some(3),
            "Apr" => Some(4),
            "May" => Some(5),
            "Jun" => Some(6),
            "Jul" => Some(7),
            "Aug" => Some(8),
            "Sep" => Some(9),
            "Oct" => Some(10),
            "Nov" => Some(11),
            "Dec" => Some(12),
            _ => None,
        }
    };
    let parse_hms = |hms: &str| -> Option<(u32, u32, u32)> {
        let mut it = hms.split(':');
        let h: u32 = it.next()?.parse().ok()?;
        let m: u32 = it.next()?.parse().ok()?;
        let sec: u32 = it.next()?.parse().ok()?;
        if it.next().is_some() || h > 23 || m > 59 || sec > 60 {
            return None;
        }
        Some((h, m, sec.min(59)))
    };

    let (year, month, day, h, m, sec) = if let Some((_, rest)) = s.split_once(',') {
        let parts: Vec<&str> = rest.split_whitespace().collect();
        if parts.len() == 5 && parts[4].eq_ignore_ascii_case("GMT") {
            // IMF-fixdate: "06 Nov 1994 08:49:37 GMT"
            let day: u32 = parts[0].parse().ok()?;
            let month = parse_month(parts[1])?;
            let year: i64 = parts[2].parse().ok()?;
            let (h, m, sec) = parse_hms(parts[3])?;
            (year, month, day, h, m, sec)
        } else if parts.len() == 3 && parts[2].eq_ignore_ascii_case("GMT") {
            // RFC 850: "06-Nov-94 08:49:37 GMT"
            let dmy: Vec<&str> = parts[0].split('-').collect();
            if dmy.len() != 3 {
                return None;
            }
            let day: u32 = dmy[0].parse().ok()?;
            let month = parse_month(dmy[1])?;
            let yy: i64 = dmy[2].parse().ok()?;
            let year = if yy >= 70 { 1900 + yy } else { 2000 + yy };
            let (h, m, sec) = parse_hms(parts[1])?;
            (year, month, day, h, m, sec)
        } else {
            return None;
        }
    } else {
        // ANSI C asctime: "Sun Nov  6 08:49:37 1994"
        let parts: Vec<&str> = s.split_whitespace().collect();
        if parts.len() != 5 {
            return None;
        }
        let month = parse_month(parts[1])?;
        let day: u32 = parts[2].parse().ok()?;
        let (h, m, sec) = parse_hms(parts[3])?;
        let year: i64 = parts[4].parse().ok()?;
        (year, month, day, h, m, sec)
    };

    if !(1970..=9999).contains(&year) || !(1..=31).contains(&day) {
        return None;
    }
    let max_day = match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => {
            let leap = (year % 4 == 0 && year % 100 != 0) || year % 400 == 0;
            if leap {
                29
            } else {
                28
            }
        }
        _ => return None,
    };
    if day > max_day {
        return None;
    }
    // Howard Hinnant days_from_civil (UTC)
    let y = if month <= 2 { year - 1 } else { year };
    let era = y.div_euclid(400);
    let yoe = y.rem_euclid(400);
    let m_adj = month as i64 + if month > 2 { -3 } else { 9 };
    let doy = (153 * m_adj + 2) / 5 + (day as i64) - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    Some(days * 86_400 + (h as i64) * 3600 + (m as i64) * 60 + (sec as i64))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reject_impossible_content_ranges() {
        assert_eq!(parse_content_range("Bytes 2-9/10"), Some((2, 10, Some(10))));
        assert_eq!(parse_content_range("bytes 0-0/*"), Some((0, 1, None)));
        for bad in [
            "bytes 3-1/10",
            "bytes 0-10/10",
            "bytes 0-18446744073709551615/*",
            "bytes 0-X/10",
        ] {
            assert!(parse_content_range(bad).is_none());
        }
    }

    #[test]
    fn ramp_checks_gain_remaining_time_and_connection_budget() {
        let settle = Duration::from_millis(200);
        let mib = 1024 * 1024;
        assert_eq!(expansion(8, 64 * mib, 16e6, settle), 4);
        assert_eq!(expansion(27, 64 * mib, 16e6, settle), 5);
        assert_eq!(expansion(32, 64 * mib, 16e6, settle), 0);
        assert_eq!(expansion(8, 8 * mib, 16e6, settle), 0);
        assert_eq!(expansion(8, 2 * mib, 1e6, settle), 0);
        assert!(worthwhile_gain(8, 16e6, 12, 23e6));
        assert!(!worthwhile_gain(8, 16e6, 12, 17e6));
    }

    #[test]
    fn shed_bar_shares_link_fairly_across_receiving_workers() {
        // 1 connection measured 8 MB/s (`one`), 8 connections share an 8 MB/s link (`link`)
        let bar = shed_bar(8 * 1024 * 1024, 8 * 1024 * 1024, 8);
        assert_eq!(bar, 1024 * 1024);
        // Fair share ~1 MB/s must NOT shed against bar 1 MB/s
        assert!(!too_slow(
            1024 * 1024,
            Duration::from_secs(3),
            bar,
            10 * 1024 * 1024
        ));
        // Straggler < 1/4 of bar (< 256 KB/s) with > 2s left MUST shed
        assert!(too_slow(
            200 * 1024,
            Duration::from_secs(3),
            bar,
            10 * 1024 * 1024
        ));
        // Short tail (< 2s remaining) must NOT shed
        assert!(!too_slow(
            200 * 1024,
            Duration::from_secs(3),
            bar,
            100 * 1024
        ));
        // Before grace period (< 2s) must NOT shed
        assert!(!too_slow(
            50 * 1024,
            Duration::from_secs(1),
            bar,
            10 * 1024 * 1024
        ));
    }

    #[test]
    fn tail_handoff_does_not_restart_the_same_stalled_range_forever() {
        let mut planner = SegmentPlanner::new(dl_segment::plan(100_000, 1), 1);
        let take = |p: &SegmentPlanner| p.next_work(None, STEAL_MIN_HALF, PREEMPT_MIN);
        let age = |p: &mut SegmentPlanner| {
            p.started_at -= Duration::from_secs(5);
            for seg in p.inner.lock().unwrap().active.values_mut() {
                seg.assigned_at -= Duration::from_secs(5);
            }
        };
        assert!(matches!(take(&planner), WorkItem::Assigned { .. }));
        age(&mut planner);
        let WorkItem::Assigned { flushed_cursor, .. } = take(&planner) else {
            panic!("first handoff should be allowed");
        };
        age(&mut planner);
        assert!(matches!(take(&planner), WorkItem::Wait));
        flushed_cursor.store(4096, Ordering::Release);
        assert!(matches!(take(&planner), WorkItem::Assigned { seg, .. } if seg.start == 4096));
    }

    #[tokio::test]
    async fn tail_writer_handles_nested_splits_arriving_in_reverse_order() {
        let dir = tempfile::tempdir().unwrap();
        for (child_end, child_mid) in [(8, 4), (16, 12)] {
            let path = dir.path().join(child_mid.to_string());
            let (writer, _) = dl_io::spawn(SpawnParams {
                path: path.clone(),
                mode: Mode::Segmented {
                    total: 16,
                    validator_hash: 0,
                },
                segments: dl_segment::plan(16, 1),
                journal: None,
            })
            .await
            .unwrap();
            // Two workers can publish their split events in the reverse of planner order.
            for (old_end, split_at) in [(child_end, child_mid), (16, 8)] {
                writer
                    .send(Msg::SplitAt { old_end, split_at })
                    .await
                    .unwrap();
            }
            let mut boundaries = [0, 8, child_mid, 16];
            boundaries.sort_unstable();
            for range in boundaries.windows(2).rev() {
                writer
                    .send(Msg::Chunk {
                        offset: range[0],
                        data: (range[0] as u8..range[1] as u8).collect(),
                    })
                    .await
                    .unwrap();
            }
            let segs = writer.finish().await.unwrap();
            assert!(dl_segment::full_coverage(&segs, 16), "{segs:?}");
            assert_eq!(std::fs::read(path).unwrap(), (0..16).collect::<Vec<u8>>());
        }
    }

    #[test]
    fn planner_preempts_stalled_straggler_from_flushed_cursor() {
        let mut planner = SegmentPlanner::new(
            vec![Segment {
                start: 0,
                end: 100_000,
                written: 0,
            }],
            1,
        );
        let WorkItem::Assigned {
            id: first_id,
            flushed_cursor,
            last_progress_ms,
            preempted,
            stop_at,
            ..
        } = planner.next_work(None, 256 * 1024, Duration::from_millis(200))
        else {
            panic!("expected first assignment");
        };
        // 模拟前 40 KiB 已安全 flush，随后卡住 5 秒（相对 planner 启动时钟推进 5s）
        flushed_cursor.store(40_960, Ordering::Release);
        planner.started_at = Instant::now() - Duration::from_secs(5);
        {
            let mut g = planner.inner.lock().unwrap();
            let entry = g.active.get_mut(&first_id).unwrap();
            entry.assigned_at = Instant::now() - Duration::from_secs(5);
        }
        last_progress_ms.store(0, Ordering::Release);

        // 第 2 个空闲 worker 进场：因总剩余仅 100KB < 2 * 256KB 无法二分窃取，应触发 Step 4 抢占
        match planner.next_work(None, 256 * 1024, Duration::from_millis(200)) {
            WorkItem::Assigned { seg, split, .. } => {
                assert_eq!(seg.start, 40_960);
                assert_eq!(seg.end, 100_000);
                assert_eq!(split, Some((100_000, 40_960)));
                assert!(preempted.load(Ordering::Acquire));
                assert_eq!(stop_at.load(Ordering::Acquire), 40_960);
            }
            _ => panic!("expected straggler preemption"),
        }
    }

    #[test]
    fn pick_mirror_prefers_faster_healthy_mirror() {
        let shared = Shared::new(None, None);
        let mirrors = vec![
            "https://m0.example/f".into(),
            "https://m1.example/f".into(),
            "https://m2.example/f".into(),
        ];
        // 采样每个镜像测速
        assert_eq!(pick_mirror(&shared, &mirrors), 0);
        record_mirror_speed(&shared, 0, 500_000);
        assert_eq!(pick_mirror(&shared, &mirrors), 1);
        record_mirror_speed(&shared, 1, 5_000_000);
        assert_eq!(pick_mirror(&shared, &mirrors), 2);
        record_mirror_speed(&shared, 2, 1_200_000);

        // 所有镜像都有测速后应优先选中最快健康源 1
        assert_eq!(pick_mirror(&shared, &mirrors), 1);
        // 排除 1 时次优应选 2
        assert_eq!(pick_mirror_excluding(&shared, &mirrors, Some(1)), 2);
    }

    #[test]
    fn parse_http_date_handles_standard_formats() {
        // 1994-11-06T08:49:37Z = 784111777
        assert_eq!(
            parse_http_date("Sun, 06 Nov 1994 08:49:37 GMT"),
            Some(784_111_777)
        );
        assert_eq!(
            parse_http_date("Sunday, 06-Nov-94 08:49:37 GMT"),
            Some(784_111_777)
        );
        assert_eq!(
            parse_http_date("Sun Nov  6 08:49:37 1994"),
            Some(784_111_777)
        );
        assert_eq!(
            parse_http_date("Mon, 29 Feb 2024 00:00:00 GMT"),
            Some(1_709_164_800)
        );
        assert_eq!(parse_http_date("Tue, 29 Feb 2023 00:00:00 GMT"), None);
        assert_eq!(parse_http_date("invalid-date"), None);
    }
}
