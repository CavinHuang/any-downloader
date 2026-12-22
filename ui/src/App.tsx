import { themeChoice, setTheme } from "./theme";
import { fmtBytes } from "./format";
export { fmtBytes };
import { useEffect, useMemo, useRef, useState, useSyncExternalStore } from "react";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { listen } from "@tauri-apps/api/event";
import { api, type DownloadSummary, isActive, listenBrowserSniffEvents, listenEngineEvents, QueueStatus, Task, TaskStatus } from "./api";
import { classifyInputUrl, extractLinksFromText } from "./utils/urlDetect";

// 剪贴板事件监听（复用 tauri event 通道）
function listenEngineEventsClip(cb: (payload: { url: string; kind?: "direct" | "inspect" }) => void) {
  return listen<{ url: string; kind?: "direct" | "inspect" }>("clipboard-url", (e) => cb(e.payload));
}
import { open as pickFile, save as pickSave } from "@tauri-apps/plugin-dialog";
import { t } from "./i18n";
import { taskRowHeight } from "./const";
import { dismissToast, getToasts, showToast, subscribeToasts } from "./toast";
import {
  getUpdateState,
  scheduleAutoChecks,
  subscribeUpdate,
} from "./updater";
import { AddDialog } from "./components/AddDialog";
import { DetailDrawer } from "./components/DetailDrawer";
import { SettingsDialog } from "./components/SettingsDialog";
import { NetDiagPage } from "./components/NetDiagPage";
import { SniffPanel } from "./components/SniffPanel";
import { TaskRow } from "./components/TaskRow";
import { store } from "./store";
import { CATEGORIES, categoryOf, Category } from "./fileTypes";
import { Icon, type IconName } from "./components/Icon";
import { TransferPanel } from "./components/TransferPanel";

type Filter = "all" | "active" | "queued" | "paused" | "done" | "failed" | "canceled";
const PRIMARY_VIEWS: { key: Filter; icon: IconName }[] = [
  { key: "all", icon: "grid" },
  { key: "active", icon: "download" },
  { key: "queued", icon: "clock" },
  { key: "paused", icon: "pause" },
  { key: "done", icon: "check" },
];
const SECONDARY_VIEWS: { key: Filter; icon: IconName }[] = [
  { key: "failed", icon: "alert" },
  { key: "canceled", icon: "close" },
];
const OVERSCAN = 8;

