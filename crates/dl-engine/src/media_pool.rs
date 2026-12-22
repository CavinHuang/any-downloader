//! Admission control shared by HLS and DASH. Shrinking only affects new requests.
use crate::driver::{Ctx, MAX_SEGMENTS};
use dl_error::ErrorKind;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::{sync::Notify, time::Instant};

struct Window {
    limit: usize,
    initial: usize,
    ceiling: usize,
    active: usize,
    peak: usize,
    since: Instant,
    bytes: u64,
    samples: usize,
    baseline: Option<(usize, f64)>,
    blocked_until: Instant,
    next_growth: Instant,
}

impl Window {
    fn new(initial: usize, adaptive: bool, now: Instant) -> Self {
        let initial = initial.clamp(1, MAX_SEGMENTS);
        let ceiling = if adaptive && initial > 1 {
            MAX_SEGMENTS
        } else {
            initial
        };
        Self {
            limit: initial,
            initial,
            ceiling,
            active: 0,
            peak: 0,
            since: now,
            bytes: 0,
            samples: 0,
            baseline: None,
            blocked_until: now,
            next_growth: now,
        }
    }

    fn reset(&mut self, now: Instant) {
        self.since = now;
        self.bytes = 0;
        self.samples = 0;
        self.peak = 0;
    }

    fn success(&mut self, now: Instant, bytes: u64, limited: bool) {
        if limited {
            self.limit = self.limit.min(self.initial);
            self.baseline = None;
            self.reset(now);
            return;
        }
        if now < self.next_growth {
            return;
        }
        self.peak = self.peak.max(self.active);
        self.bytes += bytes;
        self.samples += 1;
        let elapsed = now.duration_since(self.since);
        // Sample a full wave for small fragments. Long fragments should not
        // have to finish an entire wave before the first adjustment.
        if elapsed < Duration::from_millis(60)
            || (self.samples < self.limit && elapsed < Duration::from_millis(450))
            || self.samples < self.limit.min(4)
        {
            return;
        }
        let saturated = self.peak >= self.limit;
        let rate = self.bytes as f64 / elapsed.as_secs_f64();
        self.reset(now);
        if let Some((previous, speed)) = self.baseline.take() {
            if rate < speed * 1.08 {
                // Roll back an unproductive increase and periodically re-evaluate.
                self.limit = previous;
                self.next_growth = now + Duration::from_secs(4);
                self.reset(self.next_growth);
                return;
            }
        }
        if self.limit < self.ceiling && saturated {
            self.baseline = Some((self.limit, rate));
            self.limit = (self.limit + self.limit.div_ceil(2)).min(self.ceiling);
            tracing::debug!(limit = self.limit, rate, "media concurrency increased");
        }
    }

    fn pressure(&mut self, now: Instant, retry: Duration) {
        // Concurrent failures from a single burst count as one congestion signal.
        if now >= self.blocked_until {
            self.limit = self.limit.div_ceil(2);
            tracing::debug!(limit = self.limit, ?retry, "media concurrency reduced");
        }
        self.blocked_until = self.blocked_until.max(now + retry);
        self.next_growth = self.blocked_until + Duration::from_secs(1);
        self.baseline = None;
        self.reset(self.next_growth);
    }
}

pub(crate) struct MediaPool {
    state: Mutex<Window>,
    pub stop: tokio_util::sync::CancellationToken,
    changed: Notify,
}

impl MediaPool {
    pub async fn new(ctx: &Ctx) -> Arc<Self> {
        let adaptive = ctx
            .engine
            .get_setting("auto_speed_up")
            .await
            .ok()
            .flatten()
            .as_deref()
            != Some("off");
        let state = Window::new(ctx.opts.segments, adaptive, Instant::now());
        Arc::new(Self {
            stop: ctx.cancel.child_token(),
            state: Mutex::new(state),
            changed: Notify::new(),
        })
    }

    pub fn workers(&self) -> usize {
        self.state.lock().unwrap().ceiling
    }

