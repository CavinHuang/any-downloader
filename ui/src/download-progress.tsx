import "./theme";
import { useEffect, useRef, useState } from "react";
import { createRoot } from "react-dom/client";
import { listen } from "@tauri-apps/api/event";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { api, isActive, listenEngineEvents, type Completion, type EngineEvent,
  type ProgressSnapshot, type ProgressTargets, type SegInfo, type Task } from "./api";
import { formatTaskError, t, transferStatus } from "./i18n";
import { fmtBytes, fmtRemaining } from "./format";
import { Icon } from "./components/Icon";
import "./styles.css";
import "./progress.css";

type Live = Extract<EngineEvent, { type: "progress" }> & {
  at: number;
  activity: Map<number, { written: number; at: number }>;
};
const tabs = ["progressTab", "rateTab", "finishTab"] as const;
const hide = () => getCurrentWindow().hide().catch(() => {});
const speed = (n: number) => fmtBytes(n) + "/s";
const pct = (n: number, total: number) => Math.min(100, Math.max(0, n / total * 100));

function ProgressWindow() {
  const [targets, setTargets] = useState<ProgressTargets>();
  const [error, setError] = useState("");
  useEffect(() => {
    let version = 0;
    const load = async () => {
      const key = ++version;
      try {
        const next = await api.progressTargets();
        if (key === version) { setTargets(next); setError(""); }
      } catch (e) { setError(String(e)); }
    };
    const off = listen("progress-targets", load);
    off.then(load, load);
    const keydown = (e: KeyboardEvent) => { if (e.key === "Escape") void hide(); };
    window.addEventListener("keydown", keydown);
    return () => {
      version++;
      window.removeEventListener("keydown", keydown);
      void off.then(stop => stop());
    };
  }, []);
  if (error) return <div className="progress-empty" role="alert">{error} <button onClick={() => location.reload()}>{t("retry")}</button></div>;
  if (!targets?.selected) return null;
  return <Download key={targets.selected} id={targets.selected} targets={targets} />;
}

