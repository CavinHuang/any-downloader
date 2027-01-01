use dl_engine::Engine;
use dl_model::{CreateTask, TaskKind};
use serde_json::{Value, json};
use std::collections::HashSet;
use std::path::{Component, Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};
use url::Url;

const MAX_IMPORT_BYTES: u64 = 16 * 1024 * 1024;

pub(crate) struct MigrationReport {
    pub backup_path: Option<PathBuf>,
    pub migrated_tasks: usize,
}

fn validate_http_url(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    let parsed = Url::parse(trimmed).ok()?;
    if matches!(parsed.scheme(), "http" | "https")
        && parsed.host_str().is_some_and(|h| !h.is_empty())
    {
        Some(trimmed.to_string())
    } else {
        None
    }
}

fn sanitize_safe_filename(raw: &str) -> Option<String> {
    let name = raw.trim();
    let bad = |c: char| matches!(c, '/' | '\\' | ':' | '\0') || c.is_control();
    if name.is_empty() || name.len() > 255 || matches!(name, "." | "..") || name.chars().any(bad) {
        None
    } else {
        Some(name.to_string())
    }
}

fn validate_safe_dir(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let path = Path::new(trimmed);
    if !path.is_absolute() || path.components().any(|c| matches!(c, Component::ParentDir)) {
        return None;
    }
    Some(trimmed.to_string())
}

fn now_ms() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis())
}

