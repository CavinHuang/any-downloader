import "./theme";
import { useEffect, useState } from "react";
import { createRoot } from "react-dom/client";
import { listen } from "@tauri-apps/api/event";
import { api, type BrowserDownload } from "./api";
import { BrowserDownloadDialog } from "./components/BrowserDownloadDialog";
import { t } from "./i18n";
import "./styles.css";

// 订阅后再拉取队首，兼顾冷启动和窗口隐藏期间的请求。编辑时后续请求在后端排队。
function ConfirmationWindow() {
  const [request, setRequest] = useState<BrowserDownload | null>(null);
  const [error, setError] = useState("");
  useEffect(() => {
    if (request) return;
    let active = true;
    const load = async () => {
      try {
        const next = await api.pendingBrowserDownload();
        if (active && next) setRequest(next);
      } catch (e) {
        if (active) setError(String(e));
      }
    };
    const off = listen("download-pending", load);
    off.then(load, load);
    return () => {
      active = false;
      off.then(stop => stop(), () => {});
    };
  }, [request]);
  if (request) {
    return <BrowserDownloadDialog key={request.id} request={request} onDone={() => setRequest(null)} />;
  }
  if (error) return <div role="alert" className="confirm-body">
    <p>{error}</p><button onClick={() => location.reload()}>{t("retry")}</button>
  </div>;
  return null;
}

createRoot(document.getElementById("root")!).render(<ConfirmationWindow />);
