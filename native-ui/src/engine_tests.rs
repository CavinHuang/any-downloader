use super::service::{Action, Record, Service};
use dl_testserver::{Options, Server, Source};
use std::time::{Duration, Instant};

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