function Download({ id, targets }: { id: string; targets: ProgressTargets }) {
  const [data, setData] = useState<ProgressSnapshot>();
  const [live, setLive] = useState<Live>();
  const [tab, setTab] = useState<typeof tabs[number]>("progressTab");
  const [details, setDetails] = useState(true);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const revision = useRef(0);
  const refresh = async () => {
    const key = ++revision.current;
    try {
      const next = await api.progressSnapshot(id);
      if (key !== revision.current) return;
      if (!next) { setData(undefined); return; }
      setData(next);
      if (["done", "failed", "canceled"].includes(next.task.status)) setTab("progressTab");
    } catch (e) { setError(String(e)); }
  };
  useEffect(() => {
    const off = listenEngineEvents(ev => {
      if (ev.task_id !== id) return;
      if (ev.type === "progress") {
        const at = Date.now();
        setLive(prev => {
          const activity: Live["activity"] = new Map();
          for (const { start, written } of ev.segments ?? []) {
            const last = prev?.activity.get(start);
            activity.set(start, last?.written === written ? last : { written, at });
          }
          return { ...ev, at, activity };
        });
      }
      else {
        if (ev.status === "probing" || ev.status === "queued") setLive(undefined);
        void refresh();
      }
    });
    off.then(refresh, refresh);
    return () => { revision.current++; void off.then(stop => stop()); };
  }, [id]);
  const status = data?.task.status;
  useEffect(() => {
    if (!status || !isActive(status) && !["queued", "waiting_retry"].includes(status)) return;
    const timer = window.setInterval(refresh, 2000);
    return () => window.clearInterval(timer);
  }, [id, status]);

  const run = async (action: () => Promise<unknown>) => {
    if (busy) return;
    setBusy(true);
    setError("");
    try { await action(); await refresh(); }
    catch (e) { setError(String(e)); }
    finally { setBusy(false); }
  };
  const task = data?.task;
  const done = status === "done";
  const failed = status === "failed" || status === "canceled";
  const paused = status === "paused";
  const canStop = status === "downloading" || status === "probing" || status === "queued" || status === "waiting_retry";
  const hls = (task?.kind === "hls" || task?.kind === "dash") && !done;
  const total = done ? task?.file_size ?? task?.total_bytes : live?.total ?? task?.total_bytes;
  const count = done ? total ?? task?.downloaded_bytes ?? 0 : live?.downloaded ?? task?.downloaded_bytes ?? 0;
  const bps = status === "downloading" && live && Date.now() - live.at < 3500 ? live.bps : 0;
  const percent = done ? 100 : total ? pct(count, total) : null;
  const display = percent == null ? "—" : Math.floor(percent) + "%";
  const name = task?.filename || targets.tasks.find(item => item.id === id)?.label || "";
  const title = (percent == null ? "" : display + "  ") + name + " · Anything Downloader";
  useEffect(() => { void getCurrentWindow().setTitle(title).catch(() => {}); }, [title]);
  if (!task || !data) return <div className="progress-empty">{error || t("progressOpening")}
    {error && <button onClick={refresh}>{t("retry")}</button>}</div>;

  const segments = live?.segments || [];
  const resumable = hls || segments.length ? t("progressYes")
    : task.kind === "http" && live ? t("progressNo") : "—";
  const state = status === "downloading" && bps > 0 ? t("progressReceiving") : transferStatus(task.status, count, bps);
  const time = total && !hls && bps > 0 && count < total ? fmtRemaining((total - count) / bps) : "—";
  const amount = (n: number) => hls ? n + " " + t("segsUnit") : fmtBytes(n);
  return <main className={"transfer-window task-" + status}>
    <nav role="tablist" aria-label={t("showProgress")}>
      {tabs.map(item => <button key={item} role="tab" aria-selected={tab === item} disabled={item !== "progressTab" && (done || failed)}
        onClick={() => setTab(item)}>{t(item)}</button>)}
    </nav>
    <header>
      {targets.tasks.length > 1 ? <select value={id} aria-label={t("progressSwitch")} disabled={busy}
        onChange={e => { const target = e.target.value; void run(() => api.showProgress(target)); }}>
        {targets.tasks.map(item => <option key={item.id} value={item.id}>{item.id === id ? name : item.label}</option>)}
      </select> : <h2 title={name}>{name}</h2>}
      <div className="progress-source" title={task.url} dir="ltr">{task.url}</div>
    </header>
    {tab === "progressTab" && <section role="tabpanel" className="transfer-metrics">
      <dl>
        <dt>{t("progressTab")}</dt><dd className={"progress-state " + status}>{state}</dd>
        <dt>{t(hls ? "progressSegmentsDone" : "progressFileSize")}</dt><dd>{total == null ? "—" : amount(total)}</dd>
        <dt>{t("completedSize")}</dt><dd>{amount(count)}{percent != null && "  (" + percent.toFixed(2) + "%)"}</dd>
        <dt>{t("progressSpeed")}</dt><dd>{bps > 0 ? speed(bps) : "—"}</dd>
        <dt>{t("colRemaining")}</dt><dd>{time}</dd>
        <dt>{t("progressResume")}</dt><dd>{resumable}</dd>
      </dl>
      {failed && !!task.error && <div className="progress-error" role="alert">{formatTaskError(task.error)}</div>}
      {done && task.dir && <div className="progress-path" title={task.dir}>{task.dir}</div>}
      <div className={"bar overall" + (percent == null && isActive(task.status) ? " indet" : "")}
        role="progressbar" aria-label={t("colProgress")} aria-valuenow={percent ?? undefined}>
        <div className={"fill " + status} style={{width:(percent ?? 0) + "%"}} />
        <strong>{percent == null ? state : display}</strong>
      </div>
      {segments.length > 0 && !!total && <div className="range-map">
        <div>{t("progressRange")}</div>
        <div className="bar multi">
          {segments.map(s => <div key={s.start} className="seg" style={{left:pct(s.start,total)+"%",width:pct(s.end-s.start,total)+"%"}}>
            <div className={"seg-fill" + (done || s.written >= s.end-s.start ? " done" : "")}
              style={{width:(done ? 100 : pct(s.written,s.end-s.start))+"%"}} />
          </div>)}
        </div>
      </div>}
      {!segments.length && task.kind === "http" && live && !done && <p className="connection-note">{t("progressSingle")}</p>}
    </section>}
    {tab === "rateTab" && <RatePanel data={data} busy={busy} run={run} />}
    {tab === "finishTab" && <CompletionPanel options={data.completion} busy={busy} save={options => run(() => api.setCompletion(id, options))} />}
    {error && <div role="alert" className="progress-error">{error}</div>}
    <div className="transfer-actions">
      {tab === "progressTab" && segments.length > 0 && <button className="toggle-details" aria-expanded={details}
        onClick={() => setDetails(!details)}>{details ? "− " : "+ "}{t(details ? "progressLess" : "progressMore")}</button>}
      <div className="spacer"/>
      <button onClick={hide}>{t(done || failed || paused ? "close" : "progressHide")}</button>
      {done && <button className="primary" disabled={busy} onClick={() => run(() => api.revealTask(id))}><Icon name="folder" size={16}/>{t("openFolder")}</button>}
      {failed && <button className="primary" disabled={busy} onClick={() => run(async () => { await api.retryTask(id); await api.startDownload(id); })}>{t("retry")}</button>}
      {paused && <button className="primary" disabled={busy} onClick={() => run(() => api.startDownload(id))}><Icon name="play" size={15}/>{t("progressResumeBtn")}</button>}
      {canStop && <button disabled={busy} onClick={() => run(() => api.pauseTask(id))}><Icon name="pause" size={15}/>{t("pause")}</button>}
      {(canStop || paused) && <button disabled={busy} onClick={() => {
        if (window.confirm(t("progressCancel"))) void run(() => api.cancelTask(id));
      }}>{t("cancel")}</button>}
    </div>
    {tab === "progressTab" && details && live && segments.length > 0 && <SegmentTable task={task} segments={segments} activity={live.activity} />}
  </main>;
}