    async fn acquire(&self, limiter: &dl_throttle::Limiter) -> Slot<'_> {
        loop {
            let changed = self.changed.notified();
            let limited = limiter.is_limited();
            let until = {
                let mut state = self.state.lock().unwrap();
                if limited {
                    state.limit = state.limit.min(state.initial);
                }
                if state.blocked_until > Instant::now() {
                    Some(state.blocked_until)
                } else if state.active < state.limit {
                    state.active += 1;
                    return Slot(self);
                } else {
                    None
                }
            };
            if let Some(deadline) = until {
                tokio::time::sleep_until(deadline).await;
            } else {
                changed.await;
            }
        }
    }

    pub async fn fetch(
        &self,
        ctx: &Ctx,
        url: &str,
        range: Option<(u64, u64)>,
    ) -> Result<(Slot<'_>, Vec<u8>), ErrorKind> {
        for attempt in 0..6 {
            let slot = self.acquire(&ctx.limiter).await;
            let client = ctx.preferred();
            match crate::hls::fetch_segment_bytes(ctx, client, url, range).await {
                Ok(bytes) => return Ok((slot, bytes)),
                Err(err) => {
                    slot.failure(&err);
                    drop(slot);
                    let switched = std::ptr::eq(client, &ctx.client) && ctx.fallback(url, &err);
                    let protocol_error = matches!(
                        err,
                        ErrorKind::Http {
                            status: 421 | 505,
                            ..
                        }
                    );
                    if attempt == 5
                        || (protocol_error && !switched)
                        || (!err.is_retryable() && !switched)
                    {
                        return Err(err);
                    }
                    if !protocol_error {
                        tokio::time::sleep(Duration::from_secs(1 << attempt.min(4))).await;
                    }
                }
            }
        }
        unreachable!()
    }
}

pub(crate) struct Slot<'a>(&'a MediaPool);

impl Slot<'_> {
    pub fn success(&self, bytes: u64, limited: bool) {
        self.0
            .state
            .lock()
            .unwrap()
            .success(Instant::now(), bytes, limited);
    }

    pub fn failure(&self, err: &ErrorKind) {
        let wait = match err {
            ErrorKind::Http {
                status: 429 | 503,
                retry_after_secs,
            } => Duration::from_secs(retry_after_secs.unwrap_or(1).clamp(1, 3600)),
            ErrorKind::NetworkConnectionReset | ErrorKind::NetworkConnectTimeout => {
                Duration::from_millis(250)
            }
            _ => return,
        };
        self.0.state.lock().unwrap().pressure(Instant::now(), wait);
    }
}

