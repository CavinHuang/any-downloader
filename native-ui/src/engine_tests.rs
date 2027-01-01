use super::service::{Action, Record, Service};
use dl_engine::Engine;
use dl_ipc::ConfirmHandler;
use dl_ipc::http_bridge::HttpBridgeServer;
use dl_testserver::{Options, Server, Source};
use std::future::Future;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

fn wait_for(service: &Service, status: usize) -> Record {
    let start = Instant::now();
    let mut seen = Vec::new();
    while start.elapsed() < Duration::from_secs(25) {
        let (records, notice, _) = service.drain();
        if let Some(text) = notice {
            eprintln!("{text}");
        }
        for record in records {
            if record.status == status {
                return record;
            }
            seen.push(record);
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    panic!("missing status {status}, saw {seen:?}");
}

fn run_job<T, F, Fut>(service: &Service, f: F) -> T
where
    T: Send + 'static,
    F: FnOnce(Engine) -> Fut + Send + 'static,
    Fut: Future<Output = T> + Send + 'static,
{
    let (tx, rx) = std::sync::mpsc::channel();
    service
        .send(Action::Job(Box::new(move |engine| {
            drop(tokio::spawn(async move {
                let res = f(engine).await;
                let _ = tx.send(res);
            }));
        })))
        .unwrap();
    rx.recv_timeout(Duration::from_secs(15)).unwrap()
}

async fn send_raw_http(port: u16, raw: &[u8]) -> String {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
    stream.write_all(raw).await.unwrap();
    let mut buf = Vec::new();
    stream.read_to_end(&mut buf).await.unwrap();
    String::from_utf8_lossy(&buf).into_owned()
}

#[test]
fn restart_resume_and_verify_range_download() {
    let root = tempfile::tempdir().unwrap();
    let output = root.path().join("下载");
    let data: Vec<u8> = (0..4_000_000).map(|i| (i % 251) as u8).collect();
    let server = Server::start(
        Source::mem(data.clone()),
        Options {
            kill_first_range_after: Some(131072),
            ..Options::default()
        },
    )
    .unwrap();
    let service = Service::start(root.path().to_owned());
    let url = server.url();
    service
        .send(Action::Add {
            urls: vec![url.clone(), url],
            dir: output.display().to_string(),
            paused: true,
        })
        .unwrap();
    let paused = wait_for(&service, 3);
    assert!(!output.join("file").exists());
    let other = Service::start(root.path().to_owned());
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        if let Some(msg) = other.drain().1 {
            assert!(msg.contains("实例"), "{msg}");
            break;
        }
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(20));
    }
    drop(other);
    drop(service);
    let service = Service::start(root.path().to_owned());
    let restored = wait_for(&service, 3);
    assert_eq!(restored.id, paused.id);
    service
        .send(Action::Control {
            id: restored.id,
            next: 1,
        })
        .unwrap();
    let done = wait_for(&service, 4);
    assert_eq!(done.id, paused.id);
    assert_eq!(done.percent, 100);
    assert_eq!(std::fs::read(output.join("file")).unwrap(), data);
    drop(service);
    let service = Service::start(root.path().to_owned());
    assert_eq!(wait_for(&service, 4).id, paused.id);
    assert!(service.drain().0.is_empty());
    server.stop();
}

#[test]
fn retry_after_missing_resource() {
    let root = tempfile::tempdir().unwrap();
    let server = Server::start_mem(vec![42; 16384]).unwrap();
    let service = Service::start(root.path().to_owned());
    service
        .send(Action::Add {
            urls: vec![format!("http://{}/missing", server.addr)],
            dir: root.path().display().to_string(),
            paused: false,
        })
        .unwrap();
    let failed = wait_for(&service, 5);
    assert!(!failed.error.is_empty());
    service
        .send(Action::Control {
            id: failed.id.clone(),
            next: 1,
        })
        .unwrap();
    assert_eq!(wait_for(&service, 5).id, failed.id);
    server.stop();
}

#[test]
fn cancel_paused_task_without_contacting_server() {
    let root = tempfile::tempdir().unwrap();
    let service = Service::start(root.path().to_owned());
    service
        .send(Action::Add {
            urls: vec!["http://127.0.0.1:1/later.bin".into()],
            dir: root.path().display().to_string(),
            paused: true,
        })
        .unwrap();
    let task = wait_for(&service, 3);
    service
        .send(Action::Control {
            id: task.id.clone(),
            next: 6,
        })
        .unwrap();
    assert_eq!(wait_for(&service, 6).id, task.id);
    assert!(!root.path().join("later.bin").exists());
}

#[test]
fn settings_persist_and_apply_to_engine() {
    let root = tempfile::tempdir().unwrap();
    let custom_dir = root.path().join("custom-dl").display().to_string();
    let pairs = vec![
        ("default_dir", custom_dir.clone()),
        ("max_concurrent", "3".to_string()),
        ("segments", "12".to_string()),
        ("global_bps", "2097152".to_string()),
        ("proxy_mode", "direct".to_string()),
        ("proxy", "http://127.0.0.1:7890".to_string()),
        ("conflict", "skip".to_string()),
        ("preserve_mtime", "off".to_string()),
        ("yt_dlp_quality", "1080p".to_string()),
        ("yt_dlp_subs", "on".to_string()),
        ("yt_dlp_meta", "on".to_string()),
        ("gpui_dark", "on".to_string()),
        ("gpui_compact", "on".to_string()),
    ];

    let service = Service::start(root.path().to_owned());
    let save_pairs = pairs.clone();
    run_job(&service, move |engine| async move {
        for (k, v) in save_pairs {
            engine.set_setting(k, &v).await.unwrap();
        }
        engine.set_global_rate_override(2_097_152);
    });
    drop(service);

    let service = Service::start(root.path().to_owned());
    run_job(&service, move |engine| async move {
        for (k, expected) in pairs {
            assert_eq!(
                engine.get_setting(k).await.unwrap().as_deref(),
                Some(expected.as_str()),
                "setting {k} did not persist"
            );
        }
        assert_eq!(
            engine.effective_proxy().await.unwrap().as_deref(),
            Some("direct")
        );
        let opts = engine.download_options_from_settings().await.unwrap();
        assert_eq!(opts.dir, std::path::PathBuf::from(&custom_dir));
        assert_eq!(opts.segments, 12);
        assert_eq!(opts.global_bps, Some(2_097_152));
        assert!(!opts.preserve_mtime);
        assert_eq!(format!("{:?}", opts.conflict), "Skip");
    });
}