export function App() {
  const tasks = useSyncExternalStore(store.subscribe, store.getSnapshot);
  const totalBps = useSyncExternalStore(store.subscribe, store.getTotalBps);
  const totalEtaSecs = useSyncExternalStore(store.subscribe, store.getTotalEtaSecs);
  const toasts = useSyncExternalStore(subscribeToasts, getToasts);
  const upd = useSyncExternalStore(subscribeUpdate, getUpdateState);
  // 更新提示形态：设置图标角标 + 悬停 tooltip（完整进度/操作在设置 → 更新）
  const updateNudge =
    upd.status === "available" ||
    upd.status === "installing" ||
    upd.status === "ready" ||
    upd.status === "error";
  const updateTooltip =
    upd.status === "available"
      ? t("updateAvailableTo").replace("{v}", upd.version ?? "")
      : upd.status === "installing"
        ? `${t("updateInstalling")} ${upd.total != null ? `${Math.min(100, Math.round((upd.downloaded / upd.total) * 100))}%` : ""}`
        : upd.status === "ready"
          ? t("updateReadyTooltip")
          : upd.status === "error"
            ? `${t("updateFailed")}: ${upd.error ?? ""}`
            : t("settings");
  const [filter, setFilter] = useState<Filter>("all");
  const [catFilter, setCatFilter] = useState<Category>("all");
  const [showAdd, setShowAdd] = useState(false);
  const [page, setPage] = useState<"tasks" | "settings" | "netdiag">("tasks");
  const [settingsTab, setSettingsTab] = useState<"general" | "sites" | "media" | "advanced" | "about">("general");
  const [settingsDirty, setSettingsDirty] = useState(false);
  const [draftUrl, setDraftUrl] = useState("");
  const [quickBusy, setQuickBusy] = useState(false);
  const linkRef = useRef<HTMLInputElement>(null);
  const [compact, setCompact] = useState(() => localStorage.getItem("compactRows") !== "off");
  const [narrow, setNarrow] = useState(() => window.matchMedia("(max-width: 560px)").matches);
  useEffect(() => {
    const query = window.matchMedia("(max-width: 560px)");
    const resize = () => setNarrow(query.matches);
    query.addEventListener("change", resize);
    return () => query.removeEventListener("change", resize);
  }, []);
  const rowHeight = taskRowHeight(compact, narrow);
  const [toolsOpen, setToolsOpen] = useState(false);
  const searchRef = useRef<HTMLInputElement>(null);
  const rowsRef = useRef<HTMLDivElement>(null);
  // A12：只存 id，详情任务渲染时从 store 快照按 id 取（打开期间实时更新）
  const [detailId, setDetailId] = useState<string | null>(null);
  const [search, setSearch] = useState("");
  // 全文搜索：文章任务正文命中
  const [contentHits, setContentHits] = useState<Set<string>>(new Set());
  const [inTauri] = useState(() => "__TAURI_INTERNALS__" in window);
  const [queueSt, setQueueSt] = useState<QueueStatus | null>(null);

  // 正文命中（防抖 250ms）：文章任务的 Markdown 全文搜索（命中任务的 id 集合）
  useEffect(() => {
    const q = search.trim();
    if (!inTauri || q.length < 2) {
      setContentHits(new Set());
      return;
    }
    let alive = true;
    const timer = setTimeout(() => {
      api
        .searchContent(q)
        .then((hits) => {
          if (alive) setContentHits(new Set(hits.map((h) => h.id)));
        })
        .catch(() => {});
    }, 250);
    return () => {
      alive = false;
      clearTimeout(timer);
    };
  }, [search, inTauri]);
  // 桌面嗅探：入口角标计数 + 抽屉开关（条目列表在 SniffPanel 内自持）
  const [sniffOpen, setSniffOpen] = useState(false);
  const [sniffCount, setSniffCount] = useState(0);
  const [clipItem, setClipItem] = useState<{ url: string; kind: "direct" | "inspect" } | null>(null);
  const [addPreset, setAddPreset] = useState<{ urls: string; autoProbe: boolean } | null>(null);
  const [clipBusy, setClipBusy] = useState(false);
  const seenClips = useRef(new Set<string>());
  const [sortKey, setSortKey] = useState<null | "name" | "size" | "speed">(null);
  const [sortDir, setSortDir] = useState<1 | -1>(1);
  const speedSortRef = useRef(false);
  const [speedRevision, setSpeedRevision] = useState(0);
  useEffect(() => { speedSortRef.current = sortKey === "speed"; }, [sortKey]);
  // A17：批量操作进行中标记（按钮 disabled + 「…」）
  const [busyOp, setBusyOp] = useState<string | null>(null);
  // —— 批量选择（行多选 + 上下文操作栏）：选中集合按任务 id 持有 ——
  const [selected, setSelected] = useState<Set<string>>(new Set());
  const lastIndexRef = useRef<number | null>(null); // Shift 范围选择锚点（filtered 下标）
  const headerCbRef = useRef<HTMLInputElement | null>(null);
  // A23：首屏骨架 = 首次加载 + 列表为空 + 延迟 300ms
  const [firstLoad, setFirstLoad] = useState(true);
  const [skeletonOn, setSkeletonOn] = useState(false);

  useEffect(() => {
    if (page !== "tasks" || showAdd || detailId || sniffOpen) return;
    const onKey = (event: KeyboardEvent) => {
      if (!(event.ctrlKey || event.metaKey) || event.defaultPrevented || document.querySelector('[role="dialog"]')) return;
      switch (event.key.toLowerCase()) {
        case "k": event.preventDefault(); searchRef.current?.select(); break;
        case "l": event.preventDefault(); linkRef.current?.select(); break;
        case "n": event.preventDefault(); setShowAdd(true); break;
      }
    };
    const onPaste = (event: ClipboardEvent) => {
      if (event.defaultPrevented || linkRef.current?.disabled || document.querySelector('[role="dialog"]')) return;
      if (event.target instanceof HTMLElement && (event.target.isContentEditable || event.target.closest("input,textarea,select"))) return;
      const links = extractLinksFromText(event.clipboardData?.getData("text") ?? "");
      if (!links.length) return;
      event.preventDefault();
      setDraftUrl(current => [current.trim(), ...links].filter(Boolean).join(" "));
      linkRef.current?.focus();
    };
    window.addEventListener("keydown", onKey);
    window.addEventListener("paste", onPaste);
    return () => {
      window.removeEventListener("keydown", onKey);
      window.removeEventListener("paste", onPaste);
    };
  }, [showAdd, page, detailId, sniffOpen]);

  useEffect(() => {
    if (!firstLoad) return;
    const timer = window.setTimeout(() => setSkeletonOn(true), 300); // 防毫秒级 IPC 闪烁
    return () => window.clearTimeout(timer);
  }, [firstLoad]);

  // 浏览器扩展嗅探新条目：侧边栏徽标计数（列表本体在 SniffPanel 里维护）
  useEffect(() => {
    if (!inTauri) return;
    const un = listenBrowserSniffEvents(() => {
      setSniffCount((n) => n + 1);
    }).catch(() => () => {});
    return () => {
      un.then((f) => f());
    };
  }, [inTauri]);

  // 衰减超过 3.5s 未收到新进度包的速度残留，确保总速度与行速度不滞留虚高
  useEffect(() => {
    const prune = setInterval(() => store.pruneStaleSpeeds(3500), 1000);
    return () => clearInterval(prune);
  }, []);

  useEffect(() => {
    if (!inTauri) return;
    const refreshQueue = () => {
      api.queueStatus().then(setQueueSt).catch(() => {});
    };
    store
      .refresh()
      .catch(() => {})
      .finally(() => setFirstLoad(false));
    refreshQueue();
    const poll = setInterval(() => {
      store.pollIncremental();
      refreshQueue();
    }, 2000);
    const unlisten = listenEngineEvents((ev) => {
      store.applyEvent(ev);
      if (ev.type === "state_changed") refreshQueue();
    }).catch(() => () => {});
    const unsubmitted = listen<DownloadSummary>("downloads-submitted", ({ payload }) => {
      const { ok, duplicate, failed, error } = payload;
      void store.refresh();
      const summary = t("addSummary").replace("{ok}", String(ok))
        .replace("{dup}", String(duplicate)).replace("{fail}", String(failed));
      const notice = payload.later && !duplicate && !failed
        ? t("browserDeferred").replace("{n}", String(ok)) : summary;
      showToast(error || notice, failed ? "error" : duplicate || error ? "warn" : "success");
    }).catch(() => () => {});
    const unclip = listenEngineEventsClip((payload) => {
      const url = payload?.url;
      if (!url || seenClips.current.has(url)) return;
      seenClips.current.add(url);
      setClipItem({ url, kind: payload.kind === "inspect" ? "inspect" : "direct" });
    }).catch(() => () => {});
    // 自动更新：启动后静默首查，此后每 6 小时一轮；发现新版本自动后台下载（§docs/RELEASE.md）
    scheduleAutoChecks();
    let lastTitle = "";
    let lastProg = -1;
    // 窗口标题与任务栏进度同步（直接读取 store.getTotalBps() 精确汇总值，去重减少无效 IPC）
    const speedTimer = setInterval(async () => {
      const sum = store.getTotalBps();
      let doneBytes = 0;
      let totalBytes = 0;
      for (const t of store.getSnapshot()) {
        if (isActive(t.status)) {
          doneBytes += store.liveOf(t.id)?.downloaded ?? 0;
          totalBytes += t.total_bytes ?? 0;
        }
      }
      if (speedSortRef.current) setSpeedRevision(revision => revision + 1);
      try {
        const w = getCurrentWindow();
        const nextTitle = sum > 0 ? `⬇ ${fmtSpeed(sum)} — ${t("appTitle")}` : t("appTitle");
        if (nextTitle !== lastTitle) {
          lastTitle = nextTitle;
          await w.setTitle(nextTitle);
        }
        const nextProg = sum > 0 && totalBytes > 0 ? Math.round((doneBytes / totalBytes) * 100) : -1;
        if (nextProg !== lastProg) {
          lastProg = nextProg;
          if (nextProg >= 0) {
            await w.setProgressBar({ status: "Normal" as never, progress: nextProg });
          } else {
            await w.setProgressBar({ status: "None" as never });
          }
        }
      } catch {
        // 非 Tauri 环境忽略
      }
    }, 500);
    return () => {
      clearInterval(poll);
      clearInterval(speedTimer);
      unlisten.then((f) => f());
      unclip.then((f) => f());
      unsubmitted.then((f) => f());
    };
  }, [inTauri]);

  const filtered = useMemo(() => {
    const match = (s: TaskStatus): boolean => {
      switch (filter) {
        case "active":
          return isActive(s);
        case "done":
          return s === "done";
        case "failed":
          return s === "failed";
        case "queued":
          return s === "queued" || s === "waiting_retry";
        case "paused":
        case "canceled":
          return s === filter;
        default:
          return true;
      }
    };
    const q = search.trim().toLowerCase();
    const out = tasks.filter(
      (x) =>
        match(x.status) &&
        (catFilter === "all" || categoryOf(x) === catFilter) &&
        (q === "" ||
          x.url.toLowerCase().includes(q) ||
          (x.filename ?? "").toLowerCase().includes(q) ||
          contentHits.has(x.id))
    );
    if (!sortKey) return out;
    const nameOf = (x: Task) => x.filename ?? x.url;
    return out.sort((a, b) => {
      let r = 0;
      if (sortKey === "name") r = nameOf(a).localeCompare(nameOf(b));
      else if (sortKey === "size") r = (a.total_bytes ?? 0) - (b.total_bytes ?? 0);
      else r = (store.liveOf(a.id)?.bps ?? 0) - (store.liveOf(b.id)?.bps ?? 0);
      return r * sortDir;
    });
  }, [tasks, filter, catFilter, search, contentHits, sortKey, sortDir, speedRevision]);

  // —— 批量选择：筛选/搜索/数据变化后剪除已不在当前列表的选中项
  //（删除任务后随之自动清空，无需专门处理）——
  useEffect(() => {
    setSelected((prev) => {
      if (prev.size === 0) return prev;
      const alive = new Set(filtered.map((x) => x.id));
      const next = new Set([...prev].filter((id) => alive.has(id)));
      return next.size === prev.size ? prev : next;
    });
  }, [filtered]);

  // Esc 清除选择（浮层打开时让位给浮层自身的关闭逻辑）
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key !== "Escape") return;
      if (showAdd || page !== "tasks" || detailId) return;
      if (selected.size > 0) setSelected(new Set());
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [selected.size, showAdd, page, detailId]);

  const toggleSelect = (task: Task, index: number, shift: boolean) => {
    const anchor = lastIndexRef.current;
    setSelected((prev) => {
      const next = new Set(prev);
      if (shift && anchor !== null) {
        // 范围语义跟随锚点行：锚点→当前行整体 选/清（以当前行为准）
        const [a, b] = [Math.min(anchor, index), Math.max(anchor, index)];
        const add = !prev.has(task.id);
        for (let i = a; i <= b; i += 1) {
          const id = filtered[i]?.id;
          if (id == null) continue;
          if (add) next.add(id);
          else next.delete(id);
        }
      } else if (prev.has(task.id)) {
        next.delete(task.id);
      } else {
        next.add(task.id);
      }
      return next;
    });
    lastIndexRef.current = index;
  };

  const allSelected = filtered.length > 0 && filtered.every((x) => selected.has(x.id));
  const someSelected = selected.size > 0 && !allSelected;
  useEffect(() => {
    if (headerCbRef.current) headerCbRef.current.indeterminate = someSelected;
  }, [someSelected]);

  const toggleAll = () => {
    setSelected((prev) =>
      allSelected ? new Set<string>() : new Set([...prev, ...filtered.map((x) => x.id)])
    );
    lastIndexRef.current = null;
  };

  // —— 虚拟滚动（固定行高窗口化，万级行 60fps）
  const [scrollTop, setScrollTop] = useState(0);
  const [viewportH, setViewportH] = useState(600);
  const start = Math.max(0, Math.floor(scrollTop / rowHeight) - OVERSCAN);
  const end = Math.min(filtered.length, Math.ceil((scrollTop + viewportH) / rowHeight) + OVERSCAN);
  const visible = filtered.slice(start, end);

  useEffect(() => {
    const el = rowsRef.current;
    if (!el) return;
    const observer = new ResizeObserver(() => setViewportH(el.clientHeight));
    observer.observe(el);
    return () => observer.disconnect();
  }, []);

  useEffect(() => {
    if (rowsRef.current) rowsRef.current.scrollTop = 0;
    setScrollTop(0);
    lastIndexRef.current = null;
  }, [filter, catFilter, search, sortKey, sortDir]);

  const counts = useMemo(() => {
    const c: Record<Filter, number> = { all: tasks.length, active: 0, queued: 0, paused: 0, done: 0, failed: 0, canceled: 0 };
    for (const x of tasks) {
      if (isActive(x.status)) c.active += 1;
      else if (x.status === "done") c.done += 1;
      else if (x.status === "failed") c.failed += 1;
      else if (x.status === "queued" || x.status === "waiting_retry") c.queued += 1;
      else if (x.status === "paused") c.paused += 1;
      else if (x.status === "canceled") c.canceled += 1;
    }
    return c;
  }, [tasks]);

  const queueRankMap = useMemo(() => {
    const map = new Map<string, number>();
    let pos = 1;
    for (const x of tasks) {
      if (x.status === "queued") {
        map.set(x.id, pos);
        pos += 1;
      }
    }
    return map;
  }, [tasks]);
  const queueTotal = queueRankMap.size;

  // A12：详情任务实时取自 store 快照
  const detailTask = useMemo(
    () => (detailId ? tasks.find((x) => x.id === detailId) ?? null : null),
    [tasks, detailId]
  );

  // —— A17：批量操作统一 Promise.allSettled + 计数 toast + 按钮忙态
  const runBatch = async (op: string, fn: () => Promise<void>) => {
    setBusyOp(op);
    try {
      await fn();
    } catch (error) {
      showToast(String(error), "error");
    } finally {
      setBusyOp(null);
    }
  };
  const countOk = (rs: PromiseSettledResult<unknown>[]) =>
    rs.filter((r) => r.status === "fulfilled").length;
  // 失败项不静默（§1）：ok < total 时追加「失败 k」并转 warn 语义
  const toastBatch = (msg: string, ok: number, total: number) => {
    const fail = total - ok;
    showToast(
      fail > 0 ? `${msg} · ${t("failedN").replace("{n}", String(fail))}` : msg,
      fail > 0 ? "warn" : "success"
    );
  };

  const pauseAll = () =>
    runBatch("pauseAll", async () => {
      await api.pauseQueue();
      const targets = tasks.filter((x) => isActive(x.status));
      const rs = await Promise.allSettled(targets.map((x) => api.pauseTask(x.id)));
      setQueueSt(await api.queueStatus().catch(() => null));
      await store.refresh();
      if (targets.length > 0) {
        toastBatch(t("pausedN").replace("{n}", String(countOk(rs))), countOk(rs), targets.length);
      } else {
        showToast(t("queuePaused"), "info");
      }
    });

  const startAllPending = () =>
    runBatch("startAll", async () => {
      const pausedTargets = tasks.filter((x) => x.status === "paused" || x.status === "waiting_retry");
      const rs = await Promise.allSettled(pausedTargets.map((x) => api.moveToQueue(x.id)));
      await api.startQueue();
      setQueueSt(await api.queueStatus().catch(() => null));
      await store.refresh();
      if (pausedTargets.length > 0) {
        toastBatch(t("resumedN").replace("{n}", String(countOk(rs))), countOk(rs), pausedTargets.length);
      } else {
        showToast(t("queueStarted"), "success");
      }
    });

  const retryAllFailed = () =>
    runBatch("retryAll", async () => {
      const targets = filtered.filter((x) => x.status === "failed");
      const rs = await Promise.allSettled(
        targets.map(async (x) => {
          await api.retryTask(x.id);
          await api.startDownload(x.id);
        })
      );
      store.refresh();
      toastBatch(t("retriedN").replace("{n}", String(countOk(rs))), countOk(rs), targets.length);
    });

  // A2：清空记录确认——文案含数量与后果（§4.5 破坏性-批量）
  const clearDone = () =>
    runBatch("clearDone", async () => {
      const targets = filtered.filter((x) => x.status === "done");
      if (targets.length === 0) return;
      if (!window.confirm(t("clearDoneConfirm").replace("{n}", String(targets.length)))) return;
      const rs = await Promise.allSettled(targets.map((x) => api.removeTask(x.id)));
      store.refresh();
      toastBatch(t("clearedN").replace("{n}", String(countOk(rs))), countOk(rs), targets.length);
    });

  const toggleQueue = () =>
    runBatch("queue", async () => {
      if (queueSt?.paused) {
        await api.startQueue();
        showToast(t("queueStarted"), "success");
      } else {
        await api.pauseQueue();
        showToast(t("queuePaused"), "info");
      }
      setQueueSt(await api.queueStatus().catch(() => null));
      await store.refresh();
    });

  const startAllQueued = () =>
    runBatch("startQueue", async () => {
      await api.startQueue();
      setQueueSt(await api.queueStatus().catch(() => null));
      await store.refresh();
      showToast(t("queueStarted"), "success");
    });

  const changeConcurrent = async (val: number) => {
    if (!requireDesktop()) return;
    try {
      setQueueSt(await api.setMaxConcurrent(val));
    } catch (e) {
      showToast(String(e), "error");
    }
  };

  // —— 选中项批量操作：targets = 选中 ∩ 适用状态；空集给中性提示不静默（§3.8）
  const runSelected = (
    op: string,
    eligible: (x: Task) => boolean,
    action: (x: Task) => Promise<unknown>,
    msgKey: string
  ) =>
    runBatch(op, async () => {
      const targets = filtered.filter((x) => selected.has(x.id) && eligible(x));
      if (targets.length === 0) {
        showToast(t("noEligible"), "warn");
        return;
      }
      const rs = await Promise.allSettled(targets.map(action));
      setQueueSt(await api.queueStatus().catch(() => null));
      await store.refresh();
      toastBatch(t(msgKey).replace("{n}", String(countOk(rs))), countOk(rs), targets.length);
    });

  const selStart = () =>
    runSelected(
      "selStart",
      (x) => x.status === "queued" || x.status === "paused" || x.status === "waiting_retry",
      (x) => api.startDownload(x.id),
      "startedN"
    );
  const selPause = () =>
    runSelected("selPause", (x) => isActive(x.status), (x) => api.pauseTask(x.id), "pausedN");
  const selMoveToQueue = () =>
    runSelected(
      "selQueue",
      (x) =>
        isActive(x.status) ||
        x.status === "paused" ||
        x.status === "failed" ||
        x.status === "canceled" ||
        x.status === "waiting_retry",
      (x) => api.moveToQueue(x.id),
      "movedToQueueN"
    );
  const selRetry = () =>
    runSelected(
      "selRetry",
      (x) => x.status === "failed" || x.status === "canceled",
      async (x) => {
        await api.retryTask(x.id);
        await api.startDownload(x.id);
      },
      "retriedN"
    );
  const selCancel = () =>
    runSelected("selCancel", (x) => isActive(x.status), (x) => api.cancelTask(x.id), "canceledN");
  // 删除：含数量确认，注明文件保留（§4.5 破坏性-批量）；成功后清空选择
  const selRemove = () =>
    runBatch("selRemove", async () => {
      const targets = filtered.filter((x) => selected.has(x.id));
      if (targets.length === 0) return;
      if (!window.confirm(t("removeConfirm").replace("{n}", String(targets.length)))) return;
      const rs = await Promise.allSettled(targets.map((x) => api.removeTask(x.id)));
      store.refresh();
      toastBatch(t("removedN").replace("{n}", String(countOk(rs))), countOk(rs), targets.length);
      setSelected(new Set());
    });

  // A4：剪贴板「下载」失败不再无声（task_exists → duplicate 文案）
  const addFromClip = async () => {
    if (!clipItem) return;
    if (clipItem.kind === "inspect") {
      setAddPreset({ urls: clipItem.url, autoProbe: true });
      setClipItem(null);
      setShowAdd(true);
      return;
    }
    const url = clipItem.url;
    setClipBusy(true);
    try {
      const skipped = await api.requestDownload([url]);
      if (skipped?.length === 0) setClipItem(current => current?.url === url ? null : current);
    } catch (e) {
      const msg = String(e);
      const dup = msg.includes("task_exists");
      // 重复 → warn（跳过语义）；其他失败 → error（操作失败带原因，§3.8）
      showToast(dup ? t("duplicate") : msg, dup ? "warn" : "error");
    } finally {
      setClipBusy(false);
    }
  };

  const showSkeleton = inTauri && firstLoad && tasks.length === 0 && skeletonOn;

  const openAdd = () => {
    setAddPreset(null);
    setShowAdd(true);
  };
  const leaveSettings = (next?: () => void) => {
    if (page === "settings" && settingsDirty && !window.confirm(t("dirtyConfirm"))) {
      return false;
    }
    setPage("tasks");
    setSettingsDirty(false);
    next?.();
    return true;
  };
  const requireDesktop = () => {
    if (inTauri) return true;
    showToast(t("desktopRequired"), "warn");
    return false;
  };
  const quickSubmit = async (startImmediately: boolean) => {
    if (quickBusy || !requireDesktop()) return;
    const urls = extractLinksFromText(draftUrl);
    if (urls.length === 0) {
      if (draftUrl.trim()) showToast(t("invalidDownloadUrl"), "warn");
      return;
    }
    if (urls.length === 1) {
      const url = urls[0];
      const cls = classifyInputUrl(url);
      if (cls === "inspect") {
        setAddPreset({ urls: url, autoProbe: true });
        setDraftUrl("");
        setShowAdd(true);
        return;
      }
      if (cls === "ambiguous") {
        setQuickBusy(true);
        try {
          const probe = await api.probeUrl(url);
          const mime = (probe.mime ?? "").toLowerCase();
          if (probe.is_interstitial || mime.startsWith("text/html")) {
            showToast(t("notDownloadablePage"), "warn");
            return;
          }
        } catch (e) {
          showToast(String(e), "error");
          return;
        } finally {
          setQuickBusy(false);
        }
      }
    }
    setQuickBusy(true);
    try {
      const skipped = await api.requestDownload(urls, !startImmediately);
      if (skipped === null) return;
      setDraftUrl(current => current === draftUrl ? skipped.map(i => urls[i]).join(" ") : current);
      if (skipped.length < urls.length) { setFilter("all"); setCatFilter("all"); setSearch(""); }
      setQueueSt(await api.queueStatus().catch(() => null));
      await store.refresh();
    } catch (error) {
      showToast(String(error), "error");
    } finally {
      setQuickBusy(false);
    }
  };
  const exportTasks = async () => {
    if (!requireDesktop()) return;
    try {
      const path = await pickSave({ defaultPath: "anything-tasks.json", filters: [{ name: "JSON", extensions: ["json"] }] });
      if (!path) return;
      const n = await api.exportTasks(path);
      showToast(t("exported").replace("{n}", String(n)), "success");
    } catch (e) { showToast(String(e), "error"); }
  };
  const importTasks = async () => {
    if (!requireDesktop()) return;
    try {
      const path = await pickFile({ multiple: false, filters: [{ name: "JSON", extensions: ["json"] }] });
      if (!path || Array.isArray(path)) return;
      const n = await api.importTasks(path);
      await store.refresh();
      showToast(t("imported").replace("{n}", String(n)), "success");
    } catch (e) { showToast(String(e), "error"); }
  };

  return (
    <div className="app">
      <aside className="sidebar">
        <button className="brand" aria-label={t("home")} onClick={() => leaveSettings(() => { setFilter("all"); setCatFilter("all"); setSearch(""); })}>
          <img className="brand-icon" src="/brand-mark.png" alt="" />
          <span className="brand-name">Anything<span>Downloader</span></span>
        </button>
        <button className="primary new-task" onClick={openAdd} aria-label={t("newTask")} title={`${t("newTask")} (Ctrl+N)`}><Icon name="plus" size={17} /><span>{t("newTask")}</span><kbd>Ctrl N</kbd></button>
        <div className="nav-label">{t("navMainGroup")}</div>
        <nav className="task-nav" aria-label={t("sideStatus")}>
          {PRIMARY_VIEWS.map(({key, icon}) => (
            <button key={key} className={`nav-item${page === "tasks" && filter === key ? " active" : ""}`} onClick={() => leaveSettings(() => { setFilter(key); setSearch(""); setCatFilter("all"); })} aria-label={t(`view_${key}`)} title={t(`view_${key}`)} aria-current={page === "tasks" && filter === key ? "page" : undefined}>
              <Icon name={icon} size={17} /><span>{t(`view_${key}`)}</span><span className="nav-count">{counts[key]}</span>
            </button>
          ))}
          <div className="nav-divider" />
          {SECONDARY_VIEWS.map(({key, icon}) => (
            <button key={key} className={`nav-item${page === "tasks" && filter === key ? " active" : ""}`} onClick={() => leaveSettings(() => { setFilter(key); setSearch(""); setCatFilter("all"); })} aria-label={t(`view_${key}`)} title={t(`view_${key}`)} aria-current={page === "tasks" && filter === key ? "page" : undefined}>
              <Icon name={icon} size={17} /><span>{t(`view_${key}`)}</span><span className={`nav-count${key === "failed" && counts.failed > 0 ? " has-errors" : ""}`}>{counts[key]}</span>
            </button>
          ))}
        </nav>
        <div className="sidebar-tools">
          <div className="nav-label">{t("tools")}</div>
          <button className="nav-item" aria-label={t("sniffTool")} title={t("sniffTool")} onClick={() => { if (requireDesktop()) { setSniffCount(0); setSniffOpen(true); } }}>
            <Icon name="radar" size={17} /><span>{t("sniffTool")}</span>{sniffCount > 0 && <span className="nav-count has-badge">{sniffCount}</span>}
          </button>
          <button className={`nav-item${page === "netdiag" ? " active" : ""}`} aria-label={t("netDiagTool")} title={t("netDiagTool")} aria-current={page === "netdiag" ? "page" : undefined} onClick={() => { if (requireDesktop()) leaveSettings(() => setPage("netdiag")); }}>
            <Icon name="gauge" size={17} /><span>{t("netDiagTool")}</span>
          </button>
          <button className={`nav-item settings-entry${page === "settings" ? " active" : ""}`} aria-label={t("settings")} title={updateTooltip} aria-current={page === "settings" ? "page" : undefined} onClick={() => { if (requireDesktop()) { setSettingsTab("general"); setPage("settings"); } }}>
            <Icon name="settings" size={17} /><span>{t("settings")}</span>{updateNudge && <span className="update-dot" aria-hidden="true" />}
          </button>
        </div>
        <div className="sidebar-bottom">
          <label className="theme-selector">
            <svg width="17" height="17" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" aria-hidden="true"><circle cx="12" cy="12" r="9"/><path d="M12 3a9 9 0 0 1 0 18Z" fill="currentColor"/></svg>
            <select aria-label={t("theme")} title={t("theme")} defaultValue={themeChoice()} onChange={e => setTheme(e.target.value)}>
              {["system","light","dark"].map(v => <option key={v} value={v}>{t("theme_"+v)}</option>)}
            </select>
          </label>
          <span className={`connection-pill${inTauri ? " connected" : ""}`}>
            <span className={`connection-dot${inTauri ? " connected" : ""}`} />
            <span>{t(inTauri ? "engineReady" : "previewMode")}</span>
          </span>
        </div>
      </aside>

      <div className="workspace">
        <header className="workspace-header">
          <div className="page-heading">
            <h1>{page === "settings" ? t("settingsTitle") : page === "netdiag" ? t("netDiagTitle") : t(`view_${filter}`)}</h1>
            <span className="task-total">
              {page === "settings" ? t("settingsDescription") : page === "netdiag" ? t("netDiagDesc") : t("taskCount").replace("{n}", String(filtered.length))}
            </span>
          </div>
          {page === "tasks" && (
            <button type="button" className="density-toggle" aria-pressed={compact} onClick={() => {
              const rows = rowsRef.current;
              const offset = (rows?.scrollTop ?? 0) / rowHeight;
              setCompact(!compact);
              localStorage.setItem("compactRows", compact ? "off" : "on");
              requestAnimationFrame(() => { if (rows) rows.scrollTop = offset * taskRowHeight(!compact, narrow); });
            }}>
              <svg width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth="1.5" strokeLinecap="round" aria-hidden="true">
                <path d={compact ? "M2 3h12M2 8h12M2 13h12" : "M2 2h12M2 6h12M2 10h12M2 14h12"} />
              </svg>
              {t("compactRows")}
            </button>
          )}
          {page !== "tasks" ? (
            <button type="button" onClick={() => leaveSettings()}>
              {t("backToTasks")}
            </button>
          ) : (
            <label className="search-box"><Icon name="search" size={15} /><input ref={searchRef} aria-label={t("search")} placeholder={t("searchTasks")} value={search} onChange={e => setSearch(e.target.value)} onKeyDown={e => { if (e.key === "Escape") setSearch(""); }} /><kbd>Ctrl K</kbd></label>
          )}
        </header>

        <main className="main">
          {page === "settings" ? (
            <SettingsDialog
              initialTab={settingsTab}
              onBack={() => leaveSettings()}
              onDirtyChange={setSettingsDirty}
              onOpenNetDiag={() => leaveSettings(() => setPage("netdiag"))}
            />
          ) : page === "netdiag" ? (
            <NetDiagPage
              onOpenProxySettings={() => {
                setSettingsTab("sites");
                setPage("settings");
              }}
            />
          ) : (
            <>
          <section className="download-entry" aria-label={t("quickDownload")}>
            <form className="link-entry" onSubmit={e => { e.preventDefault(); void quickSubmit(true); }}>
              <Icon name="link" size={18} />
              <input ref={linkRef} title={t("linkKeys")} onKeyDown={e => {
                if (e.key === "Enter" && e.shiftKey && !e.nativeEvent.isComposing) {
                  e.preventDefault();
                  void quickSubmit(false);
                }
              }} aria-label={t("quickLinkLabel")} value={draftUrl} disabled={quickBusy} onChange={e => setDraftUrl(e.target.value)} onPaste={e => {
                const pasted = e.clipboardData.getData("text");
                const extracted = extractLinksFromText(pasted);
                if (extracted.length > 0 && (extracted.join(" ") !== pasted.trim() || /[\r\n]/.test(pasted))) {
                  e.preventDefault();
                  const input = e.currentTarget;
                  const clean = extracted.join(" ");
                  setDraftUrl(draftUrl.slice(0, input.selectionStart ?? 0) + clean + draftUrl.slice(input.selectionEnd ?? draftUrl.length));
                }
              }} placeholder={t("quickLinkPlaceholder")} />
              {draftUrl && <button type="button" className="icon-button entry-clear" aria-label={t("clearLinks")} disabled={quickBusy} onClick={() => { setDraftUrl(""); linkRef.current?.focus(); }}><Icon name="close" size={15} /></button>}
              <button type="button" title="Shift + Enter" className="entry-queue-btn" disabled={quickBusy || !draftUrl.trim()} onClick={() => void quickSubmit(false)}>{t("addToQueue")}</button>
              <button className="primary" type="submit" disabled={quickBusy || !draftUrl.trim()} title="Enter"><Icon name="download" size={15} />{t(quickBusy ? "awaitingConfirm" : "downloadNow")}</button>
              <button type="button" className="entry-more-btn" onClick={openAdd} title={t("downloadOptions")}>{t("moreOptions")}</button>
            </form>
          </section>

          <section className="task-panel" aria-label={t("downloadTasks")}>
            <div className="task-toolbar" role="toolbar" aria-label={t("taskActions")}>
              <div className="toolbar-actions">
                <button onClick={startAllPending} disabled={busyOp !== null || counts.queued + counts.paused === 0}><Icon name="play" size={14} />{t("startAll")}</button>
                <button
                  onClick={pauseAll}
                  disabled={busyOp !== null || (counts.active === 0 && (counts.queued === 0 || Boolean(queueSt?.paused)))}
                >
                  <Icon name="pause" size={14} />{t("pauseAll")}
                </button>
                {(counts.queued > 0 || queueSt?.paused) && (
                  <button
                    className={`queue-pill ${queueSt?.paused ? "paused" : "running"}`}
                    onClick={queueSt?.paused ? startAllQueued : toggleQueue}
                    disabled={busyOp !== null}
                    title={queueSt?.paused ? t("startQueue") : t("pauseQueue")}
                  >
                    <Icon name={queueSt?.paused ? "play" : "clock"} size={14} />
                    {queueSt?.paused
                      ? counts.queued > 0
                        ? `${t("queueStopped")} · ${counts.queued}`
                        : t("queuePausedResume")
                      : t("queueAutoCount").replace("{n}", String(counts.queued))}
                  </button>
                )}
                {filter === "failed" && counts.failed > 0 && <button onClick={retryAllFailed} disabled={busyOp !== null}><Icon name="retry" size={14} />{t("retryAllFailed")}</button>}
                {filter === "done" && counts.done > 0 && <button onClick={clearDone} disabled={busyOp !== null}>{t("clearDone")}</button>}
              </div>
              <button className="toolbar-toggle" aria-controls="task-tools" aria-expanded={toolsOpen}
                onClick={() => setToolsOpen(open => !open)}>
                <svg width="15" height="15" viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth="1.5" strokeLinecap="round" aria-hidden="true">
                  <path d="M2 4h12M4 8h8M6 12h4" />
                </svg>
                {t("filterTools")}{catFilter !== "all" || sortKey ? " •" : ""}
              </button>
              <div id="task-tools" className={`toolbar-secondary${toolsOpen ? " expanded" : ""}`}>
                {inTauri && (
                  <label className="conc-control" title={t("maxConcurrent")}>
                    <span>{t("concurrentTasksLabel")}</span>
                    <select
                      aria-label={t("concurrentTasksLabel")}
                      value={String(queueSt?.max_concurrent ?? 1)}
                      onChange={(e) => void changeConcurrent(Number(e.target.value))}
                    >
                      <option value="1">{t("concurrentSequential")}</option>
                      <option value="2">2</option>
                      <option value="3">3</option>
                      <option value="5">5</option>
                      <option value="8">8</option>
                      <option value="0">{t("concurrentUnlimited")}</option>
                    </select>
                  </label>
                )}
                <label className="type-control"><span className="sr-only">{t("sideCategory")}</span><select value={catFilter} onChange={e => setCatFilter(e.target.value as Category)}>{CATEGORIES.map(({key, label}) => <option key={key} value={key}>{t(label)}</option>)}</select></label>
                <label className="sort-control"><span className="sr-only">{t("sortTasks")}</span><select value={sortKey ? sortKey + ":" + sortDir : "default"} onChange={e => {
                  const [key, direction] = e.target.value.split(":");
                  setSortKey(key === "default" ? null : key as "name" | "size" | "speed");
                  setSortDir(direction === "-1" ? -1 : 1);
                }}>
                  <option value="default">{t("sortDefault")}</option>
                  <option value="name:1">{t("sortNameAsc")}</option>
                  <option value="name:-1">{t("sortNameDesc")}</option>
                  <option value="size:-1">{t("sortSizeDesc")}</option>
                  <option value="size:1">{t("sortSizeAsc")}</option>
                  <option value="speed:-1">{t("sortSpeedDesc")}</option>
                </select></label>
                <span className="toolbar-divider" />
                <button className="icon-button" title={t("importTasks")} aria-label={t("importTasks")} onClick={importTasks}><Icon name="import" size={16} /></button>
                <button className="icon-button" title={t("exportTasks")} aria-label={t("exportTasks")} onClick={exportTasks}><Icon name="export" size={16} /></button>
              </div>
            </div>

            {clipItem && <div className="banner clip" role="status">
              <Icon name="link" size={16} /><div className="clip-info"><b>{t("clipboardFound")}</b><span className="clip-url">{clipItem.url}</span></div>
              <button onClick={addFromClip} disabled={clipBusy}>{clipItem.kind === "inspect" ? t("clipboardInspect") : t("download")}{clipBusy ? "…" : ""}</button>
              {clipItem.kind === "direct" && (
                <button onClick={() => { setAddPreset({ urls: clipItem.url, autoProbe: true }); setClipItem(null); setShowAdd(true); }} disabled={clipBusy}>{t("probe")}</button>
              )}
              <button onClick={() => setClipItem(null)}>{t("ignore")}</button>
            </div>}

            {selected.size > 0 && (
              <div className="batchbar" role="toolbar" aria-label={t("selectedN").replace("{n}", String(selected.size))}>
                <span className="sel-count">{t("selectedN").replace("{n}", String(selected.size))}</span>
                <button onClick={selStart} disabled={busyOp !== null}>{t("start")}</button>
                <button onClick={selPause} disabled={busyOp !== null}>{t("pause")}</button>
                <button onClick={selMoveToQueue} disabled={busyOp !== null}>{t("moveToQueue")}</button>
                <button onClick={selRetry} disabled={busyOp !== null}>{t("retry")}</button>
                <button onClick={() => { if (window.confirm(t("confirmCancelSelected"))) void selCancel(); }} disabled={busyOp !== null}>{t("cancel")}</button>
                <button className="danger" onClick={selRemove} disabled={busyOp !== null}>{t("remove")}</button>
                <div className="spacer" /><button className="icon-button" aria-label={t("clearSel")} title={t("clearSel")} onClick={() => setSelected(new Set())} disabled={busyOp !== null}><Icon name="close" size={15} /></button>
              </div>
            )}
            <div className="table-heading">
              <input ref={headerCbRef} type="checkbox" className="sel-cb" checked={allSelected} onChange={toggleAll} aria-label={t("selectAll")} disabled={filtered.length === 0} />
              <span className="heading-file">{t("colFile")}</span><span>{t("colProgress")}</span><span className="heading-speed">{t("colSpeed")}</span><span className="heading-eta">{t("colRemaining")}</span><span className="heading-actions">{t("colActions")}</span>
            </div>

            <div className="rows" ref={rowsRef} onScroll={e => setScrollTop(e.currentTarget.scrollTop)}>
              {showSkeleton ? (
                <div aria-hidden="true">{[56, 38, 46].map((w, i) => <div className="skel-row" key={i}><span className="skel-file" /><div className="skel" style={{width: w + "%"}} /></div>)}</div>
              ) : inTauri && firstLoad ? null : filtered.length === 0 ? (
                <div className="empty">
                  {tasks.length === 0 && !search.trim()
                    ? <img src="/brand-mark.png" alt="" width="64" height="64" />
                    : <span className="empty-icon"><Icon name={search.trim() ? "search" : "folder"} size={30} /></span>}
                  {search.trim() ? <><h3>{t("emptySearch")}</h3><p>{t("emptySearchHint")}</p><button onClick={() => setSearch("")}>{t("clearSearch")}</button></>
                  : tasks.length === 0 ? <><h3>{t("emptyTasksTitle")}</h3><p>{t("emptyTasksDescription")}</p><button className="primary" onClick={openAdd}><Icon name="plus" size={16} />{t("newTask")}</button><span className="empty-shortcut">Ctrl + N</span></>
                  : <><h3>{t("emptyFiltered")}</h3><button onClick={() => { setFilter("all"); setCatFilter("all"); }}>{t("clearFilter")}</button></>}
                </div>
              ) : (
                <div style={{height: filtered.length * rowHeight, position: "relative"}}>
                  <div style={{transform: `translateY(${start * rowHeight}px)`}}>
                    {visible.map((task, vi) => (
                      <TaskRow
                        rowHeight={rowHeight}
                        key={task.id}
                        task={task}
                        onDetail={() => setDetailId(task.id)}
                        selected={selected.has(task.id)}
                        onToggleSelect={shift => toggleSelect(task, start + vi, shift)}
                        queuePos={queueRankMap.get(task.id)}
                        queueTotal={queueTotal}
                        queuePaused={Boolean(queueSt?.paused)}
                        onQueueChanged={() => api.queueStatus().then(setQueueSt).catch(() => {})}
                      />
                    ))}
                  </div>
                </div>
              )}
            </div>

          </section>
            </>
          )}
        </main>
        <TransferPanel tasks={tasks} bps={totalBps} active={counts.active} queued={counts.queued} etaSecs={totalEtaSecs} />
      </div>

      <div className="toast-stack">{toasts.map(x => <div key={x.id} className={`banner toast ${x.kind}`} role={x.kind === "error" ? "alert" : "status"}><span className="banner-text">{x.text}</span><button className="banner-close" aria-label={t("close")} onClick={() => dismissToast(x.id)}>×</button></div>)}</div>
      {showAdd && <AddDialog initialUrls={addPreset?.urls ?? draftUrl} autoProbe={addPreset?.autoProbe ?? false} desktopAvailable={inTauri} onClose={() => { setShowAdd(false); setAddPreset(null); }} onAdded={() => { setShowAdd(false); setAddPreset(null); setDraftUrl(""); store.refresh(); }} />}
      {sniffOpen && <SniffPanel onClose={() => setSniffOpen(false)} />}
      {detailId && detailTask && <DetailDrawer key={detailTask.id} task={detailTask} onClose={() => setDetailId(null)} onChanged={nt => store.upsert(nt)} onRemoved={() => { setDetailId(null); store.refresh(); }} />}
    </div>
  );
}

export function fmtSpeed(bps: number): string {
  return `${fmtBytes(bps)}/s`;
}