impl Drop for Slot<'_> {
    fn drop(&mut self) {
        self.0.state.lock().unwrap().active -= 1;
        self.0.changed.notify_waiters();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{DownloadOptions, Engine};
    use std::sync::atomic::AtomicBool;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    #[test]
    fn scale_up_plateau_and_pressure_recovery() {
        let start = Instant::now();
        let mut w = Window::new(8, true, start);
        let report = |w: &mut Window, sec, size| {
            w.active = w.limit;
            for _ in 0..4 {
                w.success(start + Duration::from_secs(sec), size, false);
            }
        };
        report(&mut w, 1, 1000);
        assert_eq!(w.limit, 12);
        report(&mut w, 2, 1500);
        assert_eq!(w.limit, 18);
        report(&mut w, 3, 1500);
        assert_eq!(w.limit, 12);
        let now = start + Duration::from_secs(4);
        w.pressure(now, Duration::from_secs(2));
        w.pressure(now, Duration::from_secs(3));
        assert_eq!(w.limit, 6);
        assert_eq!(w.blocked_until, now + Duration::from_secs(3));
        report(&mut w, 7, 2000);
        assert_eq!(w.limit, 6);
        report(&mut w, 9, 2000);
        assert_eq!(w.limit, 9);
        w.success(start + Duration::from_secs(10), 100, true);
        assert_eq!(w.limit, 8);
        assert_eq!(Window::new(1, true, start).ceiling, 1);
        assert_eq!(Window::new(8, false, start).ceiling, 8);
    }

    #[tokio::test]
    async fn cooldown_blocks_new_requests_and_dropped_slots_release_capacity() {
        let pool = MediaPool {
            state: Mutex::new(Window::new(2, true, Instant::now())),
            stop: tokio_util::sync::CancellationToken::new(),
            changed: Notify::new(),
        };
        let limiter = dl_throttle::Limiter::unlimited();
        let first = pool.acquire(&limiter).await;
        let second = pool.acquire(&limiter).await;
        let start = Instant::now();
        first.failure(&ErrorKind::Http {
            status: 429,
            retry_after_secs: Some(2),
        });
        drop(first);
        drop(second);
        assert_eq!(pool.state.lock().unwrap().limit, 1);
        assert!(pool.state.lock().unwrap().blocked_until >= start + Duration::from_secs(2));
        assert!(
            tokio::time::timeout(Duration::from_millis(20), pool.acquire(&limiter))
                .await
                .is_err()
        );
        pool.state.lock().unwrap().blocked_until = Instant::now();
        let slot = pool.acquire(&limiter).await;
        assert!(
            tokio::time::timeout(Duration::from_millis(20), pool.acquire(&limiter))
                .await
                .is_err()
        );
        drop(slot);
        assert_eq!(pool.state.lock().unwrap().active, 0);
    }

    #[tokio::test]
    async fn h2_multiplexes_then_retries_421_on_http1() {
        tokio::time::timeout(Duration::from_secs(8), async {
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let url = format!("http://{}/seg", listener.local_addr().unwrap());
            let server = tokio::spawn(async move {
                let (socket, _) = listener.accept().await.unwrap();
                let mut conn = h2::server::handshake(socket).await.unwrap();
                // Hold both streams open before replying. A serial client cannot pass.
                let (_, first) = conn.accept().await.unwrap().unwrap();
                let (_, second) = conn.accept().await.unwrap().unwrap();
                for mut stream in [first, second] {
                    let mut body = stream
                        .send_response(http::Response::new(()), false)
                        .unwrap();
                    body.send_data(bytes::Bytes::from_static(b"media"), true)
                        .unwrap();
                }
                let (_, mut rejected) = conn.accept().await.unwrap().unwrap();
                rejected
                    .send_response(
                        http::Response::builder().status(421).body(()).unwrap(),
                        true,
                    )
                    .unwrap();
                let (mut tcp, _) = tokio::select! {
                    extra = conn.accept() => panic!("unexpected stream: {:?}", extra.is_some()),
                    next = listener.accept() => next.unwrap(),
                };
                let mut request = Vec::new();
                while !request.ends_with(b"\r\n\r\n") {
                    request.push(tcp.read_u8().await.unwrap());
                }
                assert!(request.starts_with(b"GET /seg HTTP/1.1"));
                tcp.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 5\r\n\r\nmedia")
                    .await
                    .unwrap();
            });
            let dir = tempfile::tempdir().unwrap();
            let ctx = Ctx {
                engine: Engine::open(&dir.path().join("tasks.db")).await.unwrap(),
                opts: DownloadOptions::default(),
                client: reqwest::Client::builder()
                    .no_proxy()
                    .http2_prior_knowledge()
                    .build()
                    .unwrap(),
                http1: dl_net::build_worker_client(Some("direct")).unwrap(),
                force_http1: Arc::new(AtomicBool::new(false)),
                limiter: dl_throttle::Limiter::unlimited(),
                cancel: tokio_util::sync::CancellationToken::new(),
                task_id: "test".into(),
                url: url.clone(),
                task_headers: Default::default(),
                checksum: None,
                postprocess: vec![],
            };
            let pool = MediaPool::new(&ctx).await;
            let (a, b) = tokio::join!(pool.fetch(&ctx, &url, None), pool.fetch(&ctx, &url, None));
            assert_eq!(a.unwrap().1, b"media");
            assert_eq!(b.unwrap().1, b"media");
            assert_eq!(pool.fetch(&ctx, &url, None).await.unwrap().1, b"media");
            server.await.unwrap();
        })
        .await
        .expect("multiplexing or fallback stalled");
    }
}