#[test]
fn task_advanced_ops_rename_url_priority_checksum_and_safe_remove() {
    let root = tempfile::tempdir().unwrap();
    let output = root.path().join("out");
    let data: Vec<u8> = (0..65_536).map(|i| ((i * 31) % 251) as u8).collect();
    let server = Server::start_mem(data.clone()).unwrap();
    let service = Service::start(root.path().to_owned());

    service
        .send(Action::Add {
            urls: vec!["http://127.0.0.1:1/old.bin".into()],
            dir: output.display().to_string(),
            paused: true,
        })
        .unwrap();
    let paused = wait_for(&service, 3);
    let task_id = paused.id.clone();
    let new_url = server.url();
    run_job(&service, move |engine| async move {
        engine.rename_task(&task_id, "renamed.bin").await.unwrap();
        engine.update_task_url(&task_id, &new_url).await.unwrap();
        engine.set_priority(&task_id, 1).await.unwrap();
    });
    service.send(Action::Resync).unwrap();
    service
        .send(Action::Control {
            id: paused.id.clone(),
            next: 1,
        })
        .unwrap();

    let done = wait_for(&service, 4);
    assert_eq!(done.id, paused.id);
    assert_eq!(done.name, "renamed.bin");
    let final_path = output.join("renamed.bin");
    assert_eq!(std::fs::read(&final_path).unwrap(), data);

    let expected_sha = dl_engine::checksum::compute_file_hash(&final_path, "sha256").unwrap();
    let check_id = paused.id.clone();
    let got_sha = run_job(&service, move |engine| async move {
        let hash = engine
            .compute_task_checksum(&check_id, "sha256")
            .await
            .unwrap();
        assert!(engine.remove(&check_id).await.unwrap());
        assert!(engine.get_task(&check_id).await.unwrap().is_none());
        hash
    });
    assert_eq!(got_sha, expected_sha);
    service.send(Action::Forget(paused.id)).unwrap();
    assert_eq!(std::fs::read(&final_path).unwrap(), data);

    let queue_dir = output.display().to_string();
    run_job(&service, move |engine| async move {
        let _ = engine.pause_queue().await.unwrap();
        let mut req_a = dl_model::CreateTask::of("http://127.0.0.1:1/a.bin");
        req_a.dir = Some(queue_dir.clone());
        let mut req_b = dl_model::CreateTask::of("http://127.0.0.1:1/b.bin");
        req_b.dir = Some(queue_dir);
        let _a = engine.create_task(req_a).await.unwrap();
        let b = engine.create_task(req_b).await.unwrap();
        engine.reorder_queue(&b.id, "top").await.unwrap();
    });
    server.stop();
}

