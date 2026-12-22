//! Native Messaging framing shared by the CLI and Windows GUI host.
use crate::{ipc, IpcClient};

pub async fn bridge(browser: bool) -> std::io::Result<()> {
    let pipe = crate::resolve_pipe_name(None);
    let mut stdin = tokio::io::stdin();
    let mut stdout = tokio::io::stdout();
    let mut conn: Option<IpcClient> = None;
    loop {
        // 请求方向（扩展→宿主）放宽到 MAX_REQUEST_BYTES：文章导出单帧可达数 MB
        let Some(payload) = ipc::read_request(&mut stdin).await? else {
            tracing::info!("nm stdin closed, shim exiting");
            break;
        };

        // 兼容仍发 task.add + task.start 的旧扩展。桌面端只返回 pending，
        // 不分配任务 id，后续 start 无法绕过确认。CLI 请求不经过此处。
        let payload = if browser {
            mark_browser_add(payload)
        } else {
            payload
        };

        // 取可用连接，失败回 app_not_running
        if conn.is_none() {
            match crate::connect(&pipe).await {
                Ok(c) => conn = Some(c),
                Err(e) => {
                    tracing::warn!(error = %e, "app not reachable");
                    write_nm_error(
                        &mut stdout,
                        "app_not_running",
                        "download app is not running",
                    )
                    .await?;
                    continue;
                }
            }
        }

        // 转发；断链重连一次
        let c = conn.as_mut().unwrap();
        match c.roundtrip(&payload).await {
            Ok(resp) => {
                let out = serde_json::to_vec(&resp)?;
                ipc::write_frame(&mut stdout, &out).await?;
            }
            Err(e) => {
                tracing::warn!(error = %e, "ipc roundtrip failed, reconnecting once");
                conn = None;
                match crate::connect(&pipe).await {
                    Ok(mut c2) => match c2.roundtrip(&payload).await {
                        Ok(resp) => {
                            conn = Some(c2);
                            let out = serde_json::to_vec(&resp)?;
                            ipc::write_frame(&mut stdout, &out).await?;
                        }
                        Err(e2) => {
                            conn = Some(c2);
                            write_nm_error(&mut stdout, "ipc_error", &e2.to_string()).await?;
                        }
                    },
                    Err(e2) => {
                        write_nm_error(&mut stdout, "app_not_running", &e2.to_string()).await?;
                    }
                }
            }
        }
    }
    Ok(())
}

fn mark_browser_add(payload: Vec<u8>) -> Vec<u8> {
    #[derive(serde::Deserialize)]
    struct Method<'a> {
        method: &'a str,
    }
    if matches!(
        serde_json::from_slice(&payload),
        Ok(Method {
            method: "task.add" | "task.add_content"
        })
    ) {
        if let Ok(mut request) = serde_json::from_slice::<ipc::Request>(&payload) {
            if let Some(params) = request.params.as_object_mut() {
                params.insert("from_browser".into(), true.into());
                return serde_json::to_vec(&request).unwrap_or(payload);
            }
        }
    }
    payload
}

async fn write_nm_error<W: tokio::io::AsyncWrite + Unpin>(
    stdout: &mut W,
    code: &str,
    message: &str,
) -> std::io::Result<()> {
    let resp = ipc::Response::simple_err(0, code, message);
    let out = serde_json::to_vec(&resp)
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
    ipc::write_frame(stdout, &out).await
}