fn copy_sqlite_sidecars(src: &Path, dst: &Path) {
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

fn remove_sqlite_sidecars(db_path: &Path) {
    for suffix in ["-wal", "-shm"] {
        let mut s = db_path.as_os_str().to_os_string();
        s.push(suffix);
        let _ = std::fs::remove_file(PathBuf::from(s));
    }
}

pub(crate) async fn wait_sqlite_closed(db_path: &Path) {
    let wal = {
        let mut s = db_path.as_os_str().to_os_string();
        s.push("-wal");
        PathBuf::from(s)
    };
    let shm = {
        let mut s = db_path.as_os_str().to_os_string();
        s.push("-shm");
        PathBuf::from(s)
    };
    for _ in 0..100 {
        if !wal.exists() && !shm.exists() {
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
}

pub(crate) async fn export_tasks_json(engine: &Engine, path: &Path) -> Result<usize, String> {
    let tasks = engine
        .list_tasks(None)
        .await
        .map_err(|e| format!("读取任务列表失败：{e}"))?;
    let out: Vec<Value> = tasks
        .iter()
        .map(|t| {
            json!({
                "url": t.url,
                "dir": t.dir,
                "filename": t.filename,
                "kind": t.kind,
            })
        })
        .collect();
    let count = out.len();
    let bytes = serde_json::to_vec_pretty(&out).map_err(|e| format!("序列化任务失败：{e}"))?;
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        tokio::fs::create_dir_all(parent)
            .await
            .map_err(|e| format!("无法创建导出目录：{e}"))?;
    }
    tokio::fs::write(path, bytes)
        .await
        .map_err(|e| format!("写入导出文件失败：{e}"))?;
    Ok(count)
}

pub(crate) async fn import_tasks_json(
    engine: &Engine,
    path: &Path,
    fallback_dir: &str,
) -> Result<(usize, usize), String> {
    let meta = tokio::fs::metadata(path)
        .await
        .map_err(|e| format!("无法访问导入文件：{e}"))?;
    if meta.len() > MAX_IMPORT_BYTES {
        return Err("导入文件超过 16 MB 上限".into());
    }
    let raw = tokio::fs::read_to_string(path)
        .await
        .map_err(|e| format!("读取导入文件失败：{e}"))?;
    let list: Vec<Value> = serde_json::from_str(&raw).map_err(|e| format!("JSON 格式无效：{e}"))?;

    let mut seen: HashSet<String> = HashSet::new();
    let mut imported = 0usize;
    let mut skipped = 0usize;
    for item in list {
        let Some(url) = item
            .get("url")
            .and_then(Value::as_str)
            .and_then(validate_http_url)
        else {
            skipped += 1;
            continue;
        };
        if !seen.insert(url.clone()) || engine.has_active_url(&url).await {
            skipped += 1;
            continue;
        }
        let dir = item
            .get("dir")
            .and_then(Value::as_str)
            .and_then(validate_safe_dir)
            .unwrap_or_else(|| fallback_dir.to_string());
        let mut req = CreateTask::of(url);
        req.dir = Some(dir);
        req.filename = item
            .get("filename")
            .and_then(Value::as_str)
            .and_then(sanitize_safe_filename);
        req.kind = item
            .get("kind")
            .and_then(Value::as_str)
            .and_then(TaskKind::parse);
        if engine.create_paused_task(req).await.is_ok() {
            imported += 1;
        } else {
            skipped += 1;
        }
    }
    Ok((imported, skipped))
}

pub(crate) async fn migrate_sqlite_with_backup(
    source_db: &Path,
    preview_root: &Path,
) -> Result<MigrationReport, String> {
    if !source_db.is_file() {
        return Err("源数据库文件不存在".into());
    }
    std::fs::create_dir_all(preview_root).map_err(|e| format!("创建目标目录失败：{e}"))?;
    let target_db = crate::service::db_path(preview_root);
    let src_canon = std::fs::canonicalize(source_db).map_err(|e| format!("解析源路径失败：{e}"))?;
    if target_db.exists() {
        let tgt_canon =
            std::fs::canonicalize(&target_db).map_err(|e| format!("解析目标路径失败：{e}"))?;
        if src_canon == tgt_canon {
            return Err("源数据库与目标数据库路径相同，已拒绝迁移".into());
        }
    }

    let backups_dir = preview_root.join("backups");
    std::fs::create_dir_all(&backups_dir).map_err(|e| format!("创建备份目录失败：{e}"))?;
    let stamp = now_ms();
    let staging_db = backups_dir.join(format!("staging-{stamp}.sqlite"));
    std::fs::copy(source_db, &staging_db).map_err(|e| format!("复制源数据库到临时区失败：{e}"))?;
    copy_sqlite_sidecars(source_db, &staging_db);

    let migrated_tasks = {
        let staged = Engine::open(&staging_db)
            .await
            .map_err(|e| format!("校验源数据库失败：{e}"))?;
        let count = staged
            .list_tasks(None)
            .await
            .map_err(|e| format!("读取源任务失败：{e}"))?
            .len();
        drop(staged);
        wait_sqlite_closed(&staging_db).await;
        count
    };

    let backup_path = if target_db.exists() {
        let bp = backups_dir.join(format!("tasks-backup-{stamp}.sqlite"));
        std::fs::copy(&target_db, &bp).map_err(|e| format!("备份现有数据库失败：{e}"))?;
        copy_sqlite_sidecars(&target_db, &bp);
        Some(bp)
    } else {
        None
    };

    remove_sqlite_sidecars(&target_db);
    std::fs::copy(&staging_db, &target_db).map_err(|e| format!("写入目标数据库失败：{e}"))?;
    copy_sqlite_sidecars(&staging_db, &target_db);
    let _ = std::fs::remove_file(&staging_db);
    remove_sqlite_sidecars(&staging_db);

    let verify = Engine::open(&target_db)
        .await
        .map_err(|e| format!("迁移后校验目标库失败：{e}"))?;
    let got = verify
        .list_tasks(None)
        .await
        .map_err(|e| format!("迁移后统计任务失败：{e}"))?
        .len();
    drop(verify);
    wait_sqlite_closed(&target_db).await;
    if got != migrated_tasks {
        return Err(format!(
            "迁移后任务数不一致（预期 {migrated_tasks}，实际 {got}）"
        ));
    }
    Ok(MigrationReport {
        backup_path,
        migrated_tasks,
    })
}

pub(crate) fn rollback_migration(backup_db: &Path, preview_root: &Path) -> Result<(), String> {
    if !backup_db.is_file() {
        return Err("备份文件不存在，无法回退".into());
    }
    let target_db = crate::service::db_path(preview_root);
    remove_sqlite_sidecars(&target_db);
    std::fs::copy(backup_db, &target_db).map_err(|e| format!("恢复备份失败：{e}"))?;
    copy_sqlite_sidecars(backup_db, &target_db);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{sanitize_safe_filename, validate_http_url, validate_safe_dir};

    #[test]
    fn validators_reject_unsafe_paths_and_schemes() {
        assert_eq!(
            validate_http_url(" https://example.com/a.bin ").as_deref(),
            Some("https://example.com/a.bin")
        );
        assert!(validate_http_url("ftp://example.com/a.bin").is_none());
        assert!(validate_http_url("javascript:alert(1)").is_none());

        assert_eq!(
            sanitize_safe_filename("file.zip").as_deref(),
            Some("file.zip")
        );
        assert!(sanitize_safe_filename("../evil.zip").is_none());
        assert!(sanitize_safe_filename("a/b.zip").is_none());
        assert!(sanitize_safe_filename("..").is_none());

        assert!(validate_safe_dir("relative/path").is_none());
        assert!(validate_safe_dir(r"C:\a\..\b").is_none());
    }
}
