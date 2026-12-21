import { useEffect, useRef, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import { message, open as pickFolder } from "@tauri-apps/plugin-dialog";
import { api, type BrowserDownload, type ProbeInfo } from "../api";
import { t } from "../i18n";
import { useOverlay } from "../useOverlay";
import { Icon, type IconName } from "./Icon";
import { fmtBytes } from "../format";
import { categoryOf } from "../fileTypes";

const folderLabels: Record<string, string> = {
  "": "browserDefault", 视频: "catVideo", 音乐: "catAudio", 压缩包: "catArchive",
  文档: "catDoc", 软件: "catSoftware", 图片: "catImage",
};

function fileIcon(url: string, filename: string | null): IconName {
  const kind = categoryOf({ url, filename, kind: "http" });
  return kind === "other" || kind === "all" ? "link" : kind;
}

function suggestedName(url: string) {
  try {
    const name = decodeURIComponent(new URL(url).pathname.split("/").pop() || "");
    if (/[/\\<>:"|?*\x00-\x1f]/.test(name)) return "";
    if (/\.[a-z0-9]{1,8}$/i.test(name) && !/\.(m3u8?|php|html?|aspx?)$/i.test(name)) return name;
  } catch { /* 保留引擎自动命名 */ }
  return "";
}

export function BrowserDownloadDialog({ request, onDone }: {
  request: BrowserDownload;
  onDone: () => void;
}) {
  const { files } = request;
  const single = files.length === 1;
  const [dir, setDir] = useState(request.dir);
  const [category, setCategory] = useState(request.category ?? "");
  const [remember, setRemember] = useState(request.remembered.includes(category));
  const [info, setInfo] = useState<ProbeInfo | null>(null);
  const [probing, setProbing] = useState(false);
  const [lookupFailed, setLookupFailed] = useState(false);
  const [edited, setEdited] = useState<string>();
  // 未改名时让引擎保留 Content-Disposition 等命名规则。
  const supplied = files[0].filename || info?.filename;
  const filename = edited ?? supplied ?? "";
  const lookup = async () => {
    setProbing(true);
    setLookupFailed(false);
    try {
      setInfo(await api.probePendingDownload(request.id));
    } catch {
      setLookupFailed(true);
    } finally {
      setProbing(false);
    }
  };
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const categorize = request.categorize && dir.trim() === request.dir;
  const finish = async (accept: boolean, later = false) => {
    if (busy) return;
    if (accept && single && /[<>:"/\\|?*\x00-\x1f]|\.$/.test(filename.trim())) {
      setError(t("browserInvalidName"));
      return;
    }
    setBusy(true);
    try {
      const result = await api.resolveBrowserDownload(
        request.id, accept, accept && !categorize ? dir.trim() : undefined,
        accept && single ? (edited ?? supplied)?.trim() || undefined : undefined,
        accept ? {
          later,
          category: category || undefined,
          remember: category && (remember || request.remembered.includes(category)) ? remember : undefined,
        } : undefined
      );
      if (accept && (result.failed || result.duplicate || result.error)) {
        const summary = t("addSummary").replace("{ok}", String(result.ok))
          .replace("{dup}", String(result.duplicate)).replace("{fail}", String(result.failed));
        await message(single ? result.error || t("duplicate") : summary, {
          title: t("browserConfirm"), kind: result.failed ? "error" : "warning",
        }).catch(() => {});
      }
      onDone();
    } catch (e) {
      setError(String(e));
      setBusy(false);
    }
  };
  const cancel = () => void finish(false);
  const cancelButton = useRef<HTMLButtonElement>(null);
  const { ref, onKeyDown } = useOverlay(cancel);
  useEffect(() => {
    const off = listen("download-dismiss", () => cancelButton.current?.click());
    return () => { void off.then(stop => stop()); };
  }, []);
  return (
    <div className="confirm-window" ref={ref} onKeyDown={onKeyDown} role="dialog"
      aria-label={t("browserConfirm")} aria-busy={busy}>
      <div className="confirm-body">
        <div className="dialog-header"><h3>{t("browserConfirm")}</h3></div>
        <p className="dialog-description">{t(request.browser ? "browserSource" : "linkSource").replace("{n}", String(files.length))}</p>
        <ul className="browser-files">
          {files.map(({ url, filename }, i) => (
            <li key={i}>
              <Icon name={fileIcon(url, filename)} size={single ? 23 : 18} />
              <div>
                <strong>{filename || info?.filename || suggestedName(url) || t("browserAutoName")}</strong>
                {url && <span title={url} dir="ltr">{url}</span>}
              </div>
            </li>
          ))}
        </ul>
        {request.can_probe && <div className="file-lookup" aria-live="polite">
          {info ? <>
            <strong>{info.total_bytes == null ? t("sizeUnknown") : fmtBytes(info.total_bytes)}</strong>
            {info.mime && <span>{info.mime.split(";")[0]}</span>}
            <span className={info.segmented ? "resume-ok" : ""}>
              {info.segmented && <Icon name="check" size={14} />}
              {t(info.segmented ? "browserResume" : "browserNoResume")}
            </span>
          </> : <>
            <button type="button" onClick={() => void lookup()} disabled={probing || busy} title={t("browserLookupHint")}>
              <Icon name="search" size={14} />{t(probing ? "probing" : "browserLookup")}
            </button>
            <span>{t(lookupFailed ? "browserLookupFailed" : "browserLookupHint")}</span>
          </>}
        </div>}
        <fieldset className="add-fields" disabled={busy}>
          {single && <div className="confirm-file-options">
            <div>
              <label htmlFor="browser-filename">{t("filenameLabel")}</label>
              <input id="browser-filename" autoFocus value={filename} placeholder={suggestedName(files[0].url) || t("browserAutoName")}
                onChange={e => { setError(""); setEdited(e.target.value); }} />
            </div>
            <div>
              <label htmlFor="browser-category">{t("browserFolderType")}</label>
              <select id="browser-category" value={category} onChange={e => {
                const cat = e.target.value;
                setCategory(cat);
                setRemember(request.remembered.includes(cat));
                setDir(request.folders[cat]);
                setError("");
              }}>
                {Object.keys(request.folders).map(cat => <option key={cat} value={cat}>{t(folderLabels[cat])}</option>)}
              </select>
            </div>
          </div>}
          <label htmlFor="browser-dir">{t("dirLabel")}</label>
          <div className="directory-input">
            <input id="browser-dir" value={dir} autoFocus={!single} onChange={e => { setError(""); setDir(e.target.value); }} />
            <button aria-label={t("browse")} title={t("browse")} onClick={async () => {
              try {
                const selected = await pickFolder({ directory: true, defaultPath: dir || undefined });
                if (typeof selected === "string") { setDir(selected); setError(""); }
              } catch (e) { setError(String(e)); }
            }}><Icon name="folder" size={17} /></button>
          </div>
          {single && category && <label className="confirm-remember">
            <input type="checkbox" checked={remember} onChange={e => setRemember(e.target.checked)} />
            {t("browserRemember").replace("{category}", t(folderLabels[category]))}
          </label>}
          {categorize && <p className="dialog-description">{t("browserCategory")}</p>}
        </fieldset>
        {error && <div className="error" role="alert">{error}</div>}
      </div>
      <div className="modal-actions">
        <button ref={cancelButton} onClick={cancel} disabled={busy}>{t("cancelBtn")}</button>
        <div className="spacer" />
        {request.can_defer && <button onClick={() => void finish(true, true)} disabled={!dir.trim() || busy}
          title={t("browserLaterHint")}><Icon name="clock" size={16} />{t("browserLater")}</button>}
        <button className="primary" onClick={() => void finish(true)} disabled={!dir.trim() || busy}>
          <Icon name="download" size={16} />{t(busy ? "addingTasks" : request.queue ? "addToQueue" : "browserStart")}
        </button>
      </div>
    </div>
  );
}
