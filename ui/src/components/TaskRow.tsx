import { useEffect, useRef, useState, useSyncExternalStore } from "react";
import { api, isActive, Task } from "../api";
import { fmtBytes, fmtSpeed } from "../App";
import { formatTaskError, t, transferStatus } from "../i18n";
import { store } from "../store";
import { showToast } from "../toast";
import { categoryOf, sourceOf } from "../fileTypes";
import { estimateRemainingSecs, fmtFinishClock, fmtRemaining } from "../utils/eta";
import { Icon, IconName } from "./Icon";

export function TaskRow({
  task,
  rowHeight,
  onDetail,
  selected,
  onToggleSelect,
  queuePos,
  queueTotal,
  queuePaused,
  onQueueChanged,
}: {
  task: Task;
  rowHeight: number;
  onDetail: () => void;
  /** 是否被批量选择选中（App 持有选中集合，行内只受控渲染） */
  selected: boolean;
  /** shift=true 时由 App 做范围选择 */
  onToggleSelect: (shift: boolean) => void;
  queuePos?: number;
  queueTotal?: number;
  queuePaused?: boolean;
  onQueueChanged?: () => void;
}) {
  const live = useSyncExternalStore(store.subscribe, () => store.liveOf(task.id));
  const segs = live?.segs ?? null;
  const [flash, setFlash] = useState(false);
  const [busy, setBusy] = useState(false);
  const flashTimer = useRef<number | undefined>(undefined);
  useEffect(() => () => window.clearTimeout(flashTimer.current), []);

  // 操作错误唯一口径（A18/§4.1）：error toast + 出错行闪红 2s；行内不渲染错误文本
  // 固定行高是虚拟滚动硬约束，错误反馈不改变布局。
  const guard = (fn: () => Promise<unknown>) => async () => {
    if (busy) return;
    setBusy(true);
    try {
      await fn();
      await store.refresh();
    } catch (e) {
      showToast(String(e), "error");
      setFlash(true);
      window.clearTimeout(flashTimer.current);
      flashTimer.current = window.setTimeout(() => setFlash(false), 2000);
    } finally { setBusy(false); }
  };

  const active = isActive(task.status);
  const total = task.total_bytes;
  // 优先实时值；否则用持久化的 downloaded_bytes（暂停/失败后恢复显示）
  const downloaded =
    live?.downloaded ??
    (task.status === "done" ? task.total_bytes : task.downloaded_bytes || 0);
  const bps = live?.bps ?? 0;
  const pct =
    total && total > 0 ? Math.min(100, Math.floor(((downloaded || 0) / total) * 100)) : 0;
  const name = task.filename || displayName(task.url);
  // A7：exe/msi/apk/dmg 完成态显示警告，且「打开」前确认（§4.5）
  const isExe = /\.(exe|msi|apk|dmg)$/i.test(name);
  const indet = !total && active; // A11：总大小未知且进行中 → indeterminate（multi 不渲染，一律单条）
  const category = categoryOf(task);
  const extension = name.match(/\.([a-z0-9]{1,6})$/i)?.[1]?.toUpperCase() ?? "FILE";
  const isStream = task.kind === "hls" || task.kind === "dash";
  const remaining = estimateRemainingSecs(task, live);
  const finishClock = remaining != null ? fmtFinishClock(remaining) : null;

  const openFile = guard(async () => {
    if (task.status === "done" && isExe && !window.confirm(t("exeWarn"))) return;
    await api.openTask(task.id);
  });

  return (
    <div
      className={`row task-${task.status}${flash ? " err-flash" : ""}${selected ? " selected" : ""}`}
      style={{ height: rowHeight }}
      title={t("doubleClickHint")}
      onDoubleClick={onDetail}
    >
      <div
        className="c-sel"
        onClick={(e) => e.stopPropagation()}
        onDoubleClick={(e) => e.stopPropagation()}
      >
        <input
          type="checkbox"
          className="sel-cb"
          checked={selected}
          title={t("selRangeHint")}
          aria-label={t("selRangeHint")}
          readOnly
          onClick={(e) => {
            e.stopPropagation();
            onToggleSelect(e.shiftKey);
          }}
        />
      </div>
      <div className={`file-badge ${category}`}><Icon name={category as IconName} size={23} /><span>{extension}</span></div>
      <div className="c-file">
        <button className="name" title={name} onClick={onDetail}>{name}</button>
        <div className="sub">
          <span className={`status-pill status ${task.status}`}>
            <span className={`dot ${task.status}`} />
            {task.status === "queued" && queuePos != null
              ? t(queuePaused ? "queuedPausedPos" : "queuedPos").replace("{n}", String(queuePos))
              : transferStatus(task.status, downloaded ?? 0, bps)}
          </span>
          <span className="source" title={task.url}>{sourceOf(task.url)}</span>
          {task.status === "failed" && task.error ? (
            <span className="err" title={formatTaskError(task.error)}>
              {formatTaskError(task.error)}
            </span>
          ) : null}
          {task.status === "done" && isExe ? (
            <span className="warn-text" title={t("exeWarn")}>
              {t("exeWarn")}
            </span>
          ) : null}
        </div>
      </div>
      <div className={`c-progress ${task.status}`}>
        <div className="progress-summary">
          {active ? <button className="show-progress progress-pct-label" title={t("showProgress")} onClick={e => { e.stopPropagation(); void api.showProgress(task.id).catch(err => showToast(String(err), "error")); }}>{total ? `${pct}%` : t(`status_${task.status}`)}</button> : <span className="progress-pct-label">{task.status === "done" ? t("status_done") : total ? `${pct}%` : t(`status_${task.status}`)}</span>}
          {active && segs && segs.length > 1 && (
            <span className="thread-pill">
              {t("threadsN").replace("{n}", String(segs.filter((sg) => sg.written < sg.end - sg.start).length || segs.length))}
            </span>
          )}
          <span className="pct">
            {task.status === "done" && !isStream ? fmtBytes(total || task.downloaded_bytes) : isStream && total
              ? `${downloaded || 0}/${total} ${t("segsUnit")}`
              : total
                ? `${fmtBytes(downloaded || 0)} / ${fmtBytes(total)}`
                : task.status === "done"
                  ? fmtBytes(task.downloaded_bytes)
                  : <span title={t("sizeUnknown")}>—</span>}
          </span>
          {task.status === "done" && <Icon name="check" size={14} />}
        </div>
        {segs && segs.length > 1 && total ? (
          <div
            className="bar multi"
            role="progressbar"
            aria-label={t("colProgress")}
            aria-valuenow={pct}
            aria-valuemin={0}
            aria-valuemax={100}
            title={
              live?.segSpeeds
                ? segs
                    .map(
                      (sg, i) =>
                        `#${i + 1} ${fmtSpeed(live.segSpeeds?.[i] ?? 0)}`
                    )
                    .join("  ")
                : ""
            }
          >
            {segs.map((sg, i) => {
              const len = sg.end - sg.start;
              const filled = Math.min(100, (sg.written / len) * 100);
              const isDone = sg.written >= len;
              return (
                <div
                  key={i}
                  className="seg"
                  style={{
                    left: `${(sg.start / total) * 100}%`,
                    width: `${(len / total) * 100}%`,
                  }}
                >
                  <div
                    className={`seg-fill ${isDone ? "done" : ""}`}
                    style={{ width: `${filled}%` }}
                  />
                </div>
              );
            })}
          </div>
        ) : (
          <div className={indet ? "bar indet" : "bar"} role="progressbar" aria-label={t("colProgress")} aria-valuenow={indet ? undefined : task.status === "done" ? 100 : pct} aria-valuemin={0} aria-valuemax={100}>
            {!indet && (
              <div
                className={`fill ${task.status}`}
                style={{ width: `${task.status === "done" ? 100 : pct}%` }}
              />
            )}
          </div>
        )}
      </div>
      <div className="c-speed">{active && bps > 0 ? fmtSpeed(bps) : "—"}</div>
      <div
        className="c-eta"
        title={
          remaining != null && finishClock
            ? `${t("etaRemainingBrief").replace("{dur}", fmtRemaining(remaining))} · ${t("etaFinishAt").replace("{time}", finishClock)}`
            : undefined
        }
      >
        {remaining != null && finishClock ? (
          <>
            <span className="eta-remaining">{fmtRemaining(remaining)}</span>
            <span className="eta-clock">{t("etaFinishAt").replace("{time}", finishClock)}</span>
          </>
        ) : (
          "—"
        )}
      </div>
      <fieldset className="c-actions" disabled={busy} aria-busy={busy} onClick={(e) => e.stopPropagation()}>
        {active ? (
          <>
            <ActionBtn primary icon="pause" label={t("pause")} onClick={guard(() => api.pauseTask(task.id))} />
            <ActionBtn
              icon="clock"
              label={t("moveToQueue")}
              onClick={guard(async () => {
                await api.moveToQueue(task.id);
                const q = await api.queueStatus().catch(() => null);
                onQueueChanged?.();
                showToast(t(q?.paused ? "movedToQueuePaused" : "movedToQueue"), "info");
              })}
            />
            <ActionBtn icon="close" label={t("cancel")} onClick={guard(async () => { if (window.confirm(t("progressCancel"))) await api.cancelTask(task.id); })} />
            <ActionBtn icon="more" label={t("detail")} onClick={onDetail} />
          </>
        ) : task.status === "done" ? (
          <>
            {/* A1：完成态固定 [打开][文件夹][详情]，行内 ≤3；删除统一收进详情抽屉 */}
            <ActionBtn primary icon="external" label={t("open")} onClick={openFile} />
            <ActionBtn
              icon="folder"
              label={t("openFolder")}
              onClick={guard(() => api.revealTask(task.id))}
            />
            <ActionBtn icon="more" label={t("detail")} onClick={onDetail} />
          </>
        ) : task.status === "queued" ? (
          <>
            <ActionBtn
              primary
              icon="play"
              label={t("startNow")}
              onClick={guard(async () => {
                await api.startDownload(task.id);
                onQueueChanged?.();
              })}
            />
            <ActionBtn
              icon="arrowUp"
              label={t("moveUp")}
              disabled={!queuePos || queuePos <= 1}
              onClick={guard(async () => {
                await api.reorderQueue(task.id, "up");
                onQueueChanged?.();
              })}
            />
            <ActionBtn
              icon="arrowDown"
              label={t("moveDown")}
              disabled={!queuePos || !queueTotal || queuePos >= queueTotal}
              onClick={guard(async () => {
                await api.reorderQueue(task.id, "down");
                onQueueChanged?.();
              })}
            />
            <ActionBtn
              icon="pause"
              label={t("pause")}
              onClick={guard(async () => {
                await api.pauseTask(task.id);
                onQueueChanged?.();
              })}
            />
            <ActionBtn icon="more" label={t("detail")} onClick={onDetail} />
          </>
        ) : (
          <>
            {task.status === "failed" || task.status === "canceled" ? (
              <ActionBtn
                primary
                icon="retry"
                label={t("retry")}
                onClick={guard(async () => {
                  await api.retryTask(task.id);
                  await api.startDownload(task.id);
                  onQueueChanged?.();
                })}
              />
            ) : (
              <ActionBtn
                primary
                icon="play"
                label={t("start")}
                onClick={guard(async () => {
                  await api.startDownload(task.id);
                  onQueueChanged?.();
                })}
              />
            )}
            <ActionBtn
              icon="clock"
              label={t("moveToQueue")}
              onClick={guard(async () => {
                await api.moveToQueue(task.id);
                onQueueChanged?.();
                showToast(t("movedToQueue"), "info");
              })}
            />
            <ActionBtn icon="more" label={t("detail")} onClick={onDetail} />
          </>
        )}
      </fieldset>
    </div>
  );
}

