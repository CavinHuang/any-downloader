import "./theme";
import { useEffect, useState } from "react";
import { createRoot } from "react-dom/client";
import { listen } from "@tauri-apps/api/event";
import { api, type CompletedFile } from "./api";
import { Icon, type IconName } from "./components/Icon";
import { categoryOf } from "./fileTypes";
import { fmtBytes } from "./format";
import { t } from "./i18n";
import { useOverlay } from "./useOverlay";
import "./styles.css";
import "./complete.css";

function CompletedWindow() {
  const [files, setFiles] = useState<CompletedFile[]>([]);
  const [selected, setSelected] = useState("");
  const [loadError, setLoadError] = useState("");
  useEffect(() => {
    let version = 0;
    const load = async () => {
      const current = ++version;
      try {
        const next = await api.completedFiles();
        if (current !== version) return;
        setFiles(next);
        // 新文件完成时保留选择，打开操作始终针对按钮旁显示的文件。
        setSelected(id => next.some(item => item.id === id) ? id : next[0]?.id ?? "");
        setLoadError("");
      } catch (e) {
        if (current === version) setLoadError(String(e));
      }
    };
    const off = listen("completed-files-changed", load);
    off.then(load, load);
    return () => { version++; void off.then(stop => stop()); };
  }, []);
  if (loadError) return <div className="confirm-body" role="alert">{loadError}
    <button onClick={() => location.reload()}>{t("retry")}</button>
  </div>;
  const file = files.find(item => item.id === selected);
  return file ? <FileDialog key={file.id} file={file} files={files} select={setSelected}/> : null;
}

function FileDialog({ file, files, select }: {
  file: CompletedFile;
  files: CompletedFile[];
  select: (id: string) => void;
}) {
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const batch = files.length > 1;
  const category = categoryOf({ filename: file.filename, url: "", kind: "http" });
  const act = async (action: "file" | "folder" | "close") => {
    if (busy) return;
    if (action === "file" && /\.(exe|msi|msp|com|cmd|bat|scr|ps1|js|vbs|hta|lnk|url|reg|apk|dmg|pkg|appimage|sh)$/i.test(file.filename)
      && !window.confirm(t("exeWarn") + "\n" + file.filename)) return;
    setBusy(true);
    setError("");
    try {
      if (action === "file") await api.openTask(file.id, file.filename);
      if (action === "folder") await api.revealTask(file.id);
      await api.dismissCompleted(action === "close" ? undefined : file.id);
    } catch (e) {
      const reason = String(e);
      setError(reason === "file_not_found" ? t("completeMissing") :
        reason === "file_name_changed" ? t("completeChanged") : reason);
    } finally {
      setBusy(false);
    }
  };
  const { ref, onKeyDown } = useOverlay(() => void act("close"));
  return <div ref={ref} onKeyDown={onKeyDown} className="complete-window" role="dialog" aria-labelledby="complete-title" aria-busy={busy}>
    <main>
      <header>
        <span className="complete-check"><Icon name="check" size={22}/></span>
        <h2 id="complete-title">{t("completeTitle")}</h2>
        {batch && <span className="complete-count">{t("completeCount").replace("{n}",String(files.length))}</span>}
      </header>
      <div className="complete-file">
        <div className={"file-badge " + category}><Icon name={category as IconName} size={23}/></div>
        <div>
          {batch ? <select aria-label={t("completeSelect")} value={file.id} disabled={busy}
            onChange={e => select(e.target.value)} title={file.filename}>
            {files.map(item => <option key={item.id} value={item.id}>{item.filename}</option>)}
          </select> : <strong title={file.filename}>{file.filename}</strong>}
          <span>{file.size == null ? t("sizeUnknown") : fmtBytes(file.size)}</span>
        </div>
      </div>
      <div className="complete-dir"><span>{t("dirLabel")}</span><bdi title={file.dir}>{file.dir}</bdi></div>
      {error && <div className="complete-error" role="alert">{error}</div>}
    </main>
    <footer className="modal-actions">
      <button autoFocus disabled={busy} onClick={() => act("close")}>{t(batch ? "completeCloseAll" : "close")}</button>
      <div className="spacer"/>
      <button disabled={busy} onClick={() => act("folder")}><Icon name="folder" size={17}/>{t("completeReveal")}</button>
      <button className="primary" disabled={busy} onClick={() => act("file")}><Icon name="arrow" size={16}/>{t("afterDoneOpenFile")}</button>
    </footer>
  </div>;
}

createRoot(document.getElementById("root")!).render(<CompletedWindow />);
