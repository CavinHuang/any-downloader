#![cfg(windows)]

use std::process::Stdio;
use tokio::io::AsyncReadExt;
use tokio::net::windows::named_pipe::ServerOptions;

#[tokio::test]
async fn browser_host_is_gui_and_only_forwards_framed_stdio() {
    let exe = env!("CARGO_BIN_EXE_dl-app");
    // A console executable can flash before main runs, regardless of window hiding code.
    let mut image = tokio::fs::File::open(exe).await.unwrap();
    use tokio::io::AsyncSeekExt;
    image.seek(std::io::SeekFrom::Start(0x3c)).await.unwrap();
    let pe = image.read_u32_le().await.unwrap() as u64;
    image
        .seek(std::io::SeekFrom::Start(pe + 24 + 68))
        .await
        .unwrap();
    assert_eq!(
        image.read_u16_le().await.unwrap(),
        2,
        "expected Windows GUI subsystem"
    );

    let dir = tempfile::tempdir().unwrap();
    let pipe = format!(r"\\.\pipe\anything-test-host-{}", std::process::id());
    let mut server = ServerOptions::new()
        .first_pipe_instance(true)
        .create(&pipe)
        .unwrap();
    let mut child = tokio::process::Command::new(exe)
        .args([
            "chrome-extension://jeigecniniligfiigmmanjeiaooiiomc/",
            "--parent-window=0",
        ])
        .env("ANYTHING_DL_PIPE", &pipe)
        .env("ANYTHING_DL_DATA_DIR", dir.path())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .spawn()
        .unwrap();
    tokio::time::timeout(std::time::Duration::from_secs(15), async {
        let mut input=child.stdin.take().unwrap();
        let mut output=child.stdout.take().unwrap();
        let request=br#"{"v":1,"id":42,"method":"task.add","params":{"url":"https://example.com/test.zip"}}"#;
        dl_ipc::write_frame(&mut input,request).await.unwrap();
        server.connect().await.unwrap();
        let frame=dl_ipc::read_frame(&mut server).await.unwrap().unwrap();
        let forwarded:serde_json::Value=serde_json::from_slice(&frame).unwrap();
        assert_eq!(forwarded["params"]["from_browser"], true);
        let reply=br#"{"id":42,"ok":true}"#;
        dl_ipc::write_frame(&mut server,reply).await.unwrap();
        let response=dl_ipc::read_frame(&mut output).await.unwrap().unwrap();
        assert_eq!(serde_json::from_slice::<serde_json::Value>(&response).unwrap(),serde_json::json!({"id":42,"ok":true}));
        drop(input);
        assert!(child.wait().await.unwrap().success());
    }).await.expect("host did not close after browser EOF");
    assert_eq!(dir.path().read_dir().unwrap().count(), 0);
}
