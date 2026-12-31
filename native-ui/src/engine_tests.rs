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
