use dl_engine::{DownloadOptions, Engine};
use dl_model::{CreateTask, TaskStatus};
use std::sync::{
    atomic::{AtomicUsize, Ordering::Relaxed},
    Arc,
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    time::{sleep, Duration, Instant},
};
const TOTAL: usize = 64 * 1024 * 1024;

async fn serve(mut s: tokio::net::TcpStream, requests: Arc<AtomicUsize>) -> Option<()> {
    let mut buf = [0; 8192];
    let mut k = 0;
    while !buf[..k].ends_with(b"\r\n\r\n") {
        let r = s.read(&mut buf[k..]).await.ok()?;
        if r == 0 {
            return None;
        }
        k += r;
    }
    requests.fetch_add(1, Relaxed);
    let req = String::from_utf8_lossy(&buf[..k]).to_ascii_lowercase();
    let (a, b) = req
        .lines()
        .find_map(|x| x.strip_prefix("range: bytes="))
        .unwrap_or("0-")
        .split_once('-')?;
    let a = a.parse::<usize>().ok()?;
    let b = b.parse::<usize>().unwrap_or(TOTAL - 1);
    let len = b - a + 1;
    sleep(Duration::from_millis(80)).await;
    s.write_all(format!("HTTP/1.1 206 Partial Content\r\nContent-Length: {len}\r\nContent-Range: bytes {a}-{b}/{TOTAL}\r\nETag: \"test\"\r\nConnection: close\r\n\r\n").as_bytes()).await.ok()?;
    let data = vec![42; 65536];
    let start = Instant::now();
    for i in (0..len).step_by(data.len()) {
        tokio::time::sleep_until(start + Duration::from_secs_f64(i as f64 / 2_097_152.)).await;
        s.write_all(&data[..(len - i).min(data.len())]).await.ok()?;
    }
    Some(())
}

/// Run with cargo test -p dl-engine --test local_speed_diag -- --ignored --nocapture
/// Keep timing out of CI assertions. The server simulates 80 ms latency and 2 MiB/s per connection.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "local HTTP throughput benchmark"]
async fn compare_fixed_and_adaptive_concurrency() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let requests = Arc::new(AtomicUsize::new(0));
    let counter = requests.clone();
    let server = tokio::spawn(async move {
        while let Ok((stream, _)) = listener.accept().await {
            tokio::spawn(serve(stream, counter.clone()));
        }
    });
    let db = tempfile::tempdir().unwrap();
    let engine = Engine::open(&db.path().join("tasks.db")).await.unwrap();
    for (label, mode) in [("fixed", "off"), ("adaptive", "on"), ("warm", "on")] {
        engine.set_setting("auto_speed_up", mode).await.unwrap();
        let out = tempfile::tempdir().unwrap();
        let task = engine
            .create_task(CreateTask::of(format!("http://{addr}/{label}.bin")))
            .await
            .unwrap();
        let opts = DownloadOptions {
            dir: out.path().to_owned(),
            segments: 8,
            proxy: Some("direct".into()),
            ..Default::default()
        };
        requests.store(0, Relaxed);
        let started = Instant::now();
        let done = tokio::time::timeout(Duration::from_secs(30), engine.download(&task.id, opts))
            .await
            .unwrap()
            .unwrap();
        let seconds = started.elapsed().as_secs_f64();
        assert_eq!(done.status, TaskStatus::Done);
        let data = std::fs::read(out.path().join(format!("{label}.bin"))).unwrap();
        assert_eq!(data.len(), TOTAL);
        assert!(data.iter().all(|b| *b == 42));
        println!(
            "{label}: {seconds:.3}s, {:.2} MiB/s, {} requests",
            64. / seconds,
            requests.load(Relaxed)
        );
    }
    server.abort();
}