#[test]
fn local_page_sniff_and_hls_download() {
    // Prefix each 188-byte packet with MPEG-TS sync byte 0x47 so dl-engine's magic check passes.
    let seg0: Vec<u8> = (0..188 * 80)
        .map(|i| if i % 188 == 0 { 0x47 } else { (i % 199) as u8 })
        .collect();
    let seg1: Vec<u8> = (0..188 * 80)
        .map(|i| {
            if i % 188 == 0 {
                0x47
            } else {
                ((i + 73) % 233) as u8
            }
        })
        .collect();
    let mut expected = Vec::with_capacity(seg0.len() + seg1.len());
    expected.extend_from_slice(&seg0);
    expected.extend_from_slice(&seg1);

    let rt = tokio::runtime::Runtime::new().unwrap();
    let listener = rt.block_on(TcpListener::bind(("127.0.0.1", 0))).unwrap();
    let port = listener.local_addr().unwrap().port();
    let s0 = seg0.clone();
    let s1 = seg1.clone();
    let server_task = rt.spawn(async move {
        let html = b"<video src=\"/clip.mp4\"></video><a href=\"/list.m3u8\">stream</a>";
        let m3u8 =
            b"#EXTM3U\n#EXT-X-VERSION:3\n#EXT-X-TARGETDURATION:4\n#EXTINF:2.0,\n/seg0.ts\n#EXTINF:2.0,\n/seg1.ts\n#EXT-X-ENDLIST\n";
        while let Ok((mut sock, _)) = listener.accept().await {
            let s0 = s0.clone();
            let s1 = s1.clone();
            drop(tokio::spawn(async move {
                let mut buf = [0u8; 4096];
                let n = sock.read(&mut buf).await.unwrap_or(0);
                if n == 0 {
                    return;
                }
                let req = String::from_utf8_lossy(&buf[..n]);
                let path = req
                    .lines()
                    .next()
                    .and_then(|l| l.split_whitespace().nth(1))
                    .unwrap_or("/");
                let (status, ctype, body): (&str, &str, &[u8]) = match path {
                    "/page.html" => ("200 OK", "text/html", html),
                    "/list.m3u8" => ("200 OK", "application/vnd.apple.mpegurl", m3u8),
                    "/seg0.ts" => ("200 OK", "video/mp2t", &s0),
                    "/seg1.ts" => ("200 OK", "video/mp2t", &s1),
                    _ => ("404 Not Found", "text/plain", b"missing"),
                };
                let head = format!(
                    "HTTP/1.1 {status}\r\nContent-Type: {ctype}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let _ = sock.write_all(head.as_bytes()).await;
                let _ = sock.write_all(body).await;
            }));
        }
    });

    let page_url = format!("http://127.0.0.1:{port}/page.html");
    let sniffed = rt.block_on(async {
        let client = dl_net::build_client(Some(dl_net::DIRECT_PROXY)).unwrap();
        dl_net::page_sniff::sniff_page(&client, &page_url)
            .await
            .unwrap()
    });
    assert!(
        sniffed.iter().any(|i| i.url.ends_with("/clip.mp4")),
        "missing clip.mp4 in {sniffed:?}"
    );
    assert!(
        sniffed.iter().any(|i| i.url.ends_with("/list.m3u8")),
        "missing list.m3u8 in {sniffed:?}"
    );

    let root = tempfile::tempdir().unwrap();
    let output = root.path().join("hls-out");
    let service = Service::start(root.path().to_owned());
    service
        .send(Action::Add {
            urls: vec![format!("http://127.0.0.1:{port}/list.m3u8")],
            dir: output.display().to_string(),
            paused: false,
        })
        .unwrap();
    let done = wait_for(&service, 4);
    let merged = output.join(&done.name);
    assert_eq!(std::fs::read(&merged).unwrap(), expected);

    server_task.abort();
    drop(service);
    drop(rt);
}

#[test]
fn http_bridge_security_and_confirmation_flow() {
    let root = tempfile::tempdir().unwrap();
    let isolated_dir = root.path().join("isolated-dl");
    let attacker_dir = root.path().join("attacker-dl");
    let rt = tokio::runtime::Runtime::new().unwrap();
    let token = uuid::Uuid::new_v4().to_string();
    let captured = Arc::new(Mutex::new(Vec::new()));
    let captured_cb = Arc::clone(&captured);

    let (engine, srv, port) = rt.block_on(async {
        let engine = Engine::open(&root.path().join("bridge.sqlite"))
            .await
            .unwrap();
        let confirm: ConfirmHandler = Arc::new(move |batch| {
            let pending = crate::bridge::validate_batch(batch)?;
            captured_cb.lock().unwrap().push(pending);
            Ok(())
        });
        let srv = HttpBridgeServer::start_with_confirmation(
            engine.clone(),
            0,
            Some(token.clone()),
            Some(confirm),
        )
        .await
        .unwrap();
        let port = srv.state.port;
        (engine, srv, port)
    });

    rt.block_on(async {
        // 1. Disallowed web origin -> 403
        let evil = send_raw_http(
            port,
            b"GET /health HTTP/1.1\r\nHost: 127.0.0.1\r\nOrigin: https://evil.example\r\nContent-Length: 0\r\n\r\n",
        )
        .await;
        assert!(evil.starts_with("HTTP/1.1 403 Forbidden"), "{evil}");

        // 2. Missing/wrong token -> 401
        let unauth = send_raw_http(
            port,
            b"GET /health HTTP/1.1\r\nHost: 127.0.0.1\r\nOrigin: chrome-extension://test\r\nX-ADL-Token: wrong\r\nContent-Length: 0\r\n\r\n",
        )
        .await;
        assert!(unauth.starts_with("HTTP/1.1 401 Unauthorized"), "{unauth}");

        // 3. Valid /sniff/report records item and updates last_seen_at
        let sniff_body = br#"{"url":"https://cdn.example.test/video.m3u8","kind":"hls","filename":"video.mp4"}"#;
        let sniff_req = format!(
            "POST /sniff/report HTTP/1.1\r\nHost: 127.0.0.1\r\nOrigin: chrome-extension://test\r\nX-ADL-Token: {token}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{}",
            sniff_body.len(),
            String::from_utf8_lossy(sniff_body)
        );
        let sniff_resp = send_raw_http(port, sniff_req.as_bytes()).await;
        assert!(sniff_resp.starts_with("HTTP/1.1 200 OK"), "{sniff_resp}");
        assert_eq!(srv.state.items().len(), 1);
        assert!(srv.state.last_seen_at().is_some());

        // 4. Reject unsafe filename, custom proxy, and postprocess instructions
        let rejected_payloads = [
            serde_json::json!({
                "v": 1, "id": 1, "method": "task.confirm",
                "params": { "downloads": [{ "url": "https://cdn.example.test/a.bin", "filename": "../escape.txt" }] }
            }),
            serde_json::json!({
                "v": 1, "id": 2, "method": "task.confirm",
                "params": { "downloads": [{ "url": "https://cdn.example.test/a.bin", "proxy": "http://127.0.0.1:9999" }] }
            }),
            serde_json::json!({
                "v": 1, "id": 3, "method": "task.confirm",
                "params": { "downloads": [{ "url": "https://cdn.example.test/a.bin", "postprocess": [{ "algo": "isaac64-xor", "seed": "1" }] }] }
            }),
        ];
        for payload in rejected_payloads {
            let body = payload.to_string();
            let req = format!(
                "POST /rpc HTTP/1.1\r\nHost: 127.0.0.1\r\nOrigin: chrome-extension://test\r\nX-ADL-Token: {token}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
                body.len()
            );
            let resp = send_raw_http(port, req.as_bytes()).await;
            assert!(resp.contains(r#""ok":false"#), "expected reject for {body}: {resp}");
        }
        assert!(captured.lock().unwrap().is_empty());

        // 5. Valid batch waits for manual confirmation and ignores attacker-supplied dir
        let valid_body = serde_json::json!({
            "v": 1,
            "id": 4,
            "method": "task.confirm",
            "params": {
                "dir": attacker_dir.display().to_string(),
                "downloads": [{
                    "url": "https://cdn.example.test/ok.bin",
                    "filename": "ok.bin",
                    "dir": attacker_dir.display().to_string()
                }],
                "documents": [{
                    "filename": "note.md",
                    "mime": "text/markdown",
                    "content": "# Hello",
                    "source_url": "https://cdn.example.test/post",
                    "dir": attacker_dir.display().to_string()
                }]
            }
        })
        .to_string();
        let req = format!(
            "POST /rpc HTTP/1.1\r\nHost: 127.0.0.1\r\nOrigin: chrome-extension://test\r\nX-ADL-Token: {token}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{valid_body}",
            valid_body.len()
        );
        let resp = send_raw_http(port, req.as_bytes()).await;
        assert!(resp.contains(r#""pending":true"#), "{resp}");
        assert!(engine.list_tasks(None).await.unwrap().is_empty());

        let pending = captured.lock().unwrap().pop().unwrap();
        let target_dir =
            crate::bridge::resolve_local_dir(&isolated_dir.display().to_string()).unwrap();
        for mut task in pending.downloads {
            task.dir = Some(target_dir.clone());
            engine.create_task(task).await.unwrap();
        }
        for mut doc in pending.documents {
            doc.dir = Some(target_dir.clone());
            engine.create_content_task(doc).await.unwrap();
        }
        assert_eq!(engine.list_tasks(None).await.unwrap().len(), 2);
        assert!(isolated_dir.join("note.md").exists());
        assert!(!attacker_dir.join("note.md").exists());

        srv.stop();
    });
}

#[test]
fn name_collision_rename_and_skip_policies() {
    let root = tempfile::tempdir().unwrap();
    let out = root.path().join("collision-out");
    std::fs::create_dir_all(&out).unwrap();
    let data: Vec<u8> = (0..32_768).map(|i| ((i * 17) % 251) as u8).collect();
    let mut map = std::collections::HashMap::new();
    map.insert("/dup.bin".to_string(), data.clone());
    map.insert("/keep.bin".to_string(), data.clone());
    let server = Server::start(Source::mem_map(map), Options::default()).unwrap();
    let service = Service::start(root.path().to_owned());

    let dup_url = format!("http://{}/dup.bin", server.addr);
    let keep_url = format!("http://{}/keep.bin", server.addr);
    let out_str = out.display().to_string();

    // 1. Rename policy: downloading dup.bin twice produces two distinct intact files
    run_job(&service, |engine| async move {
        engine.set_setting("conflict", "rename").await.unwrap();
    });
    service
        .send(Action::Add {
            urls: vec![dup_url.clone()],
            dir: out_str.clone(),
            paused: false,
        })
        .unwrap();
    let first = wait_for(&service, 4);
    assert_eq!(std::fs::read(out.join(&first.name)).unwrap(), data);

    service
        .send(Action::Add {
            urls: vec![dup_url],
            dir: out_str.clone(),
            paused: false,
        })
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(20);
    let second = loop {
        let (recs, _, _) = service.drain();
        if let Some(r) = recs.into_iter().find(|r| r.id != first.id && r.status == 4) {
            break r;
        }
        assert!(Instant::now() < deadline, "second dup.bin did not complete");
        std::thread::sleep(Duration::from_millis(25));
    };
    assert_ne!(first.name, second.name);
    assert_eq!(std::fs::read(out.join(&second.name)).unwrap(), data);

    // 2. Skip policy: existing keep.bin keeps its original sentinel bytes untouched
    let sentinel = b"existing-keep-bytes".to_vec();
    std::fs::write(out.join("keep.bin"), &sentinel).unwrap();
    run_job(&service, |engine| async move {
        engine.set_setting("conflict", "skip").await.unwrap();
    });
    service
        .send(Action::Add {
            urls: vec![keep_url],
            dir: out_str,
            paused: false,
        })
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        let (recs, _, _) = service.drain();
        if recs
            .into_iter()
            .any(|r| r.id != first.id && r.id != second.id && r.status == 4)
        {
            break;
        }
        assert!(Instant::now() < deadline, "skip task did not finish");
        std::thread::sleep(Duration::from_millis(25));
    }
    assert_eq!(std::fs::read(out.join("keep.bin")).unwrap(), sentinel);
    server.stop();
}

#[test]
fn crash_recovery_from_stale_downloading_row() {
    use std::sync::atomic::{AtomicBool, Ordering};

    let root = tempfile::tempdir().unwrap();
    let out = root.path().join("crash-out");
    std::fs::create_dir_all(&out).unwrap();
    let data: Vec<u8> = (0..131_072).map(|i| ((i * 29) % 241) as u8).collect();
    let stall = Arc::new(AtomicBool::new(true));

    let rt = tokio::runtime::Runtime::new().unwrap();
    let listener = rt.block_on(TcpListener::bind(("127.0.0.1", 0))).unwrap();
    let port = listener.local_addr().unwrap().port();
    let srv_data = data.clone();
    let srv_stall = Arc::clone(&stall);
    let server_task = rt.spawn(async move {
        while let Ok((mut sock, _)) = listener.accept().await {
            let payload = srv_data.clone();
            let stall = Arc::clone(&srv_stall);
            drop(tokio::spawn(async move {
                let mut buf = [0u8; 4096];
                let n = sock.read(&mut buf).await.unwrap_or(0);
                if n == 0 {
                    return;
                }
                let req = String::from_utf8_lossy(&buf[..n]);
                let method = req
                    .lines()
                    .next()
                    .and_then(|l| l.split_whitespace().next())
                    .unwrap_or("GET");
                let range_start: usize = req
                    .lines()
                    .find_map(|l| {
                        let lower = l.to_ascii_lowercase();
                        let rest = lower.strip_prefix("range: bytes=")?;
                        rest.split('-').next()?.trim().parse().ok()
                    })
                    .unwrap_or(0);
                let has_range = req
                    .lines()
                    .any(|l| l.to_ascii_lowercase().starts_with("range:"));
                let start = range_start.min(payload.len().saturating_sub(1));
                let slice = &payload[start..];
                let head = if has_range {
                    format!(
                        "HTTP/1.1 206 Partial Content\r\nContent-Type: application/octet-stream\r\nAccept-Ranges: bytes\r\nETag: \"crash\"\r\nContent-Range: bytes {start}-{}/{}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        payload.len() - 1,
                        payload.len(),
                        slice.len()
                    )
                } else {
                    format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\nAccept-Ranges: bytes\r\nETag: \"crash\"\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        slice.len()
                    )
                };
                let _ = sock.write_all(head.as_bytes()).await;
                if method == "HEAD" {
                    return;
                }
                if stall.load(Ordering::Acquire) {
                    let first = slice.len().min(4096);
                    let _ = sock.write_all(&slice[..first]).await;
                    let _ = sock.flush().await;
                    while stall.load(Ordering::Acquire) {
                        tokio::time::sleep(Duration::from_millis(20)).await;
                    }
                    let _ = sock.write_all(&slice[first..]).await;
                } else {
                    let _ = sock.write_all(slice).await;
                }
            }));
        }
    });

    // Open an engine directly and shut down abruptly while task is Downloading
    let db_path = crate::service::db_path(root.path());
    let task_id = {
        let rt_engine = tokio::runtime::Runtime::new().unwrap();
        let id = rt_engine.block_on(async {
            let engine = Engine::open(&db_path).await.unwrap();
            let mut req = dl_model::CreateTask::of(format!("http://127.0.0.1:{port}/crash.bin"));
            req.dir = Some(out.display().to_string());
            let task = engine.create_task(req).await.unwrap();
            let opts = engine.download_options_from_settings().await.unwrap();
            let eng_dl = engine.clone();
            let id_dl = task.id.clone();
            drop(tokio::spawn(async move {
                let _ = eng_dl.download(&id_dl, opts).await;
            }));
            let deadline = Instant::now() + Duration::from_secs(10);
            loop {
                if engine
                    .get_task(&task.id)
                    .await
                    .unwrap()
                    .is_some_and(|t| t.status == dl_model::TaskStatus::Downloading)
                {
                    break;
                }
                assert!(Instant::now() < deadline, "task never entered Downloading");
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
            task.id
        });
        rt_engine.shutdown_background();
        id
    };

    // Simulate restart after crash: release stall and start Service on the dirty DB
    stall.store(false, Ordering::Release);
    let service = Service::start(root.path().to_owned());
    let recovered = wait_for(&service, 3);
    assert_eq!(recovered.id, task_id);

    service
        .send(Action::Control {
            id: task_id.clone(),
            next: 1,
        })
        .unwrap();
    let done = wait_for(&service, 4);
    assert_eq!(done.id, task_id);
    assert_eq!(std::fs::read(out.join("crash.bin")).unwrap(), data);

    drop(service);
    server_task.abort();
    drop(rt);
}

#[test]
fn event_backlog_and_rapid_progress_preserves_terminal_state() {
    let root = tempfile::tempdir().unwrap();
    let out = root.path().join("backlog-out");
    let mut map = std::collections::HashMap::new();
    let mut expected = std::collections::HashMap::new();
    let mut urls = Vec::new();
    for i in 0..6usize {
        let payload: Vec<u8> = (0..262_144).map(|j| ((j + i * 37) % 251) as u8).collect();
        map.insert(format!("/f{i}.bin"), payload.clone());
        expected.insert(format!("f{i}.bin"), payload);
    }
    let server = Server::start(Source::mem_map(map), Options::default()).unwrap();
    for i in 0..6usize {
        urls.push(format!("http://{}/f{i}.bin", server.addr));
    }

    let service = Service::start(root.path().to_owned());
    run_job(&service, |engine| async move {
        engine.set_setting("max_concurrent", "6").await.unwrap();
    });
    service
        .send(Action::Add {
            urls,
            dir: out.display().to_string(),
            paused: false,
        })
        .unwrap();

    let mut final_states: std::collections::HashMap<String, Record> =
        std::collections::HashMap::new();
    let deadline = Instant::now() + Duration::from_secs(25);
    while final_states.len() < 6 || !final_states.values().all(|r| r.status == 4) {
        let (recs, _, _) = service.drain();
        for rec in recs {
            final_states.insert(rec.id.clone(), rec);
        }
        assert!(
            Instant::now() < deadline,
            "not all 6 tasks completed: {final_states:?}"
        );
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(final_states.len(), 6);
    for rec in final_states.values() {
        assert_eq!(rec.status, 4);
        assert_eq!(rec.percent, 100);
        assert_eq!(rec.bps, 0);
        assert_eq!(
            std::fs::read(out.join(&rec.name)).unwrap(),
            expected[&rec.name]
        );
    }
    server.stop();
}

#[test]
fn export_import_json_and_v08_db_migration_with_rollback() {
    let temp = tempfile::tempdir().unwrap();
    let src_dir = temp.path().join("v08");
    let preview_root = temp.path().join("preview");
    let fallback_dir = temp.path().join("fallback");
    std::fs::create_dir_all(&src_dir).unwrap();
    std::fs::create_dir_all(&preview_root).unwrap();
    std::fs::create_dir_all(&fallback_dir).unwrap();
    let src_db = src_dir.join("tasks.sqlite");
    let json_path = temp.path().join("tasks.json");

    let rt = tokio::runtime::Runtime::new().unwrap();
    rt.block_on(async {
        let src_engine = Engine::open(&src_db).await.unwrap();
        src_engine.set_setting("segments", "6").await.unwrap();
        for name in ["a.bin", "b.bin"] {
            let mut req = dl_model::CreateTask::of(format!("https://example.test/{name}"));
            req.filename = Some(name.into());
            req.dir = Some(fallback_dir.display().to_string());
            let mut headers = std::collections::HashMap::new();
            headers.insert("Authorization".into(), "Bearer top-secret".into());
            req.headers = Some(headers);
            src_engine.create_paused_task(req).await.unwrap();
        }
        let exported = crate::migrate::export_tasks_json(&src_engine, &json_path)
            .await
            .unwrap();
        assert_eq!(exported, 2);
        drop(src_engine);
        crate::migrate::wait_sqlite_closed(&src_db).await;

        // Export must never include Authorization/Cookie/secrets
        let raw = std::fs::read_to_string(&json_path).unwrap();
        assert!(!raw.contains("top-secret"));
        assert!(!raw.to_ascii_lowercase().contains("authorization"));

        // Append invalid scheme and unsafe traversal dir entries for import testing
        let mut arr: Vec<serde_json::Value> = serde_json::from_str(&raw).unwrap();
        arr.push(serde_json::json!({
            "url": "ftp://example.test/invalid.bin",
            "filename": "invalid.bin"
        }));
        arr.push(serde_json::json!({
            "url": "https://example.test/safe-fallback.bin",
            "dir": "../evil",
            "filename": "safe.bin"
        }));
        std::fs::write(&json_path, serde_json::to_vec_pretty(&arr).unwrap()).unwrap();

        let fresh_engine = Engine::open(&temp.path().join("import.sqlite"))
            .await
            .unwrap();
        let (imported, skipped) = crate::migrate::import_tasks_json(
            &fresh_engine,
            &json_path,
            &fallback_dir.display().to_string(),
        )
        .await
        .unwrap();
        assert_eq!(imported, 3);
        assert_eq!(skipped, 1);
        let imported_tasks = fresh_engine.list_tasks(None).await.unwrap();
        assert!(
            imported_tasks
                .iter()
                .all(|t| t.status == dl_model::TaskStatus::Paused)
        );
        let safe_task = imported_tasks
            .iter()
            .find(|t| t.url.ends_with("safe-fallback.bin"))
            .unwrap();
        assert_eq!(
            safe_task.dir.as_deref(),
            Some(fallback_dir.display().to_string().as_str())
        );
        drop(fresh_engine);

        // Seed current DB (data.db) with 1 task, migrate v0.8 DB with backup, verify source untouched, rollback
        let preview_db = crate::service::db_path(&preview_root);
        let prev_engine = Engine::open(&preview_db).await.unwrap();
        let mut old_req = dl_model::CreateTask::of("https://example.test/old-preview.bin");
        old_req.filename = Some("old-preview.bin".into());
        prev_engine.create_paused_task(old_req).await.unwrap();
        drop(prev_engine);
        crate::migrate::wait_sqlite_closed(&preview_db).await;

        let report = crate::migrate::migrate_sqlite_with_backup(&src_db, &preview_root)
            .await
            .unwrap();
        let backup = report
            .backup_path
            .expect("existing preview DB must be backed up");
        assert!(backup.is_file());
        assert_eq!(report.migrated_tasks, 2);

        let after_mig = Engine::open(&preview_db).await.unwrap();
        let names: Vec<String> = after_mig
            .list_tasks(None)
            .await
            .unwrap()
            .into_iter()
            .filter_map(|t| t.filename)
            .collect();
        assert_eq!(names.len(), 2);
        assert!(names.contains(&"a.bin".to_string()));
        assert!(names.contains(&"b.bin".to_string()));
        drop(after_mig);
        crate::migrate::wait_sqlite_closed(&preview_db).await;

        // Rollback restores original preview DB
        crate::migrate::rollback_migration(&backup, &preview_root).unwrap();
        let restored = Engine::open(&preview_db).await.unwrap();
        let restored_tasks = restored.list_tasks(None).await.unwrap();
        assert_eq!(restored_tasks.len(), 1);
        assert_eq!(
            restored_tasks[0].filename.as_deref(),
            Some("old-preview.bin")
        );
        drop(restored);

        // Source DB still untouched
        let src_check = Engine::open(&src_db).await.unwrap();
        assert_eq!(src_check.list_tasks(None).await.unwrap().len(), 2);
    });
}

#[test]
fn service_prepare_db_auto_migrates_legacy_tasks_sqlite() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("app-data");
    let legacy_dir = temp.path().join("legacy-preview");
    std::fs::create_dir_all(&root).unwrap();
    std::fs::create_dir_all(&legacy_dir).unwrap();

    // Case 1: legacy preview DB outside root is copied to data.db when absent; source stays intact
    let legacy_db = legacy_dir.join("tasks.sqlite");
    std::fs::write(&legacy_db, b"legacy-preview-bytes").unwrap();
    let out1 = crate::service::prepare_db_in(&root, Some(&legacy_db));
    assert_eq!(out1, root.join("data.db"));
    assert_eq!(std::fs::read(&out1).unwrap(), b"legacy-preview-bytes");
    assert!(legacy_db.is_file());

    // Case 2: existing data.db (e.g. v0.8.3) is never overwritten
    std::fs::write(&out1, b"v083-existing-bytes").unwrap();
    let same_root_legacy = root.join("tasks.sqlite");
    std::fs::write(&same_root_legacy, b"newer-legacy-bytes").unwrap();
    let out2 = crate::service::prepare_db_in(&root, Some(&legacy_db));
    assert_eq!(out2, out1);
    assert_eq!(std::fs::read(&out2).unwrap(), b"v083-existing-bytes");

    // Case 3: same-root tasks.sqlite wins over external legacy preview DB when data.db is absent
    let root3 = temp.path().join("same-root-mig");
    std::fs::create_dir_all(&root3).unwrap();
    let local_legacy = root3.join("tasks.sqlite");
    std::fs::write(&local_legacy, b"same-root-bytes").unwrap();
    let out3 = crate::service::prepare_db_in(&root3, Some(&legacy_db));
    assert_eq!(std::fs::read(&out3).unwrap(), b"same-root-bytes");
    assert!(local_legacy.is_file());
}

#[test]
fn updater_staging_download_verifies_and_cleans_up_on_corruption() {
    use base64::{Engine as _, engine::general_purpose::STANDARD};

    const TEST_PUBKEY_TEXT: &str = "untrusted comment: minisign public key E7620F1842B4E81F\nRWQf6LRCGA9i53mlYecO4IzT51TGPpvWucNSCh1CBM0QTaLn73Y7GFO3";
    const TEST_SIG_TEXT: &str = "untrusted comment: signature from minisign secret key\nRUQf6LRCGA9i559r3g7V1qNyJDApGip8MfqcadIgT9CuhV3EMhHoN1mGTkUidF/z7SrlQgXdy8ofjb7bNJJylDOocrCo8KLzZwo=\ntrusted comment: timestamp:1556193335\tfile:test\ny/rUw2y8/hOUYjZU71eHp/Wo1KZ40fGy2VJEDl34XMJM+TX48Ss/17u3IvIfbVR1FkZZSNCisQbuQY+bHwhEBg==";

    let temp = tempfile::tempdir().unwrap();
    let staging_root = temp.path().join("staging");
    let mut map = std::collections::HashMap::new();
    map.insert("/valid".to_string(), b"test".to_vec());
    map.insert("/corrupt".to_string(), b"Test".to_vec());
    let server = Server::start(Source::mem_map(map), Options::default()).unwrap();
    let pk_b64 = STANDARD.encode(TEST_PUBKEY_TEXT);
    let sig_b64 = STANDARD.encode(TEST_SIG_TEXT);

    let rt = tokio::runtime::Runtime::new().unwrap();
    rt.block_on(async {
        let engine = Engine::open(&temp.path().join("upd.sqlite")).await.unwrap();
        let valid_path = crate::updater::download_and_verify_staging(
            &engine,
            &format!("http://{}/valid", server.addr),
            &pk_b64,
            &sig_b64,
            None,
            &staging_root,
        )
        .await
        .unwrap();
        assert_eq!(std::fs::read(&valid_path).unwrap(), b"test");
        let _ = std::fs::remove_dir_all(valid_path.parent().unwrap());

        let err = crate::updater::download_and_verify_staging(
            &engine,
            &format!("http://{}/corrupt", server.addr),
            &pk_b64,
            &sig_b64,
            None,
            &staging_root,
        )
        .await
        .unwrap_err();
        assert!(err.contains("签名"), "{err}");
        let leftover = std::fs::read_dir(&staging_root)
            .map(|it| it.count())
            .unwrap_or(0);
        assert_eq!(leftover, 0, "corrupted staging dir must be cleaned up");
    });
    server.stop();
}

#[test]
fn warning_notice_classification_matches_errors_and_instance_lock() {
    assert!(crate::is_warning_notice(
        "已有另一个下载服务实例正在使用该数据目录，请勿重复启动"
    ));
    assert!(crate::is_warning_notice("导出失败：权限不足"));
    assert!(crate::is_warning_notice("代理地址格式无效"));
    assert!(crate::is_warning_notice("后台服务未就绪"));
    assert!(!crate::is_warning_notice("设置已保存并生效"));
    assert!(!crate::is_warning_notice("已提交 1 个下载任务"));
    assert!(!crate::is_warning_notice(""));
}

#[test]
fn popup_probe_confirm_defer_and_started_progress_segments() {
    let root = tempfile::tempdir().unwrap();
    let out = root.path().join("popup-out");
    let data: Vec<u8> = (0..262_144).map(|i| ((i * 53) % 251) as u8).collect();
    let server = Server::start(Source::mem(data.clone()), Options::default()).unwrap();
    let url = server.url();

    let rt = tokio::runtime::Runtime::new().unwrap();
    let probed = rt.block_on(async {
        let client = dl_net::client::build_client(None).unwrap();
        dl_net::probe::probe(&client, &url, &std::collections::HashMap::new())
            .await
            .unwrap()
    });
    assert_eq!(probed.total_bytes, Some(262_144));
    assert!(probed.segmented);

    let service = Service::start(root.path().to_owned());
    service
        .send(Action::Add {
            urls: vec![url],
            dir: out.display().to_string(),
            paused: false,
        })
        .unwrap();

    let mut saw_started = false;
    let mut done_rec = None;
    let deadline = Instant::now() + Duration::from_secs(20);
    while done_rec.is_none() {
        let started = service.drain_started();
        if !started.is_empty() {
            saw_started = true;
        }
        let (recs, _, _) = service.drain();
        for rec in recs {
            if rec.status == 4 {
                done_rec = Some(rec);
            }
        }
        assert!(Instant::now() < deadline, "popup download did not finish");
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(
        saw_started,
        "expected EngineEvent::Started via drain_started"
    );
    let rec = done_rec.unwrap();
    assert_eq!(rec.percent, 100);
    assert_eq!(std::fs::read(out.join(&rec.name)).unwrap(), data);
    server.stop();
}

#[test]
fn background_settings_defaults_and_bridge_token_persist() {
    let root = tempfile::tempdir().unwrap();
    let service = Service::start(root.path().to_owned());
    run_job(&service, |engine| async move {
        assert_eq!(engine.get_setting("gpui_tray").await.unwrap(), None);
        assert_eq!(
            engine.get_setting("gpui_close_to_tray").await.unwrap(),
            None
        );
        assert_eq!(engine.get_setting("gpui_bridge_auto").await.unwrap(), None);
        engine
            .set_setting("gpui_bridge_token", "tok-12345678-90ab-cdef")
            .await
            .unwrap();
        engine.set_setting("gpui_bridge_auto", "on").await.unwrap();
        engine.set_setting("global_bps", "2097152").await.unwrap();
    });
    drop(service);

    let service2 = Service::start(root.path().to_owned());
    run_job(&service2, |engine| async move {
        assert_eq!(
            engine
                .get_setting("gpui_bridge_token")
                .await
                .unwrap()
                .as_deref(),
            Some("tok-12345678-90ab-cdef")
        );
        assert_eq!(
            engine
                .get_setting("gpui_bridge_auto")
                .await
                .unwrap()
                .as_deref(),
            Some("on")
        );
        assert_eq!(
            engine.get_setting("global_bps").await.unwrap().as_deref(),
            Some("2097152")
        );
    });
}

#[test]
fn remote_server_enforces_token_and_enqueues_task() {
    let probe = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let port = probe.local_addr().unwrap().port();
    drop(probe);

    let temp = tempfile::tempdir().unwrap();
    let data_server =
        Server::start(Source::mem(b"remote-ok".to_vec()), Options::default()).unwrap();
    let dl_url = data_server.url();
    let token = "testtok1".to_string();
    let rt = tokio::runtime::Runtime::new().unwrap();
    rt.block_on(async {
        let engine = Engine::open(&temp.path().join("remote.sqlite"))
            .await
            .unwrap();
        let srv = dl_remote::RemoteServer::start(engine.clone(), port, token.clone())
            .await
            .unwrap();
        let client = reqwest::Client::new();

        let no_tok = client
            .get(format!("http://127.0.0.1:{port}/"))
            .send()
            .await
            .unwrap();
        assert_eq!(no_tok.status(), reqwest::StatusCode::NOT_FOUND);

        let page = client
            .get(format!("http://127.0.0.1:{port}/?k={token}"))
            .send()
            .await
            .unwrap();
        assert_eq!(page.status(), reqwest::StatusCode::OK);

        let bad_add = client
            .post(format!("http://127.0.0.1:{port}/api/add?k=wrong"))
            .json(&serde_json::json!({ "urls": [dl_url] }))
            .send()
            .await
            .unwrap();
        assert_eq!(bad_add.status(), reqwest::StatusCode::NOT_FOUND);

        let add = client
            .post(format!("http://127.0.0.1:{port}/api/add?k={token}"))
            .json(&serde_json::json!({ "urls": [dl_url] }))
            .send()
            .await
            .unwrap();
        assert_eq!(add.status(), reqwest::StatusCode::OK);
        let body: serde_json::Value = add.json().await.unwrap();
        assert_eq!(body["ok"], true);
        assert_eq!(body["added"], 1);

        let tasks = engine.list_tasks(None).await.unwrap();
        assert_eq!(tasks.len(), 1);
        assert_eq!(tasks[0].url, dl_url);
        let _ = engine.pause_all().await;
        srv.stop();
    });
    data_server.stop();
}

#[test]
fn drag_reorder_and_bottom_persist_queue_order() {
    let temp = tempfile::tempdir().unwrap();
    let rt = tokio::runtime::Runtime::new().unwrap();
    rt.block_on(async {
        let engine = Engine::open(&temp.path().join("queue.sqlite"))
            .await
            .unwrap();
        let dir = temp.path().join("dl");
        std::fs::create_dir_all(&dir).unwrap();
        let dir_s = dir.to_string_lossy().into_owned();

        let mut ids = Vec::new();
        for name in ["q1.bin", "q2.bin", "q3.bin"] {
            let task = engine
                .create_paused_task(dl_model::CreateTask {
                    url: format!("https://example.invalid/{name}"),
                    kind: None,
                    dir: Some(dir_s.clone()),
                    filename: Some(name.into()),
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
            engine.move_to_queue(&task.id).await.unwrap();
            ids.push(task.id);
        }

        let initial: Vec<String> = engine
            .list_tasks(Some(dl_model::TaskStatus::Queued))
            .await
            .unwrap()
            .into_iter()
            .map(|t| t.id)
            .collect();
        assert_eq!(initial.len(), 3);

        // Move last item to top via compute_reordered_ids + apply_order_via_top
        let target_top = crate::ops::compute_reordered_ids(&initial, &initial[2], &initial[0]);
        assert_eq!(
            target_top,
            vec![initial[2].clone(), initial[0].clone(), initial[1].clone()]
        );
        crate::ops::apply_order_via_top(&engine, &target_top)
            .await
            .unwrap();
        let after_top: Vec<String> = engine
            .list_tasks(Some(dl_model::TaskStatus::Queued))
            .await
            .unwrap()
            .into_iter()
            .map(|t| t.id)
            .collect();
        assert_eq!(after_top, target_top);

        // Move top item to bottom via compute_reordered_dir + apply_order_via_top
        let target_bot = crate::ops::compute_reordered_dir(&after_top, &after_top[0], "bottom");
        assert_eq!(target_bot[2], after_top[0]);
        crate::ops::apply_order_via_top(&engine, &target_bot)
            .await
            .unwrap();
        let after_bot: Vec<String> = engine
            .list_tasks(Some(dl_model::TaskStatus::Queued))
            .await
            .unwrap()
            .into_iter()
            .map(|t| t.id)
            .collect();
        assert_eq!(after_bot, target_bot);
        let _ = engine.pause_all().await;
    });
}

#[test]
fn content_task_full_text_search_matches_body() {
    let temp = tempfile::tempdir().unwrap();
    let rt = tokio::runtime::Runtime::new().unwrap();
    rt.block_on(async {
        let engine = Engine::open(&temp.path().join("content.sqlite"))
            .await
            .unwrap();
        let dir = temp.path().join("articles");
        std::fs::create_dir_all(&dir).unwrap();
        let task = engine
            .create_content_task(dl_model::CreateContentTask {
                filename: "saved-note.md".into(),
                mime: Some("text/markdown".into()),
                content: "这是正文专属检索口令：nebula-gpui-marker-9042。".into(),
                dir: Some(dir.to_string_lossy().into_owned()),
                source_url: Some("https://example.invalid/post-1".into()),
            })
            .await
            .unwrap();
        let hits = engine
            .search_content("nebula-gpui-marker-9042")
            .await
            .unwrap();
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].0, task.id);

        let hit_ids: std::collections::HashSet<String> =
            hits.into_iter().map(|(id, _)| id).collect();
        assert!(crate::task_matches_query(
            "saved-note.md",
            "https://example.invalid/post-1",
            Some(&task.id),
            "nebula-gpui-marker-9042",
            &hit_ids
        ));
        assert!(!crate::task_matches_query(
            "other.zip",
            "https://example.invalid/other.zip",
            Some("other-id"),
            "nebula-gpui-marker-9042",
            &hit_ids
        ));
    });
}

#[test]
fn power_action_guard_blocks_while_unfinished_tasks_remain() {
    let mk = |id: &str, status: usize| Record {
        id: id.into(),
        name: "t.bin".into(),
        url: "https://example.invalid/t.bin".into(),
        dir: String::new(),
        percent: 0,
        status,
        phase: String::new(),
        downloaded: 0,
        total: None,
        bps: 0,
        priority: 0,
        queue_order: 0,
        error: String::new(),
        segments: Vec::new(),
    };
    let done = mk("done", 4);
    assert!(crate::popups::should_trigger_power_action(
        std::slice::from_ref(&done),
        "done"
    ));
    assert!(!crate::popups::should_trigger_power_action(
        &[done.clone(), mk("run", 1)],
        "done"
    ));
    assert!(!crate::popups::should_trigger_power_action(
        &[done.clone(), mk("q", 2)],
        "done"
    ));
    assert!(!crate::popups::should_trigger_power_action(
        &[done.clone(), mk("p", 3)],
        "done"
    ));
    assert!(crate::popups::should_trigger_power_action(
        &[done, mk("fail", 5), mk("cancel", 6), mk("old", 4)],
        "done"
    ));
}
