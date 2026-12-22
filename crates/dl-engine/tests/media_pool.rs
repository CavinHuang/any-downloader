//! Offline test of the complete HLS and DASH pipelines against the same delayed origin.
use dl_engine::{DownloadOptions, Engine};
use dl_model::{CreateTask, TaskStatus};
use std::sync::{
    atomic::{AtomicUsize, Ordering::SeqCst},
    Arc,
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    time::{Duration, Instant},
};

const COUNT: usize = 192;
const INITIAL: usize = 8;

fn segment(index: u8) -> Vec<u8> {
    let mut data = vec![index; 16384];
    if index == 0 {
        data[..12].copy_from_slice(b"\x00\x00\x00\x18ftypiso5");
    }
    data
}

fn playlist() -> String {
    let mut text = String::from(
        "#EXTM3U\n#EXT-X-VERSION:6\n#EXT-X-TARGETDURATION:1\n#EXT-X-MAP:URI=\"0.m4s\"\n",
    );
    for i in 1..=COUNT {
        text.push_str(&format!("#EXTINF:1,\n{i}.m4s\n"));
    }
    text + "#EXT-X-ENDLIST\n"
}

async fn serve(
    mut stream: tokio::net::TcpStream,
    active: Arc<AtomicUsize>,
    peak: Arc<AtomicUsize>,
) -> std::io::Result<()> {
    let mut head = Vec::new();
    while !head.ends_with(b"\r\n\r\n") && head.len() < 8192 {
        head.push(stream.read_u8().await?);
    }
    let req = String::from_utf8_lossy(&head);
    let path = req.split_whitespace().nth(1).unwrap();
    let body = if path.ends_with(".m3u8") {
        playlist().into_bytes()
    } else if path.ends_with(".mpd") {
        format!(r#"<MPD type="static" mediaPresentationDuration="PT{COUNT}S"><Period>
        <AdaptationSet mimeType="video/mp4">
        <SegmentTemplate initialization="0.m4s" media="$Number$.m4s" timescale="1" duration="1" startNumber="1"/>
        <Representation id="1" bandwidth="1024000" width="1280" height="720"/>
        </AdaptationSet></Period></MPD>"#).into_bytes()
    } else {
        let index: u8 = path
            .trim_start_matches('/')
            .trim_end_matches(".m4s")
            .parse()
            .unwrap();
        peak.fetch_max(active.fetch_add(1, SeqCst) + 1, SeqCst);
        tokio::time::sleep(Duration::from_millis(55)).await;
        active.fetch_sub(1, SeqCst);
        segment(index)
    };
    stream
        .write_all(
            format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            )
            .as_bytes(),
        )
        .await?;
    stream.write_all(&body).await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn adaptive_video_pool_scales_and_preserves_order() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let peak = Arc::new(AtomicUsize::new(0));
    let counter = peak.clone();
    let server = tokio::spawn(async move {
        let active = Arc::new(AtomicUsize::new(0));
        while let Ok((stream, _)) = listener.accept().await {
            tokio::spawn(serve(stream, active.clone(), counter.clone()));
        }
    });
    let db = tempfile::tempdir().unwrap();
    let engine = Engine::open(&db.path().join("tasks.db")).await.unwrap();
    for suffix in ["m3u8", "mpd"] {
        for (mode, segments) in [("off", 16), ("on", INITIAL)] {
            engine.set_setting("auto_speed_up", mode).await.unwrap();
            let out = tempfile::tempdir().unwrap();
            let task = engine
                .create_task(CreateTask {
                    filename: Some("video.mp4".into()),
                    ..CreateTask::of(format!("http://{addr}/{mode}.{suffix}"))
                })
                .await
                .unwrap();
            let opts = DownloadOptions {
                dir: out.path().to_owned(),
                segments,
                proxy: Some("direct".into()),
                ..Default::default()
            };
            peak.store(0, SeqCst);
            let start = Instant::now();
            let done =
                tokio::time::timeout(Duration::from_secs(15), engine.download(&task.id, opts))
                    .await
                    .unwrap()
                    .unwrap();
            assert_eq!(done.status, TaskStatus::Done);
            let max = peak.load(SeqCst);
            println!(
                "{suffix} adaptive={mode} peak={max} elapsed={:?}",
                start.elapsed()
            );
            if mode == "off" {
                assert!(max <= segments);
            } else {
                assert!((INITIAL + 1..=32).contains(&max));
            }
            let data = std::fs::read(out.path().join("video.mp4")).unwrap();
            assert_eq!(data.len(), (COUNT + 1) * 16384);
            for (i, chunk) in data.chunks_exact(16384).enumerate() {
                assert_eq!(chunk, segment(i as u8));
            }
        }
    }
    server.abort();
}