function SegmentTable({ task, segments, activity }: { task: Task; segments: SegInfo[]; activity: Live["activity"] }) {
  return <div className="segment-table">
    <table><thead><tr><th>#</th><th>{t("progressOffset")}</th><th>{t("completedSize")}</th><th>{t("colProgress")}</th><th>{t("statusField")}</th></tr></thead>
      <tbody>{segments.map((s,i) => {
        const size = s.end - s.start;
        const written = task.status === "done" ? size : s.written;
        const finished = written >= size;
        const recent = Date.now() - (activity.get(s.start)?.at ?? 0) < 3500;
        const state = finished ? "status_done" : task.status === "downloading"
          ? !written ? "progressWaiting" : recent ? "progressReceiving" : "status_waiting_data"
          : "status_" + task.status;
        return <tr key={s.start}>
          <td>{i+1}</td><td title={String(s.start)}>{fmtBytes(s.start)}</td><td>{fmtBytes(written)}</td>
          <td>{pct(written,size).toFixed(1)}%</td><td className={finished ? "finished" : ""}>{t(state)}</td>
        </tr>;
      })}</tbody>
    </table>
  </div>;
}

function RatePanel({ data, busy, run }: {
  data: ProgressSnapshot; busy: boolean; run: (fn: () => Promise<void>) => Promise<void>;
}) {
  const [mode,setMode] = useState(data.rate == null ? "inherit" : data.rate === 0 ? "unlimited" : "custom");
  const [value,setValue] = useState(String(data.rate ? data.rate/1024 : 1024));
  const [saved,setSaved] = useState(false);
  if (data.task.kind === "ytdlp") return <section role="tabpanel" className="transfer-options"><p>{t("progressExternal")}</p></section>;
  return <section role="tabpanel" className="transfer-options">
    <p>{t("progressRateHint")}</p>
    <form onSubmit={e => {
      e.preventDefault();
      void run(async () => {
        await api.setProgressRate(data.task.id, mode === "inherit" ? null : mode === "unlimited" ? 0 : Math.round(Number(value)*1024));
        setSaved(true);
      });
    }}>
      <fieldset disabled={busy || data.task.status === "paused"} onChange={() => setSaved(false)}>
        {["inherit","unlimited","custom"].map(item => <label key={item}>
          <input type="radio" value={item} name="rate" checked={mode === item} onChange={() => setMode(item)} />
          {item === "inherit" ? t("progressDefault") + " · " + (data.default_rate ? speed(data.default_rate) : t("progressUnlimited"))
           : t(item === "unlimited" ? "progressUnlimited" : "progressCustom")}
        </label>)}
        <div className="rate-input">
          <input aria-label={t("progressRateLabel")} type="number" min={1} max={1073741824} required disabled={mode !== "custom"}
            value={value} onChange={e => setValue(e.target.value)} /> KB/s
          <button className="primary" type="submit">{t("progressApply")}</button>
          {saved && <span role="status">{t("saved")}</span>}
        </div>
      </fieldset>
    </form>
  </section>;
}

function CompletionPanel({options, busy, save}: {options:Completion; busy:boolean; save:(next:Completion)=>void}) {
  return <section role="tabpanel" className="transfer-options">
    <p>{t("progressOptionsHint")}</p>
    <fieldset disabled={busy}>
      <label htmlFor="finish-action">{t("afterDone")}</label>
      <select id="finish-action" value={options.action} onChange={e => save({...options,action:e.target.value as Completion["action"]})}>
        <option value="inherit">{t("progressDefault")}</option>
        <option value="none">{t("afterDoneNone")}</option>
        <option value="open_folder">{t("afterDoneOpenFolder")}</option>
      </select>
      <label><input type="checkbox" checked={options.notify} onChange={e=>save({...options,notify:e.target.checked})} />{t("progressNotify")}</label>
      <label><input type="checkbox" checked={options.auto_close} onChange={e=>save({...options,auto_close:e.target.checked})} />{t("progressClose")}</label>
      <p>{t("progressCloseHint")}</p>
    </fieldset>
  </section>;
}

createRoot(document.getElementById("root")!).render(<ProgressWindow />);