function ActionBtn({
  label,
  onClick,
  primary,
  icon,
  disabled,
}: {
  label: string;
  onClick: () => void;
  primary?: boolean;
  icon: IconName;
  disabled?: boolean;
}) {
  return (
    <button
      className={primary ? "icon-button action-primary" : "icon-button"}
      onClick={onClick}
      title={label}
      aria-label={label}
      disabled={disabled}
    >
      <Icon name={icon} size={16} />
      {primary && <span>{label}</span>}
    </button>
  );
}

export function displayTaskName(url: string): string {
  try {
    const u = new URL(url);
    const host = u.hostname.toLowerCase();
    const segs = u.pathname.split("/").filter(Boolean);
    if (
      host === "youtu.be" ||
      host === "youtube.com" ||
      host.endsWith(".youtube.com") ||
      host === "youtube-nocookie.com" ||
      host.endsWith(".youtube-nocookie.com")
    ) {
      const id =
        u.searchParams.get("v") ||
        (host === "youtu.be" ? segs[0] : ["shorts", "live", "embed", "v"].includes(segs[0]) ? segs[1] : null);
      if (id && /^[A-Za-z0-9_-]{11}$/.test(id)) {
        return `YouTube (${id})`;
      }
    }
    const seg = segs.pop();
    return decodeURIComponent(seg || u.hostname);
  } catch {
    return url;
  }
}

function displayName(url: string): string {
  return displayTaskName(url);
}
